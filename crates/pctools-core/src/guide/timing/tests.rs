use chrono::{Duration, Local};

use super::super::tests::health;
use super::*;
use crate::checks::{Memory, PcChecks, devices::ProblemDevice};
use crate::drivers::OLD_YEARS;
use crate::latency::{Cpu, CpuReading, FirmwareLimits, Lateness, Plan, Power, Sample, Second, summarize};
use crate::model::{DiskHealth, DiskSpace};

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

/// 15 seconds of 8 processors at `limit`, with `dpc` on processor 0 in
/// second `busy`.
fn seconds(limit: impl Fn(usize) -> f64, busy: usize, dpc: f64) -> Vec<Second> {
    (0..15)
        .map(|s| {
            let r: Vec<CpuReading> = (0..8u16)
                .map(|n| CpuReading {
                    cpu: Cpu { group: 0, number: n },
                    dpc: Some(if n == 0 && s == busy { dpc } else { 0.1 }),
                    interrupt: Some(0.05),
                    performance: Some(limit(s).min(120.0)),
                    rated_mhz: Some(3600.0),
                    limit: Some(limit(s)),
                })
                .collect();
            summarize(&r, Some(2.0))
        })
        .collect()
}

/// A wake-up a millisecond, 0.1 ms late except `peak` µs at `at` ms.
fn lateness(peak: u32, at: u32) -> Option<Lateness> {
    let samples: Vec<Sample> = (0..15_000)
        .map(|i| Sample {
            at_ms: i,
            late_us: if i == at { peak } else { 100 },
        })
        .collect();
    Lateness::from_samples(&samples, 15_004, 15)
}

fn measured(peak: u32, limit: impl Fn(usize) -> f64) -> LatencyReport {
    LatencyReport {
        planned_secs: 15,
        measured_ms: 15_004,
        lateness: lateness(peak, 8_400),
        seconds: seconds(limit, 8, if peak > 10_000 { 35.0 } else { 0.4 }),
        processors: Some(8),
        power: Power {
            plan: Some(Plan::Balanced),
            max_state: Some(100),
            min_state: Some(5),
            on_battery: Some(false),
            energy_saver: Some(false),
        },
        firmware_limits: Some(FirmwareLimits::default()),
        memory: Some(Memory {
            total: 32 << 30,
            available: 20 << 30,
            commit_used: 14 << 30,
            commit_limit: 37 << 30,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn driver(device: &str, class: &str, years: i64, inf: &str) -> Driver {
    Driver {
        device: device.into(),
        class: class.into(),
        provider: "Maker Inc.".into(),
        version: "1.2.3".into(),
        date: Some(Local::now().date_naive() - Duration::days(years * 365 + 30)),
        signer: String::new(),
        inf: inf.into(),
    }
}

fn fresh_drivers() -> Result<Vec<Driver>, String> {
    Ok(vec![
        driver("NVIDIA GeForce RTX 4070", "DISPLAY", 0, "oem42.inf"),
        driver("Realtek Audio", "MEDIA", 1, "oem3.inf"),
    ])
}

fn titles(steps: &[Step]) -> Vec<&str> {
    steps.iter().map(|s| s.title.as_str()).collect()
}

fn with_checks(mut h: HealthReport, devices: Vec<ProblemDevice>, commit: (u64, u64)) -> HealthReport {
    let mut c = PcChecks::unavailable("not read in this test");
    c.devices = Ok(devices);
    c.memory = Ok(Memory {
        total: 16 << 30,
        available: 2 << 30,
        commit_used: commit.0,
        commit_limit: commit.1,
        ..Default::default()
    });
    h.checks = Some(c);
    h
}

#[test]
fn a_gaming_desktop_with_driver_spikes() {
    let r = measured(23_400, |_| 100.0);
    let h = health(400, 6, "SSD");
    let steps = stutter(Measured::Done(&r), &h, &fresh_drivers());
    let t = titles(&steps);
    assert_eq!(t[0], "Found 1 likely cause", "{t:?}");
    assert_eq!(steps[0].severity, Severity::Bad);
    assert!(
        steps[0]
            .detail
            .starts_with("Measured for 15 seconds: Programs were held up for as long as 23 ms")
    );
    assert_eq!(t[1], "Programs were held up for as long as 23 ms");
    assert_eq!(steps[1].confidence, Some(Confidence::High));
    assert_eq!(steps[1].go, Some(Go::Stutter));
    assert!(
        steps[1].detail.contains("processor 0 spent 35.0% of its time in drivers"),
        "{}",
        steps[1].detail
    );
    assert_eq!(steps.len(), 2, "{t:?}");
    // The sound guide reads the same delay the same way.
    let s = sound(Measured::Done(&r), &with_checks(h, vec![], (8 << 30, 40 << 30)), &fresh_drivers());
    assert_eq!(
        titles(&s)[..2],
        ["Found 1 likely cause", "Programs were held up for as long as 23 ms"]
    );
}

#[test]
fn a_throttled_laptop_on_battery() {
    let mut r = measured(1_200, |s| if s >= 6 { 62.0 } else { 100.0 });
    r.power.on_battery = Some(true);
    r.power.energy_saver = Some(true);
    r.power.max_state = Some(80);
    r.firmware_limits = Some(FirmwareLimits {
        reports: 16,
        processors: 8,
        last: Some(Local::now() - Duration::hours(3)),
        longest_secs: Some(95),
    });
    let steps = stutter(Measured::Done(&r), &health(300, 9, "SSD"), &fresh_drivers());
    let t = titles(&steps);
    assert_eq!(t[0], "Found 1 likely cause, 3 possible causes and 1 lead", "{t:?}");
    assert_eq!(steps[0].severity, Severity::Caution);
    assert_eq!(t[1], "The processor was held to 62% of its rated speed in 9 of 15 seconds");
    assert_eq!(steps[1].confidence, Some(Confidence::High));
    assert_eq!(t[2], "The power plan lets the processor reach only 80% of its speed");
    assert_eq!(steps[2].confidence, Some(Confidence::Medium));
    assert!(t.contains(&"Energy saver is on") && t.contains(&"Running on battery"), "{t:?}");
    let lead = steps.iter().find(|s| s.confidence == Some(Confidence::Low)).unwrap();
    assert!(lead.title.starts_with("The firmware held the processor"));
    assert_eq!(steps.last().unwrap().confidence, Some(Confidence::Low));
}

#[test]
fn a_clean_pc_says_what_was_checked() {
    let r = measured(900, |_| 100.0);
    let steps = stutter(Measured::Done(&r), &health(300, 5, "SSD"), &fresh_drivers());
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].title, "Nothing stood out");
    assert_eq!(steps[0].severity, Severity::Good);
    assert!(
        steps[0]
            .detail
            .contains("The test program woke on time; nothing slowed the processor down.")
    );
    assert!(steps[0].detail.contains("can't see inside the game"));
    assert_eq!(steps[0].help(), "guide/stutter");
    let s = sound(
        Measured::Done(&r),
        &with_checks(health(300, 5, "SSD"), vec![], (8 << 30, 40 << 30)),
        &fresh_drivers(),
    );
    assert_eq!(titles(&s), ["Nothing stood out"]);
    assert!(s[0].detail.contains("speakers or headphones"));
}

#[test]
fn a_virtual_machine_is_a_possible_cause_not_a_verdict_on_speed() {
    let mut r = measured(1_000, |_| 100.0);
    r.virtual_machine = Some("Hyper-V".into());
    let steps = stutter(Measured::Done(&r), &health(300, 5, "SSD"), &fresh_drivers());
    assert_eq!(titles(&steps), ["Found 1 possible cause", "This is a virtual machine (Hyper-V)"]);
    assert_eq!(steps[0].severity, Severity::Info);
    assert!(
        steps[0]
            .detail
            .contains("in a virtual machine the processor's speed can't be judged")
    );
}

#[test]
fn without_a_measurement_it_says_so_and_still_reports_what_it_knows() {
    let mut drivers = fresh_drivers().unwrap();
    drivers.push(driver("AMD Radeon HD 7700", "Display", 9, "oem8.inf"));
    // Windows' own drivers don't count, however old.
    drivers.push(driver("Microsoft Basic Display Adapter", "Display", 12, "display.inf"));
    let h = with_checks(health(9, 22, "SSD"), vec![], (29 << 30, 31 << 30));
    let steps = stutter(Measured::NotYet, &h, &Ok(drivers));
    let t = titles(&steps);
    assert_eq!(t[0], "Found 4 possible causes", "{t:?}");
    assert_eq!(steps[0].severity, Severity::Caution);
    assert!(
        steps[0]
            .detail
            .starts_with("Not measured yet: measure while the game or video runs")
    );
    assert!(t.contains(&"C: is nearly full"), "{t:?}");
    assert!(t.contains(&"Memory is nearly used up"), "{t:?}");
    assert!(t.contains(&"22 programs start with Windows"), "{t:?}");
    assert!(t.contains(&"The AMD Radeon HD 7700 driver is 9 years old"), "{t:?}");
    assert!(steps.iter().all(|s| s.go != Some(Go::Stutter)));
    let old = steps.iter().find(|s| s.go == Some(Go::Drivers)).unwrap();
    assert!(old.detail.contains(", version 1.2.3. An update from Maker Inc."), "{}", old.detail);
}

#[test]
fn readings_that_are_missing_are_said_not_guessed() {
    let h = health(300, 5, "SSD");
    assert!(h.checks.is_none());
    let steps = sound(
        Measured::Failed("the latency check is only on Windows"),
        &h,
        &Err("drivers are only listed on Windows".into()),
    );
    let t = titles(&steps);
    assert_eq!(
        t,
        [
            "Not measured; nothing else stood out",
            "Devices with a problem weren't checked",
            "The drivers couldn't be listed"
        ]
    );
    // Too little was read to call it good.
    assert_eq!(steps[0].severity, Severity::Info);
    assert!(
        steps[0]
            .detail
            .starts_with("The measurement didn't run. The latency check is only on Windows. ")
    );
    assert!(steps[1..].iter().all(|s| s.confidence.is_none()));
    // A run that read nothing at all isn't a clean result either.
    let empty = LatencyReport {
        planned_secs: 15,
        measured_ms: 300,
        stopped: true,
        ..Default::default()
    };
    let steps = stutter(Measured::Done(&empty), &health(300, 5, "SSD"), &fresh_drivers());
    assert_eq!(steps[0].severity, Severity::Info);
    assert!(
        steps[0]
            .detail
            .starts_with("Measured for 0.3 of 15 seconds, stopped early: Nothing was measured.")
    );
}

#[test]
fn a_sound_device_with_a_problem_is_likely_and_others_are_left_out() {
    let device = |name: &str, class: &str, code| ProblemDevice {
        name: name.into(),
        class: class.into(),
        code,
        device_id: String::new(),
    };
    let h = with_checks(
        health(300, 5, "SSD"),
        vec![
            device("Realtek High Definition Audio", "MEDIA", 10),
            device("Intel Wi-Fi 6 AX201", "Net", 43),
            device("USB Audio Device", "Media", 22),
        ],
        (8 << 30, 40 << 30),
    );
    let mut drivers = fresh_drivers().unwrap();
    drivers.push(driver("Creative Sound Blaster Z", "MEDIA", 7, "oem11.inf"));
    let steps = sound(Measured::NotYet, &h, &Ok(drivers));
    let t = titles(&steps);
    assert_eq!(t[0], "Found 1 likely cause and 1 possible cause", "{t:?}");
    assert_eq!(t[1], "Realtek High Definition Audio has a problem (code 10)");
    assert_eq!(steps[1].confidence, Some(Confidence::High));
    assert!(steps[1].detail.contains("It can't start."));
    assert_eq!(t[2], "The Creative Sound Blaster Z driver is 7 years old");
    assert_eq!(steps.len(), 3, "{t:?}");
}

/// Checks one guide's steps against what it was given, in both
/// directions: every claim has its reading, and every reading that should
/// make a claim made it.
fn check(steps: &[Step], m: Measured, h: &HealthReport, drivers: &Result<Vec<Driver>, String>, class: &str) {
    let head = &steps[0];
    assert!(head.confidence.is_none() && head.go.is_none() && head.help().starts_with("guide/"));
    for s in steps {
        assert!(crate::help::topic(s.help()).is_some(), "{} has no help page", s.help());
    }
    let findings: Vec<&Step> = steps[1..].iter().take_while(|s| s.confidence.is_some()).collect();
    let notes = &steps[1 + findings.len()..];
    assert!(notes.iter().all(|s| s.confidence.is_none()), "findings and notes are mixed");
    assert!(findings.windows(2).all(|w| w[0].severity >= w[1].severity), "not worst first");
    // The headline counts exactly the findings under it.
    let n = |c: Confidence| findings.iter().filter(|s| s.confidence == Some(c.clone())).count();
    let (likely, possible, leads) = (n(Confidence::High), n(Confidence::Medium), n(Confidence::Low));
    let judged = matches!(m, Measured::Done(r) if r.tone().is_some());
    if findings.is_empty() {
        // Clean only when measured; otherwise the headline says what is missing.
        let expect = match m {
            _ if judged => "Nothing stood out",
            Measured::NotYet | Measured::Running => "Nothing stood out yet",
            _ => "Not measured; nothing else stood out",
        };
        assert_eq!(head.title, expect);
    } else {
        let said = |c: usize, noun: &str| c == 0 || head.title.contains(&crate::format::count(c as u64, noun));
        assert!(head.title.starts_with("Found "), "{}", head.title);
        assert!(
            said(likely, "likely cause") && said(possible, "possible cause") && said(leads, "lead"),
            "{}",
            head.title
        );
        assert_eq!(head.title.contains("likely"), likely > 0);
        assert_eq!(head.title.contains("possible"), possible > 0);
        assert_eq!(head.title.contains("lead"), leads > 0);
    }
    // Without a likely cause the headline is never drawn as Bad.
    let worst = findings
        .iter()
        .map(|s| s.severity)
        .max()
        .map(|w| if likely > 0 { w } else { w.min(Severity::Caution) });
    assert_eq!(head.severity, worst.unwrap_or(if judged { Severity::Good } else { Severity::Info }));
    // The headline says where the measurement stands, and only that.
    assert_eq!(head.detail.starts_with("Not measured yet"), matches!(m, Measured::NotYet));
    assert_eq!(
        head.detail.starts_with("The measurement didn't run"),
        matches!(m, Measured::Failed(_))
    );
    assert_eq!(head.detail.starts_with("Measured for"), matches!(m, Measured::Done(_)));
    assert_eq!(head.detail.starts_with("Measuring now"), matches!(m, Measured::Running));
    // Every finding from the measurement is one the measurement made, and
    // every one of Caution or worse it made is here.
    let from_run: Vec<&str> = findings
        .iter()
        .filter(|s| s.go == Some(Go::Stutter))
        .map(|s| s.title.as_str())
        .collect();
    match m {
        Measured::Done(r) => {
            let made: Vec<_> = r.findings();
            for t in &from_run {
                assert!(made.iter().any(|f| f.title == *t), "{t} isn't the measurement's");
            }
            for f in made.iter().filter(|f| f.severity >= Severity::Caution) {
                assert!(from_run.contains(&f.title.as_str()), "{} is missing", f.title);
            }
            if let Some(f) = made
                .iter()
                .find(|f| f.help == "latency/late-wakeups" && f.severity == Severity::Bad)
            {
                assert!(likely > 0 && from_run.contains(&f.title.as_str()));
            }
            // A deep speed limit is likely for stutter, possible for sound.
            if let Some(f) = made
                .iter()
                .find(|f| f.help == "latency/speed-limit" && f.severity == Severity::Caution)
            {
                let s = findings.iter().find(|s| s.title == f.title).unwrap();
                let expect = if class == "Display" { Confidence::High } else { Confidence::Medium };
                assert_eq!(s.confidence, Some(expect));
            }
        }
        _ => assert!(from_run.is_empty()),
    }
    // Memory: from the run when it read it, else from the health check.
    let tight = |m: &Memory| m.commit_fraction().is_some_and(|f| f >= COMMIT_TIGHT);
    let expect_memory = match m {
        Measured::Done(r) if r.memory.is_some() => r.memory.as_ref().is_some_and(tight),
        _ => matches!(h.checks.as_ref().map(|c| &c.memory), Some(Ok(m)) if tight(m)),
    };
    assert_eq!(findings.iter().any(|s| s.title == "Memory is nearly used up"), expect_memory);
    // Old drivers: one finding for each old third-party driver of the class.
    let old = drivers.as_ref().map_or(0, |list| {
        list.iter()
            .filter(|d| d.class.eq_ignore_ascii_case(class) && d.third_party() && d.age_years().is_some_and(|y| y >= OLD_YEARS))
            .count()
    });
    let said_old: Vec<&&Step> = findings.iter().filter(|s| s.go == Some(Go::Drivers)).collect();
    assert_eq!(said_old.len(), old);
    for s in said_old {
        let ok = drivers.as_ref().is_ok_and(|list| {
            list.iter().any(|d| {
                d.class.eq_ignore_ascii_case(class)
                    && d.third_party()
                    && s.title == format!("The {} driver is {} years old", d.device, d.age_years().unwrap_or(-1))
            })
        });
        assert!(ok, "{} has no driver behind it", s.title);
    }
    assert_eq!(notes.iter().any(|s| s.title == "The drivers couldn't be listed"), drivers.is_err());
    // It says it checked only what it read.
    // A driver is said to be checked only when one of the class is there.
    let driver_words = if class == "Display" {
        "the graphics driver"
    } else {
        "the sound drivers"
    };
    let of_class = |third_party: bool| {
        drivers.as_ref().is_ok_and(|list| {
            list.iter()
                .any(|d| d.class.eq_ignore_ascii_case(class) && (d.third_party() || !third_party))
        })
    };
    assert_eq!(head.detail.contains(driver_words), of_class(true), "{}", head.detail);
    if class == "Media" {
        assert_eq!(
            notes.iter().any(|s| s.title == "No sound driver was found"),
            drivers.is_ok() && !of_class(false)
        );
        assert!(
            findings
                .iter()
                .filter(|s| s.title == "Memory is nearly used up")
                .all(|s| s.detail.contains("sound drop out"))
        );
    }
    let memory_read = matches!(m, Measured::Done(r) if r.memory.is_some()) || matches!(h.checks.as_ref().map(|c| &c.memory), Some(Ok(_)));
    assert_eq!(head.detail.contains("Also checked: memory"), memory_read, "{}", head.detail);
}

#[test]
fn every_claim_is_backed_by_a_reading() {
    let mut g = Lcg(0x57_0773);
    let mut reached = [0usize; 6];
    for _ in 0..1500 {
        let peak = match g.below(4) {
            0 => 300 + g.below(2_000),
            1 => 2_700 + g.below(7_000),
            2 => 10_001 + g.below(30_000),
            _ => 0,
        };
        let limit = match g.below(3) {
            0 => f64::from(50 + g.below(40)),
            1 => f64::from(90 + g.below(10)),
            _ => 100.0,
        };
        let mut r = measured(peak.max(1), |s| if s >= 10 { limit } else { 100.0 });
        if peak == 0 {
            r.lateness = None;
        }
        if g.below(6) == 0 {
            r.seconds.clear();
        }
        r.stopped = g.below(6) == 0;
        r.virtual_machine = (g.below(5) == 0).then(|| "VMware".to_string());
        r.power.max_state = [Some(100), Some(70), None][g.below(3) as usize];
        r.power.on_battery = Some(g.below(3) == 0);
        r.power.energy_saver = Some(g.below(4) == 0);
        r.power.plan = Some(if g.below(5) == 0 { Plan::PowerSaver } else { Plan::Balanced });
        r.firmware_limits = Some(FirmwareLimits {
            reports: g.below(3) as usize,
            ..Default::default()
        });
        r.memory = match g.below(3) {
            0 => None,
            1 => Some(Memory {
                commit_used: 95,
                commit_limit: 100,
                ..Default::default()
            }),
            _ => r.memory,
        };
        let failed = "the timer couldn't be used.".to_string();
        let m = match g.below(5) {
            0 => Measured::NotYet,
            1 => Measured::Failed(&failed),
            2 => Measured::Running,
            _ => Measured::Done(&r),
        };
        let mut h = health(5 + u64::from(g.below(300)), g.below(30) as usize, "SSD");
        if g.below(2) == 0 {
            let devices = vec![ProblemDevice {
                name: "Speakers".into(),
                class: ["MEDIA", "Net", "Media"][g.below(3) as usize].into(),
                code: [10, 22, 43, 28][g.below(4) as usize],
                device_id: String::new(),
            }];
            h = with_checks(h, devices, if g.below(3) == 0 { (95, 100) } else { (10, 100) });
        }
        if g.below(4) == 0 {
            h.disk_space = vec![DiskSpace::new("C:", "", "NTFS", 500 << 30, u64::from(g.below(40)) << 30)];
        }
        if g.below(6) == 0 {
            h.disk_health = vec![DiskHealth {
                friendly_name: "Old disk".into(),
                verdict: crate::model::DiskVerdict::Attention,
                ..h.disk_health[0].clone()
            }];
        }
        let drivers = match g.below(6) {
            0 => Err("WMI didn't answer".to_string()),
            4 => Ok(Vec::new()),
            5 => Ok(vec![driver("High Definition Audio Device", "MEDIA", 3, "hdaudio.inf")]),
            1 => Ok(vec![
                driver("Old GPU", "DISPLAY", 5 + i64::from(g.below(8)), "oem1.inf"),
                driver("Old sound", "Media", 6, "oem2.inf"),
                driver("Inbox", "Display", 11, "display.inf"),
            ]),
            _ => fresh_drivers(),
        };
        let s = stutter(m, &h, &drivers);
        check(&s, m, &h, &drivers, "Display");
        // Stutter's own readings, both ways.
        let full = h
            .disk_space
            .first()
            .is_some_and(|d| matches!(d.pressure, Pressure::Low | Pressure::Critical));
        assert_eq!(s.iter().any(|x| x.title == "C: is nearly full"), full);
        let attention = h.disk_health.iter().any(|d| d.verdict == DiskVerdict::Attention);
        assert_eq!(s.iter().any(|x| x.title.ends_with("needs attention")), attention);
        assert_eq!(s.iter().any(|x| x.go == Some(Go::StartupApps)), h.startup_count > 15);
        let snd = sound(m, &h, &drivers);
        check(&snd, m, &h, &drivers, "Media");
        let broken = match h.checks.as_ref().map(|c| &c.devices) {
            Some(Ok(list)) => list
                .iter()
                .filter(|d| d.class.eq_ignore_ascii_case("Media") && devices::needs_attention(d.code))
                .count(),
            _ => 0,
        };
        assert_eq!(
            snd.iter()
                .filter(|x| x.help() == "devices/problem" && x.confidence.is_some())
                .count(),
            broken
        );
        for (i, hit) in [
            s[0].title.contains("likely"),
            s[0].title.contains("possible"),
            s[0].title.contains("lead"),
            s[0].title.starts_with("Nothing stood out"),
            broken > 0,
            snd.len() > 1 && snd.last().is_some_and(|x| x.confidence.is_none()),
        ]
        .into_iter()
        .enumerate()
        {
            reached[i] += usize::from(hit);
        }
    }
    assert!(reached.iter().all(|&n| n > 0), "a case was never generated: {reached:?}");
}

#[test]
fn it_claims_no_driver_check_without_a_driver() {
    let r = measured(900, |_| 100.0);
    let h = with_checks(health(300, 5, "SSD"), vec![], (8 << 30, 40 << 30));
    let none: Result<Vec<Driver>, String> = Ok(Vec::new());
    let s = sound(Measured::Done(&r), &h, &none);
    assert!(!s[0].detail.contains("the sound drivers"), "{}", s[0].detail);
    assert!(
        s[0].detail.contains("Also checked: memory and sound devices with a problem."),
        "{}",
        s[0].detail
    );
    assert_eq!(titles(&s), ["Nothing stood out", "No sound driver was found"]);
    // Only Windows' own graphics driver: nothing of the maker's was looked at.
    let inbox = Ok(vec![driver("Microsoft Basic Display Adapter", "Display", 12, "display.inf")]);
    let t = stutter(Measured::Done(&r), &h, &inbox);
    assert!(!t[0].detail.contains("graphics driver"), "{}", t[0].detail);
}

#[test]
fn a_possible_cause_is_not_drawn_as_bad() {
    let mut h = health(300, 5, "SSD");
    h.disk_health[0].verdict = DiskVerdict::Attention;
    let steps = stutter(Measured::NotYet, &h, &fresh_drivers());
    assert_eq!(steps[1].severity, Severity::Bad);
    assert_eq!(steps[0].title, "Found 1 possible cause");
    assert_eq!(steps[0].severity, Severity::Caution);
    // The sound guide says what running out of memory does to sound.
    let h = with_checks(health(300, 5, "SSD"), vec![], (29 << 30, 31 << 30));
    let s = sound(Measured::NotYet, &h, &fresh_drivers());
    let m = s.iter().find(|x| x.title == "Memory is nearly used up").unwrap();
    assert!(m.detail.ends_with("which can make sound drop out."), "{}", m.detail);
    assert_eq!(s[0].title, "Found 1 possible cause");
    let quiet = sound(Measured::NotYet, &health(300, 5, "SSD"), &fresh_drivers());
    assert_eq!(quiet[0].title, "Nothing stood out yet");
}
