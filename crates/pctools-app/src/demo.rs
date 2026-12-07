//! Sample data for screenshots on machines that are not Windows. Debug
//! builds only, behind `PCTOOLS_DEMO=1`, and the window says so.

use anyhow::Result;
use chrono::Local;

use pctools_core::model::*;
use pctools_core::probe::SystemProbe;

pub struct DemoProbe;

pub fn enabled() -> bool {
    cfg!(debug_assertions) && std::env::var("PCTOOLS_DEMO").as_deref() == Ok("1")
}

impl SystemProbe for DemoProbe {
    fn system_info(&self) -> Result<SystemInfo> {
        Ok(SystemInfo {
            computer_name: "DEMO-PC".into(),
            user: "DEMO-PC\\demo".into(),
            manufacturer: "Gigabyte Technology Co., Ltd.".into(),
            model: "X570 GAMING X".into(),
            firmware: "UEFI".into(),
            secure_boot: Some(true),
            operating_system: "Microsoft Windows 11 Pro".into(),
            display_version: "25H2".into(),
            build: "10.0.26200 (build 26200)".into(),
            architecture: "64-bit".into(),
            processor: "AMD Ryzen 5 3600X 6-Core Processor".into(),
            cores: Some(6),
            logical_cores: Some(12),
            memory_bytes: 32 * 1024 * 1024 * 1024,
            last_boot: Some(Local::now() - chrono::Duration::hours(30)),
            uptime_secs: Some(30 * 3600 + 720),
            bios_version: "F38".into(),
            ..Default::default()
        })
    }
    fn disk_space(&self) -> Result<Vec<DiskSpace>> {
        Ok(vec![
            DiskSpace::new("C:", "Windows", "NTFS", 2_000_000_000_000, 312_000_000_000),
            DiskSpace::new("D:", "Games", "NTFS", 1_000_000_000_000, 61_000_000_000),
        ])
    }
    fn disk_health(&self) -> Result<Vec<DiskHealth>> {
        Ok(vec![
            DiskHealth {
                friendly_name: "WD_BLACK SN850X 2000GB".into(),
                serial_number: String::new(),
                media_type: "SSD".into(),
                bus_type: "NVMe".into(),
                size: 2_000_000_000_000,
                health_status: "Healthy".into(),
                wear: Some(3),
                uncorrected_read_errors: Some(0),
                temperature_c: Some(41),
                power_on_hours: Some(5120),
                counters_readable: true,
                concerns: vec![],
                verdict: DiskVerdict::Unknown,
            }
            .assess(),
        ])
    }
    fn security(&self) -> Result<SecurityStatus> {
        Ok(SecurityStatus {
            defender: Some(DefenderStatus {
                real_time_protection: true,
                antivirus_enabled: true,
                signature_age_days: Some(0),
                signature_version: "1.421.0.0".into(),
            }),
            antivirus_products: vec!["Windows Defender".into()],
            firewall: ["Domain", "Private", "Public"]
                .iter()
                .map(|n| FirewallProfile {
                    name: (*n).into(),
                    enabled: true,
                    from_policy: false,
                })
                .collect(),
            bitlocker: Some(vec![BitLockerVolume {
                mount_point: "C:".into(),
                protection_status: "Off".into(),
            }]),
            uac_enabled: Some(true),
            smart_screen: "Warn".into(),
            reboot_pending: true,
            ..Default::default()
        }
        .assess("C:"))
    }
    fn events(&self, days: u32) -> Result<EventSummary> {
        Ok(EventSummary::summarize(days, vec![]))
    }
    fn battery(&self) -> Result<Vec<BatteryInfo>> {
        Ok(vec![])
    }
    fn startup_items(&self) -> Result<Vec<StartupItem>> {
        let item = |name: &str, enabled: bool, cmd: &str| StartupItem {
            name: name.into(),
            source: StartupSource::Registry,
            scope: "CurrentUser".into(),
            enabled,
            command: cmd.into(),
            location: "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run".into(),
        };
        Ok(vec![
            item(
                "Discord",
                true,
                "C:\\Users\\demo\\AppData\\Local\\Discord\\Update.exe --processStart Discord.exe",
            ),
            item("Steam", true, "\"C:\\Program Files (x86)\\Steam\\steam.exe\" -silent"),
            item(
                "Spotify",
                false,
                "C:\\Users\\demo\\AppData\\Roaming\\Spotify\\Spotify.exe --autostart",
            ),
            item("SecurityHealth", true, "%windir%\\system32\\SecurityHealthSystray.exe"),
        ])
    }
}
