use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use image::{ImageFormat, RgbImage};
use impression::{Options, compare, compare_with_diagnostic, coordinate_grid};

const USAGE: &str = "usage: impression compare <reference> <painting> [--view-deg D] [--grid C] [--json <out.json>] [--diag <out.png>]
       impression grid <image> <out.png> --width W [--step S]";

fn read(path: &Path) -> Result<RgbImage, String> {
    Ok(image::open(path).map_err(|e| format!("{}: {e}", path.display()))?.to_rgb8())
}

fn png(image: &RgbImage, path: &Path) -> Result<(), String> {
    image.save_with_format(path, ImageFormat::Png).map_err(|e| format!("{}: {e}", path.display()))
}

fn run(args: &[OsString]) -> Result<(), String> {
    let [command, first, second, rest @ ..] = args else { return Err(USAGE.into()) };
    let (first, second) = (Path::new(first), Path::new(second));
    let (pairs, remainder) = rest.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(format!("missing value for {}\n{USAGE}", remainder[0].to_string_lossy()));
    }
    let integer = |v: &OsString, name: &str| v.to_str().and_then(|s| s.parse::<u32>().ok()).ok_or_else(|| format!("{name} requires an unsigned integer"));
    match command.to_str() {
        Some("compare") => {
            let mut options = Options::default();
            let (mut json, mut diag) = (None, None);
            for [flag, v] in pairs {
                match flag.to_str() {
                    Some("--view-deg") => options.view_deg = v.to_str().and_then(|s| s.parse().ok()).ok_or("--view-deg requires a number")?,
                    Some("--grid") => options.grid = integer(v, "--grid")?,
                    Some("--json") => json = Some(Path::new(v)),
                    Some("--diag") => diag = Some(Path::new(v)),
                    _ => return Err(USAGE.into()),
                }
            }
            let (reference, painting) = (read(first)?, read(second)?);
            let report = if let Some(path) = diag {
                let (report, diagnostic) = compare_with_diagnostic(&reference, &painting, &options)?;
                png(&diagnostic, path)?;
                report
            } else {
                compare(&reference, &painting, &options)?
            };
            let mut output = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
            output.push('\n');
            if let Some(path) = json {
                std::fs::write(path, &output).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            print!("{output}");
        }
        Some("grid") => {
            let mut width = None;
            let mut step = 50;
            for [flag, v] in pairs {
                match flag.to_str() {
                    Some("--width") => width = Some(integer(v, "--width")?),
                    Some("--step") => step = integer(v, "--step")?,
                    _ => return Err(USAGE.into()),
                }
            }
            let width = width.ok_or(USAGE)?;
            png(&coordinate_grid(&read(first)?, width, step)?, second)?;
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&std::env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("impression: {e}");
            ExitCode::FAILURE
        }
    }
}
