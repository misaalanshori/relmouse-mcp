//! Speed profiles, Fitts's Law duration scaling, and profile parameters.

use rand::{Rng, RngExt};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Locked Fitts's Law baseline intercept (ms).
const FITTS_A_MS: f64 = 85.0;
/// Locked Fitts's Law slope (ms).
const FITTS_B_MS: f64 = 105.0;
/// Effective target width used in Fitts's Law (px).
const FITTS_W_EFF_PX: f64 = 28.0;
/// Maximum allowed duration for a single stroke (ms).
const MAX_DURATION_MS: f64 = 2500.0;

/// Speed preset controlling trajectory duration, curvature, and overshoot rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SpeedProfile {
    /// Precise alignment and tiny nudges (no overshoot).
    Slow,
    /// Normal UI navigation and board dragging.
    Medium,
    /// Fast 3D camera pans and cross-screen sweeps.
    Fast,
}

/// Locked parameter row for a [`SpeedProfile`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProfileParams {
    pub fitts_multiplier: f64,
    pub min_duration_ms: f64,
    pub alpha_min: f64,
    pub alpha_max: f64,
    pub arc_min: f64,
    pub arc_max: f64,
    pub wind_amp_px: f64,
    pub overshoot_prob: f64,
}

impl SpeedProfile {
    /// Returns the locked parameter set from Section 2 of the specification.
    #[must_use]
    pub(crate) const fn params(self) -> ProfileParams {
        match self {
            Self::Fast => ProfileParams {
                fitts_multiplier: 0.68,
                min_duration_ms: 55.0,
                alpha_min: 0.70,
                alpha_max: 0.76,
                arc_min: 0.03,
                arc_max: 0.10,
                wind_amp_px: 0.9,
                overshoot_prob: 0.30,
            },
            Self::Medium => ProfileParams {
                fitts_multiplier: 1.00,
                min_duration_ms: 75.0,
                alpha_min: 0.76,
                alpha_max: 0.84,
                arc_min: 0.025,
                arc_max: 0.08,
                wind_amp_px: 1.2,
                overshoot_prob: 0.12,
            },
            Self::Slow => ProfileParams {
                fitts_multiplier: 1.48,
                min_duration_ms: 110.0,
                alpha_min: 0.84,
                alpha_max: 0.92,
                arc_min: 0.01,
                arc_max: 0.04,
                wind_amp_px: 0.45,
                overshoot_prob: 0.00,
            },
        }
    }

    /// Computes distance-aware stroke duration in milliseconds via Fitts's Law
    /// with clamped Gaussian variance `N(1.0, 0.08)` in `[0.82, 1.22]`.
    pub(crate) fn sample_duration_ms(self, distance_px: f64, rng: &mut impl Rng) -> f64 {
        let params = self.params();
        let base = FITTS_A_MS + FITTS_B_MS * (1.0 + distance_px / FITTS_W_EFF_PX).log2();
        let eta = sample_normal(1.0, 0.08, rng).clamp(0.82, 1.22);
        (base * params.fitts_multiplier * eta).clamp(params.min_duration_ms, MAX_DURATION_MS)
    }

    /// Draws the asymmetric minimum-jerk skew exponent `alpha`.
    pub(crate) fn sample_alpha(self, rng: &mut impl Rng) -> f64 {
        let params = self.params();
        rng.random_range(params.alpha_min..=params.alpha_max)
    }
}

/// Box-Muller standard normal transform scaled to `N(mean, std_dev)`.
fn sample_normal(mean: f64, std_dev: f64, rng: &mut impl Rng) -> f64 {
    let u1 = rng.random_range(1e-12_f64..1.0_f64);
    let u2 = rng.random_range(0.0_f64..std::f64::consts::TAU);
    let z = (-2.0 * u1.ln()).sqrt() * u2.cos();
    mean + std_dev * z
}
