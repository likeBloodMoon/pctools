use anyhow::Result;

use super::*;
use crate::boot::{Boot, Slow};
use crate::crashes::{Crash, Lead};
use crate::health::{ReportOptions, build_report};
use crate::model::{BatteryInfo, DiskHealth, DiskSpace, DiskVerdict, EventSummary, SecurityStatus, StartupItem, StartupSource, SystemInfo};
use crate::probe::SystemProbe;

struct Probe {
    free_c: u64,
    startup: usize,
    media: &'static str,
}

impl SystemProbe for Probe {
    fn system_info(&self) -> Result<SystemInfo> {
        Ok(SystemInfo::default())
    }
    fn disk_space(&self) -> Result<Vec<DiskSpace>> {
        Ok(vec![DiskSpace::new("C:", "", "NTFS", 500 << 30, self.free_c)])
    }
    fn disk_health(&self) -> Result<Vec<DiskHealth>> {
        Ok(vec![DiskHealth {
            friendly_name: "Disk".into(),
            serial_number: String::new(),
            media_type: self.media.into(),
            bus_type: "SATA".into(),
            size: 500 << 30,
            health_status: "Healthy".into(),
            wear: None,
            uncorrected_read_errors: None,
            temperature_c: None,
            power_on_hours: None,
            counters_readable: true,
            concerns: vec![],
            verdict: DiskVerdict::Healthy,
        }])
    }
    fn security(&self) -> Result<SecurityStatus> {
        Ok(SecurityStatus::default())
    }
    fn events(&self, days: u32) -> Result<EventSummary> {
        Ok(EventSummary::summarize(days, vec![]))
    }
    fn battery(&self) -> Result<Vec<BatteryInfo>> {
        Ok(vec![])
    }
    fn startup_items(&self) -> Result<Vec<StartupItem>> {
        Ok((0..self.startup)
            .map(|i| StartupItem {
                name: format!("app{i}"),
                source: StartupSource::Registry,
                scope: "CurrentUser".into(),
                enabled: true,
                command: String::new(),
                location: String::new(),
                toggle: None,
            })
            .collect())
    }
}

pub(super) fn health(free_gb: u64, startup: usize, media: &'static str) -> HealthReport {
    build_report(
        &Probe {
            free_c: free_gb << 30,
            startup,
            media,
        },
        &ReportOptions::default(),
    )
}

fn boot(total_s: u64, post_s: u64) -> Boot {
    Boot {
        time: None,
        total_ms: total_s * 1000,
        main_path_ms: (total_s - post_s) * 1000,
        post_boot_ms: post_s * 1000,
        degraded: false,
    }
}

#[test]
fn a_slow_start_points_at_apps_the_disk_and_space() {
    let mut r = BootReport {
        boots: vec![boot(95, 60); 5],
        ..Default::default()
    };
    for _ in 0..3 {
        r.slow.push(Slow {
            time: None,
            kind: SlowKind::App,
            name: "Vendor Updater".into(),
            total_ms: 12_000,
            extra_ms: 9400,
        });
    }
    let steps = slow_start(&r, &health(8, 22, "HDD"));
    let titles: Vec<&str> = steps.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(steps[0].severity, Severity::Bad, "{titles:?}");
    assert!(titles.contains(&"A start takes about 95 s"), "{titles:?}");
    assert!(titles.contains(&"Apps add 60 s after the desktop appears"), "{titles:?}");
    assert!(titles.contains(&"Vendor Updater slowed 3 starts"), "{titles:?}");
    assert!(titles.contains(&"22 programs start with Windows"), "{titles:?}");
    assert!(titles.contains(&"Windows is on a hard disk"), "{titles:?}");
    assert!(titles.contains(&"C: is nearly full"), "{titles:?}");
    assert!(!titles.contains(&"Starts look normal"));
}

#[test]
fn a_quick_start_says_so() {
    let r = BootReport {
        boots: vec![boot(22, 6); 5],
        ..Default::default()
    };
    let steps = slow_start(&r, &health(200, 5, "SSD"));
    assert_eq!(steps[0].title, "Starts look normal");
    assert_eq!(steps[1].title, "A start takes about 22 s");
    assert!(steps.iter().all(|s| s.severity < Severity::Caution));
}

fn crash(kind: Kind, code: Option<u32>, subject: &str) -> Crash {
    Crash {
        time: None,
        kind,
        code,
        subject: subject.into(),
        module: None,
        detail: String::new(),
        dump: None,
    }
}

#[test]
fn crashes_point_at_memory_hardware_and_repeat_apps() {
    let mut c = CrashReport {
        days: 30,
        crashes: vec![
            crash(Kind::BlueScreen, Some(0x1A), ""),
            crash(Kind::BlueScreen, Some(0x1000_0050), ""),
            crash(Kind::Hardware, None, "Memory"),
        ],
        ..Default::default()
    };
    c.crashes.extend((0..4).map(|_| crash(Kind::AppCrash, None, "game.exe")));
    c.leads.push(Lead {
        confidence: Confidence::High,
        title: "rtwlane.sys in 3 dumps".into(),
        detail: "Update it.".into(),
    });
    let steps = crashes(&c, &health(200, 5, "SSD"));
    let titles: Vec<&str> = steps.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles[0], "rtwlane.sys in 3 dumps");
    assert!(titles.contains(&"2 blue screens point at memory"), "{titles:?}");
    assert!(titles.contains(&"The hardware reported 1 error"), "{titles:?}");
    assert!(titles.contains(&"game.exe crashed or hung 4 times"), "{titles:?}");
    assert!(titles.contains(&"Check Windows' own files"), "{titles:?}");

    let calm = crashes(
        &CrashReport {
            days: 30,
            ..Default::default()
        },
        &health(200, 5, "SSD"),
    );
    assert_eq!(calm[0].title, "No blue screens or sudden restarts in 30 days");
}

const FAILED: &str = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-WindowsUpdateClient'/><EventID>20</EventID><TimeCreated SystemTime='2026-12-05T10:00:00.0000000Z'/></System><EventData><Data Name='errorCode'>0x800f0922</Data><Data Name='updateTitle'>2026-12 Cumulative Update for Windows 11 (KB5099999)</Data></EventData></Event>";

#[test]
fn failed_updates_are_read_and_explained() {
    let f = parse_update_failure(FAILED).unwrap();
    assert_eq!(f.code, 0x800F_0922);
    assert!(f.title.contains("KB5099999"));
    assert!(parse_update_failure("<Event><System><EventID>19</EventID></System></Event>").is_none());

    let steps = updates(&[f.clone(), f], &health(12, 5, "SSD"));
    let titles: Vec<&str> = steps.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(steps[0].severity, Severity::Bad);
    assert!(titles[0].ends_with("failed twice (0x800F0922)"), "{titles:?}");
    assert!(steps[0].detail.contains("VPN"));
    assert!(titles.contains(&"C: has 12.0 GB free"), "{titles:?}");
    assert!(titles.contains(&"If updates keep failing"), "{titles:?}");

    let none = updates(&[], &health(200, 5, "SSD"));
    assert_eq!(none.len(), 1);
    assert_eq!(none[0].title, "No failed updates in the last 30 days");
}

#[test]
fn error_codes_map_to_fixes() {
    assert_eq!(update_error(0x8007_0070).1, Some(Go::Storage));
    assert_eq!(update_error(0x800F_081F).1, Some(Go::Repair));
    assert_eq!(update_error(0x8024_0034).1, Some(Go::Maintenance));
    assert!(update_error(0x8024_2016).0.contains("restart"));
    assert!(update_error(0xC190_0101).0.contains("driver"));
    assert!(update_error(0x1234).0.contains("didn't say"));
}
