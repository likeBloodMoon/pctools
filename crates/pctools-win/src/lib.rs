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
pub mod repair;
pub mod servicectl;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use crate::windows::{
    WinRegistry, WindowsNet, WindowsProbe, dns_config, is_elevated, relaunch_as_admin, set_startup_enabled, wifi_status,
};

#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use crate::stub::{
    WinRegistry, WindowsNet, WindowsProbe, dns_config, is_elevated, relaunch_as_admin, set_startup_enabled, wifi_status,
};

/// Every action PC Tools can run by id: cleanup first, then repairs.
pub fn all_actions() -> Vec<Box<dyn pctools_core::action::Action>> {
    let mut all = actions::registry();
    all.extend(repair::registry());
    all
}

#[cfg(windows)]
pub(crate) use crate::windows::sys;

#[cfg(not(windows))]
pub(crate) use crate::stub::sys;
