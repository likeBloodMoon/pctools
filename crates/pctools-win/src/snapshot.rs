//! Snapshots of how the PC is set up; see `pctools_core::snapshot`.

use pctools_core::snapshot::Snapshot;

/// Reads everything a snapshot holds. Takes a few seconds, mostly for the
/// scheduled tasks.
pub fn take() -> Result<Snapshot, String> {
    #[cfg(windows)]
    return Ok(crate::windows::snapshot::take());
    #[cfg(not(windows))]
    Err("snapshots are only on Windows".into())
}
