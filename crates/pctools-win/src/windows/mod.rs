//! The Windows implementation. Every function here reads; none writes.
//!
//! A WMI connection belongs to the thread that made it (COM rules), and the
//! health report calls the probes from several threads at once, so each probe
//! opens its own connection rather than sharing one.

pub(crate) mod checks;
pub(crate) mod signature;
pub(crate) mod uninstall;

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SignedDriver {
    device_name: Option<String>,
    device_class: Option<String>,
    driver_provider_name: Option<String>,
    driver_version: Option<String>,
    driver_date: Option<String>,
    signer: Option<String>,
    inf_name: Option<String>,
}

impl From<SignedDriver> for pctools_core::drivers::Driver {
    fn from(r: SignedDriver) -> Self {
        Self {
            device: r.device_name.unwrap_or_default(),
            class: r.device_class.unwrap_or_default(),
            provider: r.driver_provider_name.unwrap_or_default(),
            version: r.driver_version.unwrap_or_default(),
            date: r.driver_date.as_deref().and_then(pctools_core::drivers::cim_date),
            signer: r.signer.unwrap_or_default(),
            inf: r.inf_name.unwrap_or_default(),
        }
    }
}

const DRIVER_FIELDS: &str = "DeviceName, DeviceClass, DriverProviderName, DriverVersion, DriverDate, Signer, InfName";

/// Drivers in use, one per device, from Win32_PnPSignedDriver.
pub(crate) fn drivers() -> Result<Vec<pctools_core::drivers::Driver>> {
    let rows: Vec<SignedDriver> = query_in(
        "ROOT\\CIMV2",
        &format!("SELECT {DRIVER_FIELDS} FROM Win32_PnPSignedDriver WHERE DeviceName IS NOT NULL"),
    )?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// The driver in use for one device, by its device instance ID.
pub(crate) fn device_driver(device_id: &str) -> Result<Option<pctools_core::drivers::Driver>> {
    let rows: Vec<SignedDriver> = query_in(
        "ROOT\\CIMV2",
        &format!(
            "SELECT {DRIVER_FIELDS} FROM Win32_PnPSignedDriver WHERE DeviceID = '{}'",
            wql(device_id)
        ),
    )?;
    Ok(rows.into_iter().next().map(Into::into))
}

/// A value for a WQL string literal: backslash and quote escaped with a
/// backslash, as device instance IDs need.
pub(crate) fn wql(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}
mod drops;
pub(crate) mod dupes;
mod elevation;
pub(crate) mod eventlog;
mod events;
mod hardware;
pub(crate) mod latency;
pub(crate) mod mft;
mod net;
pub(crate) mod power;
mod registry;
mod restore;
mod security;
pub(crate) mod shadow;
pub(crate) mod snapshot;
mod startup;
pub(crate) mod sys;
mod system;
pub(crate) mod update;
pub(crate) mod volume;

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use wmi::WMIConnection;

use pctools_core::model::{BatteryInfo, DiskHealth, DiskSpace, EventSummary, SecurityStatus, StartupItem, SystemInfo};
use pctools_core::probe::SystemProbe;

pub use drops::wifi_reading;
pub use elevation::{is_elevated, relaunch_as_admin};
pub use net::{WindowsNet, dns_config, wifi_status};
pub use registry::WinRegistry;
pub use startup::set_startup_enabled;

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsProbe;

impl SystemProbe for WindowsProbe {
    fn system_info(&self) -> Result<SystemInfo> {
        system::system_info()
    }
    fn disk_space(&self) -> Result<Vec<DiskSpace>> {
        hardware::disk_space()
    }
    fn disk_health(&self) -> Result<Vec<DiskHealth>> {
        hardware::disk_health()
    }
    fn security(&self) -> Result<SecurityStatus> {
        security::security_status()
    }
    fn events(&self, days: u32) -> Result<EventSummary> {
        events::event_summary(days)
    }
    fn battery(&self) -> Result<Vec<BatteryInfo>> {
        hardware::battery()
    }
    fn startup_items(&self) -> Result<Vec<StartupItem>> {
        startup::startup_items()
    }
    fn pc_checks(&self) -> Result<pctools_core::checks::PcChecks> {
        Ok(checks::pc_checks())
    }
}

pub(crate) fn connect(namespace: &str) -> Result<WMIConnection> {
    WMIConnection::with_namespace_path(namespace).with_context(|| format!("could not open WMI namespace {namespace}"))
}

pub(crate) fn query<T: DeserializeOwned>(connection: &WMIConnection, wql: &str) -> Result<Vec<T>> {
    connection.raw_query(wql).with_context(|| format!("WMI query failed: {wql}"))
}

/// Every Windows feature and its state. WMI answers in about a second and
/// without administrator rights; DISM needs both more time and those.
pub(crate) fn features() -> Result<Vec<(String, pctools_core::classic::State)>> {
    use pctools_core::classic::State;
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Feature {
        name: String,
        install_state: u32,
    }
    let all: Vec<Feature> = query_in(r"root\cimv2", "SELECT Name, InstallState FROM Win32_OptionalFeature")?;
    Ok(all
        .into_iter()
        .map(|f| {
            let state = match f.install_state {
                1 => State::Here,
                // Disabled, and disabled with its files removed.
                2 | 3 => State::Off,
                _ => State::Unknown("Windows doesn't know its state.".into()),
            };
            (f.name, state)
        })
        .collect())
}

/// Puts a shortcut to `target` at `link`.
pub(crate) fn make_shortcut(target: &std::path::Path, link: &std::path::Path) -> Result<()> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};
    // SAFETY: COM is balanced on this thread, and only when this call
    // started it; every string outlives the call it is passed to.
    unsafe {
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let run = || -> Result<()> {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shell.SetPath(&HSTRING::from(target.as_os_str()))?;
            if let Some(dir) = target.parent() {
                shell.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
            }
            shell.cast::<IPersistFile>()?.Save(&HSTRING::from(link.as_os_str()), true)?;
            Ok(())
        };
        let r = run();
        if started {
            CoUninitialize();
        }
        r
    }
}

/// The processor Windows itself runs on, also when PC Tools is emulated.
pub(crate) fn native_kind() -> pctools_core::exe::Kind {
    use pctools_core::exe::Kind;
    use windows::Win32::System::SystemInformation::{IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386};
    use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
    let (mut process, mut native) = (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
    // SAFETY: writes the two values it is given.
    let _ = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) };
    match native {
        IMAGE_FILE_MACHINE_ARM64 => Kind::Arm64,
        IMAGE_FILE_MACHINE_I386 => Kind::X86,
        _ => Kind::X64,
    }
}

/// Opens `namespace` and runs one query.
pub(crate) fn query_in<T: DeserializeOwned>(namespace: &str, wql: &str) -> Result<Vec<T>> {
    query(&connect(namespace)?, wql)
}

pub(crate) mod reg {
    //! Small registry helpers that treat "missing" as `None`, which is the
    //! normal answer for most policy values.
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;

    pub fn hklm() -> RegKey {
        RegKey::predef(HKEY_LOCAL_MACHINE)
    }

    pub fn dword(root: &RegKey, path: &str, name: &str) -> Option<u32> {
        root.open_subkey(path).ok()?.get_value::<u32, _>(name).ok()
    }

    pub fn string(root: &RegKey, path: &str, name: &str) -> Option<String> {
        root.open_subkey(path).ok()?.get_value::<String, _>(name).ok()
    }

    pub fn key_exists(root: &RegKey, path: &str) -> bool {
        root.open_subkey(path).is_ok()
    }
}
