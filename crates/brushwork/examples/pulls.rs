//! Paint a dusk sky with the second brush, twenty thousand pulls from broad to fine, and say how long it takes.
//!
//!     cargo run --release --example pulls -- out.png        (OIL_BACKEND=gpu with --features brushwork/gpu for the GPU)

use brushwork::{Backend, Linen, Pull, paint_pulls, set_backend};

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "pulls.png".into());
    if std::env::var("OIL_BACKEND").is_ok_and(|v| v == "gpu") {
        set_backend(Backend::Gpu);
    }
    let (w, h) = (1920.0f32, 1080.0f32);
    let mut n = 0u32;
    let mut chance = || {
        n = n.wrapping_mul(1664525).wrapping_add(1013904223);
        (n >> 8) as f32 / 16777216.0
    };
    let pulls: Vec<Pull> = (0..20_000u32)
        .map(|i| {
            let width = 160.0 * (1.0 - i as f32 / 20_000.0).powi(6) + 5.0;
            let (x, y) = (chance() * w, chance() * h);
            let (dx, dy) = (x - 0.62 * w, y - 0.45 * h);
            let glow = (-(dx * dx + 3.0 * dy * dy) / (0.12 * w * w)).exp();
            let col = [0.10 + 0.80 * glow, 0.13 + 0.42 * glow, 0.24 + 0.08 * glow].map(|c| c + 0.08 * (chance() - 0.5));
            Pull {
                at: [x, y],
                angle: (dx / 3.0).atan2(-dy * 1.7) + 0.4 * (chance() - 0.5),
                len: width * (2.0 + 4.0 * chance()),
                width,
                bend: 0.3 * width * (chance() - 0.5),
                col,
                load: 0.7 + 0.4 * chance(),
                wet: 0.2 + 0.4 * chance(),
                taper: chance() - 0.3,
                opacity: 1.0,
                seed: i * 64,
            }
        })
        .collect();
    let linen = Linen::new(w as usize, h as usize, 1);
    let mut rgb = vec![];
    // (the first picture on the graphics card also opens it)
    for _ in 0..3 {
        let t = std::time::Instant::now();
        rgb = paint_pulls([0.2, 0.11, 0.09], &pulls, &linen);
        println!("{} pulls laid and lit in {:.1} ms", pulls.len(), t.elapsed().as_secs_f64() * 1e3);
    }
    if let Some(Err(e)) = image::RgbImage::from_raw(w as u32, h as u32, rgb).map(|im| im.save(&out)) {
        eprintln!("could not write {out}: {e}");
    }
}
