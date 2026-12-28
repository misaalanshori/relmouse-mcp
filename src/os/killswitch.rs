//! Emergency global killswitch hotkey and physical-mouse override guard thread.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Sliding window for accumulating physical mouse displacement (ms).
const OVERRIDE_WINDOW_MS: u64 = 200;
/// Cumulative physical mouse movement threshold inside the window (px).
const OVERRIDE_THRESHOLD_PX: f64 = 40.0;
/// Minimum movement step to refresh an already-active override cooldown (px).
const OVERRIDE_REFRESH_STEP_PX: f64 = 3.0;

/// Reason an active timeline execution was aborted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbortReason {
    /// Global emergency killswitch hotkey was pressed.
    Killswitch,
    /// Un-injected physical mouse movement exceeded the override threshold.
    UserOverride,
    /// Process shutdown requested (Ctrl-C / signal).
    Shutdown,
}

/// Shared lock-free abort coordinator polled on every scheduler tick.
#[derive(Debug, Clone)]
pub struct AbortSignal {
    abort_flag: Arc<AtomicBool>,
    sequence_active: Arc<AtomicBool>,
    reason: Arc<Mutex<Option<AbortReason>>>,
    origin: Instant,
    /// Deadline stored as `ms_since_origin + 1`; `0` means no active cooldown.
    cooldown_until_ms: Arc<AtomicU64>,
}

impl Default for AbortSignal {
    fn default() -> Self {
        Self::new()
    }
}

impl AbortSignal {
    /// Creates an unarmed abort signal.
    #[must_use]
    pub fn new() -> Self {
        Self {
            abort_flag: Arc::new(AtomicBool::new(false)),
            sequence_active: Arc::new(AtomicBool::new(false)),
            reason: Arc::new(Mutex::new(None)),
            origin: Instant::now(),
            cooldown_until_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Returns monotonic elapsed milliseconds since this signal was created.
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        self.origin.elapsed().as_millis() as u64
    }

    /// Marks physical user activity, setting or extending the override cooldown.
    pub fn mark_user_activity(&self, cooldown_ms: u64) {
        self.mark_user_activity_at(self.now_ms(), cooldown_ms);
    }

    /// Marks physical user activity at an explicit monotonic timestamp (ms).
    pub fn mark_user_activity_at(&self, now_ms: u64, cooldown_ms: u64) {
        if cooldown_ms == 0 {
            return;
        }
        let target = now_ms.saturating_add(cooldown_ms).saturating_add(1);
        self.cooldown_until_ms.fetch_max(target, Ordering::SeqCst);
    }

    /// Returns remaining milliseconds in the physical-mouse override cooldown (`0` if clear).
    #[must_use]
    pub fn user_override_cooldown_remaining_ms(&self) -> u64 {
        self.user_override_cooldown_remaining_ms_at(self.now_ms())
    }

    /// Returns remaining override cooldown milliseconds at an explicit monotonic timestamp (ms).
    #[must_use]
    pub fn user_override_cooldown_remaining_ms_at(&self, now_ms: u64) -> u64 {
        let raw = self.cooldown_until_ms.load(Ordering::Acquire);
        if raw == 0 {
            return 0;
        }
        raw.saturating_sub(1).saturating_sub(now_ms)
    }

    /// Triggers abort with `reason` (preserves the first reason if already aborted).
    pub fn trigger(&self, reason: AbortReason) {
        let mut guard = self
            .reason
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_none() {
            *guard = Some(reason);
        }
        self.abort_flag.store(true, Ordering::Release);
    }

    /// Returns `true` if abort has been requested.
    #[must_use]
    pub fn is_aborted(&self) -> bool {
        self.abort_flag.load(Ordering::Acquire)
    }

    /// Returns the raw atomic abort flag for tight spin-wait loops.
    #[must_use]
    pub fn raw_flag(&self) -> &AtomicBool {
        &self.abort_flag
    }

    /// Returns the recorded abort reason, if any.
    #[must_use]
    pub fn reason(&self) -> Option<AbortReason> {
        *self
            .reason
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Clears a transient abort flag/reason before starting a new sequence,
    /// unless a permanent [`AbortReason::Shutdown`] has occurred.
    pub fn reset_for_new_sequence(&self) -> bool {
        let mut guard = self
            .reason
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *guard == Some(AbortReason::Shutdown) {
            return false;
        }
        *guard = None;
        self.abort_flag.store(false, Ordering::Release);
        true
    }

    /// Marks whether a timeline is actively dispatching events.
    pub fn set_sequence_active(&self, active: bool) {
        self.sequence_active.store(active, Ordering::Release);
    }

    /// Returns `true` while a timeline is actively dispatching events.
    #[must_use]
    pub fn is_sequence_active(&self) -> bool {
        self.sequence_active.load(Ordering::Acquire)
    }
}

/// Parsed global hotkey specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeySpec {
    /// Win32 `MOD_*` modifier bitmask (`MOD_CONTROL | MOD_ALT | MOD_SHIFT`).
    pub modifiers: u32,
    /// Win32 virtual-key code (`VK_*` or ASCII uppercase letter/digit).
    pub vk: u32,
}

/// Errors parsing a hotkey string.
#[derive(Debug, Error)]
#[error("invalid hotkey specification '{input}': {reason}")]
pub struct HotkeyParseError {
    input: String,
    reason: String,
}

/// Parses a hotkey string such as `"Ctrl+Alt+Backspace"`, `"Ctrl+Alt+S"`, or `"F9"`.
///
/// # Errors
/// Returns [`HotkeyParseError`] if no key token is given or a token is unsupported.
pub fn parse_hotkey(spec: &str) -> Result<HotkeySpec, HotkeyParseError> {
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;

    let mut modifiers = 0_u32;
    let mut vk: Option<u32> = None;

    for raw in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let upper = raw.to_ascii_uppercase();
        match upper.as_str() {
            "CTRL" | "CONTROL" => modifiers |= MOD_CONTROL,
            "ALT" => modifiers |= MOD_ALT,
            "SHIFT" => modifiers |= MOD_SHIFT,
            _ => {
                if vk.is_some() {
                    return Err(HotkeyParseError {
                        input: spec.to_string(),
                        reason: format!("multiple main keys specified near '{raw}'"),
                    });
                }
                vk = Some(parse_vk(&upper).ok_or_else(|| HotkeyParseError {
                    input: spec.to_string(),
                    reason: format!("unsupported key token '{raw}'"),
                })?);
            }
        }
    }

    let Some(vk) = vk else {
        return Err(HotkeyParseError {
            input: spec.to_string(),
            reason: "missing main key token".to_string(),
        });
    };

    Ok(HotkeySpec { modifiers, vk })
}

fn parse_vk(upper: &str) -> Option<u32> {
    match upper {
        "BACKSPACE" | "BACK" | "BS" => Some(0x08),
        "TAB" => Some(0x09),
        "ENTER" | "RETURN" => Some(0x0D),
        "PAUSE" => Some(0x13),
        "ESCAPE" | "ESC" => Some(0x1B),
        "SPACE" => Some(0x20),
        "DELETE" | "DEL" => Some(0x2E),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PGUP" | "PAGEUP" => Some(0x21),
        "PGDN" | "PAGEDOWN" => Some(0x22),
        _ if upper.len() == 1 => {
            let b = upper.as_bytes()[0];
            if b.is_ascii_uppercase() || b.is_ascii_digit() {
                Some(u32::from(b))
            } else {
                None
            }
        }
        _ if upper.starts_with('F') => {
            let n: u32 = upper[1..].parse().ok()?;
            if (1..=24).contains(&n) {
                Some(0x70 + n - 1)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Pure sliding-window tracker for continuous physical-mouse takeover detection.
#[derive(Debug, Clone)]
pub struct PhysicalOverrideTracker {
    last_pos: Option<(i32, i32)>,
    window_start_ms: u64,
    accum_px: f64,
    cooldown_ms: u64,
}

impl PhysicalOverrideTracker {
    /// Creates a new tracker enforcing `cooldown_ms` after physical movement is detected.
    #[must_use]
    pub const fn new(cooldown_ms: u64) -> Self {
        Self {
            last_pos: None,
            window_start_ms: 0,
            accum_px: 0.0,
            cooldown_ms,
        }
    }

    /// Processes one un-injected physical mouse movement sample at monotonic time `now_ms`.
    pub fn on_physical_move(&mut self, x: i32, y: i32, now_ms: u64, abort: &AbortSignal) {
        let Some((px, py)) = self.last_pos else {
            self.last_pos = Some((x, y));
            self.window_start_ms = now_ms;
            self.accum_px = 0.0;
            return;
        };

        let step = (f64::from(x - px)).hypot(f64::from(y - py));
        self.last_pos = Some((x, y));

        if abort.user_override_cooldown_remaining_ms_at(now_ms) > 0 {
            if step >= OVERRIDE_REFRESH_STEP_PX {
                abort.mark_user_activity_at(now_ms, self.cooldown_ms);
                if abort.is_sequence_active() {
                    abort.trigger(AbortReason::UserOverride);
                }
            }
            return;
        }

        if now_ms.saturating_sub(self.window_start_ms) > OVERRIDE_WINDOW_MS {
            self.window_start_ms = now_ms;
            self.accum_px = step;
        } else {
            self.accum_px += step;
        }

        if self.accum_px > OVERRIDE_THRESHOLD_PX {
            self.accum_px = 0.0;
            abort.mark_user_activity_at(now_ms, self.cooldown_ms);
            if abort.is_sequence_active() {
                abort.trigger(AbortReason::UserOverride);
            }
        }
    }
}

/// Dedicated Win32 message-pump thread owning `RegisterHotKey` and optional `WH_MOUSE_LL`.
#[cfg(windows)]
pub struct Win32GuardThread {
    thread_id: u32,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
mod win32_guard_impl {
    use std::sync::{Mutex, OnceLock};

    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT,
        PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_MOUSE_LL,
        WM_HOTKEY, WM_MOUSEMOVE, WM_QUIT,
    };

    use super::{AbortReason, AbortSignal, HotkeySpec, PhysicalOverrideTracker, Win32GuardThread};

    const HOTKEY_ID: i32 = 0x524D_4350;

    struct HookState {
        abort: AbortSignal,
        tracker: PhysicalOverrideTracker,
    }

    static HOOK_STATE: OnceLock<Mutex<Option<HookState>>> = OnceLock::new();

    unsafe extern "system" fn mouse_ll_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && wparam as u32 == WM_MOUSEMOVE {
            // SAFETY: When `code >= 0` in `WH_MOUSE_LL`, `lparam` points to `MSLLHOOKSTRUCT`.
            let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            let is_injected = (info.flags & LLMHF_INJECTED) != 0;
            if !is_injected
                && let Some(cell) = HOOK_STATE.get()
                && let Ok(mut guard) = cell.try_lock()
                && let Some(state) = guard.as_mut()
            {
                let now_ms = state.abort.now_ms();
                state
                    .tracker
                    .on_physical_move(info.pt.x, info.pt.y, now_ms, &state.abort);
            }
        }
        // SAFETY: Forwarding unchanged parameters to the next hook in chain.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }

    impl Win32GuardThread {
        /// Spawns the guard thread registering `hotkey` and (optionally) `WH_MOUSE_LL`.
        ///
        /// # Errors
        /// Returns an I/O error if hotkey registration fails on the guard thread.
        pub fn spawn(
            hotkey: HotkeySpec,
            enable_user_override: bool,
            user_override_cooldown_ms: u64,
            abort: AbortSignal,
        ) -> std::io::Result<Self> {
            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<std::io::Result<u32>>(1);

            let join_handle = std::thread::Builder::new()
                .name("relmouse-guard".to_string())
                .spawn(move || {
                    // SAFETY: Returns the current thread identifier.
                    let tid = unsafe { GetCurrentThreadId() };

                    // SAFETY: Registering a thread-scoped hotkey (hwnd = null).
                    let hk_ok = unsafe {
                        RegisterHotKey(
                            std::ptr::null_mut(),
                            HOTKEY_ID,
                            hotkey.modifiers | MOD_NOREPEAT,
                            hotkey.vk,
                        )
                    };
                    if hk_ok == 0 {
                        let _ = ready_tx.send(Err(std::io::Error::last_os_error()));
                        return;
                    }

                    let mut hook = std::ptr::null_mut();
                    if enable_user_override {
                        let cell = HOOK_STATE.get_or_init(|| Mutex::new(None));
                        if let Ok(mut guard) = cell.lock() {
                            *guard = Some(HookState {
                                abort: abort.clone(),
                                tracker: PhysicalOverrideTracker::new(user_override_cooldown_ms),
                            });
                        }
                        // SAFETY: Installing a global low-level mouse hook serviced by this message loop.
                        hook = unsafe {
                            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_ll_proc), std::ptr::null_mut(), 0)
                        };
                        if hook.is_null() {
                            tracing::warn!(
                                err = %std::io::Error::last_os_error(),
                                "failed to install WH_MOUSE_LL override hook; continuing with hotkey only"
                            );
                        }
                    }

                    let _ = ready_tx.send(Ok(tid));

                    let mut msg: MSG = unsafe { std::mem::zeroed() };
                    loop {
                        // SAFETY: Standard Win32 `GetMessageW` pump for this thread.
                        let ret = unsafe { GetMessageW(&raw mut msg, std::ptr::null_mut(), 0, 0) };
                        if ret <= 0 {
                            break;
                        }
                        if msg.message == WM_HOTKEY && msg.wParam == HOTKEY_ID as usize {
                            tracing::warn!("emergency killswitch hotkey triggered");
                            abort.trigger(AbortReason::Killswitch);
                            abort.mark_user_activity(user_override_cooldown_ms);
                        }
                        // SAFETY: Forwarding thread message through standard dispatch.
                        unsafe {
                            TranslateMessage(&raw const msg);
                            DispatchMessageW(&raw const msg);
                        }
                    }

                    if !hook.is_null() {
                        // SAFETY: Hook was installed on this thread and is removed once.
                        unsafe {
                            UnhookWindowsHookEx(hook);
                        }
                        if let Some(cell) = HOOK_STATE.get()
                            && let Ok(mut guard) = cell.lock()
                        {
                            *guard = None;
                        }
                    }
                    // SAFETY: Unregistering the hotkey owned by this thread.
                    unsafe {
                        UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
                    }
                })?;

            let thread_id = ready_rx
                .recv()
                .map_err(|_| std::io::Error::other("guard thread exited before ready"))??;

            Ok(Self {
                thread_id,
                join_handle: Some(join_handle),
            })
        }

        /// Stops the guard thread cleanly and waits for exit.
        pub fn shutdown(&mut self) {
            if let Some(handle) = self.join_handle.take() {
                // SAFETY: Posting `WM_QUIT` to the guard thread's message queue.
                unsafe {
                    PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
                }
                let _ = handle.join();
            }
        }
    }

    impl Drop for Win32GuardThread {
        fn drop(&mut self) {
            self.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AbortReason, AbortSignal, PhysicalOverrideTracker, parse_hotkey};

    #[test]
    fn parses_standard_killswitch_hotkeys() {
        let hk = parse_hotkey("Ctrl+Alt+Backspace").unwrap();
        assert_eq!(hk.modifiers, 0x0002 | 0x0001);
        assert_eq!(hk.vk, 0x08);

        let hk2 = parse_hotkey("ctrl + alt + s").unwrap();
        assert_eq!(hk2.modifiers, 0x0002 | 0x0001);
        assert_eq!(hk2.vk, u32::from(b'S'));

        let hk3 = parse_hotkey("F9").unwrap();
        assert_eq!(hk3.modifiers, 0);
        assert_eq!(hk3.vk, 0x78);
    }

    #[test]
    fn rejects_invalid_hotkeys() {
        assert!(parse_hotkey("").is_err());
        assert!(parse_hotkey("Ctrl+Alt").is_err());
        assert!(parse_hotkey("Ctrl+A+B").is_err());
        assert!(parse_hotkey("Ctrl+F25").is_err());
    }

    #[test]
    fn idle_physical_move_activates_and_extends_cooldown() {
        let abort = AbortSignal::new();
        let mut tracker = PhysicalOverrideTracker::new(2_000);

        // Seed initial position + tiny vibration (< 40 px) -> no cooldown.
        tracker.on_physical_move(100, 100, 0, &abort);
        tracker.on_physical_move(115, 100, 50, &abort);
        assert_eq!(abort.user_override_cooldown_remaining_ms_at(50), 0);

        // Significant movement (> 40 px inside 200 ms) -> activates 2000 ms cooldown.
        tracker.on_physical_move(150, 100, 120, &abort);
        assert_eq!(abort.user_override_cooldown_remaining_ms_at(120), 2_000);
        assert!(!abort.is_aborted(), "idle move must not set abort flag");

        // Small continued movement (>= 3 px) during active cooldown extends deadline.
        tracker.on_physical_move(155, 100, 1_000, &abort);
        assert_eq!(abort.user_override_cooldown_remaining_ms_at(1_000), 2_000);
        assert_eq!(abort.user_override_cooldown_remaining_ms_at(3_000), 0);
    }

    #[test]
    fn active_sequence_move_triggers_abort_and_cooldown() {
        let abort = AbortSignal::new();
        abort.set_sequence_active(true);
        let mut tracker = PhysicalOverrideTracker::new(2_000);

        tracker.on_physical_move(0, 0, 0, &abort);
        tracker.on_physical_move(50, 0, 40, &abort);
        assert!(abort.is_aborted());
        assert_eq!(abort.reason(), Some(AbortReason::UserOverride));
        assert_eq!(abort.user_override_cooldown_remaining_ms_at(40), 2_000);
    }
}
