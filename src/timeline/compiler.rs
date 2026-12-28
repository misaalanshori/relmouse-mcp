//! Compiles validated `act` timelines into microsecond-scheduled event streams.

use std::collections::BTreeSet;

use rand::{Rng, RngExt};

use crate::backend::MouseButton;
use crate::planner::ActivePlanner;

use super::validator::{ActionInterval, validate_resolved_intervals, validate_structure_and_dag};
use super::{Action, ButtonMode, CompiledTimeline, EventKind, ScheduledEvent, ValidationError};

/// Resolution and state context needed to compile an `act` timeline.
#[derive(Debug, Clone)]
pub struct CompileContext {
    pub image_width: u32,
    pub image_height: u32,
    pub native_client_width: u32,
    pub native_client_height: u32,
    pub polling_hz: u32,
    pub initial_held_buttons: Vec<MouseButton>,
    pub soft_rule: bool,
    pub planner: ActivePlanner,
}

impl Default for CompileContext {
    fn default() -> Self {
        Self {
            image_width: 1280,
            image_height: 720,
            native_client_width: 1280,
            native_client_height: 720,
            polling_hz: 250,
            initial_held_buttons: Vec::new(),
            soft_rule: false,
            planner: ActivePlanner::WindMouse,
        }
    }
}

/// Validates, scales, humanizes, and compiles `actions` into a sorted event queue.
///
/// # Errors
/// Returns [`ValidationError`] if any of the timeline safety invariants fail.
pub fn compile_timeline(
    actions: &[Action],
    ctx: &CompileContext,
    rng: &mut impl Rng,
) -> Result<CompiledTimeline, ValidationError> {
    let dag = validate_structure_and_dag(actions, ctx.soft_rule)?;

    let scale_x = if ctx.image_width > 0 {
        f64::from(ctx.native_client_width) / f64::from(ctx.image_width)
    } else {
        1.0
    };
    let scale_y = if ctx.image_height > 0 {
        f64::from(ctx.native_client_height) / f64::from(ctx.image_height)
    } else {
        1.0
    };

    let mut events = Vec::new();
    let mut intervals = vec![
        ActionInterval {
            action_idx: 0,
            start_us: 0,
            end_us: 0,
        };
        actions.len()
    ];
    let mut net_dx_img = 0_i32;
    let mut net_dy_img = 0_i32;
    let mut held_buttons: BTreeSet<MouseButton> =
        ctx.initial_held_buttons.iter().copied().collect();

    for &idx in &dag.topo_order {
        let action = &actions[idx];
        let mut start_us = if let Some(parent) = dag.dep_idx[idx] {
            let parent_end_us = intervals[parent].end_us;
            let mut delay_ms = action.delay_ms().unwrap_or(0);
            // Invariant 7: enforce 25-55 ms grab-settle gap when dragging right after down.
            if matches!(action, Action::MouseMove { .. })
                && matches!(
                    actions[parent],
                    Action::MouseButton {
                        mode: ButtonMode::Down,
                        ..
                    }
                )
                && delay_ms < 25
            {
                delay_ms = rng.random_range(25..=55);
            }
            parent_end_us.saturating_add(delay_ms.saturating_mul(1_000))
        } else {
            action.start_ms().unwrap_or(0).saturating_mul(1_000)
        };

        let end_us = match action {
            Action::MouseMove { dx, dy, speed, .. } => {
                net_dx_img = net_dx_img.saturating_add(*dx);
                net_dy_img = net_dy_img.saturating_add(*dy);

                let scaled_dx = (f64::from(*dx) * scale_x).round() as i32;
                let scaled_dy = (f64::from(*dy) * scale_y).round() as i32;
                let is_drag = !held_buttons.is_empty();

                let ticks = ctx.planner.plan_move(
                    scaled_dx,
                    scaled_dy,
                    *speed,
                    is_drag,
                    ctx.polling_hz,
                    rng,
                );
                let mut last_us = start_us;
                for tick in ticks {
                    let offset_us = (tick.time_ms * 1_000.0).round().max(0.0) as u64;
                    let ev_us = start_us.saturating_add(offset_us);
                    last_us = last_us.max(ev_us);
                    events.push(ScheduledEvent {
                        time_us: ev_us,
                        kind: EventKind::MoveRel {
                            dx: tick.dx,
                            dy: tick.dy,
                        },
                    });
                }
                last_us
            }
            Action::MouseButton { button, mode, .. } => match mode {
                ButtonMode::Down => {
                    held_buttons.insert(*button);
                    events.push(ScheduledEvent {
                        time_us: start_us,
                        kind: EventKind::MouseButton {
                            button: *button,
                            down: true,
                        },
                    });
                    start_us
                }
                ButtonMode::Up => {
                    held_buttons.remove(button);
                    events.push(ScheduledEvent {
                        time_us: start_us,
                        kind: EventKind::MouseButton {
                            button: *button,
                            down: false,
                        },
                    });
                    start_us
                }
                ButtonMode::Click => {
                    let hold_us = rng.random_range(50_000_u64..=105_000_u64);
                    let up_us = start_us.saturating_add(hold_us);
                    events.push(ScheduledEvent {
                        time_us: start_us,
                        kind: EventKind::MouseButton {
                            button: *button,
                            down: true,
                        },
                    });
                    events.push(ScheduledEvent {
                        time_us: up_us,
                        kind: EventKind::MouseButton {
                            button: *button,
                            down: false,
                        },
                    });
                    up_us
                }
            },
            Action::MouseScroll { delta, .. } => {
                let sign = if *delta > 0 { 1 } else { -1 };
                let count = delta.unsigned_abs();
                let mut cursor_us = start_us;
                for i in 0..count {
                    if i > 0 {
                        cursor_us =
                            cursor_us.saturating_add(rng.random_range(45_000_u64..=95_000_u64));
                    }
                    events.push(ScheduledEvent {
                        time_us: cursor_us,
                        kind: EventKind::Scroll { delta: sign },
                    });
                }
                cursor_us
            }
            Action::Key {
                key, duration_ms, ..
            } => {
                let dur_us = match duration_ms {
                    Some(ms) => ms.saturating_mul(1_000),
                    None => rng.random_range(55_000_u64..=95_000_u64),
                };
                let up_us = start_us.saturating_add(dur_us);
                events.push(ScheduledEvent {
                    time_us: start_us,
                    kind: EventKind::Key {
                        key: *key,
                        down: true,
                    },
                });
                events.push(ScheduledEvent {
                    time_us: up_us,
                    kind: EventKind::Key {
                        key: *key,
                        down: false,
                    },
                });
                up_us
            }
        };

        // Ensure zero-delta move still preserves start timestamp accurately.
        if end_us < start_us {
            start_us = end_us;
        }
        intervals[idx] = ActionInterval {
            action_idx: idx,
            start_us,
            end_us,
        };
    }

    let final_held_buttons = validate_resolved_intervals(
        actions,
        &intervals,
        &ctx.initial_held_buttons,
        ctx.soft_rule,
    )?;

    events.sort_by_key(|ev| (ev.time_us, event_order_key(ev.kind)));
    let total_duration_us = events.last().map_or(0, |e| e.time_us);

    Ok(CompiledTimeline {
        events,
        total_duration_ms: total_duration_us.div_ceil(1_000),
        final_held_buttons,
        net_mouse_image_px: (net_dx_img, net_dy_img),
    })
}

/// Tie-breaker ensuring button releases/presses preserve causal order at identical timestamps.
const fn event_order_key(kind: EventKind) -> u8 {
    match kind {
        EventKind::MouseButton { down: false, .. } => 0,
        EventKind::MouseButton { down: true, .. } => 1,
        EventKind::Key { down: false, .. } => 2,
        EventKind::Key { down: true, .. } => 3,
        EventKind::Scroll { .. } => 4,
        EventKind::MoveRel { .. } => 5,
    }
}
