use super::*;

const REPORT: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<BatteryReport xmlns="http://schemas.microsoft.com/battery/2012">
  <Batteries>
    <Battery>
      <Id>5B10W51867</Id>
      <Manufacturer>LGC</Manufacturer>
      <SerialNumber>1234</SerialNumber>
      <Chemistry>LiP</Chemistry>
      <LongTerm>1</LongTerm>
      <DesignCapacity>57000</DesignCapacity>
      <FullChargeCapacity>43320</FullChargeCapacity>
      <CycleCount>412</CycleCount>
    </Battery>
  </Batteries>
  <RecentUsage>
    <UsageEntry Timestamp="2026-12-04T21:00:00" LocalTimestamp="2026-12-04T22:00:00" EntryType="Active" Ac="0" ChargeCapacity="40000" FullChargeCapacity="43320" />
    <UsageEntry Timestamp="2026-12-04T21:30:00" LocalTimestamp="2026-12-04T22:30:00" EntryType="ConnectedStandby" Ac="0" ChargeCapacity="39000" FullChargeCapacity="43320" />
    <UsageEntry Timestamp="2026-12-05T05:30:00" LocalTimestamp="2026-12-05T06:30:00" EntryType="Active" Ac="0" ChargeCapacity="31000" FullChargeCapacity="43320" />
    <UsageEntry Timestamp="2026-12-05T06:00:00" LocalTimestamp="2026-12-05T07:00:00" EntryType="Suspend" Ac="1" ChargeCapacity="31000" FullChargeCapacity="43320" />
    <UsageEntry Timestamp="2026-12-05T07:00:00" LocalTimestamp="2026-12-05T08:00:00" EntryType="Active" Ac="1" ChargeCapacity="35000" FullChargeCapacity="43320" />
    <UsageEntry Timestamp="2026-12-05T20:00:00" LocalTimestamp="2026-12-05T21:00:00" EntryType="ConnectedStandby" Ac="0" ChargeCapacity="30000" FullChargeCapacity="43320" />
    <UsageEntry Timestamp="2026-12-05T20:10:00" LocalTimestamp="2026-12-05T21:10:00" EntryType="Active" Ac="0" ChargeCapacity="29900" FullChargeCapacity="43320" />
  </RecentUsage>
</BatteryReport>"#;

#[test]
fn battery_report_batteries_and_drains() {
    let (batteries, usage) = parse_battery_report(REPORT);
    assert_eq!(batteries.len(), 1);
    let b = &batteries[0];
    assert_eq!((b.design_mwh, b.full_mwh, b.cycles), (57000, 43320, Some(412)));
    assert_eq!(b.health_percent().map(|h| h.round()), Some(76.0));
    assert_eq!(usage.len(), 7);

    // One overnight standby on battery; the sleep on AC and the 10-minute
    // nap don't count.
    let drains = sleep_drains(&usage);
    assert_eq!(drains.len(), 1);
    let d = &drains[0];
    assert!(d.standby);
    assert_eq!(d.hours, 8.0);
    assert!((d.percent - 8000.0 * 100.0 / 43320.0).abs() < 1e-9);
    assert!((d.per_hour - d.percent / 8.0).abs() < 1e-9);
}

#[test]
fn a_report_without_a_battery_is_empty() {
    let (b, u) = parse_battery_report("<BatteryReport><Batteries></Batteries></BatteryReport>");
    assert!(b.is_empty() && u.is_empty());
}

fn wake_event(source: &str, owner: &str) -> String {
    format!(
        r#"<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-Power-Troubleshooter'/><EventID>1</EventID><TimeCreated SystemTime='2026-12-05T05:30:02.0000000Z'/></System><EventData><Data Name='SleepTime'>2026-12-04T21:30:00.1000000Z</Data><Data Name='WakeTime'>2026-12-05T05:29:58.2000000Z</Data><Data Name='WakeSourceType'>5</Data><Data Name='WakeSourceText'>{source}</Data><Data Name='WakeTimerOwner'>{owner}</Data></EventData></Event>"#
    )
}

#[test]
fn wake_events() {
    let w = parse_wake(&wake_event("Power Button", "")).unwrap();
    assert_eq!(
        (w.kind, w.source.as_str(), w.timer.as_deref()),
        (WakeKind::Button, "Power Button", None)
    );
    assert!(w.slept.is_some() && w.woke.is_some());

    let w = parse_wake(&wake_event("Device -HID-compliant mouse", "")).unwrap();
    assert_eq!((w.kind, w.source.as_str()), (WakeKind::Device, "HID-compliant mouse"));

    let w = parse_wake(&wake_event(
        "Timer - Windows will execute 'NT TASK\\Microsoft\\Windows\\UpdateOrchestrator\\Reboot'",
        r"\Device\HarddiskVolume3\Windows\System32\svchost.exe (SystemEventsBroker)",
    ))
    .unwrap();
    assert_eq!(w.kind, WakeKind::Timer);
    assert!(w.timer.unwrap().contains("SystemEventsBroker"));

    assert_eq!(parse_wake("<Event><System><EventID>42</EventID></System></Event>"), None);
}

#[test]
fn power_requests() {
    let out = "DISPLAY:\r\nNone.\r\n\r\nSYSTEM:\r\n[DRIVER] Realtek High Definition Audio (HDAUDIO\\FUNC_01&VEN_10EC)\r\nAn audio stream is currently in use.\r\n\r\nAWAYMODE:\r\nNone.\r\n\r\nEXECUTION:\r\n[PROCESS] \\Device\\HarddiskVolume3\\Program Files\\Google\\Chrome\\Application\\chrome.exe\r\nPlaying audio\r\n\r\nPERFBOOST:\r\nNone.\r\n\r\nACTIVELOCKSCREEN:\r\nNone.\r\n";
    let b = parse_requests(out);
    assert_eq!(b.len(), 2);
    assert_eq!((b[0].keeps.as_str(), b[0].kind.as_str()), ("SYSTEM", "DRIVER"));
    assert_eq!(b[0].reason, "An audio stream is currently in use.");
    assert_eq!(
        (b[1].keeps.as_str(), b[1].name.as_str(), b[1].reason.as_str()),
        ("EXECUTION", "chrome.exe", "Playing audio")
    );
    // Another language's "None." changes nothing.
    assert!(parse_requests("DISPLAY:\nKeine.\n\nSYSTEM:\nNincs.\n").is_empty());
}

#[test]
fn wake_timer_list() {
    let out = "Timer set by [SERVICE] \\Device\\HarddiskVolume3\\Windows\\System32\\svchost.exe (SystemEventsBroker) expires at 03:12:40 on 09.12.2026.\r\n  Reason: Windows will execute 'NT TASK\\Microsoft\\Windows\\UpdateOrchestrator\\Universal Orchestrator Start' scheduled task that requested waking the computer.\r\n";
    let t = parse_wake_timers(out);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].owner, "SystemEventsBroker");
    assert_eq!(
        t[0].task.as_deref(),
        Some("NT TASK\\Microsoft\\Windows\\UpdateOrchestrator\\Universal Orchestrator Start")
    );
    assert!(parse_wake_timers("There are no active wake timers in the system.").is_empty());
}

#[test]
fn findings_name_the_drain_the_wear_and_the_timer() {
    let (batteries, usage) = parse_battery_report(REPORT);
    let timer = parse_wake(&wake_event("Timer", "SystemEventsBroker")).unwrap();
    let r = SleepReport {
        batteries,
        drains: sleep_drains(&usage),
        wakes: vec![timer.clone(), timer.clone(), timer],
        blockers: Some(parse_requests("EXECUTION:\n[PROCESS] C:\\x\\obs64.exe\nRecording\n")),
        ..Default::default()
    };
    let f = r.findings();
    let titles: Vec<&str> = f.iter().map(|f| f.title.as_str()).collect();
    assert!(
        titles.iter().any(|t| t.starts_with("Sleep costs 2.3% of the battery per hour")),
        "{titles:?}"
    );
    assert!(titles.iter().any(|t| t.contains("76%")), "{titles:?}");
    assert!(
        titles.contains(&"A timer set by SystemEventsBroker woke the PC 3 times"),
        "{titles:?}"
    );
    assert!(titles.contains(&"obs64.exe keeps the PC from sleeping"), "{titles:?}");
    // Worst first.
    assert!(f.windows(2).all(|w| w[0].severity >= w[1].severity));
}
