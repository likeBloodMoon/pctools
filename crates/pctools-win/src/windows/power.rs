//! Devices allowed to wake the PC, by name.

use anyhow::Result;
use serde::Deserialize;

use super::query_in;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WakeEnable {
    enable: Option<bool>,
    instance_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PnpEntity {
    #[serde(rename = "DeviceID")]
    device_id: Option<String>,
    name: Option<String>,
}

/// Language-neutral, unlike `powercfg /devicequery`: the power driver's own
/// list, matched to device names.
pub(crate) fn wake_devices() -> Result<Vec<String>> {
    let armed: Vec<WakeEnable> = query_in("ROOT\\WMI", "SELECT Enable, InstanceName FROM MSPower_DeviceWakeEnable")?;
    let ids: Vec<String> = armed
        .into_iter()
        .filter(|w| w.enable == Some(true))
        .filter_map(|w| w.instance_name)
        .map(|n| n.strip_suffix("_0").unwrap_or(&n).to_ascii_uppercase())
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let devices: Vec<PnpEntity> = query_in("ROOT\\CIMV2", "SELECT DeviceID, Name FROM Win32_PnPEntity")?;
    let mut names: Vec<String> = devices
        .into_iter()
        .filter(|d| d.device_id.as_ref().is_some_and(|id| ids.contains(&id.to_ascii_uppercase())))
        .filter_map(|d| d.name)
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}
