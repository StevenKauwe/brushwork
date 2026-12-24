//! A second brush: a bundle of unequal hairs that drags wet colour along the pull. Ported from a painter written by Astra
//! (gpt-6.3-astra). It lays on the same [`Painting`] as [`Painting::stroke`]; nothing here runs unless it is called.
//! Colours are 0 to 1 on the canvas and 0 to 255 in the arithmetic, as the original has them.
//!
//! Each pull reads the wet paint earlier ones left, so their order matters. `sittings` finds the pulls that cannot touch
//! each other; those go down together, on every core or on the graphics card (hairs_gpu.rs, hairs.wgsl). The CPU is the
//! reference: change it and hairs.wgsl together.
use crate::Painting;
use rayon::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "gpu")]
#[path = "hairs_gpu.rs"]
mod card;
#[cfg(feature = "gpu")]
pub(crate) use card::Pipes;

/// One pull of the brush, in canvas pixels. `seed` alone decides its hairs.
#[derive(Clone, Copy, Debug)]
pub struct Pull {
    pub at: [f32; 2],
    pub angle: f32,
    pub len: f32,
    pub width: f32,
    /// How far the ends sit to the side of the middle, in pixels.
    pub bend: f32,
    pub col: [f32; 3],
    pub load: f32,
    /// How much of the wet colour under the brush is carried along (0 to 1).
    pub wet: f32,
    /// Above 0 the pull narrows to a point at its end, below 0 at its start.
    pub taper: f32,
    pub opacity: f32,
    pub seed: u32,
}

/// The canvas's tooth, which the hairs catch on.
pub struct Linen {
    size: [usize; 2],
    tooth: Vec<f32>,
    /// Tells this linen from every other, so that the graphics card is given it once.
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    id: u64,
}

const LANES: usize = 16;
/// Sixteen neighbours worked at once: plain loops over these arrays, which the compiler turns into vector code.
type Lane = [f32; LANES];

#[inline(always)]
fn lane(f: impl Fn(usize) -> f32) -> Lane {
    let mut out = [0.0; LANES];
    for (k, v) in out.iter_mut().enumerate() {
        *v = f(k);
    }
    out
}
#[inline(always)]
fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^ x >> 16
}
#[inline(always)]
fn sat(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}
#[inline(always)]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
#[inline(always)]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}
#[inline(always)]
fn ease(v: f32) -> f32 {
    let v = sat(v);
    v * v * (3.0 - 2.0 * v)
}
/// Smooth noise at sixteen places along x, all at the same y.
#[inline(always)]
fn noise(x: Lane, y: f32) -> Lane {
    let b = y.floor();
    let v = ease(y - b);
    let row = (b as i32 as u32).wrapping_mul(836237);
    let mut out = [0.0; LANES];
    for k in 0..LANES {
        let a = x[k].floor();
        let u = ease(x[k] - a);
        let i = (a as i32 as u32).wrapping_mul(372811).wrapping_add(row);
        let at = |more: u32| (hash(i.wrapping_add(more)) >> 8) as i32 as f32 / 8388608.0 - 1.0;
        out[k] = mix(mix(at(0), at(372811), u), mix(at(836237), at(372811 + 836237), u), v);
    }
    out
}
struct Chance(u32);
impl Chance {
    #[inline(always)]
    fn nth(&self, k: u32) -> f32 {
        (hash(self.0.wrapping_add(k + 1)) >> 8) as i32 as f32 / 16777216.0
    }
    #[inline(always)]
    fn unit(&mut self) -> f32 {
        let v = self.nth(0);
        self.0 = self.0.wrapping_add(1);
        v
    }
    #[inline(always)]
    fn within(&mut self, a: f32, b: f32) -> f32 {
        mix(a, b, self.unit())
    }
    #[inline(always)]
    fn either(&mut self) -> f32 {
        2.0 * self.unit() - 1.0
    }
}

impl Linen {
    pub fn new(width: usize, height: usize, seed: u32) -> Linen {
        let mut tooth = vec![0.0; width * height];
        tooth.par_chunks_mut(width.max(1)).enumerate().for_each(|(y, row)| {
            let mut r = Chance(seed.wrapping_add((3 * width * y) as u32));
            let y = y as f32;
            for (x, t) in row.iter_mut().enumerate() {
                let x = x as f32;
                let a = r.either() * 0.61;
                let b = (x * 2.04 + 0.3 * (0.12 * y).sin() + 0.48 * r.either()).sin() * 0.19;
                let c = (y * 1.84 + 0.25 * (x * 0.10).sin() + 0.35 * r.either()).sin() * 0.18;
                *t = a + b + c;
            }
        });
        static WOVEN: AtomicU64 = AtomicU64::new(0);
        Linen { size: [width, height], tooth, id: WOVEN.fetch_add(1, Ordering::Relaxed) }
    }
}

/// How the pull runs at one place along it: how far aside its middle is, 2 / its width, how freely the paint runs.
type Way = [f32; 4];
/// One hair: density, start, end, shade, relief (and room to make eight).
type Hair = [f32; 8];

/// Everything about a pull that is one number for all of it, worked out from its seed. What the graphics card reads
/// (hairs.wgsl has the same fields in the same places).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Recipe {
    pub at: [f32; 2],
    pub d: [f32; 2],
    pub l: f32,
    pub w: f32,
    pub load: f32,
    pub opacity: f32,
    pub dry: f32,
    pub wander: f32,
    pub turn: f32,
    pub lean: f32,
    pub round: f32,
    pub fray: f32,
    pub seed: f32,
    pub spread: f32,
    pub lean2: f32,
    pub bend: f32,
    pub taper: f32,
    pub contrast: f32,
    pub tint: [f32; 3],
    /// Where the hairs' own chances begin.
    pub chance: u32,
    pub pigment: [f32; 3],
    pub value: f32,
    pub amount: f32,
    pub soft: f32,
    pub tip: f32,
    pub wet: f32,
    pub nl: u32,
    pub nt: u32,
    pub nx: u32,
    pub ny: u32,
    /// Where its path, its hairs and its carried colour lie in the card's tables.
    pub tables: [u32; 3],
    pub pad: u32,
}
impl Recipe {
    #[inline(always)]
    pub fn new(s: &Pull) -> Recipe {
        let mut r = Chance(s.seed);
        let pigment = s.col.map(|c| c * 255.0);
        let w = s.width.max(0.7);
        let l = s.len.max(w * 1.04);
        let wander = r.within(-0.043, 0.043) * w;
        let turn = r.either() * 0.16;
        let lean = r.within(-0.46, 0.46) * (w / l).min(0.5);
        let round = r.within(0.22, 1.03);
        let fray = r.within(0.2, 0.46);
        let seed = r.unit() * 1024.0;
        let dry = sat(1.24 - s.load + 0.19 * r.either());
        let spread = r.within(0.02, 0.21);
        let lean2 = r.within(-0.16, 0.16);
        let nt = ((w * 1.7 + 6.0) as u32).clamp(9, 1520);
        let contrast = r.within(0.6, 1.4);
        let chance = r.0;
        r.0 = r.0.wrapping_add(nt + 1);
        let b = r.either();
        let tint = mix3([11.0, 5.0, -5.0], [-6.0, 2.0, 10.0], r.unit()).map(|c| c * b);
        let value = 0.30 * pigment[0] + 0.59 * pigment[1] + 0.11 * pigment[2];
        let amount = (0.17 + 0.0057 * value) * r.within(0.62, 1.28);
        let soft = 1.0 / (0.65 + (w * r.within(0.019, 0.19)).min(19.0));
        let tip = 1.0 / (0.74 + (w * r.within(0.072, 0.38)).min(24.0));
        Recipe {
            at: s.at,
            d: [s.angle.cos(), s.angle.sin()],
            l,
            w,
            load: s.load,
            opacity: s.opacity,
            dry,
            wander,
            turn,
            lean,
            round,
            fray,
            seed,
            spread,
            lean2,
            bend: s.bend,
            taper: s.taper,
            contrast,
            tint,
            chance,
            pigment,
            value,
            amount,
            soft,
            tip,
            wet: s.wet,
            nl: ((l * 1.4 + 8.0) as u32).clamp(12, 3070),
            nt,
            nx: ((l / 5.0 + 3.0) as u32).clamp(4, 40),
            ny: ((w / 3.0 + 3.0) as u32).clamp(5, 36),
            tables: [0; 3],
            pad: 0,
        }
    }
}

/// A pull ready to be laid: its hairs, its path and the wet colour it carries, read off the canvas before it.
struct Loaded {
    r: Recipe,
    way: Vec<Way>,
    hairs: Vec<Hair>,
    carried: Vec<[f32; 4]>,
    /// How far to either side of its axis it comes.
    sides: [f32; 2],
    rows: [i32; 2],
}

/// The rows of the canvas a pull can reach, and in each the pixels: all it reads and all it paints lies inside.
#[derive(Clone, Copy)]
struct Reach {
    at: [f32; 2],
    d: [f32; 2],
    along: f32,
    aside: [f32; 2],
}
impl Reach {
    #[inline(always)]
    fn new(s: &Pull) -> Reach {
        let w = s.width.max(0.7);
        let l = s.len.max(w * 1.04);
        // the middle wanders .017 + .043 x .385 of the width, and half the width is at most (1 + .16 + .05) x .58 of it
        let side = 0.74 * w;
        Reach { at: s.at, d: [s.angle.cos(), s.angle.sin()], along: 0.6 * l, aside: [s.bend.min(0.0) * 1.44 - side, s.bend.max(0.0) * 1.44 + side] }
    }
    #[inline(always)]
    fn rows(&self, height: usize) -> [i32; 2] {
        let (a, b) = (self.d[0] * self.aside[0], self.d[0] * self.aside[1]);
        let e = self.along * self.d[1].abs();
        [((self.at[1] + a.min(b) - e).floor() as i32 - 1).max(0), ((self.at[1] + a.max(b) + e).ceil() as i32 + 1).min(height as i32 - 1)]
    }
    /// The pixels from `y0` to `y1` it can touch, or an empty range.
    #[inline(always)]
    fn span(&self, y0: f32, y1: f32, width: usize) -> [i32; 2] {
        let (mut from, mut till) = (-1e9f32, 1e9f32);
        let (dy0, dy1) = (y0 - self.at[1], y1 - self.at[1]);
        // where lo <= k dx + m dy <= hi can hold for some dy between dy0 and dy1
        let mut within = |k: f32, m: f32, lo: f32, hi: f32| {
            let (lo, hi) = (lo - (m * dy0).max(m * dy1), hi - (m * dy0).min(m * dy1));
            if k.abs() < 1e-4 {
                if lo > 1.0 || hi < -1.0 {
                    till = -2e9;
                }
                return;
            }
            let (p, q) = (lo / k, hi / k);
            from = from.max(p.min(q));
            till = till.min(p.max(q));
        };
        within(self.d[0], self.d[1], -self.along, self.along);
        within(-self.d[1], self.d[0], self.aside[0], self.aside[1]);
        if from > till + 2.0 {
            return [0, -1];
        }
        [((self.at[0] + from).floor() as i32 - 1).max(0), ((self.at[0] + till).ceil() as i32 + 1).min(width as i32 - 1)]
    }
}

impl Loaded {
    #[inline(always)]
    fn new(s: &Pull, [wi, hi]: [usize; 2], col: &[[f32; 3]], thick: &[f32]) -> Loaded {
        let r = Recipe::new(s);
        let Recipe { at, d, l, w, dry, wander, turn, lean, round, fray, seed, spread, lean2, contrast, tint, pigment, .. } = r;
        let [nl, nt, nx, ny] = [r.nl, r.nt, r.nx, r.ny].map(|v| v as usize);
        let n = [-d[1], d[0]];
        let spine = |u: &Lane| {
            let waver = noise(lane(|k| u[k] * 3.1), seed);
            lane(|i| s.bend * u[i] * u[i] + wander * (u[i] * u[i] * u[i] - u[i]) + 0.017 * w * waver[i])
        };
        let half = if s.taper > 0.0 { 0.51 } else { -0.51 };
        let width = |u: &Lane| {
            let swell = noise(lane(|k| u[k] * 3.0), seed + 31.0);
            lane(|i| {
                let point = 1.0 - s.taper.abs() * ease(0.49 + half * u[i]);
                ((1.0 - spread * u[i] * u[i] + turn * u[i] + 0.046 * swell[i]) * point).max(0.06)
            })
        };
        let mut way = Vec::with_capacity((nl + 2).next_multiple_of(LANES));
        let mut sides = [f32::MAX, f32::MIN];
        for from in (0..nl + 2).step_by(LANES) {
            let u = lane(|k| 2.4 * (from + k) as i32 as f32 / nl as f32 - 1.2);
            let (aside, wide, run) = (spine(&u), width(&u), noise(lane(|k| u[k] * 1.8), seed + 82.0));
            let across = lane(|k| 2.0 / (w * wide[k]));
            let out = lane(|k| 1.16 / across[k]);
            for k in 0..LANES {
                sides[0] = sides[0].min(aside[k] - out[k]);
                sides[1] = sides[1].max(aside[k] + out[k]);
            }
            way.extend((0..LANES).map(|k| [aside[k], across[k], 0.86 - 0.13 * u[k] + 0.12 * run[k], 0.0]));
        }
        let mut hairs = Vec::with_capacity((nt + 1).next_multiple_of(LANES));
        for from in (0..nt + 1).step_by(LANES) {
            let v = lane(|k| 2.36 * (from + k) as i32 as f32 / nt as f32 - 1.18);
            let lump = noise(lane(|k| v[k] * 6.7), seed);
            let fine = noise(lane(|k| v[k] * w * 0.25), seed + 2.0);
            let own = lane(|k| 2.0 * Chance(r.chance).nth((from + k) as u32) - 1.0);
            let (first, last) = (noise(lane(|k| v[k] * 9.0), seed + 11.0), noise(lane(|k| v[k] * 8.0), seed + 14.0));
            let split = lane(|k| lump[k] * 0.36 + fine[k] * 0.33 + own[k] * 0.31);
            let a = lane(|k| round * (1.0 - (1.0 - v[k] * v[k]).max(0.0).sqrt()));
            let ends = fray * (0.33 + 0.67 * dry);
            let density = lane(|k| 1.0 + split[k] * (0.58 + dry) + lump[k] * 0.1);
            let start = lane(|k| -1.0 + v[k] * lean + (a[k] + ends * (first[k] + split[k])) * w / l);
            let end = lane(|k| 1.0 + v[k] * lean + (lean2 * v[k] - a[k] + ends * (last[k] + split[k])) * w / l);
            let shade = lane(|k| (lump[k] * 0.58 + fine[k] * 0.46 + own[k] * 0.22) * contrast);
            let relief = lane(|k| 0.55 * own[k] + 0.35 * fine[k] + 0.18 * lump[k]);
            hairs.extend((0..LANES).map(|k| [density[k], start[k], end[k], shade[k], relief[k], 0.0, 0.0, 0.0]));
        }
        // before any paint goes down, the hairs run along the pull and carry the wet colour they meet
        let mut carried = Vec::with_capacity((nx + 1) * (ny + 1));
        let mut picked = [pigment; 37];
        for from in (0..nx + 1).step_by(LANES) {
            let us = lane(|k| 2.3 * (from + k) as i32 as f32 / nx as f32 - 1.15);
            let (aside, wide) = (spine(&us), width(&us));
            for h in 0..LANES.min(nx + 1 - from) {
                let u = us[h];
                let along = u * l * 0.5;
                for j in 0..=ny {
                    let v = 2.2 * j as f32 / ny as f32 - 1.1;
                    let off = aside[h] + 0.5 * w * wide[h] * v;
                    let place = |k: usize, most: usize| ((at[k] + d[k] * along + n[k] * off + 0.5) as i32).clamp(0, most as i32 - 1) as usize;
                    let i = place(1, hi) * wi + place(0, wi);
                    let below = col[i];
                    picked[j] = mix3(picked[j], [below[0] * 255.0, below[1] * 255.0, below[2] * 255.0], sat(0.24 + 0.2 * thick[i]));
                    let lean = v + 0.2 * u;
                    let own = [pigment[0] + tint[0] * lean, pigment[1] + tint[1] * lean, pigment[2] + tint[2] * lean];
                    let c = mix3(own, picked[j], s.wet * sat(0.78 + 0.33 * u + 0.28 * v * v));
                    carried.push([c[0], c[1], c[2], 0.0]);
                }
            }
        }
        let rows = Reach { at, d, along: 0.6 * l, aside: sides }.rows(hi);
        Loaded { r, way, hairs, carried, sides, rows }
    }

    /// Lay the part that falls on some whole rows of the canvas, the first of them row `top`.
    #[inline(always)]
    fn lay(&self, top: usize, wi: usize, col: &mut [[f32; 3]], thick: &mut [f32], tooth: &[f32]) {
        let r = &self.r;
        let Recipe { at, d, l, dry, .. } = *r;
        let n = [-d[1], d[0]];
        let (nl, nt, nx, ny) = (r.nl as i32 as f32, r.nt as i32 as f32, r.nx as i32 as f32, r.ny as i32 as f32);
        let reach = Reach { at, d, along: 0.6 * l, aside: self.sides };
        let (way, hairs, carried) = (&self.way[..], &self.hairs[..], &self.carried[..]);
        let down = r.ny as usize + 1;
        let y1 = (self.rows[1] + 1).min((top + thick.len() / wi) as i32);
        for y in self.rows[0].max(top as i32)..y1 {
            let dy = y as f32 - at[1];
            let [x0, x1] = reach.span(y as f32, y as f32, wi);
            let row = (y as usize - top) * wi;
            let mut x = x0;
            while x <= x1 {
                let i = row + x as usize;
                let many = (wi - x as usize).min(LANES);
                let first = x as f32;
                x += LANES as i32;
                let dx = lane(|k| first + k as i32 as f32 - at[0]);
                let z = lane(|k| (d[0] * dx[k] + d[1] * dy) / l * (nl / 1.2) + 0.5 * nl);
                let mut t = [[0.0f32; 4]; LANES];
                for k in 0..LANES {
                    let b = (z[k] as i32).clamp(0, r.nl as i32 - 1) as usize;
                    let f = z[k] - b as i32 as f32;
                    let (p, q) = (&way[b], &way[b + 1]);
                    for m in 0..4 {
                        t[k][m] = mix(p[m], q[m], f);
                    }
                }
                let v = lane(|k| (n[0] * dx[k] + n[1] * dy - t[k][0]) * t[k][1]);
                let mut on = [0u32; LANES];
                for k in 0..LANES {
                    on[k] = ((z[k] >= 0.0) & (z[k] < nl) & (v[k].abs() < 1.16)) as u32;
                }
                if on.iter().sum::<u32>() == 0 {
                    continue;
                }
                let u = lane(|k| 2.4 * z[k] / nl - 1.2);
                let q = lane(|k| (v[k] + 1.18) * (nt / 2.36));
                let mut hair = [[0.0f32; 8]; LANES];
                for k in 0..LANES {
                    let e = (q[k] as i32).clamp(0, r.nt as i32 - 1) as usize;
                    let f = q[k] - e as i32 as f32;
                    let (g, h) = (&hairs[e], &hairs[e + 1]);
                    for m in 0..8 {
                        hair[k][m] = mix(g[m], h[m], f);
                    }
                }
                let edge = lane(|k| (1.0 - v[k].abs() + 0.17 * (hair[k][0] - 1.0)) / t[k][1]);
                let tail = lane(|k| (u[k] - hair[k][1]).min(hair[k][2] - u[k]) * 0.5 * l);
                let cover = lane(|k| sat(0.5 + edge[k] * r.soft) * sat(0.5 + tail[k] * r.tip));
                let mut grain = [0.0; LANES];
                if many == LANES {
                    grain.copy_from_slice(&tooth[i..i + LANES]);
                } else {
                    grain[..many].copy_from_slice(&tooth[i..i + many]);
                }
                let flow = lane(|k| hair[k][0] * t[k][2] + grain[k] * (0.1 + 0.29 * dry));
                let alpha = lane(|k| sat(r.load * (0.32 + flow[k] * 0.84) - dry * (0.85 - flow[k]).max(0.0)) * cover[k] * r.opacity);
                for k in 0..LANES {
                    on[k] &= (alpha[k] > 0.001) as u32;
                }
                let alpha = lane(|k| if on[k] == 1 { alpha[k] } else { 0.0 });
                if on.iter().sum::<u32>() == 0 {
                    continue;
                }
                let hx = lane(|k| ((u[k] + 1.15) * (nx / 2.3)).max(0.0).min(nx - 0.001));
                let hy = lane(|k| ((v[k] + 1.10) * (ny / 2.2)).max(0.0).min(ny - 0.001));
                let mut paint = [[0.0f32; 4]; LANES];
                for k in 0..LANES {
                    let (ax, ay) = (hx[k] as i32 as usize, hy[k] as i32 as usize);
                    let (fx, fy) = (hx[k] - ax as i32 as f32, hy[k] - ay as i32 as f32);
                    let (p, q) = (&carried[ax * down + ay..][..2], &carried[(ax + 1) * down + ay..][..2]);
                    for m in 0..4 {
                        paint[k][m] = mix(mix(p[0][m], p[1][m], fy), mix(q[0][m], q[1][m], fy), fx);
                    }
                }
                let streak = lane(|k| (hair[k][3] + 0.17 * grain[k]) * (0.041 * r.value + 2.3));
                let laid = lane(|k| {
                    let rim = sat(1.0 - (edge[k].min(tail[k]) - 1.15).abs() / 1.65);
                    r.amount * alpha[k] * (0.66 + 0.35 * hair[k][4] + 0.1 * grain[k] + 0.4 * rim)
                });
                let (col, thick) = (&mut col[i..i + many], &mut thick[i..i + many]);
                let (mut c, mut h) = ([[0.0; 3]; LANES], [0.0; LANES]);
                if many == LANES {
                    c.copy_from_slice(col);
                    h.copy_from_slice(thick);
                } else {
                    c[..many].copy_from_slice(col);
                    h[..many].copy_from_slice(thick);
                }
                for k in 0..LANES {
                    for m in 0..3 {
                        c[k][m] = mix(c[k][m], (paint[k][m] + streak[k]) / 255.0, alpha[k]);
                    }
                }
                let h = lane(|k| h[k] * (1.0 - 0.48 * alpha[k]) + laid[k]);
                if many == LANES {
                    col.copy_from_slice(&c);
                    thick.copy_from_slice(&h);
                } else {
                    col.copy_from_slice(&c[..many]);
                    thick.copy_from_slice(&h[..many]);
                }
            }
        }
    }
}

/// One of the two halves of a pull (`Load`, `Lay`), to be run by `best`.
trait Half {
    type Output;
    fn call(self) -> Self::Output;
}
/// Run it compiled for the vector instructions this machine has. (Rust never fuses a multiplication and an addition by
/// itself, so every machine paints the same bytes.)
#[cfg(not(target_arch = "wasm32"))]
fn best<H: Half>(half: H) -> H::Output {
    struct With<H>(H);
    impl<H: Half> pulp::NullaryFnOnce for With<H> {
        type Output = H::Output;
        #[inline(always)]
        fn call(self) -> H::Output {
            self.0.call()
        }
    }
    pulp::Arch::new().dispatch(With(half))
}
/// A browser's build has its instructions fixed when it is compiled, and the portable one must hold no vector code.
#[cfg(target_arch = "wasm32")]
fn best<H: Half>(half: H) -> H::Output {
    half.call()
}
struct Load<'a>(&'a Pull, [usize; 2], &'a [[f32; 3]], &'a [f32]);
impl Half for Load<'_> {
    type Output = Loaded;
    #[inline(always)]
    fn call(self) -> Loaded {
        Loaded::new(self.0, self.1, self.2, self.3)
    }
}
struct Lay<'a> {
    which: &'a [u32],
    loaded: &'a [Loaded],
    top: usize,
    wi: usize,
    col: &'a mut [[f32; 3]],
    thick: &'a mut [f32],
    tooth: &'a [f32],
}
impl Half for Lay<'_> {
    type Output = ();
    #[inline(always)]
    fn call(self) {
        for i in self.which {
            self.loaded[*i as usize].lay(self.top, self.wi, self.col, self.thick, self.tooth);
        }
    }
}

/// Side of the squares the canvas is divided into to tell which pulls can touch.
const PATCH: usize = 8;

/// Sort the pulls into sittings: within one no two can touch, and any two that can stay in their order.
fn sittings(pulls: &[Pull], [wi, hi]: [usize; 2]) -> Vec<Vec<u32>> {
    let across = wi.div_ceil(PATCH);
    let mut last = vec![0u32; across * hi.div_ceil(PATCH)];
    let mut out: Vec<Vec<u32>> = vec![];
    let mut spans: Vec<std::ops::Range<usize>> = vec![];
    for (i, s) in pulls.iter().enumerate() {
        let reach = Reach::new(s);
        let [y0, y1] = reach.rows(hi);
        spans.clear();
        let mut sitting = 0;
        // (a pull over the canvas's side reads the pixels along it)
        for row in (y0.max(0) as usize).min(hi - 1) / PATCH..=(y1.max(0) as usize).min(hi - 1) / PATCH {
            let [x0, x1] = reach.span((row * PATCH) as f32 - 1.0, ((row + 1) * PATCH) as f32, wi);
            let (over_top, over_side) = (row == 0 && y0 == 0 || (row + 1) * PATCH >= hi && y1 == hi as i32 - 1, x1 < x0);
            let (a, b) = if over_top || over_side {
                let e = reach.along + reach.aside[1] - reach.aside[0];
                (s.at[0] - e, s.at[0] + e)
            } else {
                (x0 as f32, x1 as f32)
            };
            let p = |v: f32| (v.max(0.0) as usize).min(wi - 1) / PATCH;
            let span = row * across + p(a)..row * across + p(b) + 1;
            sitting = last[span.clone()].iter().fold(sitting, |m, v| m.max(*v));
            spans.push(span);
        }
        for span in &spans {
            last[span.clone()].fill(sitting + 1);
        }
        if out.len() <= sitting as usize {
            out.push(vec![]);
        }
        out[sitting as usize].push(i as u32);
    }
    out
}

impl Painting {
    /// Lay one [`Pull`]. It reads the wet colour already on the canvas, so the order of the pulls matters.
    pub fn pull(&mut self, s: &Pull, linen: &Linen) {
        self.pulls(std::slice::from_ref(s), linen);
    }

    /// Lay many pulls, as if one after the other. Those that cannot touch each other go down at the same time, so
    /// a whole picture at once is much quicker than pull by pull, and the paint is the same to the last bit.
    pub fn pulls(&mut self, pulls: &[Pull], linen: &Linen) {
        let size @ [wi, hi] = self.size();
        assert_eq!(linen.size, size, "the linen is not this canvas's");
        self.strokes += pulls.len() as u32;
        let threads = rayon::current_num_threads();
        let band = hi.div_ceil(threads * 3).max(16);
        let mut bands: Vec<Vec<u32>> = vec![vec![]; hi.div_ceil(band)];
        let mut loaded: Vec<Loaded> = vec![];
        for sitting in sittings(pulls, size) {
            let area: f32 = sitting.iter().map(|i| &pulls[*i as usize]).map(|s| 300.0 + s.len * s.width).sum();
            let (col, thick) = (&self.col[..], &self.thick[..]);
            if threads == 1 || area < 12_000.0 {
                for i in &sitting {
                    let one = best(Load(&pulls[*i as usize], size, &self.col, &self.thick));
                    best(Lay { which: &[0], loaded: &[one], top: 0, wi, col: &mut self.col, thick: &mut self.thick, tooth: &linen.tooth });
                }
                continue;
            }
            sitting.par_iter().with_min_len(8).map(|i| best(Load(&pulls[*i as usize], size, col, thick))).collect_into_vec(&mut loaded);
            bands.iter_mut().for_each(Vec::clear);
            for (i, s) in loaded.iter().enumerate() {
                if s.rows[0] <= s.rows[1] {
                    bands[s.rows[0] as usize / band..=s.rows[1] as usize / band].iter_mut().for_each(|b| b.push(i as u32));
                }
            }
            let rows = self.col.par_chunks_mut(band * wi).zip(self.thick.par_chunks_mut(band * wi)).zip(linen.tooth.par_chunks(band * wi));
            rows.zip(&bands).enumerate().for_each(|(b, (((col, thick), tooth), list))| {
                if !list.is_empty() {
                    best(Lay { which: list, loaded: &loaded, top: b * band, wi, col, thick, tooth });
                }
            });
        }
    }

    /// The picture in the raking light the pulls were made for: only the ridges catch it, and there is no varnish or weave.
    pub fn lit_raking(&self) -> Vec<u8> {
        let wi = self.size()[0];
        let last = self.col.len() - 1;
        let mut out = vec![0; self.col.len() * 3];
        out.par_chunks_mut(wi * 3).enumerate().for_each(|(y, row)| {
            for (x, px) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let i = y * wi + x;
                let rise = self.thick[(i + wi + 1).min(last)] - self.thick[i.saturating_sub(wi + 1)];
                let light = rise * 14.0 + (rise - 0.32).max(0.0) * 12.0;
                *px = self.col[i].map(|v| (v * 255.0 + light + 0.5).clamp(0.0, 255.0) as u8);
            }
        });
        out
    }
}

/// A whole picture: `linen` primed with one `ground` colour, the pulls laid in order and the ridges lit (`lit_raking`),
/// as 8-bit RGB. On the GPU backend (`set_backend`) the graphics card does all of it; a value may then differ by a
/// step or two of 255 from the CPU's.
pub fn paint_pulls(ground: [f32; 3], pulls: &[Pull], linen: &Linen) -> Vec<u8> {
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    if crate::backend() == crate::Backend::Gpu {
        return pollster::block_on(card::paint(ground, pulls, linen)).unwrap_or_else(|e| panic!("oil painter: {e}"));
    }
    let mut p = Painting::with_size(linen.size[0], linen.size[1], ground);
    p.pulls(pulls, linen);
    p.lit_raking()
}

/// [`paint_pulls`] that waits for the GPU with `await` instead of blocking, as a browser requires.
#[cfg(feature = "gpu")]
pub async fn paint_pulls_async(ground: [f32; 3], pulls: &[Pull], linen: &Linen) -> Result<Vec<u8>, String> {
    if crate::backend() == crate::Backend::Gpu { card::paint(ground, pulls, linen).await } else { Ok(paint_pulls(ground, pulls, linen)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_pull(seed: u32) -> Pull {
        Pull { at: [60.0, 30.0], angle: 0.2, len: 70.0, width: 18.0, bend: 4.0, col: [0.8, 0.3, 0.2], load: 0.9, wet: 0.3, taper: 0.4, opacity: 1.0, seed }
    }

    #[test]
    fn a_pull_is_the_same_every_time_and_its_seed_changes_it() {
        let linen = Linen::new(120, 60, 1);
        let paint = |seed| {
            let mut p = Painting::with_size(120, 60, [0.2, 0.1, 0.1]);
            p.pull(&a_pull(seed), &linen);
            (p.lit_raking(), p.strokes)
        };
        assert_eq!(paint(5), paint(5));
        assert_ne!(paint(5).0, paint(6).0);
    }

    #[test]
    fn a_wet_pull_carries_the_colour_it_crosses() {
        let linen = Linen::new(120, 60, 1);
        let blue_at_the_end = |wet| {
            let mut p = Painting::with_size(120, 60, [0.1, 0.1, 0.9]);
            p.pull(&Pull { wet, ..a_pull(5) }, &linen);
            (0..p.col.len()).filter(|i| i % 120 > 70).map(|i| p.col[i][2]).sum::<f32>()
        };
        assert!(blue_at_the_end(0.9) > blue_at_the_end(0.0));
    }

    /// Pulls of every size, thrown over a canvas and its edges.
    fn many(count: usize, size: [usize; 2]) -> Vec<Pull> {
        let mut r = Chance(9);
        (0..count)
            .map(|i| {
                let width = 0.5 * (r.unit() * 5.5).exp();
                let len = width * r.within(0.5, 7.0);
                Pull {
                    at: [r.within(-0.1, 1.1) * size[0] as f32, r.within(-0.1, 1.1) * size[1] as f32],
                    angle: r.either() * 7.0,
                    len,
                    width,
                    bend: r.either() * 0.4 * len,
                    col: [r.unit(), r.unit(), r.unit()],
                    load: r.within(0.6, 1.2),
                    wet: r.unit(),
                    taper: r.either(),
                    opacity: r.within(0.5, 1.0),
                    seed: 77 * i as u32,
                }
            })
            .collect()
    }

    #[test]
    fn pulls_laid_together_are_the_pulls_laid_one_by_one() {
        let size @ [w, h] = [611, 307];
        let (linen, pulls) = (Linen::new(w, h, 3), many(1500, size));
        assert!(sittings(&pulls, size).len() < pulls.len(), "nothing went down together");
        let mut one_by_one = Painting::with_size(w, h, [0.2, 0.1, 0.1]);
        pulls.iter().for_each(|s| one_by_one.pull(s, &linen));
        // (whatever the number of cores here, four threads take the parallel way)
        let mut together = Painting::with_size(w, h, [0.2, 0.1, 0.1]);
        rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap().install(|| together.pulls(&pulls, &linen));
        assert!(one_by_one.col == together.col && one_by_one.thick == together.thick);
    }

    /// Run with `OIL_TEST_BACKEND=gpu --features brushwork/gpu`.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_card_paints_the_pulls_the_cpu_paints() {
        if !std::env::var("OIL_TEST_BACKEND").is_ok_and(|v| v == "gpu") {
            return;
        }
        let ground = [0.2, 0.1, 0.1];
        // (twice at one size, for the buffers kept from the first, with another linen)
        for (count, size, seed) in [(300, [640, 360], 3), (1500, [640, 360], 4), (1500, [611, 307], 5), (0, [33, 5], 6)] {
            let (linen, pulls) = (Linen::new(size[0], size[1], seed), many(count, size));
            let mut p = Painting::with_size(size[0], size[1], ground);
            p.pulls(&pulls, &linen);
            let (cpu, gpu) = (p.lit_raking(), pollster::block_on(card::paint(ground, &pulls, &linen)).unwrap());
            assert_eq!(cpu.len(), gpu.len());
            let off = cpu.iter().zip(&gpu).filter(|(a, b)| a.abs_diff(**b) > 1).count();
            assert!(off * 1000 < cpu.len().max(1000), "{off} of {} values are more than 1 apart at {size:?}", cpu.len());
        }
    }
}
