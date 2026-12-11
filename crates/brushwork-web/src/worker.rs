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

use brushwork::{FormLight, PaintObserver, Painting};
use brushwork_paint::Item;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{DedicatedWorkerGlobalScope, MessageEvent};

use crate::scene::{self, Kind, Mark, Shape};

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

/// Even-odd containment of a piece's centre in a page outline, both in canvas pixels.
fn contains(pts: &[[f64; 2]], q: [f32; 2]) -> bool {
    let [x, y] = q.map(f64::from);
    let mut inside = false;
    for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
        if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            inside = !inside;
        }
    }
    inside
}

/// The film paints each shape and the observer lays the strokes that follow it.
struct Strokes<'a> {
    remaining: &'a [Mark],
    painted: Vec<(&'a Shape, Option<FormLight>)>,
}

impl PaintObserver for Strokes<'_> {
    fn begin(&mut self, painting: &mut Painting) {
        // (a shape of fewer than three points is never recorded, so no item will come for it: pass over it, or the
        // strokes after it would wait for it and never be laid)
        while let Some((mark, rest)) = self.remaining.split_first() {
            match mark {
                Mark::Stroke(stroke) => {
                    // A stroke takes one shape's light all along it, that of the topmost earlier shape under the
                    // middle of its path, at each piece's own place: it turns with that shape. (Lit as whichever
                    // shape lay under each piece, a stroke crossing from one shape to the next changed colour in a
                    // step at the boundary.)
                    let middle = stroke.path.get(stroke.path.len() / 2);
                    let under = middle.and_then(|&q| self.painted.iter().rev().find(|(shape, _)| shape.kind != Kind::Shadow && contains(&shape.pts, q)));
                    match under.and_then(|(_, light)| light.as_ref()) {
                        Some(light) => stroke.lay_lit(painting, &|q, col| light.lit(col, q)),
                        None => stroke.lay(painting),
                    };
                }
                Mark::Glint(stroke) => {
                    stroke.lay(painting);
                }
                Mark::Shape(shape) if shape.pts.len() < 3 => {}
                Mark::Shape(_) => break,
            }
            self.remaining = rest;
        }
    }

    fn before(&mut self, _painting: &Painting, _item: &Item) {}

    fn after(&mut self, painting: &mut Painting, item: &Item) {
        self.after_lit(painting, item, None);
    }

    fn after_lit(&mut self, painting: &mut Painting, item: &Item, light: Option<&FormLight>) {
        let Some((Mark::Shape(shape), rest)) = self.remaining.split_first() else { return };
        let prefix = if shape.subject { "subject" } else { "ground" };
        if item.family.strip_prefix(prefix).and_then(|id| id.parse().ok()) == Some(shape.id) {
            self.painted.push((shape, light.cloned()));
            self.remaining = rest;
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
    let mut strokes = Strokes { remaining: &marks, painted: Vec::new() };
    rgba(&brushwork::paint_frame_revealed(&film, 0.0, seed, [0, 0], size, steps, Some(&mut strokes), &mut |k, rgb| reveal(k, &rgba(rgb))))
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
        let mut strokes = Strokes { remaining: &r.marks, painted: Vec::new() };
        match brushwork::paint_frame_async_revealed(&film, 0.0, r.seed, [0, 0], size, r.steps, Some(&mut strokes), &mut |k, rgb| reveal(k, &rgba(rgb))).await {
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
    use brushwork_kit::{ell_pts, rect_pts, rgb};
    use brushwork_program::Brushstroke;

    const SUBJECT: u32 = 0xE8B866;
    const SUNSET: scene::Light = scene::Light { preset: 1, from: 7 };
    const SHORT: [f64; 2] = [1120.0, 1280.0];
    const LONG: [f64; 2] = [620.0, 1300.0];
    const Y: usize = 560;

    fn probe(col: u32, span: [f64; 2]) -> Brushstroke {
        probe_at(col, span, Y)
    }

    fn probe_at(col: u32, [start, end]: [f64; 2], y: usize) -> Brushstroke {
        let path = (0..=40).map(|i| [start + (end - start) * f64::from(i) / 40.0, y as f64]).collect();
        let mut stroke = scene::stroke(rgb(col), 48.0, 0x5EED_0001, path);
        stroke.alt = stroke.color;
        stroke.brush.pickup = 0.0;
        stroke
    }

    fn probe_frame(subject_col: u32, mark: Option<Mark>, light: scene::Light) -> Vec<u8> {
        probe_frame_with(subject_col, mark.into_iter().collect(), light)
    }

    /// The probe scene with `strokes` laid after the subject. With `OIL_TEST_WEB_GPU=1` (and brushwork's `gpu`
    /// feature) it is painted on the GPU. The backend is global and the page's other tests paint on the CPU side by
    /// side, so run these on their own and on one thread:
    ///   OIL_TEST_WEB_GPU=1 cargo test --release -p brushwork-web --features brushwork/gpu --lib -- take_the_shadow
    ///     turns_with_it glint_is_not_lit --test-threads=1
    fn probe_frame_with(subject_col: u32, strokes: Vec<Mark>, light: scene::Light) -> Vec<u8> {
        let shape = |id, col, subject, pts| Mark::Shape(Shape { col: rgb(col), subject, outline: false, kind: Kind::Plain, id, pts });
        let mut marks = vec![
            shape(1, 0x9DA6C6, false, rect_pts(-60.0, -60.0, 2040.0, 680.0)),
            shape(2, 0xB78C50, false, rect_pts(-60.0, 600.0, 2040.0, 540.0)),
            shape(3, subject_col, true, ell_pts(960.0, Y as f64, 440.0, 340.0, 96, 0.0)),
        ];
        marks.extend(strokes);
        let gpu = std::env::var("OIL_TEST_WEB_GPU").is_ok_and(|v| v == "1");
        if gpu {
            brushwork::set_backend(brushwork::Backend::Gpu);
        }
        let pixels = paint(marks, light, 1, 1920, 1080);
        brushwork::set_backend(brushwork::Backend::Cpu);
        pixels
    }

    /// Mean 8-bit sRGB of the pixels centred within 12 px of this stretch of the horizontal path.
    fn core_mean(pixels: &[u8], span: [f64; 2], from_pct: u32, to_pct: u32) -> [f64; 3] {
        core_mean_at(pixels, span, Y, from_pct, to_pct)
    }

    fn core_mean_at(pixels: &[u8], [start, end]: [f64; 2], row: usize, from_pct: u32, to_pct: u32) -> [f64; 3] {
        let x = |pct| (start + (end - start) * f64::from(pct) / 100.0).round() as usize;
        let (left, right) = (x(from_pct), x(to_pct));
        let mut sum = [0u32; 3];
        for y in row - 12..row + 12 {
            let row = &pixels[4 * (y * 1920 + left)..4 * (y * 1920 + right)];
            for p in row.as_chunks::<4>().0 {
                for k in 0..3 {
                    sum[k] += u32::from(p[k]);
                }
            }
        }
        sum.map(|s| f64::from(s) / (24 * (right - left)) as f64)
    }

    /// CIE76 between two mean sRGB colours on the 0–255 scale, with the D65 reference white.
    fn delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
        let lab = |rgb: [f64; 3]| {
            let [r, g, b] = rgb.map(|v| {
                let s = v / 255.0;
                if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            });
            let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
            let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
            let z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;
            let [x, y, z] = [x, y, z].map(|t| if t > 216.0 / 24389.0 { t.cbrt() } else { ((24389.0 / 27.0) * t + 16.0) / 116.0 });
            [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
        };
        let (a, b) = (lab(a), lab(b));
        (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
    }

    #[test]
    fn swatch_strokes_in_shadow_take_the_shadow() {
        // Three swatches on the form's shadow side, one row each, under three lights. The reference is the form
        // painted in the swatch: the frame's own light on it there. A frame shape keeps 22 % of its bristles in an
        // unlit, lighter alt colour (ALT_SHARE), which lifts its shadow side, so a stroke lit all through cannot
        // match it exactly; lit, it must be at most half as far off as laid unlit, for every swatch and light.
        // CPU, lit / unlit ΔE for orange, blue, cream: sunset 8.59 / 51.01, 4.77 / 13.81, 12.55 / 32.75; daylight
        // 8.47 / 51.07, 4.75 / 10.42, 10.11 / 24.30; moonlight 9.84 / 63.83, 4.37 / 12.52, 11.31 / 27.65. The largest
        // ratio is 0.456 (blue in daylight).
        const ROWS: [(u32, usize); 3] = [(0xD9663A, 440), (0x3E6E9E, 560), (0xF2EEDC, 680)];
        for light in [SUNSET, scene::Light { preset: 2, from: 7 }, scene::Light { preset: 0, from: 7 }] {
            let laid = |glint: bool| {
                let strokes = ROWS.map(|(col, y)| {
                    let stroke = probe_at(col, SHORT, y);
                    if glint { Mark::Glint(stroke) } else { Mark::Stroke(stroke) }
                });
                probe_frame_with(SUBJECT, strokes.to_vec(), light)
            };
            let (lit, unlit) = (laid(false), laid(true));
            for (col, y) in ROWS {
                let reference = core_mean_at(&probe_frame(col, None, light), SHORT, y, 15, 85);
                let lit_error = delta_e(core_mean_at(&lit, SHORT, y, 15, 85), reference);
                let unlit_error = delta_e(core_mean_at(&unlit, SHORT, y, 15, 85), reference);
                assert!(lit_error <= 0.5 * unlit_error, "{col:06X} under {light:?}: ΔE {lit_error} lit, {unlit_error} unlit");
            }
        }
    }

    #[test]
    fn a_stroke_across_a_form_turns_with_it() {
        let col = 0x3E6E9E;
        // (a small shape after the stroke, so the subject's light reaches the observer inside the frame's loop, not
        // only after its last item)
        let after =
            Mark::Shape(Shape { col: rgb(0x9DA6C6), subject: false, outline: false, kind: Kind::Plain, id: 9, pts: rect_pts(1800.0, 40.0, 60.0, 40.0) });
        let painted = probe_frame_with(SUBJECT, vec![Mark::Stroke(probe(col, LONG)), after], SUNSET);
        let reference = probe_frame(col, None, SUNSET);
        let fifths = [15, 29, 43, 57, 71].map(|from| delta_e(core_mean(&painted, LONG, from, from + 14), core_mean(&reference, LONG, from, from + 14)));
        let worst = fifths.into_iter().fold(0.0, f64::max);
        // Worst fifth on the CPU was 4.961306 lit and 14.606305 unlit. The threshold is their midpoint.
        assert!(worst < 9.783806, "ΔE across the five stretches {fifths:?}");
    }

    #[test]
    fn a_glint_is_not_lit() {
        let stroke = probe(0xF2EEDC, SHORT);
        let change = |mark: Mark| {
            let sunset = probe_frame(SUBJECT, Some(mark.clone()), SUNSET);
            let moonlight = probe_frame(SUBJECT, Some(mark), scene::Light { preset: 0, from: 7 });
            delta_e(core_mean(&sunset, SHORT, 15, 85), core_mean(&moonlight, SHORT, 15, 85))
        };
        let (glint, lit) = (change(Mark::Glint(stroke.clone())), change(Mark::Stroke(stroke)));
        // CPU sunset-to-moonlight ΔE was 0.094087 for the glint and 20.098663 for the lit stroke.
        assert!(glint < 10.096375, "glint ΔE between lights {glint}");
        assert!(lit >= 3.0 * glint, "sunset to moonlight ΔE {glint} for a glint and {lit} for a stroke");
    }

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
