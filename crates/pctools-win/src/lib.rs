//! Windows-specific reads for PC Tools: WMI, the registry and a few Win32
//! calls. Implements [`pctools_core::probe::SystemProbe`].
//!
//! On other platforms the crate still builds, so the workspace can be tested
//! anywhere, but every probe returns "only available on Windows".

pub mod actions;
pub mod appearance;
pub mod codes;
pub mod dism;
pub mod netsettings;
pub mod process;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use crate::windows::{WindowsNet, WindowsProbe, dns_config, is_elevated, relaunch_as_admin, wifi_status};

#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use crate::stub::{WindowsNet, WindowsProbe, dns_config, is_elevated, relaunch_as_admin, wifi_status};

#[cfg(windows)]
pub(crate) use crate::windows::sys;

/// Stand-ins so the action registry builds and tests everywhere.
#[cfg(not(windows))]
pub(crate) mod sys {
    use std::collections::HashSet;

    pub struct PausedService;
    pub struct StoppedExplorer;

    pub fn running_processes() -> HashSet<String> {
        HashSet::new()
    }
    pub fn pause_service(_name: &str) -> Result<Option<PausedService>, String> {
        Ok(None)
    }
    pub fn recycle_bin_size() -> Result<(u64, u64), String> {
        Err("only available on Windows".into())
    }
    pub fn empty_recycle_bin() -> Result<(), String> {
        Err("only available on Windows".into())
    }
    pub fn free_space(_path: &str) -> Option<u64> {
        None
    }
    pub fn stop_explorer(_elevated: bool) -> Option<StoppedExplorer> {
        None
    }
}
