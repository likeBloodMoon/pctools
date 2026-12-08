//! System Restore points through WMI (`root\default`, class SystemRestore).

use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Local;
use serde::Deserialize;
use wmi::{Variant, WMIDateTime};

use pctools_core::model::RestorePoint;
use pctools_core::tweaks::{Hive, Registry, Value};

use super::{connect, query};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Point {
    sequence_number: Option<u32>,
    description: Option<String>,
    creation_time: Option<WMIDateTime>,
}

/// Oldest first. An error usually means System Restore is unavailable
/// (Windows Server, or the service is disabled).
pub fn restore_points() -> Result<Vec<RestorePoint>> {
    let rows: Vec<Point> = query(
        &connect("root\\default")?,
        "SELECT SequenceNumber, Description, CreationTime FROM SystemRestore",
    )?;
    let mut points: Vec<RestorePoint> = rows
        .into_iter()
        .map(|p| RestorePoint {
            sequence: p.sequence_number.unwrap_or(0),
            description: p.description.unwrap_or_default(),
            created: p.creation_time.map(|t| t.0.with_timezone(&Local)),
        })
        .collect();
    points.sort_by_key(|p| p.sequence);
    Ok(points)
}

const SR_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
const FREQUENCY: &str = "SystemRestorePointCreationFrequency";

/// Creates a restore point and confirms it exists. Windows normally skips
/// a request made within 24 hours of the last point and still reports
/// success, so the limit is lifted for this one call and put back after.
pub fn create_restore_point(description: &str) -> Result<RestorePoint> {
    let before = restore_points().context("System Restore is not available on this PC")?;
    let reg = crate::WinRegistry;
    let old = reg.get(Hive::Machine, SR_KEY, FREQUENCY).ok().flatten();
    let _ = reg.set(Hive::Machine, SR_KEY, FREQUENCY, &Value::Dword(0));
    let result = (|| -> Result<u32> {
        let con = connect("root\\default")?;
        let params = con
            .get_object("SystemRestore")?
            .get_method("CreateRestorePoint")?
            .context("SystemRestore has no CreateRestorePoint method")?
            .spawn_instance()?;
        params.put_property("Description", description.to_string())?;
        params.put_property("RestorePointType", 12u32)?; // MODIFY_SETTINGS
        params.put_property("EventType", 100u32)?; // BEGIN_SYSTEM_CHANGE
        let out = con
            .exec_method("SystemRestore", "CreateRestorePoint", Some(&params))?
            .context("no result from CreateRestorePoint")?;
        Ok(match out.get_property("ReturnValue")? {
            Variant::UI4(n) => n,
            Variant::I4(n) => n as u32,
            _ => 0,
        })
    })();
    match old {
        Some(v) => {
            let _ = reg.set(Hive::Machine, SR_KEY, FREQUENCY, &v);
        }
        None => {
            let _ = reg.delete_value(Hive::Machine, SR_KEY, FREQUENCY);
        }
    }
    match result? {
        0 => {}
        1058 => anyhow::bail!("System Restore's service is disabled"),
        code => {
            anyhow::bail!("Windows refused to create a restore point (error {code}); System Protection may be off for the system drive")
        }
    }
    // The point appears a moment after the call returns.
    let newest = before.last().map(|p| p.sequence).unwrap_or(0);
    for _ in 0..20 {
        if let Some(p) = restore_points()?.into_iter().find(|p| p.sequence > newest) {
            return Ok(p);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    anyhow::bail!("Windows said the restore point was created, but it does not appear in the list")
}
