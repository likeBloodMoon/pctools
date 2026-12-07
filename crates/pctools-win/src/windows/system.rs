//! Computer, OS, CPU, firmware.

use anyhow::Result;
use chrono::Local;
use serde::Deserialize;
use windows::Win32::System::SystemInformation::{FIRMWARE_TYPE, FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType};
use wmi::WMIDateTime;

use pctools_core::model::SystemInfo;

use super::{connect, is_elevated, query, reg};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ComputerSystem {
    manufacturer: Option<String>,
    model: Option<String>,
    total_physical_memory: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct OperatingSystem {
    caption: Option<String>,
    version: Option<String>,
    build_number: Option<String>,
    #[serde(rename = "OSArchitecture")]
    os_architecture: Option<String>,
    last_boot_up_time: Option<WMIDateTime>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Processor {
    name: Option<String>,
    number_of_cores: Option<u32>,
    number_of_logical_processors: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Bios {
    #[serde(rename = "SMBIOSBIOSVersion")]
    smbios_bios_version: Option<String>,
    serial_number: Option<String>,
}

pub fn system_info() -> Result<SystemInfo> {
    let wmi = connect("ROOT\\CIMV2")?;
    let computer: Option<ComputerSystem> = query(&wmi, "SELECT Manufacturer, Model, TotalPhysicalMemory FROM Win32_ComputerSystem")?
        .into_iter()
        .next();
    let os: Option<OperatingSystem> = query(
        &wmi,
        "SELECT Caption, Version, BuildNumber, OSArchitecture, LastBootUpTime FROM Win32_OperatingSystem",
    )?
    .into_iter()
    .next();
    // CPU and BIOS are cosmetic; their absence is not worth failing over.
    let cpu: Option<Processor> = query(&wmi, "SELECT Name, NumberOfCores, NumberOfLogicalProcessors FROM Win32_Processor")
        .ok()
        .and_then(|v| v.into_iter().next());
    let bios: Option<Bios> = query(&wmi, "SELECT SMBIOSBIOSVersion, SerialNumber FROM Win32_BIOS")
        .ok()
        .and_then(|v| v.into_iter().next());

    let hklm = reg::hklm();
    let current = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
    let display_version = reg::string(&hklm, current, "DisplayVersion")
        .or_else(|| reg::string(&hklm, current, "ReleaseId"))
        .unwrap_or_default();
    // Readable without elevation, unlike Confirm-SecureBootUEFI.
    let secure_boot = reg::dword(
        &hklm,
        "SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State",
        "UEFISecureBootEnabled",
    )
    .map(|v| v == 1);

    let last_boot = os
        .as_ref()
        .and_then(|o| o.last_boot_up_time.as_ref())
        .map(|t| t.0.with_timezone(&Local));
    let uptime_secs = last_boot.map(|b| (Local::now() - b).num_seconds().max(0) as u64);

    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let os = os.unwrap_or(OperatingSystem {
        caption: None,
        version: None,
        build_number: None,
        os_architecture: None,
        last_boot_up_time: None,
    });

    Ok(SystemInfo {
        computer_name: env("COMPUTERNAME"),
        user: format!("{}\\{}", env("USERDOMAIN"), env("USERNAME")),
        manufacturer: computer.as_ref().and_then(|c| c.manufacturer.clone()).unwrap_or_default(),
        model: computer.as_ref().and_then(|c| c.model.clone()).unwrap_or_default(),
        serial_number: bios.as_ref().and_then(|b| b.serial_number.clone()).unwrap_or_default(),
        bios_version: bios.as_ref().and_then(|b| b.smbios_bios_version.clone()).unwrap_or_default(),
        firmware: firmware_type().into(),
        secure_boot,
        operating_system: os.caption.unwrap_or_default(),
        display_version,
        build: match (os.version, os.build_number) {
            (Some(v), Some(b)) => format!("{v} (build {b})"),
            (Some(v), None) => v,
            _ => String::new(),
        },
        architecture: os.os_architecture.unwrap_or_default(),
        processor: cpu.as_ref().and_then(|c| c.name.clone()).unwrap_or_default().trim().to_string(),
        cores: cpu.as_ref().and_then(|c| c.number_of_cores),
        logical_cores: cpu.as_ref().and_then(|c| c.number_of_logical_processors),
        memory_bytes: computer.and_then(|c| c.total_physical_memory).unwrap_or_default(),
        last_boot,
        uptime_secs,
        is_admin: is_elevated(),
    })
}

fn firmware_type() -> &'static str {
    let mut kind = FIRMWARE_TYPE::default();
    // SAFETY: a single out-parameter owned by this frame.
    if unsafe { GetFirmwareType(&mut kind) }.is_err() {
        return "Unknown";
    }
    if kind == FirmwareTypeUefi {
        "UEFI"
    } else if kind == FirmwareTypeBios {
        "BIOS"
    } else {
        "Unknown"
    }
}
