//! Modified WindMouse & neural CT-CVAE velocity-dependent trajectory planner.

mod kinematics;
mod path;
pub mod profiles;
mod sampler;

use std::fmt;
use std::sync::Arc;

use rand::Rng;

pub use profiles::SpeedProfile;

/// Single relative mouse tick produced by [`plan_mouse_move`] or [`ActivePlanner::plan_move`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseTick {
    /// Monotonic tick offset in milliseconds from the start of the move.
    pub time_ms: f64,
    /// Relative horizontal displacement in native pixels/counts.
    pub dx: i32,
    /// Relative vertical displacement in native pixels/counts.
    pub dy: i32,
}

/// Active trajectory planner selected via `--planner windmouse|neural`.
#[derive(Clone, Default)]
pub enum ActivePlanner {
    /// Procedural modified WindMouse engine (default).
    #[default]
    WindMouse,
    /// Learned CT-CVAE decoder loaded from a validated `.rmm` model file.
    Neural {
        planner: Arc<relmouse_infer::NeuralPlanner>,
        temperature: f32,
    },
}

impl fmt::Debug for ActivePlanner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WindMouse => f.write_str("ActivePlanner::WindMouse"),
            Self::Neural { temperature, .. } => f
                .debug_struct("ActivePlanner::Neural")
                .field("temperature", temperature)
                .finish(),
        }
    }
}

impl ActivePlanner {
    /// Plans a human-like relative mouse trajectory summing exactly to `(dx, dy)`.
    #[must_use]
    pub fn plan_move(
        &self,
        dx: i32,
        dy: i32,
        speed: SpeedProfile,
        is_drag: bool,
        polling_hz: u32,
        rng: &mut impl Rng,
    ) -> Vec<MouseTick> {
        match self {
            Self::WindMouse => plan_mouse_move(dx, dy, speed, polling_hz, rng),
            Self::Neural {
                planner,
                temperature,
            } => {
                let req = relmouse_infer::MoveRequest {
                    dx,
                    dy,
                    speed: match speed {
                        SpeedProfile::Slow => relmouse_infer::SpeedProfile::Slow,
                        SpeedProfile::Medium => relmouse_infer::SpeedProfile::Medium,
                        SpeedProfile::Fast => relmouse_infer::SpeedProfile::Fast,
                    },
                    is_drag,
                    poll_hz: polling_hz,
                    temperature: *temperature,
                };
                planner
                    .plan(req, rng)
                    .into_iter()
                    .map(|t| MouseTick {
                        time_ms: t.t_ms,
                        dx: t.dx,
                        dy: t.dy,
                    })
                    .collect()
            }
        }
    }
}

/// Plans a human-like relative mouse trajectory using the default WindMouse planner.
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
