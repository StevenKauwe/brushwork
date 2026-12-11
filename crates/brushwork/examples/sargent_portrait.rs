//! At the studio window: one original portrait, painted in three cumulative passes.
//! cargo run --locked -p brushwork --release --example sargent_portrait -- target/sargent-portrait
//! The reference and rendition choices are explained in docs/sargent-portrait.md.

use std::{error::Error, path::PathBuf};

use brushwork::{Nib, Painting, Picked, Sweep, Tool, Width, sweep_path};
use brushwork_kit::ring_pts;
use image::RgbImage;

const W: usize = 560;
const H: usize = 720;
type Point = [f32; 2];

#[derive(Clone, Copy)]
struct Brush {
    tool: Tool,
    load: f32,
    opacity: f32,
    pickup: f32,
}

const GROUND: Brush = Brush { tool: Tool::Flat, load: 0.28, opacity: 0.88, pickup: 0.22 };
const MASS: Brush = Brush { tool: Tool::Filbert, load: 0.40, opacity: 1.0, pickup: 0.0 };
const PLANE: Brush = Brush { tool: Tool::Filbert, load: 1.10, opacity: 0.90, pickup: 0.44 };
const TURN: Brush = Brush { tool: Tool::Filbert, load: 0.86, opacity: 0.65, pickup: 1.10 };
const SKIM: Brush = Brush { tool: Tool::Flat, load: 0.58, opacity: 0.54, pickup: 0.60 };
const ACCENT: Brush = Brush { tool: Tool::Round, load: 1.34, opacity: 0.94, pickup: 0.0 };

fn rgb(hex: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((hex >> shift) & 255) as f32 / 255.0)
}

/// Authored shape, not a contour inferred from an image. This only bounds the lay-in
/// and the major face planes; actual stroke ends, texture, and the final edge edits
/// are produced by Brushwork.
struct Region {
    coverage: Vec<f32>,
}

impl Region {
    fn new(knots: &[Point], feather: f32) -> Self {
        let wide_knots: Vec<_> = knots.iter().map(|p| p.map(f64::from)).collect();
        let path: Vec<_> = ring_pts(&wide_knots, 5).into_iter().map(|p| p.map(|n| n as f32)).collect();
        let edges: Vec<_> = path.iter().zip(path.iter().cycle().skip(1)).collect();
        let x_min = (path.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min) - feather).max(0.) as usize;
        let x_max = ((path.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max) + feather).ceil() as usize).min(W);
        let y_min = (path.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min) - feather).max(0.) as usize;
        let y_max = ((path.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max) + feather).ceil() as usize).min(H);
        let mut coverage = vec![0.0; W * H];
        for y in y_min..y_max {
            for x in x_min..x_max {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let mut inside = false;
                let mut distance_sq = f32::INFINITY;
                for (a, b) in &edges {
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    if (a[1] > py) != (b[1] > py) && px < a[0] + dx * (py - a[1]) / dy {
                        inside = !inside;
                    }
                    let (ux, uy) = (px - a[0], py - a[1]);
                    let segment = dx * dx + dy * dy;
                    let t = if segment > 0.0 { ((ux * dx + uy * dy) / segment).clamp(0., 1.) } else { 0. };
                    distance_sq = distance_sq.min((ux - t * dx).powi(2) + (uy - t * dy).powi(2));
                }
                let d = distance_sq.sqrt() * if inside { 1. } else { -1. };
                let t = (0.5 + d / (2.0 * feather)).clamp(0., 1.);
                coverage[y * W + x] = t * t * (3. - 2. * t);
            }
        }
        Self { coverage }
    }

    fn mask(&self) -> (&[f32], [i32; 2], [usize; 2]) {
        (&self.coverage, [0, 0], [W, H])
    }
}

struct Mark<'a> {
    path: &'a [Point],
    width: Width<'a>,
    color: u32,
    companion: u32,
}

impl<'a> Mark<'a> {
    fn even(path: &'a [Point], width: f32, color: u32, companion: u32) -> Self {
        Self { path, width: Width::Even(width), color, companion }
    }

    fn tapered(path: &'a [Point], widths: &'a [f32], color: u32, companion: u32) -> Self {
        Self { path, width: Width::Points(widths), color, companion }
    }

    fn chisel(path: &'a [Point], width: f32, angle: f32, color: u32, companion: u32) -> Self {
        Self { path, width: Width::Nib(Nib { width, angle, edge: 0.22 }), color, companion }
    }
}

struct Study {
    paint: Painting,
    next: u32,
}

impl Study {
    fn new() -> Self {
        let mut paint = Painting::with_size(W, H, rgb(0x54564a));
        paint.varnish = 1.0;
        Self { paint, next: 0x9a27 }
    }

    fn marks(&mut self, brush: Brush, region: Option<&Region>, marks: &[Mark<'_>]) {
        for mark in marks {
            let base = rgb(mark.color);
            let neighbor = rgb(mark.companion);
            // Here the painter chooses what the brush carries from the adjacent plane.
            // Painting::with_size does not read painted pixels as a physical wet palette.
            let carried = |t: f32| std::array::from_fn(|k| base[k] + (neighbor[k] - base[k]) * t);
            let paint = Sweep {
                alt: std::array::from_fn(|k| base[k] + 0.35 * (neighbor[k] - base[k])),
                picked: Picked::Along(&carried),
                load: brush.load,
                opacity: brush.opacity,
                pickup: brush.pickup,
                ..Sweep::new(brush.tool, mark.width, base, self.next)
            };
            for s in sweep_path(mark.path, &paint) {
                self.paint.stroke(&s, region.map(Region::mask));
            }
            self.next += 1;
        }
    }

    fn image(&self) -> Result<RgbImage, Box<dyn Error>> {
        RgbImage::from_raw(W as u32, H as u32, self.paint.lit()).ok_or_else(|| "unexpected portrait dimensions".into())
    }
}

struct Sitter {
    coat: Region,
    hair: Region,
    neck: Region,
    face: Region,
}

impl Sitter {
    fn new() -> Self {
        Self {
            coat: Region::new(
                &[
                    [76., 758.],
                    [81., 647.],
                    [113., 551.],
                    [169., 492.],
                    [226., 475.],
                    [296., 446.],
                    [341., 413.],
                    [413., 434.],
                    [470., 469.],
                    [523., 527.],
                    [563., 676.],
                    [582., 760.],
                ],
                11.,
            ),
            hair: Region::new(
                &[
                    [241., 237.],
                    [235., 197.],
                    [251., 144.],
                    [284., 109.],
                    [333., 94.],
                    [384., 104.],
                    [414., 131.],
                    [433., 169.],
                    [437., 206.],
                    [459., 212.],
                    [479., 231.],
                    [482., 257.],
                    [469., 285.],
                    [442., 299.],
                    [427., 316.],
                    [410., 351.],
                    [377., 359.],
                    [345., 322.],
                    [317., 274.],
                    [273., 235.],
                ],
                9.,
            ),
            neck: Region::new(
                &[
                    [265., 341.],
                    [310., 323.],
                    [364., 294.],
                    [404., 290.],
                    [388., 347.],
                    [391., 390.],
                    [419., 432.],
                    [395., 465.],
                    [338., 507.],
                    [279., 474.],
                    [284., 426.],
                    [272., 382.],
                ],
                5.,
            ),
            face: Region::new(
                &[
                    [262., 151.],
                    [295., 133.],
                    [336., 137.],
                    [366., 157.],
                    [383., 207.],
                    [385., 254.],
                    [370., 291.],
                    [354., 330.],
                    [329., 359.],
                    [292., 386.],
                    [260., 392.],
                    [234., 379.],
                    [227., 361.],
                    [228., 344.],
                    [219., 334.],
                    [228., 323.],
                    [219., 315.],
                    [224., 305.],
                    [206., 303.],
                    [196., 297.],
                    [203., 283.],
                    [219., 266.],
                    [228., 247.],
                    [230., 224.],
                    [232., 198.],
                    [240., 172.],
                ],
                2.4,
            ),
        }
    }
}

fn lay_in(s: &mut Study, sitter: &Sitter) {
    s.marks(
        GROUND,
        None,
        &[
            Mark::even(&[[-390., 2.], [810., 220.]], 362., 0x62634d, 0x695f4b),
            Mark::even(&[[-361., 287.], [764., 141.]], 283., 0x66674f, 0x555d4c),
            Mark::even(&[[-308., 467.], [795., 294.]], 281., 0x555c4c, 0x504b41),
            Mark::even(&[[383., -374.], [600., 945.]], 272., 0x514b41, 0x4f4a40),
            Mark::even(&[[-341., 671.], [821., 495.]], 333., 0x4d4d42, 0x41413a),
            Mark::even(&[[-308., 723.], [840., 649.]], 198., 0x49443b, 0x424138),
        ],
    );
    s.marks(
        MASS,
        Some(&sitter.coat),
        &[Mark::even(&[[99., 390.], [501., 857.]], 470., 0x31433f, 0x37483f), Mark::even(&[[24., 750.], [344., 439.]], 172., 0x3f5551, 0x334741)],
    );
    s.marks(
        MASS,
        Some(&sitter.neck),
        &[Mark::even(&[[307., 229.], [341., 599.]], 262., 0x875d4f, 0x926654), Mark::even(&[[371., 300.], [397., 505.]], 89., 0x714e43, 0x805647)],
    );
    s.marks(MASS, Some(&sitter.hair), &[Mark::even(&[[273., -45.], [447., 434.]], 370., 0x463930, 0x514037)]);
    s.marks(
        MASS,
        Some(&sitter.face),
        &[
            Mark::even(&[[266., 21.], [319., 473.]], 322., 0xb47e62, 0xbc8769),
            Mark::even(&[[211., 92.], [235., 425.]], 144., 0xcb9673, 0xbf8769),
            Mark::even(&[[368., 84.], [335., 406.]], 122., 0x9e6d59, 0xad745f),
        ],
    );
}

fn turn_planes(s: &mut Study, sitter: &Sitter) {
    s.marks(
        PLANE,
        Some(&sitter.coat),
        &[
            Mark::even(&[[96., 644.], [234., 506.]], 114., 0x58746d, 0x485f56),
            Mark::even(&[[56., 743.], [193., 600.]], 86., 0x4a665e, 0x5a766c),
            Mark::even(&[[208., 495.], [253., 746.]], 96., 0x415952, 0x344842),
            Mark::even(&[[427., 430.], [480., 730.]], 107., 0x40564e, 0x4d5548),
            Mark::even(&[[393., 511.], [343., 789.]], 68., 0x4c6157, 0x405349),
            Mark::even(&[[300., 541.], [317., 759.]], 58., 0x2b403a, 0x3e5045),
        ],
    );
    s.marks(
        SKIM,
        Some(&sitter.coat),
        &[
            Mark::chisel(&[[97., 603.], [142., 556.], [203., 521.]], 49., -0.10, 0x718579, 0x587267),
            Mark::chisel(&[[151., 740.], [199., 698.], [226., 649.]], 52., 0.45, 0x708779, 0x4d665c),
            Mark::even(&[[401., 561.], [368., 684.]], 41., 0x68776b, 0x4b6559),
            Mark::even(&[[228., 595.], [271., 720.]], 28., 0x586f64, 0x476257),
            Mark::even(&[[498., 568.], [539., 761.]], 53., 0x55564a, 0x3d4a40),
        ],
    );
    s.marks(
        TURN,
        Some(&sitter.neck),
        &[
            Mark::even(&[[292., 337.], [313., 495.]], 95., 0xad7a5d, 0x87594a),
            Mark::even(&[[347., 331.], [308., 438.]], 85., 0x835748, 0x68463d),
            Mark::even(&[[371., 308.], [371., 449.]], 77., 0x60443c, 0x825646),
            Mark::even(&[[294., 386.], [318., 455.]], 57., 0xc18b66, 0x96694e),
        ],
    );
    s.marks(
        TURN,
        Some(&sitter.hair),
        &[
            Mark::even(&[[247., 165.], [359., 101.]], 59., 0x6b5442, 0x554339),
            Mark::even(&[[282., 165.], [411., 133.]], 68., 0x5a4739, 0x483b31),
            Mark::even(&[[314., 105.], [369., 109.], [413., 146.]], 26., 0x796149, 0x634d3c),
            Mark::tapered(&[[376., 167.], [422., 221.], [409., 328.]], &[32., 45., 30.], 0x483a33, 0x5c463a),
            Mark::tapered(&[[435., 216.], [460., 236.], [454., 282.]], &[28., 35., 24.], 0x5d4a3c, 0x493a31),
            Mark::even(&[[389., 143.], [423., 191.]], 17., 0x755d47, 0x604937),
        ],
    );
    s.marks(
        TURN,
        Some(&sitter.face),
        &[
            Mark::even(&[[247., 145.], [253., 231.]], 89., 0xe2b184, 0xcc9670),
            Mark::even(&[[292., 150.], [286., 235.]], 90., 0xd9a680, 0xbd875f),
            Mark::even(&[[361., 169.], [332., 363.]], 103., 0x8c6258, 0xb27c63),
            Mark::even(&[[306., 222.], [252., 273.]], 56., 0x966a53, 0xb68163),
            Mark::even(&[[277., 299.], [293., 346.]], 64., 0xb17b61, 0xa97159),
            Mark::even(&[[287., 341.], [236., 380.]], 46., 0xd09a75, 0xb27963),
            Mark::even(&[[344., 299.], [277., 385.]], 43., 0x9e6954, 0xa56e56),
        ],
    );
    s.marks(
        PLANE,
        Some(&sitter.face),
        &[
            // Loaded wide pull into a neighboring half-tone, not a line around the nose or jaw.
            Mark::even(&[[235., 282.], [320., 306.]], 72., 0xd9a380, 0xa57059),
            Mark::even(&[[243., 230.], [207., 295.]], 35., 0xe4b18a, 0xc88f6d),
            Mark::even(&[[220., 307.], [259., 313.]], 35., 0xc7926e, 0xb17a61),
            Mark::even(&[[230., 351.], [265., 364.]], 40., 0xd6a17d, 0xb98062),
        ],
    );
    // Hair-cuts across the forehead; dark neighboring ground crosses the back of the coat.
    s.marks(
        TURN,
        None,
        &[
            Mark::tapered(&[[241., 191.], [256., 169.], [277., 153.]], &[16., 24., 17.], 0x84674f, 0xc19771),
            Mark::tapered(&[[273., 150.], [304., 146.], [343., 169.], [373., 204.]], &[12., 19., 32., 16.], 0x5a4739, 0xa5795b),
            Mark::even(&[[505., 507.], [565., 795.]], 105., 0x4d4d42, 0x3d5044),
        ],
    );
    // A muted sash under the throat. The face of the fabric and the lit edge are separate pulls.
    s.marks(
        PLANE,
        None,
        &[Mark::even(&[[263., 435.], [359., 517.]], 61., 0x8b4b3d, 0x5d4235), Mark::even(&[[414., 423.], [345., 521.]], 53., 0x714537, 0x554034)],
    );
    s.marks(
        SKIM,
        None,
        &[Mark::chisel(&[[264., 439.], [338., 481.]], 34., 1.90, 0xb57256, 0xbc8260), Mark::even(&[[333., 488.], [380., 566.]], 28., 0x86503f, 0x9b5544)],
    );
}

fn place_accents(s: &mut Study, sitter: &Sitter) {
    s.marks(
        TURN,
        Some(&sitter.face),
        &[
            Mark::even(&[[243., 238.], [259., 231.], [280., 235.]], 17., 0x75503e, 0xa47555),
            Mark::even(&[[248., 256.], [264., 250.], [282., 254.]], 18., 0x8a5d48, 0xca906e),
            Mark::even(&[[366., 255.], [355., 305.]], 38., 0xbc835f, 0x9a684f),
            Mark::even(&[[353., 269.], [350., 284.], [343., 290.]], 14., 0x8d5a49, 0xb27957),
            Mark::even(&[[218., 306.], [229., 302.], [240., 305.]], 13., 0x8b5443, 0xa87054),
            Mark::even(&[[221., 327.], [235., 327.], [246., 333.]], 10., 0xa76350, 0xbd8063),
            Mark::even(&[[229., 346.], [243., 346.], [259., 342.]], 14., 0xbd826a, 0xa36150),
        ],
    );
    s.marks(
        TURN,
        Some(&sitter.face),
        &[
            Mark::even(&[[260., 189.], [281., 208.]], 24., 0xdfad88, 0xcf9b78),
            Mark::even(&[[265., 267.], [291., 284.]], 26., 0xdaa885, 0xb97e67),
            Mark::even(&[[252., 293.], [292., 314.]], 31., 0xc38d73, 0xa76c55),
            Mark::even(&[[342., 286.], [309., 336.]], 35., 0xa8735a, 0xa3725f),
            Mark::even(&[[245., 318.], [254., 332.]], 13., 0xba7e62, 0xa46b58),
            Mark::even(&[[361., 264.], [363., 274.], [357., 287.]], 12., 0xc68f70, 0xaa765a),
        ],
    );
    s.marks(
        ACCENT,
        Some(&sitter.face),
        &[
            Mark::tapered(&[[244., 250.], [255., 247.], [268., 251.], [280., 254.]], &[3., 6., 4., 1.], 0x48372f, 0x6b4937),
            Mark::tapered(&[[247., 254.], [254., 256.], [266., 256.]], &[3., 6., 2.], 0xc6ae8d, 0xaf825f),
            Mark::even(&[[253., 250.], [255., 256.]], 6., 0x42342c, 0x5f4735),
            Mark::even(&[[247., 250.], [252., 251.]], 3.2, 0xe0c09c, 0xc39672),
            Mark::tapered(&[[219., 296.], [228., 298.], [234., 300.]], &[2., 7., 2.], 0x673f34, 0x9b5f4a),
            Mark::tapered(&[[224., 332.], [235., 333.], [243., 334.], [251., 330.]], &[4., 6., 5., 2.], 0x693e34, 0xb77558),
            Mark::even(&[[232., 339.], [240., 340.], [247., 339.]], 4.5, 0xd39576, 0xb97a5d),
            Mark::even(&[[222., 276.], [217., 283.], [211., 290.]], 7., 0xf1c69b, 0xe2aa7a),
            Mark::even(&[[240., 354.], [250., 355.], [257., 353.]], 5., 0xeab88c, 0xc58a6a),
        ],
    );

    s.marks(
        SKIM,
        None,
        &[
            Mark::even(&[[253., 174.], [269., 158.], [292., 141.]], 13., 0x8e7259, 0x674b36),
            Mark::even(&[[286., 143.], [319., 126.], [356., 130.]], 17., 0x8a6b4f, 0x624b38),
            Mark::even(&[[293., 123.], [325., 114.], [355., 113.]], 13., 0x867057, 0x6a523f),
            Mark::even(&[[362., 127.], [387., 139.], [409., 161.]], 13., 0x725a46, 0x594638),
            Mark::even(&[[379., 177.], [400., 199.], [410., 221.]], 12., 0x81634c, 0x604735),
            Mark::even(&[[424., 231.], [440., 247.], [437., 270.]], 13., 0x6b5442, 0x483b30),
            Mark::even(&[[151., 576.], [179., 550.], [208., 536.]], 20., 0x839487, 0x6d8a7a),
        ],
    );
    s.marks(
        ACCENT,
        None,
        &[
            Mark::even(&[[282., 452.], [291., 457.], [307., 468.]], 6., 0xbf7b5c, 0xa4624b),
            Mark::even(&[[165., 560.], [178., 550.], [187., 547.]], 3., 0x8d9a8a, 0x748675),
        ],
    );
}

fn render() -> Result<[RgbImage; 3], Box<dyn Error>> {
    let sitter = Sitter::new();
    let mut study = Study::new();
    lay_in(&mut study, &sitter);
    let masses = study.image()?;
    turn_planes(&mut study, &sitter);
    let planes = study.image()?;
    place_accents(&mut study, &sitter);
    Ok([masses, planes, study.image()?])
}

fn main() -> Result<(), Box<dyn Error>> {
    let out = std::env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("target/sargent-portrait"));
    std::fs::create_dir_all(&out)?;
    for (name, painting) in ["01-masses", "02-planes", "03-accents"].into_iter().zip(render()?) {
        painting.save(out.join(format!("sargent-{name}.png")))?;
    }
    Ok(())
}
