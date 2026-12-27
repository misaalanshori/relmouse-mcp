//! Deterministic in-memory recorder backend for tests and offline analysis.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::{BackendError, InputBackend, KeyCode, MouseButton};

/// Abstract input event captured by [`DryRunRecorderBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordedEvent {
    MoveRel { dx: i32, dy: i32 },
    MouseButton { button: MouseButton, down: bool },
    Scroll { delta: i32 },
    Key { key: KeyCode, down: bool },
    ReleaseAll,
}

/// Recorded event paired with a monotonic microsecond timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimestampedEvent {
    pub time_us: u64,
    pub event: RecordedEvent,
}

/// Shared handle to inspect events recorded by a [`DryRunRecorderBackend`].
#[derive(Debug, Clone, Default)]
pub struct RecordedLog {
    events: Arc<Mutex<Vec<TimestampedEvent>>>,
    current_time_us: Arc<AtomicU64>,
}

impl RecordedLog {
    /// Creates an empty recorded log starting at timestamp `0`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the timestamp attached to subsequent recorded events.
    pub fn set_time_us(&self, time_us: u64) {
        self.current_time_us.store(time_us, Ordering::Release);
    }

    /// Returns a cloned snapshot of all recorded events.
    #[must_use]
    pub fn snapshot(&self) -> Vec<TimestampedEvent> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Clears all recorded events without resetting the clock.
    pub fn clear(&self) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Exports recorded events as JSON Lines.
    ///
    /// # Errors
    /// Returns an I/O error if writing fails.
    pub fn write_jsonl(&self, writer: &mut impl Write) -> std::io::Result<()> {
        let events = self.snapshot();
        for ev in events {
            let line = serde_json::to_string(&ev).map_err(std::io::Error::other)?;
            writeln!(writer, "{line}")?;
        }
        Ok(())
    }

    /// Exports recorded relative mouse moves as CSV (`t_ms,dx,dy,cum_x,cum_y`).
    ///
    /// # Errors
    /// Returns an I/O error if writing fails.
    pub fn write_mouse_csv(&self, writer: &mut impl Write) -> std::io::Result<()> {
        writeln!(writer, "t_ms,dx,dy,cum_x,cum_y")?;
        let mut cum_x: i64 = 0;
        let mut cum_y: i64 = 0;
        for ev in self.snapshot() {
            if let RecordedEvent::MoveRel { dx, dy } = ev.event {
                cum_x += i64::from(dx);
                cum_y += i64::from(dy);
                let t_ms = ev.time_us as f64 / 1000.0;
                writeln!(writer, "{t_ms:.3},{dx},{dy},{cum_x},{cum_y}")?;
            }
        }
        Ok(())
    }

    fn push(&self, event: RecordedEvent) {
        let time_us = self.current_time_us.load(Ordering::Acquire);
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(TimestampedEvent { time_us, event });
    }
}

/// Zero-side-effect [`InputBackend`] that appends events to a [`RecordedLog`].
#[derive(Debug, Clone, Default)]
pub struct DryRunRecorderBackend {
    log: RecordedLog,
}

impl DryRunRecorderBackend {
    /// Creates a recorder backend backed by a new empty [`RecordedLog`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a recorder backend attached to an existing [`RecordedLog`].
    #[must_use]
    pub fn with_log(log: RecordedLog) -> Self {
        Self { log }
    }

    /// Returns a cloneable handle to the underlying event log.
    #[must_use]
    pub fn log(&self) -> RecordedLog {
        self.log.clone()
    }
}

impl InputBackend for DryRunRecorderBackend {
    fn move_rel(&mut self, dx: i32, dy: i32) -> Result<(), BackendError> {
        self.log.push(RecordedEvent::MoveRel { dx, dy });
        Ok(())
    }

    fn mouse_button(&mut self, button: MouseButton, down: bool) -> Result<(), BackendError> {
        self.log.push(RecordedEvent::MouseButton { button, down });
        Ok(())
    }

    fn mouse_scroll(&mut self, delta: i32) -> Result<(), BackendError> {
        self.log.push(RecordedEvent::Scroll { delta });
        Ok(())
    }

    fn key(&mut self, key: KeyCode, down: bool) -> Result<(), BackendError> {
        self.log.push(RecordedEvent::Key { key, down });
        Ok(())
    }

    fn release_all(&mut self) -> Result<(), BackendError> {
        self.log.push(RecordedEvent::ReleaseAll);
        Ok(())
    }
}
