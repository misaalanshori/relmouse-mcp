//! Automatic Windows Enhance Pointer Precision (EPP) toggle with crash recovery.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Windows `SPI_GETMOUSE` / `SPI_SETMOUSE` tuple:
/// `[mouseThreshold1, mouseThreshold2, mouseAcceleration]`.
pub type EppParams = [i32; 3];

/// Persisted crash-recovery record written atomically to `%LOCALAPPDATA%\relmouse-mcp\epp_backup.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct EppBackup {
    original_params: EppParams,
}

/// Thin OS seam for querying and setting Windows mouse acceleration parameters.
pub trait EppSys: Send {
    /// Reads the current `[threshold1, threshold2, acceleration]` parameters.
    ///
    /// # Errors
    /// Returns an I/O error if the OS query fails.
    fn get_mouse(&self) -> io::Result<EppParams>;

    /// Applies `[threshold1, threshold2, acceleration]` for the current session only.
    ///
    /// # Errors
    /// Returns an I/O error if the OS call fails.
    fn set_mouse(&self, params: EppParams) -> io::Result<()>;
}

/// Returns the default backup file path under `%LOCALAPPDATA%\relmouse-mcp\epp_backup.json`.
#[must_use]
pub fn default_backup_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("relmouse-mcp").join("epp_backup.json")
}

/// RAII guard that disables EPP on acquisition and restores the original setting on drop.
#[derive(Debug)]
pub struct EppGuard<S: EppSys> {
    sys: S,
    backup_path: PathBuf,
    original: EppParams,
    restored: bool,
}

impl<S: EppSys> EppGuard<S> {
    /// Recovers `original_params` from `backup_path` if a previous run crashed,
    /// otherwise reads live OS params and writes them atomically to `backup_path`,
    /// then applies `[0, 0, 0]` in-memory for the current session.
    ///
    /// # Errors
    /// Returns an I/O error if reading/writing the backup file or querying/setting
    /// mouse parameters fails.
    pub fn acquire(sys: S, backup_path: PathBuf) -> io::Result<Self> {
        let original = if backup_path.exists() {
            let text = std::fs::read_to_string(&backup_path)?;
            let backup: EppBackup = serde_json::from_str(&text)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            tracing::warn!(
                backup = %backup_path.display(),
                params = ?backup.original_params,
                "recovered EPP original params from prior crash backup"
            );
            backup.original_params
        } else {
            let live = sys.get_mouse()?;
            write_backup_atomic(
                &backup_path,
                EppBackup {
                    original_params: live,
                },
            )?;
            live
        };

        sys.set_mouse([0, 0, 0])?;
        Ok(Self {
            sys,
            backup_path,
            original,
            restored: false,
        })
    }

    /// Returns the original EPP parameters that will be restored on drop.
    #[must_use]
    pub const fn original_params(&self) -> EppParams {
        self.original
    }

    /// Returns the backup file path used by this guard.
    #[must_use]
    pub fn backup_path(&self) -> &Path {
        &self.backup_path
    }

    /// Idempotently restores the original EPP parameters and deletes the backup file.
    ///
    /// # Errors
    /// Returns an I/O error if restoring the OS parameters fails.
    pub fn restore(&mut self) -> io::Result<()> {
        if self.restored {
            return Ok(());
        }
        self.sys.set_mouse(self.original)?;
        if self.backup_path.exists()
            && let Err(err) = std::fs::remove_file(&self.backup_path)
        {
            tracing::warn!(
                backup = %self.backup_path.display(),
                %err,
                "failed to remove epp_backup.json after restoring EPP"
            );
        }
        self.restored = true;
        Ok(())
    }
}

impl<S: EppSys> Drop for EppGuard<S> {
    fn drop(&mut self) {
        if let Err(err) = self.restore() {
            tracing::error!(%err, "failed to restore EPP parameters on drop");
        }
    }
}

fn write_backup_atomic(path: &Path, backup: EppBackup) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("json.tmp");
    let json = serde_json::to_string(&backup).map_err(io::Error::other)?;
    std::fs::write(&tmp_path, json)?;
    std::fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Production [`EppSys`] implementation backed by Win32 `SystemParametersInfoW`.
#[cfg(windows)]
#[derive(Debug, Default, Clone, Copy)]
pub struct Win32EppSys;

#[cfg(windows)]
impl EppSys for Win32EppSys {
    fn get_mouse(&self) -> io::Result<EppParams> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETMOUSE, SystemParametersInfoW};

        let mut params: EppParams = [0, 0, 0];
        // SAFETY: `params` is a valid `[i32; 3]` buffer as required by `SPI_GETMOUSE`.
        let ok = unsafe { SystemParametersInfoW(SPI_GETMOUSE, 0, params.as_mut_ptr().cast(), 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(params)
    }

    fn set_mouse(&self, mut params: EppParams) -> io::Result<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_SETMOUSE, SystemParametersInfoW};

        // Pass `fWinIni = 0` so changes stay strictly in-memory for this Windows session.
        // SAFETY: `params` is a valid `[i32; 3]` buffer as required by `SPI_SETMOUSE`.
        let ok = unsafe { SystemParametersInfoW(SPI_SETMOUSE, 0, params.as_mut_ptr().cast(), 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
