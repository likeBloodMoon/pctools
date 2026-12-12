//! Latency and throttling: while sound crackles or a game stutters, is
//! something holding the processor up (drivers, late wake-ups) or slowing
//! it down (a speed limit, the power plan, the firmware)? pctools-win
//! measures for a few seconds; this turns the readings into numbers,
//! findings and a verdict.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::checks::{COMMIT_TIGHT, Memory};
use crate::sleep::{Finding, Severity};

/// How long the check measures unless asked otherwise.
pub const DEFAULT_SECS: u32 = 15;

/// The measuring thread waits on a timer this long, again and again.
pub const PERIOD: Duration = Duration::from_millis(1);

/// Windows plays and records sound in 10 ms blocks by default ("Low
/// Latency Audio", Microsoft Learn). A program held up longer than one
/// block can miss it, and the sound clicks.
pub const DEFAULT_BLOCK_US: u32 = 10_000;

/// The smallest block Windows' own HD Audio driver supports: 128 samples
/// at 48 kHz, 2.67 ms (same page). Music software and some games set to
/// low latency work this close to the edge.
pub const SMALL_BLOCK_US: u32 = 128 * 1_000_000 / 48_000;

/// "% Performance Limit" is whole percents; anything that rounds to 100
/// is full speed.
const FULL_SPEED: f64 = 99.5;

/// No published line exists for when a speed limit matters. Below 90% a
/// tenth or more of the speed is taken away, which earns a caution;
/// smaller limits are reported without judging them.
const LIMIT_CAUTION: f64 = 90.0;

/// From this share of a second in drivers, a clean result says the test
/// program may have run on a quieter processor. Only when to mention it,
/// not a judgement: no published line exists for driver time.
const DRIVERS_NOTABLE: f64 = 10.0;

/// How far back the firmware's speed limits are looked for.
pub const FIRMWARE_DAYS: u32 = 7;

/// A logical processor as Windows numbers them: its group, and its
/// number in that group. PCs with more than 64 have several groups.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Cpu {
    pub group: u16,
    pub number: u16,
}

impl Cpu {
    /// "3", or "1,3" outside the first group, as Task Manager counts.
    pub fn label(self) -> String {
        if self.group == 0 {
            self.number.to_string()
        } else {
            format!("{},{}", self.group, self.number)
        }
    }
}

/// The processor an instance of the "Processor Information" counters
/// names ("0,3"); `None` for the totals ("_Total", "0,_Total"). Takes
/// UTF-16, as Windows hands it over, so reading it allocates nothing.
pub fn cpu_instance(name: impl IntoIterator<Item = u16>) -> Option<Cpu> {
    let mut parts = [0u16; 2];
    let mut part = 0;
    let mut digits = 0;
    for c in name {
        match c {
            0x30..=0x39 => {
                parts[part] = parts[part].checked_mul(10)?.checked_add(c - 0x30)?;
                digits += 1;
            }
            0x2C if part == 0 && digits > 0 => {
                part = 1;
                digits = 0;
            }
            _ => return None,
        }
    }
    (part == 1 && digits > 0).then_some(Cpu {
        group: parts[0],
        number: parts[1],
    })
}

/// One processor's counters over one second, as Windows worked them out.
/// A reading Windows couldn't make (a counter that went backwards, one
/// this processor doesn't have) is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CpuReading {
    pub cpu: Cpu,
    /// "% DPC Time" and "% Interrupt Time": the share of the second spent
    /// in drivers' deferred calls and interrupt handlers.
    pub dpc: Option<f64>,
    pub interrupt: Option<f64>,
    /// "% Processor Performance": work done against the processor's rated
    /// speed. Above 100 while it boosts.
    pub performance: Option<f64>,
    /// "Processor Frequency": the rated speed, MHz.
    pub rated_mhz: Option<f64>,
    /// "% Performance Limit": the most the processor may give, against
    /// its rated speed.
    pub limit: Option<f64>,
}

/// The processor that spent the most time in drivers in one second.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DriverTime {
    pub cpu: Cpu,
    pub dpc: f64,
    pub interrupt: f64,
}

impl DriverTime {
    pub fn total(&self) -> f64 {
        self.dpc + self.interrupt
    }
}

/// What the counters said about one second of the test.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Second {
    pub drivers: Option<DriverTime>,
    /// Average over the processors of their speed against rated, percent.
    pub speed_percent: Option<f64>,
    /// The same as an average clock speed, MHz.
    pub mhz: Option<f64>,
    /// The lowest speed limit any processor had, percent of rated.
    pub limit_percent: Option<f64>,
    /// Reads from the disk to bring memory back ("Page Reads/sec").
    pub page_reads: Option<f64>,
    /// Processors that gave at least one reading.
    pub processors: u32,
}

/// A share of time: finite and within 0 to 100, or nothing.
fn share(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite() && *v >= 0.0).map(|v| v.min(100.0))
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite() && *v >= 0.0)
}

fn mean(sum: f64, n: u32) -> Option<f64> {
    (n > 0).then(|| sum / f64::from(n))
}

/// Folds one second's per-processor readings into a [`Second`].
pub fn summarize(readings: &[CpuReading], page_reads: Option<f64>) -> Second {
    let mut s = Second {
        page_reads: positive(page_reads),
        ..Default::default()
    };
    let (mut speed, mut speeds, mut mhz, mut clocks) = (0.0, 0, 0.0, 0);
    for r in readings {
        let (dpc, interrupt, performance, limit) = (share(r.dpc), share(r.interrupt), positive(r.performance), share(r.limit));
        if dpc.is_some() || interrupt.is_some() {
            let t = DriverTime {
                cpu: r.cpu,
                dpc: dpc.unwrap_or(0.0),
                interrupt: interrupt.unwrap_or(0.0),
            };
            if s.drivers.is_none_or(|d| t.total() > d.total()) {
                s.drivers = Some(t);
            }
        }
        if let Some(p) = performance {
            speed += p;
            speeds += 1;
            if let Some(rated) = positive(r.rated_mhz).filter(|m| *m > 0.0) {
                mhz += rated * p / 100.0;
                clocks += 1;
            }
        }
        if let Some(l) = limit {
            s.limit_percent = Some(s.limit_percent.map_or(l, |m: f64| m.min(l)));
        }
        if dpc.is_some() || interrupt.is_some() || performance.is_some() || limit.is_some() {
            s.processors += 1;
        }
    }
    s.speed_percent = mean(speed, speeds);
    s.mhz = mean(mhz, clocks);
    s
}

/// One wake-up of the measuring thread: when, from the start of the test,
/// and how much later than asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub at_ms: u32,
    pub late_us: u32,
}

impl Sample {
    /// Saturates instead of wrapping: a delay too long for the field
    /// still reads as the longest there is.
    pub fn new(since_start: Duration, late: Duration) -> Self {
        Sample {
            at_ms: u32::try_from(since_start.as_millis()).unwrap_or(u32::MAX),
            late_us: u32::try_from(late.as_micros()).unwrap_or(u32::MAX),
        }
    }
}

/// How late a high-priority thread woke from a short timer: what a
/// program that has to be on time (sound, a game's frame) experiences.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lateness {
    pub wakes: usize,
    pub median_us: u32,
    pub p99_us: u32,
    pub max_us: u32,
    /// The second of the test the longest delay was in, from 1.
    pub max_second: u32,
    /// Wake-ups later than a small and a default sound block.
    pub over_small_block: usize,
    pub over_default_block: usize,
    /// The longest delay in each second of the test.
    pub per_second_us: Vec<u32>,
}

/// Nearest-rank percentile of sorted values.
fn percentile(sorted: &[u32], p: f64) -> u32 {
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

impl Lateness {
    /// `None` without a single wake-up. Samples may come in any order.
    /// A run always ends a moment after the time it was asked for, and
    /// its last wake-up can land just past it; that belongs to the last
    /// second asked for, not to an extra one.
    pub fn from_samples(samples: &[Sample], measured_ms: u64, planned_secs: u32) -> Option<Self> {
        let worst = samples.iter().max_by_key(|s| (s.late_us, std::cmp::Reverse(s.at_ms)))?;
        let mut sorted: Vec<u32> = samples.iter().map(|s| s.late_us).collect();
        sorted.sort_unstable();
        let secs = usize::try_from(measured_ms.div_ceil(1000).min(u64::from(planned_secs)))
            .unwrap_or(usize::MAX)
            .clamp(1, 24 * 3600);
        let slot = |at_ms: u32| ((at_ms / 1000) as usize).min(secs - 1);
        let mut per_second_us = vec![0u32; secs];
        for s in samples {
            let i = slot(s.at_ms);
            per_second_us[i] = per_second_us[i].max(s.late_us);
        }
        Some(Lateness {
            wakes: samples.len(),
            median_us: percentile(&sorted, 0.5),
            p99_us: percentile(&sorted, 0.99),
            max_us: worst.late_us,
            max_second: slot(worst.at_ms) as u32 + 1,
            over_small_block: sorted.iter().filter(|&&l| l > SMALL_BLOCK_US).count(),
            over_default_block: sorted.iter().filter(|&&l| l > DEFAULT_BLOCK_US).count(),
            per_second_us,
        })
    }

    pub fn severity(&self) -> Severity {
        delay_severity(self.max_us)
    }
}

/// How much a delay of `late_us` matters for sound.
pub fn delay_severity(late_us: u32) -> Severity {
    if late_us > DEFAULT_BLOCK_US {
        Severity::Bad
    } else if late_us > SMALL_BLOCK_US {
        Severity::Caution
    } else {
        Severity::Good
    }
}

/// "0.4 ms", "2.7 ms", "14 ms".
pub fn ms(us: u32) -> String {
    if us < 10_000 {
        format!("{:.1} ms", f64::from(us) / 1000.0)
    } else {
        format!("{:.0} ms", f64::from(us) / 1000.0)
    }
}

/// Live state for the window while it measures. Every field can be read
/// from another thread.
#[derive(Debug, Default)]
pub struct LatencyProgress {
    pub cancel: AtomicBool,
    pub elapsed_ms: AtomicU64,
    /// The longest wake-up delay so far.
    pub worst_us: AtomicU32,
    /// The counters' readings, one per second as they arrive.
    pub seconds: Mutex<Vec<Second>>,
}

impl LatencyProgress {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn seconds(&self) -> Vec<Second> {
        self.seconds.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Plan {
    Balanced,
    HighPerformance,
    PowerSaver,
    /// Any other plan, by the name it was given.
    Other(String),
}

impl Plan {
    pub fn label(&self) -> &str {
        match self {
            Plan::Balanced => "Balanced",
            Plan::HighPerformance => "High performance",
            Plan::PowerSaver => "Power saver",
            Plan::Other(name) => name,
        }
    }
}

/// The power settings that decide how fast the processor may run.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Power {
    pub plan: Option<Plan>,
    /// The plan's maximum and minimum processor state for the power
    /// source in use, percent.
    pub max_state: Option<u32>,
    pub min_state: Option<u32>,
    /// `None` when Windows doesn't know.
    pub on_battery: Option<bool>,
    pub energy_saver: Option<bool>,
}

/// Times the firmware held a processor below full speed, from
/// Kernel-Processor-Power event 37. Windows logs one per processor, so a
/// single slowdown of an 8-core processor is 8 reports.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FirmwareLimits {
    pub reports: usize,
    /// Different processors the reports name.
    pub processors: usize,
    pub last: Option<DateTime<Local>>,
    /// The longest stretch one report gave.
    pub longest_secs: Option<u64>,
}

/// One event 37: when, which processor, and how long it had been held
/// back since the last report.
#[derive(Debug, PartialEq)]
struct LimitReport {
    time: Option<DateTime<Local>>,
    cpu: Option<Cpu>,
    secs: Option<u64>,
}

/// `None` for any other event.
fn parse_firmware_limit(xml: &str) -> Option<LimitReport> {
    let (id, time) = crate::boot::header(xml);
    if id != 37 || !xml.contains("Microsoft-Windows-Kernel-Processor-Power") {
        return None;
    }
    let num = |name: &str| crate::boot::data(xml, name).and_then(|v| v.trim().parse::<u64>().ok());
    let cpu = match (num("Group"), num("Number")) {
        (Some(g), Some(n)) => Some(Cpu {
            group: u16::try_from(g).ok()?,
            number: u16::try_from(n).ok()?,
        }),
        _ => None,
    };
    Some(LimitReport {
        time,
        cpu,
        secs: num("CapDurationInSeconds"),
    })
}

impl FirmwareLimits {
    pub fn from_events(events: &[String]) -> Self {
        let mut f = FirmwareLimits::default();
        let mut cpus: Vec<Cpu> = Vec::new();
        for r in events.iter().filter_map(|x| parse_firmware_limit(x)) {
            f.reports += 1;
            f.last = f.last.max(r.time);
            f.longest_secs = f.longest_secs.max(r.secs);
            if let Some(c) = r.cpu.filter(|c| !cpus.contains(c)) {
                cpus.push(c);
            }
        }
        f.processors = cpus.len();
        f
    }
}

/// Virtual machines name their maker in the firmware's own tables; these
/// are the ones that never describe a physical PC.
pub fn virtual_machine(manufacturer: &str, model: &str) -> Option<&'static str> {
    let (maker, model) = (manufacturer.to_ascii_lowercase(), model.to_ascii_lowercase());
    if maker.contains("microsoft") && model.contains("virtual machine") {
        Some("Hyper-V")
    } else if maker.contains("vmware") || model.starts_with("vmware") {
        Some("VMware")
    } else if maker.contains("innotek") || model.contains("virtualbox") {
        Some("VirtualBox")
    } else if maker.starts_with("qemu") {
        Some("QEMU")
    } else if maker.contains("parallels") {
        Some("Parallels")
    } else if maker == "xen" {
        Some("Xen")
    } else {
        None
    }
}

/// Whether programs were held up during this run, from the wake-ups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Long enough to matter: Caution or Bad, by the longest delay.
    Yes(Severity),
    No,
    NotMeasured,
}

/// Whether the processor was held below full speed during this run, from
/// the limit Windows reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slowed {
    /// Held below 90% of its rated speed, the line for a caution.
    Yes,
    /// Held below full speed, but by less than that.
    Slightly,
    No,
    NotMeasured,
    /// In a virtual machine, whatever the counters said.
    NotJudged,
}

/// What this run established, in one place. The verdict, the findings
/// and the Details are all read from it, so they can't disagree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Assessment {
    pub held: Held,
    pub slowed: Slowed,
    /// The lowest limit, the seconds below full speed, and the seconds
    /// with a reading; on a real processor only.
    pub limit: Option<(f64, usize, usize)>,
    /// The plan's main maximum processor state, when it caps the
    /// processor; a setting in force, so a cause, not a measurement.
    pub plan_cap: Option<u32>,
    pub memory_tight: bool,
}

/// The note when the timer couldn't be used.
pub fn timer_failed(reason: &str) -> String {
    format!("How late programs wake couldn't be measured: {reason}.")
}

/// The note when the counters couldn't be read.
pub fn counters_failed(reason: &str) -> String {
    format!("Time in drivers and processor speed couldn't be read: {reason}.")
}

/// Why nothing at all was measured: both reasons, once each.
pub fn nothing_measured(timer: &str, counters: &str) -> String {
    format!("{} {}", timer_failed(timer), counters_failed(counters))
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LatencyReport {
    /// How long it was meant to measure, and how long it did.
    pub planned_secs: u32,
    pub measured_ms: u64,
    pub stopped: bool,
    /// `None` when the timer couldn't be used; the reason is in `notes`.
    pub lateness: Option<Lateness>,
    pub seconds: Vec<Second>,
    /// Logical processors in all groups.
    pub processors: Option<u32>,
    pub power: Power,
    pub firmware_limits: Option<FirmwareLimits>,
    pub memory: Option<Memory>,
    /// The hypervisor, when this is a virtual machine.
    pub virtual_machine: Option<String>,
    pub notes: Vec<String>,
}

impl LatencyReport {
    /// The second whose busiest processor spent the most time in drivers.
    pub fn busiest_drivers(&self) -> Option<(usize, DriverTime)> {
        self.seconds.iter().enumerate().filter_map(|(i, s)| Some((i, s.drivers?))).fold(
            None,
            |best: Option<(usize, DriverTime)>, (i, d)| match best {
                Some((_, b)) if b.total() >= d.total() => best,
                _ => Some((i, d)),
            },
        )
    }

    /// Average speed against rated and average clock, over the seconds
    /// that had them.
    pub fn speed(&self) -> Option<(f64, Option<f64>)> {
        let avg = |f: fn(&Second) -> Option<f64>| {
            let v: Vec<f64> = self.seconds.iter().filter_map(f).collect();
            (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        };
        Some((avg(|s| s.speed_percent)?, avg(|s| s.mhz)))
    }

    /// The lowest speed limit seen, in how many seconds the processor was
    /// below full speed, and how many seconds had a reading at all.
    pub fn lowest_limit(&self) -> Option<(f64, usize, usize)> {
        let limits: Vec<f64> = self.seconds.iter().filter_map(|s| s.limit_percent).collect();
        let lowest = limits.iter().copied().reduce(f64::min)?;
        Some((lowest, limits.iter().filter(|l| **l < FULL_SPEED).count(), limits.len()))
    }

    /// Decides what this run established; see [`Assessment`].
    pub fn assessment(&self) -> Assessment {
        let vm = self.virtual_machine.is_some();
        let held = match &self.lateness {
            None => Held::NotMeasured,
            Some(l) if l.severity() >= Severity::Caution => Held::Yes(l.severity()),
            Some(_) => Held::No,
        };
        let limit = self.lowest_limit().filter(|_| !vm);
        let slowed = match limit {
            _ if vm => Slowed::NotJudged,
            None => Slowed::NotMeasured,
            Some((_, 0, _)) => Slowed::No,
            Some((lowest, _, _)) if lowest < LIMIT_CAUTION => Slowed::Yes,
            Some(_) => Slowed::Slightly,
        };
        Assessment {
            held,
            slowed,
            limit,
            // A virtual machine's plan doesn't set a real processor's speed.
            plan_cap: self.power.max_state.filter(|&m| m < 100 && !vm),
            memory_tight: self
                .memory
                .as_ref()
                .is_some_and(|m| m.commit_fraction().is_some_and(|f| f >= COMMIT_TIGHT)),
        }
    }

    /// Whether any reading at all came in.
    fn anything_read(&self) -> bool {
        self.lateness.is_some() || self.seconds.iter().any(|s| s.processors > 0 || s.page_reads.is_some())
    }

    /// Average and highest reads from the disk to bring memory back.
    pub fn page_reads(&self) -> Option<(f64, f64)> {
        let v: Vec<f64> = self.seconds.iter().filter_map(|s| s.page_reads).collect();
        let max = v.iter().copied().reduce(f64::max)?;
        Some((v.iter().sum::<f64>() / v.len() as f64, max))
    }

    /// The most processors that answered in any second.
    pub fn processors_read(&self) -> u32 {
        self.seconds.iter().map(|s| s.processors).max().unwrap_or(0)
    }

    /// The evidence, as label and value, for the window and the terminal.
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let not = || "not measured".to_string();
        let secs = self.measured_ms as f64 / 1000.0;
        let mut rows = vec![(
            "Measured for",
            if self.stopped {
                format!("{secs:.1} of {} s, stopped early", self.planned_secs)
            } else {
                format!("{secs:.0} s")
            },
        )];
        match &self.lateness {
            Some(l) => {
                rows.push((
                    "Wake-ups",
                    format!("{}, half under {} late, 99% under {}", l.wakes, ms(l.median_us), ms(l.p99_us)),
                ));
                rows.push(("Longest delay", format!("{}, in second {}", ms(l.max_us), l.max_second)));
            }
            None => rows.push(("Wake-ups", not())),
        }
        rows.push((
            "Time in drivers",
            self.busiest_drivers().map_or_else(not, |(i, d)| {
                format!("at most {:.1}% of processor {}, in second {}", d.total(), d.cpu.label(), i + 1)
            }),
        ));
        if self.virtual_machine.is_none() {
            rows.push((
                "Processor speed",
                self.speed().map_or_else(not, |(p, mhz)| {
                    let clock = mhz.map(|m| format!(", about {m:.0} MHz")).unwrap_or_default();
                    format!("{p:.0}% of rated on average{clock}")
                }),
            ));
            rows.push((
                "Speed limit",
                self.assessment().limit.map_or_else(not, |(lowest, n, read)| {
                    if n == 0 {
                        "none".to_string()
                    } else {
                        format!("down to {lowest:.0}%, {}", in_seconds(n, read))
                    }
                }),
            ));
        }
        let p = &self.power;
        let mut plan = p.plan.as_ref().map_or_else(|| "unknown".to_string(), |p| p.label().to_string());
        if let (Some(min), Some(max)) = (p.min_state, p.max_state) {
            plan.push_str(&format!(", processor {min}% to {max}% (main setting)"));
        }
        rows.push(("Power plan", plan));
        let source = match p.on_battery {
            Some(true) => "battery",
            Some(false) => "mains",
            None => "unknown",
        };
        let saver = match p.energy_saver {
            Some(true) => ", energy saver on",
            Some(false) => ", energy saver off",
            None => "",
        };
        rows.push(("Running on", format!("{source}{saver}")));
        if let Some(f) = &self.firmware_limits {
            rows.push((
                "Firmware limits, 7 days",
                match (f.reports, f.processors) {
                    (0, _) => "none".to_string(),
                    (n, 0) => crate::format::count(n as u64, "report"),
                    (n, p) => format!(
                        "{}, {}",
                        crate::format::count(n as u64, "report"),
                        crate::format::count(p as u64, "processor")
                    ),
                },
            ));
        }
        if let Some(m) = &self.memory {
            rows.push((
                "Memory in use",
                format!(
                    "{} of {}",
                    crate::format_bytes(m.total.saturating_sub(m.available)),
                    crate::format_bytes(m.total)
                ),
            ));
            rows.push((
                "Promised to programs",
                format!("{} of {}", crate::format_bytes(m.commit_used), crate::format_bytes(m.commit_limit)),
            ));
        }
        if let Some((avg, max)) = self.page_reads() {
            rows.push(("Memory read from disk", format!("{avg:.0} a second on average, at most {max:.0}")));
        }
        let read = self.processors_read();
        rows.push((
            "Processors read",
            match self.processors {
                Some(all) => format!("{read} of {all}"),
                None => read.to_string(),
            },
        ));
        rows
    }

    /// The answer in one sentence, from [`Self::assessment`]: what held
    /// programs up, then what slowed the processor, then memory. Every
    /// finding of Caution or worse has its part in it, and nothing else
    /// in it alarms.
    pub fn verdict(&self) -> String {
        let a = self.assessment();
        let memory = if a.memory_tight { "; memory is nearly used up" } else { "" };
        if !self.anything_read() {
            // Settings read after the run still stand.
            let cap = a
                .plan_cap
                .map(|c| format!("; the power plan caps the processor at {c}%"))
                .unwrap_or_default();
            return format!("Nothing was measured{cap}{memory}.");
        }
        let held = match (a.held, &self.lateness) {
            (Held::Yes(severity), Some(l)) => format!(
                "Programs were held up for as long as {}, {}",
                ms(l.max_us),
                if severity == Severity::Bad {
                    "long enough that sound can crackle"
                } else {
                    "enough for crackles in music software set to low latency"
                }
            ),
            (Held::No, _) => "The test program woke on time".into(),
            _ => "How late programs woke couldn't be measured".into(),
        };
        let slowed = match (a.slowed, a.limit, a.plan_cap) {
            (Slowed::Yes, Some((lowest, n, read)), cap) => format!(
                "the processor was held to {lowest:.0}% of its rated speed {}{}",
                in_seconds(n, read),
                also_cap(cap)
            ),
            (Slowed::Slightly, Some((lowest, n, read)), cap) => format!(
                "the processor's speed was limited to {lowest:.0}% {}{}",
                in_seconds(n, read),
                also_cap(cap)
            ),
            (Slowed::No, _, Some(cap)) => format!("the processor wasn't slowed down, but the power plan caps it at {cap}%"),
            (Slowed::No, _, None) => "nothing slowed the processor down".into(),
            (Slowed::NotJudged, _, _) => "in a virtual machine the processor's speed can't be judged".into(),
            (_, _, Some(cap)) => format!("the processor's speed limit couldn't be read, and the power plan caps it at {cap}%"),
            _ => "whether the processor was slowed down couldn't be read".into(),
        };
        format!("{held}; {slowed}{memory}.")
    }

    /// The worst finding's severity, which is also how the verdict reads.
    pub fn severity(&self) -> Severity {
        self.findings().iter().map(|f| f.severity).max().unwrap_or(Severity::Good)
    }

    /// How the headline looks: the worst finding's severity, or `None`
    /// (neutral) when the run established neither good nor bad.
    pub fn tone(&self) -> Option<Severity> {
        let worst = self.severity();
        let a = self.assessment();
        let nothing = a.held == Held::NotMeasured && matches!(a.slowed, Slowed::NotMeasured | Slowed::NotJudged);
        (worst >= Severity::Caution || !nothing).then_some(worst)
    }

    /// The Limit tile: value, caption and tone (`None` for neutral).
    pub fn limit_tile(&self) -> (String, String, Option<Severity>) {
        let a = self.assessment();
        match (a.slowed, a.limit) {
            (Slowed::Yes | Slowed::Slightly, Some((lowest, n, read))) => (
                format!("{lowest:.0}%"),
                format!("{n} of {}", crate::format::count(read as u64, "second")),
                Some(if a.slowed == Slowed::Yes {
                    Severity::Caution
                } else {
                    Severity::Info
                }),
            ),
            // The counter showed none, but the plan's cap is in force.
            (Slowed::No, _) if a.plan_cap.is_some() => ("None".into(), "but the plan caps it".into(), None),
            (Slowed::No, _) => ("None".into(), "full speed".into(), Some(Severity::Good)),
            (Slowed::NotJudged, _) => ("–".into(), "Virtual machine".into(), None),
            _ => ("–".into(), "Not measured".into(), None),
        }
    }

    pub fn findings(&self) -> Vec<Finding> {
        let a = self.assessment();
        let mut f = Vec::new();
        if let Some(vm) = &self.virtual_machine {
            f.push(Finding {
                severity: Severity::Info,
                title: format!("This is a virtual machine ({vm})"),
                detail: "Its processors are shared with the PC it runs on, so delays here usually come from there, and its speed readings don't describe a real processor. Run the check on the PC itself to judge the hardware.".into(),
                help: "latency/virtual-machine",
            });
        }
        if let Some(l) = &self.lateness {
            let drivers = self
                .seconds
                .get(l.max_second as usize - 1)
                .and_then(|s| s.drivers)
                .map(|d| {
                    format!(
                        " In that second, processor {} spent {:.1}% of its time in drivers.",
                        d.cpu.label(),
                        d.total()
                    )
                })
                .unwrap_or_default();
            let at = format!("in second {}", l.max_second);
            let (title, detail) = match l.severity() {
                Severity::Bad => (
                    format!("Programs were held up for as long as {}", ms(l.max_us)),
                    format!(
                        "A program asking to be woken 1 ms later, again and again, woke more than 10 ms late {}, the worst {at}. Windows plays sound in 10 ms blocks, so a delay this long can make it crackle and games stutter. Drivers (Wi-Fi, Bluetooth, network, graphics, audio, USB) are the usual cause.{drivers}",
                        crate::format::times(l.over_default_block as u64)
                    ),
                ),
                Severity::Caution => (
                    format!("Programs were held up for as long as {}", ms(l.max_us)),
                    format!(
                        "A program asking to be woken 1 ms later, again and again, woke more than 2.7 ms late {}, the worst {at}. That is fine for most sound, which Windows plays in 10 ms blocks, but music software and games set to low latency can crackle.{drivers}",
                        crate::format::times(l.over_small_block as u64)
                    ),
                ),
                _ => {
                    // The test program wasn't pinned, so a processor busy
                    // with drivers may not have held it up. DRIVERS_NOTABLE
                    // only decides when to say so; it judges nothing.
                    let busiest = self
                        .busiest_drivers()
                        .map(|(i, d)| {
                            let took = format!(
                                "took at most {:.1}% of any processor's time (processor {}, second {}).",
                                d.total(),
                                d.cpu.label(),
                                i + 1
                            );
                            if d.total() >= DRIVERS_NOTABLE {
                                format!(" It may have run on a quieter processor: drivers {took}")
                            } else {
                                format!(" Drivers {took}")
                            }
                        })
                        .unwrap_or_default();
                    (
                        format!("The test program woke on time: at most {} late", ms(l.max_us)),
                        format!(
                            "PC Tools' test program asks to be woken 1 ms later, again and again. It woke {}, half the time under {} late, and never late enough to make sound crackle.{busiest}",
                            crate::format::times(l.wakes as u64),
                            ms(l.median_us)
                        ),
                    )
                }
            };
            f.push(Finding {
                severity: l.severity(),
                title,
                detail,
                help: "latency/late-wakeups",
            });
        }
        let read = self.processors_read();
        if let Some(all) = self.processors.filter(|&all| read > 0 && read < all) {
            f.push(Finding {
                severity: Severity::Info,
                title: format!("Only {read} of {all} processors could be read"),
                detail: "Windows gave counters for some processors only, so time in drivers on the others wasn't measured.".into(),
                help: "latency/driver-time",
            });
        }
        if let (Slowed::Yes | Slowed::Slightly, Some((lowest, seconds, read))) = (a.slowed, a.limit) {
            let plan = match self.power.max_state {
                Some(m) if m < 100 => format!(" The power plan's main setting allows only {m}%, which may explain it."),
                Some(_) => " The power plan's main setting allows full speed, so something else likely set the limit: usually heat or a laptop's power budget, sometimes energy saver or the power mode setting.".into(),
                None => " The power plan's limit couldn't be read.".into(),
            };
            f.push(Finding {
                severity: if a.slowed == Slowed::Yes {
                    Severity::Caution
                } else {
                    Severity::Info
                },
                title: format!(
                    "The processor was held to {lowest:.0}% of its rated speed {}",
                    in_seconds(seconds, read)
                ),
                detail: format!("Windows reported a limit on how fast the processor may run.{plan}"),
                help: "latency/speed-limit",
            });
        }
        if let Some(m) = a.plan_cap {
            f.push(Finding {
                severity: Severity::Caution,
                title: format!("The power plan lets the processor reach only {m}% of its speed"),
                detail: "\"Maximum processor state\" in the plan's advanced settings is below 100%. It saves power and heat, and can slow everything down. Set it to 100% while playing or recording.".into(),
                help: "latency/power",
            });
        }
        if self.power.plan == Some(Plan::PowerSaver) {
            f.push(Finding {
                severity: Severity::Info,
                title: "The Power saver plan is on".into(),
                detail: "It runs the processor slower to save energy. Balanced is the usual choice; it speeds up when there is work."
                    .into(),
                help: "latency/power",
            });
        }
        if self.power.energy_saver == Some(true) {
            f.push(Finding {
                severity: Severity::Info,
                title: "Energy saver is on".into(),
                detail: "It saves power by holding back what runs in the background. Turn it off in Settings, System, Power while playing or recording.".into(),
                help: "latency/power",
            });
        }
        if self.power.on_battery == Some(true) {
            f.push(Finding {
                severity: Severity::Info,
                title: "Running on battery".into(),
                detail: "Laptops usually run slower on battery to make it last. Measure again with the charger in to compare.".into(),
                help: "latency/power",
            });
        }
        if let Some(fl) = self.firmware_limits.as_ref().filter(|f| f.reports > 0) {
            let processors = match fl.processors {
                0 => String::new(),
                n => format!(" for {}", crate::format::count(n as u64, "processor")),
            };
            let longest = fl
                .longest_secs
                .filter(|&s| s > 0)
                .map(|s| format!(", the longest stretch {}", stretch(s)))
                .unwrap_or_default();
            // Only what this run measured can say it didn't happen now.
            let now = if a.slowed == Slowed::No && a.plan_cap.is_none() {
                " While measuring, the processor had no limit."
            } else {
                ""
            };
            f.push(Finding {
                severity: Severity::Info,
                title: format!("The firmware held the processor below full speed in the last {FIRMWARE_DAYS} days"),
                detail: format!(
                    "Windows logged it {}{processors}{longest}, the last on {}. The PC's firmware (BIOS or UEFI) usually does this because of heat, a power limit set in it or a weak power supply, or after a change of power settings.{now}",
                    crate::format::times(fl.reports as u64),
                    fl.last
                        .map(|t| t.format("%-d %b %H:%M").to_string())
                        .unwrap_or_else(|| "an unknown date".into())
                ),
                help: "latency/firmware-limit",
            });
        }
        if let Some(m) = self.memory.as_ref().filter(|_| a.memory_tight) {
            f.push(Finding {
                severity: Severity::Caution,
                title: "Memory is nearly used up".into(),
                detail: format!(
                    "{} of {} promised to programs. Windows then moves parts of programs to the disk and reads them back when they are needed, which makes games and video pause.",
                    crate::format_bytes(m.commit_used),
                    crate::format_bytes(m.commit_limit)
                ),
                help: "memory/commit",
            });
        }
        f.sort_by_key(|f| std::cmp::Reverse(f.severity));
        f
    }
}

/// "in 1 of 1 second", "in 4 of 15 seconds".
fn in_seconds(n: usize, of: usize) -> String {
    format!("in {n} of {}", crate::format::count(of as u64, "second"))
}

/// The plan's cap, said after a measured limit.
fn also_cap(cap: Option<u32>) -> String {
    cap.map(|c| format!(", and the power plan caps it at {c}%")).unwrap_or_default()
}

/// "45 seconds", "7 minutes", "3 hours".
fn stretch(secs: u64) -> String {
    match secs {
        s if s < 120 => crate::format::count(s, "second"),
        s if s < 7200 => crate::format::count((s + 30) / 60, "minute"),
        s => crate::format::count((s + 1800) / 3600, "hour"),
    }
}

#[cfg(test)]
mod tests;
