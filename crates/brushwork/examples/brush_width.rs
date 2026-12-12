//! Brush-width practice using real strokes from the oil painter. No changes to the renderer.
//! cargo run --locked -p brushwork --release --example brush_width -- target/brush-width

use brushwork::{Painting, Sweep, Tool, Width, lessons::review_sweep, sweep_path};
use std::{error::Error, path::PathBuf};

const W: usize = 768;
const H: usize = 200;
const PATH: [[f32; 2]; 15] = [
    [44., 139.],
    [91., 143.],
    [138., 144.],
    [185., 140.],
    [232., 131.],
    [279., 121.],
    [326., 110.],
    [373., 99.],
    [420., 88.],
    [467., 78.],
    [514., 70.],
    [561., 64.],
    [608., 63.],
    [655., 66.],
    [702., 72.],
];

const EASED: [f32; 14] = [21., 28., 33., 38., 41., 39., 35., 33., 36., 39., 38., 34., 28., 21.];

fn main() -> Result<(), Box<dyn Error>> {
    let out = std::env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("target/brush-width"));
    std::fs::create_dir_all(&out)?;
    let mut pinch = EASED;
    pinch[7] = 11.;
    let mut rhythm = pinch;
    rhythm[4] = 12.;
    rhythm[10] = 11.;
    for (label, widths) in [("before", pinch), ("after", EASED), ("rhythm", rhythm)] {
        let width = |i, _dir| widths[i];
        let ink = [0.14, 0.34, 0.30];
        let sweep = Sweep { alt: [0.34, 0.51, 0.43], load: 1.28, ..Sweep::new(Tool::Flat, Width::By(&width), ink, 41) };
        let strokes = sweep_path(&PATH, &sweep);
        println!("{label}:");
        let mut findings = review_sweep(&strokes).peekable();
        if findings.peek().is_none() {
            println!("  No isolated width reversals.");
        }
        for note in findings {
            println!("  {note}");
        }

        // Exactly the plan that was reviewed is painted. Nothing is smoothed or changed by the review.
        let mut p = Painting::with_size(W, H, [0.95, 0.92, 0.85]);
        for stroke in &strokes {
            p.stroke(stroke, None);
        }
        image::save_buffer(out.join(format!("width-{label}.png")), &p.lit(), W as u32, H as u32, image::ColorType::Rgb8)?;
    }
    Ok(())
}
