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

#[cfg(not(windows))]
pub(crate) use crate::stub::sys;
