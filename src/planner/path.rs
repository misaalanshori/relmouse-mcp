//! Spatial path generation: cubic Bézier wrist-arc spine + damped WindMouse wander.

use rand::{Rng, RngExt};

use super::profiles::SpeedProfile;

/// 2D floating-point point in native client pixels relative to stroke start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Point2D {
    pub x: f64,
    pub y: f64,
}

impl Point2D {
    #[inline]
    pub(crate) const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[inline]
    pub(crate) fn distance_to(self, other: Self) -> f64 {
        (other.x - self.x).hypot(other.y - self.y)
    }
}

/// Generates a smoothed polyline from `(0, 0)` to `(dx, dy)`.
pub(crate) fn build_spatial_path(
    dx: f64,
    dy: f64,
    profile: SpeedProfile,
    rng: &mut impl Rng,
) -> Vec<Point2D> {
    let dist = dx.hypot(dy);
    if dist < 1e-6 {
        return vec![Point2D::new(0.0, 0.0), Point2D::new(dx, dy)];
    }

    let params = profile.params();
    let is_short = dist <= 12.0;

    let nx = -dy / dist;
    let ny = dx / dist;

    let p0 = Point2D::new(0.0, 0.0);
    let p3 = Point2D::new(dx, dy);

    let t1 = rng.random_range(0.18_f64..=0.42_f64);
    let t2 = rng.random_range(0.58_f64..=0.84_f64);

    let s1 = if rng.random::<bool>() { 1.0 } else { -1.0 };
    let s2 = if rng.random::<f64>() < 0.80 { s1 } else { -s1 };

    let lateral_cap = if is_short { 0.8 } else { 180.0 };
    let a1 = rng.random_range(params.arc_min..=params.arc_max);
    let a2 = rng.random_range(params.arc_min..=params.arc_max);
    let off1 = (a1 * dist).min(lateral_cap) * s1;
    let off2 = (a2 * dist).min(lateral_cap) * s2;

    let p1 = Point2D::new(t1 * dx + off1 * nx, t1 * dy + off1 * ny);
    let p2 = Point2D::new(t2 * dx + off2 * nx, t2 * dy + off2 * ny);

    let segments = ((dist / 4.0).ceil() as usize).clamp(32, 240);
    let wind_amp = if is_short { 0.0 } else { params.wind_amp_px };
    let wander_cap = (0.10 * dist).min(32.0);
    let sqrt3 = 3.0_f64.sqrt();
    let sqrt5 = 5.0_f64.sqrt();

    let mut wx = 0.0_f64;
    let mut wy = 0.0_f64;
    let mut ox = 0.0_f64;
    let mut oy = 0.0_f64;

    let mut points = Vec::with_capacity(segments + 1);
    for k in 0..=segments {
        let p = k as f64 / segments as f64;
        let base = eval_cubic_bezier(p0, p1, p2, p3, p);
        if wind_amp > 0.0 && k > 0 && k < segments {
            let rx = rng.random_range(-1.0_f64..=1.0_f64);
            let ry = rng.random_range(-1.0_f64..=1.0_f64);
            wx = wx / sqrt3 + rx * wind_amp / sqrt5;
            wy = wy / sqrt3 + ry * wind_amp / sqrt5;
            ox = 0.88 * ox + wx;
            oy = 0.88 * oy + wy;
            let mag = ox.hypot(oy);
            if mag > wander_cap && mag > 1e-9 {
                let scale = wander_cap / mag;
                ox *= scale;
                oy *= scale;
            }
            let win = (std::f64::consts::PI * p).sin();
            points.push(Point2D::new(base.x + win * ox, base.y + win * oy));
        } else {
            points.push(base);
        }
    }

    // One pass of [0.25, 0.50, 0.25] corner smoothing over interior points.
    if points.len() >= 3 {
        let mut smoothed = points.clone();
        for i in 1..(points.len() - 1) {
            smoothed[i] = Point2D::new(
                0.25 * points[i - 1].x + 0.50 * points[i].x + 0.25 * points[i + 1].x,
                0.25 * points[i - 1].y + 0.50 * points[i].y + 0.25 * points[i + 1].y,
            );
        }
        smoothed[0] = p0;
        if let Some(last) = smoothed.last_mut() {
            *last = p3;
        }
        smoothed
    } else {
        points
    }
}

#[inline]
fn eval_cubic_bezier(p0: Point2D, p1: Point2D, p2: Point2D, p3: Point2D, t: f64) -> Point2D {
    let inv = 1.0 - t;
    let b0 = inv * inv * inv;
    let b1 = 3.0 * inv * inv * t;
    let b2 = 3.0 * inv * t * t;
    let b3 = t * t * t;
    Point2D::new(
        b0 * p0.x + b1 * p1.x + b2 * p2.x + b3 * p3.x,
        b0 * p0.y + b1 * p1.y + b2 * p2.y + b3 * p3.y,
    )
}
