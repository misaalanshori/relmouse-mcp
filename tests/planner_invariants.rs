//! Public-boundary contract tests for the trajectory planner (`planner/`).
//!
//! Pins observable invariants only (exact displacement, zero idle ticks,
//! monotonic polling clock, velocity-dependent spatial sampling density,
//! short-move cleanliness, and statistical overshoot rates).

use rand::RngExt;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;

use relmouse_mcp::planner::{MouseTick, SpeedProfile, plan_mouse_move};

const DEFAULT_POLLING_HZ: u32 = 250;

fn sum_displacement(ticks: &[MouseTick]) -> (i32, i32) {
    ticks
        .iter()
        .fold((0, 0), |(ax, ay), t| (ax + t.dx, ay + t.dy))
}

fn total_path_length(ticks: &[MouseTick]) -> f64 {
    ticks
        .iter()
        .map(|t| (f64::from(t.dx).powi(2) + f64::from(t.dy).powi(2)).sqrt())
        .sum()
}

fn max_projected_progress(ticks: &[MouseTick], dx: i32, dy: i32) -> f64 {
    let dist = (f64::from(dx).powi(2) + f64::from(dy).powi(2)).sqrt();
    if dist == 0.0 {
        return 0.0;
    }
    let ux = f64::from(dx) / dist;
    let uy = f64::from(dy) / dist;
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut max_proj = 0.0_f64;
    for t in ticks {
        cx += f64::from(t.dx);
        cy += f64::from(t.dy);
        let proj = cx * ux + cy * uy;
        if proj > max_proj {
            max_proj = proj;
        }
    }
    max_proj / dist
}

fn has_observable_overshoot(ticks: &[MouseTick], dx: i32, dy: i32) -> bool {
    max_projected_progress(ticks, dx, dy) > 1.015
}

fn mean_step_in_window(ticks: &[MouseTick], t_start_frac: f64, t_end_frac: f64) -> Option<f64> {
    let t_end = ticks.last()?.time_ms;
    let t0 = t_end * t_start_frac;
    let t1 = t_end * t_end_frac;
    let mut sum = 0.0;
    let mut count = 0usize;
    for tick in ticks {
        if tick.time_ms >= t0 && tick.time_ms <= t1 {
            sum += (f64::from(tick.dx).powi(2) + f64::from(tick.dy).powi(2)).sqrt();
            count += 1;
        }
    }
    (count > 0).then_some(sum / count as f64)
}

#[test]
fn zero_move_produces_empty_tick_list() {
    let mut rng = ChaCha8Rng::seed_from_u64(42);
    for profile in [SpeedProfile::Slow, SpeedProfile::Medium, SpeedProfile::Fast] {
        let ticks = plan_mouse_move(0, 0, profile, DEFAULT_POLLING_HZ, &mut rng);
        assert!(
            ticks.is_empty(),
            "expected empty ticks for (0,0) {profile:?}"
        );
    }
}

#[test]
fn exact_displacement_no_idle_and_monotonic_clock_across_1000_vectors() {
    let mut rng = ChaCha8Rng::seed_from_u64(0x5EED_1234);
    let profiles = [SpeedProfile::Slow, SpeedProfile::Medium, SpeedProfile::Fast];

    for i in 0..1000 {
        let profile = profiles[i % profiles.len()];
        let angle = rng.random_range(0.0..std::f64::consts::TAU);
        let dist = rng.random_range(1.0..=2000.0_f64);
        let mut dx = (angle.cos() * dist).round() as i32;
        let mut dy = (angle.sin() * dist).round() as i32;
        if dx == 0 && dy == 0 {
            dx = 1;
            dy = 0;
        }

        let ticks = plan_mouse_move(dx, dy, profile, DEFAULT_POLLING_HZ, &mut rng);
        assert!(
            !ticks.is_empty(),
            "non-zero move ({dx},{dy}) {profile:?} must emit ticks"
        );

        let (sum_x, sum_y) = sum_displacement(&ticks);
        assert_eq!(
            (sum_x, sum_y),
            (dx, dy),
            "exact displacement mismatch for ({dx},{dy}) {profile:?} case {i}"
        );

        let mut prev_t: Option<f64> = None;
        for tick in &ticks {
            assert!(
                tick.dx != 0 || tick.dy != 0,
                "idle (0,0) tick emitted in case {i} ({profile:?})"
            );
            assert!(tick.time_ms.is_finite() && tick.time_ms >= 0.0);
            if let Some(pt) = prev_t {
                assert!(
                    tick.time_ms > pt && tick.time_ms - pt >= 1.0 - 1e-9,
                    "non-monotonic or sub-1ms gap: prev={pt}, curr={} in case {i}",
                    tick.time_ms
                );
            }
            prev_t = Some(tick.time_ms);
        }
    }
}

#[test]
fn velocity_dependent_spatial_sampling_density_sparse_middle_vs_dense_tails() {
    let mut rng = ChaCha8Rng::seed_from_u64(0xCAFE_BABE);

    for (profile, target_count) in [
        (SpeedProfile::Slow, 40),
        (SpeedProfile::Medium, 30),
        (SpeedProfile::Fast, 20),
    ] {
        let mut checked = 0usize;
        let mut attempts = 0usize;
        while checked < target_count && attempts < 500 {
            attempts += 1;
            let angle = rng.random_range(0.0..std::f64::consts::TAU);
            let dist = rng.random_range(350.0..=1100.0_f64);
            let dx = (angle.cos() * dist).round() as i32;
            let dy = (angle.sin() * dist).round() as i32;

            let ticks = plan_mouse_move(dx, dy, profile, DEFAULT_POLLING_HZ, &mut rng);
            if has_observable_overshoot(&ticks, dx, dy) {
                continue;
            }

            let Some(launch) = mean_step_in_window(&ticks, 0.0, 0.12) else {
                continue;
            };
            let Some(middle) = mean_step_in_window(&ticks, 0.25, 0.50) else {
                continue;
            };
            let Some(decel) = mean_step_in_window(&ticks, 0.85, 1.0) else {
                continue;
            };

            assert!(
                middle > 2.0 * launch,
                "{profile:?} ({dx},{dy}): expected middle ({middle:.2}) > 2x launch ({launch:.2})"
            );
            assert!(
                middle > 2.0 * decel,
                "{profile:?} ({dx},{dy}): expected middle ({middle:.2}) > 2x decel ({decel:.2})"
            );
            checked += 1;
        }
        assert_eq!(
            checked, target_count,
            "failed to sample {target_count} non-overshoot moves for {profile:?}"
        );
    }
}

#[test]
fn short_moves_stay_clean_without_loops_or_overshoot() {
    let mut rng = ChaCha8Rng::seed_from_u64(0x1234_5678);
    let vectors = [
        (1, 0),
        (0, -1),
        (3, 4),
        (-6, 5),
        (8, -8),
        (12, 0),
        (0, 12),
        (-9, -7),
    ];

    for profile in [SpeedProfile::Slow, SpeedProfile::Medium, SpeedProfile::Fast] {
        for (dx, dy) in vectors {
            for _ in 0..10 {
                let ticks = plan_mouse_move(dx, dy, profile, DEFAULT_POLLING_HZ, &mut rng);
                let dist = (f64::from(dx).powi(2) + f64::from(dy).powi(2)).sqrt();
                let len = total_path_length(&ticks);
                assert_eq!(sum_displacement(&ticks), (dx, dy));
                assert!(
                    len <= 1.35 * dist + 1.5,
                    "short move ({dx},{dy}) {profile:?} looped: len={len:.2}, dist={dist:.2}"
                );
                assert!(
                    !has_observable_overshoot(&ticks, dx, dy),
                    "short move ({dx},{dy}) {profile:?} must not overshoot"
                );
            }
        }
    }
}

fn max_lateral_deviation(ticks: &[MouseTick], dx: i32, dy: i32) -> f64 {
    let dist = (f64::from(dx).powi(2) + f64::from(dy).powi(2)).sqrt();
    if dist == 0.0 {
        return 0.0;
    }
    let nx = -f64::from(dy) / dist;
    let ny = f64::from(dx) / dist;
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut max_dev = 0.0_f64;
    for t in ticks {
        cx += f64::from(t.dx);
        cy += f64::from(t.dy);
        let dev = (cx * nx + cy * ny).abs();
        if dev > max_dev {
            max_dev = dev;
        }
    }
    max_dev
}

#[test]
fn trajectories_exhibit_visible_natural_curvature() {
    let mut rng = ChaCha8Rng::seed_from_u64(0xC0FF_EE42);
    for profile in [SpeedProfile::Medium, SpeedProfile::Fast] {
        let mut devs = Vec::with_capacity(100);
        for _ in 0..100 {
            let angle = rng.random_range(0.0..std::f64::consts::TAU);
            let dx = (angle.cos() * 500.0).round() as i32;
            let dy = (angle.sin() * 500.0).round() as i32;
            let ticks = plan_mouse_move(dx, dy, profile, DEFAULT_POLLING_HZ, &mut rng);
            let dev = max_lateral_deviation(&ticks, dx, dy);
            assert!(
                dev <= 220.0,
                "{profile:?} lateral deviation {dev:.1} px exceeded 220 px cap"
            );
            devs.push(dev);
        }
        devs.sort_by(f64::total_cmp);
        let median = devs[devs.len() / 2];
        assert!(
            median >= 32.0,
            "{profile:?} median lateral curvature {median:.1} px is too straight (< 32 px)"
        );
    }
}

#[test]
fn overshoot_rates_match_profile_expectations() {
    let mut rng = ChaCha8Rng::seed_from_u64(0xBEEF_F00D);
    let trials = 200;

    let mut slow_over = 0usize;
    let mut med_over = 0usize;
    let mut fast_small_over = 0usize;
    let mut fast_large_over = 0usize;
    for _ in 0..trials {
        let slow_ticks = plan_mouse_move(500, 0, SpeedProfile::Slow, DEFAULT_POLLING_HZ, &mut rng);
        if has_observable_overshoot(&slow_ticks, 500, 0) {
            slow_over += 1;
        }
        let med_ticks = plan_mouse_move(500, 0, SpeedProfile::Medium, DEFAULT_POLLING_HZ, &mut rng);
        if has_observable_overshoot(&med_ticks, 500, 0) {
            med_over += 1;
        }
        let fast_ticks = plan_mouse_move(500, 0, SpeedProfile::Fast, DEFAULT_POLLING_HZ, &mut rng);
        let max_proj = max_projected_progress(&fast_ticks, 500, 0);
        if max_proj > 1.10 {
            fast_large_over += 1;
        } else if max_proj > 1.015 {
            fast_small_over += 1;
        }
    }

    assert_eq!(slow_over, 0, "slow profile must never overshoot");
    let med_rate = med_over as f64 / trials as f64;
    assert!(
        (0.20..=0.50).contains(&med_rate),
        "medium profile overshoot rate {med_rate:.2} outside [0.20, 0.50]"
    );
    let fast_rate = (fast_small_over + fast_large_over) as f64 / trials as f64;
    assert!(
        (0.45..=0.75).contains(&fast_rate),
        "fast profile overshoot rate {fast_rate:.2} outside [0.45, 0.75]"
    );
    assert!(
        fast_small_over >= 15,
        "expected frequent small overshoots on fast profile, got {fast_small_over}"
    );
    assert!(
        fast_large_over >= 10,
        "expected occasional large overshoots (>10%) on fast profile, got {fast_large_over}"
    );
}

#[test]
fn neural_planner_adapter_preserves_exact_displacement_and_clock() {
    use std::sync::Arc;

    use relmouse_infer::NeuralPlanner;
    use relmouse_infer::format::{NormStats, RmmModel};
    use relmouse_mcp::planner::ActivePlanner;

    let bytes = RmmModel::baseline_zero_residual(NormStats::default())
        .encode_bytes()
        .expect("encode baseline .rmm");
    let neural = NeuralPlanner::from_bytes(&bytes).expect("load baseline .rmm");
    let active = ActivePlanner::Neural {
        planner: Arc::new(neural),
        temperature: 0.85,
    };

    let mut rng = ChaCha8Rng::seed_from_u64(0x9E01_2026);
    let profiles = [SpeedProfile::Slow, SpeedProfile::Medium, SpeedProfile::Fast];
    for i in 0..100 {
        let dx = rng.random_range(-900..=900);
        let dy = rng.random_range(-600..=600);
        let is_drag = i % 3 == 0;
        let ticks = active.plan_move(
            dx,
            dy,
            profiles[i % profiles.len()],
            is_drag,
            DEFAULT_POLLING_HZ,
            &mut rng,
        );
        if dx == 0 && dy == 0 {
            assert!(ticks.is_empty());
            continue;
        }
        assert_eq!(sum_displacement(&ticks), (dx, dy), "case {i}");
        for (j, t) in ticks.iter().enumerate() {
            assert!(t.dx != 0 || t.dy != 0, "idle tick in case {i} tick {j}");
            if j > 0 {
                assert!(
                    t.time_ms - ticks[j - 1].time_ms >= 1.0 - 1e-6,
                    "clock gap too small in case {i} tick {j}"
                );
            }
        }
    }
}
