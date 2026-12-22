//! Non-Windows builds: everything reports that it needs Windows.

use anyhow::{Result, bail};
use pctools_core::model::{BatteryInfo, DiskHealth, DiskSpace, EventSummary, SecurityStatus, StartupItem, SystemInfo};
use pctools_core::probe::SystemProbe;

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsProbe;

const MESSAGE: &str = "only available on Windows";

impl SystemProbe for WindowsProbe {
    fn system_info(&self) -> Result<SystemInfo> {
        bail!(MESSAGE)
    }
    fn disk_space(&self) -> Result<Vec<DiskSpace>> {
        bail!(MESSAGE)
    }
    fn disk_health(&self) -> Result<Vec<DiskHealth>> {
        bail!(MESSAGE)
    }
    fn security(&self) -> Result<SecurityStatus> {
        bail!(MESSAGE)
    }
    fn events(&self, _days: u32) -> Result<EventSummary> {
        bail!(MESSAGE)
    }
    fn battery(&self) -> Result<Vec<BatteryInfo>> {
        bail!(MESSAGE)
    }
    fn startup_items(&self) -> Result<Vec<StartupItem>> {
        bail!(MESSAGE)
    }
}

pub fn is_elevated() -> bool {
    false
}

pub fn relaunch_as_admin(_args: &str) -> Result<()> {
    bail!(MESSAGE)
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsNet;

impl pctools_core::net::NetProbe for WindowsNet {
    fn adapters(&self) -> Result<Vec<pctools_core::net::Adapter>> {
        bail!(MESSAGE)
    }
    fn ping(&self, _: std::net::Ipv4Addr, _: std::time::Duration) -> Option<f64> {
        None
    }
    fn ping_ttl(&self, _: std::net::Ipv4Addr, _: u8, _: std::time::Duration) -> pctools_core::net::HopReply {
        pctools_core::net::HopReply::NoReply
    }
    fn ping_df(&self, _: std::net::Ipv4Addr, _: u16, _: std::time::Duration) -> Option<bool> {
        None
    }
    fn reverse_name(&self, _: std::net::Ipv4Addr) -> Option<String> {
        None
    }
}

pub fn wifi_status() -> Result<Option<pctools_core::net::wifi::WifiStatus>> {
    Ok(None)
}

pub fn dns_config(_adapter_id: &str) -> Result<pctools_core::net::DnsConfig> {
    bail!(MESSAGE)
}

/// Stand-ins so the action registry builds and tests everywhere.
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
    pub fn service_state(_name: &str) -> Option<(pctools_core::services::StartType, bool)> {
        None
    }
    pub fn restore_points() -> Result<Vec<pctools_core::model::RestorePoint>, String> {
        Err("System Restore is only on Windows".into())
    }
    pub fn create_restore_point(_description: &str) -> Result<pctools_core::model::RestorePoint, String> {
        Err("System Restore is only on Windows".into())
    }
    pub fn set_service_start(_name: &str, _start: pctools_core::services::StartType) -> Result<(), String> {
        Err("only available on Windows".into())
    }
    pub fn stop_service(_name: &str) -> Result<(), String> {
        Err("only available on Windows".into())
    }
    pub fn start_service(_name: &str) -> Result<(), String> {
        Err("only available on Windows".into())
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WinRegistry;

impl pctools_core::tweaks::Registry for WinRegistry {
    fn get(&self, _: pctools_core::tweaks::Hive, _: &str, _: &str) -> Result<Option<pctools_core::tweaks::Value>, String> {
        Err(MESSAGE.into())
    }
    fn key_exists(&self, _: pctools_core::tweaks::Hive, _: &str) -> bool {
        false
    }
    fn key_is_empty(&self, _: pctools_core::tweaks::Hive, _: &str) -> bool {
        false
    }
    fn set(&self, _: pctools_core::tweaks::Hive, _: &str, _: &str, _: &pctools_core::tweaks::Value) -> Result<(), String> {
        Err(MESSAGE.into())
    }
    fn delete_value(&self, _: pctools_core::tweaks::Hive, _: &str, _: &str) -> Result<(), String> {
        Err(MESSAGE.into())
    }
    fn delete_key(&self, _: pctools_core::tweaks::Hive, _: &str) -> Result<(), String> {
        Err(MESSAGE.into())
    }
}

pub fn set_startup_enabled(_toggle: &pctools_core::model::StartupToggle, _enabled: bool) -> Result<()> {
    bail!(MESSAGE)
}
