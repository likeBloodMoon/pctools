//! Storage scans: the NTFS file table when it can be read, the folder walk
//! otherwise.

use std::io;
use std::path::Path;

use pctools_core::usage::{self, DiskUsage, ScanOptions, ScanProgress};

/// Where the space under `root` went. For a whole NTFS drive, as
/// administrator, this reads the drive's file table in one pass; anywhere
/// else (a folder, no admin, FAT or exFAT, a network share) it walks the
/// folders. The table covers the whole drive, so for one folder the walk is
/// usually quicker. Read-only either way.
pub fn scan(root: &Path, options: &ScanOptions, progress: &ScanProgress) -> io::Result<DiskUsage> {
    #[cfg(windows)]
    if root.parent().is_none() && crate::is_elevated() {
        use std::sync::atomic::Ordering;
        if let Ok(found) = crate::windows::mft::scan(root, options, progress) {
            return Ok(found);
        }
        // The walk counts from zero again.
        progress.files.store(0, Ordering::Relaxed);
        progress.bytes.store(0, Ordering::Relaxed);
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
