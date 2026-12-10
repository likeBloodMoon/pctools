//! The Windows implementation. Every function here reads; none writes.
//!
//! A WMI connection belongs to the thread that made it (COM rules), and the
//! health report calls the probes from several threads at once, so each probe
//! opens its own connection rather than sharing one.

pub(crate) mod checks;
mod elevation;
pub(crate) mod eventlog;
mod events;
mod hardware;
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
