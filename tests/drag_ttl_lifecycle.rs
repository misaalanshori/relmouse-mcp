//! Public-boundary contract tests for cross-sequence drag TTL watchdog lifecycle.

use relmouse_mcp::backend::MouseButton;
use relmouse_mcp::backend::dry_run::{DryRunRecorderBackend, RecordedEvent};
use relmouse_mcp::timeline::state::{DragState, FakeClock, StateEvent};

#[test]
fn held_button_auto_releases_after_ttl_and_records_event() {
    let clock = FakeClock::new(1_000);
    let mut backend = DryRunRecorderBackend::new();
    let mut state = DragState::new(20_000, clock.clone());

    state.apply_button_down(MouseButton::Left);
    assert_eq!(state.held_buttons(), vec![MouseButton::Left]);
    assert_eq!(state.ttl_remaining_ms(), Some(20_000));

    // Not expired yet at +19_999 ms
    clock.advance_ms(19_999);
    assert!(!state.check_expired(&mut backend).unwrap());
    assert_eq!(state.held_buttons(), vec![MouseButton::Left]);
    assert_eq!(state.ttl_remaining_ms(), Some(1));
    assert!(backend.log().snapshot().is_empty());

    // Expired at +20_000 ms
    clock.advance_ms(1);
    assert!(state.check_expired(&mut backend).unwrap());
    assert!(state.held_buttons().is_empty());
    assert_eq!(state.ttl_remaining_ms(), None);

    let events = backend.log().snapshot();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].event,
        RecordedEvent::MouseButton {
            button: MouseButton::Left,
            down: false
        }
    );

    let recent = state.drain_recent_events();
    assert_eq!(
        recent,
        vec![StateEvent::AutoReleased {
            button: MouseButton::Left,
            reason: "ttl_expired".to_string(),
        }]
    );
    assert!(state.drain_recent_events().is_empty());
}

#[test]
fn valid_drag_nudge_refreshes_ttl_deadline() {
    let clock = FakeClock::new(0);
    let mut backend = DryRunRecorderBackend::new();
    let mut state = DragState::new(20_000, clock.clone());

    state.apply_button_down(MouseButton::Left);
    clock.advance_ms(12_000);
    state.refresh_ttl_if_held();
    assert_eq!(state.ttl_remaining_ms(), Some(20_000));

    // Past original 20_000 ms deadline, still within refreshed deadline
    clock.advance_ms(15_000);
    assert!(!state.check_expired(&mut backend).unwrap());
    assert_eq!(state.held_buttons(), vec![MouseButton::Left]);
    assert_eq!(state.ttl_remaining_ms(), Some(5_000));
    assert!(backend.log().snapshot().is_empty());

    // Past refreshed deadline
    clock.advance_ms(5_000);
    assert!(state.check_expired(&mut backend).unwrap());
    assert!(state.held_buttons().is_empty());
    assert_eq!(state.drain_recent_events().len(), 1);
}

#[test]
fn explicit_release_before_ttl_prevents_auto_release() {
    let clock = FakeClock::new(500);
    let mut backend = DryRunRecorderBackend::new();
    let mut state = DragState::new(20_000, clock.clone());

    state.apply_button_down(MouseButton::Left);
    clock.advance_ms(5_000);
    state.apply_button_up(MouseButton::Left);
    assert!(state.held_buttons().is_empty());
    assert_eq!(state.ttl_remaining_ms(), None);

    clock.advance_ms(30_000);
    assert!(!state.check_expired(&mut backend).unwrap());
    assert!(backend.log().snapshot().is_empty());
    assert!(state.drain_recent_events().is_empty());
}
