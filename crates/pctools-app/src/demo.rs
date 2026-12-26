//! Sample data for screenshots on machines that are not Windows. Debug
//! builds only, behind `PCTOOLS_DEMO=1`, and the window says so.

use anyhow::Result;
use chrono::Local;

use pctools_core::model::*;
use pctools_core::probe::SystemProbe;

pub struct DemoProbe;

/// Drawing pictures for the documentation: they say "sample data" beside
/// the version instead of under a banner.
pub fn for_pictures() -> bool {
    enabled() && std::env::var_os("PCTOOLS_SHOTS").is_some()
}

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
                serial_number: "WD-DEMO-0001".into(),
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
        // The blue screens and power loss of the last seven days that the
        // Diagnose page's crash history shows (see crashes()).
        let event = |provider: &str, event_id, hours, message: &str| EventRecord {
            provider: provider.into(),
            event_id,
            time: Some(Local::now() - chrono::Duration::hours(hours)),
            message: message.into(),
            data: Vec::new(),
        };
        let bugcheck = "The computer has rebooted from a bugcheck.";
        Ok(EventSummary::summarize(
            days,
            vec![
                event("BugCheck", 1001, 20, bugcheck),
                event("BugCheck", 1001, 75, bugcheck),
                event(
                    "Microsoft-Windows-Kernel-Power",
                    41,
                    120,
                    "The system has rebooted without cleanly shutting down first.",
                ),
            ],
        ))
    }
    fn battery(&self) -> Result<Vec<BatteryInfo>> {
        // The battery the Sleep and battery tab shows (see sleep()).
        Ok(vec![BatteryInfo::new("LGC 5B10W51867", Some(57_000), Some(44_100))])
    }
    fn startup_items(&self) -> Result<Vec<StartupItem>> {
        let item = |name: &str, enabled: bool, cmd: &str| StartupItem {
            name: name.into(),
            source: StartupSource::Registry,
            scope: "CurrentUser".into(),
            enabled,
            command: cmd.into(),
            location: "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run".into(),
            toggle: Some(pctools_core::model::StartupToggle {
                hive: pctools_core::tweaks::Hive::User,
                key: format!("{}\\Run", pctools_core::model::STARTUP_APPROVED),
                name: name.into(),
            }),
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
    fn pc_checks(&self) -> Result<pctools_core::checks::PcChecks> {
        use pctools_core::checks::*;
        let today = Local::now().date_naive();
        let device = |name: &str, class: &str, code| devices::ProblemDevice {
            name: name.into(),
            class: class.into(),
            code,
            device_id: String::new(),
        };
        Ok(PcChecks {
            support: Ok(support::Support::new(
                support::WindowsVersion {
                    product: "Windows 11".into(),
                    display_version: "25H2".into(),
                    edition_id: "Professional".into(),
                    build: 26200,
                    last_win10_update: None,
                },
                today,
            )),
            secure_boot: Ok(secureboot::SecureBootCerts::new(
                Some(true),
                secureboot::Servicing {
                    status: Some("NotStarted".into()),
                    error: None,
                    capable: Some(0),
                },
                None,
            )),
            activation: Ok(Activation {
                name: "Windows(R), Professional edition".into(),
                description: "Windows(R) Operating System, OEM_DM channel".into(),
                status: 1,
                grace_minutes: 0,
            }),
            devices: Ok(devices::worth_showing(vec![
                device("Intel(R) Wireless Bluetooth(R)", "Bluetooth", 43),
                device("Microsoft Wi-Fi Direct Virtual Adapter", "Net", 22),
            ])),
            memory: Ok(Memory {
                total: 32 << 30,
                available: 19 << 30,
                commit_used: 17 << 30,
                commit_limit: 37 << 30,
                last_test: Some(MemoryTest {
                    when: Local::now().checked_sub_signed(chrono::Duration::days(41)),
                    errors: false,
                }),
                corrected: 0,
                last_corrected: None,
            }),
            exclusions: Ok(defender::Exclusions {
                paths: vec!["D:\\SteamLibrary".into()],
                ..Default::default()
            }),
            backup: Ok(backup::Backup {
                system_restore: Some(true),
                restore_points: Some(3),
                newest_point: Local::now().checked_sub_signed(chrono::Duration::days(4)),
                file_history: false,
                synced: vec![("Desktop".into(), true), ("Documents".into(), true), ("Pictures".into(), false)],
                recovery_keys: vec![],
            }),
            firmware: Ok(firmware::FirmwareAge::new(
                firmware::Raw {
                    version: "F38".into(),
                    date: "03/12/2024".into(),
                    system: ("Gigabyte Technology Co., Ltd.".into(), "X570 GAMING X".into()),
                    ..Default::default()
                },
                Local::now().date_naive(),
            )),
            win11: None,
        })
    }
}

/// Canned network results, shaped like a home Wi-Fi with a busy channel
/// and a cable modem with bufferbloat.
/// Two months of samples matching the demo drives: C: filling about 3 GB
/// a day with one cleanup, D: steady, the NVMe drive slowly wearing.
/// Drive details: C: on the demo NVMe SSD, D: on a hard disk.
pub fn volume(drive: &str) -> pctools_core::drives::VolumeDetails {
    std::thread::sleep(std::time::Duration::from_millis(300));
    let ssd = drive.eq_ignore_ascii_case("C:");
    pctools_core::drives::VolumeDetails {
        drive: drive.to_string(),
        label: if ssd { "Windows" } else { "Games" }.into(),
        file_system: "NTFS".into(),
        kind: "Fixed".into(),
        cluster_bytes: Some(4096),
        volume_serial: Some(if ssd { "6C1E-9A02" } else { "B4D3-1170" }.into()),
        seek_penalty: Some(!ssd),
        trim_enabled: ssd.then_some(true),
        model: Some(if ssd { "WD_BLACK SN850X 2000GB" } else { "ST1000DM010-2EP102" }.into()),
        device_serial: Some(if ssd { "WD-DEMO-0001" } else { "Z9A-DEMO-0002" }.into()),
        bus: Some(if ssd { "NVMe" } else { "SATA" }.into()),
        disk_number: Some(if ssd { 0 } else { 1 }),
        partition_number: Some(if ssd { 3 } else { 1 }),
        holds_windows: ssd,
        page_file: ssd.then_some(18 << 30),
        hibernation_file: ssd.then_some(13 << 30),
        last_optimised: Some(pctools_core::drives::Optimised {
            time: Local::now().checked_sub_signed(chrono::Duration::days(if ssd { 3 } else { 24 })),
            what: if ssd { "retrim" } else { "defragmentation" }.into(),
        }),
        ..Default::default()
    }
}

/// What the optimiser prints on a run, a little faster.
pub fn optimise(details: &pctools_core::drives::VolumeDetails, steps: &pctools_core::steps::Steps) -> pctools_core::action::ActionResult {
    use pctools_core::steps::Outcome;
    let ssd = details.media() == pctools_core::drives::Media::Ssd;
    steps.begin(format!("{} {}", if ssd { "TRIM" } else { "Defragment" }, details.drive));
    steps.line(&format!(
        "Invoking {} on {} ({})...",
        if ssd { "retrim" } else { "defragmentation" },
        details.label,
        details.drive
    ));
    for p in 0..=20 {
        steps.progress(
            Some(p as f32 / 20.0),
            format!("{}: {}% complete...", if ssd { "Retrim" } else { "Defragmentation" }, p * 5),
        );
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
    steps.line("The operation completed successfully.");
    let done = format!(
        "{} {}.",
        details.drive,
        if ssd {
            "TRIMmed: the SSD knows which blocks are free"
        } else {
            "defragmented"
        }
    );
    steps.finish(Outcome::Done, done.clone());
    pctools_core::action::ActionResult::simple(
        "optimise-drive",
        pctools_core::action::Mode::Apply,
        pctools_core::action::Status::Success,
        done,
    )
}

pub fn disk_history() -> Vec<pctools_core::diskhistory::Sample> {
    use pctools_core::diskhistory::{DiskSample, Sample, VolumeSample};
    let now = chrono::Local::now();
    (0..=60)
        .rev()
        .map(|d: i64| {
            let day = 60 - d;
            let mut c = 1_688e9 - d as f64 * 3.1e9 + ((day * 7) % 5) as f64 * 1.5e9;
            if day < 25 {
                c += 30e9;
            }
            Sample {
                time: now - chrono::Duration::days(d) - chrono::Duration::hours(2),
                volumes: vec![
                    VolumeSample {
                        drive: "C:".into(),
                        size: 2_000_000_000_000,
                        used: c as u64,
                    },
                    VolumeSample {
                        drive: "D:".into(),
                        size: 1_000_000_000_000,
                        used: 939_000_000_000 + (day % 3) as u64 * 400_000_000,
                    },
                ],
                disks: vec![DiskSample {
                    serial: "WD-DEMO-0001".into(),
                    name: "WD_BLACK SN850X 2000GB".into(),
                    wear: Some(1 + day as u32 / 30),
                    temperature_c: Some(41),
                }],
            }
        })
        .collect()
}

pub fn winspace(is_admin: bool) -> pctools_core::winspace::WindowsSpace {
    use pctools_core::winspace::{Item, Kind, WindowsSpace};
    const GB: u64 = 1 << 30;
    use pctools_core::winspace::Previous;
    let item =
        |kind, bytes: Option<f64>, note: Option<&str>| Item::new(kind, bytes.map(|b| (b * GB as f64) as u64), note.map(str::to_string));
    let mut s = WindowsSpace {
        items: vec![
            item(Kind::PageFile, Some(12.0), None),
            item(Kind::Hibernation, Some(12.7), None),
            item(Kind::RestorePoints, Some(9.4), Some("Limit: 23.3 GB.")),
            item(Kind::ReservedStorage, Some(7.1), None),
            Item {
                previous: Some(Previous::TooYoung { days: 4 }),
                ..item(
                    Kind::OldWindows,
                    Some(21.3),
                    Some(
                        "Windows.old is 4 days old, so going back is still possible. It can be removed from day 10, and Windows usually removes it itself.",
                    ),
                )
            },
            item(Kind::UpdateDownloads, Some(3.2), None),
            item(Kind::DeliveryOptimization, Some(1.8), None),
            item(Kind::CrashDumps, Some(0.9), None),
            item(Kind::UpgradeLeftovers, Some(0.0), None),
            item(Kind::SwapFile, Some(0.25), None),
            // Worded as the real reader words it, with and without admin.
            item(
                Kind::ComponentStore,
                None,
                Some(if is_admin {
                    "Measure it to see; DISM takes a minute or two."
                } else {
                    "Needs administrator rights to measure."
                }),
            ),
        ],
    };
    s.sort();
    s
}

pub fn component_store() -> pctools_core::winspace::Item {
    pctools_core::winspace::Item::new(
        pctools_core::winspace::Kind::ComponentStore,
        Some(8_960_000_000),
        Some("5.9 GB is shared with Windows itself, 2.4 GB is backups and features you don't use, 410 MB is cache. Windows recommends a cleanup: 3 old packages.".into()),
    )
}

pub mod net {
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use pctools_core::net::dns::BenchRow;
    use pctools_core::net::speed::{BloatGrade, Phase, SpeedProgress, SpeedResult};
    use pctools_core::net::stats::{PingStats, locate_loss};
    use pctools_core::net::verdict::{ConnectivityInputs, WebProbe, verdict};
    use pctools_core::net::wifi::{WifiConnection, WifiNetwork, WifiStatus};
    use pctools_core::net::{Adapter, AdapterKind, Check, Diagnosis, Hop, Layer, MtuResult};

    const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 0, 1);

    fn adapter() -> Adapter {
        Adapter {
            name: "Wi-Fi".into(),
            description: "Intel(R) Wi-Fi 6 AX200 160MHz".into(),
            id: "{4F1C2A10-0000-0000-0000-000000000000}".into(),
            index: 14,
            kind: AdapterKind::WiFi,
            up: true,
            mac: "A4-C3-F0-12-34-56".into(),
            ipv4: vec![Ipv4Addr::new(192, 168, 0, 23)],
            ipv6: vec![],
            gateways: vec![IpAddr::V4(ROUTER)],
            dns_servers: vec![IpAddr::V4(ROUTER)],
            dhcp: true,
            link_speed_bps: 573_500_000,
            mtu: 1500,
        }
    }

    pub fn diagnosis() -> Diagnosis {
        std::thread::sleep(Duration::from_millis(900));
        let inputs = ConnectivityInputs {
            adapter_up: true,
            apipa: false,
            has_gateway: true,
            gateway_ping: Some(true),
            internet_ping: true,
            internet_tcp: true,
            system_dns: true,
            public_dns: true,
            ncsi_dns_correct: Some(true),
            web: WebProbe::Ok { ms: 41.0 },
        };
        let check = |layer, label: &str, detail: &str, ms: Option<f64>| Check {
            layer,
            label: label.into(),
            ok: true,
            detail: detail.into(),
            ms,
        };
        Diagnosis {
            verdict: verdict(&inputs),
            adapter: Some(adapter()),
            adapters: vec![adapter()],
            checks: vec![
                check(Layer::Adapter, "Network adapter", "Wi-Fi, 192.168.0.23", None),
                check(Layer::Router, "Router", "192.168.0.1 answered in 3 ms", Some(3.2)),
                check(Layer::Internet, "Internet (ping)", "1.1.1.1 answered in 14 ms", Some(14.1)),
                check(
                    Layer::Internet,
                    "Internet (TCP 443)",
                    "Connected to 1.1.1.1:443 in 15 ms",
                    Some(15.0),
                ),
                check(Layer::Dns, "Your DNS", "www.microsoft.com: 23.53.122.18", Some(22.0)),
                check(Layer::Dns, "Public DNS (1.1.1.1)", "104.18.12.41 in 13 ms", Some(13.0)),
                check(Layer::Dns, "Windows DNS check", "dns.msftncsi.com: 131.107.255.255", None),
                check(
                    Layer::SignIn,
                    "Windows web check",
                    "Microsoft Connect Test received in 41 ms",
                    Some(41.0),
                ),
            ],
            duration_ms: 1840,
        }
    }

    pub fn wifi() -> Option<WifiStatus> {
        let mut networks = vec![
            WifiNetwork::new("Vodafone-7F2A".into(), "a4:91:b1:00:00:01".into(), -58, 2437, true),
            WifiNetwork::new("Vodafone-7F2A".into(), "a4:91:b1:00:00:02".into(), -64, 5180, true),
        ];
        for (i, (rssi, mhz)) in [
            (-52, 2437),
            (-61, 2437),
            (-66, 2442),
            (-70, 2412),
            (-79, 2462),
            (-74, 5200),
            (-83, 5745),
        ]
        .into_iter()
        .enumerate()
        {
            networks.push(WifiNetwork::new(
                format!("Neighbour {}", i + 1),
                format!("b8:27:eb:00:00:{i:02x}"),
                rssi,
                mhz,
                true,
            ));
        }
        Some(WifiStatus {
            interface: "Intel(R) Wi-Fi 6 AX200 160MHz".into(),
            guid: "{5B1E7C2A-90D4-4F1B-8E36-2C7A9D4E11F0}".into(),
            connection: Some(WifiConnection {
                ssid: "Vodafone-7F2A".into(),
                bssid: "a4:91:b1:00:00:01".into(),
                rssi_dbm: -58,
                channel: Some(6),
                band: Some(pctools_core::net::wifi::Band::Ghz2_4),
                rx_mbps: 144,
                tx_mbps: 130,
                standard: "Wi-Fi 4 (802.11n)".into(),
                security: "WPA2-Personal".into(),
            }),
            networks,
            location_blocked: false,
        })
    }

    pub fn quality() -> (Option<PingStats>, PingStats, String) {
        std::thread::sleep(Duration::from_millis(1500));
        let router: Vec<_> = (0..30).map(|i| Some(2.0 + (i % 7) as f64 * 1.6)).collect();
        let internet: Vec<_> = (0..30)
            .map(|i| if i % 13 == 5 { None } else { Some(14.0 + (i % 5) as f64 * 2.5) })
            .collect();
        let (r, n) = (PingStats::from_samples(&router), PingStats::from_samples(&internet));
        let text = locate_loss(&r, &n).text;
        (Some(r), n, text)
    }

    pub fn dns_bench() -> Vec<BenchRow> {
        std::thread::sleep(Duration::from_millis(1200));
        let row = |ip: [u8; 4], name: &str, yours: bool, median: f64, cached: f64, hijacks: bool| BenchRow {
            server: IpAddr::from(ip),
            name: name.into(),
            yours,
            median_ms: Some(median),
            cached_ms: Some(cached),
            failures: 0,
            queries: 10,
            hijacks_typos: Some(hijacks),
        };
        vec![
            row([1, 1, 1, 1], "Cloudflare", false, 11.8, 9.6, false),
            row([9, 9, 9, 9], "Quad9", false, 14.2, 12.1, false),
            row([8, 8, 8, 8], "Google", false, 17.5, 15.0, false),
            row([94, 140, 14, 14], "AdGuard", false, 21.3, 19.4, false),
            row([192, 168, 0, 1], "Your router", true, 38.4, 4.1, true),
            row([208, 67, 222, 222], "OpenDNS", false, 41.0, 22.8, false),
        ]
    }

    pub fn trace() -> Vec<Hop> {
        std::thread::sleep(Duration::from_millis(700));
        let hop = |ttl, a: [u8; 4], name: Option<&str>, ms| Hop {
            ttl,
            address: Some(Ipv4Addr::from(a)),
            name: name.map(Into::into),
            rtt_ms: Some(ms),
            reached: false,
        };
        let mut hops = vec![
            hop(1, [192, 168, 0, 1], Some("router.home"), 2.8),
            hop(2, [10, 52, 0, 1], None, 9.4),
            Hop {
                ttl: 3,
                address: None,
                name: None,
                rtt_ms: None,
                reached: false,
            },
            hop(4, [80, 110, 32, 17], Some("at-vie01a-ra1-ae-12.aorta.net"), 12.6),
            hop(5, [172, 71, 156, 3], None, 13.1),
            hop(6, [1, 1, 1, 1], Some("one.one.one.one"), 13.4),
        ];
        hops[5].reached = true;
        hops
    }

    pub fn mtu() -> MtuResult {
        MtuResult {
            target: Ipv4Addr::new(1, 1, 1, 1),
            mtu: Some(1492),
            detail: "1492 bytes: typical of PPPoE (DSL or fibre with a login). Normal.".into(),
        }
    }

    pub fn dns_preview() -> pctools_core::action::ActionResult {
        use pctools_core::action::{ActionResult, Change, Mode, Status};
        let mut r = ActionResult::simple(
            "dns-cloudflare",
            Mode::Preview,
            Status::Success,
            "Would switch Wi-Fi to 1.1.1.1, 1.0.0.1 (IPv6: automatic).",
        );
        r.changes.push(Change {
            target: "Wi-Fi".into(),
            what: "DNS from automatic (from the router) to 1.1.1.1, 1.0.0.1 (IPv6: automatic)".into(),
            bytes: None,
        });
        r
    }

    /// Plays a believable test into `progress` over about three seconds.
    pub fn speed(progress: &SpeedProgress) -> SpeedResult {
        let mut t = 0.0;
        progress.set_phase(Phase::Idle);
        for i in 0..4 {
            std::thread::sleep(Duration::from_millis(80));
            t += 0.5;
            progress
                .latency
                .lock()
                .unwrap()
                .push((t, Some(12.5 + (i % 2) as f64 * 1.4), Phase::Idle));
        }
        for (phase, top, ping) in [(Phase::Download, 312.0, 64.0), (Phase::Upload, 48.0, 140.0)] {
            progress.set_phase(phase);
            for i in 1..=12 {
                if progress.cancel.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(120));
                let x = i as f64 * 0.5;
                let ramp = 1.0 - (-x / 1.2f64).exp();
                progress
                    .throughput
                    .lock()
                    .unwrap()
                    .push((t + 0.5, top * ramp + (i % 3) as f64 * top * 0.02, phase));
                t += 0.5;
                progress
                    .latency
                    .lock()
                    .unwrap()
                    .push((t, Some(13.0 + ping * ramp + (i % 4) as f64 * 6.0), phase));
            }
        }
        progress.set_phase(Phase::Done);
        SpeedResult {
            download_mbps: 308.4,
            upload_mbps: 47.1,
            idle_ms: Some(13.2),
            download_loaded_ms: Some(74.0),
            upload_loaded_ms: Some(151.0),
            added_ms: Some(137.8),
            grade: Some(BloatGrade::C),
            bytes_used: 431_000_000,
            notes: vec![],
            cancelled: false,
        }
    }
}

/// Three PCs a technician has checked, one of them twice.
pub fn technician() -> pctools_core::technician::Comparison {
    use pctools_core::technician::{Comparison, Visit, from_visits};
    let gb = 1024_u64.pow(3);
    let visit = |computer: &str, days: i64, score: u8, free: u64, findings: &[(&str, &str, &str)]| {
        let findings: Vec<_> = findings
            .iter()
            .map(|(s, a, m)| format!(r#"{{"severity":"{s}","area":"{a}","message":"{m}"}}"#))
            .collect();
        let report = format!(
            r#"{{"computer_name":"{computer}","score":{score},"generated":"{}",
            "system":{{"operating_system":"Windows 11 Home","display_version":"25H2","memory_bytes":{}}},
            "disk_space":[{{"drive":"C:","free":{},"size":{}}}],"findings":[{}]}}"#,
            (chrono::Local::now() - chrono::Duration::days(days)).to_rfc3339(),
            16 * gb,
            free * gb,
            476 * gb,
            findings.join(",")
        );
        Visit::parse(std::path::Path::new("demo.json"), &report).expect("a demo report")
    };
    let full = ("Critical", "Storage", "C: is almost full");
    let start = ("Warning", "Startup", "14 programs start with Windows");
    let restart = ("Warning", "Windows", "A restart is pending");
    Comparison {
        pcs: from_visits(vec![
            visit("RECEPTION", 1, 58, 9, &[full, start]),
            visit("OFFICE-2", 9, 64, 21, &[full, start, restart]),
            visit("OFFICE-2", 0, 91, 188, &[]),
            visit("WORKSHOP", 0, 79, 140, &[restart]),
        ]),
        skipped: Vec::new(),
    }
}

/// A registry in memory for the Tweaks page, seeded so the page shows a mix
/// of on, off and half-applied tweaks.
pub mod reg {
    use std::collections::BTreeMap;
    use std::sync::{Mutex, OnceLock};

    use pctools_core::tweaks::{Hive, Registry, Value};

    type Map = BTreeMap<(Hive, String, String), Value>;

    pub struct DemoRegistry(OnceLock<Mutex<Map>>);

    pub static DEMO: DemoRegistry = DemoRegistry(OnceLock::new());

    fn k(s: &str) -> String {
        s.to_lowercase()
    }

    impl DemoRegistry {
        fn map(&self) -> &Mutex<Map> {
            self.0.get_or_init(|| {
                let adv = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
                let mut m = Map::new();
                m.insert((Hive::User, k(adv), k("HideFileExt")), Value::Dword(0));
                m.insert((Hive::User, k(adv), k("TaskbarAl")), Value::Dword(0));
                m.insert(
                    (
                        Hive::User,
                        k(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                        k("AppsUseLightTheme"),
                    ),
                    Value::Dword(0),
                );
                m.insert(
                    (
                        Hive::User,
                        k(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                        k("SystemUsesLightTheme"),
                    ),
                    Value::Dword(0),
                );
                m.insert(
                    (
                        Hive::Machine,
                        k(r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI"),
                        k("DisableAIDataAnalysis"),
                    ),
                    Value::Dword(1),
                );
                m.insert(
                    (Hive::Machine, k(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), k("EditionID")),
                    Value::Str("Professional".into()),
                );
                m.insert(
                    (Hive::Machine, k(r"SOFTWARE\Classes\Applications\notepad.exe"), k("NoOpenWith")),
                    Value::Str(String::new()),
                );
                Mutex::new(m)
            })
        }
    }

    impl Registry for DemoRegistry {
        fn get(&self, hive: Hive, key: &str, name: &str) -> Result<Option<Value>, String> {
            Ok(self.map().lock().unwrap().get(&(hive, k(key), k(name))).cloned())
        }
        fn key_exists(&self, hive: Hive, key: &str) -> bool {
            let key = k(key);
            self.map()
                .lock()
                .unwrap()
                .keys()
                .any(|(h, x, _)| *h == hive && (*x == key || x.starts_with(&format!("{key}\\"))))
        }
        // Keys exist here only through their values, so none is ever empty.
        fn key_is_empty(&self, _: Hive, _: &str) -> bool {
            false
        }
        fn set(&self, hive: Hive, key: &str, name: &str, value: &Value) -> Result<(), String> {
            self.map().lock().unwrap().insert((hive, k(key), k(name)), value.clone());
            Ok(())
        }
        fn delete_value(&self, hive: Hive, key: &str, name: &str) -> Result<(), String> {
            self.map().lock().unwrap().remove(&(hive, k(key), k(name)));
            Ok(())
        }
        fn delete_key(&self, hive: Hive, key: &str) -> Result<(), String> {
            let key = k(key);
            self.map()
                .lock()
                .unwrap()
                .retain(|(h, x, _), _| !(*h == hive && (*x == key || x.starts_with(&format!("{key}\\")))));
            Ok(())
        }
    }

    /// Service states for the Services tab.
    pub fn service(name: &str) -> Option<(pctools_core::services::StartType, bool)> {
        use pctools_core::services::StartType::*;
        match name {
            "DiagTrack" | "SysMain" | "WSearch" | "Spooler" => Some((Automatic, true)),
            "WerSvc" | "MapsBroker" | "lfsvc" | "XblAuthManager" | "XblGameSave" | "XboxNetApiSvc" | "XboxGipSvc" | "WpcMonSvc"
            | "wisvc" | "RetailDemo" => Some((Manual, false)),
            _ => None,
        }
    }
}

/// Repairs that pretend: real titles and previews, a moving progress bar and
/// believable results, and nothing touched.
pub mod repair {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use chrono::{Local, TimeZone};
    use pctools_core::action::{Action, ActionContext, ActionResult, Mode, Risk, Status};
    use pctools_core::model::RestorePoint;

    pub fn points() -> Result<Vec<RestorePoint>, String> {
        let at = |d, h| Local.with_ymd_and_hms(2026, 12, d, h, 12, 0).single();
        Ok(vec![
            RestorePoint {
                sequence: 41,
                description: "Windows Update".into(),
                created: at(2, 3),
            },
            RestorePoint {
                sequence: 42,
                description: "Installed NVIDIA Graphics Driver".into(),
                created: at(6, 19),
            },
        ])
    }

    struct Fake(Box<dyn Action>);

    pub fn registry() -> Vec<Box<dyn Action>> {
        pctools_win::repair::registry()
            .into_iter()
            .map(|a| Box::new(Fake(a)) as Box<dyn Action>)
            .collect()
    }

    impl Action for Fake {
        fn id(&self) -> &'static str {
            self.0.id()
        }
        fn title(&self) -> &'static str {
            self.0.title()
        }
        fn description(&self) -> &'static str {
            self.0.description()
        }
        fn needs_admin(&self) -> bool {
            false
        }
        fn risk(&self) -> Risk {
            self.0.risk()
        }
        fn execute(&self, mode: Mode, ctx: &ActionContext) -> ActionResult {
            let mut r = self.0.execute(Mode::Preview, ctx);
            if mode == Mode::Preview {
                return r;
            }
            r.mode = Mode::Apply;
            ctx.progress.set_step(self.title());
            for p in 0..=100u32 {
                if ctx.cancelled() && self.risk() == Risk::Low {
                    break;
                }
                ctx.progress.permille.store(p * 10, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(120));
            }
            let point = if self.id() == "system-image-repair" {
                " Restore point 43 was made first."
            } else {
                ""
            };
            (r.status, r.detail, r.restart_required) = match self.id() {
                "system-files-repair" => (Status::Success, "2 files repaired. Restart Windows to finish.".into(), true),
                "disk-check" => (Status::Success, "C: is healthy.".into(), false),
                "restore-point" => (Status::Success, "Restore point 43 created.".into(), false),
                _ => (
                    Status::Success,
                    "The Windows image is repaired or was already healthy.".into(),
                    false,
                ),
            };
            r.detail.push_str(point);
            r.changes.clear();
            r
        }
    }
}

pub fn schedules() -> Vec<pctools_core::profiles::ScheduledTask> {
    use pctools_core::profiles::ScheduledTask;
    vec![
        ScheduledTask {
            profile: "Quick".into(),
            next_run: "13/12/2026 10:00".into(),
            last_run: "06/12/2026 10:00".into(),
            last_result: Some(0),
            command: String::new(),
        },
        ScheduledTask {
            profile: "Health".into(),
            next_run: "01/01/2027 09:00".into(),
            last_run: "01/12/2026 09:00".into(),
            last_result: Some(1),
            command: String::new(),
        },
    ]
}

/// Made-up programs for the Uninstall tab.
pub mod uninstall {
    use chrono::NaiveDate;
    use pctools_core::action::{ActionResult, Mode, Status};
    use pctools_core::uninstall::facts::Facts;
    use pctools_core::uninstall::leftovers::{Evidence, Kind, Leftover};
    use pctools_core::uninstall::quarantine::{Entry, Item, Session, State};
    use pctools_core::uninstall::{Installer, Program, Source};

    pub fn programs() -> Vec<Program> {
        let make = |name: &str, version: &str, publisher: &str, mib: u32, days: i64, installer: Installer| Program {
            name: name.into(),
            version: Some(version.into()),
            publisher: Some(publisher.into()),
            source: Source::Machine64,
            key: name.into(),
            install_location: Some(format!(r"C:\Program Files\{name}")),
            uninstall_string: Some(format!("\"C:\\Program Files\\{name}\\uninstall.exe\"")),
            quiet_uninstall_string: None,
            icon: None,
            estimated_size_kib: Some(mib * 1024),
            installed: Some(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap_or_default() - chrono::Duration::days(days)),
            installer,
            hidden: false,
            no_remove: false,
            broken: false,
        };
        let mut notes = make("Notes", "3.2.0.0", "Example Apps", 48, 90, Installer::Msix);
        notes.source = Source::Store;
        let mut gone = make("Old Printer Suite", "2.1", "Printer Maker", 0, 1400, Installer::Unknown);
        gone.broken = true;
        let mut other = make("School Planner", "1.8", "Example Apps", 120, 300, Installer::Unknown);
        other.source = Source::User {
            sid: "S-1-5-21-1".into(),
            name: "Anna".into(),
            current: false,
        };
        vec![
            make("Drawing Studio", "12.4", "Pixel Works", 2900, 420, Installer::Inno),
            make("Game Launcher", "9.0.3", "Play House", 640, 35, Installer::Unknown),
            notes,
            gone,
            make("Photo Viewer", "6.1", "Pixel Works", 85, 700, Installer::Msi("{0}".into())),
            other,
        ]
    }

    pub fn facts(n: usize) -> Vec<Facts> {
        let now = chrono::Local::now().timestamp();
        (0..n)
            .map(|i| Facts {
                last_opened: [Some(210), Some(1), Some(12)].get(i).copied().flatten().map(|d| now - d * 86_400),
                launches: 14,
                running: if i == 1 { vec!["launcher.exe".into()] } else { Vec::new() },
            })
            .collect()
    }

    pub fn removed(q: &Program) -> Vec<(Program, ActionResult, Vec<Leftover>)> {
        let name = &q.name;
        let left = |path: String, kind, evidence, reason: &str, mib: u64, moves: bool| Leftover {
            item: moves.then(|| Item::Path { path: path.clone() }),
            path,
            kind,
            evidence,
            reason: reason.into(),
            bytes: mib << 20,
            has_documents: false,
        };
        let r = ActionResult::simple(&q.key, Mode::Apply, Status::Success, format!("{name} is uninstalled."));
        let found = vec![
            left(
                format!(r"C:\Program Files\{name}"),
                Kind::Folder,
                Evidence::Certain,
                "The install folder this app registered",
                312,
                true,
            ),
            left(
                format!(r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run → {name}"),
                Kind::RegistryValue,
                Evidence::Certain,
                "Starts with Windows and points into the app's folder",
                0,
                true,
            ),
            left(
                format!("Firewall rule: {name} (incoming)"),
                Kind::RegistryValue,
                Evidence::Certain,
                "Firewall rule for a program in the app's folder",
                0,
                false,
            ),
            left(
                format!(r"C:\Users\demo\AppData\Local\{name}"),
                Kind::Folder,
                Evidence::Likely,
                "Folder named after the app in AppData\\Local",
                1240,
                true,
            ),
        ];
        vec![(q.clone(), r, found)]
    }

    pub fn sessions() -> Vec<Session> {
        let entry = |label: &str| Entry {
            item: Item::Path { path: label.into() },
            label: label.into(),
            stored: String::new(),
            state: State::Moved,
        };
        vec![Session {
            dir: "20261218-191204".into(),
            app: "Video Trimmer".into(),
            entries: vec![entry("a"), entry("b"), entry("c")],
        }]
    }
}

/// Updates and apps for screenshots; installing and removing pretend.
/// Older parts of Windows on the sample PC. What is brought back stays so
/// until the window closes.
pub mod classic {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::sync::Mutex;

    use pctools_core::action::{ActionResult, Change, Mode, Status};
    use pctools_core::classic::{Entry, How, ITEMS, Item, State};
    use pctools_core::steps::Steps;
    use pctools_core::tweaks::{self, Backups};

    static BROUGHT: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

    pub fn list() -> Vec<Entry> {
        let brought = BROUGHT.lock().unwrap_or_else(|e| e.into_inner()).clone();
        ITEMS
            .iter()
            .map(|item| {
                let back = brought.contains(item.id);
                let state = match item.how {
                    How::Tweak { id, .. } => pctools_win::classic::tweak_state(id, "", &super::reg::DEMO),
                    How::Store(_) => State::Store,
                    How::Gone(_) => State::Gone,
                    _ if back => State::Here,
                    _ => match item.id {
                        "media-player" | "powershell-ise" | "steps-recorder" => State::Here,
                        "fax-scan" => State::Unavailable(pctools_core::classic::NOT_OFFERED.into()),
                        _ => State::Off,
                    },
                };
                Entry {
                    id: item.id,
                    title: item.title,
                    what: item.what,
                    group: item.group,
                    can_undo: state == State::Here && (back || matches!(item.how, How::Tweak { .. })),
                    open: (state == State::Here && !item.open.is_empty() || back && matches!(item.how, How::Copy(_) | How::Download(_)))
                        .then(|| item.open.into()),
                    state,
                }
            })
            .collect()
    }

    pub fn change(item: &'static Item, back: bool, source: Option<&Path>, mode: Mode, steps: &Steps) -> ActionResult {
        if let How::Tweak { id, .. } = item.how {
            let t = tweaks::catalogue::find(id).expect("in the catalogue");
            return tweaks::set(&super::reg::DEMO, t, back, mode, true, &mut Backups::default());
        }
        let mut r = ActionResult::simple(item.id, mode, Status::Success, "");
        let from = source.map_or(r"C:\Windows.old".into(), |p| p.display().to_string());
        let what = match (item.how, back) {
            (How::Copy(_), true) => format!("copy it from {from}, with a shortcut in the Start menu"),
            (How::Download(d), true) => format!("download {} into your user folder, with a shortcut in the Start menu", d.url),
            (_, true) => "add it with Windows' own optional features; downloaded from Windows Update if this PC lacks it".into(),
            (How::Copy(_) | How::Download(_), false) => "delete the copy and its shortcut".into(),
            (_, false) => "remove it with Windows' own optional features".into(),
        };
        r.changes.push(Change {
            target: item.title.into(),
            what,
            bytes: None,
        });
        if mode == Mode::Preview {
            r.detail = format!("Would {} {}.", if back { "bring back" } else { "take away" }, item.title);
            return r;
        }
        steps.begin(format!("{} {}", if back { "Add" } else { "Take away" }, item.title));
        for p in 0..=20 {
            steps.progress(Some(p as f32 / 20.0), format!("{}%", p * 5));
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
        let mut set = BROUGHT.lock().unwrap_or_else(|e| e.into_inner());
        if back {
            set.insert(item.id);
        } else {
            set.remove(item.id);
        }
        r.detail = format!(
            "{} is {} (demo: nothing changed).",
            item.title,
            if back { "back" } else { "gone again" }
        );
        steps.finish(r.status.into(), r.detail.clone());
        r
    }
}

pub mod software {
    use pctools_core::action::{ActionResult, Mode, Status};
    use pctools_core::software::apps::{InstalledApp, REMOVABLE};
    use pctools_core::software::updates::{HistoryEntry, UpdateStatus, WinUpdate};
    use pctools_core::software::winget::AppUpgrade;
    use pctools_core::steps::Steps;

    pub fn status() -> UpdateStatus {
        let ago = |days: i64| chrono::Local::now().checked_sub_signed(chrono::Duration::days(days));
        let u = |id: &str, title: &str, kb: &str, size: u64, severity: &str, driver: bool, optional: bool| WinUpdate {
            id: id.into(),
            title: title.into(),
            kb: if kb.is_empty() { vec![] } else { vec![kb.into()] },
            size,
            severity: severity.into(),
            driver,
            optional,
            may_restart: !driver && !kb.contains("2267602"),
            description: if driver {
                "Realtek Semiconductor Corp. Extension software update".into()
            } else if kb.contains("2267602") {
                "Install this update to revise the files that are used to detect viruses, spyware, and other potentially unwanted software. Once you have installed this item, it cannot be removed.".into()
            } else {
                "Install this update to resolve issues in Windows. For a complete listing of the issues that are included in this update, see the associated Microsoft Knowledge Base article for more information. After you install this item, you may have to restart your computer.".into()
            },
            support_url: None,
            released: ago(if driver { 40 } else { 2 }).map(|t| t.date_naive()),
            categories: if driver {
                vec!["Drivers".into()]
            } else if kb.contains("2267602") {
                vec!["Definition Updates".into(), "Microsoft Defender Antivirus".into()]
            } else {
                vec!["Security Updates".into(), "Windows 11".into()]
            },
            downloaded: kb.contains("2267602"),
        };
        let h = |days: i64, title: &str, result: i32, hresult: u32, by: &str| HistoryEntry {
            date: ago(days),
            update_id: String::new(),
            title: title.into(),
            uninstall: false,
            result,
            hresult: hresult as i32,
            by: by.into(),
        };
        UpdateStatus {
            pending: vec![
                u(
                    "1",
                    "2026-12 Cumulative Update for Windows 11 Version 24H2 for x64-based Systems (KB5071234)",
                    "KB5071234",
                    812 << 20,
                    "Important",
                    false,
                    false,
                ),
                u(
                    "2",
                    "2026-12 .NET 9.0.12 Security Update for x64 Client (KB5071301)",
                    "KB5071301",
                    64 << 20,
                    "Important",
                    false,
                    false,
                ),
                u(
                    "3",
                    "Security Intelligence Update for Microsoft Defender Antivirus (KB2267602)",
                    "KB2267602",
                    98 << 20,
                    "",
                    false,
                    false,
                ),
                u(
                    "4",
                    "Realtek Semiconductor Corp. - Extension - 10.0.26100.1",
                    "",
                    3 << 20,
                    "",
                    true,
                    true,
                ),
            ],
            restart_pending: false,
            last_installed: ago(1),
            paused_until: None,
            history: vec![
                h(
                    1,
                    "Security Intelligence Update for Microsoft Defender Antivirus - KB2267602 (Version 1.441.212.0)",
                    2,
                    0,
                    "Windows Defender",
                ),
                h(
                    1,
                    "2026-12 Cumulative Update for Windows 11 Version 24H2 for x64-based Systems (KB5071234)",
                    4,
                    0x800F_0922,
                    "UpdateOrchestrator",
                ),
                h(
                    2,
                    "2026-12 Cumulative Update for Windows 11 Version 24H2 for x64-based Systems (KB5071234)",
                    4,
                    0x800F_0922,
                    "UpdateOrchestrator",
                ),
                h(
                    3,
                    "Security Intelligence Update for Microsoft Defender Antivirus - KB2267602 (Version 1.441.180.0)",
                    2,
                    0,
                    "Windows Defender",
                ),
                h(
                    9,
                    "2026-11 .NET 9.0.11 Security Update for x64 Client (KB5068890)",
                    2,
                    0,
                    "UpdateOrchestrator",
                ),
            ],
        }
    }

    /// Walks through what a real install shows, a little faster.
    pub fn install(chosen: &[WinUpdate], steps: &Steps) -> ActionResult {
        use pctools_core::steps::Outcome;
        let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        steps.begin("Finding the chosen updates");
        pause(600);
        steps.finish(Outcome::Done, format!("Found {0} of {0}.", chosen.len()));
        steps.begin(format!(
            "Downloading {}",
            pctools_core::format::count(chosen.len() as u64, "update")
        ));
        for (i, u) in chosen.iter().enumerate() {
            steps.line(&format!("Downloading {}", u.title));
            for p in 0..=10 {
                steps.progress(
                    Some((i as f32 + p as f32 / 10.0) / chosen.len() as f32),
                    format!("{} of {}: {}, downloading", i + 1, chosen.len(), u.title),
                );
                pause(150);
            }
        }
        steps.finish(Outcome::Done, "Downloaded.");
        steps.begin(format!("Installing {}", pctools_core::format::count(chosen.len() as u64, "update")));
        for (i, u) in chosen.iter().enumerate() {
            steps.line(&format!("Installing {}", u.title));
            for p in 0..=10 {
                steps.progress(
                    Some((i as f32 + p as f32 / 10.0) / chosen.len() as f32),
                    format!("{} of {}: {}, {}%", i + 1, chosen.len(), u.title, p * 10),
                );
                pause(150);
            }
            steps.line(&format!("Installed: {}", u.title));
        }
        steps.finish(Outcome::Done, format!("{0} of {0} installed.", chosen.len()));
        steps.note(
            Outcome::Warning,
            "Restart needed",
            "Windows finishes these updates while it restarts.",
        );
        let mut r = ActionResult::simple(
            "windows-update",
            Mode::Apply,
            Status::Success,
            format!(
                "{} installed. Restart Windows to finish.",
                pctools_core::format::count(chosen.len() as u64, "update")
            ),
        );
        r.restart_required = true;
        r
    }

    /// What winget show prints for an app, shortened.
    pub fn show(a: &AppUpgrade) -> pctools_core::software::winget::AppInfo {
        let text = [
            format!("Found {} [{}]", a.name, a.id),
            format!("Version: {}", a.available),
            "Publisher: Example Software Ltd.".to_string(),
            "Publisher Url: https://example.com".to_string(),
            "License: Proprietary".to_string(),
            format!("Description: {} keeps your work in sync across devices.", a.name),
            "Release Notes:".to_string(),
            "  Fixed a crash when opening large files.".to_string(),
            "  Faster start-up on older PCs.".to_string(),
            "Release Notes Url: https://example.com/releases".to_string(),
        ]
        .join("\n");
        pctools_core::software::winget::parse_show(&text)
    }

    pub fn upgrades() -> Vec<AppUpgrade> {
        let a = |name: &str, id: &str, v: &str, n: &str| AppUpgrade {
            name: name.into(),
            id: id.into(),
            version: v.into(),
            available: n.into(),
            source: "winget".into(),
        };
        vec![
            a("Git", "Git.Git", "2.47.0", "2.47.1"),
            a("Microsoft Visual Studio Code", "Microsoft.VisualStudioCode", "1.95.1", "1.96.0"),
            a("Mozilla Firefox (x64 en-US)", "Mozilla.Firefox", "133.0", "133.0.3"),
            a("7-Zip 24.08 (x64)", "7zip.7zip", "24.08", "24.09"),
            a(
                "Microsoft Visual C++ 2015-2022 Redist…",
                "Microsoft.VCRedist.2015+.x…",
                "14.40.33810.0",
                "14.42.34433.0",
            ),
        ]
    }

    pub fn upgrade(a: &AppUpgrade) -> ActionResult {
        std::thread::sleep(std::time::Duration::from_secs(2));
        ActionResult::simple(&a.id, Mode::Apply, Status::Success, "Updated.")
    }

    pub fn apps() -> Vec<InstalledApp> {
        [
            "copilot",
            "news",
            "weather",
            "clipchamp",
            "solitaire",
            "tips",
            "office-hub",
            "xbox",
            "phone-link",
            "teams",
        ]
        .iter()
        .filter_map(|id| REMOVABLE.iter().find(|a| a.id == *id))
        .map(|a| InstalledApp {
            id: a.id,
            title: a.title,
            what: a.what,
            full_name: format!("{}_1.0.0.0_x64__8wekyb3d8bbwe", a.package),
            family: format!("{}_8wekyb3d8bbwe", a.package),
            version: "1.0.0.0".into(),
        })
        .collect()
    }
}

/// A journal of believable changes, written fresh to a temp file each run.
pub fn journal() -> pctools_core::journal::Journal {
    use pctools_core::action::{ActionResult, Mode, Status};
    use pctools_core::journal::{Journal, Undo};
    let path = std::env::temp_dir().join(format!("pctools-demo-journal-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let j = Journal::at(path);
    let ok = |id: &str, detail: &str| ActionResult::simple(id, Mode::Apply, Status::Success, detail);
    j.record(
        &ok("temp", "Freed 2.4 GB; 37 files in use were left."),
        "Clean temporary files",
        None,
    );
    // Turned on and back off, so its row shows both.
    if let Some(e) = j.record(
        &ok("advertising-id", "Changed 1 value."),
        "Turned on: Turn off the advertising ID",
        Some(Undo::Tweak {
            id: "advertising-id".into(),
            on: false,
        }),
    ) {
        j.record_undo(&e, &ok("advertising-id", "Put back what was there before."));
    }
    j.record(
        &ok("web-search", "Changed 2 values."),
        "Turned on: No web results in Windows search",
        Some(Undo::Tweak {
            id: "web-search".into(),
            on: false,
        }),
    );
    j.record(
        &ok("telemetry", "Disabled."),
        "Connected User Experiences and Telemetry: Disabled",
        Some(Undo::Service {
            id: "telemetry".into(),
            now: pctools_core::services::StartType::Disabled,
        }),
    );
    let spotify = j.record(
        &ok("startup", ""),
        "Startup app off: Spotify",
        Some(Undo::Startup {
            hive: pctools_core::tweaks::Hive::User,
            key: "Run".into(),
            name: "Spotify".into(),
            enabled: true,
        }),
    );
    if let Some(e) = spotify {
        j.record_undo(&e, &ok("startup", "Spotify will start with Windows again."));
    }
    j.record(
        &ok("dns-cloudflare", "1.1.1.1 and 1.0.0.1 on Ethernet."),
        "Use Cloudflare DNS",
        Some(Undo::Dns),
    );
    j.record(
        &ok("copilot", "Copilot removed."),
        "Removed app: Copilot",
        Some(Undo::App {
            family: "Microsoft.Copilot_8wekyb3d8bbwe".into(),
        }),
    );
    j.record(
        &ok("system-files-repair", "No damaged system files. Restore point 43 was made first."),
        "Repair system files",
        None,
    );
    j
}

/// Two saved snapshots with believable differences, in a temp folder.
pub fn snapshots_dir() -> std::path::PathBuf {
    use pctools_core::snapshot::{self, Item, Kind, Snapshot};
    let dir = std::env::temp_dir().join(format!("pctools-demo-snapshots-{}", std::process::id()));
    if dir.exists() {
        return dir;
    }
    let base: Vec<(Kind, &str, &str)> = vec![
        (
            Kind::Autostart,
            "OneDrive (CurrentUser)",
            "on: \"C:\\Program Files\\Microsoft OneDrive\\OneDrive.exe\" /background",
        ),
        (
            Kind::Autostart,
            "SecurityHealth (AllUsers)",
            "on: %windir%\\system32\\SecurityHealthSystray.exe",
        ),
        (Kind::Service, "Spooler", "automatic: C:\\Windows\\System32\\spoolsv.exe"),
        (
            Kind::Service,
            "DiagTrack",
            "automatic: C:\\Windows\\System32\\svchost.exe -k utcsvc -p",
        ),
        (Kind::Driver, "rt640x64", "manual: \\SystemRoot\\System32\\drivers\\rt640x64.sys"),
        (
            Kind::Task,
            "\\Microsoft\\Windows\\Defrag\\ScheduledDefrag",
            "%windir%\\system32\\defrag.exe -c -h -o -$",
        ),
        (Kind::Program, "7-Zip 24.08 (x64)", "24.08"),
        (Kind::Program, "Git", "2.47.0"),
        (Kind::App, "Microsoft.Copilot", "1.25.1.0"),
        (Kind::Network, "Proxy", "off"),
    ];
    let snap = |items: &[(Kind, &str, &str)], hours: i64| Snapshot {
        taken: chrono::Local::now() - chrono::Duration::hours(hours),
        computer: "DEMO-PC".into(),
        version: pctools_core::VERSION.into(),
        items: items
            .iter()
            .map(|(k, key, v)| Item {
                kind: *k,
                key: key.to_string(),
                value: v.to_string(),
            })
            .collect(),
        unread: vec![],
    };
    let mut now = base.clone();
    now.retain(|(_, k, _)| !matches!(*k, "7-Zip 24.08 (x64)" | "Microsoft.Copilot"));
    now.push((Kind::Program, "7-Zip 24.09 (x64)", "24.09"));
    now.push((
        Kind::Autostart,
        "VendorUpdater (CurrentUser)",
        "on: C:\\Users\\Demo\\AppData\\Local\\Vendor\\updater.exe --silent",
    ));
    now.push((
        Kind::Task,
        "\\Vendor\\UpdaterTaskUserUA",
        "C:\\Users\\Demo\\AppData\\Local\\Vendor\\updater.exe /ua",
    ));
    now.push((Kind::Network, "hosts: telemetry.example.com", "0.0.0.0"));
    for (_, k, v) in now.iter_mut() {
        if *k == "DiagTrack" {
            *v = "disabled: C:\\Windows\\System32\\svchost.exe -k utcsvc -p";
        }
        if *k == "rt640x64" {
            *v = "manual: \\SystemRoot\\System32\\DriverStore\\FileRepository\\rt640x64.inf_amd64\\rt640x64.sys";
        }
    }
    let _ = snapshot::save(&dir, &snap(&base, 24 * 6));
    let _ = snapshot::save(&dir, &snap(&now, 2));
    dir
}

pub fn snapshot_now() -> pctools_core::snapshot::Snapshot {
    let dir = snapshots_dir();
    let last = pctools_core::snapshot::list(&dir).pop().expect("demo snapshot");
    let mut s = pctools_core::snapshot::load(&last).expect("demo snapshot");
    s.taken = chrono::Local::now();
    s
}

/// Crashes and starts for screenshots.
pub mod diagnose {
    /// A laptop on busy 2.4 GHz that drops now and then, mostly for one
    /// reason, with a few disconnects as it went to sleep.
    /// A game from 2003 on a new PC.
    pub fn old_program() -> pctools_core::guide::ProgramReading {
        use pctools_core::exe::{Kind, Needs};
        let dlls = [
            "kernel32.dll",
            "user32.dll",
            "ddraw.dll",
            "dplayx.dll",
            "msvcp71.dll",
            "d3dx9_31.dll",
        ];
        pctools_core::guide::ProgramReading {
            name: "Hillclimb2003.exe".into(),
            needs: Needs {
                kind: Kind::X86,
                dotnet: None,
                dlls: dlls.map(String::from).to_vec(),
            },
            missing: vec!["d3dx9_31.dll".into()],
            accepts_net4: false,
            windows: Kind::X64,
            net35: Some(false),
            directplay: Some(false),
        }
    }

    pub fn wifi_drops() -> pctools_core::guide::WifiReading {
        use chrono::{Duration, Local};
        use pctools_core::guide::{Disconnect, WifiReading};
        use pctools_core::sleep::{Wake, WakeKind};
        let now = Local::now();
        let mut disconnects: Vec<Disconnect> = (0..17)
            .map(|i| Disconnect {
                time: Some(now - Duration::minutes(50 + i * 523)),
                code: Some(229_387),
                reason: "The network is disconnected by the driver.".into(),
            })
            .collect();
        disconnects.extend((0..6).map(|i| Disconnect {
            time: Some(now - Duration::minutes(170 + i * 1310)),
            code: Some(229_388),
            reason: "The driver failed to perform some operations.".into(),
        }));
        let mut wakes = Vec::new();
        for day in 1..5 {
            let slept = now - Duration::days(day) - Duration::hours(9);
            disconnects.push(Disconnect {
                time: Some(slept + Duration::seconds(4)),
                code: Some(1),
                reason: "The network is disconnected by the user.".into(),
            });
            wakes.push(Wake {
                slept: Some(slept),
                woke: Some(slept + Duration::hours(8)),
                kind: WakeKind::Button,
                source: "Power Button".into(),
                timer: None,
            });
        }
        disconnects.sort_by_key(|d| std::cmp::Reverse(d.time));
        WifiReading {
            status: super::net::wifi(),
            adapter_listed: true,
            connected_by: Some(pctools_core::net::AdapterKind::WiFi),
            power_saving_ac: Some(0),
            power_saving_dc: Some(2),
            battery: Some(true),
            driver: Some(pctools_core::drivers::Driver {
                device: "Intel(R) Wi-Fi 6 AX200 160MHz".into(),
                class: "Net".into(),
                provider: "Intel".into(),
                version: "23.80.0.4".into(),
                date: pctools_core::drivers::cim_date("20250901"),
                signer: "Microsoft Windows Hardware Compatibility Publisher".into(),
                inf: "oem19.inf".into(),
            }),
            problem: Some(0),
            disconnects: Some(disconnects),
            read_limit: None,
            log_oldest: Some(now - Duration::days(23)),
            wakes: Some(wakes),
            days: 7,
            notes: Vec::new(),
        }
    }

    pub fn update_failures() -> Vec<pctools_core::guide::UpdateFailure> {
        let t = |d: i64| Some(chrono::Local::now() - chrono::Duration::days(d));
        let title = "2026-12 Cumulative Update for Windows 11 Version 24H2 (KB5099999)";
        vec![
            pctools_core::guide::UpdateFailure {
                time: t(1),
                title: title.into(),
                code: 0x800F_0922,
            },
            pctools_core::guide::UpdateFailure {
                time: t(3),
                title: title.into(),
                code: 0x800F_0922,
            },
            pctools_core::guide::UpdateFailure {
                time: t(9),
                title: "Microsoft Defender Antivirus platform update (KB4052623)".into(),
                code: 0x8024_0034,
            },
        ]
    }

    pub fn sleep() -> pctools_core::sleep::SleepReport {
        use chrono::{Duration, Local, NaiveTime};
        use pctools_core::sleep::*;
        let today = Local::now().date_naive();
        let at = |days: i64, h: u32, m: u32| (today - Duration::days(days)).and_time(NaiveTime::from_hms_opt(h, m, 0).unwrap());
        let local = |t: chrono::NaiveDateTime| t.and_local_timezone(Local).single();
        let drains = [
            (13, 1.1),
            (12, 0.9),
            (10, 3.8),
            (9, 4.2),
            (7, 1.0),
            (6, 3.1),
            (4, 0.8),
            (3, 3.9),
            (1, 4.4),
        ]
        .iter()
        .map(|&(d, rate)| Drain {
            from: at(d, 23, 10),
            hours: 7.5,
            percent: rate * 7.5,
            per_hour: rate,
            standby: true,
        })
        .collect();
        let mut wakes = Vec::new();
        for d in [1, 3, 6, 9, 10] {
            wakes.push(Wake {
                slept: local(at(d, 23, 10)),
                woke: local(at(d - 1, 3, 2)),
                kind: WakeKind::Timer,
                source: "Timer".into(),
                timer: Some("Windows Update (UpdateOrchestrator)".into()),
            });
        }
        for d in [1, 2, 3, 4, 6, 7] {
            wakes.push(Wake {
                slept: local(at(d, 0, 40)),
                woke: local(at(d, 7, 15)),
                kind: WakeKind::Button,
                source: "Power Button".into(),
                timer: None,
            });
        }
        for d in [2, 5] {
            wakes.push(Wake {
                slept: local(at(d, 13, 0)),
                woke: local(at(d, 13, 47)),
                kind: WakeKind::Device,
                source: "Logitech USB Receiver".into(),
                timer: None,
            });
        }
        wakes.sort_by_key(|w| std::cmp::Reverse(w.woke));
        SleepReport {
            batteries: vec![Battery {
                name: "LGC 5B10W51867".into(),
                chemistry: "LiP".into(),
                design_mwh: 57_000,
                full_mwh: 44_100,
                cycles: Some(412),
            }],
            drains,
            wakes,
            blockers: Some(vec![Blocker {
                keeps: "EXECUTION".into(),
                kind: "PROCESS".into(),
                name: "spotify.exe".into(),
                reason: "Playing audio".into(),
            }]),
            timers: Some(vec![WakeTimer {
                owner: "SystemEventsBroker".into(),
                task: Some("NT TASK\\Microsoft\\Windows\\UpdateOrchestrator\\Reboot".into()),
            }]),
            wake_devices: vec![
                "HID Keyboard Device".into(),
                "Logitech USB Receiver".into(),
                "Intel(R) Ethernet Connection I219-V".into(),
            ],
            notes: vec![],
        }
    }

    use chrono::{Duration, Local};
    use pctools_core::boot::{Boot, BootReport, Slow, SlowKind};
    use pctools_core::crashes::{self, Confidence, Crash, CrashReport, Kind, Lead};

    pub fn crashes() -> CrashReport {
        let ago = |h: i64| Some(Local::now() - Duration::hours(h));
        let blue = |h, code: u32, module: &str| Crash {
            time: ago(h),
            kind: Kind::BlueScreen,
            code: Some(code),
            subject: String::new(),
            module: Some(module.into()),
            detail: crashes::bugcheck(code).1.into(),
            dump: Some("120526-9171-01.dmp".into()),
        };
        let other = |h, kind, subject: &str, module: Option<&str>| Crash {
            time: ago(h),
            kind,
            code: None,
            subject: subject.into(),
            module: module.map(Into::into),
            detail: String::new(),
            dump: None,
        };
        CrashReport {
            days: 30,
            crashes: vec![
                blue(20, 0xD1, "rtwlane.sys"),
                other(26, Kind::Hardware, "PCI Express Root Port", None),
                other(50, Kind::AppCrash, "game.exe", Some("nvwgf2umx.dll")),
                blue(75, 0xD1, "rtwlane.sys"),
                other(120, Kind::Frozen, "", None),
                other(150, Kind::AppCrash, "game.exe", Some("nvwgf2umx.dll")),
                other(160, Kind::AppHang, "explorer.exe", None),
                blue(300, 0x3B, "rtwlane.sys"),
            ],
            dumps: vec![],
            leads: vec![
                Lead {
                    confidence: Confidence::High,
                    title: "rtwlane.sys appears in 3 of 3 crash dumps".into(),
                    detail: "rtwlane.sys is not part of Windows. Update it from its maker (or the PC maker's support page); if crashes started after installing it, roll it back.".into(),
                },
                Lead {
                    confidence: Confidence::Low,
                    title: "The PC froze once and had to be turned off".into(),
                    detail: "A freeze leaves no crash record. Look at the hardware errors and disk health; a graphics or storage driver is the other usual cause.".into(),
                },
            ],
            stability: Some(4.7),
            notes: vec![],
        }
    }

    pub fn boot() -> BootReport {
        let start = |d: i64, main: u64, post: u64, degraded| Boot {
            time: Some(Local::now() - Duration::days(d)),
            total_ms: main + post,
            main_path_ms: main,
            post_boot_ms: post,
            degraded,
        };
        let slow = |kind, name: &str, extra| Slow {
            time: None,
            kind,
            name: name.into(),
            total_ms: extra + 2000,
            extra_ms: extra,
        };
        BootReport {
            boots: vec![
                start(0, 14_200, 38_900, true),
                start(1, 13_800, 35_100, true),
                start(2, 14_900, 12_300, false),
                start(4, 13_100, 33_800, true),
                start(6, 15_400, 11_200, false),
                start(8, 14_000, 10_900, false),
                start(11, 13_600, 9_800, false),
            ],
            slow: vec![
                slow(SlowKind::App, "Vendor Updater", 9_400),
                slow(SlowKind::App, "Vendor Updater", 8_800),
                slow(SlowKind::App, "Vendor Updater", 7_900),
                slow(SlowKind::App, "Cloud Sync", 4_100),
                slow(SlowKind::Driver, "Realtek Wireless LAN Driver", 1_900),
            ],
            notes: vec![],
        }
    }

    /// One wake-up a millisecond, with a few late ones in second 9.
    fn latency_samples() -> Vec<pctools_core::latency::Sample> {
        // The last wake-up lands just past 15 s, as in a real run.
        (0..=15_000u32)
            .map(|i| pctools_core::latency::Sample {
                at_ms: i,
                late_us: match i {
                    8_412 => 4_100,
                    8_100 => 2_900,
                    8_730 => 3_300,
                    _ => 140 + (i * 37) % 420,
                },
            })
            .collect()
    }

    /// A laptop with a Wi-Fi driver that holds things up once and a
    /// processor that gets hot towards the end.
    pub fn latency() -> pctools_core::latency::LatencyReport {
        use pctools_core::latency::*;
        let seconds: Vec<Second> = (0..15u16)
            .map(|s| {
                let hot = s >= 11;
                let readings: Vec<CpuReading> = (0..12u16)
                    .map(|n| CpuReading {
                        cpu: Cpu { group: 0, number: n },
                        dpc: Some(if n == 0 && s == 8 {
                            6.8
                        } else {
                            0.2 + f64::from((n + s) % 4) * 0.1
                        }),
                        interrupt: Some(if n == 0 { 0.9 } else { 0.1 }),
                        performance: Some(if hot { 74.0 } else { 128.0 + f64::from((n * 7 + s * 3) % 20) }),
                        rated_mhz: Some(if n < 4 { 2100.0 } else { 1500.0 }),
                        limit: Some(if hot { 78.0 } else { 100.0 }),
                    })
                    .collect();
                summarize(&readings, Some(f64::from(s % 5) * 1.5))
            })
            .collect();
        LatencyReport {
            planned_secs: DEFAULT_SECS,
            // A real run ends a moment after the time asked for.
            measured_ms: 15_004,
            stopped: false,
            lateness: Lateness::from_samples(&latency_samples(), 15_004, DEFAULT_SECS),
            seconds,
            processors: Some(12),
            power: Power {
                plan: Some(Plan::Balanced),
                max_state: Some(100),
                min_state: Some(5),
                on_battery: Some(false),
                energy_saver: Some(false),
            },
            firmware_limits: Some(FirmwareLimits {
                reports: 24,
                processors: 12,
                last: Some(Local::now() - Duration::hours(26)),
                longest_secs: Some(412),
            }),
            memory: Some(pctools_core::checks::Memory {
                total: 16 << 30,
                available: 5 << 30,
                commit_used: 18 << 30,
                commit_limit: 31 << 30,
                ..Default::default()
            }),
            virtual_machine: None,
            notes: vec![],
        }
    }

    /// Plays the measurement above into `progress` over about three
    /// seconds, and stops when asked as the real one does.
    pub fn measure_latency(progress: &pctools_core::latency::LatencyProgress) -> Result<pctools_core::latency::LatencyReport, String> {
        use std::sync::atomic::Ordering;
        let mut r = latency();
        let per_second = r.lateness.as_ref().map(|l| l.per_second_us.clone()).unwrap_or_default();
        for (i, second) in r.seconds.clone().into_iter().enumerate() {
            if progress.cancel.load(Ordering::Relaxed) {
                r.stopped = true;
                r.measured_ms = i as u64 * 1000;
                r.seconds.truncate(i);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            progress
                .worst_us
                .fetch_max(per_second.get(i).copied().unwrap_or(0), Ordering::Relaxed);
            progress.elapsed_ms.store((i as u64 + 1) * 1000, Ordering::Relaxed);
            if let Ok(mut s) = progress.seconds.lock() {
                s.push(second);
            }
        }
        if r.stopped {
            let samples: Vec<_> = latency_samples()
                .into_iter()
                .filter(|s| u64::from(s.at_ms) < r.measured_ms)
                .collect();
            r.lateness = pctools_core::latency::Lateness::from_samples(&samples, r.measured_ms, r.planned_secs);
        }
        Ok(r)
    }
}

/// A webcam in use and a few extensions, one from outside the store.
pub fn privacy() -> pctools_core::privacy::Overview {
    use pctools_core::privacy::{Extension, Origin, Overview, Power, Sensor, Use, sort_extensions, sort_uses};
    let used = |sensor, app: &str, hours: i64, on: bool| {
        let started = Local::now() - chrono::Duration::hours(hours);
        Use {
            sensor,
            app: app.into(),
            path: None,
            started,
            stopped: (!on).then(|| started + chrono::Duration::minutes(20)),
        }
    };
    let extension = |browser: &str, name: &str, enabled, origin, powers: &[Power]| Extension {
        browser: browser.into(),
        profile: "Default".into(),
        id: String::new(),
        name: name.into(),
        version: "2.4.1".into(),
        enabled: Some(enabled),
        origin,
        powers: powers.to_vec(),
    };
    let mut o = Overview {
        uses: vec![
            used(Sensor::Camera, "Meetings.exe", 0, true),
            used(Sensor::Camera, "Microsoft.WindowsCamera", 190, false),
            used(Sensor::Microphone, "Meetings.exe", 0, true),
            used(Sensor::Microphone, "VoiceChat.exe", 21, false),
            used(Sensor::Location, "Microsoft.BingWeather", 5, false),
        ],
        extensions: vec![
            extension("Edge", "Ad blocker", true, None, &[Power::AllSites, Power::Traffic]),
            extension(
                "Chrome",
                "Shopping helper",
                true,
                Some(Origin::ByProgram),
                &[Power::AllSites, Power::Cookies, Power::History],
            ),
            extension("Chrome", "Notes", true, None, &[]),
            extension("Firefox", "Old toolbar", false, None, &[Power::AllSites]),
        ],
        unread: Vec::new(),
    };
    sort_uses(&mut o.uses);
    sort_extensions(&mut o.extensions);
    o
}

/// A believable autostart audit: one odd entry, one new one, the rest fine.
pub fn autostart() -> pctools_core::autostart::Audit {
    use pctools_core::autostart::{Signature, audit};
    use pctools_core::snapshot::{Item, Kind, Snapshot};
    let snap = |items: &[(Kind, &str, &str)]| Snapshot {
        taken: Local::now(),
        computer: "DEMO-PC".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        items: items
            .iter()
            .map(|(k, key, v)| Item {
                kind: *k,
                key: key.to_string(),
                value: v.to_string(),
            })
            .collect(),
        unread: vec![],
    };
    let now = snap(&[
        (
            Kind::Autostart,
            "Spotify (CurrentUser)",
            r#"on: "C:\Users\demo\AppData\Roaming\Spotify\Spotify.exe" /minimized"#,
        ),
        (
            Kind::Autostart,
            "Discord (CurrentUser)",
            r#"on: "C:\Users\demo\AppData\Local\Discord\Update.exe" --processStart Discord.exe"#,
        ),
        (
            Kind::Autostart,
            "SecurityHealth (AllUsers)",
            r"on: %windir%\system32\SecurityHealthSystray.exe",
        ),
        (
            Kind::Autostart,
            "PDF Helper (CurrentUser)",
            r"on: C:\Users\demo\AppData\Local\Temp\pdfhelper\helper.exe -silent",
        ),
        (
            Kind::Task,
            "\\GoogleUpdaterTaskSystem",
            r#""C:\Program Files (x86)\Google\GoogleUpdater\updater.exe" --wake"#,
        ),
        (
            Kind::Task,
            "\\SyncHelper",
            "powershell.exe -WindowStyle Hidden -File C:\\Users\\demo\\sync.ps1",
        ),
        (
            Kind::Service,
            "Steam Client Service",
            r#"automatic: "C:\Program Files (x86)\Common Files\Steam\steamservice.exe" /RunAsService"#,
        ),
    ]);
    let mut before = now.clone();
    before.taken = Local::now() - chrono::Duration::days(6);
    before.items.retain(|i| !i.key.contains("SyncHelper"));
    audit(&now, Some(&before), |p| {
        if p.contains("pdfhelper") {
            Signature::Unsigned
        } else if p.starts_with('%') || p.starts_with("powershell") {
            Signature::WindowsFile
        } else if p.contains("Spotify") {
            Signature::Signed("Spotify AB".into())
        } else if p.contains("Discord") {
            Signature::Signed("Discord Inc.".into())
        } else if p.contains("Steam") {
            Signature::Signed("Valve".into())
        } else {
            Signature::Signed("Google LLC".into())
        }
    })
}

/// Receipts for each verdict.
pub fn receipts() -> pctools_core::receipts::Receipts {
    use pctools_core::receipts::{Measure, Receipt, Receipts};
    let ago = |d: i64| Local::now() - chrono::Duration::days(d);
    let gb = 1024.0 * 1024.0 * 1024.0;
    Receipts(vec![
        Receipt {
            when: ago(6),
            what: "Turned off Spotify at startup".into(),
            measure: Measure::StartTime,
            before: 41_300.0,
            after: Some(29_800.0),
            measured: Some(ago(5)),
        },
        Receipt {
            when: ago(3),
            what: "Cleaned up 6 items".into(),
            measure: Measure::FreeSpace { drive: "C:".into() },
            before: 280.0 * gb,
            after: Some(290.6 * gb),
            measured: Some(ago(3)),
        },
        Receipt {
            when: ago(0),
            what: "Turned off Discord at startup".into(),
            measure: Measure::StartTime,
            before: 29_800.0,
            after: None,
            measured: None,
        },
    ])
}

/// A few drivers: an old touchpad one, a graphics one, and Windows' own.
pub fn drivers() -> Vec<pctools_core::drivers::Driver> {
    use pctools_core::drivers::{Driver, cim_date, sorted};
    let d = |device: &str, class: &str, provider: &str, version: &str, date: &str, signer: &str, inf: &str| Driver {
        device: device.into(),
        class: class.into(),
        provider: provider.into(),
        version: version.into(),
        date: cim_date(date),
        signer: signer.into(),
        inf: inf.into(),
    };
    sorted(vec![
        d(
            "NVIDIA GeForce RTX 4070",
            "Display",
            "NVIDIA",
            "32.0.15.6614",
            "20261118",
            "Microsoft Windows Hardware Compatibility Publisher",
            "oem42.inf",
        ),
        d(
            "Synaptics SMBus TouchPad",
            "Mouse",
            "Synaptics",
            "19.5.10.66",
            "20190710",
            "Microsoft Windows Hardware Compatibility Publisher",
            "oem7.inf",
        ),
        d(
            "Intel(R) Wi-Fi 6E AX211 160MHz",
            "Net",
            "Intel",
            "23.80.0.4",
            "20250901",
            "Microsoft Windows Hardware Compatibility Publisher",
            "oem19.inf",
        ),
        d(
            "Realtek Audio",
            "Media",
            "Realtek Semiconductor Corp.",
            "6.0.9600.1",
            "20240305",
            "Microsoft Windows Hardware Compatibility Publisher",
            "oem3.inf",
        ),
        d(
            "Standard SATA AHCI Controller",
            "HDC",
            "Microsoft",
            "10.0.26100.1",
            "20060621",
            "Microsoft Windows",
            "mshdc.inf",
        ),
        d(
            "HID Keyboard Device",
            "Keyboard",
            "Microsoft",
            "10.0.26100.1",
            "20060621",
            "Microsoft Windows",
            "keyboard.inf",
        ),
    ])
}

/// A finished search of a user folder: a twice-downloaded ISO, a phone
/// video imported three times, a backup with a hard link, installers saved
/// again and again, and a compressed game file with a name outside the
/// folder.
pub fn duplicates() -> pctools_core::duplicates::Duplicates {
    use pctools_core::duplicates::{DEFAULT_MINIMUM, Duplicates, Group, Member, Skipped};
    // Whole strings rather than joins, so the separators are Windows' on
    // any system the sample is shown on.
    let file = |names: &[&str], links: u64| Member {
        names: names
            .iter()
            .map(|n| std::path::PathBuf::from(format!(r"C:\Users\demo\{n}")))
            .collect(),
        links,
        elsewhere: Vec::new(),
        // Set to the group's size below, unless a copy takes less.
        on_disk: None,
    };
    // A copy takes its whole size on disk unless it says otherwise.
    let group = |size: u64, mut files: Vec<Member>| {
        for f in &mut files {
            f.on_disk.get_or_insert(size);
        }
        Group::new(size, files)
    };
    let mb = 1024 * 1024;
    let mut groups = vec![
        group(
            5_820 * mb,
            vec![
                file(&[r"Downloads\Win11_24H2_EnglishInternational_x64.iso"], 1),
                file(&[r"Desktop\ISO\Win11_24H2_EnglishInternational_x64.iso"], 1),
            ],
        ),
        group(
            1_130 * mb,
            vec![
                file(&[r"Pictures\Phone import 2025-08\VID_20250814_183201.mp4"], 1),
                file(&[r"OneDrive\Pictures\Camera Roll\VID_20250814_183201.mp4"], 1),
                file(&[r"Videos\Holiday\Lake day.mp4"], 1),
            ],
        ),
        group(
            3_070 * mb,
            vec![
                // Compressed by a tool such as CompactGUI.
                Member {
                    elsewhere: vec![r"C:\Program Files\Game\Data\terrain_highres.pak".into()],
                    on_disk: Some(2_150 * mb),
                    ..file(&[r"Games\Mods\terrain_highres.pak"], 2)
                },
                file(&[r"Downloads\terrain_highres.pak"], 1),
            ],
        ),
        group(
            812 * mb,
            vec![
                file(&[r"Documents\Backups\Project backup.zip", r"Documents\Projects\latest.zip"], 2),
                file(&[r"Downloads\Project backup (1).zip"], 1),
            ],
        ),
        group(
            245 * mb,
            vec![
                file(&[r"Downloads\VSCodeUserSetup-x64-1.104.exe"], 1),
                file(&[r"Downloads\VSCodeUserSetup-x64-1.104 (1).exe"], 1),
                file(&[r"Downloads\VSCodeUserSetup-x64-1.104 (2).exe"], 1),
                file(&[r"Downloads\VSCodeUserSetup-x64-1.104 (3).exe"], 1),
            ],
        ),
    ];
    for (i, name) in ["DSC_0412.NEF", "DSC_0413.NEF", "DSC_0415.NEF", "DSC_0420.NEF"].iter().enumerate() {
        groups.push(group(
            (48 - i as u64) * mb,
            vec![
                file(&[&format!(r"Pictures\Raw\2025-06 Wedding\{name}")], 1),
                file(&[&format!(r"Pictures\Raw\Backup from SD card\{name}")], 1),
            ],
        ));
    }
    groups.push(group(
        12 * mb + 1_337,
        vec![
            file(&[r"Documents\University\Thesis final.pdf"], 1),
            file(&[r"Documents\University\Thesis final (print).pdf"], 1),
            file(&[r"Downloads\Thesis final.pdf"], 1),
        ],
    ));
    groups.sort_by(|a, b| b.wasted.cmp(&a.wasted).then(b.size.cmp(&a.size)));
    Duplicates {
        root: r"C:\Users\demo".into(),
        minimum_size: DEFAULT_MINIMUM,
        group_count: groups.len() as u64,
        copies: groups.iter().map(|g| g.files.len() as u64).sum(),
        wasted: groups.iter().map(|g| g.wasted).sum(),
        estimated: false,
        groups,
        files: 4_812,
        skipped: Skipped {
            not_on_this_pc: 214,
            special: 17,
            unreadable: 2,
            changed: 0,
            folders: 3,
            no_id: 0,
        },
        left_out: Vec::new(),
        root_left_out: false,
        cancelled: false,
        duration_ms: 38_420,
    }
}

#[cfg(test)]
mod tests {
    use pctools_core::health::{ReportOptions, build_report};
    use pctools_core::json::{Envelope, check};

    /// `pctools-cli health --json` prints this report. The demo PC fills
    /// every section, so docs/json/health.txt holds each field schema 1
    /// promises.
    #[test]
    fn health_json_keeps_its_shape() {
        let report = build_report(&super::DemoProbe, &ReportOptions { days: 7 });
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/json/health.txt");
        check(&file, &Envelope::data("health", &report)).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Writes what each guided check says about the sample PC to the file in
    /// `PCTOOLS_SAMPLES`, for the website's home page.
    #[test]
    #[ignore = "writes the website's sample findings"]
    fn guided_checks_for_the_website() {
        use super::{diagnose, drivers};
        use pctools_core::guide::{self, Measured, Problem};
        let health = build_report(&super::DemoProbe, &ReportOptions { days: 7 });
        let (latency, drivers) = (diagnose::latency(), Ok(drivers()));
        let all: Vec<_> = Problem::ALL
            .into_iter()
            .map(|problem| {
                let steps = match problem {
                    Problem::SlowStart => guide::slow_start(&diagnose::boot(), &health),
                    Problem::Crashes => guide::crashes(&diagnose::crashes(), &health),
                    Problem::BatteryDrain => guide::battery(&diagnose::sleep()),
                    Problem::FailingUpdates => guide::updates(&diagnose::update_failures(), &health),
                    Problem::Stutter => guide::stutter(Measured::Done(&latency), &health, &drivers),
                    Problem::Sound => guide::sound(Measured::Done(&latency), &health, &drivers),
                    Problem::WifiDrops => guide::wifi_drops(&diagnose::wifi_drops()),
                    Problem::OldProgram => guide::old_program(&diagnose::old_program()),
                };
                (problem.title(), problem.what(), steps)
            })
            .collect();
        let path = std::env::var("PCTOOLS_SAMPLES").unwrap();
        std::fs::write(
            path,
            pctools_core::json::to_string(&pctools_core::json::Envelope::data("samples", &all)) + "\n",
        )
        .unwrap();
    }
}
