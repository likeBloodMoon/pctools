//! Storage scans: the NTFS file table when it can be read, the folder walk
//! otherwise.

use std::io;
use std::path::Path;

use pctools_core::usage::{self, DiskUsage, ScanOptions, ScanProgress};

/// How long a folder walk runs before the file table takes over. Small
/// folders finish well inside this; on CI, System32 walks in about 1.5 s
/// while Program Files takes nearly two minutes to walk and 6 s to read
/// from the table.
#[cfg(windows)]
const WALK_FIRST: std::time::Duration = std::time::Duration::from_secs(3);

/// Where the space under `root` went. Read-only.
///
/// As administrator on NTFS, a whole drive is read from the drive's file
/// table in one pass, and kept: later scans of that drive or any folder on
/// it only read what the change journal says changed, so they take a
/// moment. A folder on a drive not read yet is walked first, because the
/// table always covers the whole drive; if the walk is still going after a
/// few seconds, the table takes over. Without admin, on FAT or exFAT, or on a network
/// share, it's always the walk.
pub fn scan(root: &Path, options: &ScanOptions, progress: &ScanProgress) -> io::Result<DiskUsage> {
    #[cfg(windows)]
    if crate::is_elevated() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let restart = |progress: &ScanProgress| {
            progress.files.store(0, Ordering::Relaxed);
            progress.bytes.store(0, Ordering::Relaxed);
        };
        // A whole drive, or any folder on a drive already read this session.
        if root.parent().is_none() || crate::windows::mft::cached(root) {
            if let Ok(found) = crate::windows::mft::scan(root, options, progress) {
                return Ok(found);
            }
            restart(progress);
            return usage::scan(root, options, progress);
        }

        let (done, switched) = (AtomicBool::new(false), AtomicBool::new(false));
        let walked = std::thread::scope(|s| {
            let timer = s.spawn(|| {
                let started = std::time::Instant::now();
                while !done.load(Ordering::Acquire) {
                    let Some(left) = WALK_FIRST.checked_sub(started.elapsed()) else {
                        // Unless Stop was already pressed.
                        if !progress.cancel.swap(true, Ordering::AcqRel) {
                            switched.store(true, Ordering::Release);
                        }
                        return;
                    };
                    std::thread::park_timeout(left);
                }
            });
            let walked = usage::scan(root, options, progress);
            done.store(true, Ordering::Release);
            timer.thread().unpark();
            walked
        });
        if !switched.load(Ordering::Acquire) {
            return walked;
        }
        progress.cancel.store(false, Ordering::Release);
        restart(progress);
        if let Ok(found) = crate::windows::mft::scan(root, options, progress) {
            return Ok(found);
        }
        restart(progress);
    }
    usage::scan(root, options, progress)
}

/// The file table scan alone, without falling back. Needs administrator
/// rights and an NTFS drive.
pub fn scan_file_table(root: &Path, options: &ScanOptions, progress: &ScanProgress) -> io::Result<DiskUsage> {
    #[cfg(windows)]
    return crate::windows::mft::scan(root, options, progress);
    #[cfg(not(windows))]
    {
        let _ = (root, options, progress);
        Err(io::Error::new(io::ErrorKind::Unsupported, "only on Windows"))
    }
}
