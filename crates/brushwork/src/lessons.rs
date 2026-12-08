//! Optional practice prompts for brush technique. A prompt reports a measurable change, never an artistic verdict.

use crate::{Stroke, Tool};
use std::{f32::consts::TAU, fmt};

/// Evidence for a single piece that narrows or widens sharply, then returns to about its previous width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidthReview {
    /// The sweep identifier passed to [`crate::Sweep`].
    pub sweep_id: u32,
    /// Index of the middle piece in the supplied slice, starting at zero.
    pub piece_index: usize,
    /// The middle piece's center in canvas pixels.
    pub center: [f32; 2],
    /// Planned widths of the previous, middle and next pieces in canvas pixels, not the extents of deposited paint.
    pub widths: [f32; 3],
}

impl WidthReview {
    /// The same question for any finding, including a recurring or deliberate mark.
    pub const QUESTION: &str = "Mistake or artistic choice?";
}

impl fmt::Display for WidthReview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [x, y] = self.center;
        let [before, here, after] = self.widths;
        write!(
            f,
            "{} Sweep {}, piece {} at ({x:.1}, {y:.1}): {before:.1} → {here:.1} → {after:.1} px. \
             Try easing the transition through neighboring widths if you wanted a smooth pull; otherwise keep it.",
            Self::QUESTION,
            self.sweep_id,
            self.piece_index + 1
        )
    }
}

// The two shoulders need to read as approximately the same brush width. The center must halve or double both.
// Ratios, not a pixel threshold: scaling a whole planned sweep does not deliberately change what is reviewed.
const SHOULDER_RATIO: f64 = 1.25;
const REVERSAL_RATIO: f64 = 2.0;
const MAX_TURN: f32 = 10.0_f32.to_radians();

/// Review the pieces returned by [`crate::sweep_path`], in their original order.
///
/// Ask about an isolated width reversal only within one continuous, nearly straight brush pull. Both joins must
/// turn at most 10°, the outer widths must be within a factor of 1.25, and the middle width must halve or double
/// both. A corner, a gap, a knife mark, an unpainted piece or a whole-stroke taper isn't evidence for this lesson.
/// Widths are relative, so the math has no fixed zoom or pixel floor. At tiny sizes a finding may not be visible.
///
/// This reads planned widths, not a person's pressure or the visible footprint after masking, texture and paint
/// pickup. Findings are always questions, including intentional repetition. It is an opt-in, linear scan with no
/// allocation, and neither changes the stroke plan nor invokes the renderer.
///
/// ```
/// use brushwork::{Sweep, Tool, Width, lessons::review_sweep, sweep_path};
///
/// let path = [[0., 0.], [25., 0.], [50., 0.], [75., 0.]];
/// let widths = [20., 6., 20.];
/// let width = |i, _| widths[i];
/// let sweep = Sweep::new(Tool::Flat, Width::By(&width), [0.18, 0.30, 0.28], 1);
/// let strokes = sweep_path(&path, &sweep);
/// let notes: Vec<_> = review_sweep(&strokes).collect();
/// assert_eq!(notes[0].widths, [20., 6., 20.]);
/// assert!(notes[0].to_string().starts_with("Mistake or artistic choice?"));
/// ```
pub fn review_sweep(strokes: &[Stroke]) -> impl Iterator<Item = WidthReview> + '_ {
    strokes.array_windows::<3>().enumerate().filter_map(|(i, pieces)| {
        let [left, middle, right] = pieces.each_ref();
        if !pieces.iter().all(usable_piece) || !straight_join(left, middle) || !straight_join(middle, right) {
            return None;
        }
        let widths = [left.width, middle.width, right.width];
        let [a, b, c] = widths.map(f64::from);
        let (low, high) = (a.min(c), a.max(c));
        if high > low * SHOULDER_RATIO || (b * REVERSAL_RATIO > low && b < high * REVERSAL_RATIO) {
            return None;
        }
        Some(WidthReview { sweep_id: middle.part?.0, piece_index: i + 1, center: middle.c, widths })
    })
}

fn usable_piece(s: &Stroke) -> bool {
    // A manually bent piece can turn even if its chord heading doesn't. This lesson does not inspect that curve.
    s.tool != Tool::Knife
        && s.bend == 0.0
        && s.opacity.is_finite()
        && s.opacity > 0.0
        && s.width.is_finite()
        && s.width > 0.0
        && s.c.iter().all(|x| x.is_finite())
        && s.along.is_finite()
        && s.span.0 >= 0.0
        && s.span.0 < s.span.1
        && s.span.1 <= 1.0
}

fn straight_join(left: &Stroke, right: &Stroke) -> bool {
    let (Some((a, _, false)), Some((b, false, _))) = (left.part, right.part) else {
        return false;
    };
    // For adjacent pieces, sweep_path computes the shared span edge by exactly the same expression.
    let turn = (right.angle - left.angle).rem_euclid(TAU);
    a == b && left.tool == right.tool && left.span.1 == right.span.0 && left.along < right.along && turn.min(TAU - turn) <= MAX_TURN
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Painting, Sweep, Width, sweep_path};

    const INK: [f32; 3] = [0.15, 0.32, 0.28];
    const STRAIGHT: [[f32; 2]; 7] = [[10., 30.], [30., 30.], [50., 30.], [70., 30.], [90., 30.], [110., 30.], [130., 30.]];

    fn plan(path: &[[f32; 2]], widths: &[f32]) -> Vec<Stroke> {
        sweep_path(path, &Sweep::new(Tool::Flat, Width::By(&|i, _| widths[i]), INK, 17))
    }

    #[test]
    fn reports_pinch_and_flare_with_location_and_same_question() {
        let strokes = plan(&STRAIGHT, &[24., 8., 22., 21., 47., 23.]);
        let findings: Vec<_> = review_sweep(&strokes).collect();
        assert_eq!(
            findings,
            [
                WidthReview { sweep_id: 17, piece_index: 1, center: [40., 30.], widths: [24., 8., 22.] },
                WidthReview { sweep_id: 17, piece_index: 4, center: [100., 30.], widths: [21., 47., 23.] },
            ]
        );
        for finding in findings {
            assert!(finding.to_string().starts_with(WidthReview::QUESTION));
            assert!(finding.to_string().contains("easing the transition"));
        }
    }

    #[test]
    fn ignores_control_taper_corners_and_a_gap() {
        let widths = [24., 8., 23.];
        let control = plan(&STRAIGHT, &[10., 18., 23., 22., 16., 10.]);
        assert_eq!(review_sweep(&control).count(), 0);
        let taper = plan(&STRAIGHT[..4], &[24., 12., 5.]);
        assert_eq!(review_sweep(&taper).count(), 0);
        let corner = plan(&[[10., 30.], [30., 30.], [30., 50.], [30., 70.]], &widths);
        assert_eq!(review_sweep(&corner).count(), 0);
        let mut broken = plan(&STRAIGHT[..5], &[24., 21., 8., 23.]);
        broken.remove(1);
        assert_eq!(review_sweep(&broken).count(), 0);
        let mut invisible = plan(&STRAIGHT[..4], &widths);
        invisible[1].opacity = 0.;
        assert_eq!(review_sweep(&invisible).count(), 0);
    }

    #[test]
    fn treating_the_angle_wrap_as_straight_preserves_scale_invariance() {
        // Heading moves just across ±π; rotating across that seam is not a corner.
        let path = [[100., 30.], [80., 31.], [60., 30.], [40., 31.]];
        let widths = [20., 10., 20.];
        let baseline = review_sweep(&plan(&path, &widths)).next().unwrap();
        let twice = review_sweep(&plan(&path.map(|p| p.map(|x| x * 2.)), &widths.map(|w| w * 2.))).next().unwrap();
        assert_eq!(twice.piece_index, baseline.piece_index);
        assert_eq!(twice.center, baseline.center.map(|x| x * 2.));
        assert_eq!(twice.widths, baseline.widths.map(|w| w * 2.));
    }

    #[test]
    fn deliberate_rhythm_still_asks_and_review_never_changes_the_paint() {
        let widths = [24., 8., 23., 24., 8., 23.];
        let paint = |strokes: &[Stroke]| {
            let mut p = Painting::with_size(144, 60, [0.93, 0.89, 0.79]);
            for stroke in strokes {
                p.stroke(stroke, None);
            }
            p.lit()
        };
        let before = paint(&plan(&STRAIGHT, &widths));
        let strokes = plan(&STRAIGHT, &widths);
        let first: Vec<_> = review_sweep(&strokes).collect();
        let again: Vec<_> = review_sweep(&strokes).collect();
        assert_eq!(first, again);
        assert_eq!(first.iter().map(|f| f.piece_index).collect::<Vec<_>>(), [1, 4]);
        assert!(first.iter().all(|f| f.to_string().starts_with(WidthReview::QUESTION)));
        assert_eq!(before, paint(&strokes));
    }
}
