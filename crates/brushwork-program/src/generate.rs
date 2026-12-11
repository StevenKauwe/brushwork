use std::ops::Range;

use crate::{
    Brushstroke, Error, StrokeWidth, check_number, check_width,
    color::weights,
    expand::{Names, stroke_limit},
    region::Polygon,
    schema::{Clump, Fill, Generator, Scatter},
};

const MAX_CELLS: u128 = 4_000_000;

// The engine's h32 finalizer. All products in h are modulo 2^32; signed cell
// coordinates contribute their low 32 bits. Each channel has its own final mix.
fn h32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

fn h(seed: u32, i: i64, j: i64, k: u32) -> u32 {
    let along = h32(seed ^ (i as u32).wrapping_mul(0x9E37_79B1));
    let across = h32(along ^ (j as u32).wrapping_mul(0x85EB_CA6B));
    h32(across ^ k.wrapping_mul(0xC2B2_AE35))
}

struct Direction {
    base: f64,
    // Position and unit direction in doubled-angle space.
    anchors: Vec<([f64; 2], [f64; 2])>,
}

impl Direction {
    fn new(g: &Generator, path: &str) -> Result<Self, Error> {
        if let Some(flow) = &g.flow {
            if g.angle.is_some() || flow.is_empty() {
                return Err(Error::at(&format!("{path}.flow"), "flow needs anchors and excludes angle"));
            }
            let mut anchors = Vec::with_capacity(flow.len());
            let mut sum = [0.; 2];
            for (i, &[x, y, angle]) in flow.iter().enumerate() {
                if ![x, y, angle].iter().all(|v| v.is_finite()) {
                    return Err(Error::at(&format!("{path}.flow[{i}]"), "expected a finite anchor"));
                }
                let (sin, cos) = (2. * f64::from(angle).rem_euclid(180.).to_radians()).sin_cos();
                anchors.push(([f64::from(x), f64::from(y)], [cos, sin]));
                sum[0] += cos;
                sum[1] += sin;
            }
            Ok(Self { base: sum[1].atan2(sum[0]) * 0.5, anchors })
        } else {
            let angle = g.angle.unwrap_or(0.);
            check_number(angle, true, &format!("{path}.angle"), "angle must be finite")?;
            Ok(Self { base: f64::from(angle).rem_euclid(360.).to_radians(), anchors: vec![] })
        }
    }

    fn at(&self, [x, y]: [f64; 2]) -> f64 {
        if self.anchors.is_empty() {
            return self.base;
        }
        let mut sum = [0.; 2];
        let mut coincident = [0.; 2];
        let mut on_anchor = false;
        for &([ax, ay], [cos, sin]) in &self.anchors {
            let d2 = (x - ax).powi(2) + (y - ay).powi(2);
            if d2 == 0. {
                on_anchor = true;
                coincident[0] += cos;
                coincident[1] += sin;
            } else {
                sum[0] += cos / d2;
                sum[1] += sin / d2;
            }
        }
        let [cos, sin] = if on_anchor { coincident } else { sum };
        sin.atan2(cos) * 0.5
    }
}

fn colors(g: &Generator, names: &mut Names<'_>, path: &str) -> Result<Vec<(f64, [f32; 3])>, Error> {
    match (&g.color, &g.colors) {
        (Some(c), None) => Ok(vec![(1., names.colors.color(c, &format!("{path}.color"))?)]),
        (None, Some(entries)) => {
            let path = format!("{path}.colors");
            let (scale, _) = weights(entries, &path)?;
            let mut cumulative = 0.;
            entries
                .iter()
                .enumerate()
                .map(|(i, (c, w))| {
                    cumulative += w / scale;
                    Ok((cumulative, names.colors.color(c, &format!("{path}[{i}][0]"))?))
                })
                .collect()
        }
        _ => Err(Error::at(&format!("{path}.colors"), "supply exactly one of color and colors")),
    }
}

fn indices(min: f64, max: f64, step: f64, offset: f64, path: &str) -> Result<Range<i64>, Error> {
    let start = (min / step - offset).floor();
    let end = (max / step - offset).ceil();
    if start < i64::MIN as f64 || end >= -(i64::MIN as f64) {
        return Err(Error::at(path, "cell indices exceed the integer range"));
    }
    Ok(start as i64..end as i64)
}

fn count(range: &Range<i64>) -> u128 {
    (i128::from(range.end) - i128::from(range.start)) as u128
}

fn cell_ranges(
    polygon: &Polygon,
    margin: f64,
    (sin, cos): (f64, f64),
    step: [f64; 2],
    odd_shift: f64,
    path: &str,
) -> Result<(Range<i64>, [Range<i64>; 2]), Error> {
    // Project the four corners, keeping the lattice fixed at the canvas origin.
    // Scatter can keep a centre just outside the polygon wherever feather has coverage.
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for x in [f64::from(polygon.min[0]) - margin, f64::from(polygon.max[0]) + margin] {
        for y in [f64::from(polygon.min[1]) - margin, f64::from(polygon.max[1]) + margin] {
            let projected = [x * cos + y * sin, -x * sin + y * cos];
            for k in 0..2 {
                min[k] = min[k].min(projected[k]);
                max[k] = max[k].max(projected[k]);
            }
        }
    }
    let rows = indices(min[1], max[1], step[1], 0., path)?;
    let first = indices(min[0], max[0], step[0], 0., path)?;
    let second = indices(min[0], max[0], step[0], odd_shift, path)?;
    let height = count(&rows);
    let even_rows = height / 2 + u128::from(height % 2 == 1 && rows.start % 2 == 0);
    let cells = even_rows * count(&first) + (height - even_rows) * count(&second);
    if cells > MAX_CELLS {
        return Err(Error::at(path, "generator exceeds 4000000 cells examined"));
    }
    Ok((rows, [first, second]))
}

fn between([low, high]: [f32; 2], fraction: f64) -> f64 {
    f64::from(low) + (f64::from(high) - f64::from(low)) * fraction
}

impl Clump {
    fn multiplier(&self, seed: u32, center: [f64; 2]) -> f64 {
        fn smooth(t: f64) -> f64 {
            t * t * (3. - 2. * t)
        }
        let octave = |size: f64, channel| {
            let [(i, fx), (j, fy)] = center.map(|p| {
                let g = p / size;
                let base = g.floor();
                // The hash uses only the low 32 bits, even when a tiny size puts the lattice index beyond i64.
                ((base % 4_294_967_296.) as i64, smooth(g - base))
            });
            let value = |i, j| f64::from(h(seed ^ 0x6C75_6D70, i, j, channel) >> 8) / 16_777_216.;
            let lerp = |a, b, t| a + (b - a) * t;
            let top = lerp(value(i, j), value(i + 1, j), fx);
            let bottom = lerp(value(i, j + 1), value(i + 1, j + 1), fx);
            lerp(top, bottom, fy)
        };
        let size = f64::from(self.size);
        let c = (octave(size, 21) + 0.35 * octave(size / 2.1, 22)) / 1.35;
        let amount = f64::from(self.amount);
        1. - amount + amount * smooth(((c - 0.42) / (0.58 - 0.42)).clamp(0., 1.))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Layout<'a> {
    Fill(&'a Fill),
    Scatter(&'a Scatter),
}

impl Layout<'_> {
    pub fn expand(self, names: &mut Names<'_>, path: &str, remaining: usize, out: &mut Vec<Brushstroke>) -> Result<(), Error> {
        let (g, brush, step, stagger) = match self {
            Self::Fill(f) => {
                check_width(f.width, &format!("{path}.width"))?;
                let length = f.length.unwrap_or(4. * f.width);
                let spacing = f.spacing.unwrap_or(0.75 * f.width);
                check_number(length, length > 0., &format!("{path}.length"), "length must be positive")?;
                check_number(spacing, spacing > 0., &format!("{path}.spacing"), "spacing must be positive")?;
                check_number(f.length_jitter, (0.0..=1.0).contains(&f.length_jitter), &format!("{path}.length_jitter"), "length_jitter must be 0 to 1")?;
                check_number(f.wobble, f.wobble >= 0., &format!("{path}.wobble"), "wobble must be nonnegative")?;
                let brush = names.brush(f.generator.brush.as_deref(), &f.fields, f.fields.bend, path)?;
                (&f.generator, brush, [f64::from(length), f64::from(spacing)], true)
            }
            Self::Scatter(s) => {
                check_number(s.spacing, s.spacing > 0., &format!("{path}.spacing"), "spacing must be positive")?;
                for &w in &s.size {
                    check_width(w, &format!("{path}.size"))?;
                }
                if s.size[0] > s.size[1] {
                    return Err(Error::at(&format!("{path}.size"), "expected [min, max]"));
                }
                if !(s.aspect[0] > 0. && s.aspect[0] <= s.aspect[1] && s.aspect[1].is_finite()) {
                    return Err(Error::at(&format!("{path}.aspect"), "expected a positive [min, max]"));
                }
                if let Some([lo, hi]) = s.fields.bend
                    && !(-2. <= lo && lo <= hi && hi <= 2.)
                {
                    return Err(Error::at(&format!("{path}.bend"), "expected [min, max] within -2 to 2"));
                }
                check_number(s.density, (0.0..=1.0).contains(&s.density), &format!("{path}.density"), "density must be 0 to 1")?;
                if let Some(clump) = &s.clump {
                    check_number(clump.size, clump.size > 0., &format!("{path}.clump.size"), "clump size must be positive")?;
                    check_number(clump.amount, (0.0..=1.0).contains(&clump.amount), &format!("{path}.clump.amount"), "clump amount must be 0 to 1")?;
                }
                check_number(s.size_bias, s.size_bias > 0. && s.size_bias <= 10., &format!("{path}.size_bias"), "size_bias must be positive and at most 10")?;
                let brush = names.brush(s.generator.brush.as_deref(), &s.fields, None, path)?;
                (&s.generator, brush, [f64::from(s.spacing); 2], false)
            }
        };
        let region = names.region(&g.region, &format!("{path}.region"))?;
        let polygon = Polygon::new(&region);
        let clip = g.clip.unwrap_or(stagger).then_some(&region);
        let colors = colors(g, names, path)?;
        let color_total = colors.last().expect("validated nonempty colors").0;
        let alt = g.alt.as_ref().map(|c| names.colors.color(c, &format!("{path}.alt"))).transpose()?;
        let direction = Direction::new(g, path)?;
        check_number(g.angle_jitter, g.angle_jitter >= 0., &format!("{path}.angle_jitter"), "angle_jitter must be nonnegative")?;
        let angle_jitter = f64::from(g.angle_jitter).to_radians();

        let (sin, cos) = if stagger { direction.base.sin_cos() } else { (0., 1.) };
        let margin = if stagger { 0. } else { f64::from(region.feather) };
        let odd_shift = if stagger { 0.5 } else { 0. };
        let (rows, columns) = cell_ranges(&polygon, margin, (sin, cos), step, odd_shift, path)?;
        if columns.iter().all(Range::is_empty) || matches!(self, Self::Scatter(s) if s.density == 0.) {
            return Ok(());
        }
        let jitter = if stagger { [0.25, 0.15] } else { [0.5, 0.5] };
        let mut kept = Vec::new();
        for j in rows {
            let odd = j % 2 != 0;
            let row_offset = if odd { odd_shift } else { 0. };
            for i in columns[usize::from(odd)].clone() {
                let unit = |k| f64::from(h(g.seed, i, j, k) >> 8) / 16_777_216.;
                let signed = |k| 2. * unit(k) - 1.;
                let u = (i as f64 + 0.5 + row_offset + signed(1) * jitter[0]) * step[0];
                let v = (j as f64 + 0.5 + signed(2) * jitter[1]) * step[1];
                let center = [u * cos - v * sin, u * sin + v * cos];
                let coverage = polygon.coverage(center.map(|v| v as f32));
                match self {
                    Self::Fill(_) if coverage < 0.5 => continue,
                    Self::Scatter(s) => {
                        let mut probability = f64::from(s.density) * f64::from(coverage);
                        if let Some(clump) = &s.clump
                            && clump.amount > 0.
                        {
                            probability *= clump.multiplier(g.seed, center);
                        }
                        if unit(8) >= probability {
                            continue;
                        }
                    }
                    _ => {}
                }
                if kept.len() == remaining {
                    return Err(stroke_limit(path));
                }
                let (dy, dx) = (direction.at(center) + signed(3) * angle_jitter).sin_cos();
                let mut brush = brush;
                let (width, length, wobble) = match self {
                    Self::Fill(f) => (f.width, step[0] * (1. + signed(4) * f64::from(f.length_jitter)), Some(signed(5) * f64::from(f.wobble))),
                    Self::Scatter(s) => {
                        let u = unit(4);
                        let fraction = if s.size_bias == 1. { u } else { u.powf(f64::from(s.size_bias)) };
                        let width = between(s.size, fraction) as f32;
                        if let Some(range) = s.fields.bend {
                            brush.bend = between(range, unit(6)) as f32;
                        }
                        (width, f64::from(width) * between(s.aspect, unit(5)), None)
                    }
                };
                let point = |along: f64, across: f64| [(center[0] + dx * along - dy * across) as f32, (center[1] + dy * along + dx * across) as f32];
                let mut points = Vec::with_capacity(if stagger { 3 } else { 2 });
                points.push(point(-length * 0.5, 0.));
                if let Some(offset) = wobble {
                    points.push(point(0., offset));
                }
                points.push(point(length * 0.5, 0.));
                if !points.iter().flatten().all(|v| v.is_finite()) {
                    return Err(Error::at(path, "generated path exceeds finite canvas coordinates"));
                }
                let pick = unit(7) * color_total;
                let color = colors[colors.partition_point(|(end, _)| *end <= pick)].1;
                let stroke = Brushstroke {
                    seed: h(g.seed, i, j, 0),
                    path: points,
                    width: StrokeWidth::Even(width),
                    color,
                    alt: alt.unwrap_or(color),
                    carry: None,
                    brush,
                    clip: clip.cloned(),
                };
                kept.push(((h(g.seed, i, j, 99), i, j), stroke));
            }
        }
        kept.sort_unstable_by_key(|(order, _)| *order);
        out.extend(kept.into_iter().map(|(_, stroke)| stroke));
        Ok(())
    }
}
