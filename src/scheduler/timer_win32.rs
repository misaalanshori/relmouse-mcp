//! High-resolution waitable timer + QPC hybrid wait loop and injectable test timer.

use std::sync::atomic::{AtomicBool, Ordering};

/// Wait timer abstraction for the real-time scheduler thread.
pub trait WaitTimer: Send {
    /// Resets the sequence epoch `t0` to now.
    fn reset_epoch(&mut self);

    /// Returns elapsed microseconds since the last [`WaitTimer::reset_epoch`].
    fn elapsed_us(&self) -> u64;

    /// Waits until `target_us` microseconds after epoch, checking `abort_flag`.
    ///
    /// Returns `true` if `target_us` was reached normally, or `false` if aborted.
    fn wait_until_us(&mut self, target_us: u64, abort_flag: &AtomicBool) -> bool;
}

/// Deterministic zero-sleep [`WaitTimer`] for Tier-1 unit and integration tests.
#[derive(Debug, Default)]
pub struct InstantTimer {
    now_us: u64,
}

impl InstantTimer {
    /// Creates a new instant timer initialized at `0`.
    #[must_use]
    pub const fn new() -> Self {
        Self { now_us: 0 }
    }
}

impl WaitTimer for InstantTimer {
    fn reset_epoch(&mut self) {
        self.now_us = 0;
    }

    fn elapsed_us(&self) -> u64 {
        self.now_us
    }

    fn wait_until_us(&mut self, target_us: u64, abort_flag: &AtomicBool) -> bool {
        if abort_flag.load(Ordering::Acquire) {
            return false;
        }
        self.now_us = self.now_us.max(target_us);
        true
    }
}

/// Production Windows high-resolution timer using `CreateWaitableTimerExW`
/// (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`) paired with `QueryPerformanceCounter`.
#[cfg(windows)]
pub struct Win32HighResTimer {
    handle: windows_sys::Win32::Foundation::HANDLE,
    qpc_freq: i64,
    epoch_qpc: i64,
}

// SAFETY: A Win32 waitable timer handle can be moved safely between threads when
// exclusively owned (`&mut self` for wait operations).
#[cfg(windows)]
unsafe impl Send for Win32HighResTimer {}

#[cfg(windows)]
impl Win32HighResTimer {
    /// Creates a new high-resolution waitable timer handle.
    ///
    /// # Errors
    /// Returns an I/O error if `QueryPerformanceFrequency` or `CreateWaitableTimerExW` fails.
    pub fn new() -> std::io::Result<Self> {
        use windows_sys::Win32::System::Performance::{
            QueryPerformanceCounter, QueryPerformanceFrequency,
        };
        use windows_sys::Win32::System::Threading::{
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW,
        };

        let mut freq: i64 = 0;
        // SAFETY: Valid stack-allocated `i64`.
        if unsafe { QueryPerformanceFrequency(&raw mut freq) } == 0 || freq <= 0 {
            return Err(std::io::Error::last_os_error());
        }

        // Standard TIMER_ALL_ACCESS (0x001F_0003).
        const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
        // SAFETY: Creating an unnamed high-resolution synchronization waitable timer.
        let handle = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }

        let mut epoch: i64 = 0;
        // SAFETY: Valid stack-allocated `i64`.
        unsafe {
            QueryPerformanceCounter(&raw mut epoch);
        }

        Ok(Self {
            handle,
            qpc_freq: freq,
            epoch_qpc: epoch,
        })
    }

    #[inline]
    fn qpc_now() -> i64 {
        use windows_sys::Win32::System::Performance::QueryPerformanceCounter;
        let mut now: i64 = 0;
        // SAFETY: Valid stack-allocated `i64`.
        unsafe {
            QueryPerformanceCounter(&raw mut now);
        }
        now
    }
}

#[cfg(windows)]
impl Drop for Win32HighResTimer {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: Handle was created by `CreateWaitableTimerExW` and closed once here.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(windows)]
impl WaitTimer for Win32HighResTimer {
    fn reset_epoch(&mut self) {
        self.epoch_qpc = Self::qpc_now();
    }

    fn elapsed_us(&self) -> u64 {
        let delta = Self::qpc_now().saturating_sub(self.epoch_qpc).max(0) as u128;
        ((delta * 1_000_000) / self.qpc_freq as u128) as u64
    }

    fn wait_until_us(&mut self, target_us: u64, abort_flag: &AtomicBool) -> bool {
        use windows_sys::Win32::System::Threading::{SetWaitableTimer, WaitForSingleObject};

        loop {
            if abort_flag.load(Ordering::Acquire) {
                return false;
            }
            let elapsed = self.elapsed_us();
            if elapsed >= target_us {
                return true;
            }
            let rem_us = target_us - elapsed;
            if rem_us > 1_500 {
                // Sleep until ~1.2 ms before target, then finish with spin-yield.
                let sleep_us = rem_us - 1_200;
                // Negative relative due time in 100-nanosecond intervals.
                let due_100ns = -((sleep_us as i64).saturating_mul(10));
                // SAFETY: Valid waitable timer handle and stack-allocated `due_100ns`.
                let ok = unsafe {
                    SetWaitableTimer(
                        self.handle,
                        &raw const due_100ns,
                        0,
                        None,
                        std::ptr::null(),
                        0,
                    )
                };
                if ok != 0 {
                    // Wake periodically so abort stays responsive even on long waits.
                    let timeout_ms = ((sleep_us / 1_000).clamp(1, 25)) as u32;
                    // SAFETY: Waiting on our valid timer handle with bounded timeout.
                    unsafe {
                        WaitForSingleObject(self.handle, timeout_ms);
                    }
                    continue;
                }
            }
            std::hint::spin_loop();
        }
    }
}
