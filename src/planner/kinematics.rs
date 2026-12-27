//! Arc-length parameterization and asymmetric minimum-jerk time-warping clock.

use super::path::Point2D;

/// Arc-length lookup table backed by a spatial polyline.
#[derive(Debug, Clone)]
pub(crate) struct ArcLengthPath {
    points: Vec<Point2D>,
    cumulative: Vec<f64>,
    total_length: f64,
}

impl ArcLengthPath {
    /// Builds cumulative Euclidean arc-length distances from `points`.
    pub(crate) fn new(points: Vec<Point2D>) -> Self {
        let mut cumulative = Vec::with_capacity(points.len());
        let mut total = 0.0;
        for (i, pt) in points.iter().enumerate() {
            if i == 0 {
                cumulative.push(0.0);
            } else {
                total += points[i - 1].distance_to(*pt);
                cumulative.push(total);
            }
        }
        Self {
            points,
            cumulative,
            total_length: total,
        }
    }

    /// Evaluates the path at normalized arc-length fraction `s` in `[0, 1]`.
    pub(crate) fn lookup(&self, s: f64) -> Point2D {
        if self.points.is_empty() {
            return Point2D::new(0.0, 0.0);
        }
        if self.points.len() == 1 || self.total_length <= 1e-12 {
            return self.points[self.points.len() - 1];
        }

        let s_clamped = s.clamp(0.0, 1.0);
        if s_clamped == 0.0 {
            return self.points[0];
        }
        if s_clamped == 1.0 {
            return self.points[self.points.len() - 1];
        }

        let target = s_clamped * self.total_length;
        let idx = self
            .cumulative
            .partition_point(|&len| len < target)
            .clamp(1, self.points.len() - 1);

        let l0 = self.cumulative[idx - 1];
        let l1 = self.cumulative[idx];
        let seg = l1 - l0;
        let frac = if seg > 1e-12 {
            ((target - l0) / seg).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let a = self.points[idx - 1];
        let b = self.points[idx];
        Point2D::new(a.x + (b.x - a.x) * frac, a.y + (b.y - a.y) * frac)
    }
}

/// Asymmetric minimum-jerk progress `s(tau)` with warp `u = tau^alpha`.
///
/// For `alpha > 2/3` (locked to `[0.70, 0.92]`), initial and final velocity
/// and acceleration are all mathematically zero.
#[inline]
pub(crate) fn asymmetric_min_jerk(tau: f64, alpha: f64) -> f64 {
    let t = tau.clamp(0.0, 1.0);
    let u = t.powf(alpha);
    let u3 = u * u * u;
    u3 * (10.0 + u * (-15.0 + 6.0 * u))
}
