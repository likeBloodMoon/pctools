//! Reading, bringing back and taking away the older parts of Windows in
//! [`pctools_core::classic`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use pctools_core::action::{ActionResult, Change, Mode, Status};
use pctools_core::classic::{self, Brought, Download, Entry, Found, How, ITEMS, Item, Part, Program, Record, State};
use pctools_core::cleanup::NEEDS_ADMIN;
use pctools_core::format::format_bytes;
use pctools_core::journal::{self, Undo};
use pctools_core::steps::Steps;
use pctools_core::tweaks::{self, Backups, Registry};

use crate::dism::{self, DismOutcome};
use crate::process::{run_hidden, run_streaming};

/// `%name%` at the start of a catalogue path, filled in. None when this
/// Windows has no such folder.
fn expand(path: &str) -> Option<PathBuf> {
    let (name, rest) = path.strip_prefix('%')?.split_once('%')?;
    let root = PathBuf::from(std::env::var_os(name)?);
    Some(root.join(rest.trim_start_matches('\\')))
}

fn exists(path: &str) -> bool {
    expand(path).is_some_and(|p| p.is_file())
}

/// The state of Windows' optional components. DISM can list them all, but
/// that takes from seconds to over a minute, so features come from WMI and
/// DISM is asked only about a capability whose files aren't there.
struct Components {
    features: Result<Vec<(String, State)>, String>,
    admin: bool,
}

impl Components {
    fn read(is_admin: bool) -> Self {
        #[cfg(windows)]
        let features = crate::windows::features().map_err(|e| format!("{e:#}"));
        #[cfg(not(windows))]
        let features = Err("only available on Windows".into());
        Self { features, admin: is_admin }
    }

    fn feature(&self, name: &str) -> Option<State> {
        let list = self.features.as_ref().ok()?;
        list.iter().find(|(n, _)| n == name).map(|(_, s)| s.clone())
    }

    fn find(&self, capability: &str, feature: &str, files: &[&str]) -> (Part, State) {
        if capability.is_empty() {
            return (Part::Feature(feature.into()), self.only_a_feature(feature));
        }
        let part = Part::Capability(capability.into());
        if files.iter().any(|f| exists(f)) {
            return (part, State::Here);
        }
        if !self.admin {
            return (part, State::NeedsAdmin);
        }
        match state_of(&part) {
            // Older versions have some of these as a feature instead.
            State::Unavailable(why) => match self.feature(feature) {
                Some(state) => (Part::Feature(feature.into()), state),
                None => (part, State::Unavailable(why)),
            },
            state => (part, state),
        }
    }

    fn only_a_feature(&self, name: &str) -> State {
        match (self.feature(name), &self.features) {
            (Some(state), _) => state,
            (None, Err(e)) => State::Unknown(e.clone()),
            (None, Ok(_)) if name == "NetFx3" => State::Unavailable(classic::NET35_ELSEWHERE.into()),
            (None, Ok(_)) => State::Unavailable(classic::NOT_OFFERED.into()),
        }
    }
}

/// The folder that holds the Windows this runs on.
fn system_root() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("SystemRoot")?).parent()?.to_path_buf())
}

/// Where an older Windows may be: the Windows.old of an upgrade, and the
/// other drives.
fn older_windows() -> Vec<PathBuf> {
    let system = system_root();
    let mut out: Vec<PathBuf> = system.iter().map(|r| r.join("Windows.old")).collect();
    use pctools_core::probe::SystemProbe;
    for d in crate::WindowsProbe.disk_space().unwrap_or_default() {
        let root = PathBuf::from(format!("{}\\", d.drive.trim_end_matches('\\')));
        if Some(&root) != system.as_ref() {
            out.push(root);
        }
    }
    out
}

fn look_for(program: &Program, source: Option<&Path>, older: &[PathBuf]) -> Option<Found> {
    match source {
        Some(p) => classic::find_copy(program, p),
        None => older.iter().find_map(|p| classic::find_copy(program, p)),
    }
}

const NO_OLDER: &str = "No older Windows was found on this PC's drives.";

/// Every item and whether it is on this PC. Takes a second, and a few more
/// as administrator for each part DISM is asked about.
pub fn list(is_admin: bool) -> Vec<Entry> {
    let parts = Components::read(is_admin);
    let older = older_windows();
    let record = Record::load(&Record::default_path());
    let applied = Backups::load(&Backups::default_path());
    ITEMS
        .iter()
        .map(|item| {
            let brought = record.0.get(item.id);
            let mut open = Some(item.open).and_then(expand).filter(|p| p.is_file());
            let state = match item.how {
                How::Tweak { id, needs, .. } => tweak_state(id, needs, &crate::WinRegistry),
                How::Component {
                    capability,
                    feature,
                    files,
                    ..
                } => parts.find(capability, feature, files).1,
                How::Copy(program) => match brought {
                    Some(Brought::Copy { exe, .. }) if exe.is_file() => {
                        open = Some(exe.clone());
                        State::Here
                    }
                    _ => match system_root().and_then(|r| classic::find_in(program, &r)) {
                        Some(f) => {
                            open = Some(f.exe);
                            State::Here
                        }
                        None if look_for(program, None, &older).is_some() => State::Off,
                        None => State::Unavailable(NO_OLDER.into()),
                    },
                },
                How::Download(d) => match brought {
                    Some(Brought::Copy { exe, .. }) if exe.is_file() => {
                        open = Some(exe.clone());
                        State::Here
                    }
                    _ if d.sha256.is_empty() => State::Unavailable(classic::NOT_RELEASED.into()),
                    _ => State::Off,
                },
                How::Store(_) => State::Store,
                How::Gone(_) => State::Gone,
            };
            let can_undo = match item.how {
                // On by itself in some versions of Windows, which isn't ours to undo.
                How::Tweak { id, .. } => state == State::Here && applied.0.contains_key(id),
                _ => brought.is_some() && matches!(state, State::Here | State::Restart),
            };
            Entry {
                id: item.id,
                title: item.title,
                what: item.what,
                group: item.group,
                open: open.filter(|_| state == State::Here),
                state,
                can_undo,
            }
        })
        .collect()
}

/// A tweak item's state, with the registry to read (the window's demo has
/// its own).
pub fn tweak_state(id: &str, needs: &str, reg: &dyn Registry) -> State {
    if !needs.is_empty() && !exists(needs) {
        return State::Unavailable("Its files are no longer in this Windows.".into());
    }
    let Some(t) = tweaks::catalogue::find(id) else {
        return State::Unknown("PC Tools doesn't know its setting.".into());
    };
    match tweaks::state(reg, t) {
        Ok(tweaks::State::On) => State::Here,
        Ok(_) => State::Off,
        Err(e) => State::Unknown(e),
    }
}

fn failed(mut r: ActionResult, why: impl Into<String>) -> ActionResult {
    r.status = Status::Failed;
    r.detail = why.into();
    r
}

/// Switches an item's tweak, as the Tweaks page does.
fn switch(id: &str, on: bool, mode: Mode, is_admin: bool) -> (ActionResult, String, Option<Undo>) {
    let t = tweaks::catalogue::find(id).expect("a test checks every id");
    let path = Backups::default_path();
    let mut backups = Backups::load(&path);
    let mut r = tweaks::set(&crate::WinRegistry, t, on, mode, is_admin, &mut backups);
    if mode == Mode::Apply
        && r.status == Status::Success
        && let Err(e) = backups.save(&path)
    {
        r.status = Status::Warning;
        r.detail.push_str(&format!(" Its backup could not be saved: {e}"));
    }
    let (title, undo) = journal::tweak(t, on);
    (r, title, undo)
}

/// Previews or brings back one item. `source` is an older Windows to copy
/// from; without it the usual places are searched. Returns the journal's
/// title and undo with the result.
pub fn bring_back(item: &Item, source: Option<&Path>, mode: Mode, is_admin: bool, steps: &Steps) -> (ActionResult, String, Option<Undo>) {
    let (title, undo) = journal::classic(item, true);
    let r = ActionResult::simple(item.id, mode, Status::Success, "");
    let r = match item.how {
        How::Tweak { id, needs, .. } => {
            if let State::Unavailable(why) = tweak_state(id, needs, &crate::WinRegistry) {
                return (failed(r, format!("{}: {why}", item.title)), title, None);
            }
            return switch(id, true, mode, is_admin);
        }
        How::Component {
            capability,
            feature,
            parent,
            files,
        } => add_component(item, [capability, feature, parent], files, r, mode, is_admin, steps),
        How::Copy(program) => copy_program(item, program, source, r, mode, steps),
        How::Download(d) => download_program(item, d, r, mode, steps),
        How::Store(_) => {
            let mut r = r;
            r.status = Status::Skipped;
            r.detail = format!("{} is installed from the Microsoft Store. Open its page there.", item.title);
            r
        }
        How::Gone(instead) => failed(r, format!("{} can't come back. {instead}", item.title)),
    };
    let undo = undo.filter(|_| Record::load(&Record::default_path()).0.contains_key(item.id));
    (r, title, undo)
}

/// Previews or takes away one item PC Tools brought back.
pub fn take_away(item: &Item, mode: Mode, is_admin: bool, steps: &Steps) -> ActionResult {
    if let How::Tweak { id, .. } = item.how {
        return switch(id, false, mode, is_admin).0;
    }
    let mut r = ActionResult::simple(item.id, mode, Status::Success, "");
    let path = Record::default_path();
    let mut record = Record::load(&path);
    let Some(brought) = record.0.get(item.id).cloned() else {
        r.status = Status::Skipped;
        r.detail = format!("PC Tools didn't bring back {}, so it leaves it alone.", item.title);
        return r;
    };
    r = match &brought {
        Brought::Component { part, parent } => remove_component(item, part, parent.as_deref(), r, mode, is_admin, steps),
        Brought::Copy { dir, exe, shortcut } => remove_copy(item, dir, exe, shortcut.as_deref(), r, mode),
    };
    if mode == Mode::Apply && r.status != Status::Failed {
        record.0.remove(item.id);
        if let Err(e) = record.save(&path) {
            r.status = Status::Warning;
            r.detail.push_str(&format!(" PC Tools' record of it could not be updated: {e}"));
        }
    }
    r
}

/// Adds to the record after the change itself worked.
fn remember(item: &Item, brought: Brought, r: &mut ActionResult) {
    let path = Record::default_path();
    let mut record = Record::load(&path);
    record.0.insert(item.id.into(), brought);
    if let Err(e) = record.save(&path) {
        r.status = Status::Warning;
        r.detail
            .push_str(&format!(" PC Tools could not note that down ({e}), so it can't undo it later."));
    }
}

// ------------------------------------------------- Optional components ---

/// Runs DISM on a component and shows its percentage. A run that has begun
/// is let finish: stopping it half way leaves Windows to clean up.
fn run_dism(args: &[&str], steps: &Steps) -> Result<(DismOutcome, String), String> {
    let all: Vec<&str> = ["/English", "/Online"]
        .iter()
        .chain(args)
        .chain(["/NoRestart"].iter())
        .copied()
        .collect();
    let out = run_streaming(
        "dism.exe",
        &all,
        Duration::from_secs(60 * 60),
        &mut |text| {
            if let Some(p) = crate::repair::progress(text) {
                steps.progress(Some(p / 100.0), format!("{p:.0}%"));
            }
        },
        &|| false,
    )?;
    if out.timed_out {
        return Err("Windows didn't finish within an hour. Restart and look again.".into());
    }
    let (outcome, mut text) = dism::outcome(out.code);
    if outcome == DismOutcome::Failed
        && let Some(why) = out.code.and_then(classic::fetch_error)
    {
        text = why.into();
    }
    Ok((outcome, text))
}

/// DISM's error for a capability this Windows has never heard of.
const NO_SUCH_NAME: i32 = 87;

/// The state DISM reports for one component. Needs administrator rights.
fn state_of(part: &Part) -> State {
    let arg = match part {
        Part::Capability(n) => ["/Get-CapabilityInfo".to_string(), format!("/CapabilityName:{n}")],
        Part::Feature(n) => ["/Get-FeatureInfo".to_string(), format!("/FeatureName:{n}")],
    };
    let out = match run_hidden("dism.exe", &["/English", "/Online", &arg[0], &arg[1]], Duration::from_secs(180)) {
        Ok(o) => o,
        Err(e) => return State::Unknown(e),
    };
    if out.code == Some(NO_SUCH_NAME) {
        return State::Unavailable(classic::NOT_OFFERED.into());
    }
    let analysis = dism::parse_analysis(&out.stdout);
    match analysis.fields.iter().find(|(label, _)| label == "State") {
        Some((_, word)) => classic::component_state(word),
        None => State::Unknown(dism::outcome(out.code).1),
    }
}

fn add_component(
    item: &Item,
    [capability, feature, parent]: [&str; 3],
    files: &[&str],
    mut r: ActionResult,
    mode: Mode,
    is_admin: bool,
    steps: &Steps,
) -> ActionResult {
    let parts = Components::read(is_admin);
    let (part, state) = parts.find(capability, feature, files);
    match &state {
        State::Here => {
            r.status = Status::Skipped;
            r.detail = format!("{} is already on this PC.", item.title);
            return r;
        }
        State::Restart => {
            r.status = Status::Skipped;
            r.restart_required = true;
            r.detail = format!("{} is waiting for a restart.", item.title);
            return r;
        }
        State::Unavailable(why) | State::Unknown(why) => return failed(r, format!("{}: {why}", item.title)),
        _ => {}
    }
    let parent = (!parent.is_empty() && parts.feature(parent) != Some(State::Here)).then(|| parent.to_string());
    r.changes = vec![Change {
        target: item.title.into(),
        what: "add it with Windows' own optional features; downloaded from Windows Update if this PC lacks it".into(),
        bytes: None,
    }];
    if let Some(p) = &parent {
        r.changes.push(Change {
            target: p.clone(),
            what: "switch on the feature it belongs to".into(),
            bytes: None,
        });
    }
    if mode == Mode::Preview {
        r.detail = format!("Would bring back {}. This can take a few minutes.", item.title);
        if state == State::NeedsAdmin {
            r.detail
                .push_str(" Whether this Windows still offers it shows once PC Tools runs as administrator.");
        }
        return r;
    }
    if !is_admin {
        return failed(r, NEEDS_ADMIN);
    }

    steps.begin(format!("Add {}", item.title));
    let ran = match &part {
        Part::Capability(n) => run_dism(&["/Add-Capability", &format!("/CapabilityName:{n}")], steps),
        Part::Feature(n) => run_dism(&["/Enable-Feature", &format!("/FeatureName:{n}"), "/All"], steps),
    };
    r = match ran {
        Err(e) => failed(r, e),
        Ok((DismOutcome::Failed, why)) => failed(r, format!("{} could not be added. {why}", item.title)),
        Ok((o, _)) => {
            r.restart_required = o == DismOutcome::RestartRequired;
            // DISM's word isn't enough: ask Windows what it has now.
            match state_of(&part) {
                State::Here | State::Restart => {
                    r.detail = format!("{} is back.", item.title);
                    remember(item, Brought::Component { part, parent }, &mut r);
                    r
                }
                _ => failed(
                    r,
                    format!(
                        "Windows reported success, but {} still isn't there. Restart and try again.",
                        item.title
                    ),
                ),
            }
        }
    };
    steps.finish(r.status.into(), r.detail.clone());
    r
}

fn remove_component(
    item: &Item,
    part: &Part,
    parent: Option<&str>,
    mut r: ActionResult,
    mode: Mode,
    is_admin: bool,
    steps: &Steps,
) -> ActionResult {
    r.changes = vec![Change {
        target: item.title.into(),
        what: "remove it with Windows' own optional features".into(),
        bytes: None,
    }];
    if let Some(p) = parent {
        r.changes.push(Change {
            target: p.into(),
            what: "switch it off again, as it was before".into(),
            bytes: None,
        });
    }
    if mode == Mode::Preview {
        r.detail = format!("Would take {} away again.", item.title);
        return r;
    }
    if !is_admin {
        return failed(r, NEEDS_ADMIN);
    }
    steps.begin(format!("Take away {}", item.title));
    let disable = |n: &str| run_dism(&["/Disable-Feature", &format!("/FeatureName:{n}")], steps);
    let ran = match part {
        Part::Capability(n) => run_dism(&["/Remove-Capability", &format!("/CapabilityName:{n}")], steps),
        Part::Feature(n) => disable(n),
    };
    r = match ran {
        Err(e) => failed(r, e),
        Ok((DismOutcome::Failed, why)) => failed(r, format!("{} could not be taken away. {why}", item.title)),
        Ok((o, _)) => {
            r.restart_required = o == DismOutcome::RestartRequired;
            r.detail = format!("{} is gone again.", item.title);
            match parent.map(disable) {
                None | Some(Ok((DismOutcome::Success, _))) => {}
                Some(Ok((DismOutcome::RestartRequired, _))) => r.restart_required = true,
                Some(_) => {
                    r.status = Status::Warning;
                    r.detail
                        .push_str(" The feature it belongs to could not be switched off, and does nothing by itself.");
                }
            }
            r
        }
    };
    steps.finish(r.status.into(), r.detail.clone());
    r
}

// -------------------------------------------------- Copied programs -------

/// `%LOCALAPPDATA%\Programs\PC Tools Classic`: every copy has a folder of its
/// own here, and nothing else is ever deleted.
fn copies_dir() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Programs")
            .join("PC Tools Classic"),
    )
}

fn copy_program(item: &Item, program: &Program, source: Option<&Path>, mut r: ActionResult, mode: Mode, steps: &Steps) -> ActionResult {
    let Some(base) = copies_dir() else {
        return failed(r, "Windows didn't say where your programs go.");
    };
    let record = Record::load(&Record::default_path());
    if matches!(record.0.get(item.id), Some(Brought::Copy { exe, .. }) if exe.is_file()) {
        r.status = Status::Skipped;
        r.detail = format!("{} is already on this PC.", item.title);
        return r;
    }
    let Some(found) = look_for(program, source, &older_windows()) else {
        let what = match source {
            Some(p) => format!("{} has no {} in it", p.display(), item.title),
            None => NO_OLDER.trim_end_matches('.').to_string(),
        };
        return failed(
            r,
            format!("{what}. Give the drive or folder of a Windows that came with it, such as D:\\ or a backup's Windows folder."),
        );
    };
    let dir = base.join(item.title);
    r.changes = vec![Change {
        target: dir.display().to_string(),
        what: format!("copy {} here, with a shortcut in the Start menu", found.exe.display()),
        bytes: Some(found.bytes),
    }];
    #[cfg(windows)]
    if crate::process::file_company(&found.exe).as_deref() != Some("Microsoft Corporation") {
        return failed(
            r,
            format!("{} isn't Microsoft's own program, so it isn't copied.", found.exe.display()),
        );
    }
    if mode == Mode::Preview {
        r.detail = format!("Would bring back {} from {}.", item.title, found.exe.display());
        return r;
    }
    steps.begin(format!("Copy {}", item.title));
    r = match classic::copy_into(&found, &dir) {
        Err(e) => failed(r, format!("{} could not be copied: {e}", item.title)),
        Ok(exe) => {
            r.detail = format!("{} is back, in the Start menu.", item.title);
            let shortcut = shortcut(item.title, &exe);
            if shortcut.is_none() {
                r.status = Status::Warning;
                r.detail = format!("{} is back in {}, but its shortcut could not be made.", item.title, dir.display());
            }
            remember(item, Brought::Copy { dir, exe, shortcut }, &mut r);
            r
        }
    };
    steps.finish(r.status.into(), format!("{} ({})", r.detail, format_bytes(found.bytes)));
    r
}

/// Fetches `d` into `to` with Windows' own curl. Kept only when it is byte
/// for byte the file whose checksum is known; otherwise nothing stays.
pub fn fetch(d: &Download, to: &Path, steps: &Steps) -> Result<u64, String> {
    let part = to.with_extension("part");
    let tidy = |why: String| {
        let _ = std::fs::remove_file(&part);
        why
    };
    let curl = pctools_core::net::speed::default_curl().display().to_string();
    let file = part.display().to_string();
    let max = d.max_bytes.to_string();
    let args = [
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--stderr",
        "-",
        "--proto",
        "=https",
        "--connect-timeout",
        "20",
        "--max-time",
        "300",
        "--max-filesize",
        &max,
        "--output",
        &file,
        d.url,
    ];
    steps.progress(None, "Downloading");
    let out = run_hidden(&curl, &args, Duration::from_secs(320)).map_err(tidy)?;
    if out.code != Some(0) {
        let why = out.stdout.trim().trim_start_matches("curl: ").to_string();
        return Err(tidy(format!(
            "The download didn't work. Check the internet connection, then try again. ({why})"
        )));
    }
    let bytes = std::fs::read(&part).map_err(|e| tidy(e.to_string()))?;
    if sha256(&bytes).as_deref() != Some(d.sha256) {
        return Err(tidy(
            "What arrived isn't the file PC Tools expects, so it was deleted and nothing was installed.".into(),
        ));
    }
    std::fs::rename(&part, to).map_err(|e| tidy(e.to_string()))?;
    Ok(bytes.len() as u64)
}

#[cfg(windows)]
fn sha256(bytes: &[u8]) -> Option<String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    // SAFETY: a built-in algorithm handle, and slices with their own lengths.
    let done = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) };
    done.is_ok().then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}
#[cfg(not(windows))]
fn sha256(_: &[u8]) -> Option<String> {
    None
}

fn download_program(item: &Item, d: &Download, mut r: ActionResult, mode: Mode, steps: &Steps) -> ActionResult {
    let Some(base) = copies_dir() else {
        return failed(r, "Windows didn't say where your programs go.");
    };
    if matches!(Record::load(&Record::default_path()).0.get(item.id), Some(Brought::Copy { exe, .. }) if exe.is_file()) {
        r.status = Status::Skipped;
        r.detail = format!("{} is already on this PC.", item.title);
        return r;
    }
    if d.sha256.is_empty() {
        return failed(r, format!("{}: {}", item.title, classic::NOT_RELEASED));
    }
    let dir = base.join(item.title);
    r.changes = vec![Change {
        target: dir.display().to_string(),
        what: format!(
            "download {} here, check that it is the right file, and add a shortcut to the Start menu",
            d.url
        ),
        bytes: None,
    }];
    if mode == Mode::Preview {
        r.detail = format!("Would install {}, for your account only.", item.title);
        return r;
    }
    steps.begin(format!("Install {}", item.title));
    let exe = dir.join(d.file);
    let got = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|()| fetch(d, &exe, steps));
    r = match got {
        Err(e) => {
            // Only if it is empty: an old copy may still be in it.
            let _ = std::fs::remove_dir(&dir);
            failed(r, e)
        }
        Ok(bytes) => {
            r.detail = format!("{} is in the Start menu. ({})", item.title, format_bytes(bytes));
            let shortcut = shortcut(item.title, &exe);
            if shortcut.is_none() {
                r.status = Status::Warning;
                r.detail = format!("{} is in {}, but its shortcut could not be made.", item.title, dir.display());
            }
            remember(item, Brought::Copy { dir, exe, shortcut }, &mut r);
            r
        }
    };
    steps.finish(r.status.into(), r.detail.clone());
    r
}

fn shortcut(title: &str, exe: &Path) -> Option<PathBuf> {
    let menu = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Start Menu\Programs");
    let link = menu.join(format!("{title}.lnk"));
    #[cfg(windows)]
    let made = crate::windows::make_shortcut(exe, &link).is_ok();
    #[cfg(not(windows))]
    let made = {
        let _ = exe;
        false
    };
    made.then_some(link)
}

/// Deletes a program. Windows can hold on to one for a moment after it was
/// closed, so a refusal is final only after a few seconds.
fn remove_soon(exe: &Path) -> std::io::Result<()> {
    let begun = std::time::Instant::now();
    loop {
        match std::fs::remove_file(exe) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && begun.elapsed() < Duration::from_secs(6) => {
                std::thread::sleep(Duration::from_millis(250));
            }
            done => return done,
        }
    }
}

fn remove_copy(item: &Item, dir: &Path, exe: &Path, shortcut: Option<&Path>, mut r: ActionResult, mode: Mode) -> ActionResult {
    // The record is a file anyone can edit: only a copy's own folder goes.
    let ours = copies_dir().is_some_and(|b| dir == b.join(item.title)) && exe.parent() == Some(dir);
    if !ours {
        return failed(r, format!("{} isn't a folder PC Tools made, so it was left alone.", dir.display()));
    }
    r.changes = vec![Change {
        target: dir.display().to_string(),
        what: "delete the copy and its shortcut".into(),
        bytes: None,
    }];
    if mode == Mode::Preview {
        r.detail = format!("Would take {} away again.", item.title);
        return r;
    }
    // The program first: Windows refuses that while it is open, and then
    // nothing else has been touched.
    if exe.exists()
        && let Err(e) = remove_soon(exe)
    {
        return failed(
            r,
            format!("{} could not be deleted. Close it first if it is open. ({e})", item.title),
        );
    }
    if let Err(e) = std::fs::remove_dir_all(dir)
        && dir.exists()
    {
        r.status = Status::Warning;
        r.detail = format!("{} is gone, but some of its files stayed in {}: {e}", item.title, dir.display());
    } else {
        r.detail = format!("{} is gone again.", item.title);
    }
    if let Some(s) = shortcut.filter(|s| s.extension().is_some_and(|e| e == "lnk")) {
        let _ = std::fs::remove_file(s);
    }
    r
}

/// The Store's search for a game.
pub fn store_search(query: &str) -> String {
    format!("ms-windows-store://search/?query={}", query.replace(' ', "%20"))
}

/// Starts a program that is on this PC. Explorer starts it, so it runs with
/// the user's own rights also when PC Tools runs as administrator.
pub fn open(exe: &Path) -> Result<(), String> {
    std::process::Command::new(crate::process::windows_tool("explorer.exe"))
        .arg(exe)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{} could not be opened: {e}", exe.display()))
}

/// Brings one item back or takes it away, and writes it to the log and the
/// journal. An undo is tied to the change it undid, so History doesn't
/// offer it a second time.
pub fn change(
    item: &Item,
    back: bool,
    source: Option<&Path>,
    mode: Mode,
    is_admin: bool,
    steps: &Steps,
    logger: &pctools_core::log::Logger,
) -> ActionResult {
    if back {
        let (r, title, undo) = bring_back(item, source, mode, is_admin, steps);
        logger.info(format!("classic {} {:?}: {}", item.id, r.status, r.detail));
        logger.record(&r, &title, undo);
        return r;
    }
    let r = take_away(item, mode, is_admin, steps);
    logger.info(format!("classic {} away {:?}: {}", item.id, r.status, r.detail));
    let undid = |u: &Undo| match (u, item.how) {
        (Undo::Classic { id }, _) => id == item.id,
        (Undo::Tweak { id, on: false }, How::Tweak { id: tweak, .. }) => id == tweak,
        _ => false,
    };
    if mode == Mode::Apply
        && let Some(j) = logger.journal()
    {
        let read = j.read();
        match read
            .entries
            .iter()
            .rev()
            .find(|e| e.undo.as_ref().is_some_and(undid) && !read.is_undone(e.seq))
        {
            Some(e) => {
                j.record_undo(e, &r);
            }
            None => {
                logger.record(&r, &journal::classic(item, false).0, None);
            }
        }
    }
    r
}
