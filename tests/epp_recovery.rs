//! Public-boundary contract tests for EPP auto-toggle and crash recovery.
//!
//! Uses an in-memory fake `EppSys` and a temp directory so live Windows mouse
//! settings are never touched during `cargo test`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use relmouse_mcp::os::epp::{EppGuard, EppParams, EppSys};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "relmouse_epp_test_{label}_{}_{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone)]
struct FakeEppSys {
    current: Arc<Mutex<EppParams>>,
    set_calls: Arc<Mutex<Vec<EppParams>>>,
}

impl FakeEppSys {
    fn new(initial: EppParams) -> Self {
        Self {
            current: Arc::new(Mutex::new(initial)),
            set_calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn current(&self) -> EppParams {
        *self.current.lock().unwrap()
    }
}

impl EppSys for FakeEppSys {
    fn get_mouse(&self) -> std::io::Result<EppParams> {
        Ok(*self.current.lock().unwrap())
    }

    fn set_mouse(&self, params: EppParams) -> std::io::Result<()> {
        *self.current.lock().unwrap() = params;
        self.set_calls.lock().unwrap().push(params);
        Ok(())
    }
}

#[test]
fn startup_backs_up_disables_epp_and_drop_restores_and_cleans_file() {
    let dir = TempDir::new("normal");
    let backup_path = dir.path.join("epp_backup.json");
    let original = [6, 10, 1];
    let sys = FakeEppSys::new(original);

    {
        let guard = EppGuard::acquire(sys.clone(), backup_path.clone()).expect("acquire EPP");
        assert_eq!(guard.original_params(), original);
        assert_eq!(sys.current(), [0, 0, 0]);
        assert!(backup_path.exists(), "backup file must exist while active");
    }

    assert_eq!(sys.current(), original, "drop must restore original EPP");
    assert!(
        !backup_path.exists(),
        "backup file must be deleted after clean restore"
    );
}

#[test]
fn crash_restart_recovers_original_from_backup_instead_of_zeroes() {
    let dir = TempDir::new("crash");
    let backup_path = dir.path.join("epp_backup.json");
    let true_original = [6, 10, 1];

    // Simulate prior process crashing after disabling EPP: backup has true original,
    // live OS state currently holds [0, 0, 0].
    std::fs::write(&backup_path, r#"{"original_params":[6,10,1]}"#).expect("seed backup");
    let sys = FakeEppSys::new([0, 0, 0]);

    {
        let guard = EppGuard::acquire(sys.clone(), backup_path.clone()).expect("recover EPP");
        assert_eq!(
            guard.original_params(),
            true_original,
            "must recover original params from backup, not overwrite with [0,0,0]"
        );
        assert_eq!(sys.current(), [0, 0, 0]);
    }

    assert_eq!(sys.current(), true_original);
    assert!(!backup_path.exists());
}
