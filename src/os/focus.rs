//! Target window lookup, foreground focus verification, and OS cursor state.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// Screen-space rectangle describing the target window's client area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientRect {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

/// Detected OS cursor visibility mode inside the target window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CursorState {
    /// OS hardware cursor is visible inside the client area (2D menu coordinates).
    Visible2D { x: i32, y: i32 },
    /// OS hardware cursor is hidden or outside the client area (3D camera look).
    Locked3D,
}

/// Sentinel `hwnd` value representing full primary-monitor capture mode.
pub const FULLSCREEN_HWND: isize = 0;

/// Live snapshot of the target game window or primary monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetWindowSnapshot {
    pub hwnd: isize,
    pub client_rect: ClientRect,
    pub is_focused: bool,
    pub cursor: CursorState,
}

impl TargetWindowSnapshot {
    /// Returns `true` when this snapshot represents full primary-monitor mode.
    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.hwnd == FULLSCREEN_HWND
    }
}

/// Abstraction for querying target game window focus, client geometry, and cursor state.
pub trait FocusProvider: Send + Sync {
    /// Queries the current target window snapshot, or `None` if no matching window exists.
    fn snapshot(&self) -> Option<TargetWindowSnapshot>;
}

/// In-memory injectable [`FocusProvider`] for deterministic tests.
#[derive(Debug, Clone)]
pub struct FakeFocusProvider {
    state: Arc<Mutex<Option<TargetWindowSnapshot>>>,
}

impl FakeFocusProvider {
    /// Creates a fake focus provider returning `initial`.
    #[must_use]
    pub fn new(initial: Option<TargetWindowSnapshot>) -> Self {
        Self {
            state: Arc::new(Mutex::new(initial)),
        }
    }

    /// Updates the snapshot returned by subsequent calls.
    pub fn set(&self, snapshot: Option<TargetWindowSnapshot>) {
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = snapshot;
    }
}

impl FocusProvider for FakeFocusProvider {
    fn snapshot(&self) -> Option<TargetWindowSnapshot> {
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(windows)]
#[derive(Debug, Clone)]
enum Win32Target {
    Executable(String),
    Fullscreen,
}

/// Production Win32 [`FocusProvider`] matching a configured executable name or primary monitor.
#[cfg(windows)]
#[derive(Debug, Clone)]
pub struct Win32FocusProvider {
    target: Win32Target,
}

#[cfg(windows)]
impl Win32FocusProvider {
    /// Creates a Win32 focus provider targeting `target_exe` (case-insensitive filename).
    #[must_use]
    pub fn new(target_exe: impl Into<String>) -> Self {
        Self {
            target: Win32Target::Executable(target_exe.into().to_ascii_lowercase()),
        }
    }

    /// Creates a Win32 focus provider from a validated [`crate::config::TargetMode`].
    #[must_use]
    pub fn from_target(target: &crate::config::TargetMode) -> Self {
        match target {
            crate::config::TargetMode::Executable(exe) => Self::new(exe.clone()),
            crate::config::TargetMode::Fullscreen => Self {
                target: Win32Target::Fullscreen,
            },
        }
    }
}

#[cfg(windows)]
impl FocusProvider for Win32FocusProvider {
    fn snapshot(&self) -> Option<TargetWindowSnapshot> {
        use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
        use windows_sys::Win32::Graphics::Gdi::{
            ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
            MonitorFromPoint,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CURSOR_SHOWING, CURSORINFO, EnumWindows, GetClientRect, GetCursorInfo,
            GetForegroundWindow, IsWindowVisible,
        };

        if matches!(self.target, Win32Target::Fullscreen) {
            // SAFETY: Querying the primary monitor handle using origin point.
            let hmon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
            if hmon.is_null() {
                return None;
            }
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            };
            // SAFETY: `cbSize` is initialized as required by `GetMonitorInfoW`.
            if unsafe { GetMonitorInfoW(hmon, &raw mut mi) } == 0 {
                return None;
            }
            let width = mi.rcMonitor.right.saturating_sub(mi.rcMonitor.left).max(0) as u32;
            let height = mi.rcMonitor.bottom.saturating_sub(mi.rcMonitor.top).max(0) as u32;
            if width == 0 || height == 0 {
                return None;
            }
            let client_rect = ClientRect {
                left: mi.rcMonitor.left,
                top: mi.rcMonitor.top,
                width,
                height,
            };
            let cursor = query_cursor_state(client_rect);
            return Some(TargetWindowSnapshot {
                hwnd: FULLSCREEN_HWND,
                client_rect,
                is_focused: true,
                cursor,
            });
        }

        let Win32Target::Executable(ref target_exe_lower) = self.target else {
            return None;
        };

        // SAFETY: Win32 query with no pointer arguments.
        let fg: HWND = unsafe { GetForegroundWindow() };
        let (target_hwnd, is_focused) = if !fg.is_null() && hwnd_matches_exe(fg, target_exe_lower) {
            (fg, true)
        } else {
            struct SearchState<'a> {
                exe_lower: &'a str,
                found: HWND,
            }

            unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: isize) -> i32 {
                // SAFETY: `lparam` points to the stack-allocated `SearchState` alive during `EnumWindows`.
                let state = unsafe { &mut *(lparam as *mut SearchState<'_>) };
                // SAFETY: Checking visibility of a valid enumerated HWND.
                if unsafe { IsWindowVisible(hwnd) } == 0 {
                    return 1;
                }
                if hwnd_matches_exe(hwnd, state.exe_lower) {
                    state.found = hwnd;
                    return 0;
                }
                1
            }

            let mut search = SearchState {
                exe_lower: target_exe_lower,
                found: std::ptr::null_mut(),
            };
            // SAFETY: Callback receives valid pointer to `search` for the duration of this synchronous call.
            unsafe {
                EnumWindows(Some(enum_proc), (&raw mut search) as isize);
            }
            if search.found.is_null() {
                return None;
            }
            (search.found, search.found == fg)
        };

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: Valid HWND and stack-allocated `RECT`.
        if unsafe { GetClientRect(target_hwnd, &raw mut rect) } == 0 {
            return None;
        }
        let width = rect.right.saturating_sub(rect.left).max(0) as u32;
        let height = rect.bottom.saturating_sub(rect.top).max(0) as u32;
        if width == 0 || height == 0 {
            return None;
        }

        let mut origin = POINT { x: 0, y: 0 };
        // SAFETY: Valid HWND and stack-allocated `POINT`.
        if unsafe { ClientToScreen(target_hwnd, &raw mut origin) } == 0 {
            return None;
        }

        let client_rect = ClientRect {
            left: origin.x,
            top: origin.y,
            width,
            height,
        };

        let cursor = {
            let mut info = CURSORINFO {
                cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                flags: 0,
                hCursor: std::ptr::null_mut(),
                ptScreenPos: POINT { x: 0, y: 0 },
            };
            // SAFETY: `cbSize` is initialized as required by `GetCursorInfo`.
            if unsafe { GetCursorInfo(&raw mut info) } != 0 && (info.flags & CURSOR_SHOWING) != 0 {
                let cx = info.ptScreenPos.x - client_rect.left;
                let cy = info.ptScreenPos.y - client_rect.top;
                if cx >= 0
                    && cy >= 0
                    && cx < client_rect.width as i32
                    && cy < client_rect.height as i32
                {
                    CursorState::Visible2D { x: cx, y: cy }
                } else {
                    CursorState::Locked3D
                }
            } else {
                CursorState::Locked3D
            }
        };

        Some(TargetWindowSnapshot {
            hwnd: target_hwnd as isize,
            client_rect,
            is_focused,
            cursor,
        })
    }
}

#[cfg(windows)]
fn query_cursor_state(rect: ClientRect) -> CursorState {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CURSOR_SHOWING, CURSORINFO, GetCursorInfo};

    let mut info = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        flags: 0,
        hCursor: std::ptr::null_mut(),
        ptScreenPos: POINT { x: 0, y: 0 },
    };
    // SAFETY: `cbSize` is initialized as required by `GetCursorInfo`.
    if unsafe { GetCursorInfo(&raw mut info) } != 0 && (info.flags & CURSOR_SHOWING) != 0 {
        let cx = info.ptScreenPos.x - rect.left;
        let cy = info.ptScreenPos.y - rect.top;
        if cx >= 0 && cy >= 0 && cx < rect.width as i32 && cy < rect.height as i32 {
            return CursorState::Visible2D { x: cx, y: cy };
        }
    }
    CursorState::Locked3D
}

#[cfg(windows)]
fn hwnd_matches_exe(hwnd: windows_sys::Win32::Foundation::HWND, exe_lower: &str) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let mut pid: u32 = 0;
    // SAFETY: Valid stack-allocated `pid`.
    unsafe {
        GetWindowThreadProcessId(hwnd, &raw mut pid);
    }
    if pid == 0 {
        return false;
    }

    // SAFETY: Requesting minimal query-only access to read image path.
    let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc_handle.is_null() {
        return false;
    }

    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` has capacity `len` u16 elements.
    let ok = unsafe { QueryFullProcessImageNameW(proc_handle, 0, buf.as_mut_ptr(), &raw mut len) };
    // SAFETY: Handle was returned by `OpenProcess` and is closed exactly once here.
    unsafe {
        CloseHandle(proc_handle);
    }
    if ok == 0 || len == 0 {
        return false;
    }

    let full_path = String::from_utf16_lossy(&buf[..len as usize]);
    let file_name = full_path.rsplit(['\\', '/']).next().unwrap_or(&full_path);
    file_name.to_ascii_lowercase() == exe_lower
}
