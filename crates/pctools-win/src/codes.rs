//! Numeric codes Windows reports, turned into words. Pure functions, so they
//! are tested on every platform.

/// `MSFT_PhysicalDisk.MediaType`.
pub fn media_type(code: u16) -> &'static str {
    match code {
        3 => "HDD",
        4 => "SSD",
        5 => "SCM",
        _ => "Unspecified",
    }
}

/// `MSFT_PhysicalDisk.BusType`.
pub fn bus_type(code: u16) -> &'static str {
    match code {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "1394",
        5 => "SSA",
        6 => "Fibre Channel",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "Virtual",
        15 => "File-backed virtual",
        16 => "Storage Spaces",
        17 => "NVMe",
        _ => "Unknown",
    }
}

/// `MSFT_PhysicalDisk.HealthStatus`.
pub fn health_status(code: u16) -> &'static str {
    match code {
        0 => "Healthy",
        1 => "Warning",
        2 => "Unhealthy",
        _ => "Unknown",
    }
}

/// `Win32_EncryptableVolume.ProtectionStatus`.
pub fn bitlocker_protection(code: u32) -> &'static str {
    match code {
        0 => "Off",
        1 => "On",
        _ => "Unknown",
    }
}

/// The SmartScreen value as the old module reported it: a group policy DWORD
/// wins over the Explorer string ("RequireAdmin", "Prompt", "Off").
pub fn smart_screen(policy: Option<u32>, explorer: Option<&str>) -> String {
    match (policy, explorer) {
        (Some(1), _) => "On (policy)".into(),
        (Some(_), _) => "Off (policy)".into(),
        (None, Some(value)) => value.to_string(),
        (None, None) => String::new(),
    }
}

/// A DMTF datetime for a WQL comparison, e.g. `20261130154500.000000+000`.
pub fn wmi_datetime(utc: chrono::DateTime<chrono::Utc>) -> String {
    utc.format("%Y%m%d%H%M%S.000000+000").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn disk_codes() {
        assert_eq!(media_type(4), "SSD");
        assert_eq!(media_type(0), "Unspecified");
        assert_eq!(bus_type(17), "NVMe");
        assert_eq!(bus_type(7), "USB");
        assert_eq!(bus_type(99), "Unknown");
        assert_eq!(health_status(0), "Healthy");
        assert_eq!(health_status(2), "Unhealthy");
        assert_eq!(health_status(5), "Unknown");
    }

    #[test]
    fn bitlocker_codes() {
        assert_eq!(bitlocker_protection(1), "On");
        assert_eq!(bitlocker_protection(0), "Off");
        assert_eq!(bitlocker_protection(2), "Unknown");
    }

    #[test]
    fn smart_screen_policy_wins() {
        assert_eq!(smart_screen(Some(1), Some("Off")), "On (policy)");
        assert_eq!(smart_screen(Some(0), None), "Off (policy)");
        assert_eq!(smart_screen(None, Some("Warn")), "Warn");
        assert_eq!(smart_screen(None, None), "");
    }

    #[test]
    fn dmtf_datetime() {
        let t = chrono::Utc.with_ymd_and_hms(2026, 11, 30, 15, 45, 0).unwrap();
        assert_eq!(wmi_datetime(t), "20261130154500.000000+000");
    }
}
