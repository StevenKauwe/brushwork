use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use brushwork_program::{Program, render, render_with};
use image::imageops;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn command(args: &[&Path]) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_brushwork-program")).args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

fn directory(test: &str) -> PathBuf {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("brushwork-program-{test}-{}-{now}", std::process::id()));
    fs::create_dir(&path).unwrap();
    path
}

#[test]
fn render_expand_reveal_passes_and_sheet() {
    let dir = directory("cli");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/example.json");
    let (out, passes, reveal) = (dir.join("out.png"), dir.join("passes"), dir.join("reveal"));
    let output =
        command(&[Path::new("render"), &source, &out, Path::new("--passes"), &passes, Path::new("--reveal"), &reveal, Path::new("--frames"), Path::new("7")]);
    assert_eq!(std::str::from_utf8(&output).unwrap().lines().count(), 1);
    let stats: Value = serde_json::from_slice(&output).unwrap();
    let img = image::open(&out).unwrap();
    assert_eq!(img.color(), image::ColorType::Rgb8);
    let img = img.into_rgb8();
    assert_eq!(img.dimensions(), (144, 96));
    assert_eq!((stats["width"].as_u64(), stats["height"].as_u64()), (Some(144), Some(96)));
    assert_eq!(stats["target"], env!("TARGET"));
    assert_eq!(stats["rgb_sha256"], format!("{:x}", Sha256::digest(img.as_raw())));
    assert!(stats["render_ms"].as_f64().unwrap() >= 0.);

    let program = Program::from_json(&fs::read_to_string(&source).unwrap()).unwrap();
    let mut steps = Vec::new();
    let mut ends = Vec::new();
    let r = render_with(&program, Some(1), &mut |f| {
        if f.after_pass.is_some() {
            ends.push(f.rgb);
        } else {
            steps.push(f.rgb);
        }
    })
    .unwrap();
    assert_eq!(stats["brushstrokes"], r.brushstrokes);
    assert_eq!(stats["pieces"], r.pieces);
    assert_eq!(stats["passes"], r.passes);
    assert_eq!(r.rgb, *img.as_raw());
    assert_eq!(fs::read_dir(&passes).unwrap().count(), 2);
    for (i, name) in ["01-water.png", "02-reeds.png"].iter().enumerate() {
        assert_eq!(image::open(passes.join(name)).unwrap().into_rgb8().into_raw(), ends[i]);
    }
    assert_eq!(fs::read_dir(&reveal).unwrap().count(), 7);
    for k in 1..=7 {
        let at = (k * steps.len()).div_ceil(7) - 1;
        assert_eq!(image::open(reveal.join(format!("frame-{k:03}.png"))).unwrap().into_rgb8().into_raw(), steps[at]);
    }
    let expanded = command(&[Path::new("expand"), &source]);
    assert!(std::str::from_utf8(&expanded).unwrap().lines().count() > 1);
    assert_eq!(render(&Program::from_json(std::str::from_utf8(&expanded).unwrap()).unwrap()).unwrap().rgb, r.rgb);

    let sheet = dir.join("sheet.png");
    command(&[Path::new("sheet"), &source, &sheet, Path::new("--height"), Path::new("48")]);
    let sheet = image::open(&sheet).unwrap().into_rgb8();
    assert_eq!(sheet.dimensions(), (152, 48));
    for y in 0..48 {
        for x in 72..80 {
            assert_eq!(sheet.get_pixel(x, y).0, [217, 210, 192]);
        }
    }
    for (i, data) in ends.into_iter().enumerate() {
        let full = image::RgbImage::from_raw(144, 96, data).unwrap();
        let expected = imageops::resize(&full, 72, 48, imageops::FilterType::Triangle);
        assert_eq!(imageops::crop_imm(&sheet, 80 * i as u32, 0, 72, 48).to_image(), expected);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn empty_painting_and_more_frames_than_strokes() {
    let dir = directory("frames");
    let source = dir.join("program.json");
    let out = dir.join("final.png");
    for (name, items) in [("zero", "[]"), ("one", r##"[{"stroke":{"seed":1,"tool":"flat","color":"#000000","width":3,"path":[[0,5],[14,5]]}}]"##)] {
        fs::write(
            &source,
            format!(
                r##"{{"format":"brushwork-program/1","canvas":{{"width":16,"height":16,"ground":"#acbdef"}},"passes":[{{"name":"paint","items":{items}}}]}}"##
            ),
        )
        .unwrap();
        let reveal = dir.join(name);
        command(&[Path::new("render"), &source, &out, Path::new("--reveal"), &reveal, Path::new("--frames"), Path::new("3")]);
        let expected = fs::read(&out).unwrap();
        for k in 1..=3 {
            assert_eq!(fs::read(reveal.join(format!("frame-{k:03}.png"))).unwrap(), expected);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn lint_advises_and_exits_zero() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/example.json");
    let text = String::from_utf8(command(&[Path::new("lint"), &source])).unwrap();
    assert!(text.starts_with("thickness: lights/darks "), "{text}");
    let json: Value =
        serde_json::from_slice(&command(&[Path::new("lint"), &source, Path::new("--focus"), Path::new("0,0,72,96"), Path::new("--json")])).unwrap();
    assert!(json["findings"].is_array());
    assert!(json["thickness"]["focus_over_rest"].as_f64().unwrap() > 0.);
}
