//! The read-only interface to the machine. `pctools-win` implements it with
//! WMI and the registry; tests implement it with fixed data.

use anyhow::Result;

use crate::model::{BatteryInfo, DiskHealth, DiskSpace, EventSummary, SecurityStatus, StartupItem, SystemInfo};

/// Every method reads and nothing writes. Implementations must be callable
/// from several threads at once: the health report runs sections in parallel.
pub trait SystemProbe: Sync {
    fn system_info(&self) -> Result<SystemInfo>;
    /// Fixed drives only.
    fn disk_space(&self) -> Result<Vec<DiskSpace>>;
    fn disk_health(&self) -> Result<Vec<DiskHealth>>;
    fn security(&self) -> Result<SecurityStatus>;
    fn events(&self, days: u32) -> Result<EventSummary>;
    /// Empty on a desktop.
    fn battery(&self) -> Result<Vec<BatteryInfo>>;
    /// Run keys and Startup folders, enabled and disabled.
    fn startup_items(&self) -> Result<Vec<StartupItem>>;
    /// Windows and hardware checks beside the score. Each part can fail on
    /// its own inside; an Err here means none of them could run.
    fn pc_checks(&self) -> Result<crate::checks::PcChecks> {
        anyhow::bail!("not available here")
    }
}
