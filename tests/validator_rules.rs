//! Public-boundary contract tests for timeline validation and compilation.

use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;

use relmouse_mcp::backend::{KeyCode, MouseButton};
use relmouse_mcp::planner::SpeedProfile;
use relmouse_mcp::timeline::{
    Action, ButtonMode, CompileContext, EventKind, ValidationErrorCode, compile_timeline,
};

fn ctx(held: &[MouseButton]) -> CompileContext {
    CompileContext {
        image_width: 1280,
        image_height: 720,
        native_client_width: 1920,
        native_client_height: 1080,
        polling_hz: 250,
        initial_held_buttons: held.to_vec(),
        soft_rule: false,
        planner: relmouse_mcp::planner::ActivePlanner::WindMouse,
    }
}

fn compile(actions: Vec<Action>, held: &[MouseButton]) -> relmouse_mcp::timeline::CompiledTimeline {
    let mut rng = ChaCha8Rng::seed_from_u64(0xABCD_1234);
    compile_timeline(&actions, &ctx(held), &mut rng).expect("expected valid timeline")
}

fn expect_err(actions: Vec<Action>, held: &[MouseButton], expected: ValidationErrorCode) {
    let mut rng = ChaCha8Rng::seed_from_u64(0xABCD_1234);
    let err = compile_timeline(&actions, &ctx(held), &mut rng)
        .expect_err("expected timeline validation error");
    assert_eq!(
        err.code, expected,
        "wrong error code: got {:?} ({}), expected {:?}",
        err.code, err.message, expected
    );
}

#[test]
fn rejects_mouse_button_after_mouse_move_by_timestamp_and_chaining() {
    // Direct click after move start
    expect_err(
        vec![
            Action::MouseMove {
                id: Some("m1".into()),
                dx: 200,
                dy: 0,
                speed: SpeedProfile::Medium,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Click,
                start_ms: Some(10),
                after: None,
                delay_ms: None,
            },
        ],
        &[],
        ValidationErrorCode::ButtonAfterMove,
    );

    // Same-timestamp click at move start is also forbidden
    expect_err(
        vec![
            Action::MouseMove {
                id: None,
                dx: 100,
                dy: 0,
                speed: SpeedProfile::Fast,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Down,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
        ],
        &[],
        ValidationErrorCode::ButtonAfterMove,
    );

    // Transitive after move -> key -> button up
    expect_err(
        vec![
            Action::MouseMove {
                id: Some("m1".into()),
                dx: 50,
                dy: 0,
                speed: SpeedProfile::Slow,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::Key {
                id: Some("k1".into()),
                key: KeyCode::W,
                duration_ms: Some(60),
                start_ms: None,
                after: Some("m1".into()),
                delay_ms: Some(0),
            },
            Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Up,
                start_ms: None,
                after: Some("k1".into()),
                delay_ms: Some(0),
            },
        ],
        &[MouseButton::Left],
        ValidationErrorCode::ButtonAfterMove,
    );

    // Click whose hold extends past a subsequent move start
    expect_err(
        vec![
            Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Click,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseMove {
                id: None,
                dx: 120,
                dy: 0,
                speed: SpeedProfile::Medium,
                start_ms: Some(20),
                after: None,
                delay_ms: None,
            },
        ],
        &[],
        ValidationErrorCode::ButtonAfterMove,
    );
}

#[test]
fn enforces_button_state_machine_integrity() {
    // Up without held button
    expect_err(
        vec![Action::MouseButton {
            id: None,
            button: MouseButton::Left,
            mode: ButtonMode::Up,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[],
        ValidationErrorCode::InvalidButtonState,
    );

    // Double down within same sequence
    expect_err(
        vec![
            Action::MouseButton {
                id: Some("d1".into()),
                button: MouseButton::Left,
                mode: ButtonMode::Down,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Down,
                start_ms: None,
                after: Some("d1".into()),
                delay_ms: Some(50),
            },
        ],
        &[],
        ValidationErrorCode::InvalidButtonState,
    );

    // Down when already held from prior sequence
    expect_err(
        vec![Action::MouseButton {
            id: None,
            button: MouseButton::Left,
            mode: ButtonMode::Down,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[MouseButton::Left],
        ValidationErrorCode::InvalidButtonState,
    );

    // Click while already held
    expect_err(
        vec![Action::MouseButton {
            id: None,
            button: MouseButton::Right,
            mode: ButtonMode::Click,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[MouseButton::Right],
        ValidationErrorCode::InvalidButtonState,
    );
}

#[test]
fn rejects_overlapping_mouse_moves_and_overlapping_same_keys() {
    expect_err(
        vec![
            Action::MouseMove {
                id: None,
                dx: 400,
                dy: 0,
                speed: SpeedProfile::Slow,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseMove {
                id: None,
                dx: 0,
                dy: 200,
                speed: SpeedProfile::Slow,
                start_ms: Some(50),
                after: None,
                delay_ms: None,
            },
        ],
        &[],
        ValidationErrorCode::OverlappingMove,
    );

    expect_err(
        vec![
            Action::Key {
                id: None,
                key: KeyCode::W,
                duration_ms: Some(500),
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::Key {
                id: None,
                key: KeyCode::W,
                duration_ms: Some(200),
                start_ms: Some(250),
                after: None,
                delay_ms: None,
            },
        ],
        &[],
        ValidationErrorCode::OverlappingKey,
    );
}

#[test]
fn rejects_invalid_dag_references_cycles_duplicates_and_mixing() {
    // Duplicate ID
    expect_err(
        vec![
            Action::Key {
                id: Some("dup".into()),
                key: KeyCode::A,
                duration_ms: Some(50),
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::Key {
                id: Some("dup".into()),
                key: KeyCode::D,
                duration_ms: Some(50),
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
        ],
        &[],
        ValidationErrorCode::DuplicateId,
    );

    // Unknown after reference
    expect_err(
        vec![Action::Key {
            id: None,
            key: KeyCode::F,
            duration_ms: Some(50),
            start_ms: None,
            after: Some("missing".into()),
            delay_ms: None,
        }],
        &[],
        ValidationErrorCode::UnknownDependency,
    );

    // Mixing start_ms and after
    expect_err(
        vec![
            Action::Key {
                id: Some("a".into()),
                key: KeyCode::A,
                duration_ms: Some(50),
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::Key {
                id: None,
                key: KeyCode::D,
                duration_ms: Some(50),
                start_ms: Some(100),
                after: Some("a".into()),
                delay_ms: None,
            },
        ],
        &[],
        ValidationErrorCode::ConflictingTiming,
    );

    // Cyclic after graph
    expect_err(
        vec![
            Action::Key {
                id: Some("a".into()),
                key: KeyCode::A,
                duration_ms: Some(50),
                start_ms: None,
                after: Some("b".into()),
                delay_ms: None,
            },
            Action::Key {
                id: Some("b".into()),
                key: KeyCode::D,
                duration_ms: Some(50),
                start_ms: None,
                after: Some("a".into()),
                delay_ms: None,
            },
        ],
        &[],
        ValidationErrorCode::CyclicDependency,
    );
}

#[test]
fn rejects_bounds_and_structural_violations() {
    // Empty actions
    expect_err(vec![], &[], ValidationErrorCode::InvalidBounds);

    // More than 24 actions
    let many = (0..25)
        .map(|i| Action::Key {
            id: None,
            key: KeyCode::W,
            duration_ms: Some(30),
            start_ms: Some(i * 100),
            after: None,
            delay_ms: None,
        })
        .collect();
    expect_err(many, &[], ValidationErrorCode::InvalidBounds);

    // Invalid ID pattern
    expect_err(
        vec![Action::Key {
            id: Some("bad id!".into()),
            key: KeyCode::W,
            duration_ms: Some(50),
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[],
        ValidationErrorCode::InvalidBounds,
    );

    // Out-of-range dx / delta / duration_ms
    expect_err(
        vec![Action::MouseMove {
            id: None,
            dx: 4001,
            dy: 0,
            speed: SpeedProfile::Fast,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[],
        ValidationErrorCode::InvalidBounds,
    );
    expect_err(
        vec![Action::MouseScroll {
            id: None,
            delta: 0,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[],
        ValidationErrorCode::InvalidBounds,
    );
    expect_err(
        vec![Action::MouseScroll {
            id: None,
            delta: -16,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[],
        ValidationErrorCode::InvalidBounds,
    );
    expect_err(
        vec![Action::Key {
            id: None,
            key: KeyCode::W,
            duration_ms: Some(20),
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[],
        ValidationErrorCode::InvalidBounds,
    );

    // Total duration > 8000 ms
    expect_err(
        vec![Action::Key {
            id: None,
            key: KeyCode::W,
            duration_ms: Some(1000),
            start_ms: Some(7500),
            after: None,
            delay_ms: None,
        }],
        &[],
        ValidationErrorCode::DurationExceeded,
    );
}

#[test]
fn permits_drag_turn_2_with_grab_settle_gap_and_preserves_held_state() {
    let timeline = compile(
        vec![
            Action::MouseButton {
                id: Some("grab".into()),
                button: MouseButton::Left,
                mode: ButtonMode::Down,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseMove {
                id: Some("drag".into()),
                dx: 200,
                dy: -100,
                speed: SpeedProfile::Medium,
                start_ms: None,
                after: Some("grab".into()),
                delay_ms: Some(0),
            },
        ],
        &[],
    );

    assert_eq!(timeline.final_held_buttons, vec![MouseButton::Left]);
    assert_eq!(timeline.net_mouse_image_px, (200, -100));

    let down_ev = timeline
        .events
        .iter()
        .find(|e| {
            matches!(
                e.kind,
                EventKind::MouseButton {
                    button: MouseButton::Left,
                    down: true
                }
            )
        })
        .expect("missing down event");
    let first_move = timeline
        .events
        .iter()
        .find(|e| matches!(e.kind, EventKind::MoveRel { .. }))
        .expect("missing move event");

    assert!(
        first_move.time_us >= down_ev.time_us + 25_000,
        "grab settle gap too short: down={}us, first_move={}us",
        down_ev.time_us,
        first_move.time_us
    );
}

#[test]
fn permits_double_click_concurrent_keys_scroll_expansion_nudge_and_drop() {
    // Double click at t=0
    let dbl = compile(
        vec![
            Action::MouseButton {
                id: Some("c1".into()),
                button: MouseButton::Left,
                mode: ButtonMode::Click,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseButton {
                id: Some("c2".into()),
                button: MouseButton::Left,
                mode: ButtonMode::Click,
                start_ms: None,
                after: Some("c1".into()),
                delay_ms: Some(60),
            },
        ],
        &[],
    );
    assert!(dbl.final_held_buttons.is_empty());
    let btn_events: Vec<_> = dbl
        .events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::MouseButton { .. }))
        .collect();
    assert_eq!(btn_events.len(), 4);

    // Concurrent W + Shift + MouseMove
    let steer = compile(
        vec![
            Action::Key {
                id: None,
                key: KeyCode::W,
                duration_ms: Some(900),
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::Key {
                id: None,
                key: KeyCode::Shift,
                duration_ms: Some(900),
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseMove {
                id: None,
                dx: 240,
                dy: 0,
                speed: SpeedProfile::Fast,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
        ],
        &[],
    );
    assert_eq!(steer.net_mouse_image_px, (240, 0));
    let sum_native = steer
        .events
        .iter()
        .fold((0, 0), |(ax, ay), e| match e.kind {
            EventKind::MoveRel { dx, dy } => (ax + dx, ay + dy),
            _ => (ax, ay),
        });
    // 1920/1280 = 1.5 -> 240 * 1.5 = 360 native px
    assert_eq!(sum_native, (360, 0));

    // Multi-notch scroll expansion
    let scroll = compile(
        vec![Action::MouseScroll {
            id: None,
            delta: -3,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[],
    );
    let notches: Vec<_> = scroll
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Scroll { delta } => Some((e.time_us, delta)),
            _ => None,
        })
        .collect();
    assert_eq!(notches.len(), 3);
    assert!(notches.iter().all(|&(_, d)| d == -1));
    assert!(notches[1].0 - notches[0].0 >= 45_000);
    assert!(notches[2].0 - notches[1].0 >= 45_000);

    // Drag nudge while held + standalone up
    let nudge = compile(
        vec![Action::MouseMove {
            id: None,
            dx: 12,
            dy: -8,
            speed: SpeedProfile::Slow,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[MouseButton::Left],
    );
    assert_eq!(nudge.final_held_buttons, vec![MouseButton::Left]);

    let drop = compile(
        vec![Action::MouseButton {
            id: None,
            button: MouseButton::Left,
            mode: ButtonMode::Up,
            start_ms: Some(0),
            after: None,
            delay_ms: None,
        }],
        &[MouseButton::Left],
    );
    assert!(drop.final_held_buttons.is_empty());

    // Sequential moves chained via after
    let chained = compile(
        vec![
            Action::MouseMove {
                id: Some("m1".into()),
                dx: 100,
                dy: 0,
                speed: SpeedProfile::Fast,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseMove {
                id: Some("m2".into()),
                dx: 0,
                dy: 100,
                speed: SpeedProfile::Fast,
                start_ms: None,
                after: Some("m1".into()),
                delay_ms: Some(20),
            },
        ],
        &[],
    );
    assert_eq!(chained.net_mouse_image_px, (100, 100));
}

#[test]
fn soft_rule_permits_button_after_move_while_preserving_other_invariants() {
    let mut soft_ctx = ctx(&[]);
    soft_ctx.soft_rule = true;
    let mut rng = ChaCha8Rng::seed_from_u64(0x50F7_1234);

    // 1. Move -> click in one sequence
    let move_click = compile_timeline(
        &[
            Action::MouseMove {
                id: Some("m1".into()),
                dx: 180,
                dy: -60,
                speed: SpeedProfile::Medium,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Click,
                start_ms: None,
                after: Some("m1".into()),
                delay_ms: Some(20),
            },
        ],
        &soft_ctx,
        &mut rng,
    )
    .expect("soft_rule must allow click chained after move");

    let last_move_us = move_click
        .events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::MoveRel { .. }))
        .map(|e| e.time_us)
        .max()
        .expect("move events");
    let first_click_us = move_click
        .events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::MouseButton { .. }))
        .map(|e| e.time_us)
        .min()
        .expect("click events");
    assert!(first_click_us >= last_move_us + 20_000);
    assert!(move_click.final_held_buttons.is_empty());

    // 2. Single-turn move -> down -> drag -> up
    let one_turn_drag = compile_timeline(
        &[
            Action::MouseMove {
                id: Some("to_src".into()),
                dx: 100,
                dy: 40,
                speed: SpeedProfile::Medium,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseButton {
                id: Some("grab".into()),
                button: MouseButton::Left,
                mode: ButtonMode::Down,
                start_ms: None,
                after: Some("to_src".into()),
                delay_ms: Some(25),
            },
            Action::MouseMove {
                id: Some("drag".into()),
                dx: 200,
                dy: -20,
                speed: SpeedProfile::Medium,
                start_ms: None,
                after: Some("grab".into()),
                delay_ms: Some(0),
            },
            Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Up,
                start_ms: None,
                after: Some("drag".into()),
                delay_ms: Some(20),
            },
        ],
        &soft_ctx,
        &mut rng,
    )
    .expect("soft_rule must allow full move->down->drag->up");
    assert!(one_turn_drag.final_held_buttons.is_empty());

    // 3. Other invariants still enforced under soft_rule
    let bad_state = compile_timeline(
        &[
            Action::MouseMove {
                id: Some("m1".into()),
                dx: 50,
                dy: 0,
                speed: SpeedProfile::Slow,
                start_ms: Some(0),
                after: None,
                delay_ms: None,
            },
            Action::MouseButton {
                id: None,
                button: MouseButton::Left,
                mode: ButtonMode::Up,
                start_ms: None,
                after: Some("m1".into()),
                delay_ms: None,
            },
        ],
        &soft_ctx,
        &mut rng,
    )
    .expect_err("up without held button must still fail under soft_rule");
    assert_eq!(bad_state.code, ValidationErrorCode::InvalidButtonState);
}
