//! Drives, physical disk health, battery.

use std::collections::HashMap;

use anyhow::Result;
use serde::Deserialize;

use pctools_core::model::{BatteryInfo, DiskHealth, DiskSpace, DiskVerdict};

use crate::codes;

use super::{connect, query, query_in};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LogicalDisk {
    #[serde(rename = "DeviceID")]
    device_id: String,
    volume_name: Option<String>,
    file_system: Option<String>,
    size: Option<u64>,
    free_space: Option<u64>,
}

/// Every local fixed drive (DriveType 3).
pub fn disk_space() -> Result<Vec<DiskSpace>> {
    let disks: Vec<LogicalDisk> = query_in(
        "ROOT\\CIMV2",
        "SELECT DeviceID, VolumeName, FileSystem, Size, FreeSpace FROM Win32_LogicalDisk WHERE DriveType = 3",
    )?;
    let mut out: Vec<DiskSpace> = disks
        .into_iter()
        .map(|d| {
            DiskSpace::new(
                d.device_id,
                d.volume_name.unwrap_or_default(),
                d.file_system.unwrap_or_default(),
                d.size.unwrap_or_default(),
                d.free_space.unwrap_or_default(),
            )
        })
        .collect();
    out.sort_by(|a, b| a.drive.cmp(&b.drive));
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PhysicalDisk {
    #[serde(rename = "__PATH")]
    path: Option<String>,
    device_id: Option<String>,
    friendly_name: Option<String>,
    serial_number: Option<String>,
    media_type: Option<u16>,
    bus_type: Option<u16>,
    size: Option<u64>,
    health_status: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ReliabilityCounter {
    device_id: Option<String>,
    wear: Option<u32>,
    read_errors_uncorrected: Option<u64>,
    temperature: Option<u32>,
    power_on_hours: Option<u64>,
}

/// Windows' own health verdict per physical disk, refined by the SMART-style
/// reliability counters where they can be read (usually needs admin, and
/// never works behind a USB bridge).
pub fn disk_health() -> Result<Vec<DiskHealth>> {
    let storage = connect("ROOT\\Microsoft\\Windows\\Storage")?;
    let disks: Vec<PhysicalDisk> = query(
        &storage,
        "SELECT __PATH, ObjectId, DeviceId, FriendlyName, SerialNumber, MediaType, BusType, Size, HealthStatus \
         FROM MSFT_PhysicalDisk",
    )?;
    // Listing the counters directly works on some builds; elsewhere the
    // provider only answers through each disk's association, which is the
    // route Get-StorageReliabilityCounter takes.
    let mut counters: HashMap<String, ReliabilityCounter> = query::<ReliabilityCounter>(
        &storage,
        "SELECT DeviceId, Wear, ReadErrorsUncorrected, Temperature, PowerOnHours FROM MSFT_StorageReliabilityCounter",
    )
    .unwrap_or_default()
    .into_iter()
    .filter_map(|c| Some((c.device_id.clone()?, c)))
    .collect();
    for d in &disks {
        let (Some(id), Some(path)) = (&d.device_id, &d.path) else {
            continue;
        };
        if counters.contains_key(id) {
            continue;
        }
        let wql = format!("ASSOCIATORS OF {{{path}}} WHERE AssocClass = MSFT_PhysicalDiskToStorageReliabilityCounter");
        if let Some(c) = query::<ReliabilityCounter>(&storage, &wql).ok().and_then(|v| v.into_iter().next()) {
            counters.insert(id.clone(), c);
        }
    }

    Ok(disks
        .into_iter()
        .map(|d| {
            let counter = d.device_id.as_ref().and_then(|id| counters.get(id));
            DiskHealth {
                friendly_name: d.friendly_name.unwrap_or_else(|| "Disk".into()),
                serial_number: d.serial_number.unwrap_or_default().trim().to_string(),
                media_type: codes::media_type(d.media_type.unwrap_or(0)).into(),
                bus_type: codes::bus_type(d.bus_type.unwrap_or(0)).into(),
                size: d.size.unwrap_or_default(),
                health_status: codes::health_status(d.health_status.unwrap_or(5)).into(),
                wear: counter.and_then(|c| c.wear),
                uncorrected_read_errors: counter.and_then(|c| c.read_errors_uncorrected),
                // 0 means "not reported" for both of these.
                temperature_c: counter.and_then(|c| c.temperature).filter(|t| *t > 0),
                power_on_hours: counter.and_then(|c| c.power_on_hours).filter(|h| *h > 0),
                counters_readable: counter.is_some(),
                concerns: Vec::new(),
                verdict: DiskVerdict::Unknown,
            }
            .assess()
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Battery {
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct StaticData {
    instance_name: Option<String>,
    designed_capacity: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct FullCharge {
    instance_name: Option<String>,
    full_charged_capacity: Option<u32>,
}

/// Wear per battery. Empty on a desktop. The design capacity usually needs
/// admin to read; without it the verdict says the capacity could not be read
/// and the score is not affected.
pub fn battery() -> Result<Vec<BatteryInfo>> {
    let batteries: Vec<Battery> = query_in("ROOT\\CIMV2", "SELECT Name FROM Win32_Battery")?;
    if batteries.is_empty() {
        return Ok(Vec::new());
    }

    let wmi = connect("ROOT\\WMI");
    let statics: Vec<StaticData> = wmi
        .as_ref()
        .ok()
        .and_then(|c| query(c, "SELECT InstanceName, DesignedCapacity FROM BatteryStaticData").ok())
        .unwrap_or_default();
    let full: HashMap<String, u32> = wmi
        .as_ref()
        .ok()
        .and_then(|c| query::<FullCharge>(c, "SELECT InstanceName, FullChargedCapacity FROM BatteryFullChargedCapacity").ok())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| Some((f.instance_name?, f.full_charged_capacity?)))
        .collect();

    if statics.is_empty() {
        // Capacities unreadable: still list the batteries, without a grade.
        return Ok(batteries
            .into_iter()
            .map(|b| BatteryInfo::new(b.name.unwrap_or_else(|| "Battery".into()), None, None))
            .collect());
    }

    Ok(statics
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            let full_charge = s.instance_name.as_ref().and_then(|n| full.get(n).copied());
            let name = batteries
                .get(i)
                .and_then(|b| b.name.clone())
                .unwrap_or_else(|| format!("Battery {}", i + 1));
            BatteryInfo::new(name, s.designed_capacity, full_charge)
        })
        .collect())
}
