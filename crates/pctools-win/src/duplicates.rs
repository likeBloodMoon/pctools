//! The duplicate file finder: `pctools_core::duplicates` on the Windows
//! file system. Reads only.

use std::io;
use std::path::{Component, Path, PathBuf};

use pctools_core::duplicates::{self, Duplicates, Options};
use pctools_core::usage::ScanProgress;

/// The Windows file system as the finder sees it.
#[cfg(windows)]
pub use crate::windows::dupes::WinFiles;

/// Identical files under `root`. Cloud files that aren't downloaded are
/// counted and never opened.
pub fn find(root: &Path, options: &Options, progress: &ScanProgress) -> io::Result<Duplicates> {
    #[cfg(windows)]
    return duplicates::find(root, options, &WinFiles, progress);
    #[cfg(not(windows))]
    duplicates::find(root, options, &duplicates::StdFiles, progress)
}

/// Where Windows and programs keep copies on purpose (removing one breaks
/// them), and the folders on the searched drive only Windows uses. Left out
/// unless asked for.
pub fn system_folders(root: &Path) -> Vec<PathBuf> {
    let root = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    let mut out: Vec<PathBuf> = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    if let Some(Component::Prefix(drive)) = root.components().next() {
        let drive = PathBuf::from(drive.as_os_str()).join(std::path::MAIN_SEPARATOR_STR);
        out.push(drive.join("$Recycle.Bin"));
        out.push(drive.join("System Volume Information"));
    }
    out.sort();
    out.dedup();
    out
}
