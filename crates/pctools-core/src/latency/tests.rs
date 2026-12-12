use super::*;

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A small deterministic generator, so the general properties below are
/// checked over many sample sets without a test crate.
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

/// One wake-up a millisecond for `secs` seconds, late by `late(i)` µs.
fn wakes(secs: u32, late: impl Fn(u32) -> u32) -> Vec<Sample> {
    (0..secs * 1000)
        .map(|i| Sample {
            at_ms: i,
            late_us: late(i),
        })
        .collect()
}

fn cpu(group: u16, number: u16) -> Cpu {
    Cpu { group, number }
}

fn reading(c: Cpu, dpc: f64, interrupt: f64, performance: f64, rated: f64, limit: f64) -> CpuReading {
    CpuReading {
        cpu: c,
        dpc: Some(dpc),
        interrupt: Some(interrupt),
        performance: Some(performance),
        rated_mhz: Some(rated),
        limit: Some(limit),
    }
}

/// A quiet desktop second: 8 processors, a little driver time, boosting.
fn quiet_second() -> Second {
    let r: Vec<CpuReading> = (0..8).map(|n| reading(cpu(0, n), 0.1, 0.05, 120.0, 3600.0, 100.0)).collect();
    summarize(&r, Some(2.0))
}

fn report(lateness: Option<Lateness>, seconds: Vec<Second>) -> LatencyReport {
    LatencyReport {
        planned_secs: 15,
        measured_ms: 15_000,
        lateness,
        seconds,
        processors: Some(8),
        power: Power {
            plan: Some(Plan::Balanced),
            max_state: Some(100),
            min_state: Some(5),
            on_battery: Some(false),
            energy_saver: Some(false),
        },
        firmware_limits: Some(FirmwareLimits::default()),
        ..Default::default()
    }
}

fn titles(r: &LatencyReport) -> Vec<String> {
    r.findings().into_iter().map(|f| f.title).collect()
}

fn has(r: &LatencyReport, help: &str) -> Option<Severity> {
    r.findings().into_iter().find(|f| f.help == help).map(|f| f.severity)
}

#[test]
fn processor_instances() {
    assert_eq!(cpu_instance(utf16("0,3")), Some(cpu(0, 3)));
    assert_eq!(cpu_instance(utf16("1,63")), Some(cpu(1, 63)));
    for total in [
        "_Total", "0,_Total", "1,_Total", "", ",", "0,", ",3", "3", "0,3,1", "a,b", "0, 3", "70000,1",
    ] {
        assert_eq!(cpu_instance(utf16(total)), None, "{total:?}");
    }
    assert_eq!(cpu(0, 7).label(), "7");
    assert_eq!(cpu(1, 7).label(), "1,7");
}

#[test]
fn a_clean_pc() {
    let l = Lateness::from_samples(&wakes(15, |i| 60 + i % 90), 15_000, 15).unwrap();
    assert_eq!(l.wakes, 15_000);
    assert_eq!(l.max_us, 149);
    assert_eq!(l.severity(), Severity::Good);
    assert_eq!(l.per_second_us.len(), 15);
    let r = report(Some(l), vec![quiet_second(); 15]);
    assert_eq!(r.verdict(), "The test program woke on time; nothing slowed the processor down.");
    let f = r.findings();
    assert_eq!(f[0].severity, Severity::Good, "{:?}", titles(&r));
    assert_eq!(f[0].title, "The test program woke on time: at most 0.1 ms late");
    assert!(f.iter().all(|f| f.severity == Severity::Good), "{:?}", titles(&r));
}

#[test]
fn dpc_spikes_hold_programs_up() {
    // A Wi-Fi driver every few seconds: 14 ms late, and processor 2 busy in drivers then.
    let l = Lateness::from_samples(&wakes(15, |i| if i % 4000 == 3500 { 14_000 } else { 80 }), 15_000, 15).unwrap();
    assert_eq!(
        (l.max_us, l.max_second, l.over_default_block, l.over_small_block),
        (14_000, 4, 3, 3)
    );
    let mut seconds = vec![quiet_second(); 15];
    let busy: Vec<CpuReading> = (0..8)
        .map(|n| {
            reading(
                cpu(0, n),
                if n == 2 { 9.5 } else { 0.1 },
                if n == 2 { 1.0 } else { 0.0 },
                110.0,
                3600.0,
                100.0,
            )
        })
        .collect();
    seconds[3] = summarize(&busy, None);
    let r = report(Some(l), seconds);
    assert_eq!(
        r.verdict(),
        "Programs were held up for as long as 14 ms, long enough that sound can crackle; nothing slowed the processor down."
    );
    let f = r.findings();
    assert_eq!(f[0].severity, Severity::Bad);
    assert_eq!(f[0].title, "Programs were held up for as long as 14 ms");
    assert!(
        f[0].detail.contains("more than 10 ms late 3 times, the worst in second 4"),
        "{}",
        f[0].detail
    );
    assert!(
        f[0].detail.contains("processor 2 spent 10.5% of its time in drivers"),
        "{}",
        f[0].detail
    );
    assert_eq!(r.busiest_drivers().map(|(i, d)| (i, d.cpu)), Some((3, cpu(0, 2))));
}

#[test]
fn a_throttled_laptop() {
    let hot: Vec<CpuReading> = (0..8).map(|n| reading(cpu(0, n), 0.2, 0.1, 55.0, 2800.0, 60.0)).collect();
    let mut seconds = vec![quiet_second(); 5];
    seconds.extend(vec![summarize(&hot, Some(0.0)); 10]);
    let mut r = report(Some(Lateness::from_samples(&wakes(15, |_| 200), 15_000, 15).unwrap()), seconds);
    r.power.on_battery = Some(true);
    r.firmware_limits = Some(FirmwareLimits {
        reports: 24,
        processors: 8,
        last: None,
        longest_secs: Some(5400),
    });
    assert_eq!(r.lowest_limit(), Some((60.0, 10, 15)));
    let f = r.findings();
    let limit = f.iter().find(|f| f.help == "latency/speed-limit").unwrap();
    assert_eq!(limit.severity, Severity::Caution);
    assert_eq!(limit.title, "The processor was held to 60% of its rated speed in 10 of 15 seconds");
    assert!(limit.detail.contains("usually heat"));
    let fw = f.iter().find(|f| f.help == "latency/firmware-limit").unwrap();
    assert_eq!(fw.title, "The firmware held the processor below full speed in the last 7 days");
    assert!(
        fw.detail
            .starts_with("Windows logged it 24 times for 8 processors, the longest stretch 90 minutes, the last on an unknown date."),
        "{}",
        fw.detail
    );
    assert!(f.iter().any(|f| f.title == "Running on battery"));
    assert_eq!(
        r.verdict(),
        "The test program woke on time; the processor was held to 60% of its rated speed in 10 of 15 seconds."
    );
    // The plan's own cap is named as part of the reason.
    r.power.max_state = Some(70);
    let f = r.findings();
    assert!(
        f.iter()
            .any(|f| f.title == "The power plan lets the processor reach only 70% of its speed")
    );
    assert!(
        f.iter()
            .find(|f| f.help == "latency/speed-limit")
            .unwrap()
            .detail
            .contains("allows only 70%")
    );
}

#[test]
fn a_virtual_machine() {
    assert_eq!(virtual_machine("Microsoft Corporation", "Virtual Machine"), Some("Hyper-V"));
    assert_eq!(virtual_machine("VMware, Inc.", "VMware7,1"), Some("VMware"));
    assert_eq!(virtual_machine("innotek GmbH", "VirtualBox"), Some("VirtualBox"));
    assert_eq!(virtual_machine("QEMU", "Standard PC (Q35 + ICH9, 2009)"), Some("QEMU"));
    assert_eq!(
        virtual_machine("Parallels Software International Inc.", "Parallels Virtual Platform"),
        Some("Parallels")
    );
    assert_eq!(virtual_machine("Xen", "HVM domU"), Some("Xen"));
    // Real PCs, including Microsoft's own.
    assert_eq!(virtual_machine("Microsoft Corporation", "Surface Laptop 5"), None);
    assert_eq!(virtual_machine("LENOVO", "20XW0026GE"), None);
    assert_eq!(virtual_machine("", ""), None);

    let limited: Vec<CpuReading> = (0..2).map(|n| reading(cpu(0, n), 1.0, 0.5, 100.0, 2600.0, 50.0)).collect();
    let mut r = report(
        Some(Lateness::from_samples(&wakes(15, |_| 4000), 15_000, 15).unwrap()),
        vec![summarize(&limited, None); 15],
    );
    r.virtual_machine = Some("Hyper-V".into());
    let f = r.findings();
    assert!(f.iter().any(|f| f.title == "This is a virtual machine (Hyper-V)"));
    // A virtual processor's speed limit says nothing about hardware.
    assert!(f.iter().all(|f| f.help != "latency/speed-limit"));
    assert_eq!(f[0].severity, Severity::Caution);
}

#[test]
fn missing_readings() {
    // A processor whose counters went backwards gets no reading from
    // Windows; the others still count.
    let r = vec![
        CpuReading {
            cpu: cpu(0, 0),
            ..Default::default()
        },
        reading(cpu(0, 1), 3.0, 1.0, 90.0, 3000.0, 100.0),
        CpuReading {
            cpu: cpu(0, 2),
            dpc: Some(f64::NAN),
            interrupt: Some(-4.0),
            performance: Some(f64::INFINITY),
            rated_mhz: Some(-1.0),
            limit: None,
        },
        CpuReading {
            cpu: cpu(0, 3),
            performance: Some(80.0),
            rated_mhz: None,
            ..Default::default()
        },
    ];
    let s = summarize(&r, Some(f64::NAN));
    assert_eq!(s.processors, 2);
    assert_eq!(s.drivers.map(|d| d.cpu), Some(cpu(0, 1)));
    assert_eq!(s.speed_percent, Some(85.0));
    // Only processor 1 has a rated speed to turn into MHz.
    assert_eq!(s.mhz, Some(2700.0));
    assert_eq!(s.limit_percent, Some(100.0));
    assert_eq!(s.page_reads, None);

    let none = summarize(&[], None);
    assert_eq!(none, Second::default());
    let r = report(None, vec![none; 3]);
    assert_eq!(r.speed(), None);
    assert_eq!(r.lowest_limit(), None);
    assert_eq!(r.page_reads(), None);
    assert_eq!(r.busiest_drivers(), None);
    assert!(r.findings().is_empty(), "{:?}", titles(&r));
    assert_eq!(r.verdict(), "Nothing was measured.");
    let empty = LatencyReport::default();
    assert_eq!(empty.verdict(), "Nothing was measured.");
    assert!(empty.findings().is_empty());
}

#[test]
fn percents_are_kept_within_0_to_100() {
    let s = summarize(&[reading(cpu(0, 0), 140.0, -3.0, 250.0, 2000.0, 130.0)], None);
    let d = s.drivers.unwrap();
    assert_eq!((d.dpc, d.interrupt), (100.0, 0.0));
    assert_eq!(s.limit_percent, Some(100.0));
    // Speed above rated is real: a processor boosting.
    assert_eq!(s.speed_percent, Some(250.0));
    assert_eq!(s.mhz, Some(5000.0));
}

#[test]
fn a_stopped_measurement() {
    // Stopped 400 ms in: no whole second of counters yet.
    let l = Lateness::from_samples(&wakes(1, |_| 300)[..400], 400, 15);
    let mut r = report(l, Vec::new());
    r.measured_ms = 400;
    r.stopped = true;
    assert_eq!(r.lateness.as_ref().map(|l| l.per_second_us.len()), Some(1));
    assert_eq!(
        r.verdict(),
        "The test program woke on time; whether the processor was slowed down couldn't be read."
    );
    // Stopped before the first wake-up.
    assert_eq!(Lateness::from_samples(&[], 0, 15), None);
    let r = LatencyReport {
        stopped: true,
        measured_ms: 2,
        ..Default::default()
    };
    assert_eq!(r.verdict(), "Nothing was measured.");
    // Stopped after six seconds of fifteen.
    let mut r = report(Lateness::from_samples(&wakes(6, |_| 3000), 6000, 15), vec![quiet_second(); 6]);
    r.stopped = true;
    r.measured_ms = 6000;
    assert!(r.verdict().starts_with("Programs were held up for as long as 3.0 ms"));
}

#[test]
fn a_single_wake_up() {
    let l = Lateness::from_samples(&[Sample { at_ms: 0, late_us: 700 }], 1, 15).unwrap();
    assert_eq!((l.wakes, l.median_us, l.p99_us, l.max_us), (1, 700, 700, 700));
    assert_eq!(l.per_second_us, vec![700]);
    // A zero-length measurement still has one slot, not none.
    let l = Lateness::from_samples(&[Sample { at_ms: 0, late_us: 5 }], 0, 15).unwrap();
    assert_eq!(l.per_second_us, vec![5]);
}

#[test]
fn timing_saturates_and_ignores_the_wall_clock() {
    // Times are offsets from a monotonic start, never the wall clock, so
    // a clock step can't reach them; huge values saturate.
    let s = Sample::new(Duration::from_secs(60 * 86_400), Duration::from_secs(3 * 3600));
    assert_eq!((s.at_ms, s.late_us), (u32::MAX, u32::MAX));
    let s = Sample::new(Duration::from_millis(1500), Duration::from_micros(250));
    assert_eq!((s.at_ms, s.late_us), (1500, 250));
    // A timestamp past the end of the test lands in the last second
    // instead of growing the list.
    let l = Lateness::from_samples(
        &[
            Sample { at_ms: 200, late_us: 10 },
            Sample {
                at_ms: u32::MAX,
                late_us: 90,
            },
        ],
        2000,
        15,
    )
    .unwrap();
    assert_eq!(l.per_second_us, vec![10, 90]);
    // Order doesn't matter.
    let mut shuffled = wakes(3, |i| (i * 7919) % 1000);
    let in_order = Lateness::from_samples(&shuffled, 3000, 3).unwrap();
    shuffled.reverse();
    assert_eq!(Lateness::from_samples(&shuffled, 3000, 3).unwrap(), in_order);
}

#[test]
fn one_processor_and_128_in_two_groups() {
    let one = summarize(&[reading(cpu(0, 0), 0.5, 0.2, 100.0, 1800.0, 100.0)], None);
    assert_eq!(one.processors, 1);
    assert_eq!(one.drivers.map(|d| d.cpu), Some(cpu(0, 0)));

    let many: Vec<CpuReading> = (0..128u16)
        .map(|i| {
            let c = cpu(i / 64, i % 64);
            let busy = c == cpu(1, 5);
            reading(c, if busy { 6.0 } else { 0.2 }, 0.1, 100.0, 2400.0, 100.0)
        })
        .collect();
    let s = summarize(&many, None);
    assert_eq!(s.processors, 128);
    assert_eq!(s.drivers.map(|d| d.cpu.label()), Some("1,5".to_string()));
    let mut r = report(None, vec![s; 4]);
    r.processors = Some(128);
    assert!(r.findings().iter().all(|f| !f.title.starts_with("Only")));
    // Only the first group answered.
    let s = summarize(&many[..64], None);
    let r = LatencyReport {
        processors: Some(128),
        ..report(None, vec![s])
    };
    assert!(titles(&r).contains(&"Only 64 of 128 processors could be read".to_string()));
}

#[test]
fn hybrid_cores_average_their_own_speeds() {
    // 4 P-cores rated 3000 MHz boosting to 150%, 8 E-cores rated 2000 MHz at 100%.
    let mut r: Vec<CpuReading> = (0..4).map(|n| reading(cpu(0, n), 0.0, 0.0, 150.0, 3000.0, 100.0)).collect();
    r.extend((4..12).map(|n| reading(cpu(0, n), 0.0, 0.0, 100.0, 2000.0, 100.0)));
    let s = summarize(&r, None);
    let expect_mhz = (4.0 * 4500.0 + 8.0 * 2000.0) / 12.0;
    assert!((s.mhz.unwrap() - expect_mhz).abs() < 1e-9);
    assert!((s.speed_percent.unwrap() - (4.0 * 150.0 + 8.0 * 100.0) / 12.0).abs() < 1e-9);
    // One E-core limited: the lowest limit is the one reported.
    r[7].limit = Some(85.0);
    assert_eq!(summarize(&r, None).limit_percent, Some(85.0));
}

#[test]
fn threshold_boundaries() {
    let at = |late: u32| Lateness::from_samples(&[Sample { at_ms: 0, late_us: late }], 1000, 1).unwrap();
    assert_eq!(SMALL_BLOCK_US, 2666);
    assert_eq!(at(SMALL_BLOCK_US).severity(), Severity::Good);
    assert_eq!(at(SMALL_BLOCK_US + 1).severity(), Severity::Caution);
    assert_eq!(at(DEFAULT_BLOCK_US).severity(), Severity::Caution);
    assert_eq!(at(DEFAULT_BLOCK_US + 1).severity(), Severity::Bad);
    assert_eq!(
        [
            0,
            SMALL_BLOCK_US,
            SMALL_BLOCK_US + 1,
            DEFAULT_BLOCK_US,
            DEFAULT_BLOCK_US + 1,
            u32::MAX
        ]
        .map(delay_severity),
        [
            Severity::Good,
            Severity::Good,
            Severity::Caution,
            Severity::Caution,
            Severity::Bad,
            Severity::Bad
        ]
    );
    assert_eq!(
        [stretch(119), stretch(120), stretch(7199), stretch(7200)],
        ["119 seconds", "2 minutes", "120 minutes", "2 hours"]
    );
    assert_eq!(
        (at(SMALL_BLOCK_US).over_small_block, at(SMALL_BLOCK_US + 1).over_small_block),
        (0, 1)
    );
    assert_eq!(
        (at(DEFAULT_BLOCK_US).over_default_block, at(DEFAULT_BLOCK_US + 1).over_default_block),
        (0, 1)
    );

    let limit = |l: f64| {
        let s = summarize(&[reading(cpu(0, 0), 0.0, 0.0, 100.0, 3000.0, l)], None);
        has(&report(None, vec![s]), "latency/speed-limit")
    };
    assert_eq!(limit(100.0), None);
    assert_eq!(limit(FULL_SPEED), None);
    assert_eq!(limit(99.4), Some(Severity::Info));
    assert_eq!(limit(LIMIT_CAUTION), Some(Severity::Info));
    assert_eq!(limit(89.9), Some(Severity::Caution));

    let plan = |m: u32| {
        let mut r = report(None, vec![quiet_second()]);
        r.power.max_state = Some(m);
        r.findings().into_iter().any(|f| f.title.starts_with("The power plan lets"))
    };
    assert!(!plan(100));
    assert!(plan(99));

    let firmware = |n: usize| {
        let mut r = report(None, vec![quiet_second()]);
        r.firmware_limits = Some(FirmwareLimits {
            reports: n,
            ..Default::default()
        });
        has(&r, "latency/firmware-limit")
    };
    assert_eq!(firmware(0), None);
    assert_eq!(firmware(1), Some(Severity::Info));

    let memory = |used: u64| {
        let mut r = report(None, vec![quiet_second()]);
        r.memory = Some(Memory {
            commit_used: used,
            commit_limit: 1000,
            ..Default::default()
        });
        has(&r, "memory/commit")
    };
    assert_eq!(memory(899), None);
    assert_eq!(memory(900), Some(Severity::Caution));
}

#[test]
fn power_settings() {
    let mut r = report(None, vec![quiet_second()]);
    assert!(r.findings().iter().all(|f| f.help != "latency/power"));
    r.power.plan = Some(Plan::PowerSaver);
    r.power.energy_saver = Some(true);
    let t = titles(&r);
    assert!(t.contains(&"The Power saver plan is on".to_string()), "{t:?}");
    assert!(t.contains(&"Energy saver is on".to_string()), "{t:?}");
    // Information, not a slowdown on their own.
    assert_eq!(
        r.verdict(),
        "How late programs woke couldn't be measured; nothing slowed the processor down."
    );
    assert_eq!(Plan::Other("Gaming".into()).label(), "Gaming");
    assert_eq!(Plan::HighPerformance.label(), "High performance");
}

#[test]
fn firmware_limit_events() {
    let event = |id: u32, number: u32, secs: &str, time: &str| {
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-Kernel-Processor-Power' Guid='{{0f67e49f-fe51-4e9f-b490-6f2948cc6027}}'/><EventID>{id}</EventID><Version>0</Version><Level>3</Level><TimeCreated SystemTime='{time}'/></System><EventData><Data Name='Group'>0</Data><Data Name='Number'>{number}</Data><Data Name='CapDurationInSeconds'>{secs}</Data><Data Name='PpcChanges'>0</Data><Data Name='TpcChanges'>1</Data></EventData></Event>"
        )
    };
    // One slowdown on two processors, reported once each, then again.
    let events = vec![
        event(37, 0, "62", "2026-12-10T08:00:00.0000000Z"),
        event(37, 1, "62", "2026-12-10T08:00:00.0010000Z"),
        event(37, 0, "3600", "2026-12-11T09:30:00.0000000Z"),
        event(37, 1, "", "2026-12-09T09:30:00.0000000Z"),
        event(55, 2, "1", "2026-12-11T10:00:00.0000000Z"),
    ];
    let f = FirmwareLimits::from_events(&events);
    assert_eq!((f.reports, f.processors, f.longest_secs), (4, 2, Some(3600)));
    assert_eq!(
        f.last.map(|t| t.with_timezone(&chrono::Utc).to_rfc3339()),
        Some("2026-12-11T09:30:00+00:00".into())
    );
    // The same id from another provider is not it.
    assert_eq!(
        parse_firmware_limit(&event(37, 0, "5", "x").replace("Kernel-Processor-Power", "Other")),
        None
    );
    // A processor number that can't be one doesn't count as a report.
    assert_eq!(parse_firmware_limit(&event(37, 70_000, "5", "x")), None);
    assert_eq!(FirmwareLimits::from_events(&[]), FirmwareLimits::default());
}

#[test]
fn page_reads_and_speed_over_the_test() {
    let s = |reads: f64, perf: f64| summarize(&[reading(cpu(0, 0), 0.0, 0.0, perf, 2000.0, 100.0)], Some(reads));
    let r = report(None, vec![s(10.0, 80.0), s(30.0, 120.0), Second::default()]);
    assert_eq!(r.page_reads(), Some((20.0, 30.0)));
    assert_eq!(r.speed(), Some((100.0, Some(2000.0))));
    assert_eq!(r.processors_read(), 1);
}

#[test]
fn every_finding_has_a_help_page_and_worst_comes_first() {
    let l = Lateness::from_samples(&wakes(15, |i| if i == 5000 { 30_000 } else { 100 }), 15_000, 15).unwrap();
    let hot: Vec<CpuReading> = (0..4).map(|n| reading(cpu(0, n), 2.0, 1.0, 60.0, 2000.0, 70.0)).collect();
    let r = LatencyReport {
        lateness: Some(l),
        seconds: vec![summarize(&hot, Some(5.0)); 15],
        processors: Some(8),
        power: Power {
            plan: Some(Plan::PowerSaver),
            max_state: Some(80),
            min_state: Some(5),
            on_battery: Some(true),
            energy_saver: Some(true),
        },
        firmware_limits: Some(FirmwareLimits {
            reports: 2,
            processors: 0,
            last: None,
            longest_secs: None,
        }),
        memory: Some(Memory {
            commit_used: 95,
            commit_limit: 100,
            ..Default::default()
        }),
        virtual_machine: Some("VMware".into()),
        ..Default::default()
    };
    let f = r.findings();
    assert!(f.len() >= 8, "{:?}", titles(&r));
    for x in &f {
        assert!(crate::help::topic(x.help).is_some(), "{}", x.help);
        assert!(!x.title.contains('!') && !x.detail.contains('!'), "{}", x.title);
    }
    assert!(f.windows(2).all(|w| w[0].severity >= w[1].severity));
    assert_eq!(f[0].severity, Severity::Bad);
}

/// General properties over many generated measurements.
#[test]
fn properties_hold_for_generated_measurements() {
    let mut g = Lcg(0x5EED);
    for round in 0..300 {
        let n = 1 + g.below(3000) as usize;
        let measured_ms = u64::from(g.below(20_000));
        let planned = 1 + g.below(20);
        let samples: Vec<Sample> = (0..n)
            .map(|_| Sample {
                at_ms: g.below(measured_ms as u32 + 500),
                late_us: if g.below(50) == 0 { g.below(40_000) } else { g.below(900) },
            })
            .collect();
        let l = Lateness::from_samples(&samples, measured_ms, planned).unwrap();
        assert!(l.median_us <= l.p99_us && l.p99_us <= l.max_us, "round {round}");
        assert_eq!(l.max_us, samples.iter().map(|s| s.late_us).max().unwrap());
        assert_eq!(l.per_second_us.iter().copied().max(), Some(l.max_us));
        assert_eq!(
            l.per_second_us.len() as u64,
            measured_ms.div_ceil(1000).min(u64::from(planned)).max(1)
        );
        assert!(l.max_second >= 1 && l.max_second as usize <= l.per_second_us.len());
        assert!(l.over_default_block <= l.over_small_block && l.over_small_block <= l.wakes);
        // Percentiles never fall as p rises.
        let mut sorted: Vec<u32> = samples.iter().map(|s| s.late_us).collect();
        sorted.sort_unstable();
        let mut last = 0;
        for p in (1..=100).map(|p| f64::from(p) / 100.0) {
            let v = percentile(&sorted, p);
            assert!(v >= last);
            last = v;
        }

        let cpus = 1 + g.below(130) as u16;
        let readings: Vec<CpuReading> = (0..cpus)
            .map(|i| CpuReading {
                cpu: cpu(i / 64, i % 64),
                dpc: (g.below(10) > 0).then(|| f64::from(g.below(3000)) / 10.0 - 20.0),
                interrupt: (g.below(10) > 0).then(|| f64::from(g.below(1200)) / 10.0),
                performance: (g.below(10) > 0).then(|| f64::from(g.below(4000)) / 10.0),
                rated_mhz: (g.below(10) > 0).then(|| f64::from(g.below(5000))),
                limit: (g.below(10) > 0).then(|| f64::from(g.below(1100)) / 10.0),
            })
            .collect();
        let s = summarize(&readings, None);
        assert!(s.processors <= u32::from(cpus));
        if let Some(d) = s.drivers {
            assert!((0.0..=100.0).contains(&d.dpc) && (0.0..=100.0).contains(&d.interrupt));
            assert!((d.total() - (d.dpc + d.interrupt)).abs() < 1e-12);
            // It really is the busiest processor.
            for r in &readings {
                let t = share(r.dpc).unwrap_or(0.0) + share(r.interrupt).unwrap_or(0.0);
                assert!(t <= d.total() + 1e-9);
            }
        }
        if let Some(l) = s.limit_percent {
            assert!((0.0..=100.0).contains(&l));
        }

        let r = report(Some(l), vec![s; 1 + g.below(15) as usize]);
        let f = r.findings();
        assert!(f.windows(2).all(|w| w[0].severity >= w[1].severity));
        let mut seen: Vec<&str> = f.iter().map(|f| f.title.as_str()).collect();
        seen.sort_unstable();
        let before = seen.len();
        seen.dedup();
        assert_eq!(before, seen.len(), "a finding appears twice: {:?}", titles(&r));
        assert!(f.iter().all(|x| crate::help::topic(x.help).is_some()));
        assert!(!r.verdict().is_empty());
    }
}

#[test]
fn facts_describe_what_was_read() {
    let l = Lateness::from_samples(&wakes(15, |i| if i == 3500 { 14_000 } else { 80 }), 15_000, 15).unwrap();
    let mut r = report(Some(l), vec![quiet_second(); 15]);
    r.memory = Some(Memory {
        total: 16 << 30,
        available: 8 << 30,
        commit_used: 10 << 30,
        commit_limit: 20 << 30,
        ..Default::default()
    });
    let facts = r.facts();
    let get = |k: &str| facts.iter().find(|(l, _)| *l == k).map(|(_, v)| v.clone()).unwrap_or_default();
    assert_eq!(get("Measured for"), "15 s");
    assert_eq!(get("Wake-ups"), "15000, half under 0.1 ms late, 99% under 0.1 ms");
    assert_eq!(get("Longest delay"), "14 ms, in second 4");
    assert_eq!(get("Time in drivers"), "at most 0.2% of processor 0, in second 1");
    assert_eq!(get("Processor speed"), "120% of rated on average, about 4320 MHz");
    assert_eq!(get("Speed limit"), "none");
    assert_eq!(get("Power plan"), "Balanced, processor 5% to 100% (main setting)");
    assert_eq!(get("Running on"), "mains, energy saver off");
    assert_eq!(get("Firmware limits, 7 days"), "none");
    r.firmware_limits = Some(FirmwareLimits {
        reports: 16,
        processors: 8,
        ..Default::default()
    });
    assert_eq!(
        r.facts().into_iter().find(|(l, _)| *l == "Firmware limits, 7 days").map(|(_, v)| v),
        Some("16 reports, 8 processors".to_string())
    );
    assert_eq!(get("Memory read from disk"), "2 a second on average, at most 2");
    assert_eq!(get("Processors read"), "8 of 8");
    assert_eq!(get("Memory in use"), "8.0 GB of 16.0 GB");
    assert_eq!(get("Promised to programs"), "10.0 GB of 20.0 GB");
    // Short enough for the narrowest window's fact column.
    assert!(facts.iter().all(|(_, v)| v.len() <= 56), "{facts:?}");

    // Stopped, nothing read, in a virtual machine: every row says so.
    let r = LatencyReport {
        planned_secs: 15,
        measured_ms: 2400,
        stopped: true,
        virtual_machine: Some("Hyper-V".into()),
        ..Default::default()
    };
    let facts = r.facts();
    let get = |k: &str| facts.iter().find(|(l, _)| *l == k).map(|(_, v)| v.clone());
    assert_eq!(get("Measured for").as_deref(), Some("2.4 of 15 s, stopped early"));
    assert_eq!(get("Wake-ups").as_deref(), Some("not measured"));
    assert_eq!(get("Longest delay"), None);
    assert_eq!(get("Time in drivers").as_deref(), Some("not measured"));
    assert_eq!(get("Processor speed"), None);
    assert_eq!(get("Power plan").as_deref(), Some("unknown"));
    assert_eq!(get("Running on").as_deref(), Some("unknown"));
    assert_eq!(get("Processors read").as_deref(), Some("0"));
}

fn limited_second(limit: Option<f64>) -> Second {
    let mut s = quiet_second();
    s.limit_percent = limit;
    s
}

#[test]
fn past_events_and_plan_settings_are_not_measured_slowdowns() {
    let clean = || Lateness::from_samples(&wakes(15, |_| 100), 15_000, 15);
    let mut r = report(clean(), vec![quiet_second(); 15]);
    r.firmware_limits = Some(FirmwareLimits {
        reports: 1,
        ..Default::default()
    });
    assert!(!r.verdict().contains("full speed"), "{}", r.verdict());
    let mut r = report(clean(), vec![quiet_second(); 15]);
    r.power.max_state = Some(99);
    assert!(!r.verdict().contains("full speed"), "{}", r.verdict());
}

#[test]
fn a_virtual_machine_verdict_says_nothing_about_speed() {
    let mut r = report(
        Lateness::from_samples(&wakes(15, |_| 100), 15_000, 15),
        vec![limited_second(None); 15],
    );
    r.virtual_machine = Some("Hyper-V".into());
    assert!(!r.verdict().contains("slowed"), "{}", r.verdict());
    r.lateness = None;
    assert!(!r.verdict().contains("slowed"), "{}", r.verdict());
}

#[test]
fn firmware_history_is_a_possible_cause() {
    let mut r = report(None, vec![quiet_second()]);
    r.firmware_limits = Some(FirmwareLimits {
        reports: 1,
        processors: 1,
        last: None,
        longest_secs: Some(0),
    });
    let f = r.findings().into_iter().find(|f| f.help == "latency/firmware-limit").unwrap();
    assert_eq!(f.severity, Severity::Info);
    assert!(!f.detail.contains("0 seconds"), "{}", f.detail);
    assert!(f.detail.contains("usually") && f.detail.contains("power settings"), "{}", f.detail);
}

#[test]
fn a_small_limit_is_reported_not_judged_and_counted_over_seconds_read() {
    let mut seconds = vec![limited_second(Some(100.0)); 13];
    seconds.push(limited_second(Some(99.0)));
    seconds.push(Second::default());
    let r = report(None, seconds);
    let f = r.findings().into_iter().find(|f| f.help == "latency/speed-limit").unwrap();
    assert_eq!(f.severity, Severity::Info);
    assert!(f.title.ends_with("in 1 of 14 seconds"), "{}", f.title);
}

#[test]
fn a_run_that_ends_a_moment_late_has_no_extra_second() {
    // 15 s asked for; the threads join 4 ms later, and the last wake-up
    // was asked for at 14.999 s and came at 15.000 s.
    let samples: Vec<Sample> = (0..=15_000)
        .map(|i| Sample {
            at_ms: i,
            late_us: if i == 15_000 { 900 } else { 100 },
        })
        .collect();
    let l = Lateness::from_samples(&samples, 15_004, 15).unwrap();
    assert_eq!(l.per_second_us.len(), 15);
    assert_eq!((l.max_us, l.max_second, l.per_second_us[14]), (900, 15, 900));
    let r = report(Some(l), vec![quiet_second(); 15]);
    for (_, v) in r.facts() {
        assert!(!v.contains("second 16"), "{v}");
    }
    // Stopped part way, the second it stopped in still counts.
    let l = Lateness::from_samples(&samples[..6400], 6400, 15).unwrap();
    assert_eq!(l.per_second_us.len(), 7);
}

#[test]
fn nothing_measured_says_each_reason_once() {
    let e = nothing_measured("the timer didn't fire within 5 seconds", "the first reading of the counters failed");
    assert_eq!(
        e,
        "How late programs wake couldn't be measured: the timer didn't fire within 5 seconds. Time in drivers and processor speed couldn't be read: the first reading of the counters failed."
    );
    assert_eq!(e.matches("couldn't").count(), 2);
}

/// Which part of the verdict a report reached, so the property test can
/// show it reached every one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Branch {
    Nothing,
    Held(Held),
    Slowed(Slowed),
    PlanCap,
    MemoryTight,
}

/// Each claim of the verdict against the findings and Details of the same
/// report, both ways: every finding of Caution or worse has its part in
/// the verdict, and the verdict alarms only where such a finding is.
fn check_verdict(r: &LatencyReport) -> Vec<Branch> {
    let v = r.verdict();
    let f = r.findings();
    let facts = r.facts();
    let fact = |k: &str| facts.iter().find(|(l, _)| *l == k).map(|(_, v)| v.as_str());
    let finding = |help: &str| f.iter().find(|f| f.help == help && f.severity >= Severity::Caution);
    let a = r.assessment();
    let nothing = v.starts_with("Nothing was measured");
    let mut reached = if nothing {
        assert!(r.lateness.is_none() && r.seconds.iter().all(|s| s.processors == 0 && s.page_reads.is_none()));
        vec![Branch::Nothing]
    } else {
        vec![Branch::Held(a.held), Branch::Slowed(a.slowed)]
    };

    // Held up.
    let late = finding("latency/late-wakeups");
    assert_eq!(v.contains("Programs were held up for as long as"), late.is_some(), "{v}");
    if let Some(l) = &r.lateness {
        if late.is_some() {
            assert!(v.contains(&ms(l.max_us)), "{v}");
        }
        assert_eq!(
            v.contains("long enough that sound can crackle"),
            l.severity() == Severity::Bad,
            "{v}"
        );
    }
    assert_eq!(v.starts_with("The test program woke on time"), a.held == Held::No, "{v}");
    assert_eq!(
        v.contains("How late programs woke couldn't") || nothing,
        r.lateness.is_none(),
        "{v}"
    );

    // Slowed down, during the run only.
    let limit = finding("latency/speed-limit");
    assert_eq!(v.contains("was held to"), limit.is_some(), "{v}");
    if v.contains("held to") || v.contains("limited to") {
        assert!(fact("Speed limit").is_some_and(|s| s.starts_with("down to")), "{v}");
        assert!(f.iter().any(|f| f.help == "latency/speed-limit"), "{v}");
    }
    if v.contains("nothing slowed the processor down") || v.contains("wasn't slowed down") {
        assert_eq!(fact("Speed limit"), Some("none"), "{v}");
        assert!(f.iter().all(|f| f.help != "latency/speed-limit"), "{v}");
    }
    if r.virtual_machine.is_some() {
        for word in ["slowed", "full speed", "held to", "limited to", "caps"] {
            assert!(!v.contains(word), "{v}");
        }
    }

    // A plan cap in force is always said, and never under "nothing slowed".
    let plan = finding("latency/power");
    assert_eq!(v.contains("power plan caps"), plan.is_some(), "{v}");
    if plan.is_some() {
        assert!(!v.contains("nothing slowed"), "{v}");
        reached.push(Branch::PlanCap);
    }

    let memory = finding("memory/commit");
    assert_eq!(v.contains("memory is nearly used up"), memory.is_some(), "{v}");
    if memory.is_some() {
        reached.push(Branch::MemoryTight);
    }

    // The verdict reads as bad as the worst finding, and no worse.
    let alarming = [
        "Programs were held up",
        "was held to",
        "power plan caps",
        "memory is nearly used up",
    ]
    .iter()
    .any(|m| v.contains(m));
    let worst = r.severity();
    assert_eq!(alarming, worst >= Severity::Caution, "{v}");
    assert_eq!(v.contains("long enough that sound can crackle"), worst == Severity::Bad, "{v}");

    // The headline's look and the Limit tile against the findings.
    match r.tone() {
        Some(t) => assert_eq!(t, worst, "{v}"),
        None => {
            assert!(worst < Severity::Caution, "{v}");
            assert!(nothing || v.starts_with("How late programs woke couldn't"), "{v}");
        }
    }
    let (_, caption, tile) = r.limit_tile();
    if let Some(x) = f.iter().find(|f| f.help == "latency/speed-limit") {
        assert_eq!(tile, Some(x.severity), "{v}");
    }
    if plan.is_some() {
        assert_ne!(tile, Some(Severity::Good), "{v}");
        assert!(f.iter().all(|f| !f.detail.contains("no limit")), "{v}");
    }
    if caption == "full speed" {
        assert!(plan.is_none() && limit.is_none(), "{v}");
        assert_eq!(fact("Speed limit"), Some("none"), "{v}");
    }

    // No finding of Caution or worse goes unsaid.
    for x in f.iter().filter(|f| f.severity >= Severity::Caution) {
        assert!(
            ["latency/late-wakeups", "latency/speed-limit", "latency/power", "memory/commit"].contains(&x.help),
            "{} isn't in the verdict: {v}",
            x.help
        );
    }
    reached
}

#[test]
fn every_verdict_claim_is_backed_by_a_reading() {
    let mut g = Lcg(0xC1A1);
    let mut reached: Vec<(Branch, usize)> = Vec::new();
    for _ in 0..4000 {
        let secs = g.below(16) as usize;
        let seconds: Vec<Second> = (0..secs)
            .map(|_| {
                let mut s = quiet_second();
                s.limit_percent = match g.below(5) {
                    0 => None,
                    1 => Some(f64::from(50 + g.below(40))),
                    2 => Some(f64::from(90 + g.below(10))),
                    _ => Some(100.0),
                };
                // Drivers and page reads without any limit reading.
                if g.below(6) == 0 {
                    s.limit_percent = None;
                }
                if g.below(10) == 0 {
                    s = Second::default();
                }
                s
            })
            .collect();
        let lateness = (g.below(4) > 0).then(|| {
            let peak = match g.below(3) {
                0 => g.below(SMALL_BLOCK_US),
                1 => SMALL_BLOCK_US + 1 + g.below(DEFAULT_BLOCK_US - SMALL_BLOCK_US),
                _ => DEFAULT_BLOCK_US + 1 + g.below(30_000),
            };
            let at = g.below(15_000);
            Lateness::from_samples(&wakes(15, |i| if i == at { peak } else { 50 }), 15_004, 15).unwrap()
        });
        let mut r = report(lateness, seconds);
        r.stopped = g.below(5) == 0;
        r.virtual_machine = (g.below(4) == 0).then(|| "Hyper-V".to_string());
        r.power.max_state = match g.below(4) {
            0 => Some(60 + g.below(40)),
            1 => None,
            _ => Some(100),
        };
        r.firmware_limits = Some(FirmwareLimits {
            reports: g.below(3) as usize,
            ..Default::default()
        });
        r.memory = (g.below(4) == 0).then(|| Memory {
            commit_used: 95,
            commit_limit: 100,
            ..Default::default()
        });
        for b in check_verdict(&r) {
            match reached.iter_mut().find(|(x, _)| *x == b) {
                Some((_, n)) => *n += 1,
                None => reached.push((b, 1)),
            }
        }
    }
    // Every part of the verdict was reached, so none of the checks above
    // passed for want of a case.
    let all = [
        Branch::Nothing,
        Branch::Held(Held::Yes(Severity::Bad)),
        Branch::Held(Held::Yes(Severity::Caution)),
        Branch::Held(Held::No),
        Branch::Held(Held::NotMeasured),
        Branch::Slowed(Slowed::Yes),
        Branch::Slowed(Slowed::Slightly),
        Branch::Slowed(Slowed::No),
        Branch::Slowed(Slowed::NotMeasured),
        Branch::Slowed(Slowed::NotJudged),
        Branch::PlanCap,
        Branch::MemoryTight,
    ];
    for b in all {
        let n = reached.iter().find(|(x, _)| *x == b).map_or(0, |(_, n)| *n);
        assert!(n > 0, "{b:?} was never reached: {reached:?}");
    }
}

fn clean() -> Option<Lateness> {
    Lateness::from_samples(&wakes(15, |_| 100), 15_004, 15)
}

#[test]
fn a_plan_cap_is_in_the_verdict_not_contradicted_by_it() {
    let mut r = report(clean(), vec![quiet_second(); 15]);
    r.power.max_state = Some(80);
    let v = r.verdict();
    assert!(v.contains("power plan caps it at 80%"), "{v}");
    assert!(!v.contains("nothing slowed"), "{v}");
}

#[test]
fn nothing_was_measured_only_when_nothing_was() {
    let mut s = quiet_second();
    s.limit_percent = None;
    let r = report(None, vec![s; 15]);
    assert_ne!(r.verdict(), "Nothing was measured.");
    assert!(
        r.verdict().contains("How late programs woke couldn't be measured"),
        "{}",
        r.verdict()
    );
}

#[test]
fn a_small_limit_gets_a_descriptive_verdict() {
    let mut seconds = vec![quiet_second(); 14];
    seconds.push(limited_second(Some(99.0)));
    let v = report(clean(), seconds).verdict();
    assert!(!v.contains("held below full speed") && !v.contains("held to"), "{v}");
    assert!(v.contains("limited to 99% in 1 of 15 seconds"), "{v}");
}

#[test]
fn an_unread_plan_is_not_said_to_allow_full_speed() {
    let mut r = report(clean(), vec![limited_second(Some(70.0)); 15]);
    r.power.max_state = None;
    let f = r.findings().into_iter().find(|f| f.help == "latency/speed-limit").unwrap();
    assert!(!f.detail.contains("allows full speed"), "{}", f.detail);
    assert!(f.detail.contains("limit couldn't be read"), "{}", f.detail);
}

#[test]
fn busy_drivers_with_clean_wake_ups_are_described_not_waved_away() {
    let busy: Vec<CpuReading> = (0..8)
        .map(|n| reading(cpu(0, n), if n == 0 { 35.0 } else { 0.1 }, 0.0, 110.0, 3600.0, 100.0))
        .collect();
    let r = report(clean(), vec![summarize(&busy, None); 15]);
    let v = r.verdict();
    assert!(!v.contains("Nothing held programs up"), "{v}");
    let good = r.findings().into_iter().find(|f| f.help == "latency/late-wakeups").unwrap();
    assert!(
        good.detail.contains("35.0% of any processor's time (processor 0"),
        "{}",
        good.detail
    );
}

#[test]
fn the_verdict_leaves_stopping_to_the_page() {
    let mut r = report(clean(), vec![quiet_second(); 6]);
    r.stopped = true;
    r.measured_ms = 6400;
    assert!(!r.verdict().starts_with("Stopped"), "{}", r.verdict());
}

#[test]
fn a_plan_cap_leaves_no_all_clear_in_the_firmware_finding() {
    let mut r = report(clean(), vec![quiet_second(); 15]);
    r.power.max_state = Some(80);
    r.firmware_limits = Some(FirmwareLimits {
        reports: 2,
        ..Default::default()
    });
    let fw = r.findings().into_iter().find(|f| f.help == "latency/firmware-limit").unwrap();
    assert!(!fw.detail.contains("no limit"), "{}", fw.detail);
}

#[test]
fn quiet_drivers_get_a_plain_fact_not_a_doubt() {
    let good = |r: &LatencyReport| r.findings().into_iter().find(|f| f.help == "latency/late-wakeups").unwrap().detail;
    let quiet = good(&report(clean(), vec![quiet_second(); 15]));
    assert!(!quiet.contains("quieter processor"), "{quiet}");
    assert!(quiet.contains("Drivers took at most 0.2% of any processor's time"), "{quiet}");
}

#[test]
fn a_measured_limit_always_says_for_how_long() {
    let mut seconds = vec![quiet_second(); 14];
    seconds.push(limited_second(Some(70.0)));
    let r = report(clean(), seconds);
    assert!(r.verdict().contains("70% of its rated speed in 1 of 15 seconds"), "{}", r.verdict());
    let f = r.findings().into_iter().find(|f| f.help == "latency/speed-limit").unwrap();
    assert!(f.title.ends_with("in 1 of 15 seconds"), "{}", f.title);
}

#[test]
fn one_second_is_one_second() {
    let mut r = report(clean(), vec![limited_second(Some(70.0))]);
    r.stopped = true;
    r.measured_ms = 1200;
    let all = format!("{} {:?} {:?}", r.verdict(), r.findings(), r.facts());
    assert!(!all.contains("1 of 1 seconds"), "{all}");
    assert!(all.contains("1 of 1 second"), "{all}");
    let mut r = report(None, vec![quiet_second(); 3]);
    for s in &mut r.seconds {
        s.page_reads = Some(1.0);
    }
    let all = format!("{:?}", r.facts());
    assert!(!all.contains("1 reads"), "{all}");
    // A single wake-up.
    let r = report(
        Lateness::from_samples(&[Sample { at_ms: 0, late_us: 100 }], 1000, 1),
        vec![quiet_second()],
    );
    let all = format!("{:?}", r.findings());
    assert!(!all.contains("1 times"), "{all}");
}

#[test]
fn the_wake_up_help_page_fits_a_good_result_too() {
    let t = crate::help::topic("latency/late-wakeups").unwrap();
    assert_eq!(t.title, "How late programs woke");
}

#[test]
fn nothing_established_is_neither_green_nor_red() {
    // Stop pressed straight after Measure: an empty report.
    let r = LatencyReport {
        planned_secs: 15,
        stopped: true,
        ..Default::default()
    };
    assert_eq!((r.verdict().as_str(), r.tone()), ("Nothing was measured.", None));
    let r = report(None, vec![limited_second(None); 3]);
    assert_eq!(r.tone(), None, "{}", r.verdict());
    // Tight memory read after the run still shows.
    let r = LatencyReport {
        memory: Some(Memory {
            commit_used: 95,
            commit_limit: 100,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(r.tone(), Some(Severity::Caution));
    assert_eq!(report(clean(), vec![quiet_second(); 15]).tone(), Some(Severity::Good));
}

#[test]
fn the_limit_tile_follows_the_assessment() {
    let mut r = report(clean(), vec![quiet_second(); 15]);
    assert_eq!(r.limit_tile(), ("None".into(), "full speed".into(), Some(Severity::Good)));
    r.power.max_state = Some(80);
    assert_eq!(r.limit_tile(), ("None".into(), "but the plan caps it".into(), None));
    let r = report(clean(), vec![limited_second(Some(70.0))]);
    assert_eq!(r.limit_tile(), ("70%".into(), "1 of 1 second".into(), Some(Severity::Caution)));
    let mut r = report(clean(), vec![quiet_second(); 2]);
    r.virtual_machine = Some("Hyper-V".into());
    assert_eq!(r.limit_tile().2, None);
}
