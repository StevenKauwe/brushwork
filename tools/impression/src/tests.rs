use std::sync::OnceLock;

use image::{Rgb, RgbImage};

use super::*;

fn srgb(linear: f64) -> u8 {
    let encoded = if linear <= 0.0031308 { 12.92 * linear } else { 1.055 * linear.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0).round() as u8
}

#[test]
fn identity_preserves_all_three_scores_and_has_zero_pixel_difference() {
    let scene = RgbImage::from_fn(93, 71, |x, y| Rgb([(3 * x) as u8, (5 * y) as u8, (x ^ y) as u8]));
    let flat = RgbImage::from_pixel(37, 41, Rgb([140, 120, 80]));
    for image in [scene, flat] {
        let report = compare(&image, &image, &Options::default()).unwrap();
        assert_eq!((report.colour, report.value, report.handling), (1.0, 1.0, 1.0));
        assert_eq!((report.delta_e_mean, report.delta_e_p90, report.lightness_offset), (0.0, 0.0, 0.0));
        assert!(report.cells.iter().all(|c| c.delta_e == 0.0 && c.busy_ratio == 1.0 && c.hints.is_empty()));
    }
}

#[test]
fn optical_mixture_approaches_the_linear_light_average_at_a_distance() {
    let a = [200, 80, 60];
    let b = [60, 120, 200];
    let linear = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    let mixture = std::array::from_fn(|i| srgb((linear(a[i]) + linear(b[i])) / 2.0));
    let flat = RgbImage::from_pixel(512, 512, Rgb(mixture));
    let checks = RgbImage::from_fn(512, 512, |x, y| Rgb(if (x + y).is_multiple_of(2) { a } else { b }));
    let delta_at = |view_deg| compare(&checks, &flat, &Options { view_deg, ..Options::default() }).unwrap().delta_e_mean;
    let as_lab = |v: [u8; 3]| colour::lab(colour::srgb_to_xyz(v.map(f64::from)));
    // Exactly half the pixels have each of the two unfiltered differences.
    let plain = (ciede2000(as_lab(a), as_lab(mixture)) + ciede2000(as_lab(b), as_lab(mixture))) / 2.0;
    let (far, near) = (delta_at(8.0), delta_at(60.0));
    assert!(far < 2.0 && plain > 15.0 && near > far, "far {far}, near {near}, unfiltered {plain}");
}

fn short_strokes() -> RgbImage {
    // Draw at the working resolution so that three pixels span 3/768 of the canvas.
    let (w, h) = (768, 512);
    let mut scene = RgbImage::from_fn(w, h, |x, y| {
        let tone = 9.0 * (f64::from(y) / 98.0).sin() + 8.0 * (f64::from(x) / 148.0).cos();
        Rgb([141.0, 128.0, 107.0].map(|v| (v + tone).round() as u8))
    });
    let mut seed = 0xc93e_0b71_u64;
    let mut random = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as u32
    };
    for _ in 0..950 {
        let (x, y) = (random() % w, random() % h);
        let length = 2 * (6 + random() % 10);
        let thickness = 2 * (1 + random() % 2);
        let angle = f64::from(random()) / f64::from(u32::MAX) * std::f64::consts::TAU;
        let (dy, dx) = angle.sin_cos();
        let change = (10 + random() % 8) as i32 * if random().is_multiple_of(2) { 1 } else { -1 };
        let ink = Rgb(scene.get_pixel(x, y).0.map(|v| (i32::from(v) + change).clamp(0, 255) as u8));
        for k in 0..length {
            for t in 0..thickness {
                let px = x as i32 + (f64::from(k) * dx - f64::from(t) * dy).round() as i32;
                let py = y as i32 + (f64::from(k) * dy + f64::from(t) * dx).round() as i32;
                if (0..w as i32).contains(&px) && (0..h as i32).contains(&py) {
                    scene.put_pixel(px as u32, py as u32, ink);
                }
            }
        }
    }
    scene
}

fn shift_fixture() -> &'static (RgbImage, Report) {
    static FIXTURE: OnceLock<(RgbImage, Report)> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let scene = short_strokes();
        let shifted = RgbImage::from_fn(scene.width(), scene.height(), |x, y| *scene.get_pixel(if x < 3 { 2 - x } else { x - 3 }, y));
        let report = compare(&scene, &shifted, &Options::default()).unwrap();
        (scene, report)
    })
}

#[test]
fn moving_short_strokes_three_pixels_preserves_the_impression() {
    let (_, r) = shift_fixture();
    assert!(r.colour > 0.9 && r.value > 0.9 && r.handling > 0.9, "colour {}, value {}, handling {}", r.colour, r.value, r.handling);
}

#[test]
fn rotating_stripes_changes_the_mark_direction() {
    let baseline = shift_fixture().1.handling;
    let cases = [(768, 30.0, [[150, 128, 117], [147, 129, 128]]), (512, 8.0, [[162, 128, 102], [102, 142, 165]])];
    for (width, view_deg, inks) in cases {
        let ink = |v: u32| Rgb(inks[(v / 2 % 2) as usize]);
        let horizontal = RgbImage::from_fn(width, 512, |_, y| ink(y));
        let vertical = RgbImage::from_fn(width, 512, |x, _| ink(x));
        let r = compare(&horizontal, &vertical, &Options { view_deg, ..Options::default() }).unwrap();
        assert!(r.colour > 0.9 && baseline - r.handling >= 0.2, "colour {}, handling {}, shifted {baseline}", r.colour, r.handling);
        assert!(
            r.cells.iter().all(|c| c.dir_ref.abs() < 1e-8 && (c.dir_paint - 90.0).abs() < 1e-8 && c.hints.iter().any(|hint| hint.contains("marks run at")))
        );
    }
}

#[test]
fn blurring_strokes_reduces_handling_and_gives_a_smoother_hint() {
    let (scene, shift) = shift_fixture();
    let channels = [0, 1, 2].map(|c| {
        let samples: Vec<_> = scene.pixels().map(|p| f64::from(p[c])).collect();
        filter::gaussian(&samples, scene.width() as usize, 4.0)
    });
    let blurred = RgbImage::from_fn(scene.width(), scene.height(), |x, y| {
        let i = (y * scene.width() + x) as usize;
        Rgb(std::array::from_fn(|c| channels[c][i].round() as u8))
    });
    let r = compare(scene, &blurred, &Options::default()).unwrap();
    assert!(r.colour > 0.85 && shift.handling - r.handling >= 0.15, "colour {}, handling {}, shifted {}", r.colour, r.handling, shift.handling);
    assert!(r.cells.iter().any(|c| c.hints.iter().any(|s| s == "smoother")));
}

#[test]
fn inverted_lightness_breaks_the_value_pattern() {
    // Two neutral Lab fields (a* = b* = 0), encoded to RGB8 after inversion.
    let field = |invert| {
        RgbImage::from_fn(256, 192, |x, y| {
            let l = 50.0 + 27.0 * (f64::from(x) / 11.0).cos() + 13.0 * (f64::from(y) / 8.0).sin();
            let l = if invert { 100.0 - l } else { l };
            Rgb([srgb(((l + 16.0) / 116.0).powi(3)); 3])
        })
    };
    let r = compare(&field(false), &field(true), &Options::default()).unwrap();
    assert!(r.value < 0.3, "value {}", r.value);
}

#[test]
fn centre_crop_is_measured_in_original_reference_pixels() {
    let paint = RgbImage::from_pixel(100, 100, Rgb([10, 20, 30]));
    let wide = RgbImage::new(120, 100);
    let error = compare(&wide, &paint, &Options::default()).unwrap_err();
    assert!(error.contains("1.200000") && error.contains("1.000000"));
    let wider = RgbImage::from_fn(103, 100, |x, _| if (1..101).contains(&x) { Rgb([10, 20, 30]) } else { Rgb([255; 3]) });
    let r = compare(&wider, &paint, &Options::default()).unwrap();
    assert_eq!(r.reference_crop, [1, 0, 100, 100]);
    assert_eq!(r.delta_e_mean, 0.0);
}

#[test]
fn exact_area_average_includes_fractional_boundary_pixels() {
    let rows = [[0.0, 0.0, 100.0, 200.0, 200.0], [30.0, 30.0, 130.0, 230.0, 230.0]];
    let small = raster::area_resize([5, 2], [2, 1], |x, y| [rows[y as usize][x as usize]]);
    assert_eq!(small, [[35.0], [195.0]]);
    assert_eq!(raster::fit([1000, 650], 768), [768, 499]);
}

#[test]
fn coordinate_grid_blends_each_dash_once_and_uses_canvas_coordinates() {
    let base = Rgb([100; 3]);
    let image = RgbImage::from_pixel(160, 120, base);
    let grid = coordinate_grid(&image, 160, 50).unwrap();
    assert_eq!(grid.get_pixel(50, 2).0, [50; 3]);
    assert_eq!(grid.get_pixel(50, 6).0, [178; 3]);
    assert_eq!(*grid.get_pixel(51, 2), base);
    assert_eq!(grid.get_pixel(100, 2).0, [50; 3]);
    assert_eq!(grid.get_pixel(101, 2).0, [50; 3]);
    assert_eq!(*grid.get_pixel(102, 2), base);
    assert_eq!(grid.get_pixel(100, 100).0, [178; 3]);

    let ramp = RgbImage::from_fn(4, 3, |x, _| Rgb([(x * 40) as u8; 3]));
    let enlarged = coordinate_grid(&ramp, 8, 50).unwrap();
    assert_eq!(enlarged.dimensions(), (8, 6));
    assert_eq!(enlarged.get_pixel(3, 2).0, [50; 3]);
    let stripes = RgbImage::from_fn(10, 6, |x, _| Rgb([if x == 6 { 200 } else { 0 }; 3]));
    let smaller = coordinate_grid(&stripes, 4, 50).unwrap();
    assert_eq!(smaller.dimensions(), (4, 2));
    // At y=0 a black/white dash covers the whole row. x=2 gets black at 50%.
    assert_eq!(smaller.get_pixel(2, 0).0, [40; 3]);
}

#[test]
fn diagnostic_uses_pixel_differences_and_the_report_ranks_cells() {
    let reference = RgbImage::from_pixel(60, 40, Rgb([20; 3]));
    let painting = RgbImage::from_fn(60, 40, |x, y| if x > 5 && x < 15 && y < 20 { Rgb([250, 166, 70]) } else { Rgb([20; 3]) });
    let (r, diag) = compare_with_diagnostic(&reference, &painting, &Options { grid: 3, view_deg: 360.0 }).unwrap();
    assert_eq!(diag.dimensions(), (204, 40));
    assert_eq!(diag.get_pixel(65, 10).0, [243, 234, 214]); // gap
    assert_eq!(diag.get_pixel(72 + 10, 10).0, [250, 166, 70]);
    assert_eq!(diag.get_pixel(144 + 10, 10).0, [163, 61, 36]);
    assert_eq!(diag.get_pixel(144 + 16, 10).0, [243, 234, 214]); // same cell
    assert_eq!(diag.get_pixel(144 + 20, 10).0, [167, 155, 134]); // grid at 40%
    assert_eq!((r.cells[0].ref_hex.as_str(), r.cells[0].paint_hex.as_str()), ("#141414", "#7c562b"));
    assert!(r.cells[0].hints.iter().any(|s| s == "busier"));
    assert!(r.cells[0].busy_ratio.is_infinite());
    assert!(serde_json::to_value(&r).unwrap()["cells"][0]["busy_ratio"].is_null());
    assert_eq!(r.worst[0], "0,0");
    assert_eq!(r.worst.len(), 5);
}

#[test]
fn broad_gaussian_matches_three_reflected_boxes_even_on_a_small_plane() {
    let (w, h) = (5, 3);
    let plane: Vec<_> = (0..w * h).map(|i| f64::from(i * i)).collect();
    let mirror = |i: i32, n| {
        let j = i.rem_euclid(2 * n);
        j.min(2 * n - 1 - j) as usize
    };
    let mut expected = plane.clone();
    // Kovesi's three odd widths for sigma 16 are 31, 31 and 33.
    for radius in [15, 15, 16] {
        let mut next = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0.0;
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        sum += expected[mirror(y + dy, h) * w as usize + mirror(x + dx, w)];
                    }
                }
                next.push(sum / f64::from((2 * radius + 1).pow(2)));
            }
        }
        expected = next;
    }
    let actual = filter::gaussian(&plane, w as usize, 16.0);
    assert!(actual.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-10));
    assert_eq!(filter::gaussian(&plane, w as usize, 0.49), plane);
}
