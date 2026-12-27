//! Modified WindMouse & velocity-dependent spatial sampling trajectory planner.

mod kinematics;
mod path;
pub mod profiles;
mod sampler;

use rand::Rng;

pub use profiles::SpeedProfile;

/// Single relative mouse tick produced by [`plan_mouse_move`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseTick {
    /// Monotonic tick offset in milliseconds from the start of the move.
    pub time_ms: f64,
    /// Relative horizontal displacement in native pixels/counts.
    pub dx: i32,
    /// Relative vertical displacement in native pixels/counts.
    pub dy: i32,
}

/// Plans a human-like relative mouse trajectory summing exactly to `(dx, dy)`.
///
/// Returns an empty vector when `(dx, dy) == (0, 0)`. Never emits idle `(0, 0)` ticks.
#[must_use]
pub fn plan_mouse_move(
    dx: i32,
    dy: i32,
    speed: SpeedProfile,
    polling_hz: u32,
    rng: &mut impl Rng,
) -> Vec<MouseTick> {
    sampler::sample_trajectory(dx, dy, speed, polling_hz, rng)
}
