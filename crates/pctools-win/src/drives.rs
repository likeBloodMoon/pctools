//! A drive's details and keeping it optimised, through Windows' own
//! optimiser: TRIM for an SSD, defragmenting for a hard disk.

use std::time::Duration;

use pctools_core::action::{ActionResult, Mode, Status};
use pctools_core::drives::VolumeDetails;
use pctools_core::steps::{Outcome, Steps};

/// What is under `drive` ("C:"). Reads only; no administrator rights needed.
pub fn details(drive: &str) -> VolumeDetails {
    #[cfg(windows)]
    return crate::windows::volume::details(drive);
    #[cfg(not(windows))]
    VolumeDetails {
        drive: drive.to_string(),
        ..Default::default()
    }
}

/// The newest events Windows' optimiser wrote, as XML, for checking what it
/// records on a given Windows build.
pub fn optimiser_events(max: usize) -> Vec<String> {
    #[cfg(windows)]
    return crate::windows::eventlog::query(
        "Application",
        "*[System[Provider[@Name='Microsoft-Windows-Defrag' or @Name='defrag']]]",
        max,
    )
    .unwrap_or_default();
    #[cfg(not(windows))]
    {
        let _ = max;
        Vec::new()
    }
}

/// The optimiser is given this long; a large, badly fragmented hard disk
/// can take hours.
const LIMIT: Duration = Duration::from_secs(6 * 3600);

/// Runs Windows' optimiser on `drive` (`defrag C: /O`), which TRIMs an SSD
/// and defragments a hard disk, writing its progress to `steps`. Needs
/// administrator rights. `cancelled` stops it; Windows' optimiser stops
/// cleanly between moves, so nothing is left half done.
pub fn optimise(details: &VolumeDetails, mode: Mode, is_admin: bool, steps: &Steps, cancelled: &dyn Fn() -> bool) -> ActionResult {
    let drive = details.drive.as_str();
    let what = match details.media() {
        pctools_core::drives::Media::Ssd => "TRIM",
        pctools_core::drives::Media::Hdd => "defragment",
        pctools_core::drives::Media::Unknown => "optimise",
    };
    let mut r = ActionResult::simple(
        "optimise-drive",
        mode,
        Status::Success,
        format!("Would {what} {drive}: {}", details.what_optimising_does()),
    );
    if let Err(why) = details.can_optimise() {
        r.status = Status::Skipped;
        r.detail = why.into();
        return r;
    }
    if mode == Mode::Preview {
        return r;
    }
    if !is_admin {
        r.status = Status::Warning;
        r.detail = pctools_core::cleanup::NEEDS_ADMIN.into();
        return r;
    }
    steps.begin(format!(
        "{} {drive}",
        if what == "TRIM" { "TRIM".to_string() } else { capital(what) }
    ));
    let run = crate::process::run_streaming(
        "defrag.exe",
        &[drive, "/O", "/U", "/V"],
        LIMIT,
        &mut |text| {
            for piece in text.split(['\r', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
                match crate::repair::progress(piece) {
                    Some(p) => steps.progress(Some(p / 100.0), piece),
                    None => steps.line(piece),
                }
            }
        },
        cancelled,
    );
    match run {
        Ok(out) if cancelled() => {
            steps.finish(
                Outcome::Skipped,
                "Stopped. The optimiser stops between moves, so nothing is half done.",
            );
            r.status = Status::Skipped;
            r.detail = format!("Stopped optimising {drive}.");
            let _ = out;
        }
        Ok(out) if out.code == Some(0) => {
            let done = match what {
                "TRIM" => format!("{drive} TRIMmed: the SSD knows which blocks are free."),
                "defragment" => format!("{drive} defragmented."),
                _ => format!("{drive} optimised."),
            };
            steps.finish(Outcome::Done, done.clone());
            r.detail = done;
        }
        Ok(out) => {
            let last = out
                .stdout
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("no message");
            let why = format!("Windows' optimiser stopped with code {:?}: {last}", out.code);
            steps.finish(Outcome::Failed, why.clone());
            r.status = Status::Failed;
            r.detail = why;
        }
        Err(e) => {
            steps.finish(Outcome::Failed, e.clone());
            r.status = Status::Failed;
            r.detail = e;
        }
    }
    r
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
