//! The same marsh heron in two value arrangements. Only the far bank's wash changes.
//! cargo run --locked -p brushwork --release --example notan -- target/notan

use std::{error::Error, path::PathBuf};

use brushwork::paint_frame;
use brushwork_paint::prelude::*;
use image::{GrayImage, Luma, RgbImage, imageops};

fn shape(r: &mut Rec, tag: &'static str, path: &[P], color: u32, role: Role) {
    r.paint(tag, path, wash(rgb(color)).role(role).no_ink());
}

fn marsh(r: &mut Rec, bank: u32) {
    // Design coordinates are one third of the 1920 × 1080 film frame.
    r.scale(3., 3.);
    r.boil("sky");
    shape(r, "sky", &rect_pts(-20., -20., 680., 400.), 0xE6CDA3, Role::Sky);
    shape(r, "sun", &ell_pts(162., 86., 30., 30., 42, 0.), 0xF7E3A4, Role::Body);

    r.boil("banks");
    let ridge = band_pts(&[[-20., 125.], [65., 102.], [142., 127.], [223., 104.], [322., 65.], [425., 71.], [514., 51.], [579., 57.], [665., 26.]], 250.);
    shape(r, "distant-ridge", &ridge, 0xC7AD91, Role::Background);
    let bank_edge =
        [[-20., 160.], [80., 161.], [153., 146.], [218., 162.], [285., 151.], [330., 112.], [380., 85.], [433., 89.], [515., 78.], [574., 85.], [660., 66.]];
    shape(r, "far-bank", &band_pts(&bank_edge, 253.), bank, Role::Background);

    r.boil("water");
    shape(r, "water", &rect_pts(-20., 228., 680., 152.), 0x9AAEA3, Role::Background);
    for (x, y, len) in [(71., 246., 43.), (109., 255., 73.), (152., 263., 34.), (93., 274., 38.), (183., 281., 17.), (467., 263., 40.), (438., 275., 14.)] {
        shape(r, "glint", &ell_pts(x, y, len / 2., 0.7, 10, 0.), 0xD6C99D, Role::Accent);
    }

    for (x, y, width) in [(298., 293., 18.), (314., 283., 11.)] {
        let ripple = [[x - width, y - 1.], [x - 5., y + 0.7], [x + 5., y + 1.], [x + width, y - 0.5]];
        shape(r, "ripple", &ribbon(&ripple, 1.1, 0.15), 0x667D77, Role::Accent);
    }

    r.boil("heron");
    for line in [[[303., 208.], [305., 237.], [299., 269.], [298., 293.]], [[321., 206.], [318., 237.], [332., 260.], [314., 283.]]] {
        shape(r, "leg", &ribbon(&line, 4., 1.5), 0x423F39, Role::Body);
    }
    let dark = 0x30444A;
    shape(r, "plume", &ribbon(&[[382., 104.], [365., 103.], [347., 107.], [328., 105.]], 4., 0.4), dark, Role::Body);
    // A single silhouette. The bill and wing sit over it, but the throat and belly never depend on an outline.
    let heron = [
        [236., 218.],
        [256., 193.],
        [276., 166.],
        [300., 153.],
        [327., 155.],
        [324., 142.],
        [338., 130.],
        [366., 123.],
        [374., 111.],
        [369., 108.],
        [374., 101.],
        [389., 97.],
        [400., 100.],
        [404., 105.],
        [399., 112.],
        [389., 114.],
        [382., 132.],
        [352., 144.],
        [346., 153.],
        [351., 177.],
        [345., 192.],
        [326., 208.],
        [302., 216.],
        [273., 216.],
    ];
    shape(r, "silhouette", &ring_pts(&heron, 4), dark, Role::Body);
    let wing = [[240., 216.], [266., 180.], [291., 162.], [316., 162.], [325., 171.], [313., 185.], [287., 198.], [260., 210.]];
    shape(r, "folded-wing", &ring_pts(&wing, 4), 0x4D6465, Role::Body);
    for (dx, dy) in [(0., 0.), (7., 3.5)] {
        let feather = [[306. + dx, 174. + dy], [295. + dx, 184. + dy], [265. + dx, 202. + dy]];
        shape(r, "feather", &ribbon(&feather, 1.8, 0.15), 0x607273, Role::Accent);
    }
    shape(r, "bill", &[[397., 103.], [456., 99.], [401., 111.]], 0xAD8146, Role::Accent);
    shape(r, "eye", &ell_pts(391., 104., 1.9, 1.9, 12, 0.), 0xE4B168, Role::Accent);

    r.boil("near-bank");
    let near = [[-20., 273.], [40., 289.], [94., 319.], [159., 325.], [195., 344.], [264., 367.], [330., 386.]];
    shape(r, "near-bank", &band_pts(&near, 402.), 0x343F3D, Role::Body);
    for (x, y, dx, dy) in
        [(10., 302., 60., 83.), (28., 304., 18., 95.), (44., 310., 56., 62.), (70., 322., 19., 75.), (83., 326., 43., 55.), (134., 335., 29., 50.)]
    {
        let stem = [[x, y], [x + dx * 0.3, y - dy * 0.5], [x + dx, y - dy]];
        shape(r, "blade", &ribbon(&stem, 5., 0.3), 0x344641, Role::Body);
    }
}

fn before(r: &mut Rec, _: f64, _: f64) {
    marsh(r, 0x3B4A49);
}
fn after(r: &mut Rec, _: f64, _: f64) {
    marsh(r, 0xB6BEA7);
}

fn main() -> Result<(), Box<dyn Error>> {
    let out = std::env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("target/notan"));
    std::fs::create_dir_all(&out)?;
    // The fixed cutoff is a reading aid for these two thumbnails, not a grading rule or an engine option.
    let mut masses = GrayImage::new(322, 90);
    for (name, shot, x) in [("before", before as brushwork_paint::ShotFn, 0), ("after", after, 162)] {
        let film = Film::new("marsh", 1., vec![Shot::new(0., "marsh", shot)], env!("CARGO_MANIFEST_DIR"));
        let pixels = paint_frame(&film, 0.5, 73);
        let frame = RgbImage::from_raw(W as u32, H as u32, pixels).ok_or("unexpected frame dimensions")?;
        let painting = imageops::resize(&frame, 512, 288, imageops::FilterType::Triangle);
        painting.save(out.join(format!("notan-{name}.png")))?;
        let small = imageops::resize(&frame, 160, 90, imageops::FilterType::Triangle);
        let mut tones = imageops::grayscale(&small);
        for pixel in tones.pixels_mut() {
            *pixel = Luma([if pixel[0] < 128 { 34 } else { 239 }]);
        }
        imageops::replace(&mut masses, &tones, x, 0);
    }
    masses.save(out.join("notan-masses.png"))?;
    Ok(())
}
