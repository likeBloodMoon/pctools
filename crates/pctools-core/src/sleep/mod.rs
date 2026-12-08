//! Sleep and battery: how fast the battery drains while the PC sleeps,
//! what woke it, what keeps it awake now, and how worn the battery is.
//! Pure parsing of what Windows records; pctools-win collects it.

use chrono::{DateTime, Local, NaiveDateTime, Utc};
use serde::Serialize;

use crate::boot::{data, header};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Battery {
    pub name: String,
    pub chemistry: String,
    /// Milliwatt-hours, as the battery reports them.
    pub design_mwh: u64,
    pub full_mwh: u64,
    pub cycles: Option<u32>,
}

impl Battery {
    /// How much of its original capacity the battery still holds.
    pub fn health_percent(&self) -> Option<f64> {
        (self.design_mwh > 0 && self.full_mwh > 0).then(|| self.full_mwh as f64 * 100.0 / self.design_mwh as f64)
    }
}

/// One line of the battery report's recent usage.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub time: NaiveDateTime,
    /// "Active", "Suspend", "ConnectedStandby", "ReportGenerated"...
    pub kind: String,
    pub on_ac: bool,
    pub charge_mwh: Option<u64>,
    pub full_mwh: Option<u64>,
}

/// A stretch asleep on battery, and what it cost.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Drain {
    pub from: NaiveDateTime,
    pub hours: f64,
    /// Of a full charge.
    pub percent: f64,
    pub per_hour: f64,
    /// Modern Standby (S0) rather than classic sleep (S3).
    pub standby: bool,
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let at = tag.find(&key)? + key.len();
    let end = tag[at..].find('"')?;
    Some(tag[at..at + end].to_string())
}

fn element(block: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let at = block.find(&open)? + open.len();
    let end = block[at..].find(&format!("</{name}>"))?;
    Some(block[at..at + end].trim().to_string())
}

fn local_time(text: &str) -> Option<NaiveDateTime> {
    let text = text.trim();
    let text = text.split(['.', 'Z', '+']).next()?;
    NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S").ok()
}

/// The batteries and recent usage from `powercfg /batteryreport /xml`.
pub fn parse_battery_report(xml: &str) -> (Vec<Battery>, Vec<Usage>) {
    let mut batteries = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<Battery>") {
        let Some(len) = rest[start..].find("</Battery>") else { break };
        let block = &rest[start..start + len];
        let num = |n: &str| element(block, n).and_then(|v| v.parse::<u64>().ok());
        let name = [element(block, "Manufacturer"), element(block, "Id")]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        batteries.push(Battery {
            name,
            chemistry: element(block, "Chemistry").unwrap_or_default(),
            design_mwh: num("DesignCapacity").unwrap_or(0),
            full_mwh: num("FullChargeCapacity").unwrap_or(0),
            cycles: num("CycleCount").and_then(|c| u32::try_from(c).ok()).filter(|&c| c > 0),
        });
        rest = &rest[start + len..];
    }
    let mut usage = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<UsageEntry ") {
        let end = rest[start..].find('>').map_or(rest.len(), |e| start + e);
        let tag = &rest[start..end];
        let time = attr(tag, "LocalTimestamp")
            .or_else(|| attr(tag, "Timestamp"))
            .and_then(|t| local_time(&t));
        if let (Some(time), Some(kind)) = (time, attr(tag, "EntryType")) {
            let num = |n: &str| attr(tag, n).and_then(|v| v.parse::<u64>().ok());
            usage.push(Usage {
                time,
                kind,
                on_ac: attr(tag, "Ac").is_some_and(|v| v == "1"),
                charge_mwh: num("ChargeCapacity"),
                full_mwh: num("FullChargeCapacity"),
            });
        }
        rest = &rest[end..];
    }
    usage.sort_by_key(|u| u.time);
    (batteries, usage)
}

/// Each sleep on battery of half an hour or more, with how much charge it
/// took. Shorter naps say too little to be fair.
pub fn sleep_drains(usage: &[Usage]) -> Vec<Drain> {
    usage
        .windows(2)
        .filter_map(|w| {
            let (a, b) = (&w[0], &w[1]);
            let standby = a.kind.eq_ignore_ascii_case("ConnectedStandby");
            if !(standby || a.kind.eq_ignore_ascii_case("Suspend")) || a.on_ac || b.on_ac {
                return None;
            }
            let hours = (b.time - a.time).num_seconds() as f64 / 3600.0;
            let full = a.full_mwh.or(b.full_mwh).filter(|&f| f > 0)? as f64;
            let used = a.charge_mwh? as f64 - b.charge_mwh? as f64;
            (hours >= 0.5 && used >= 0.0).then(|| {
                let percent = used * 100.0 / full;
                Drain {
                    from: a.time,
                    hours,
                    percent,
                    per_hour: percent / hours,
                    standby,
                }
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WakeKind {
    Button,
    Device,
    Timer,
    Unknown,
}

/// One return from sleep, from Power-Troubleshooter event 1.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Wake {
    pub slept: Option<DateTime<Local>>,
    pub woke: Option<DateTime<Local>>,
    pub kind: WakeKind,
    /// What Windows names as the cause: "Power Button", "Device -USB Composite Device".
    pub source: String,
    /// For a timer: the program or task that set it.
    pub timer: Option<String>,
}

fn utc(text: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|t| t.with_timezone(&Utc).with_timezone(&Local))
}

pub fn parse_wake(xml: &str) -> Option<Wake> {
    let (id, logged) = header(xml);
    if id != 1 || !xml.contains("Power-Troubleshooter") {
        return None;
    }
    let source = data(xml, "WakeSourceText").unwrap_or_default().trim().to_string();
    let timer = [data(xml, "WakeTimerOwner"), data(xml, "WakeTimerContext")]
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty());
    let lower = source.to_ascii_lowercase();
    let kind = if timer.is_some() || lower.starts_with("timer") {
        WakeKind::Timer
    } else if lower.contains("button") || lower.contains("lid") {
        WakeKind::Button
    } else if lower.starts_with("device") || lower.contains("usb") || lower.contains("hid") {
        WakeKind::Device
    } else {
        WakeKind::Unknown
    };
    Some(Wake {
        slept: data(xml, "SleepTime").and_then(|t| utc(&t)),
        woke: data(xml, "WakeTime").and_then(|t| utc(&t)).or(logged),
        kind,
        source: source.trim_start_matches("Device -").trim().to_string(),
        timer,
    })
}

/// Something keeping the PC or the screen awake right now, from
/// `powercfg /requests`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Blocker {
    /// DISPLAY, SYSTEM, AWAYMODE, EXECUTION...
    pub keeps: String,
    /// DRIVER, PROCESS, SERVICE.
    pub kind: String,
    pub name: String,
    pub reason: String,
}

/// Section names are the same in every Windows language; entries start with
/// "[KIND]". Anything else ("None.", in whatever language) is skipped.
pub fn parse_requests(out: &str) -> Vec<Blocker> {
    let mut found: Vec<Blocker> = Vec::new();
    let mut section = String::new();
    let mut in_entry = false;
    for line in out.lines().map(str::trim) {
        if line.is_empty() {
            in_entry = false;
        } else if line.ends_with(':') && line[..line.len() - 1].chars().all(|c| c.is_ascii_uppercase()) {
            section = line.trim_end_matches(':').to_string();
            in_entry = false;
        } else if let Some(rest) = line.strip_prefix('[')
            && let Some((kind, name)) = rest.split_once(']')
        {
            let name = name.trim();
            // A process shows as \Device\HarddiskVolume3\...\app.exe: the file name is enough.
            let short = name.rsplit('\\').next().unwrap_or(name);
            found.push(Blocker {
                keeps: section.clone(),
                kind: kind.to_string(),
                name: if kind == "PROCESS" { short.to_string() } else { name.to_string() },
                reason: String::new(),
            });
            in_entry = true;
        } else if in_entry && let Some(last) = found.last_mut() {
            if !last.reason.is_empty() {
                last.reason.push(' ');
            }
            last.reason.push_str(line);
        }
    }
    found
}

/// A wake timer, from `powercfg /waketimers`: who set it and, for a task,
/// which one (the part in single quotes).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WakeTimer {
    pub owner: String,
    pub task: Option<String>,
}

pub fn parse_wake_timers(out: &str) -> Vec<WakeTimer> {
    let mut timers: Vec<WakeTimer> = Vec::new();
    for line in out.lines().map(str::trim) {
        if let (Some(open), Some(close)) = (line.find('['), line.find(']'))
            && open < close
            && line[open + 1..close].chars().all(|c| c.is_ascii_uppercase())
        {
            let owner = line[close + 1..].trim();
            let owner = owner.split(" expires").next().unwrap_or(owner).trim();
            let owner = match (owner.rfind('('), owner.rfind(')')) {
                (Some(a), Some(b)) if a < b => owner[a + 1..b].to_string(),
                _ => owner.rsplit('\\').next().unwrap_or(owner).to_string(),
            };
            timers.push(WakeTimer { owner, task: None });
        } else if let Some(last) = timers.last_mut()
            && last.task.is_none()
            && let (Some(a), Some(b)) = (line.find('\''), line.rfind('\''))
            && a < b
        {
            last.task = Some(line[a + 1..b].to_string());
        }
    }
    timers
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SleepReport {
    pub batteries: Vec<Battery>,
    pub drains: Vec<Drain>,
    pub wakes: Vec<Wake>,
    /// `None` when it couldn't be read (it needs admin).
    pub blockers: Option<Vec<Blocker>>,
    pub timers: Option<Vec<WakeTimer>>,
    /// Devices allowed to wake the PC.
    pub wake_devices: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Severity {
    Good,
    Info,
    Caution,
    Bad,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub help: &'static str,
}

/// Drain per hour above which sleep is costing real battery. Modern Standby
/// keeps the network up, so it gets more room than classic sleep.
const DRAIN_LIMIT_STANDBY: f64 = 1.5;
const DRAIN_LIMIT_SLEEP: f64 = 0.8;

fn when(t: Option<DateTime<Local>>) -> String {
    t.map(|t| t.format("%-d %b %H:%M").to_string())
        .unwrap_or_else(|| "unknown time".into())
}

impl SleepReport {
    /// Median drain per hour while asleep, if there's enough to judge.
    pub fn typical_drain(&self) -> Option<f64> {
        let mut rates: Vec<f64> = self.drains.iter().map(|d| d.per_hour).collect();
        if rates.is_empty() {
            return None;
        }
        rates.sort_by(f64::total_cmp);
        Some(rates[rates.len() / 2])
    }

    /// Wakes not caused by a person: timers and unknown devices.
    pub fn unattended_wakes(&self) -> impl Iterator<Item = &Wake> {
        self.wakes.iter().filter(|w| w.kind == WakeKind::Timer)
    }

    pub fn findings(&self) -> Vec<Finding> {
        let mut f = Vec::new();
        for b in &self.batteries {
            if let Some(h) = b.health_percent() {
                let cycles = b.cycles.map(|c| format!(" after {c} charge cycles")).unwrap_or_default();
                let (severity, title) = match h {
                    h if h < 60.0 => (Severity::Bad, format!("The battery holds only {h:.0}% of its original charge")),
                    h if h < 80.0 => (Severity::Caution, format!("The battery holds {h:.0}% of its original charge")),
                    _ => (
                        Severity::Good,
                        format!("The battery is in good shape ({h:.0}% of its original charge)"),
                    ),
                };
                let (full, design) = (b.full_mwh as f64 / 1000.0, b.design_mwh as f64 / 1000.0);
                let detail = match severity {
                    Severity::Good => format!("It still charges to {full:.1} of {design:.1} Wh{cycles}."),
                    _ => format!(
                        "It charges to {full:.1} of its design {design:.1} Wh{cycles}, so it runs out sooner than it did new. Batteries are usually replaced below 80%."
                    ),
                };
                f.push(Finding {
                    severity,
                    title,
                    detail,
                    help: "sleep/battery-wear",
                });
            }
        }
        if let Some(rate) = self.typical_drain() {
            let standby = self.drains.iter().filter(|d| d.standby).count() * 2 >= self.drains.len();
            let limit = if standby { DRAIN_LIMIT_STANDBY } else { DRAIN_LIMIT_SLEEP };
            let overnight = rate * 8.0;
            if rate > limit {
                f.push(Finding {
                    severity: if rate > limit * 2.0 { Severity::Bad } else { Severity::Caution },
                    title: format!("Sleep costs {rate:.1}% of the battery per hour"),
                    detail: format!(
                        "That is about {overnight:.0}% over a night. A healthy {} uses under {limit}% an hour. Look at what wakes the PC below; {}",
                        if standby { "Modern Standby" } else { "sleep" },
                        if standby {
                            "in Modern Standby, apps and the network stay partly awake, so syncing apps and Wi-Fi drivers are the usual causes."
                        } else {
                            "a device or timer waking it repeatedly is the usual cause."
                        }
                    ),
                    help: "sleep/drain",
                });
            } else {
                f.push(Finding {
                    severity: Severity::Good,
                    title: format!("Sleep costs {rate:.1}% of the battery per hour"),
                    detail: format!("About {overnight:.0}% over a night, which is normal."),
                    help: "sleep/drain",
                });
            }
        }
        // Who woke the PC without anyone pressing a key.
        let mut owners: Vec<(String, usize, Option<DateTime<Local>>)> = Vec::new();
        for w in self.unattended_wakes() {
            let who = w.timer.clone().unwrap_or_else(|| w.source.clone());
            match owners.iter_mut().find(|o| o.0 == who) {
                Some(o) => {
                    o.1 += 1;
                    o.2 = o.2.max(w.woke);
                }
                None => owners.push((who, 1, w.woke)),
            }
        }
        owners.sort_by_key(|o| std::cmp::Reverse(o.1));
        for (who, n, last) in owners.into_iter().take(3) {
            f.push(Finding {
                severity: if n >= 3 { Severity::Caution } else { Severity::Info },
                title: format!("A timer set by {who} woke the PC {}", crate::format::times(n as u64)),
                detail: format!(
                    "Last on {}. If you don't want that, turn off \"Allow wake timers\" in the power plan's advanced settings, or the task's \"Wake the computer to run this task\" option in Task Scheduler.",
                    when(last)
                ),
                help: "sleep/wake-timer",
            });
        }
        let mut devices: Vec<(String, usize)> = Vec::new();
        for w in self.wakes.iter().filter(|w| w.kind == WakeKind::Device) {
            match devices.iter_mut().find(|d| d.0 == w.source) {
                Some(d) => d.1 += 1,
                None => devices.push((w.source.clone(), 1)),
            }
        }
        for (device, n) in devices.into_iter().filter(|d| d.1 >= 2) {
            f.push(Finding {
                severity: Severity::Info,
                title: format!("{device} woke the PC {}", crate::format::times(n as u64)),
                detail: "If that wasn't you, a mouse nudged by a desk or a network adapter can wake it on its own. In Device Manager, the device's Power Management tab has \"Allow this device to wake the computer\".".into(),
                help: "sleep/wake-device",
            });
        }
        for b in self.blockers.iter().flatten() {
            let what = match b.keeps.as_str() {
                "DISPLAY" => "keeps the screen on",
                "SYSTEM" | "EXECUTION" => "keeps the PC from sleeping",
                "AWAYMODE" => "keeps the PC in away mode",
                _ => continue,
            };
            f.push(Finding {
                severity: Severity::Info,
                title: format!("{} {what}", b.name),
                detail: if b.reason.is_empty() {
                    "Right now. It stops once that app is closed or finishes.".into()
                } else {
                    format!("Right now: {}", b.reason)
                },
                help: "sleep/blocker",
            });
        }
        f.sort_by_key(|f| std::cmp::Reverse(f.severity));
        f
    }
}

#[cfg(test)]
mod tests;
