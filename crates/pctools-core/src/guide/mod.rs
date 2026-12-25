//! Guided checks: start from the problem you have ("it starts slowly",
//! "it crashes", "the battery drains", "updates fail", "games stutter",
//! "sound crackles", "Wi-Fi drops", "an old program won't start") and get an ordered list of what was
//! found, each with where to fix it. Pure: it reads the reports the other
//! modules make.

mod program;
mod timing;
mod wifi;

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::boot::{BootReport, SlowKind, top_slow, verdict};
use crate::crashes::{Confidence, CrashReport, Kind};
use crate::health::HealthReport;
use crate::model::{Pressure, RESTART_PENDING};
use crate::sleep::{Severity, SleepReport};
pub use program::{ProgramReading, old_program};
pub use timing::{Measured, sound, stutter};
pub use wifi::{Disconnect, WifiReading, WifiState, parse_disconnect, parse_standby, wifi_drops};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Problem {
    SlowStart,
    Crashes,
    BatteryDrain,
    FailingUpdates,
    Stutter,
    Sound,
    WifiDrops,
    OldProgram,
}

impl Problem {
    pub const ALL: [Problem; 8] = [
        Problem::SlowStart,
        Problem::Crashes,
        Problem::BatteryDrain,
        Problem::FailingUpdates,
        Problem::Stutter,
        Problem::Sound,
        Problem::WifiDrops,
        Problem::OldProgram,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Problem::SlowStart => "It starts slowly",
            Problem::Crashes => "It crashes or freezes",
            Problem::BatteryDrain => "The battery drains",
            Problem::FailingUpdates => "Updates fail",
            Problem::Stutter => "Games or video stutter",
            Problem::Sound => "Sound crackles or cuts out",
            Problem::WifiDrops => "Wi-Fi keeps dropping",
            Problem::OldProgram => "An old program or game won't start",
        }
    }

    pub fn what(self) -> &'static str {
        match self {
            Problem::SlowStart => "Start times, startup apps, slow drivers, the disk and free space.",
            Problem::Crashes => "Blue screens, sudden restarts, crash dumps, hardware errors and disk health.",
            Problem::BatteryDrain => "Battery wear, drain while asleep, and what wakes the PC.",
            Problem::FailingUpdates => "Failed updates and their error codes, free space and pending restarts.",
            Problem::Stutter => "A 15-second measurement of delays and speed, power settings, memory, the disk and the graphics driver.",
            Problem::Sound => "A 15-second measurement of delays and speed, power settings, and the sound devices and their drivers.",
            Problem::WifiDrops => "Disconnects Windows logged, the signal and channel, the adapter's power saving and its driver.",
            Problem::OldProgram => {
                "What the program's own file says it needs: the kind of Windows, .NET Framework 3.5, DirectPlay and runtime files."
            }
        }
    }

    /// Whether the guide builds on the latency measurement.
    pub fn measures(self) -> bool {
        matches!(self, Problem::Stutter | Problem::Sound)
    }
}

/// Where a step's fix lives in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Go {
    Health,
    Storage,
    Maintenance,
    Repair,
    Software,
    StartupApps,
    Crashes,
    Boot,
    Sleep,
    Stutter,
    Network,
    Drivers,
    PowerOptions,
    Classic,
}

impl Go {
    pub fn label(self) -> &'static str {
        match self {
            Go::Health => "Open Health",
            Go::Storage => "Open Storage",
            Go::Maintenance => "Open Maintenance",
            Go::Repair => "Open Repair",
            Go::Software => "Open Windows Update",
            Go::StartupApps => "Open startup apps",
            Go::Crashes => "See the crashes",
            Go::Boot => "See the starts",
            Go::Sleep => "See sleep and battery",
            Go::Stutter => "See the measurement",
            Go::Network => "Open Network",
            Go::Drivers => "Open drivers",
            Go::PowerOptions => "Open Power Options",
            Go::Classic => "Open Classic Windows",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub go: Option<Go>,
    /// How sure the guide is that this is a cause: measured now (likely),
    /// a setting or state that often causes it (possible), or history (a
    /// lead). `None` for steps that aren't a cause.
    pub confidence: Option<Confidence>,
    /// The help topic, when it isn't the one for where `go` leads.
    #[serde(skip)]
    pub help: &'static str,
}

impl Step {
    fn about(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }

    fn sure(mut self, confidence: Confidence) -> Self {
        self.confidence = Some(confidence);
        self
    }

    /// The help topic for this step.
    pub fn help(&self) -> &'static str {
        if !self.help.is_empty() {
            return self.help;
        }
        match self.go {
            Some(Go::StartupApps) => "health/startup",
            Some(Go::Storage) => "health/low-space",
            Some(Go::Repair) => "repair/system-files",
            Some(Go::Maintenance) | Some(Go::Software) => "updates/failed",
            Some(Go::Crashes) => "crashes/driver",
            Some(Go::Boot) => "boot/slow",
            Some(Go::Sleep) => "sleep/drain",
            Some(Go::Stutter) => "latency/late-wakeups",
            Some(Go::Network) => "network/wifi-signal",
            Some(Go::Drivers) => "drivers/old",
            Some(Go::PowerOptions) => "network/wifi-power",
            Some(Go::Classic) => "program/needs",
            Some(Go::Health) | None => "health/disk-concern",
        }
    }
}

fn step(severity: Severity, title: impl Into<String>, detail: impl Into<String>, go: Option<Go>) -> Step {
    Step {
        severity,
        title: title.into(),
        detail: detail.into(),
        go,
        confidence: None,
        help: "",
    }
}

/// "a", "a and b", "a, b and c".
fn listing(items: &[impl AsRef<str>]) -> String {
    match items {
        [] => String::new(),
        [one] => one.as_ref().to_string(),
        [rest @ .., last] => format!(
            "{} and {}",
            rest.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(", "),
            last.as_ref()
        ),
    }
}

/// Puts a guide that names causes together: a headline, the findings worst
/// first, then what couldn't be read. The headline only counts the
/// findings under it, so the two can't disagree. `unchecked` is the
/// headline for when nothing was found but too little was read to call
/// that a clean result. Without a likely cause the headline stays at
/// Caution, however serious a possible one would be.
fn answer(mut findings: Vec<Step>, notes: Vec<Step>, checked: String, unchecked: Option<String>, help: &'static str) -> Vec<Step> {
    let rank = |c: &Option<Confidence>| match c {
        Some(Confidence::High) => 0,
        Some(Confidence::Medium) => 1,
        _ => 2,
    };
    findings.sort_by_key(|s| (std::cmp::Reverse(s.severity), rank(&s.confidence)));
    let found: Vec<String> = [
        (Confidence::High, "likely cause"),
        (Confidence::Medium, "possible cause"),
        (Confidence::Low, "lead"),
    ]
    .into_iter()
    .filter_map(|(c, noun)| {
        let n = findings.iter().filter(|s| s.confidence.as_ref() == Some(&c)).count();
        (n > 0).then(|| crate::format::count(n as u64, noun))
    })
    .collect();
    let likely = findings.iter().any(|s| s.confidence == Some(Confidence::High));
    let worst = findings.iter().map(|s| s.severity).max();
    let (title, severity) = match (worst, unchecked) {
        (Some(w), _) => (
            format!("Found {}", listing(&found)),
            if likely { w } else { w.min(Severity::Caution) },
        ),
        (None, Some(t)) => (t, Severity::Info),
        (None, None) => ("Nothing stood out".to_string(), Severity::Good),
    };
    let mut steps = vec![step(severity, title, checked, None).about(help)];
    steps.extend(findings);
    steps.extend(notes);
    steps
}

/// A third-party driver at least [`crate::drivers::OLD_YEARS`] old, as a
/// possible cause of what goes wrong `when`.
fn old_driver(d: &crate::drivers::Driver, when: &str) -> Option<Step> {
    let (years, date) = (d.age_years()?, d.date?);
    if !d.third_party() || years < crate::drivers::OLD_YEARS {
        return None;
    }
    let from = if d.provider.is_empty() { "the maker" } else { &d.provider };
    let version = if d.version.is_empty() {
        String::new()
    } else {
        format!(", version {}", d.version)
    };
    Some(
        step(
            Severity::Info,
            format!("The {} driver is {years} years old", d.device),
            format!(
                "Dated {}{version}. An update from {from} or the PC's maker is the first thing to try when {when}.",
                date.format("%-d %B %Y")
            ),
            Some(Go::Drivers),
        )
        .sure(Confidence::Medium),
    )
}

/// Worst first; a reassuring line only when nothing else was found.
fn finish(mut steps: Vec<Step>, all_clear: Step) -> Vec<Step> {
    if !steps.iter().any(|s| s.severity >= Severity::Caution) {
        steps.insert(0, all_clear);
    }
    steps.sort_by_key(|s| std::cmp::Reverse(s.severity));
    steps
}

fn restart_pending(h: &HealthReport) -> bool {
    h.findings.iter().any(|f| f.message == RESTART_PENDING)
}

fn system_drive(h: &HealthReport) -> Option<&crate::model::DiskSpace> {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    h.disk_space.iter().find(|d| d.drive.eq_ignore_ascii_case(&drive))
}

pub fn slow_start(boot: &BootReport, health: &HealthReport) -> Vec<Step> {
    let mut steps = Vec::new();
    let recent: Vec<_> = boot.boots.iter().take(5).collect();
    if recent.is_empty() {
        steps.push(step(
            Severity::Info,
            "No start measurements",
            "Windows keeps them in its Diagnostics-Performance log, which needs administrator rights to read.",
            None,
        ));
    } else {
        let mut post: Vec<u64> = recent.iter().map(|b| b.post_boot_ms).collect();
        post.sort();
        let post = post[post.len() / 2];
        let mut total: Vec<u64> = recent.iter().map(|b| b.total_ms).collect();
        total.sort();
        let total = total[total.len() / 2];
        let sev = match total {
            t if t > 90_000 => Severity::Bad,
            t if t > 45_000 => Severity::Caution,
            _ => Severity::Good,
        };
        steps.push(step(
            sev,
            format!("A start takes about {:.0} s", total as f64 / 1000.0),
            verdict(boot),
            Some(Go::Boot),
        ));
        if post > 30_000 {
            steps.push(step(
                Severity::Caution,
                format!("Apps add {:.0} s after the desktop appears", post as f64 / 1000.0),
                "Every app that starts with Windows competes for the disk in the first minute. Switch off the ones you don't need straight away.",
                Some(Go::StartupApps),
            ));
        }
    }
    for (kind, name, times, extra) in top_slow(boot).into_iter().take(4) {
        let what = match kind {
            SlowKind::App => "Switch it off as a startup app, or update it.",
            SlowKind::Driver | SlowKind::Device => "Update this driver from the device or PC maker's site.",
            SlowKind::Service => "Update the program this service belongs to.",
            _ => "It belongs to Windows; a pending update or a full disk is the usual reason.",
        };
        steps.push(
            step(
                if times >= 3 { Severity::Caution } else { Severity::Info },
                format!("{name} slowed {times} {}", if times == 1 { "start" } else { "starts" }),
                format!("By up to {:.1} s. {what}", extra as f64 / 1000.0),
                Some(if kind == SlowKind::App { Go::StartupApps } else { Go::Boot }),
            )
            .about(if kind == SlowKind::App { "boot/startup-app" } else { "boot/slow" }),
        );
    }
    if health.startup_count > 15 {
        steps.push(step(
            Severity::Caution,
            format!("{} programs start with Windows", health.startup_count),
            "Most PCs need fewer than ten. Each one adds to the start and keeps memory busy.",
            Some(Go::StartupApps),
        ));
    }
    if !health.disk_health.is_empty() && health.disk_health.iter().all(|d| d.media_type.eq_ignore_ascii_case("HDD")) {
        steps.push(
            step(
                Severity::Caution,
                "Windows is on a hard disk",
                "Moving Windows to an SSD is the biggest single speed-up a PC can get: starts go from minutes to seconds.",
                Some(Go::Health),
            )
            .about("boot/slow"),
        );
    }
    if let Some(c) = system_drive(health)
        && matches!(c.pressure, Pressure::Low | Pressure::Critical)
    {
        steps.push(step(
            Severity::Caution,
            format!("{} is nearly full", c.drive),
            "Windows slows down when the system drive has little room left for its page file and updates.",
            Some(Go::Storage),
        ));
    }
    if restart_pending(health) {
        steps.push(
            step(
                Severity::Info,
                "A restart is pending",
                "The next start finishes installing updates, so it will be slower once.",
                None,
            )
            .about("health/restart-pending"),
        );
    }
    let clear = if boot.boots.is_empty() {
        step(
            Severity::Good,
            "Nothing else stood out",
            "Startup apps, the disk and free space look fine.",
            None,
        )
    } else {
        step(Severity::Good, "Starts look normal", "Nothing here explains a slow start.", None)
    };
    finish(steps, clear)
}

/// Stop codes that most often mean faulty or unstable memory.
const MEMORY_CODES: [u32; 6] = [0x1A, 0x50, 0x19, 0xC2, 0x4E, 0x139];

pub fn crashes(c: &CrashReport, health: &HealthReport) -> Vec<Step> {
    let mut steps = Vec::new();
    let system = c
        .crashes
        .iter()
        .filter(|x| !matches!(x.kind, Kind::AppCrash | Kind::AppHang))
        .count();
    for l in &c.leads {
        let sev = match l.confidence {
            Confidence::High => Severity::Bad,
            Confidence::Medium => Severity::Caution,
            Confidence::Low => Severity::Info,
        };
        steps.push(step(sev, &l.title, &l.detail, Some(Go::Crashes)).about(l.help()));
    }
    let memory = c
        .crashes
        .iter()
        .filter(|x| x.kind == Kind::BlueScreen && x.code.is_some_and(|code| MEMORY_CODES.contains(&(code & 0xFFFF))))
        .count();
    if memory > 0 {
        steps.push(step(
            Severity::Caution,
            format!("{} point at memory", crate::format::count(memory as u64, "blue screen")),
            "Test the RAM: run \"Windows Memory Diagnostic\" (mdsched.exe), which checks it at the next restart. If memory is overclocked (XMP or EXPO), try it at default speed first.",
            Some(Go::Crashes),
        ).about("crashes/memory"));
    }
    let hardware = c.crashes.iter().filter(|x| x.kind == Kind::Hardware).count();
    if hardware > 0 {
        steps.push(step(
            Severity::Caution,
            format!("The hardware reported {}", crate::format::count(hardware as u64, "error")),
            "Check temperatures and remove any overclock. Repeated errors from the same part point at that part, or at the power supply.",
            Some(Go::Crashes),
        ).about("crashes/hardware"));
    }
    for d in health
        .disk_health
        .iter()
        .filter(|d| d.verdict == crate::model::DiskVerdict::Attention)
    {
        steps.push(step(
            Severity::Bad,
            format!("{} needs attention", d.friendly_name),
            "A failing disk causes freezes and crashes. Back up what matters on it first.",
            Some(Go::Health),
        ));
    }
    if system > 0 {
        steps.push(step(
            Severity::Info,
            "Check Windows' own files",
            "Damaged system files can cause crashes too. Repair checks them with DISM and SFC, behind a restore point.",
            Some(Go::Repair),
        ));
    }
    let mut apps: Vec<(&str, usize)> = Vec::new();
    for x in c.crashes.iter().filter(|x| matches!(x.kind, Kind::AppCrash | Kind::AppHang)) {
        match apps.iter_mut().find(|a| a.0.eq_ignore_ascii_case(&x.subject)) {
            Some(a) => a.1 += 1,
            None => apps.push((&x.subject, 1)),
        }
    }
    apps.sort_by_key(|a| std::cmp::Reverse(a.1));
    if let Some(&(app, n)) = apps.first().filter(|a| a.1 >= 3) {
        steps.push(
            step(
                Severity::Info,
                format!("{app} crashed or hung {}", crate::format::times(n as u64)),
                "Update or reinstall it; if it started after a recent update, that update is the suspect.",
                Some(Go::Crashes),
            )
            .about("crashes/app"),
        );
    }
    finish(
        steps,
        step(
            Severity::Good,
            format!("No blue screens or sudden restarts in {} days", c.days),
            "Windows recorded nothing that points at a cause.",
            None,
        ),
    )
}

pub fn battery(s: &SleepReport) -> Vec<Step> {
    let mut steps: Vec<Step> = s
        .findings()
        .into_iter()
        .map(|f| step(f.severity, f.title, f.detail, Some(Go::Sleep)).about(f.help))
        .collect();
    if s.batteries.is_empty() {
        steps.push(step(
            Severity::Info,
            "No battery found",
            "This PC runs on mains power; only its wake-ups are checked.",
            Some(Go::Sleep),
        ));
    }
    finish(
        steps,
        step(
            Severity::Good,
            "Sleep looks healthy",
            "Nothing is waking the PC or draining it unusually.",
            None,
        ),
    )
}

/// A failed update, from WindowsUpdateClient event 20.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateFailure {
    pub time: Option<DateTime<Local>>,
    pub title: String,
    pub code: u32,
}

pub fn parse_update_failure(xml: &str) -> Option<UpdateFailure> {
    let (id, time) = crate::boot::header(xml);
    if id != 20 || !xml.contains("WindowsUpdateClient") {
        return None;
    }
    let code = crate::boot::data(xml, "errorCode")?;
    let code = code.trim().trim_start_matches("0x").trim_start_matches("0X");
    Some(UpdateFailure {
        time,
        title: crate::boot::data(xml, "updateTitle").unwrap_or_default().trim().to_string(),
        code: u32::from_str_radix(code, 16).ok()?,
    })
}

/// What an update error code means and where the fix is.
pub fn update_error(code: u32) -> (&'static str, Option<Go>) {
    match code {
        0x8007_0070 | 0x8007_0027 => ("There wasn't enough free space to install it.", Some(Go::Storage)),
        0x8007_0643 => (
            "The installer failed. For the recovery-environment update this usually means the recovery partition is too small; other updates often just need a retry after a restart.",
            None,
        ),
        0x800F_0922 => (
            "It couldn't finish: often a VPN or security tool blocking Windows Update, or a too-small System Reserved partition.",
            None,
        ),
        0x800F_081F | 0x800F_0831 | 0x8007_3712 | 0x800F_0988 | 0x8007_000D => (
            "Files the update builds on are missing or damaged. Repair's system image repair (DISM) restores them; then try again.",
            Some(Go::Repair),
        ),
        0x8007_0002 | 0x8007_0003 | 0x8024_0034 | 0x8024_0022 => (
            "Its downloaded files were incomplete. Clearing downloaded updates in Maintenance makes Windows fetch them again.",
            Some(Go::Maintenance),
        ),
        0x8024_402C | 0x8024_4022 | 0x8024_401C | 0x8007_2EE2 | 0x8007_2EFD | 0x8007_2F8F | 0x8024_402F => (
            "Windows Update couldn't reach its servers: the connection, a proxy or VPN, DNS, or a wrong clock.",
            None,
        ),
        0x8007_0422 => ("The Windows Update service is turned off.", Some(Go::Software)),
        0x8007_0005 => ("Access was denied, usually by security software.", None),
        0x8024_2016 => (
            "It was cut off during the restart that finishes it, for example by holding the power button. Windows offers it again; let that restart finish.",
            None,
        ),
        0x8007_05B4 | 0x8024_A105 => ("It timed out or hit a passing error. Restart and try again.", None),
        c if c & 0xFFFF_0000 == 0xC190_0000 => (
            "A feature update was rolled back, most often because of a driver. Update storage and graphics drivers and unplug extra USB devices, then try again.",
            None,
        ),
        _ => (
            "Windows didn't say why. Restart and try again; if it keeps failing, run Repair's system image repair.",
            Some(Go::Repair),
        ),
    }
}

pub fn updates(failures: &[UpdateFailure], health: &HealthReport) -> Vec<Step> {
    let mut steps = Vec::new();
    // One step per update and code, newest failure first.
    let mut seen: Vec<(&str, u32, usize, Option<DateTime<Local>>)> = Vec::new();
    for f in failures {
        match seen.iter_mut().find(|s| s.0 == f.title && s.1 == f.code) {
            Some(s) => s.2 += 1,
            None => seen.push((&f.title, f.code, 1, f.time)),
        }
    }
    for (title, code, n, last) in seen.into_iter().take(6) {
        let (meaning, go) = update_error(code);
        let when = last.map(|t| format!(" Last on {}.", crate::format::date(&t))).unwrap_or_default();
        steps.push(
            step(
                if n >= 2 { Severity::Bad } else { Severity::Caution },
                format!(
                    "{} failed {} (0x{code:08X})",
                    if title.is_empty() { "An update" } else { title },
                    crate::format::times(n as u64)
                ),
                format!("{meaning}{when}"),
                go.or(Some(Go::Software)),
            )
            .about("updates/failed"),
        );
    }
    if let Some(c) = system_drive(health)
        && c.free < 20 * 1024 * 1024 * 1024
    {
        steps.push(step(
            Severity::Caution,
            format!("{} has {} free", c.drive, crate::format::format_bytes(c.free)),
            "Feature updates need about 20 GB free on the system drive.",
            Some(Go::Storage),
        ));
    }
    if restart_pending(health) {
        steps.push(
            step(
                Severity::Caution,
                "Restart first",
                "A restart is pending, and Windows won't install more until it happens.",
                None,
            )
            .about("health/restart-pending"),
        );
    }
    if !failures.is_empty() {
        steps.push(step(
            Severity::Info,
            "If updates keep failing",
            "Run Repair's system image repair, then clear downloaded updates in Maintenance, restart, and check for updates again.",
            Some(Go::Repair),
        ));
    }
    finish(
        steps,
        step(
            Severity::Good,
            "No failed updates in the last 30 days",
            "Windows Update recorded no installation failures.",
            Some(Go::Software),
        ),
    )
}

#[cfg(test)]
mod tests;
