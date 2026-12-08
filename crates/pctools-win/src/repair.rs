//! Repairs: DISM, SFC, CHKDSK and a few well-known fixes.
//!
//! Every action with [`Risk::Repair`] creates a System Restore point first
//! and stops if it can't, unless the user explicitly chose to go ahead
//! without one. Checks (DISM /ScanHealth, SFC /verifyonly, CHKDSK /scan)
//! change nothing and need no restore point.
//!
//! The text parsing at the top is pure and tested on every platform.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use pctools_core::action::{Action, ActionContext, ActionResult, Change, Mode, Risk, Status};
use pctools_core::model::RestorePoint;

use crate::dism;
use crate::process::{ProcessOutput, run_hidden, run_streaming};

// ------------------------------------------------------------- parsing ---

/// The last percentage a tool printed: DISM's "[====  45.3% ====]" or
/// SFC's "Verification 45% complete." (in any display language).
pub fn progress(text: &str) -> Option<f32> {
    let end = text.rfind('%')?;
    let digits = text[..end].trim_end();
    let start = digits
        .rfind(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .map_or(0, |i| i + 1);
    digits[start..]
        .replace(',', ".")
        .parse::<f32>()
        .ok()
        .filter(|p| (0.0..=100.0).contains(p))
}

/// What SFC did, from the lines it appended to CBS.log (always English).
#[derive(Debug, Default, PartialEq)]
pub struct SfcLog {
    pub verified: bool,
    pub repaired: usize,
    /// Files SFC found damaged and could not fix.
    pub unrepaired: Vec<String>,
}

pub fn parse_cbs(log: &str) -> SfcLog {
    let mut r = SfcLog::default();
    for line in log.lines().filter(|l| l.contains("[SR]")) {
        if line.contains("Verify complete") {
            r.verified = true;
        } else if line.contains("Cannot repair member file") {
            // ... Cannot repair member file [l:16]"example.dll" of Package ...
            let name = line.split("\"").nth(1).unwrap_or(line).to_string();
            if !r.unrepaired.contains(&name) {
                r.unrepaired.push(name);
            }
        } else if line.contains("Repairing corrupted file") || line.contains("Repaired file") {
            r.repaired += 1;
        }
    }
    r
}

/// SFC's result, from CBS.log where possible and its own words otherwise.
pub fn sfc_outcome(code: Option<i32>, stdout: &str, log: &SfcLog, repairing: bool) -> (Status, String, bool) {
    if code.is_none() {
        return (Status::Failed, "SFC did not finish and was stopped.".into(), false);
    }
    let out = stdout.to_lowercase();
    if !log.unrepaired.is_empty() || out.contains("unable to fix") {
        let list = if log.unrepaired.is_empty() {
            String::new()
        } else {
            format!(": {}", log.unrepaired.join(", "))
        };
        return (
            Status::Warning,
            format!("Damaged files that could not be repaired{list}. Run \"Repair the Windows image\" (DISM) and then this again."),
            false,
        );
    }
    if log.repaired > 0 || out.contains("successfully repaired") {
        let n = if log.repaired > 0 {
            pctools_core::format::count(log.repaired as u64, "file")
        } else {
            "Damaged files".into()
        };
        return if repairing {
            (Status::Success, format!("{n} repaired. Restart Windows to finish."), true)
        } else {
            (
                Status::Warning,
                format!("Found damage ({n}). Run \"Repair system files\" to fix it."),
                false,
            )
        };
    }
    if out.contains("found integrity violations") || out.contains("found corrupt") {
        return (
            Status::Warning,
            "SFC found damaged files. Run \"Repair system files\" to fix them.".into(),
            false,
        );
    }
    if log.verified || out.contains("did not find any integrity violations") {
        return (Status::Success, "No damaged system files.".into(), false);
    }
    if out.contains("could not start") {
        return (
            Status::Failed,
            "SFC couldn't start the Windows Modules Installer; another update or repair is probably still running. Try again in a few minutes.".into(),
            false,
        );
    }
    if out.contains("could not perform") || out.contains("pending") {
        return (
            Status::Failed,
            "SFC could not run; a restart may be pending. Restart Windows and try again.".into(),
            false,
        );
    }
    // Say what SFC said, so an unfamiliar message is still visible.
    let last = stdout.lines().map(str::trim).rfind(|l| l.chars().any(char::is_alphabetic));
    (
        Status::Warning,
        match last {
            Some(l) => format!(
                "SFC finished (exit code {}) with a message PC Tools doesn't know: \"{l}\"",
                code.unwrap_or(-1)
            ),
            None => format!("SFC finished (exit code {}), but its result could not be read.", code.unwrap_or(-1)),
        },
        false,
    )
}

/// CHKDSK's exit codes for an online scan.
pub fn chkdsk_outcome(code: Option<i32>, drive: &str) -> (Status, String) {
    match code {
        Some(0) => (Status::Success, format!("{drive} is healthy.")),
        Some(1) => (Status::Success, format!("{drive} had minor errors, which CHKDSK fixed.")),
        Some(2) => (
            Status::Warning,
            format!("{drive} needs some cleanup. \"Repair the system drive\" fixes it at the next restart."),
        ),
        Some(3) => (
            Status::Warning,
            format!("{drive} has errors that need an offline repair: use \"Repair the system drive\", then restart."),
        ),
        Some(c) => (Status::Failed, format!("CHKDSK failed with code {c}.")),
        None => (Status::Failed, "CHKDSK did not finish and was stopped.".into()),
    }
}

// ---------------------------------------------------- restore points ---

/// One restore point covers every repair in this session that starts
/// within the hour after it was made.
static LAST_POINT: Mutex<Option<(Instant, RestorePoint)>> = Mutex::new(None);

pub fn restore_points() -> Result<Vec<RestorePoint>, String> {
    crate::sys::restore_points()
}

pub fn create_restore_point(description: &str) -> Result<RestorePoint, String> {
    let p = crate::sys::create_restore_point(description)?;
    if let Ok(mut last) = LAST_POINT.lock() {
        *last = Some((Instant::now(), p.clone()));
    }
    Ok(p)
}

/// Makes sure a recent restore point exists before a repair, and says so in
/// a sentence when it had to make one. `Ok(None)` when the user chose to go
/// on without one, or when the point made for an earlier step still covers it.
fn ensure_restore_point(ctx: &ActionContext, title: &str) -> Result<Option<String>, String> {
    if let Ok(last) = LAST_POINT.lock()
        && last.as_ref().is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(3600))
    {
        return Ok(None);
    }
    ctx.progress.set_step("Creating a restore point");
    ctx.steps.progress(None, "Creating a restore point first");
    match create_restore_point(&format!("PC Tools: before {title}")) {
        Ok(p) => Ok(Some(format!(" Restore point {} was made first.", p.sequence))),
        Err(_) if ctx.allow_no_restore_point => Ok(Some(" No restore point was made, as chosen.".into())),
        Err(e) => Err(format!(
            "No restore point could be created ({e}), so nothing was changed. Turn on System Protection for the system drive, or choose to repair without a restore point."
        )),
    }
}

// ------------------------------------------------------------ actions ---

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    RestorePoint,
    ImageCheck,
    ImageRepair,
    FilesCheck,
    FilesRepair,
    DiskCheck,
    DiskRepair,
    UpdateReset,
    PrintQueue,
    TimeSync,
    Wmi,
}

struct Repair {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    kind: Kind,
    risk: Risk,
    /// How long the tool may run.
    limit: Duration,
}

/// Whether `id` names one of the actions in this module.
pub fn is_repair(id: &str) -> bool {
    registry().iter().any(|a| a.id() == id)
}

pub fn registry() -> Vec<Box<dyn Action>> {
    let min = |m: u64| Duration::from_secs(m * 60);
    let r = |id, title, description, kind, risk, limit| {
        Box::new(Repair {
            id,
            title,
            description,
            kind,
            risk,
            limit,
        }) as Box<dyn Action>
    };
    vec![
        r(
            "restore-point",
            "Create a restore point",
            "A System Restore point you can go back to if anything after this goes wrong.",
            Kind::RestorePoint,
            Risk::Low,
            min(5),
        ),
        r(
            "system-image-check",
            "Check the Windows image",
            "DISM /ScanHealth: checks the store Windows repairs its own files from. Changes nothing. Takes 5 to 15 minutes.",
            Kind::ImageCheck,
            Risk::Low,
            min(60),
        ),
        r(
            "system-image-repair",
            "Repair the Windows image",
            "DISM /RestoreHealth: replaces damaged parts of that store with good copies from Windows Update. Run it before repairing system files. 10 to 30 minutes.",
            Kind::ImageRepair,
            Risk::Repair,
            min(120),
        ),
        r(
            "system-files-check",
            "Check system files",
            "SFC /verifyonly: compares Windows' own files with their originals. Changes nothing. About 5 to 10 minutes.",
            Kind::FilesCheck,
            Risk::Low,
            min(60),
        ),
        r(
            "system-files-repair",
            "Repair system files",
            "SFC /scannow: replaces damaged or changed Windows files. Lists any it can't fix. About 5 to 15 minutes.",
            Kind::FilesRepair,
            Risk::Repair,
            min(90),
        ),
        r(
            "disk-check",
            "Check the system drive",
            "CHKDSK /scan: looks for file system errors while Windows keeps running. Usually 2 to 10 minutes.",
            Kind::DiskCheck,
            Risk::Low,
            min(60),
        ),
        r(
            "disk-repair",
            "Repair the system drive at the next restart",
            "Marks the drive so Windows checks and repairs it during the next restart, before anything has files open. The restart takes longer than usual.",
            Kind::DiskRepair,
            Risk::Repair,
            min(2),
        ),
        r(
            "windows-update-reset",
            "Reset Windows Update",
            "For updates that fail again and again: stops the update services, sets the download folder and signature database aside (renamed, not deleted), and starts them again. Windows builds both afresh.",
            Kind::UpdateReset,
            Risk::Repair,
            min(5),
        ),
        r(
            "print-queue-reset",
            "Clear stuck print jobs",
            "Stops the print spooler, removes every waiting print job, and starts it again. For a printer queue that won't move.",
            Kind::PrintQueue,
            Risk::Low,
            min(2),
        ),
        r(
            "time-sync",
            "Sync the clock",
            "Asks Windows' time service to correct the clock now. A clock that is off breaks sign-ins and secure websites.",
            Kind::TimeSync,
            Risk::Low,
            min(2),
        ),
        r(
            "wmi-repair",
            "Check and repair WMI",
            "Checks the database many system tools (and this one) read hardware and settings from, and repairs it if it is inconsistent.",
            Kind::Wmi,
            Risk::Repair,
            min(10),
        ),
    ]
}

fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
}

fn windir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

/// Runs a tool and feeds its percentage into the progress bar. Stop ends a
/// check at once; a repair is never cut off halfway, so Stop waits for it.
fn run_with_progress(
    ctx: &ActionContext,
    step: &str,
    program: &str,
    args: &[&str],
    limit: Duration,
    stoppable: bool,
) -> Result<ProcessOutput, String> {
    ctx.progress.set_step(step);
    ctx.steps.line(&format!("{step}: {program} {}", args.join(" ")));
    let progress = &ctx.progress;
    run_streaming(
        program,
        args,
        limit,
        &mut |text| {
            // Tools redraw their progress with carriage returns; a piece with
            // a percentage moves the bar, anything else is a line to keep.
            for piece in text.split(['\r', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
                match self::progress(piece) {
                    Some(p) => {
                        progress.permille.store((p * 10.0) as u32, Ordering::Relaxed);
                        let words = !piece.starts_with('[');
                        ctx.steps
                            .progress(Some(p / 100.0), if words { format!("{step}: {piece}") } else { format!("{step}…") });
                    }
                    None => ctx.steps.line(piece),
                }
            }
        },
        &|| stoppable && ctx.cancelled(),
    )
}

fn cbs_log() -> PathBuf {
    windir().join(r"Logs\CBS\CBS.log")
}

/// The part of CBS.log written since `from` bytes (all of it if it rotated).
fn cbs_since(from: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(cbs_log()) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = if len >= from { from } else { 0 };
    let _ = f.seek(SeekFrom::Start(start));
    let mut bytes = Vec::new();
    let _ = f.take(64 * 1024 * 1024).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Repair {
    fn plan(&self) -> (String, Vec<Change>) {
        let c = |target: &str, what: &str| Change {
            target: target.into(),
            what: what.into(),
            bytes: None,
        };
        let drive = system_drive();
        match self.kind {
            Kind::RestorePoint => (
                "Would create a restore point.".into(),
                vec![c("System Restore", "new restore point")],
            ),
            Kind::ImageCheck => (
                "Would scan the Windows component store.".into(),
                vec![c("DISM", "/Online /Cleanup-Image /ScanHealth")],
            ),
            Kind::ImageRepair => (
                "Would repair the Windows component store.".into(),
                vec![c("DISM", "/Online /Cleanup-Image /RestoreHealth")],
            ),
            Kind::FilesCheck => ("Would check protected system files.".into(), vec![c("SFC", "/verifyonly")]),
            Kind::FilesRepair => ("Would check and repair protected system files.".into(), vec![c("SFC", "/scannow")]),
            Kind::DiskCheck => (
                format!("Would scan {drive} for errors."),
                vec![c("CHKDSK", &format!("{drive} /scan"))],
            ),
            Kind::DiskRepair => (
                format!("Would check and repair {drive} at the next restart."),
                vec![c("fsutil", &format!("dirty set {drive}"))],
            ),
            Kind::UpdateReset => (
                "Would reset Windows Update.".into(),
                vec![
                    c("wuauserv, bits, cryptsvc", "stop, then start again"),
                    c(
                        &windir().join("SoftwareDistribution").display().to_string(),
                        "rename to SoftwareDistribution.old-<date>",
                    ),
                    c(
                        &windir().join(r"System32\catroot2").display().to_string(),
                        "rename to catroot2.old-<date>",
                    ),
                ],
            ),
            Kind::PrintQueue => {
                let jobs = std::fs::read_dir(windir().join(r"System32\spool\PRINTERS"))
                    .map(|d| d.count())
                    .unwrap_or(0);
                (
                    format!(
                        "Would clear the print queue ({}).",
                        pctools_core::format::count(jobs as u64, "waiting file")
                    ),
                    vec![c("Print Spooler", "stop, empty the queue, start")],
                )
            }
            Kind::TimeSync => (
                "Would sync the clock with the time server.".into(),
                vec![c("w32tm", "/resync /force")],
            ),
            Kind::Wmi => (
                "Would check the WMI repository and repair it if needed.".into(),
                vec![c("winmgmt", "/verifyrepository, then /salvagerepository if needed")],
            ),
        }
    }

    fn apply(&self, ctx: &ActionContext) -> (Status, String, bool) {
        let drive = system_drive();
        match self.kind {
            Kind::RestorePoint => match create_restore_point("PC Tools restore point") {
                Ok(p) => (Status::Success, format!("Restore point {} created.", p.sequence), false),
                Err(e) => (Status::Failed, e, false),
            },
            Kind::ImageCheck | Kind::ImageRepair => {
                let op = if self.kind == Kind::ImageCheck {
                    "/ScanHealth"
                } else {
                    "/RestoreHealth"
                };
                let step = if self.kind == Kind::ImageCheck {
                    "Checking the Windows image"
                } else {
                    "Repairing the Windows image"
                };
                match run_with_progress(
                    ctx,
                    step,
                    "dism.exe",
                    &["/Online", "/Cleanup-Image", op, "/English"],
                    self.limit,
                    self.risk == Risk::Low,
                ) {
                    Err(e) => (Status::Failed, e, false),
                    Ok(out) if out.code.is_none() && !out.timed_out => (Status::Warning, "Stopped before DISM finished.".into(), false),
                    Ok(out) => {
                        let (o, text) = dism::outcome(out.code);
                        let corrupt = out.stdout.contains("component store is repairable");
                        match (o, self.kind, corrupt) {
                            (dism::DismOutcome::Failed, _, _) => (Status::Failed, text, false),
                            (_, Kind::ImageCheck, true) => (
                                Status::Warning,
                                "The Windows image is damaged. Run \"Repair the Windows image\".".into(),
                                false,
                            ),
                            (_, Kind::ImageCheck, false) => (Status::Success, "No damage found in the Windows image.".into(), false),
                            (o, _, _) => (
                                Status::Success,
                                "The Windows image is repaired or was already healthy.".into(),
                                o == dism::DismOutcome::RestartRequired,
                            ),
                        }
                    }
                }
            }
            Kind::FilesCheck | Kind::FilesRepair => {
                let repairing = self.kind == Kind::FilesRepair;
                let from = std::fs::metadata(cbs_log()).map(|m| m.len()).unwrap_or(0);
                let step = if repairing {
                    "Repairing system files"
                } else {
                    "Checking system files"
                };
                match run_with_progress(
                    ctx,
                    step,
                    "sfc.exe",
                    &[if repairing { "/scannow" } else { "/verifyonly" }],
                    self.limit,
                    !repairing,
                ) {
                    Err(e) => (Status::Failed, e, false),
                    Ok(out) if out.code.is_none() && !out.timed_out => (Status::Warning, "Stopped before SFC finished.".into(), false),
                    Ok(out) => sfc_outcome(out.code, &out.stdout, &parse_cbs(&cbs_since(from)), repairing),
                }
            }
            Kind::DiskCheck => {
                match run_with_progress(ctx, "Checking the system drive", "chkdsk.exe", &[&drive, "/scan"], self.limit, true) {
                    Err(e) => (Status::Failed, e, false),
                    Ok(out) => {
                        let (s, d) = chkdsk_outcome(out.code, &drive);
                        (s, d, false)
                    }
                }
            }
            Kind::DiskRepair => match run_hidden("fsutil.exe", &["dirty", "set", &drive], self.limit) {
                Ok(out) if out.code == Some(0) => (
                    Status::Success,
                    format!("{drive} will be checked and repaired during the next restart."),
                    true,
                ),
                Ok(out) => (Status::Failed, format!("fsutil failed: {}", out.stdout.trim()), false),
                Err(e) => (Status::Failed, e, false),
            },
            Kind::UpdateReset => update_reset(),
            Kind::PrintQueue => print_queue_reset(),
            Kind::TimeSync => {
                let _ = run_hidden("net.exe", &["start", "w32time"], self.limit);
                match run_hidden("w32tm.exe", &["/resync", "/force"], self.limit) {
                    Ok(out) if out.code == Some(0) => (Status::Success, "The clock is in sync.".into(), false),
                    Ok(out) => (
                        Status::Warning,
                        format!("The time service did not sync: {}", out.stdout.trim()),
                        false,
                    ),
                    Err(e) => (Status::Failed, e, false),
                }
            }
            Kind::Wmi => {
                let check = run_hidden("winmgmt.exe", &["/verifyrepository"], self.limit);
                match check {
                    Ok(out) if out.code == Some(0) => (
                        Status::Success,
                        "The WMI repository is consistent; nothing to repair.".into(),
                        false,
                    ),
                    Ok(_) => match run_hidden("winmgmt.exe", &["/salvagerepository"], self.limit) {
                        Ok(out) if out.code == Some(0) => (
                            Status::Success,
                            "The WMI repository was inconsistent and has been repaired.".into(),
                            false,
                        ),
                        Ok(out) => (Status::Failed, format!("winmgmt could not repair it: {}", out.stdout.trim()), false),
                        Err(e) => (Status::Failed, e, false),
                    },
                    Err(e) => (Status::Failed, e, false),
                }
            }
        }
    }
}

fn update_reset() -> (Status, String, bool) {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let folders = [windir().join("SoftwareDistribution"), windir().join(r"System32\catroot2")];
    // The guards start each service again when they go out of scope.
    let mut paused = Vec::new();
    for svc in ["wuauserv", "bits", "cryptsvc"] {
        match crate::sys::pause_service(svc) {
            Ok(g) => paused.push(g),
            Err(e) => return (Status::Failed, format!("Could not stop {svc}: {e}"), false),
        }
    }
    let mut moved = Vec::new();
    for f in &folders {
        if !f.exists() {
            continue;
        }
        let to = f.with_file_name(format!(
            "{}.old-{stamp}",
            f.file_name().and_then(|n| n.to_str()).unwrap_or("folder")
        ));
        match std::fs::rename(f, &to) {
            Ok(()) => moved.push(to),
            Err(e) => return (Status::Failed, format!("Could not rename {}: {e}", f.display()), false),
        }
    }
    drop(paused);
    let list: Vec<String> = moved.iter().map(|p| p.display().to_string()).collect();
    (
        Status::Success,
        format!(
            "Windows Update is reset. The old folders were kept as {}; delete them once updates work again.",
            list.join(" and ")
        ),
        false,
    )
}

fn print_queue_reset() -> (Status, String, bool) {
    let queue = windir().join(r"System32\spool\PRINTERS");
    let mut removed = 0u64;
    {
        // The spooler starts again when the guard goes out of scope.
        let _paused = match crate::sys::pause_service("Spooler") {
            Ok(g) => g,
            Err(e) => return (Status::Failed, format!("Could not stop the print spooler: {e}"), false),
        };
        if let Ok(entries) = std::fs::read_dir(&queue) {
            for e in entries.flatten() {
                if e.file_type().is_ok_and(|t| t.is_file()) && std::fs::remove_file(e.path()).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    (
        Status::Success,
        format!(
            "Print queue cleared ({} removed); the spooler is running again.",
            pctools_core::format::count(removed, "file")
        ),
        false,
    )
}

impl Action for Repair {
    fn id(&self) -> &'static str {
        self.id
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn description(&self) -> &'static str {
        self.description
    }
    fn needs_admin(&self) -> bool {
        true
    }
    fn risk(&self) -> Risk {
        self.risk
    }

    fn execute(&self, mode: Mode, ctx: &ActionContext) -> ActionResult {
        let (detail, changes) = self.plan();
        let mut result = ActionResult::simple(self.id, mode, Status::Success, detail);
        result.changes = changes;
        if mode == Mode::Preview {
            if self.risk == Risk::Repair {
                result.detail.push_str(" A restore point is created first.");
            }
            return result;
        }
        if !ctx.is_admin {
            result.status = Status::Warning;
            result.detail = pctools_core::cleanup::NEEDS_ADMIN.into();
            return result;
        }
        let mut note = String::new();
        if self.risk == Risk::Repair {
            match ensure_restore_point(ctx, self.title) {
                Ok(n) => note = n.unwrap_or_default(),
                Err(e) => {
                    result.status = Status::Failed;
                    result.detail = e;
                    return result;
                }
            }
        }
        let (status, detail, restart) = self.apply(ctx);
        result.status = status;
        result.detail = format!("{detail}{note}");
        result.restart_required = restart;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_from_dism_and_sfc() {
        assert_eq!(progress("[=====                 10.0%                          ]"), Some(10.0));
        assert_eq!(progress("[==   5.1%   ]\r[=====   62.3%   ]"), Some(62.3));
        assert_eq!(progress("Verification 45% complete."), Some(45.0));
        assert_eq!(progress("Überprüfung 7,5% abgeschlossen."), Some(7.5));
        assert_eq!(progress("100.0%"), Some(100.0));
        assert_eq!(progress("no percent here"), None);
        assert_eq!(progress("150%"), None);
    }

    const CBS: &str = r#"
2026-12-08 03:00:00, Info                  CSI    00000001 [SR] Verifying 100 components
2026-12-08 03:01:00, Info                  CSI    00000002 [SR] Repairing corrupted file \??\C:\Windows\System32\a.dll from store
2026-12-08 03:01:00, Info                  CSI    00000003 [SR] Cannot repair member file [l:9]"b.dll" of Microsoft-Windows-B, version 10.0
2026-12-08 03:01:00, Info                  CSI    00000004 [SR] Cannot repair member file [l:9]"b.dll" of Microsoft-Windows-B, version 10.0
2026-12-08 03:02:00, Info                  CSI    00000005 [SR] Verify complete
2026-12-08 03:02:00, Info                  CBS    Some unrelated line
"#;

    #[test]
    fn cbs_log_and_sfc_outcomes() {
        let log = parse_cbs(CBS);
        assert_eq!(
            log,
            SfcLog {
                verified: true,
                repaired: 1,
                unrepaired: vec!["b.dll".into()]
            }
        );
        let (s, d, restart) = sfc_outcome(Some(0), "", &log, true);
        assert_eq!(s, Status::Warning);
        assert!(d.contains("b.dll") && d.contains("DISM"), "{d}");
        assert!(!restart);

        let fixed = SfcLog {
            verified: true,
            repaired: 2,
            unrepaired: vec![],
        };
        assert_eq!(
            sfc_outcome(Some(0), "", &fixed, true),
            (Status::Success, "2 files repaired. Restart Windows to finish.".into(), true)
        );
        assert_eq!(
            sfc_outcome(Some(0), "", &fixed, false).0,
            Status::Warning,
            "a check that finds damage is a warning"
        );

        let clean = SfcLog {
            verified: true,
            ..Default::default()
        };
        assert_eq!(sfc_outcome(Some(0), "", &clean, false).1, "No damaged system files.");
        // No log (unreadable): fall back to SFC's own English words.
        assert_eq!(
            sfc_outcome(
                Some(0),
                "Windows Resource Protection did not find any integrity violations.",
                &SfcLog::default(),
                true
            )
            .0,
            Status::Success
        );
        assert_eq!(
            sfc_outcome(
                Some(1),
                "Windows Resource Protection could not perform the requested operation.",
                &SfcLog::default(),
                true
            )
            .0,
            Status::Failed
        );
        let busy = sfc_outcome(
            Some(1),
            "Windows Resource Protection could not start the repair service.",
            &SfcLog::default(),
            false,
        );
        assert_eq!(busy.0, Status::Failed);
        assert!(busy.1.contains("still running"));
        let odd = sfc_outcome(
            Some(2),
            "Beginning system scan.\r\nSomething new happened.\r\n",
            &SfcLog::default(),
            false,
        );
        assert!(odd.1.ends_with("\"Something new happened.\""), "{}", odd.1);
        assert_eq!(sfc_outcome(None, "", &clean, true).0, Status::Failed);
        assert_eq!(
            sfc_outcome(Some(0), "???", &SfcLog::default(), true).0,
            Status::Warning,
            "unknown is never success"
        );
    }

    #[test]
    fn chkdsk_codes() {
        assert_eq!(chkdsk_outcome(Some(0), "C:").0, Status::Success);
        assert_eq!(chkdsk_outcome(Some(3), "C:").0, Status::Warning);
        assert_eq!(chkdsk_outcome(Some(9), "C:").0, Status::Failed);
        assert_eq!(chkdsk_outcome(None, "C:").0, Status::Failed);
    }

    #[test]
    fn registry_shape() {
        let reg = registry();
        let ids: std::collections::BTreeSet<_> = reg.iter().map(|a| a.id()).collect();
        assert_eq!(ids.len(), reg.len());
        assert!(reg.iter().all(|a| a.needs_admin()));
        // Checks change nothing, so they never need a restore point.
        for id in ["system-image-check", "system-files-check", "disk-check"] {
            assert_eq!(reg.iter().find(|a| a.id() == id).unwrap().risk(), Risk::Low);
        }
        for id in [
            "system-image-repair",
            "system-files-repair",
            "disk-repair",
            "windows-update-reset",
            "wmi-repair",
        ] {
            assert_eq!(reg.iter().find(|a| a.id() == id).unwrap().risk(), Risk::Repair);
        }
        let p = reg[2].preview(&ActionContext::default());
        assert!(p.detail.contains("restore point"), "{}", p.detail);
    }

    #[test]
    fn repairs_refuse_without_a_restore_point() {
        // Off Windows no restore point can ever be made.
        if cfg!(windows) {
            return;
        }
        let reg = registry();
        let repair = reg.iter().find(|a| a.id() == "wmi-repair").unwrap();
        let r = repair.run(&ActionContext::new(true));
        assert_eq!(r.status, Status::Failed);
        assert!(r.detail.contains("nothing was changed"), "{}", r.detail);
    }
}
