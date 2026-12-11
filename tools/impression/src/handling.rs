use crate::filter::gaussian;

#[derive(Clone, Default)]
pub(crate) struct Marks {
    orientation: [f64; 12],
    pub coherence: f64,
    bands: [f64; 5],
    total: f64,
}

fn orientations(smooth: &[f64], width: usize, cell_ids: &[usize], cells: &mut [Marks]) {
    let height = smooth.len() / width;
    let mut tensor = [(); 3].map(|_| Vec::with_capacity(smooth.len()));
    for y in 0..height {
        for x in 0..width {
            let dx = 0.5 * (smooth[y * width + (x + 1).min(width - 1)] - smooth[y * width + x.saturating_sub(1)]);
            let dy = 0.5 * (smooth[(y + 1).min(height - 1) * width + x] - smooth[y.saturating_sub(1) * width + x]);
            tensor[0].push(dx * dx);
            tensor[1].push(dx * dy);
            tensor[2].push(dy * dy);
        }
    }
    let [xx, xy, yy] = tensor.map(|plane| gaussian(&plane, width, 3.0));
    for (i, &id) in cell_ids.iter().enumerate() {
        // The trace is l1 + l2 and hypot(Jxx - Jyy, 2 Jxy) is l1 - l2.
        let energy = (xx[i] + yy[i]).max(0.0);
        let gap = (xx[i] - yy[i]).hypot(2.0 * xy[i]);
        let coherence = (gap / (energy + 1e-6)).powi(2).min(1.0);
        let theta = (0.5 * (2.0 * xy[i]).atan2(xx[i] - yy[i]).to_degrees() + 90.0).rem_euclid(180.0);
        // Axial bins are centred on 0, 15, ..., 165 degrees.
        let bin = (theta / 15.0).round() as usize % 12;
        cells[id].orientation[bin] += coherence * energy.sqrt();
        cells[id].coherence += coherence;
    }
}

fn band_energy(fine: &[f64], coarse: &[f64], band: usize, cell_ids: &[usize], cells: &mut [Marks]) {
    for ((a, b), &id) in fine.iter().zip(coarse).zip(cell_ids) {
        cells[id].bands[band] += (a - b).powi(2);
    }
}

pub(crate) fn marks(lightness: &[f64], width: usize, cell_ids: &[usize], counts: &[usize]) -> Vec<Marks> {
    let mut cells = vec![Marks::default(); counts.len()];
    let mut fine = gaussian(lightness, width, 1.0);
    orientations(&fine, width, cell_ids, &mut cells);
    band_energy(lightness, &fine, 0, cell_ids, &mut cells);
    for (k, sigma) in [2.0, 4.0, 8.0, 16.0].into_iter().enumerate() {
        let coarse = gaussian(lightness, width, sigma);
        band_energy(&fine, &coarse, k + 1, cell_ids, &mut cells);
        fine = coarse;
    }
    for (cell, &n) in cells.iter_mut().zip(counts) {
        let weight = cell.orientation.iter().sum::<f64>();
        cell.orientation = if weight == 0.0 { [1.0 / 12.0; 12] } else { cell.orientation.map(|v| v / weight) };
        cell.coherence /= n as f64;
        cell.bands = cell.bands.map(|v| v / n as f64);
        cell.total = cell.bands.iter().sum();
        cell.bands = if cell.total == 0.0 { [0.2; 5] } else { cell.bands.map(|v| v / cell.total) };
    }
    cells
}

fn circular_emd(a: &[f64; 12], b: &[f64; 12]) -> f64 {
    // Edge flows around the circle are cumulative mass differences plus a
    // free circulation. Subtracting their median minimizes total transport.
    let mut flow = [0.0; 12];
    let mut running = 0.0;
    for ((f, a), b) in flow.iter_mut().zip(a).zip(b) {
        running += a - b;
        *f = running;
    }
    flow.sort_unstable_by(f64::total_cmp);
    let median = flow[6];
    // Opposite point masses are six bin steps apart on this 12-bin circle.
    flow.iter().map(|f| (f - median).abs()).sum::<f64>() / 6.0
}

impl Marks {
    pub fn direction(&self) -> f64 {
        let (mut x, mut y) = (0.0, 0.0);
        for (bin, weight) in self.orientation.iter().enumerate() {
            let (sin, cos) = (bin as f64 * 30.0).to_radians().sin_cos();
            x += weight * cos;
            y += weight * sin;
        }
        // A balanced histogram has no preferred axis. Report zero deterministically.
        if x.hypot(y) <= 16.0 * f64::EPSILON { 0.0 } else { (0.5 * y.atan2(x).to_degrees()).rem_euclid(180.0) % 180.0 }
    }

    pub fn scale(&self) -> usize {
        let peak = self.bands.iter().copied().fold(0.0, f64::max);
        self.bands.iter().position(|&v| v == peak).unwrap()
    }

    /// Returns the coherence-weighted direction distance, energy ratio and handling score.
    pub fn compare(&self, paint: &Self) -> (f64, f64, f64) {
        let d_dir = circular_emd(&self.orientation, &paint.orientation).min(1.0) * (self.coherence + paint.coherence) / 2.0;
        let d_scale = (0.5 * self.bands.iter().zip(paint.bands).map(|(r, p)| (r - p).abs()).sum::<f64>()).min(1.0);
        // Two flat cells have equal busyness. A positive energy over zero is
        // infinite, which serde_json represents as null in the numeric report.
        let ratio = if self.total == paint.total { 1.0 } else { paint.total / self.total };
        let d_busy = (ratio.ln().abs() / 4.0_f64.ln()).min(1.0);
        (d_dir, ratio, 1.0 - (0.4 * d_dir + 0.3 * d_scale + 0.3 * d_busy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_wraps_and_reaches_its_maximum_at_a_right_angle() {
        let mut a = [0.0; 12];
        let mut b = a;
        a[0] = 1.0;
        b[11] = 1.0;
        assert_eq!(circular_emd(&a, &b), 1.0 / 6.0);
        b.swap(11, 6);
        assert_eq!(circular_emd(&a, &b), 1.0);
    }
}
