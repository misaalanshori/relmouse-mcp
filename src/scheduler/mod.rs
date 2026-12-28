//! Dedicated real-time scheduler thread owning the `InputBackend` and drag TTL state.

pub mod timer_win32;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::backend::{BackendError, InputBackend, MouseButton};
use crate::os::focus::FocusProvider;
use crate::os::killswitch::{AbortReason, AbortSignal};
use crate::timeline::state::{Clock, DragState, StateEvent};
use crate::timeline::{CompiledTimeline, EventKind};

pub use timer_win32::WaitTimer;

/// Result summary returned after executing a compiled timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionReport {
    pub completed: bool,
    pub aborted: bool,
    pub abort_reason: Option<AbortReason>,
    pub elapsed_ms: u64,
    pub net_mouse_image_px: (i32, i32),
    pub held_buttons: Vec<MouseButton>,
    pub drag_ttl_remaining_ms: Option<u64>,
}

/// Snapshot of held-button state and drained watchdog events for `observe`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateSnapshot {
    pub held_buttons: Vec<MouseButton>,
    pub drag_ttl_remaining_ms: Option<u64>,
    pub recent_events: Vec<StateEvent>,
}

/// Errors returned by [`SchedulerHandle`] operations.
#[derive(Debug, Error)]
pub enum SchedulerError {
    /// Target window is missing or not in the foreground (Invariant 8).
    #[error("target_window_not_focused")]
    TargetNotFocused,
    /// Human moved the physical mouse recently; cooldown blocks new input.
    #[error("user_override_active ({remaining_ms} ms remaining)")]
    UserOverrideActive { remaining_ms: u64 },
    /// Underlying input backend rejected an event.
    #[error(transparent)]
    Backend(#[from] BackendError),
    /// Scheduler thread is no longer running.
    #[error("scheduler thread stopped unexpectedly")]
    Stopped,
}

enum SchedulerCommand {
    Execute {
        timeline: CompiledTimeline,
        check_focus: bool,
        reply: mpsc::SyncSender<Result<ExecutionReport, SchedulerError>>,
    },
    QueryState {
        reply: mpsc::SyncSender<Result<StateSnapshot, SchedulerError>>,
    },
    ForceReleaseAll {
        reply: mpsc::SyncSender<Result<(), SchedulerError>>,
    },
    Shutdown,
}

/// Cloneable handle communicating with the dedicated real-time scheduler thread.
#[derive(Clone)]
pub struct SchedulerHandle {
    tx: SyncSender<SchedulerCommand>,
    abort: AbortSignal,
}

/// Owns the scheduler thread join handle for graceful shutdown.
pub struct SchedulerWorker {
    handle: SchedulerHandle,
    join_handle: Option<JoinHandle<()>>,
}

impl SchedulerWorker {
    /// Spawns a dedicated scheduler thread owning `backend`, `timer`, and `drag_state`.
    ///
    /// # Errors
    /// Returns an I/O error if thread creation fails.
    pub fn spawn<B, T, F, C>(
        mut backend: B,
        mut timer: T,
        focus: Arc<F>,
        mut drag_state: DragState<C>,
        abort: AbortSignal,
        real_time_priority: bool,
    ) -> std::io::Result<Self>
    where
        B: InputBackend + 'static,
        T: WaitTimer + 'static,
        F: FocusProvider + ?Sized + 'static,
        C: Clock,
    {
        let (tx, rx) = mpsc::sync_channel::<SchedulerCommand>(8);
        let thread_abort = abort.clone();

        let join_handle = std::thread::Builder::new()
            .name("relmouse-scheduler".to_string())
            .spawn(move || {
                if real_time_priority {
                    raise_thread_priority();
                }

                loop {
                    match rx.recv_timeout(Duration::from_millis(50)) {
                        Ok(SchedulerCommand::Execute {
                            timeline,
                            check_focus,
                            reply,
                        }) => {
                            let res = run_timeline(
                                &timeline,
                                check_focus,
                                &mut backend,
                                &mut timer,
                                focus.as_ref(),
                                &mut drag_state,
                                &thread_abort,
                            );
                            let _ = reply.send(res);
                        }
                        Ok(SchedulerCommand::QueryState { reply }) => {
                            let res =
                                drag_state
                                    .check_expired(&mut backend)
                                    .map(|_| StateSnapshot {
                                        held_buttons: drag_state.held_buttons(),
                                        drag_ttl_remaining_ms: drag_state.ttl_remaining_ms(),
                                        recent_events: drag_state.drain_recent_events(),
                                    });
                            let _ = reply.send(res.map_err(SchedulerError::from));
                        }
                        Ok(SchedulerCommand::ForceReleaseAll { reply }) => {
                            let res = backend.release_all();
                            drag_state.clear_all();
                            let _ = reply.send(res.map_err(SchedulerError::from));
                        }
                        Ok(SchedulerCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                            let _ = backend.release_all();
                            drag_state.clear_all();
                            break;
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if let Err(err) = drag_state.check_expired(&mut backend) {
                                tracing::error!(%err, "failed to auto-release expired drag button");
                            }
                        }
                    }
                }
            })?;

        Ok(Self {
            handle: SchedulerHandle { tx, abort },
            join_handle: Some(join_handle),
        })
    }

    /// Returns a cloneable handle for submitting timelines and querying state.
    #[must_use]
    pub fn handle(&self) -> SchedulerHandle {
        self.handle.clone()
    }

    /// Triggers shutdown, releases all held inputs, and joins the worker thread.
    pub fn shutdown(&mut self) {
        if let Some(join) = self.join_handle.take() {
            self.handle.abort.trigger(AbortReason::Shutdown);
            let _ = self.handle.tx.send(SchedulerCommand::Shutdown);
            let _ = join.join();
        }
    }
}

impl Drop for SchedulerWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl SchedulerHandle {
    /// Executes a compiled timeline synchronously on the real-time thread.
    ///
    /// # Errors
    /// Returns [`SchedulerError`] on focus loss, backend failure, or worker exit.
    pub fn execute(
        &self,
        timeline: CompiledTimeline,
        check_focus: bool,
    ) -> Result<ExecutionReport, SchedulerError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(SchedulerCommand::Execute {
                timeline,
                check_focus,
                reply: reply_tx,
            })
            .map_err(|_| SchedulerError::Stopped)?;
        reply_rx.recv().map_err(|_| SchedulerError::Stopped)?
    }

    /// Checks drag TTL expiration and returns held-button state plus recent events.
    ///
    /// # Errors
    /// Returns [`SchedulerError`] if auto-release or worker communication fails.
    pub fn query_state(&self) -> Result<StateSnapshot, SchedulerError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(SchedulerCommand::QueryState { reply: reply_tx })
            .map_err(|_| SchedulerError::Stopped)?;
        reply_rx.recv().map_err(|_| SchedulerError::Stopped)?
    }

    /// Immediately triggers `release_all` on the backend and clears held state.
    ///
    /// # Errors
    /// Returns [`SchedulerError`] on backend failure or worker exit.
    pub fn force_release_all(&self) -> Result<(), SchedulerError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(SchedulerCommand::ForceReleaseAll { reply: reply_tx })
            .map_err(|_| SchedulerError::Stopped)?;
        reply_rx.recv().map_err(|_| SchedulerError::Stopped)?
    }

    /// Returns a reference to the shared abort signal.
    #[must_use]
    pub fn abort_signal(&self) -> &AbortSignal {
        &self.abort
    }
}

fn is_target_focused<F: FocusProvider + ?Sized>(focus: &F) -> bool {
    focus.snapshot().is_some_and(|s| s.is_focused)
}

#[allow(clippy::too_many_arguments)]
fn run_timeline<B, T, F, C>(
    timeline: &CompiledTimeline,
    check_focus: bool,
    backend: &mut B,
    timer: &mut T,
    focus: &F,
    drag_state: &mut DragState<C>,
    abort: &AbortSignal,
) -> Result<ExecutionReport, SchedulerError>
where
    B: InputBackend,
    T: WaitTimer,
    F: FocusProvider + ?Sized,
    C: Clock,
{
    drag_state.check_expired(backend)?;

    if check_focus && !is_target_focused(focus) {
        return Err(SchedulerError::TargetNotFocused);
    }

    let remaining_ms = abort.user_override_cooldown_remaining_ms();
    if remaining_ms > 0 {
        return Err(SchedulerError::UserOverrideActive { remaining_ms });
    }

    if !abort.reset_for_new_sequence() {
        return Ok(ExecutionReport {
            completed: false,
            aborted: true,
            abort_reason: Some(AbortReason::Shutdown),
            elapsed_ms: 0,
            net_mouse_image_px: (0, 0),
            held_buttons: drag_state.held_buttons(),
            drag_ttl_remaining_ms: drag_state.ttl_remaining_ms(),
        });
    }

    abort.set_sequence_active(true);
    timer.reset_epoch();

    let mut aborted = false;
    let mut abort_reason: Option<AbortReason> = None;
    let mut last_focus_err = false;

    for ev in &timeline.events {
        if !timer.wait_until_us(ev.time_us, abort.raw_flag()) {
            aborted = true;
            abort_reason = abort.reason();
            break;
        }

        if abort.raw_flag().load(Ordering::Acquire) {
            aborted = true;
            abort_reason = abort.reason();
            break;
        }

        if check_focus
            && matches!(ev.kind, EventKind::MouseButton { .. })
            && !is_target_focused(focus)
        {
            last_focus_err = true;
            aborted = true;
            break;
        }

        match ev.kind {
            EventKind::MoveRel { dx, dy } => backend.move_rel(dx, dy)?,
            EventKind::MouseButton { button, down } => {
                backend.mouse_button(button, down)?;
                if down {
                    drag_state.apply_button_down(button);
                } else {
                    drag_state.apply_button_up(button);
                }
            }
            EventKind::Scroll { delta } => backend.mouse_scroll(delta)?,
            EventKind::Key { key, down } => backend.key(key, down)?,
        }
    }

    abort.set_sequence_active(false);
    let elapsed_ms = timer.elapsed_us().div_ceil(1_000);

    if aborted {
        let _ = backend.release_all();
        drag_state.clear_all();
        if last_focus_err {
            return Err(SchedulerError::TargetNotFocused);
        }
        return Ok(ExecutionReport {
            completed: false,
            aborted: true,
            abort_reason,
            elapsed_ms,
            net_mouse_image_px: timeline.net_mouse_image_px,
            held_buttons: drag_state.held_buttons(),
            drag_ttl_remaining_ms: drag_state.ttl_remaining_ms(),
        });
    }

    // Refresh cross-sequence drag TTL after any successful action (e.g. nudge).
    drag_state.refresh_ttl_if_held();

    Ok(ExecutionReport {
        completed: true,
        aborted: false,
        abort_reason: None,
        elapsed_ms,
        net_mouse_image_px: timeline.net_mouse_image_px,
        held_buttons: drag_state.held_buttons(),
        drag_ttl_remaining_ms: drag_state.ttl_remaining_ms(),
    })
}

#[cfg(windows)]
fn raise_thread_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    // SAFETY: Adjusting priority of the current dedicated scheduler thread.
    let ok = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    if ok == 0 {
        tracing::warn!(
            err = %std::io::Error::last_os_error(),
            "failed to raise scheduler thread priority"
        );
    }
}

#[cfg(not(windows))]
fn raise_thread_priority() {}
