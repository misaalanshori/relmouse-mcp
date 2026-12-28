//! Tier-1 deterministic scheduler tests using `DryRunRecorderBackend` and `InstantTimer`.

use std::sync::Arc;

use relmouse_mcp::backend::MouseButton;
use relmouse_mcp::backend::dry_run::{DryRunRecorderBackend, RecordedEvent};
use relmouse_mcp::os::focus::{ClientRect, CursorState, FakeFocusProvider, TargetWindowSnapshot};
use relmouse_mcp::os::killswitch::{AbortReason, AbortSignal};
use relmouse_mcp::scheduler::timer_win32::InstantTimer;
use relmouse_mcp::scheduler::{SchedulerError, SchedulerWorker};
use relmouse_mcp::timeline::state::{DragState, FakeClock};
use relmouse_mcp::timeline::{CompiledTimeline, EventKind, ScheduledEvent};

fn focused_snapshot(focused: bool) -> TargetWindowSnapshot {
    TargetWindowSnapshot {
        hwnd: 0x1234,
        client_rect: ClientRect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        },
        is_focused: focused,
        cursor: CursorState::Visible2D { x: 400, y: 300 },
    }
}

#[test]
fn rejects_execution_when_target_window_is_not_focused() {
    let backend = DryRunRecorderBackend::new();
    let log = backend.log();
    let focus = Arc::new(FakeFocusProvider::new(Some(focused_snapshot(false))));
    let clock = FakeClock::new(0);
    let drag_state = DragState::new(20_000, clock);
    let abort = AbortSignal::new();

    let worker = SchedulerWorker::spawn(
        backend,
        InstantTimer::new(),
        focus,
        drag_state,
        abort,
        false,
    )
    .expect("spawn scheduler");

    let timeline = CompiledTimeline {
        events: vec![ScheduledEvent {
            time_us: 0,
            kind: EventKind::MoveRel { dx: 10, dy: 5 },
        }],
        total_duration_ms: 0,
        final_held_buttons: vec![],
        net_mouse_image_px: (10, 5),
    };

    let err = worker
        .handle()
        .execute(timeline, true)
        .expect_err("must reject unfocused window");
    assert!(matches!(err, SchedulerError::TargetNotFocused));
    assert!(
        log.snapshot().is_empty(),
        "must emit zero events when unfocused"
    );
}

#[test]
fn dispatches_events_in_order_and_updates_held_state() {
    let backend = DryRunRecorderBackend::new();
    let log = backend.log();
    let focus = Arc::new(FakeFocusProvider::new(Some(focused_snapshot(true))));
    let clock = FakeClock::new(100);
    let drag_state = DragState::new(20_000, clock.clone());
    let abort = AbortSignal::new();

    let worker = SchedulerWorker::spawn(
        backend,
        InstantTimer::new(),
        focus,
        drag_state,
        abort,
        false,
    )
    .expect("spawn scheduler");

    let timeline = CompiledTimeline {
        events: vec![
            ScheduledEvent {
                time_us: 0,
                kind: EventKind::MouseButton {
                    button: MouseButton::Left,
                    down: true,
                },
            },
            ScheduledEvent {
                time_us: 35_000,
                kind: EventKind::MoveRel { dx: 25, dy: -10 },
            },
        ],
        total_duration_ms: 35,
        final_held_buttons: vec![MouseButton::Left],
        net_mouse_image_px: (25, -10),
    };

    let report = worker.handle().execute(timeline, true).expect("execute");
    assert!(report.completed);
    assert!(!report.aborted);
    assert_eq!(report.held_buttons, vec![MouseButton::Left]);
    assert_eq!(report.drag_ttl_remaining_ms, Some(20_000));

    let events = log.snapshot();
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[0].event,
        RecordedEvent::MouseButton {
            button: MouseButton::Left,
            down: true
        }
    );
    assert_eq!(events[1].event, RecordedEvent::MoveRel { dx: 25, dy: -10 });

    // Trigger TTL expiration via query_state
    clock.advance_ms(20_000);
    let snap = worker.handle().query_state().expect("query state");
    assert!(snap.held_buttons.is_empty());
    assert_eq!(snap.recent_events.len(), 1);
}

#[test]
fn abort_signal_releases_all_inputs_and_clears_held_state() {
    let backend = DryRunRecorderBackend::new();
    let log = backend.log();
    let focus = Arc::new(FakeFocusProvider::new(Some(focused_snapshot(true))));
    let clock = FakeClock::new(0);
    let drag_state = DragState::new(20_000, clock);
    let abort = AbortSignal::new();

    let worker = SchedulerWorker::spawn(
        backend,
        InstantTimer::new(),
        focus,
        drag_state,
        abort.clone(),
        false,
    )
    .expect("spawn scheduler");

    // Pre-trigger shutdown so execute observes permanent abort immediately.
    abort.trigger(AbortReason::Shutdown);

    let timeline = CompiledTimeline {
        events: vec![ScheduledEvent {
            time_us: 0,
            kind: EventKind::MoveRel { dx: 50, dy: 0 },
        }],
        total_duration_ms: 0,
        final_held_buttons: vec![],
        net_mouse_image_px: (50, 0),
    };

    let report = worker
        .handle()
        .execute(timeline, true)
        .expect("aborted report");
    assert!(!report.completed);
    assert!(report.aborted);
    assert_eq!(report.abort_reason, Some(AbortReason::Shutdown));
    assert!(log.snapshot().is_empty());
}

#[test]
fn mid_sequence_abort_emits_release_all_and_clears_held_buttons() {
    use relmouse_mcp::scheduler::WaitTimer;
    use std::sync::atomic::AtomicBool;

    struct AbortOnSecondWait {
        abort: AbortSignal,
        calls: usize,
    }

    impl WaitTimer for AbortOnSecondWait {
        fn reset_epoch(&mut self) {
            self.calls = 0;
        }
        fn elapsed_us(&self) -> u64 {
            (self.calls as u64) * 10_000
        }
        fn wait_until_us(&mut self, _target_us: u64, _abort_flag: &AtomicBool) -> bool {
            self.calls += 1;
            if self.calls == 2 {
                self.abort.trigger(AbortReason::Killswitch);
                return false;
            }
            true
        }
    }

    let backend = DryRunRecorderBackend::new();
    let log = backend.log();
    let focus = Arc::new(FakeFocusProvider::new(Some(focused_snapshot(true))));
    let clock = FakeClock::new(0);
    let drag_state = DragState::new(20_000, clock);
    let abort = AbortSignal::new();

    let timer = AbortOnSecondWait {
        abort: abort.clone(),
        calls: 0,
    };
    let worker = SchedulerWorker::spawn(backend, timer, focus, drag_state, abort, false)
        .expect("spawn scheduler");

    let timeline = CompiledTimeline {
        events: vec![
            ScheduledEvent {
                time_us: 0,
                kind: EventKind::MouseButton {
                    button: MouseButton::Left,
                    down: true,
                },
            },
            ScheduledEvent {
                time_us: 30_000,
                kind: EventKind::MoveRel { dx: 100, dy: 0 },
            },
        ],
        total_duration_ms: 30,
        final_held_buttons: vec![MouseButton::Left],
        net_mouse_image_px: (100, 0),
    };

    let report = worker
        .handle()
        .execute(timeline, true)
        .expect("aborted report");
    assert!(!report.completed);
    assert!(report.aborted);
    assert_eq!(report.abort_reason, Some(AbortReason::Killswitch));
    assert!(report.held_buttons.is_empty());

    let events = log.snapshot();
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[0].event,
        RecordedEvent::MouseButton {
            button: MouseButton::Left,
            down: true
        }
    );
    assert_eq!(events[1].event, RecordedEvent::ReleaseAll);
}

#[test]
fn rejects_execution_during_user_override_cooldown() {
    let backend = DryRunRecorderBackend::new();
    let log = backend.log();
    let focus = Arc::new(FakeFocusProvider::new(Some(focused_snapshot(true))));
    let clock = FakeClock::new(0);
    let drag_state = DragState::new(20_000, clock);
    let abort = AbortSignal::new();
    abort.mark_user_activity(2_000);

    let worker = SchedulerWorker::spawn(
        backend,
        InstantTimer::new(),
        focus,
        drag_state,
        abort,
        false,
    )
    .expect("spawn scheduler");

    let timeline = CompiledTimeline {
        events: vec![ScheduledEvent {
            time_us: 0,
            kind: EventKind::MoveRel { dx: 15, dy: 0 },
        }],
        total_duration_ms: 0,
        final_held_buttons: vec![],
        net_mouse_image_px: (15, 0),
    };

    let err = worker
        .handle()
        .execute(timeline, true)
        .expect_err("must reject during active user override cooldown");
    assert!(matches!(
        err,
        SchedulerError::UserOverrideActive { remaining_ms } if remaining_ms > 0
    ));
    assert!(log.snapshot().is_empty());
}
