use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use crate::{Brushstroke, Error, ExpandedPass, Program, Region, StrokeWidth, region::Mask};
use brushwork::{Painting, Picked, Sweep, Width, sweep_path};

#[derive(Debug)]
pub struct Rendered {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub brushstrokes: usize,
    pub pieces: usize,
    pub passes: usize,
    pub ms: f64,
}

#[derive(Debug)]
pub struct Frame {
    pub after_pass: Option<String>,
    pub strokes_laid: usize,
    pub rgb: Vec<u8>,
}

pub(crate) fn canvas(program: &Program, ground: [f32; 3]) -> Painting {
    let c = &program.canvas;
    let mut painting = Painting::with_size(c.width, c.height, ground);
    painting.weave = c.weave;
    painting.varnish = c.varnish;
    painting.body = c.body;
    painting.weave_grain = true;
    painting.keep_wet();
    painting
}

/// What lights a stroke's pieces: a piece's centre (canvas pixels) and one of its colours, to that colour lit.
type PieceLight<'a> = &'a dyn Fn([f32; 2], [f32; 3]) -> [f32; 3];

impl Brushstroke {
    /// Lay this stroke on `painting` as one sweep (the renderer lays each of a program's strokes this way), clipped
    /// to its `clip` if it has one: the number of engine pieces laid. The renderer's canvas keeps its paint open
    /// (`Painting::keep_wet`); on one that does not, a translucent sweep's overlapping pieces lay their paint twice.
    /// On a painting that records for the GPU only an unclipped stroke can be laid (the engine needs a clip's mask
    /// handed over, which this cannot do).
    pub fn lay(&self, painting: &mut Painting) -> usize {
        let mask = self.clip.as_deref().map(|region| Mask::new(region, painting.size()));
        self.lay_masked(painting, mask.as_ref(), None)
    }

    /// As [`lay`](Self::lay), with each piece's paint lit by `light`: called with the piece's centre (canvas pixels)
    /// and a colour of the piece (its colour, its second bristle colour and the colour it carries there), it returns
    /// that colour as lit. `lay` is this with no light: the same pieces, the same pixels.
    pub fn lay_lit(&self, painting: &mut Painting, light: &dyn Fn([f32; 2], [f32; 3]) -> [f32; 3]) -> usize {
        let mask = self.clip.as_deref().map(|region| Mask::new(region, painting.size()));
        self.lay_masked(painting, mask.as_ref(), Some(light))
    }

    pub(crate) fn lay_masked(&self, painting: &mut Painting, mask: Option<&Mask>, light: Option<PieceLight<'_>>) -> usize {
        let width = match &self.width {
            StrokeWidth::Even(w) => Width::Even(*w),
            StrokeWidth::Points(ws) => Width::Points(ws),
            StrokeWidth::Nib(n) => Width::Nib(brushwork::Nib { width: n.width, angle: n.angle.to_radians(), edge: n.edge }),
        };
        let b = self.brush;
        let mut sweep = Sweep {
            alt: self.alt,
            load: b.load,
            opacity: b.opacity,
            pickup: b.pickup,
            wet: b.wet,
            tooth: b.tooth,
            alt_share: b.alt_share,
            bend: b.bend,
            softness: b.softness,
            ridges: b.ridges.unwrap_or(1.),
            end: b.end.map(f32::to_radians),
            ..Sweep::new(b.tool, width, self.color, self.seed)
        };
        let carried;
        if let Some(end) = self.carry {
            carried = move |t| std::array::from_fn(|k| self.color[k] + (end[k] - self.color[k]) * t);
            sweep.picked = Picked::Along(&carried);
        }
        let pieces = sweep_path(&self.path, &sweep);
        let mask = mask.map(|m| (m.data.as_slice(), m.origin, m.size));
        let count = pieces.len();
        for mut piece in pieces {
            if let Some(l) = light {
                piece.col = l(piece.c, piece.col);
                piece.alt = l(piece.c, piece.alt);
                piece.picked = piece.picked.map(|x| l(piece.c, x));
            }
            painting.stroke(&piece, mask);
        }
        count
    }
}

pub fn render(program: &Program) -> Result<Rendered, Error> {
    let start = Instant::now();
    render_frames(program, program.resolve()?, start, false, |_, _| false, |_, _| Ok(()))
}

/// Render the painting expanded at time t in seconds.
pub fn render_at(program: &Program, t: f64) -> Result<Rendered, Error> {
    let start = Instant::now();
    render_frames(program, program.resolve_at(t)?, start, false, |_, _| false, |_, _| Ok(()))
}

pub fn render_with(program: &Program, every: Option<usize>, on_frame: &mut dyn FnMut(Frame)) -> Result<Rendered, Error> {
    if every == Some(0) {
        return Err(Error::at("every", "frame interval must be positive"));
    }
    let start = Instant::now();
    render_frames(
        program,
        program.resolve()?,
        start,
        true,
        |n, _| every.is_some_and(|step| n.is_multiple_of(step)),
        |frame, _| {
            on_frame(frame);
            Ok(())
        },
    )
}

pub(crate) fn render_frames(
    program: &Program,
    (ground, passes): ([f32; 3], Vec<ExpandedPass>),
    start: Instant,
    pass_frames: bool,
    at_stroke: impl Fn(usize, usize) -> bool,
    mut on_frame: impl FnMut(Frame, usize) -> Result<(), Error>,
) -> Result<Rendered, Error> {
    let mut painting = canvas(program, ground);
    let size = painting.size();
    let total = passes.iter().map(|p| p.strokes.len()).sum();
    let mut masks = HashMap::<&Region, Mask>::new();
    let mut pieces = 0;
    let mut laid = 0;
    let mut callback_time = Duration::ZERO;
    let mut lit = None;
    let mut emit = |painting: &Painting, lit: &mut Option<Vec<u8>>, strokes_laid, after_pass| {
        let rgb = lit.get_or_insert_with(|| painting.lit()).clone();
        let now = Instant::now();
        let result = on_frame(Frame { after_pass, strokes_laid, rgb }, total);
        callback_time += now.elapsed();
        result
    };
    for pass in &passes {
        if pass.dry {
            painting.dry();
        }
        for stroke in &pass.strokes {
            let mask = stroke.clip.as_deref().map(|r| &*masks.entry(r).or_insert_with(|| Mask::new(r, size)));
            pieces += stroke.lay_masked(&mut painting, mask, None);
            laid += 1;
            lit = None;
            if at_stroke(laid, total) {
                emit(&painting, &mut lit, laid, None)?;
            }
        }
        if pass_frames {
            emit(&painting, &mut lit, laid, Some(pass.name.clone()))?;
        }
    }
    let rgb = lit.unwrap_or_else(|| painting.lit());
    let ms = (start.elapsed() - callback_time).as_secs_f64() * 1000.;
    Ok(Rendered { width: size[0], height: size[1], rgb, brushstrokes: laid, pieces, passes: passes.len(), ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_program_keeps_its_paint_state() {
        let json = r##"{
            "format":"brushwork-program/1", "canvas":{"width":32,"height":32,"ground":"#ffffff"},
            "passes":[{"name":"paint","items":[{"stroke":{"seed":1,"tool":"flat","path":[[4,16],[28,16]],"width":8,"color":"#333333"}}]}]
        }"##;
        let p = Program::from_json(json).unwrap();
        let (ground, passes) = p.resolve().unwrap();
        assert_eq!(passes[0].strokes[0].brush.wet, 0.);
        assert!(canvas(&p, ground).open_paint().is_some());
    }
}
