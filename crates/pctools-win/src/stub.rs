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
