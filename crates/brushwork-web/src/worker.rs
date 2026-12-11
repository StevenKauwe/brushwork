//! The painting worker receives `[marks: Float32Array, seed, width, height, backend, light, from, steps]`.
//! It posts progress (a number from 0 to 1) and `["step", pixels, k, steps]` as it paints, then
//! `[pixels, milliseconds, backend]`. Each set of pixels is the region's RGBA in a `Uint8ClampedArray`.
//!
//! Where the strokes are laid: on the GPU when the browser offers WebGPU with a real adapter, otherwise on the CPU.
//! The worker finds out once, as it starts, and tells the page with a message `["backend", kind, detail]` (`kind`
//! is `gpu` or `cpu`). The GPU needs no canvas here: it is used for compute only, and its results are read back with
//! `await`, so the worker never blocks and the page's thread never touches the GPU. A request with `backend` set to
//! `cpu` is painted on the CPU whatever the worker found. If the GPU fails in the middle of a painting (the device is
//! lost, say), that painting is done again on the CPU, and the next one tries to open the GPU afresh, once.

// (the GPU half only exists in the browser build; natively this module is built for its tests and `paint`)
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use brushwork::{PaintObserver, Painting};
use brushwork_paint::Item;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{DedicatedWorkerGlobalScope, MessageEvent};

use crate::scene::{self, Mark};

thread_local! {
    /// The last progress posted, so the page gets a message per 2 % rather than per shape.
    static LAST: Cell<f32> = const { Cell::new(-1.0) };
}

fn scope() -> Option<DedicatedWorkerGlobalScope> {
    js_sys::global().dyn_into::<DedicatedWorkerGlobalScope>().ok()
}

fn post(v: &JsValue) {
    if let Some(s) = scope() {
        let _ = s.post_message(v);
    }
}

fn progress(f: f32) {
    if f - LAST.with(Cell::get) >= 0.02 {
        LAST.with(|l| l.set(f));
        post(&JsValue::from_f64(f as f64));
    }
}

/// The painted region's RGB pixels with opaque alpha for the page.
fn rgba(rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() / 3 * 4);
    for &[r, g, b] in rgb.as_chunks::<3>().0 {
        out.extend_from_slice(&[r, g, b, 255]);
    }
    out
}

/// The marks still to paint. The film paints each shape and the observer lays the strokes that follow it.
struct Strokes<'a>(&'a [Mark]);

impl PaintObserver for Strokes<'_> {
    fn begin(&mut self, painting: &mut Painting) {
        // (a shape of fewer than three points is never recorded, so no item will come for it: pass over it, or the
        // strokes after it would wait for it and never be laid)
        loop {
            match self.0.split_first() {
                Some((Mark::Stroke(stroke), rest)) => {
                    stroke.lay(painting);
                    self.0 = rest;
                }
                Some((Mark::Shape(shape), rest)) if shape.pts.len() < 3 => self.0 = rest,
                _ => break,
            }
        }
    }

    fn before(&mut self, _painting: &Painting, _item: &Item) {}

    fn after(&mut self, painting: &mut Painting, item: &Item) {
        let Some((Mark::Shape(shape), rest)) = self.0.split_first() else { return };
        let prefix = if shape.subject { "subject" } else { "ground" };
        if item.family.strip_prefix(prefix).and_then(|id| id.parse().ok()) == Some(shape.id) {
            self.0 = rest;
            self.begin(painting);
        }
    }
}

/// Paint `marks` (given in the `w` x `h` region's own pixels) on the CPU and return the region as RGBA.
pub fn paint(marks: Vec<Mark>, light: scene::Light, seed: u32, w: usize, h: usize) -> Vec<u8> {
    paint_revealed(marks, light, seed, w, h, 1, &mut |_, _| {})
}

/// [`paint`] with the region's RGBA shown after each intermediate step through the shapes.
pub fn paint_revealed(marks: Vec<Mark>, light: scene::Light, seed: u32, w: usize, h: usize, steps: usize, reveal: &mut dyn FnMut(usize, &[u8])) -> Vec<u8> {
    brushwork::set_style(scene::STYLE);
    let film = scene::film(&marks, light, w as f64);
    let size = [w.min(brushwork::WI), h.min(brushwork::HI)];
    rgba(&brushwork::paint_frame_revealed(&film, 0.0, seed, [0, 0], size, steps, Some(&mut Strokes(&marks)), &mut |k, rgb| reveal(k, &rgba(rgb))))
}

/// One paint request from the page.
struct Request {
    marks: Vec<Mark>,
    seed: u32,
    w: usize,
    h: usize,
    /// the page asked for the CPU
    cpu: bool,
    light: scene::Light,
    steps: usize,
}

impl Request {
    fn from(data: &JsValue) -> Request {
        let msg = js_sys::Array::from(data);
        Request {
            marks: scene::decode(&js_sys::Float32Array::new(&msg.get(0)).to_vec()),
            seed: msg.get(1).as_f64().unwrap_or(1.0) as u32,
            w: msg.get(2).as_f64().unwrap_or(1024.0) as usize,
            h: msg.get(3).as_f64().unwrap_or(576.0) as usize,
            cpu: msg.get(4).as_string().is_some_and(|b| b == "cpu"),
            light: scene::Light { preset: msg.get(5).as_f64().unwrap_or(0.0) as usize, from: msg.get(6).as_f64().unwrap_or(0.0) as usize },
            steps: msg.get(7).as_f64().unwrap_or(1.0) as usize,
        }
    }
}

/// What the worker knows about the GPU.
#[derive(Clone, Copy, PartialEq)]
enum Gpu {
    /// not looked for yet
    Unknown,
    Ready,
    /// none usable
    Missing,
    /// it failed during a painting: look for it again before the next one (only after its first failure; after a
    /// second the worker stays on the CPU)
    Failed,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Request>> = const { RefCell::new(VecDeque::new()) };
    /// a task is working through the queue
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static GPU: Cell<Gpu> = const { Cell::new(Gpu::Unknown) };
    /// paintings the GPU has failed
    static FAILS: Cell<u32> = const { Cell::new(0) };
}

/// Tell the page which backend paints, and why.
fn announce(kind: &str, detail: &str) {
    let msg = js_sys::Array::new();
    msg.push(&JsValue::from_str("backend"));
    msg.push(&JsValue::from_str(kind));
    msg.push(&JsValue::from_str(detail));
    post(&msg);
}

/// Look for the GPU (again): the browser's WebGPU, with an adapter that is a real graphics card.
#[cfg(target_arch = "wasm32")]
async fn look_for_gpu() {
    match brushwork::open_gpu().await {
        Ok(name) => {
            brushwork::set_backend(brushwork::Backend::Gpu);
            GPU.with(|g| g.set(Gpu::Ready));
            announce("gpu", if name.is_empty() { "WebGPU" } else { &name });
        }
        Err(why) => {
            brushwork::set_backend(brushwork::Backend::Cpu);
            GPU.with(|g| g.set(Gpu::Missing));
            announce("cpu", &why);
        }
    }
}

/// Paint one request, on the GPU if there is one and it was not declined: the pixels and the backend that laid them.
#[cfg(target_arch = "wasm32")]
async fn paint_request(r: Request) -> (Vec<u8>, &'static str) {
    let mut reveal = |k: usize, pixels: &[u8]| {
        let msg = js_sys::Array::new();
        msg.push(&JsValue::from_str("step"));
        msg.push(&js_sys::Uint8ClampedArray::from(pixels));
        msg.push(&JsValue::from_f64(k as f64));
        msg.push(&JsValue::from_f64(r.steps as f64));
        post(&msg);
    };
    if GPU.with(Cell::get) == Gpu::Ready && !r.cpu {
        brushwork::set_style(scene::STYLE);
        brushwork::set_backend(brushwork::Backend::Gpu);
        let film = scene::film(&r.marks, r.light, r.w as f64);
        let size = [r.w.min(brushwork::WI), r.h.min(brushwork::HI)];
        match brushwork::paint_frame_async_revealed(&film, 0.0, r.seed, [0, 0], size, r.steps, Some(&mut Strokes(&r.marks)), &mut |k, rgb| {
            reveal(k, &rgba(rgb))
        })
        .await
        {
            Ok(rgb) => return (rgba(&rgb), "gpu"),
            Err(why) => {
                let fails = FAILS.with(|f| f.replace(f.get() + 1)) + 1;
                GPU.with(|g| g.set(if fails < 2 { Gpu::Failed } else { Gpu::Missing }));
                announce("cpu", &format!("the GPU failed ({why}); painted on the CPU"));
                LAST.with(|l| l.set(-1.0));
            }
        }
    }
    brushwork::set_backend(brushwork::Backend::Cpu);
    (paint_revealed(r.marks, r.light, r.seed, r.w, r.h, r.steps, &mut reveal), "cpu")
}

/// Work through the queued requests, one at a time (looking for the GPU first, if that is still to be done).
#[cfg(target_arch = "wasm32")]
async fn run_queue() {
    while let Some(r) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
        if matches!(GPU.with(Cell::get), Gpu::Unknown | Gpu::Failed) {
            look_for_gpu().await;
        }
        LAST.with(|l| l.set(-1.0));
        let t0 = js_sys::Date::now();
        let (rgba, kind) = paint_request(r).await;
        let ms = js_sys::Date::now() - t0;
        let reply = js_sys::Array::new();
        reply.push(&js_sys::Uint8ClampedArray::from(rgba.as_slice()));
        reply.push(&JsValue::from_f64(ms));
        reply.push(&JsValue::from_str(kind));
        post(&reply);
    }
    RUNNING.with(|r| r.set(false));
}

/// Start answering paint requests (called by worker.js once the module is loaded).
#[wasm_bindgen]
pub fn worker_start() {
    let Some(s) = scope() else { return };
    brushwork::set_progress(Some(progress));
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
        QUEUE.with(|q| q.borrow_mut().push_back(Request::from(&e.data())));
        if !RUNNING.with(|r| r.replace(true)) {
            #[cfg(target_arch = "wasm32")]
            wasm_bindgen_futures::spawn_local(run_queue());
        }
    });
    s.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    // look for the GPU straight away, so the page can say which backend paints before anything is asked of it
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async {
        if !RUNNING.with(|r| r.replace(true)) {
            look_for_gpu().await;
            run_queue().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_gets_rgba_at_each_step_and_the_finished_painting() {
        let (w, h) = (768, 432);
        let shapes = scene::sample(w as f64, h as f64);
        let light = scene::Light::default();
        let expected = paint(shapes.clone(), light, 1, w, h);
        let mut seen = 0;
        let page = paint_revealed(shapes, light, 1, w, h, 4, &mut |k, pixels| {
            seen += 1;
            assert_eq!(k, seen);
            assert_eq!(pixels.len(), w * h * 4);
            assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        });
        assert_eq!(seen, 3);
        assert!(page == expected, "the finished RGBA differs from paint's");
    }

    #[test]
    fn the_page_gets_the_region_of_the_whole_frame() {
        brushwork::set_style(scene::STYLE);
        let (w, h) = (768, 432);
        let shapes = scene::sample(w as f64, h as f64);
        let light = scene::Light::default();
        let whole = brushwork::paint_frame(&scene::film(&shapes, light, w as f64), 0.0, 1);
        let page = paint(shapes, light, 1, w, h);
        assert_eq!(page.len(), w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let i = (y * brushwork::WI + x) * 3;
                let j = (y * w + x) * 4;
                assert_eq!(page[j..j + 4], [whole[i], whole[i + 1], whole[i + 2], 255], "page pixel at ({x}, {y})");
            }
        }
    }

    #[test]
    fn a_stroke_between_two_shapes_changes_only_its_path() {
        use brushwork_kit::{rect_pts, rgb};
        let (w, h) = (768, 432);
        let light = scene::Light::default();
        let left = scene::Shape { col: rgb(0x22325f), subject: false, outline: false, kind: scene::Kind::Plain, id: 11, pts: rect_pts(40., 60., 150., 300.) };
        let right = Mark::Shape(scene::Shape { col: rgb(0xb5652f), subject: true, id: 77, pts: rect_pts(560., 60., 150., 300.), ..left });
        let left = Mark::Shape(left);
        let width = 24.0;
        let stroke = Mark::Stroke(scene::stroke(rgb(0xd9663a), width, 0x85ab_3217, vec![[270., 216.], [498., 216.]]));
        let shapes = paint(vec![left.clone(), right.clone()], light, 1, w, h);
        let marks = vec![left, stroke, right];
        let painted = paint(marks.clone(), light, 1, w, h);
        let middle = (216 * w + 384) * 4;
        assert_ne!(painted[middle..middle + 4], shapes[middle..middle + 4]);
        for (i, (a, b)) in painted.as_chunks::<4>().0.iter().zip(shapes.as_chunks::<4>().0).enumerate() {
            let (x, y) = ((i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
            if (x - x.clamp(270., 498.)).hypot(y - 216.) > 3.0 * width {
                assert_eq!(a, b, "pixel ({x}, {y}) away from the stroke");
            }
        }
        let mut seen = vec![];
        let revealed = paint_revealed(marks, light, 1, w, h, 4, &mut |k, pixels| {
            seen.push(k);
            // With two shapes the first step ends just after the left one and its stroke.
            assert_eq!(pixels[middle..middle + 4], painted[middle..middle + 4]);
        });
        assert_eq!(seen, [1, 2, 3]);
        assert!(revealed == painted);
    }

    #[test]
    fn a_stroke_after_a_shape_too_small_to_paint_is_still_laid() {
        use brushwork_kit::{rect_pts, rgb};
        let (w, h) = (768, 432);
        let light = scene::Light::default();
        let shape = scene::Shape { col: rgb(0x22325f), subject: true, outline: false, kind: scene::Kind::Plain, id: 5, pts: rect_pts(40., 60., 150., 300.) };
        // two points: the film records nothing for it
        let sliver = Mark::Shape(scene::Shape { id: 6, pts: vec![[300., 100.], [320., 110.]], ..shape.clone() });
        let stroke = Mark::Stroke(scene::stroke(rgb(0xe8b866), 24.0, 0x1234_5678, vec![[270., 216.], [498., 216.]]));
        let alone = paint(vec![Mark::Shape(shape.clone())], light, 1, w, h);
        let painted = paint(vec![Mark::Shape(shape), sliver, stroke], light, 1, w, h);
        let middle = (216 * w + 384) * 4;
        assert_ne!(painted[middle..middle + 4], alone[middle..middle + 4]);
    }

    #[test]
    fn a_shape_covers_an_earlier_stroke_and_a_later_stroke_paints_over_it() {
        use brushwork_kit::{rect_pts, rgb};
        let (w, h) = (768, 432);
        let light = scene::Light::default();
        let shape = Mark::Shape(scene::Shape {
            col: rgb(0x22325f),
            subject: true,
            outline: false,
            kind: scene::Kind::Plain,
            id: 23,
            pts: rect_pts(248., 116., 272., 200.),
        });
        let stroke = Mark::Stroke(scene::stroke(rgb(0xe8b866), 24.0, 0xfedc_9871, vec![[120., 216.], [648., 216.]]));
        let alone = paint(vec![shape.clone()], light, 1, w, h);
        let under = paint(vec![stroke.clone(), shape.clone()], light, 1, w, h);
        let over = paint(vec![shape, stroke], light, 1, w, h);
        let outside = (216 * w + 180) * 4;
        assert_ne!(under[outside..outside + 4], alone[outside..outside + 4]);
        let middle = (216 * w + 384) * 4;
        assert_eq!(under[middle..middle + 4], alone[middle..middle + 4]);
        assert_ne!(over[middle..middle + 4], alone[middle..middle + 4]);
    }
}
