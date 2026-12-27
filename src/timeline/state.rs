//! Cross-sequence held mouse button state and watchdog TTL management.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::backend::{BackendError, InputBackend, MouseButton};

/// Monotonic millisecond clock abstraction for deterministic TTL testing.
pub trait Clock: Send + Sync + Clone + 'static {
    /// Returns monotonic elapsed milliseconds.
    fn now_ms(&self) -> u64;
}

/// Production monotonic clock backed by [`std::time::Instant`].
#[derive(Debug, Clone)]
pub struct MonotonicClock {
    origin: Instant,
}

impl MonotonicClock {
    /// Creates a new monotonic clock anchored at now.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for MonotonicClock {
    fn now_ms(&self) -> u64 {
        self.origin.elapsed().as_millis() as u64
    }
}

/// Deterministic injectable clock for unit and integration tests.
#[derive(Debug, Clone)]
pub struct FakeClock {
    now_ms: Arc<AtomicU64>,
}

impl FakeClock {
    /// Creates a fake clock initialized to `initial_ms`.
    #[must_use]
    pub fn new(initial_ms: u64) -> Self {
        Self {
            now_ms: Arc::new(AtomicU64::new(initial_ms)),
        }
    }

    /// Advances the clock forward by `delta_ms`.
    pub fn advance_ms(&self, delta_ms: u64) {
        self.now_ms.fetch_add(delta_ms, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

/// Asynchronous state transition reported on the next `observe` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StateEvent {
    AutoReleased { button: MouseButton, reason: String },
}

/// Tracks held mouse buttons and enforces the cross-sequence drag TTL watchdog.
#[derive(Debug)]
pub struct DragState<C: Clock = MonotonicClock> {
    ttl_ms: u64,
    clock: C,
    held: BTreeSet<MouseButton>,
    deadline_ms: Option<u64>,
    recent_events: VecDeque<StateEvent>,
}

impl<C: Clock> DragState<C> {
    /// Creates a new empty [`DragState`] with the given watchdog timeout (ms).
    #[must_use]
    pub fn new(ttl_ms: u64, clock: C) -> Self {
        Self {
            ttl_ms,
            clock,
            held: BTreeSet::new(),
            deadline_ms: None,
            recent_events: VecDeque::new(),
        }
    }

    /// Records a button press and starts/refreshes the watchdog deadline.
    pub fn apply_button_down(&mut self, button: MouseButton) {
        self.held.insert(button);
        self.deadline_ms = Some(self.clock.now_ms().saturating_add(self.ttl_ms));
    }

    /// Records a button release and clears the deadline once no buttons remain held.
    pub fn apply_button_up(&mut self, button: MouseButton) {
        self.held.remove(&button);
        if self.held.is_empty() {
            self.deadline_ms = None;
        }
    }

    /// Refreshes the watchdog deadline if any mouse button is currently held.
    pub fn refresh_ttl_if_held(&mut self) {
        if !self.held.is_empty() {
            self.deadline_ms = Some(self.clock.now_ms().saturating_add(self.ttl_ms));
        }
    }

    /// Clears all held buttons without recording an `auto_released` event
    /// (used after killswitch / abort `release_all`).
    pub fn clear_all(&mut self) {
        self.held.clear();
        self.deadline_ms = None;
    }

    /// Returns currently held buttons in deterministic order.
    #[must_use]
    pub fn held_buttons(&self) -> Vec<MouseButton> {
        self.held.iter().copied().collect()
    }

    /// Returns remaining milliseconds before watchdog expiration, or `None` if idle.
    #[must_use]
    pub fn ttl_remaining_ms(&self) -> Option<u64> {
        let deadline = self.deadline_ms?;
        Some(deadline.saturating_sub(self.clock.now_ms()))
    }

    /// Checks whether the drag TTL has expired; if so, emits `MOUSEUP` for all
    /// held buttons via `backend`, clears held state, and records `AutoReleased`.
    ///
    /// # Errors
    /// Returns [`BackendError`] if releasing a button fails on the backend.
    pub fn check_expired(&mut self, backend: &mut dyn InputBackend) -> Result<bool, BackendError> {
        let Some(deadline) = self.deadline_ms else {
            return Ok(false);
        };
        if self.clock.now_ms() < deadline {
            return Ok(false);
        }

        let to_release: Vec<MouseButton> = self.held.iter().copied().collect();
        for button in to_release {
            backend.mouse_button(button, false)?;
            self.held.remove(&button);
            self.recent_events.push_back(StateEvent::AutoReleased {
                button,
                reason: "ttl_expired".to_string(),
            });
        }
        self.deadline_ms = None;
        Ok(true)
    }

    /// Drains all buffered state events (reported on `observe`).
    pub fn drain_recent_events(&mut self) -> Vec<StateEvent> {
        self.recent_events.drain(..).collect()
    }
}
