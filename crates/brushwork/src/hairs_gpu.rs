//! The hairs of `hairs.rs` on the graphics card (hairs.wgsl). A pull reads the wet colour that earlier pulls left, so a
//! pixel cannot simply walk its own list of strokes, as strokes.wgsl does: the pulls go down sitting by sitting
//! (`sittings`), and within a sitting all at once. The picture is lit on the card too, and only its bytes come back.

use super::*;
use crate::gpu::backend::{Gpu, current, later};
use std::sync::{Arc, Mutex};

/// Side of the squares the card lays paint in (hairs.wgsl's `lay`).
const SQUARE: usize = 16;
/// Most workgroups in one dispatch.
const MOST: u32 = 65535;
/// Each dispatch's numbers sit this far apart (the largest alignment a card may ask for).
const JOB: usize = 256;

pub(crate) struct Pipes {
    layout: wgpu::BindGroupLayout,
    /// prime, load, dip, lay, light
    steps: [wgpu::ComputePipeline; 5],
    /// The buffers of the last picture: the next one of a film wants the same.
    kept: Mutex<Option<Kept>>,
}
struct Kept {
    size: [usize; 2],
    linen: u64,
    buffers: [wgpu::Buffer; 9],
    read: wgpu::Buffer,
}

impl Pipes {
    fn new(device: &wgpu::Device) -> Pipes {
        let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: binding == 8, min_binding_size: None },
            count: None,
        };
        let entries: Vec<_> =
            (0..8).map(|b| entry(b, wgpu::BufferBindingType::Storage { read_only: b < 3 })).chain([entry(8, wgpu::BufferBindingType::Uniform)]).collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("pulls"), entries: &entries });
        let pl =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("pulls"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let module = device
            .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("pulls"), source: wgpu::ShaderSource::Wgsl(include_str!("hairs.wgsl").into()) });
        let steps = ["prime", "load", "dip", "lay", "light"].map(|name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        Pipes { layout, steps, kept: Mutex::new(None) }
    }
}

/// What the card is told: every pull's numbers, one list of work items, and the dispatches over it in order.
struct Plan {
    recipes: Vec<Recipe>,
    work: Vec<[u32; 2]>,
    /// step, first item, how many
    jobs: Vec<(usize, u32, u32)>,
    /// how long the tables of paths, hairs and carried colour are
    tables: [u32; 3],
}

fn plan(pulls: &[Pull], size: [usize; 2]) -> Plan {
    let mut recipes: Vec<Recipe> = pulls.par_iter().map(Recipe::new).collect();
    let mut tables = [0u32; 3];
    let mut work: Vec<[u32; 2]> = vec![];
    for (i, r) in recipes.iter_mut().enumerate() {
        r.tables = tables;
        let counts = [r.nl + 1, r.nt + 1, (r.nx + 1) * (r.ny + 1)];
        tables = std::array::from_fn(|k| tables[k] + counts[k]);
        for (k, count) in counts[..2].iter().enumerate() {
            work.extend((0..*count).step_by(64).map(|from| [i as u32 | (k as u32) << 31, from]));
        }
    }
    let mut jobs = vec![(1, 0, work.len() as u32)];
    let sittings = sittings(pulls, size);
    // the squares each pull may paint in
    let squares: Vec<Vec<[u32; 2]>> = sittings
        .par_iter()
        .map(|sitting| {
            let mut out = vec![];
            for i in sitting {
                let reach = Reach::new(&pulls[*i as usize]);
                let [y0, y1] = reach.rows(size[1]);
                if y0 > y1 {
                    continue;
                }
                for y in y0 as usize / SQUARE..=y1 as usize / SQUARE {
                    let [x0, x1] = reach.span((y * SQUARE) as f32, ((y + 1) * SQUARE - 1) as f32, size[0]);
                    if x0 <= x1 {
                        out.extend((x0 as usize / SQUARE..=x1 as usize / SQUARE).map(|x| [*i, (x | y << 16) as u32]));
                    }
                }
            }
            out
        })
        .collect();
    for (sitting, squares) in sittings.iter().zip(&squares) {
        jobs.push((2, work.len() as u32, sitting.len() as u32));
        work.extend(sitting.iter().map(|i| [*i, 0]));
        jobs.push((3, work.len() as u32, squares.len() as u32));
        work.extend_from_slice(squares);
    }
    Plan { recipes, work, jobs, tables }
}

pub(super) async fn paint(ground: [f32; 3], pulls: &[Pull], linen: &Linen) -> Result<Vec<u8>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    if current().is_none() {
        crate::gpu::open().await?;
    }
    let g: Arc<Gpu> = current().ok_or("the GPU has not been opened, or was lost")?;
    let t0 = crate::timing().then(std::time::Instant::now);
    let pipes = g.pulls.get_or_init(|| Pipes::new(&g.device));
    let [width, height] = linen.size;
    let n = width * height;
    let bytes = n * 3;
    if n == 0 {
        return Ok(vec![]);
    }
    let plan = plan(pulls, linen.size);
    let t_plan = t0.map(|t| t.elapsed());

    let scope_mem = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let scope_valid = g.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut jobs = vec![(0, 0, 0)];
    for &(step, mut first, mut many) in &plan.jobs {
        while many > 0 {
            let now = many.min(MOST);
            jobs.push((step, first, now));
            (first, many) = (first + now, many - now);
        }
    }
    let quads = n.div_ceil(4).div_ceil(64) as u32;
    jobs.extend((0..quads).step_by(MOST as usize).map(|first| (4, first, (quads - first).min(MOST))));
    let mut uniforms = vec![0u8; jobs.len() * JOB];
    let [r8, g8, b8] = ground.map(|c| (c * 255.0).to_bits());
    for ((_, first, _), out) in jobs.iter().zip(uniforms.as_chunks_mut::<JOB>().0) {
        out[..32].copy_from_slice(bytemuck::cast_slice(&[*first, width as u32, height as u32, 0, r8, g8, b8, 0]));
    }

    let [way, hairs, carried] = plan.tables.map(|v| v as usize);
    let wanted = [
        std::mem::size_of_val(&plan.recipes[..]).max(std::mem::size_of::<Recipe>()),
        (plan.work.len() * 8).max(8),
        n * 4,
        n * 16,
        (way * 16).max(16),
        (hairs * 32).max(32),
        (carried * 16).max(16),
        n.div_ceil(4) * 12,
        uniforms.len(),
    ];
    // (taken out while in use: a second picture at the same time makes its own)
    let old = pipes.kept.lock().unwrap_or_else(|e| e.into_inner()).take().filter(|k| k.size == linen.size);
    let (old_linen, old_buffers, old_read) = match old {
        Some(k) => (Some(k.linen), k.buffers.map(Some), Some(k.read)),
        None => (None, [const { None }; 9], None),
    };
    let make = |label: &str, size: usize, usage: wgpu::BufferUsages| {
        g.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size as u64, usage, mapped_at_creation: false })
    };
    let mut old_buffers = old_buffers.into_iter();
    let buffers: [wgpu::Buffer; 9] = std::array::from_fn(|k| match old_buffers.next().flatten() {
        Some(b) if b.size() >= wanted[k] as u64 => b,
        _ => {
            let usage = if k == 8 { wgpu::BufferUsages::UNIFORM } else { wgpu::BufferUsages::STORAGE };
            // room for the next picture of a film, whose pulls are a few more or less
            let size = if matches!(k, 2 | 3 | 7) { wanted[k] } else { (wanted[k] + wanted[k] / 4).next_multiple_of(JOB) };
            make("pulls", size, usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC)
        }
    });
    let read = old_read.unwrap_or_else(|| make("pulls read", wanted[7], wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST));
    g.queue.write_buffer(&buffers[0], 0, bytemuck::cast_slice(&plan.recipes));
    g.queue.write_buffer(&buffers[1], 0, bytemuck::cast_slice(&plan.work));
    if old_linen != Some(linen.id) {
        g.queue.write_buffer(&buffers[2], 0, bytemuck::cast_slice(&linen.tooth));
    }
    g.queue.write_buffer(&buffers[8], 0, &uniforms);
    let entries: Vec<_> = (0..9)
        .map(|k| wgpu::BindGroupEntry {
            binding: k as u32,
            resource: if k == 8 {
                wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buffers[8], offset: 0, size: wgpu::BufferSize::new(32) })
            } else {
                buffers[k].as_entire_binding()
            },
        })
        .collect();
    let bind = g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("pulls"), layout: &pipes.layout, entries: &entries });
    let mut enc = g.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("pulls") });
    {
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("pulls"), timestamp_writes: None });
        for (i, (step, _, many)) in jobs.iter().enumerate() {
            pass.set_pipeline(&pipes.steps[*step]);
            pass.set_bind_group(0, &bind, &[(i * JOB) as u32]);
            if *step == 0 {
                pass.dispatch_workgroups(width.div_ceil(8) as u32, height.div_ceil(8) as u32, 1);
            } else {
                pass.dispatch_workgroups(*many, 1, 1);
            }
        }
    }
    enc.copy_buffer_to_buffer(&buffers[7], 0, &read, 0, wanted[7] as u64);
    let t_up = t0.map(|t| t.elapsed());
    g.queue.submit([enc.finish()]);
    let (tx, rx) = later();
    read.slice(..).map_async(wgpu::MapMode::Read, tx);
    #[cfg(not(target_arch = "wasm32"))]
    g.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("GPU poll: {e}"))?;
    let (valid, mem) = (scope_valid.pop(), scope_mem.pop());
    let (valid, mem) = (valid.await, mem.await);
    if let Some(e) = valid.or(mem) {
        return Err(format!("the GPU rejected the pulls: {e}"));
    }
    rx.await.map_err(|e| format!("reading the picture back: {e}"))?;
    let t_gpu = t0.map(|t| t.elapsed());
    let out = read.slice(..).get_mapped_range().map_err(|e| format!("mapping the picture: {e}"))?[..bytes].to_vec();
    read.unmap();
    *pipes.kept.lock().unwrap_or_else(|e| e.into_inner()) = Some(Kept { size: linen.size, linen: linen.id, buffers, read });
    if let (Some(t), Some(a), Some(b), Some(c)) = (t0, t_plan, t_up, t_gpu) {
        eprintln!(
            "TIMING pulls plan {a:.1?} upload {:.1?} gpu+wait {:.1?} readback {:.1?} ({} dispatches, {} items)",
            b - a,
            c - b,
            t.elapsed() - c,
            jobs.len(),
            plan.work.len()
        );
    }
    Ok(out)
}
