use chrono::{Duration, Local, TimeZone, Utc};

use super::*;
use crate::net::wifi::{WifiConnection, WifiNetwork};
use crate::sleep::WakeKind;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n.max(1)
    }
}

/// An event 8003 as Windows renders it (Windows 11 24H2).
fn event(time: &str, code: u32, reason: &str) -> String {
    format!(
        "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-WLAN-AutoConfig' Guid='{{9580d7dd-0379-4658-9870-d5be7d52d6de}}'/><EventID>8003</EventID><Version>0</Version><Level>4</Level><Task>24010</Task><Opcode>192</Opcode><TimeCreated SystemTime='{time}'/><Channel>Microsoft-Windows-WLAN-AutoConfig/Operational</Channel></System><EventData><Data Name='InterfaceGuid'>{{0b2a7e17-0c8f-4a49-9a0e-8a2f4f2d61aa}}</Data><Data Name='InterfaceDescription'>Intel(R) Wi-Fi 6 AX201 160MHz</Data><Data Name='ConnectionMode'>Automatic connection with a profile</Data><Data Name='ProfileName'>Home</Data><Data Name='SSID'>Home</Data><Data Name='BSSType'>Infrastructure</Data><Data Name='Reason'>{reason}</Data><Data Name='ConnectionId'>0x5</Data><Data Name='ReasonCode'>{code}</Data></EventData></Event>"
    )
}

fn connection(rssi: i32, mhz: u32) -> WifiConnection {
    let (band, channel) = crate::net::wifi::channel_from_mhz(mhz).unwrap();
    WifiConnection {
        ssid: "Home".into(),
        bssid: "aa:aa:aa:00:00:01".into(),
        rssi_dbm: rssi,
        channel: Some(channel),
        band: Some(band),
        rx_mbps: 144,
        tx_mbps: 144,
        standard: "Wi-Fi 4 (802.11n)".into(),
        security: "WPA2-Personal".into(),
    }
}

fn reading(connection: Option<WifiConnection>, networks: Vec<WifiNetwork>) -> WifiReading {
    WifiReading {
        status: Some(WifiStatus {
            interface: "Intel(R) Wi-Fi 6 AX201 160MHz".into(),
            guid: "{0B2A7E17-0C8F-4A49-9A0E-8A2F4F2D61AA}".into(),
            connection,
            networks,
            location_blocked: false,
        }),
        adapter_listed: true,
        power_saving_ac: Some(0),
        power_saving_dc: Some(0),
        battery: Some(false),
        problem: Some(0),
        disconnects: Some(vec![]),
        log_oldest: Some(Local::now() - Duration::days(30)),
        wakes: Some(vec![]),
        days: 7,
        ..Default::default()
    }
}

fn titles(steps: &[Step]) -> Vec<&str> {
    steps.iter().map(|s| s.title.as_str()).collect()
}

fn disconnect(minutes_ago: i64, code: Option<u32>, reason: &str) -> Disconnect {
    Disconnect {
        time: Some(Local::now() - Duration::minutes(minutes_ago)),
        code,
        reason: reason.into(),
    }
}

#[test]
fn reads_disconnects_by_number_only() {
    let d = parse_disconnect(&event(
        "2026-12-10T19:42:07Z",
        229_378,
        "The network is disconnected by the driver.",
    ))
    .unwrap();
    assert_eq!(d.code, Some(229_378));
    assert_eq!(d.reason, "The network is disconnected by the driver.");
    assert_eq!(
        d.time.map(|t| t.with_timezone(&Utc)),
        Utc.with_ymd_and_hms(2026, 12, 10, 19, 42, 7).single()
    );
    // Older Windows logs no code; any language's text is kept, not read.
    let old = event("2026-12-10T19:42:07Z", 0, "Das Netzwerk wurde vom Treiber getrennt.").replace("<Data Name='ReasonCode'>0</Data>", "");
    let d = parse_disconnect(&old).unwrap();
    assert_eq!((d.code, d.reason.as_str()), (None, "Das Netzwerk wurde vom Treiber getrennt."));
    assert_eq!(
        parse_disconnect(&event("2026-12-10T19:42:07Z", 0x3800B, "").replace("229387", "0x3800B"))
            .unwrap()
            .code,
        Some(0x3800B)
    );
    // Connects and other providers' 8003 are not disconnects.
    assert!(parse_disconnect(&event("2026-12-10T19:42:07Z", 1, "").replace("<EventID>8003", "<EventID>8001")).is_none());
    assert!(parse_disconnect(&event("2026-12-10T19:42:07Z", 1, "").replace("WLAN-AutoConfig", "Other")).is_none());
}

#[test]
fn a_pc_without_wifi_says_so_and_nothing_else() {
    let mut r = WifiReading {
        connected_by: Some(AdapterKind::Ethernet),
        days: 7,
        ..Default::default()
    };
    assert_eq!(r.state(), WifiState::NoAdapter);
    let steps = wifi_drops(&r);
    assert_eq!(titles(&steps), ["This PC has no Wi-Fi adapter"]);
    assert!(steps[0].detail.starts_with("It is connected by cable"));
    assert_eq!(steps[0].severity, Severity::Info);
    r.connected_by = Some(AdapterKind::Virtual);
    assert!(wifi_drops(&r)[0].detail.contains("virtual network adapter"));
    r.connected_by = None;
    assert!(wifi_drops(&r)[0].detail.starts_with("Windows reports no Wi-Fi hardware"));
    r.adapter_listed = true;
    assert_eq!(r.state(), WifiState::NotAnswering);
    assert_eq!(titles(&wifi_drops(&r)), ["Wi-Fi couldn't be read"]);
}

#[test]
fn a_weak_crowded_signal_with_power_saving_on() {
    let mut nets = vec![WifiNetwork::new("Home".into(), "aa:aa:aa:00:00:01".into(), -73, 2437, true)];
    for i in 0..6 {
        nets.push(WifiNetwork::new(format!("N{i}"), format!("bb:{i}"), -55, 2437, true));
    }
    let mut r = reading(Some(connection(-73, 2437)), nets);
    r.power_saving_ac = Some(2);
    r.power_saving_dc = Some(2);
    r.battery = Some(true);
    let steps = wifi_drops(&r);
    let t = titles(&steps);
    assert_eq!(t[0], "Found 4 possible causes", "{t:?}");
    assert_eq!(steps[0].severity, Severity::Caution);
    assert_eq!(t[1], "The signal is weak: -73 dBm");
    assert!(steps[1].detail.starts_with("Read just now from \"Home\" on 2.4 GHz, channel 6."));
    assert_eq!(t[2], "Plugged in, Wi-Fi is set to save power");
    assert!(t.contains(&"Channel 6 is busy around you"), "{t:?}");
    assert!(t.contains(&"On battery, Wi-Fi is set to save power"), "{t:?}");
    assert!(
        steps[0]
            .detail
            .starts_with("Windows logged no Wi-Fi disconnects in the last 7 days.")
    );
    // A desktop has no battery, so its plan's battery value doesn't matter.
    r.battery = Some(false);
    assert!(!titles(&wifi_drops(&r)).contains(&"On battery, Wi-Fi is set to save power"));
    // A poor signal measured now is the likely cause.
    r.status.as_mut().unwrap().connection = Some(connection(-81, 5180));
    let steps = wifi_drops(&r);
    assert_eq!(steps[1].title, "The signal is poor: -81 dBm");
    assert_eq!(
        (steps[1].severity, steps[1].confidence.clone()),
        (Severity::Bad, Some(Confidence::High))
    );
}

#[test]
fn forty_disconnects_with_one_reason_and_some_around_sleep() {
    let mut all: Vec<Disconnect> = (0..31)
        .map(|i| disconnect(30 + i * 200, Some(229_387), "The driver disconnected."))
        .collect();
    all.extend((0..9).map(|i| disconnect(45 + i * 500, Some(163_851), "")));
    // Five more as the PC went to sleep or woke.
    let slept = Local::now() - Duration::days(6);
    let woke = slept + Duration::hours(8);
    let wake = Wake {
        slept: Some(slept),
        woke: Some(woke),
        kind: WakeKind::Button,
        source: "Power Button".into(),
        timer: None,
    };
    for t in [
        slept - Duration::seconds(60),
        slept,
        slept + Duration::hours(2),
        woke,
        woke + Duration::seconds(59),
    ] {
        all.push(Disconnect {
            time: Some(t),
            code: Some(1),
            reason: String::new(),
        });
    }
    // Just outside the minute: a drop.
    all.push(Disconnect {
        time: Some(slept - Duration::seconds(61)),
        code: Some(163_851),
        reason: String::new(),
    });
    let mut r = reading(Some(connection(-52, 5180)), vec![]);
    r.disconnects = Some(all);
    r.wakes = Some(vec![wake]);
    let steps = wifi_drops(&r);
    assert_eq!(titles(&steps), ["Found 1 lead", "Wi-Fi disconnected 41 times in the last 7 days"]);
    let d = &steps[1].detail;
    assert!(
        d.contains("5 more while the PC slept or was in standby, or within a minute of it going to sleep or waking, aren't counted."),
        "{d}"
    );
    assert!(
        d.contains("31 of them gave the same reason code, 229387, which Windows words as \"The driver disconnected\". The last was on"),
        "{d}"
    );
    assert!(d.contains("also when you switch networks or turn Wi-Fi off yourself"), "{d}");
    assert_eq!(steps[1].confidence, Some(Confidence::Low));
    // Without the sleep history every disconnect counts, and it says so.
    r.wakes = None;
    let steps = wifi_drops(&r);
    assert_eq!(steps[1].title, "Wi-Fi disconnected 46 times in the last 7 days");
    assert!(steps[1].detail.contains("The sleep history couldn't be read"));
    // No reason has a majority: none is named.
    r.disconnects = Some((0..6).map(|i| disconnect(10 + i, Some(i as u32 % 3), "x")).collect());
    assert!(!wifi_drops(&r)[1].detail.contains("same reason code"));
}

#[test]
fn a_clean_connection_says_what_was_checked() {
    let mut r = reading(Some(connection(-48, 5180)), vec![]);
    let mut slept_through = disconnect(600, Some(1), "");
    let at = slept_through.time.unwrap();
    slept_through.time = Some(at);
    r.disconnects = Some(vec![slept_through]);
    r.wakes = Some(vec![Wake {
        slept: Some(at - Duration::seconds(5)),
        woke: Some(at + Duration::hours(1)),
        kind: WakeKind::Button,
        source: String::new(),
        timer: None,
    }]);
    let steps = wifi_drops(&r);
    assert_eq!(titles(&steps), ["Nothing stood out"]);
    assert_eq!(steps[0].severity, Severity::Good);
    assert!(
        steps[0]
            .detail
            .starts_with("Windows logged 1 Wi-Fi disconnect in the last 7 days, all while the PC slept")
    );
    assert!(steps[0].detail.contains("can't see the router"));
}

#[test]
fn a_broken_or_old_adapter_driver() {
    let mut r = reading(Some(connection(-55, 5180)), vec![]);
    r.problem = Some(43);
    r.driver = Some(Driver {
        device: "Realtek RTL8821CE 802.11ac PCIe Adapter".into(),
        class: "NET".into(),
        provider: "Realtek Semiconductor Corp.".into(),
        version: "2024.0.10.113".into(),
        date: Some(Local::now().date_naive() - Duration::days(7 * 365)),
        signer: String::new(),
        inf: "oem12.inf".into(),
    });
    let steps = wifi_drops(&r);
    assert_eq!(
        titles(&steps),
        [
            "Found 1 likely cause and 1 possible cause",
            "The Wi-Fi adapter has a problem (code 43)",
            "The Realtek RTL8821CE 802.11ac PCIe Adapter driver is 7 years old"
        ]
    );
    assert!(steps[2].detail.ends_with("first thing to try when Wi-Fi drops."));
}

#[test]
fn readings_that_are_missing_are_said_not_guessed() {
    let mut r = reading(None, vec![]);
    r.status.as_mut().unwrap().location_blocked = true;
    r.power_saving_ac = None;
    r.power_saving_dc = None;
    r.problem = None;
    r.disconnects = None;
    r.wakes = None;
    r.notes = vec![
        "The Wi-Fi log couldn't be read: access is denied.".into(),
        "The power plan's Wi-Fi setting couldn't be read.".into(),
    ];
    let steps = wifi_drops(&r);
    assert_eq!(
        titles(&steps),
        [
            "The signal and the disconnects couldn't be checked; nothing else stood out",
            "Windows hides nearby networks",
            "Not everything could be read"
        ]
    );
    assert!(
        steps[1]
            .detail
            .ends_with("So whether it is connected, the signal and how busy the channel is weren't read.")
    );
    assert_eq!(steps[0].severity, Severity::Info);
    assert_eq!(
        steps[0].detail,
        "PC Tools can't see the router, its settings or its log, or other devices on the network."
    );
    assert!(steps[2].detail.contains("access is denied") && steps[2].detail.contains("Wi-Fi setting"));
    // Not connected, nothing hidden: it says the signal wasn't read.
    r.status.as_mut().unwrap().location_blocked = false;
    assert_eq!(wifi_drops(&r)[1].title, "Wi-Fi isn't connected right now");
}

#[test]
fn every_claim_is_backed_by_a_reading() {
    let mut g = Lcg(0x31F1);
    let mut reached = [0usize; 8];
    for _ in 0..3000 {
        let rssi = -40 - g.below(50) as i32;
        let mhz = [2412, 2437, 2462, 2427, 5180, 5745, 5955][g.below(7) as usize];
        let mut nets = Vec::new();
        for i in 0..g.below(12) {
            let ch = [2412, 2437, 2462, 2442, 5180, 5200][g.below(6) as usize];
            nets.push(WifiNetwork::new(
                format!("N{i}"),
                format!("bb:{i}"),
                -40 - g.below(50) as i32,
                ch,
                true,
            ));
        }
        let connected = g.below(5) > 0;
        let mut r = reading(connected.then(|| connection(rssi, mhz)), nets);
        if g.below(8) == 0 {
            r.status = None;
            r.adapter_listed = g.below(2) == 0;
            r.connected_by = [None, Some(AdapterKind::Ethernet), Some(AdapterKind::Virtual)][g.below(3) as usize];
        }
        if let Some(s) = r.status.as_mut() {
            s.location_blocked = g.below(6) == 0;
        }
        r.power_saving_ac = [None, Some(0), Some(0), Some(1 + g.below(3))][g.below(4) as usize];
        r.power_saving_dc = [None, Some(0), Some(2), Some(3)][g.below(4) as usize];
        r.battery = [None, Some(true), Some(false)][g.below(3) as usize];
        r.problem = [None, Some(0), Some(0), Some(10), Some(22), Some(43)][g.below(6) as usize];
        let now = Local::now();
        let wakes: Vec<Wake> = (0..g.below(4))
            .map(|i| {
                let slept = now - Duration::hours(10 * i64::from(i) + 5);
                Wake {
                    slept: Some(slept),
                    woke: Some(slept + Duration::hours(2)),
                    kind: WakeKind::Unknown,
                    source: String::new(),
                    timer: None,
                }
            })
            .collect();
        // Sometimes every disconnect falls in the first sleep.
        let asleep = wakes.first().and_then(|w| w.slept).filter(|_| g.below(4) == 0);
        r.disconnects = (g.below(6) > 0).then(|| {
            (0..g.below(60))
                .map(|_| Disconnect {
                    time: Some(match asleep {
                        Some(t) => t + Duration::minutes(i64::from(g.below(100))),
                        None => now - Duration::minutes(i64::from(g.below(7 * 24 * 60))),
                    }),
                    code: [None, Some(229_387), Some(163_851), Some(1)][g.below(4) as usize],
                    reason: String::new(),
                })
                .collect()
        });
        r.wakes = (g.below(6) > 0).then_some(wakes);
        // The log reaches back past the week, two days, or holds nothing.
        r.log_oldest = match g.below(6) {
            0 => Some(now - Duration::days(2)),
            1 => None,
            2 => Some(now - Duration::minutes(i64::from(5 + g.below(1400)))),
            3 => Some(now + Duration::hours(2)),
            _ => Some(now - Duration::days(9)),
        };
        r.read_limit = (g.below(8) == 0).then_some(5000);
        if r.log_oldest.is_none() && g.below(2) == 0 {
            r.disconnects = Some(Vec::new());
        }
        let steps = wifi_drops(&r);
        let head = &steps[0];
        assert!(head.confidence.is_none() && head.help().starts_with("guide/"));
        for s in &steps {
            assert!(crate::help::topic(s.help()).is_some(), "{} has no help page", s.help());
        }
        let Some(status) = &r.status else {
            assert_eq!(steps.len(), 1);
            assert_eq!(head.title.contains("no Wi-Fi adapter"), !r.adapter_listed);
            reached[0] += 1;
            continue;
        };
        let findings: Vec<&Step> = steps[1..].iter().take_while(|s| s.confidence.is_some()).collect();
        assert!(steps[1 + findings.len()..].iter().all(|s| s.confidence.is_none()));
        assert!(findings.windows(2).all(|w| w[0].severity >= w[1].severity));
        let n = |c: Confidence| findings.iter().filter(|s| s.confidence == Some(c.clone())).count();
        let (likely, possible, leads) = (n(Confidence::High), n(Confidence::Medium), n(Confidence::Low));
        // What the log holds: all of the week, part of it, under a day,
        // nothing, or dates in the future.
        let earliest = [r.log_oldest, r.disconnects.iter().flatten().filter_map(|d| d.time).min()]
            .into_iter()
            .flatten()
            .min();
        let counted = r.disconnects.is_some() && earliest.is_some_and(|t| t <= now);
        let full = counted && earliest.is_some_and(|t| now - t >= Duration::days(1));
        let when = match earliest {
            Some(t) if t > now - Duration::days(7) => {
                let m = (now - t).num_minutes().max(1);
                let reach = match m {
                    m if m < 60 => crate::format::count(m as u64, "minute"),
                    m if m < 48 * 60 => crate::format::count((m / 60) as u64, "hour"),
                    m => crate::format::count((m / 1440) as u64, "day"),
                };
                format!("in the {reach} the Wi-Fi log goes back")
            }
            _ => "in the last 7 days".to_string(),
        };
        let judged = status.connection.is_some() && full;
        assert_eq!(head.title == "Nothing stood out", findings.is_empty() && judged, "{}", head.title);
        // With findings, a missing central reading is said first in the detail.
        if !findings.is_empty() {
            assert_eq!(head.detail.contains("couldn't be checked."), !judged, "{}", head.detail);
        }
        if findings.is_empty() && !judged {
            assert!(
                head.title.ends_with("couldn't be checked; nothing else stood out"),
                "{}",
                head.title
            );
            assert_eq!(head.title.contains("signal"), status.connection.is_none());
            assert_eq!(head.title.contains("disconnects"), !full);
            reached[7] += 1;
        }
        let said = |c: usize, noun: &str| c == 0 || head.title.contains(&crate::format::count(c as u64, noun));
        assert!(
            said(likely, "likely cause") && said(possible, "possible cause") && said(leads, "lead"),
            "{}",
            head.title
        );
        assert_eq!(head.title.contains("possible"), possible > 0);
        let worst = findings
            .iter()
            .map(|s| s.severity)
            .max()
            .map(|w| if likely > 0 { w } else { w.min(Severity::Caution) });
        assert_eq!(head.severity, worst.unwrap_or(if judged { Severity::Good } else { Severity::Info }));
        // The signal: claimed exactly when weak, with the number read.
        let weak = status.connection.as_ref().filter(|c| c.rssi_dbm < -67);
        let signal = findings.iter().find(|s| s.help() == "network/wifi-signal");
        assert_eq!(signal.is_some(), weak.is_some());
        if let (Some(s), Some(c)) = (signal, weak) {
            assert!(s.title.ends_with(&format!("{} dBm", c.rssi_dbm)));
            reached[1] += 1;
        }
        // A channel is busy only with a connection and networks heard.
        if findings.iter().any(|s| s.help() == "network/wifi-channel") {
            assert!(status.connection.is_some() && !status.networks.is_empty());
            reached[2] += 1;
        }
        assert_eq!(
            findings.iter().any(|s| s.title.starts_with("Plugged in")),
            r.power_saving_ac.is_some_and(|v| v > 0)
        );
        assert_eq!(
            findings.iter().any(|s| s.title.starts_with("On battery")),
            r.power_saving_dc.is_some_and(|v| v > 0) && r.battery == Some(true)
        );
        assert_eq!(
            findings.iter().any(|s| s.help() == "devices/problem"),
            r.problem.is_some_and(devices::needs_attention)
        );
        // Disconnects: counted independently, outside a minute of sleep.
        let near = |t: DateTime<Local>| {
            r.wakes.iter().flatten().any(|w| {
                let (s, e) = (w.slept.unwrap(), w.woke.unwrap());
                t >= s - Duration::seconds(60) && t <= e + Duration::seconds(60)
            })
        };
        let drops = if counted {
            r.disconnects.iter().flatten().filter(|d| !d.time.is_some_and(near)).count()
        } else {
            0
        };
        let lead = findings.iter().find(|s| s.confidence == Some(Confidence::Low));
        match lead {
            Some(s) => {
                let at_least = if r.read_limit.is_some() { "at least " } else { "" };
                assert_eq!(
                    s.title,
                    format!("Wi-Fi disconnected {at_least}{} {when}", crate::format::times(drops as u64))
                );
                reached[3] += 1;
            }
            None => assert_eq!(drops, 0),
        }
        assert_eq!(
            head.detail.contains(&format!("Windows logged no Wi-Fi disconnects {when}.")),
            counted && r.disconnects.as_ref().is_some_and(|d| d.is_empty())
        );
        assert_eq!(
            steps.iter().any(|s| s.title == "Windows' Wi-Fi log is empty"),
            r.disconnects.is_some() && earliest.is_none()
        );
        if counted && r.disconnects.as_ref().is_some_and(|d| !d.is_empty()) && drops == 0 {
            assert!(head.detail.contains("all while the PC slept"));
            reached[4] += 1;
        }
        assert_eq!(head.detail.contains("Also checked: the signal"), status.connection.is_some());
        assert_eq!(
            head.detail.contains("how busy the channel is"),
            status.connection.is_some() && !status.networks.is_empty()
        );
        assert_eq!(
            head.detail.contains("Wi-Fi setting"),
            r.power_saving_ac.is_some() || r.power_saving_dc.is_some()
        );
        assert_eq!(head.detail.contains("state."), r.problem.is_some());
        reached[5] += usize::from(likely > 0);
        reached[6] += usize::from(findings.is_empty());
    }
    assert!(reached.iter().all(|&n| n > 0), "a case was never generated: {reached:?}");
}

#[test]
fn counts_say_how_far_back_the_log_goes() {
    let mut r = reading(Some(connection(-50, 5180)), vec![]);
    // A log that reaches back only two days.
    r.log_oldest = Some(Local::now() - Duration::hours(50));
    let steps = wifi_drops(&r);
    assert_eq!(titles(&steps), ["Nothing stood out"]);
    assert!(
        steps[0]
            .detail
            .starts_with("Windows logged no Wi-Fi disconnects in the 2 days the Wi-Fi log goes back."),
        "{}",
        steps[0].detail
    );
    r.disconnects = Some(vec![disconnect(30, Some(1), ""), disconnect(90, Some(1), "")]);
    assert_eq!(
        wifi_drops(&r)[1].title,
        "Wi-Fi disconnected twice in the 2 days the Wi-Fi log goes back"
    );
    r.log_oldest = Some(Local::now() - Duration::minutes(200));
    assert_eq!(
        wifi_drops(&r)[1].title,
        "Wi-Fi disconnected twice in the 3 hours the Wi-Fi log goes back"
    );
    // Enabled but empty: nothing to count is not a clean result.
    r.log_oldest = None;
    r.disconnects = Some(Vec::new());
    let steps = wifi_drops(&r);
    assert_eq!(
        titles(&steps),
        [
            "The disconnects couldn't be checked; nothing else stood out",
            "Windows' Wi-Fi log is empty"
        ]
    );
    assert_eq!(steps[0].severity, Severity::Info);
    // Turned off or unreadable: the reader says why in a note.
    r.disconnects = None;
    r.notes = vec!["Windows' Wi-Fi log is turned off, so disconnects couldn't be counted.".into()];
    let steps = wifi_drops(&r);
    assert_eq!(steps[0].title, "The disconnects couldn't be checked; nothing else stood out");
    assert!(steps.last().unwrap().detail.contains("turned off"));
    assert!(!steps[0].detail.contains("Windows logged"));
}

#[test]
fn location_off_says_which_readings_are_missing() {
    let mut r = reading(Some(connection(-50, 5180)), vec![]);
    let s = r.status.as_mut().unwrap();
    s.location_blocked = true;
    if let Some(c) = s.connection.as_mut() {
        c.band = None;
    }
    let steps = wifi_drops(&r);
    assert_eq!(titles(&steps), ["Nothing stood out", "Windows hides nearby networks"]);
    assert!(
        steps[0].detail.contains("Also checked: the signal, the power plan's"),
        "{}",
        steps[0].detail
    );
    assert!(!steps[0].detail.contains("channel"), "{}", steps[0].detail);
    assert!(steps[1].detail.ends_with("So how busy the channel is wasn't checked."));
    // With the connection hidden too, the headline says the signal is missing.
    r.status.as_mut().unwrap().connection = None;
    let steps = wifi_drops(&r);
    assert_eq!(steps[0].title, "The signal couldn't be checked; nothing else stood out");
    assert_eq!(steps[0].severity, Severity::Info);
}

#[test]
fn standby_counts_as_sleep() {
    let xml = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-Kernel-Power' Guid='{331c3b3a-2005-44c2-ac5e-77220c37d6b4}'/><EventID>507</EventID><Version>9</Version><TimeCreated SystemTime='2026-12-11T07:00:00Z'/></System><EventData><Data Name='EnergyDrain'>1200</Data><Data Name='ActiveResidencyInUs'>1000</Data><Data Name='DurationInUs'>28800000000</Data></EventData></Event>";
    let w = parse_standby(xml).unwrap();
    let woke = Utc.with_ymd_and_hms(2026, 12, 11, 7, 0, 0).unwrap();
    assert_eq!(w.woke.map(|t| t.with_timezone(&Utc)), Some(woke));
    assert_eq!(w.slept.map(|t| t.with_timezone(&Utc)), Some(woke - Duration::hours(8)));
    assert!(parse_standby(&xml.replace(">507<", ">506<")).is_none());
    assert!(parse_standby(&xml.replace("<Data Name='DurationInUs'>28800000000</Data>", "")).is_none());
    // A disconnect in the middle of standby isn't a drop.
    let mut r = reading(Some(connection(-50, 5180)), vec![]);
    r.disconnects = Some(vec![Disconnect {
        time: Some((woke - Duration::hours(3)).with_timezone(&Local)),
        code: Some(1),
        reason: String::new(),
    }]);
    r.wakes = Some(vec![w]);
    assert_eq!(titles(&wifi_drops(&r)), ["Nothing stood out"]);
}

#[test]
fn words_for_other_links_and_empty_channels() {
    let r = WifiReading {
        connected_by: Some(AdapterKind::Other),
        days: 7,
        ..Default::default()
    };
    assert!(wifi_drops(&r)[0].detail.starts_with("It is connected another way"));
    let mut nets = vec![WifiNetwork::new("Home".into(), "aa:aa:aa:00:00:01".into(), -50, 2437, true)];
    for i in 0..6 {
        nets.push(WifiNetwork::new(format!("N{i}"), format!("bb:{i}"), -45, 2437, true));
    }
    let steps = wifi_drops(&reading(Some(connection(-50, 2437)), nets));
    let busy = steps.iter().find(|s| s.title == "Channel 6 is busy around you").unwrap();
    assert!(busy.detail.contains("(no other networks on it)"), "{}", busy.detail);
}

#[test]
fn a_log_under_a_day_or_dated_ahead_is_no_clean_result() {
    let mut r = reading(Some(connection(-50, 5180)), vec![]);
    r.log_oldest = Some(Local::now() - Duration::minutes(10) - Duration::seconds(20));
    let steps = wifi_drops(&r);
    assert_eq!(
        titles(&steps),
        ["A full day of disconnects couldn't be checked; nothing else stood out"]
    );
    assert!(
        steps[0].detail.starts_with(
            "Windows' Wi-Fi log only goes back 10 minutes. Windows logged no Wi-Fi disconnects in the 10 minutes the Wi-Fi log goes back."
        ),
        "{}",
        steps[0].detail
    );
    // A clock set back leaves the oldest record in the future.
    r.log_oldest = Some(Local::now() + Duration::hours(2));
    let steps = wifi_drops(&r);
    assert_eq!(
        titles(&steps),
        [
            "The disconnects couldn't be checked; nothing else stood out",
            "Windows' Wi-Fi log has dates in the future"
        ]
    );
    // An earlier disconnect still shows how far back the log reaches.
    r.disconnects = Some(vec![disconnect(3 * 24 * 60, Some(1), "")]);
    assert_eq!(
        wifi_drops(&r)[1].title,
        "Wi-Fi disconnected once in the 3 days the Wi-Fi log goes back"
    );
}

#[test]
fn a_read_limit_is_said_as_such() {
    let mut r = reading(Some(connection(-50, 5180)), vec![]);
    r.disconnects = Some((0..5).map(|i| disconnect(10 + i, Some(1), "")).collect());
    r.read_limit = Some(5000);
    let steps = wifi_drops(&r);
    assert_eq!(steps[1].title, "Wi-Fi disconnected at least 5 times in the last 7 days");
    assert!(
        steps[1]
            .detail
            .ends_with("PC Tools read only the newest 5000 disconnects, so there were more.")
    );
}

#[test]
fn a_corrupt_standby_length_is_ignored() {
    let xml = "<Event><System><Provider Name='Microsoft-Windows-Kernel-Power'/><EventID>507</EventID><TimeCreated SystemTime='2026-12-11T07:00:00Z'/></System><EventData><Data Name='DurationInUs'>9000000000000000000</Data></EventData></Event>";
    assert!(parse_standby(xml).is_none());
    assert!(parse_standby(&xml.replace("9000000000000000000", "-5")).is_none());
}
