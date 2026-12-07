//! Windows-specific reads for PC Tools: WMI, the registry and a few Win32
//! calls. Implements [`pctools_core::probe::SystemProbe`].
//!
//! On other platforms the crate still builds, so the workspace can be tested
//! anywhere, but every probe returns "only available on Windows".

pub mod codes;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use crate::windows::{WindowsProbe, is_elevated, relaunch_as_admin};

#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use crate::stub::{WindowsProbe, is_elevated, relaunch_as_admin};
