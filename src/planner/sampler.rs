//! Fixed-rate polling sampler with exact integer remainder accumulation and overshoot.

use rand::{Rng, RngExt};

use super::MouseTick;
use super::kinematics::{ArcLengthPath, asymmetric_min_jerk};
use super::path::build_spatial_path;
use super::profiles::SpeedProfile;

/// Minimum spacing enforced between consecutive emitted ticks (ms).
const MIN_TICK_GAP_MS: f64 = 1.0;
/// Minimum total displacement eligible for 2-phase overshoot (px).
const OVERSHOOT_MIN_DIST_PX: f64 = 80.0;
/// Minimum total displacement eligible for a large ballistic overshoot (px).
const LARGE_OVERSHOOT_MIN_DIST_PX: f64 = 160.0;

/// Plans a complete relative mouse trajectory summing exactly to `(dx, dy)`.
pub(crate) fn sample_trajectory(
    dx: i32,
    dy: i32,
    speed: SpeedProfile,
    polling_hz: u32,
    rng: &mut impl Rng,
) -> Vec<MouseTick> {
    if dx == 0 && dy == 0 {
        return Vec::new();
    }

    let hz = f64::from(polling_hz.max(1));
    let dt0_ms = (1000.0 / hz).max(MIN_TICK_GAP_MS);

    let fdx = f64::from(dx);
    let fdy = f64::from(dy);
    let dist = fdx.hypot(fdy);
    let params = speed.params();

    let should_overshoot =
        dist >= OVERSHOOT_MIN_DIST_PX && rng.random::<f64>() < params.overshoot_prob;

    let mut ticks = Vec::new();
    if should_overshoot {
        let is_large = dist >= LARGE_OVERSHOOT_MIN_DIST_PX && rng.random::<f64>() < 0.28;
        let (extra_along, extra_lat, pause_ms, t_corr) = if is_large {
            let r_over = rng.random_range(0.11_f64..=0.24_f64);
            let r_lat = rng.random_range(-0.08_f64..=0.08_f64);
            (
                (dist * r_over).min(140.0),
                (dist * r_lat).clamp(-55.0, 55.0),
                rng.random_range(30.0_f64..=70.0_f64),
                rng.random_range(105.0_f64..=185.0_f64),
            )
        } else {
            let r_over = rng.random_range(0.03_f64..=0.09_f64);
            let min_extra = rng.random_range(4.0_f64..=12.0_f64);
            let r_lat = rng.random_range(-0.04_f64..=0.04_f64);
            (
                (dist * r_over).max(min_extra).min(48.0),
                (dist * r_lat).clamp(-24.0, 24.0),
                rng.random_range(18.0_f64..=45.0_f64),
                rng.random_range(65.0_f64..=120.0_f64),
            )
        };

        let ux = fdx / dist;
        let uy = fdy / dist;
        let nx = -uy;
        let ny = ux;

        let e1x = (fdx + ux * extra_along + nx * extra_lat).round() as i32;
        let e1y = (fdy + uy * extra_along + ny * extra_lat).round() as i32;

        let t1 = speed.sample_duration_ms(f64::from(e1x).hypot(f64::from(e1y)), rng);
        let alpha1 = speed.sample_alpha(rng);
        sample_stroke(e1x, e1y, speed, t1, alpha1, dt0_ms, 0.0, &mut ticks, rng);

        let last_t = ticks.last().map_or(0.0, |t| t.time_ms);
        let corr_start_ms = last_t + pause_ms;

        let rem_x = dx - e1x;
        let rem_y = dy - e1y;
        if rem_x != 0 || rem_y != 0 {
            let alpha_corr = SpeedProfile::Slow.sample_alpha(rng);
            sample_stroke(
                rem_x,
                rem_y,
                SpeedProfile::Slow,
                t_corr,
                alpha_corr,
                dt0_ms,
                corr_start_ms,
                &mut ticks,
                rng,
            );
        }
    } else {
        let duration_ms = speed.sample_duration_ms(dist, rng);
        let alpha = speed.sample_alpha(rng);
        sample_stroke(
            dx,
            dy,
            speed,
            duration_ms,
            alpha,
            dt0_ms,
            0.0,
            &mut ticks,
            rng,
        );
    }

    // Final safety guarantee: enforce exact integer sum across the entire move.
    let (sum_x, sum_y) = ticks
        .iter()
        .fold((0, 0), |(ax, ay), t| (ax + t.dx, ay + t.dy));
    let res_x = dx - sum_x;
    let res_y = dy - sum_y;
    if res_x != 0 || res_y != 0 {
        let next_t = ticks
            .last()
            .map_or(dt0_ms, |t| t.time_ms + dt0_ms.max(MIN_TICK_GAP_MS));
        ticks.push(MouseTick {
            time_ms: next_t,
            dx: res_x,
            dy: res_y,
        });
    }

    ticks
}

#[allow(clippy::too_many_arguments)]
fn sample_stroke(
    target_dx: i32,
    target_dy: i32,
    profile: SpeedProfile,
    duration_ms: f64,
    alpha: f64,
    dt0_ms: f64,
    start_offset_ms: f64,
    out: &mut Vec<MouseTick>,
    rng: &mut impl Rng,
) {
    if target_dx == 0 && target_dy == 0 {
        return;
    }

    let path_pts = build_spatial_path(f64::from(target_dx), f64::from(target_dy), profile, rng);
    let arc = ArcLengthPath::new(path_pts);

    let mut sent_x = 0_i32;
    let mut sent_y = 0_i32;
    let mut prev_emitted_t = out.last().map(|t| t.time_ms);
    let mut prev_sample_t = if start_offset_ms > 0.0 {
        start_offset_ms - dt0_ms
    } else {
        -dt0_ms
    };

    let nominal_steps = (duration_ms / dt0_ms).ceil() as usize;
    for step in 1..=nominal_steps {
        let jitter = rng.random_range(-0.25_f64..=0.25_f64);
        let raw_t = start_offset_ms + (step as f64 * dt0_ms + jitter).min(duration_ms);
        let min_t = prev_sample_t + MIN_TICK_GAP_MS;
        let t_ms = if let Some(pt) = prev_emitted_t {
            raw_t.max(min_t).max(pt + MIN_TICK_GAP_MS)
        } else {
            raw_t.max(0.0).max(min_t)
        };
        prev_sample_t = t_ms;

        let tau = ((t_ms - start_offset_ms) / duration_ms).clamp(0.0, 1.0);
        let s = asymmetric_min_jerk(tau, alpha);
        let pos = arc.lookup(s);

        let rx = pos.x.round() as i32;
        let ry = pos.y.round() as i32;
        let step_dx = rx - sent_x;
        let step_dy = ry - sent_y;

        if step_dx != 0 || step_dy != 0 {
            out.push(MouseTick {
                time_ms: t_ms,
                dx: step_dx,
                dy: step_dy,
            });
            sent_x += step_dx;
            sent_y += step_dy;
            prev_emitted_t = Some(t_ms);
        }

        if tau >= 1.0 {
            break;
        }
    }

    let res_x = target_dx - sent_x;
    let res_y = target_dy - sent_y;
    if res_x != 0 || res_y != 0 {
        let nominal_end = start_offset_ms + duration_ms + dt0_ms;
        let t_ms = prev_emitted_t.map_or(nominal_end, |pt| nominal_end.max(pt + MIN_TICK_GAP_MS));
        out.push(MouseTick {
            time_ms: t_ms,
            dx: res_x,
            dy: res_y,
        });
    }
}
