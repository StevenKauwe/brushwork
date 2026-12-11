mod figure;
mod figure_sheet;

use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    Error, Focus, Program,
    color::{Palette, bytes},
    figure::Construction,
    lint::lint,
    render::render_frames,
};
use image::{ColorType, ImageFormat, RgbImage, imageops};
use sha2::{Digest, Sha256};

type CliResult = Result<(), Box<dyn std::error::Error>>;

const USAGE: &str = "usage: brushwork-program render <program.json> <out.png> [--passes <dir>] [--reveal <dir> --frames N]\n       brushwork-program expand <program.json>\n       brushwork-program sheet <program.json> <out.png> [--height H]\n       brushwork-program lint <program.json> [--focus <region> | --focus x0,y0,x1,y1] [--json]\n       brushwork-program figure <program.json> [--json] [--sheet <out.png> [--under <image>] [--crop x0,y0,x1,y1] [--zoom N]] [--painted <image>] [--drawn <points.json>]";

fn positive(s: &OsString, flag: &str) -> Result<usize, Error> {
    s.to_str().and_then(|v| v.parse().ok()).filter(|&n| n > 0).ok_or_else(|| Error::at(flag, "expected a positive integer"))
}

fn png(path: &Path, rgb: &[u8], width: u32, height: u32) -> Result<(), Error> {
    image::save_buffer_with_format(path, rgb, width, height, ColorType::Rgb8, ImageFormat::Png).map_err(|e| Error::at(&path.display().to_string(), e))
}

pub fn run_cli() -> CliResult {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [cmd, input, rest @ ..] = &args[..] else {
        return Err(USAGE.into());
    };
    let program = Program::from_json(&fs::read_to_string(input)?)?;
    match (cmd.to_str(), rest) {
        (Some("expand"), []) => println!("{}", serde_json::to_string_pretty(&program.expanded_program())?),
        (Some("render"), [out, options @ ..]) => render_png(&program, Path::new(out), options)?,
        (Some("sheet"), [out]) => sheet(&program, Path::new(out), 240)?,
        (Some("sheet"), [out, flag, height]) if flag == "--height" => sheet(&program, Path::new(out), u32::try_from(positive(height, "--height")?)?)?,
        (Some("lint"), options) => lint_program(&program, options)?,
        (Some("figure"), options) => figure::run(&program, options)?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

// The kth frame is due at ceil(k * total / frames). Multiple frames may share a stroke.
fn frames_due(laid: usize, total: usize, frames: usize) -> usize {
    ((laid as u128 * frames as u128) / total as u128) as usize
}

fn render_png(p: &Program, out: &Path, options: &[OsString]) -> CliResult {
    let (mut passes, mut reveal, mut frames) = (None, None, None);
    for pair in options.chunks(2) {
        let [flag, value] = pair else {
            return Err(USAGE.into());
        };
        match flag.to_str() {
            Some("--passes") if passes.is_none() => passes = Some(PathBuf::from(value)),
            Some("--reveal") if reveal.is_none() => reveal = Some(PathBuf::from(value)),
            Some("--frames") if frames.is_none() => frames = Some(positive(value, "--frames")?),
            _ => return Err(USAGE.into()),
        }
    }
    if reveal.is_some() != frames.is_some() {
        return Err("--reveal and --frames must be used together".into());
    }
    for dir in [&passes, &reveal].into_iter().flatten() {
        fs::create_dir_all(dir)?;
    }
    let frames = frames.unwrap_or(0);
    let (w, h) = (p.canvas.width as u32, p.canvas.height as u32);
    let (mut pass, mut written) = (0, 0);
    let mut reveal_through = |due, rgb: &[u8]| -> Result<(), Error> {
        if let Some(dir) = &reveal {
            while written < due {
                written += 1;
                png(&dir.join(format!("frame-{written:03}.png")), rgb, w, h)?;
            }
        }
        Ok(())
    };
    let result = render_frames(
        p,
        passes.is_some(),
        |laid, total| frames > 0 && frames_due(laid, total, frames) != frames_due(laid - 1, total, frames),
        |frame, total| {
            if let Some(name) = frame.after_pass {
                if let Some(dir) = &passes {
                    pass += 1;
                    let name = name.replace(|c: char| c == '/' || c == '\\' || c.is_control(), "_");
                    png(&dir.join(format!("{pass:02}-{name}.png")), &frame.rgb, w, h)?;
                }
            } else {
                reveal_through(frames_due(frame.strokes_laid, total, frames), &frame.rgb)?;
            }
            Ok(())
        },
    )?;
    if result.brushstrokes == 0 {
        reveal_through(frames, &result.rgb)?;
    }
    png(out, &result.rgb, w, h)?;
    println!(
        "{}",
        serde_json::json!({
            "brushstrokes": result.brushstrokes, "pieces": result.pieces, "passes": result.passes, "render_ms": result.ms,
            "width": w, "height": h, "rgb_sha256": format!("{:x}", Sha256::digest(&result.rgb)), "target": env!("TARGET")
        })
    );
    Ok(())
}

fn sheet(p: &Program, out: &Path, height: u32) -> CliResult {
    let count = u64::try_from(p.passes.len())?;
    if count == 0 {
        return Err("sheet needs at least one pass".into());
    }
    let (w, h) = (p.canvas.width as u32, p.canvas.height as u32);
    let thumb = ((u64::from(w) * u64::from(height) + u64::from(h) / 2) / u64::from(h)).max(1);
    let width = count.checked_mul(thumb + 8).and_then(|n| n.checked_sub(8)).and_then(|n| u32::try_from(n).ok()).ok_or("sheet width is too large")?;
    let thumb = thumb as u32;
    let ground = bytes(Palette::new(&Construction::new(p)?.palette).color(&p.canvas.ground, "canvas.ground")?);
    let len = (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(3)).ok_or("sheet is too large")?;
    let mut data = Vec::new();
    data.try_reserve_exact(len)?;
    for _ in 0..len / 3 {
        data.extend_from_slice(&ground);
    }
    let mut sheet = RgbImage::from_raw(width, height, data).ok_or("invalid sheet dimensions")?;
    let mut x = 0i64;
    render_frames(
        p,
        true,
        |_, _| false,
        |frame, _| {
            let full = RgbImage::from_raw(w, h, frame.rgb).ok_or_else(|| Error::at("sheet", "invalid frame dimensions"))?;
            let scaled = imageops::resize(&full, thumb, height, imageops::FilterType::Triangle);
            imageops::replace(&mut sheet, &scaled, x, 0);
            x += i64::from(thumb) + 8;
            Ok(())
        },
    )?;
    png(out, &sheet, width, height)?;
    Ok(())
}

fn focus(value: &OsString) -> Result<Focus, Error> {
    let text = value.to_str().ok_or_else(|| Error::at("--focus", "expected a region name or x0,y0,x1,y1"))?;
    let numbers: Vec<f32> = text.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    match numbers[..] {
        [x0, y0, x1, y1] if text.split(',').count() == 4 && x0 < x1 && y0 < y1 => Ok(Focus::Box([x0, y0, x1, y1])),
        _ if text.contains(',') => Err(Error::at("--focus", "expected x0,y0,x1,y1 with x0 < x1 and y0 < y1")),
        _ => Ok(Focus::Region(text.to_owned())),
    }
}

// Advice only: the lint reports and exits 0 whatever it finds.
fn lint_program(p: &Program, options: &[OsString]) -> CliResult {
    let (mut focus_at, mut json) = (None, false);
    let mut rest = options.iter();
    while let Some(flag) = rest.next() {
        match (flag.to_str(), rest.as_slice().first()) {
            (Some("--focus"), Some(value)) if focus_at.is_none() => {
                focus_at = Some(focus(value)?);
                rest.next();
            }
            (Some("--json"), _) if !json => json = true,
            _ => return Err(USAGE.into()),
        }
    }
    let report = lint(p, focus_at.as_ref())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    let t = &report.thickness;
    match t.focus_over_rest {
        Some(f) => println!("thickness: lights/darks {:.2}, focus/rest {f:.2}", t.light_over_dark),
        None => println!("thickness: lights/darks {:.2}", t.light_over_dark),
    }
    if report.findings.is_empty() {
        println!("no findings");
    }
    for f in &report.findings {
        println!("warning: {} at {} near ({:.0}, {:.0}): {}", f.rule, f.at, f.near[0], f.near[1], f.message);
        println!("  suggested: {}\n  risk: {}\n  see {}", f.fix, f.risk, f.principle);
    }
    Ok(())
}
