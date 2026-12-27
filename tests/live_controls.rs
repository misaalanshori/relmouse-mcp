//! Double-locked Tier-2 opt-in live Windows control tests (`TDD.md` A.6).
//!
//! Never executed by default `cargo test --all-targets`. Every test is protected by:
//! 1. `#[ignore = "emits real OS input; requires RELMOUSE_LIVE_TESTS=1"]`
//! 2. Runtime assertion that `RELMOUSE_LIVE_TESTS == "1"`
//!
//! Explicit invocation:
//! ```powershell
//! $env:RELMOUSE_LIVE_TESTS="1"
//! cargo test --test live_controls -- --ignored --test-threads=1 --nocapture
//! ```

#![cfg(windows)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use relmouse_mcp::backend::win32_sendinput::Win32SendInputBackend;
use relmouse_mcp::backend::{InputBackend, KeyCode, MouseButton};
use relmouse_mcp::os::epp::{EppGuard, EppSys, Win32EppSys};
use relmouse_mcp::scheduler::WaitTimer;
use relmouse_mcp::scheduler::timer_win32::Win32HighResTimer;

fn require_live_opt_in() {
    assert_eq!(
        std::env::var("RELMOUSE_LIVE_TESTS").as_deref(),
        Ok("1"),
        "Refusing to run live OS input test without RELMOUSE_LIVE_TESTS=1"
    );
}

#[derive(Debug, Default)]
struct CatcherLog {
    mouse_moves: usize,
    left_down: usize,
    left_up: usize,
    wheel_deltas: Vec<i16>,
    key_down_scans: Vec<u16>,
    key_up_scans: Vec<u16>,
}

#[test]
#[ignore = "emits real OS input; requires RELMOUSE_LIVE_TESTS=1"]
fn live_sendinput_catcher_window() {
    require_live_opt_in();

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_TOPMOST, PM_REMOVE,
        PeekMessageW, RegisterClassW, SW_SHOW, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos,
        ShowWindow, TranslateMessage, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_MOUSEWHEEL, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    static LOG: std::sync::OnceLock<Arc<Mutex<CatcherLog>>> = std::sync::OnceLock::new();
    let log = LOG
        .get_or_init(|| Arc::new(Mutex::new(CatcherLog::default())))
        .clone();
    *log.lock().unwrap() = CatcherLog::default();

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if let Some(cell) = LOG.get()
            && let Ok(mut guard) = cell.lock()
        {
            match msg {
                WM_MOUSEMOVE => guard.mouse_moves += 1,
                WM_LBUTTONDOWN => guard.left_down += 1,
                WM_LBUTTONUP => guard.left_up += 1,
                WM_MOUSEWHEEL => {
                    let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16;
                    guard.wheel_deltas.push(delta);
                }
                WM_KEYDOWN => {
                    let scan = ((lparam >> 16) & 0xFF) as u16;
                    guard.key_down_scans.push(scan);
                }
                WM_KEYUP => {
                    let scan = ((lparam >> 16) & 0xFF) as u16;
                    guard.key_up_scans.push(scan);
                }
                _ => {}
            }
        }
        // SAFETY: Standard default window procedure forwarding.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    let class_name: Vec<u16> = "relmouse_test_catcher\0".encode_utf16().collect();
    let title: Vec<u16> = "relmouse_test_catcher\0".encode_utf16().collect();

    // SAFETY: Creating a disposable top-level test window owned by this thread.
    let hwnd = unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&raw const wc);
        let h = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            400,
            300,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        assert!(!h.is_null(), "failed to create catcher window");
        ShowWindow(h, SW_SHOW);
        SetWindowPos(h, HWND_TOPMOST, 100, 100, 400, 300, SWP_SHOWWINDOW);
        SetForegroundWindow(h);
        // Move cursor into the middle of the catcher window.
        windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos(300, 250);
        h
    };

    struct WindowGuard(HWND);
    impl Drop for WindowGuard {
        fn drop(&mut self) {
            // SAFETY: Destroying the catcher window created in this test.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
    let _win_guard = WindowGuard(hwnd);

    let pump = || {
        let mut msg: windows_sys::Win32::UI::WindowsAndMessaging::MSG =
            unsafe { std::mem::zeroed() };
        // SAFETY: Non-blocking message pump for this thread's test window.
        unsafe {
            while PeekMessageW(&raw mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
    };

    std::thread::sleep(std::time::Duration::from_millis(80));
    pump();

    let mut backend = Win32SendInputBackend::new();
    backend.move_rel(12, 8).unwrap();
    backend.mouse_button(MouseButton::Left, true).unwrap();
    backend.mouse_button(MouseButton::Left, false).unwrap();
    backend.mouse_scroll(-1).unwrap();
    backend.key(KeyCode::W, true).unwrap();
    backend.key(KeyCode::W, false).unwrap();
    backend.release_all().unwrap();

    std::thread::sleep(std::time::Duration::from_millis(80));
    pump();

    let result = log.lock().unwrap();
    let (w_scan, _) = KeyCode::W.scan_code();
    assert!(result.mouse_moves >= 1, "expected WM_MOUSEMOVE");
    assert!(result.left_down >= 1, "expected WM_LBUTTONDOWN");
    assert!(result.left_up >= 1, "expected WM_LBUTTONUP");
    assert!(
        result.wheel_deltas.contains(&-120),
        "expected WM_MOUSEWHEEL(-120), got {:?}",
        result.wheel_deltas
    );
    assert!(
        result.key_down_scans.contains(&w_scan),
        "expected WM_KEYDOWN scan 0x{w_scan:x}, got {:?}",
        result.key_down_scans
    );
    assert!(
        result.key_up_scans.contains(&w_scan),
        "expected WM_KEYUP scan 0x{w_scan:x}, got {:?}",
        result.key_up_scans
    );
}

#[test]
#[ignore = "emits real OS input; requires RELMOUSE_LIVE_TESTS=1"]
fn live_epp_roundtrip() {
    require_live_opt_in();

    let sys = Win32EppSys;
    let before = sys.get_mouse().expect("read initial EPP");
    let backup_path = std::env::temp_dir().join(format!(
        "relmouse_live_epp_backup_{}.json",
        std::process::id()
    ));

    {
        let _guard = EppGuard::acquire(sys, backup_path.clone()).expect("acquire EPP guard");
        let during = sys.get_mouse().expect("read EPP while disabled");
        assert_eq!(during, [0, 0, 0], "EPP must be [0,0,0] while guard active");
    }

    let after = sys.get_mouse().expect("read restored EPP");
    assert_eq!(after, before, "EPP must restore byte-for-byte on drop");
    assert!(!backup_path.exists());
}

#[test]
#[ignore = "emits real OS input; requires RELMOUSE_LIVE_TESTS=1"]
fn live_high_res_timer_cadence() {
    require_live_opt_in();

    let mut timer = Win32HighResTimer::new().expect("create high-res timer");
    let abort = AtomicBool::new(false);
    timer.reset_epoch();

    let mut max_err_us = 0_u64;
    for i in 1..=25_u64 {
        let target_us = i * 4_000;
        assert!(timer.wait_until_us(target_us, &abort));
        let actual = timer.elapsed_us();
        let err = actual.abs_diff(target_us);
        max_err_us = max_err_us.max(err);
    }

    assert!(
        max_err_us < 2_500,
        "250 Hz timer jitter too high: max_err_us={max_err_us}"
    );
    let _ = Ordering::Acquire;
}
