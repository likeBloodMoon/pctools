//! Windows-specific reads for PC Tools: WMI, the registry and a few Win32
//! calls. Implements [`pctools_core::probe::SystemProbe`].
//!
//! On other platforms the crate still builds, so the workspace can be tested
//! anywhere, but every probe returns "only available on Windows".

pub mod actions;
pub mod appearance;
pub mod apps;
pub mod boot;
pub mod classic;
pub mod codes;
pub mod crashes;
pub mod dism;
pub mod drivers;
pub mod drives;
pub mod duplicates;
pub mod journal;
pub mod netsettings;
pub mod privacy;
pub mod process;
pub mod program;
pub mod receipts;
pub mod repair;
pub mod schedule;
pub mod servicectl;
pub mod sleep;
pub mod snapshot;
pub mod storage;
pub mod technician;
pub mod uninstall;
pub mod updates;
pub mod winget;
pub mod winspace;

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

/// The user's Documents folder, wherever OneDrive or a policy moved it.
pub fn documents_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        use ::windows::Win32::System::Com::CoTaskMemFree;
        use ::windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
        // SAFETY: the returned string is copied, then freed with the
        // allocator the documentation names.
        unsafe {
            let p = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
            let path = p.to_string().ok().map(std::path::PathBuf::from);
            CoTaskMemFree(Some(p.0 as *const _));
            path
        }
    }
    #[cfg(not(windows))]
    std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Documents"))
}

/// Where reports and driver backups go: `Documents\PC Tools`, or the stick
/// in technician mode.
pub fn output_dir() -> std::path::PathBuf {
    match pctools_core::stick() {
        Some(s) => s.reports(),
        None => documents_dir().unwrap_or_default().join("PC Tools"),
    }
}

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

/// The autostart audit: what starts by itself, its signatures, and what is
/// new since the last snapshot. Takes a few seconds.
pub fn autostart_audit() -> Result<pctools_core::autostart::Audit, String> {
    #[cfg(windows)]
    return Ok(windows::signature::audit());
    #[cfg(not(windows))]
    Err("the autostart audit is only on Windows".into())
}

/// What the Wi-Fi drops guide reads, over the last `days` days.
pub fn wifi_drops(days: u32) -> Result<pctools_core::guide::WifiReading, String> {
    #[cfg(windows)]
    return Ok(windows::wifi_reading(days));
    #[cfg(not(windows))]
    {
        let _ = days;
        Err("the Wi-Fi check is only on Windows".into())
    }
}

/// The latency and throttling check: measures for `secs` seconds, or
/// until `progress.cancel`, while reporting live into `progress`.
pub fn measure_latency(
    secs: u32,
    progress: &pctools_core::latency::LatencyProgress,
) -> Result<pctools_core::latency::LatencyReport, String> {
    #[cfg(windows)]
    return windows::latency::measure(secs, progress);
    #[cfg(not(windows))]
    {
        let _ = (secs, progress);
        Err("the latency check is only on Windows".into())
    }
}

/// The signature of the program a command or path names.
#[cfg(windows)]
pub fn signature_of(program: &str) -> pctools_core::autostart::Signature {
    windows::signature::check(program)
}
