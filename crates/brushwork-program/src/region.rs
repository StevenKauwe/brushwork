use std::hash::{Hash, Hasher};

use crate::{Error, check_number, check_points};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub points: Vec<[f32; 2]>,
    #[serde(default)]
    pub feather: f32,
}

impl Region {
    pub(crate) fn validate(&self, path: &str) -> Result<(), Error> {
        check_points(&self.points, 3, &format!("{path}.points"))?;
        check_number(self.feather, self.feather >= 0., &format!("{path}.feather"), "feather must be nonnegative")
    }

    // A value key for the mask cache, shared by named regions and equivalent inline polygons.
    fn bits(&self) -> impl Iterator<Item = u32> + '_ {
        std::iter::once(&self.feather).chain(self.points.iter().flatten()).map(|&v| if v == 0. { 0 } else { v.to_bits() })
    }
}

impl PartialEq for Region {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other) || (self.points.len() == other.points.len() && self.bits().eq(other.bits()))
    }
}
impl Eq for Region {}
impl Hash for Region {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.points.len().hash(state);
        for n in self.bits() {
            n.hash(state);
        }
    }
}

#[derive(Clone, Copy)]
struct Edge {
    a: [f32; 2],
    b: [f32; 2],
    dx: f32,
    dy: f32,
    reciprocal: f32,
}

pub(crate) struct Polygon {
    edges: Vec<Edge>,
    feather: f32,
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Polygon {
    pub fn new(region: &Region) -> Self {
        let edges = region
            .points
            .iter()
            .zip(region.points.iter().cycle().skip(1))
            .map(|(&a, &b)| {
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                Edge { a, b, dx, dy, reciprocal: (dx * dx + dy * dy).recip() }
            })
            .collect();
        let min = std::array::from_fn(|k| region.points.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min));
        let max = std::array::from_fn(|k| region.points.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max));
        Self { edges, feather: region.feather, min, max }
    }

    fn row(&self, y: f32) -> impl Iterator<Item = &Edge> {
        self.edges.iter().filter(move |e| (e.a[1].min(e.b[1]) - self.feather..=e.a[1].max(e.b[1]) + self.feather).contains(&y))
    }

    pub fn coverage(&self, [x, y]: [f32; 2]) -> f32 {
        self.coverage_in(x, y, self.row(y))
    }

    fn coverage_in<'a>(&self, x: f32, y: f32, edges: impl Iterator<Item = &'a Edge>) -> f32 {
        let f = self.feather;
        let mut inside = false;
        let mut near = f * f;
        for &Edge { a, b, dx, dy, reciprocal } in edges {
            if (a[1] > y) != (b[1] > y) && x < a[0] + dx * (y - a[1]) / dy {
                inside = !inside;
            }
            if f > 0. && (a[0].min(b[0]) - f..=a[0].max(b[0]) + f).contains(&x) {
                let (ux, uy) = (x - a[0], y - a[1]);
                let t = if reciprocal.is_finite() { ((ux * dx + uy * dy) * reciprocal).clamp(0., 1.) } else { 0. };
                near = near.min((ux - t * dx).powi(2) + (uy - t * dy).powi(2));
            }
        }
        if f == 0. {
            return f32::from(inside);
        }
        let signed = if inside { near.sqrt() } else { -near.sqrt() };
        let t = (0.5 + signed / (2. * f)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
}

pub(crate) struct Mask {
    pub origin: [i32; 2],
    pub size: [usize; 2],
    pub data: Vec<f32>,
}

impl Mask {
    pub fn new(region: &Region, canvas: [usize; 2]) -> Self {
        let polygon = Polygon::new(region);
        let start: [usize; 2] = std::array::from_fn(|k| (polygon.min[k] - region.feather).floor().clamp(0., canvas[k] as f32) as usize);
        let end: [usize; 2] = std::array::from_fn(|k| (polygon.max[k] + region.feather).ceil().clamp(0., canvas[k] as f32) as usize);
        let size = [end[0] - start[0], end[1] - start[1]];
        let mut data = Vec::with_capacity(size[0] * size[1]);
        for y in start[1]..end[1] {
            let py = y as f32 + 0.5;
            let edges: Vec<_> = polygon.row(py).collect();
            for x in start[0]..end[0] {
                data.push(polygon.coverage_in(x as f32 + 0.5, py, edges.iter().copied()));
            }
        }
        Self { origin: start.map(|v| v as i32), size, data }
    }
}
