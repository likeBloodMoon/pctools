//! The uninstaller's front: listing programs, removing one, and moving what
//! it left into quarantine and back. The window and the command line both
//! come through here, so the safety checks are in one place.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use pctools_core::action::{ActionResult, Change, Mode, Status};
use pctools_core::journal::Undo;
use pctools_core::steps::Steps;
use pctools_core::uninstall::facts::Facts;
use pctools_core::uninstall::leftovers::{self, Depth, Leftover, Roots};
use pctools_core::uninstall::plan::{self, Plan};
use pctools_core::uninstall::quarantine::{self, Item, Rules, Session, State};
use pctools_core::uninstall::{Program, Source};

#[cfg(windows)]
use crate::windows::uninstall as real;

#[cfg(not(windows))]
const ONLY_WINDOWS: &str = "programs are only on Windows";

/// How a removal ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Removed,
    /// Removed, and Windows wants a restart to finish.
    RebootNeeded,
    /// The person said no, in Windows' prompt or in the uninstaller.
    Cancelled,
    /// The uninstaller ended but the program is still registered.
    StillInstalled,
    /// Removed by a recipe, into this quarantine session if it needed one.
    Quarantined(Option<PathBuf>),
    Failed(String),
}

impl Outcome {
    pub fn removed(&self) -> bool {
        matches!(self, Outcome::Removed | Outcome::RebootNeeded | Outcome::Quarantined(_))
    }
}

/// Premultiplied RGBA pixels, top row first.
pub struct Icon {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// This PC's well-known folders, with the personal ones where they really
/// are: OneDrive and people move them.
pub fn roots() -> Roots {
    #[allow(unused_mut)]
    let mut roots = Roots::from_env();
    #[cfg(windows)]
    {
        use ::windows::Win32::System::Com::CoTaskMemFree;
        use ::windows::Win32::UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_SavedGames,
            FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        };
        for id in [
            FOLDERID_Desktop,
            FOLDERID_Documents,
            FOLDERID_Downloads,
            FOLDERID_Music,
            FOLDERID_Pictures,
            FOLDERID_SavedGames,
            FOLDERID_Videos,
        ] {
            // SAFETY: the returned string is copied, then freed with the
            // allocator the documentation names.
            unsafe {
                if let Ok(p) = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) {
                    roots.personal.extend(p.to_string());
                    CoTaskMemFree(Some(p.0 as *const _));
                }
            }
        }
    }
    roots
}

/// Everything installed, by name, entries Windows hides included.
pub fn programs() -> Result<Vec<Program>, String> {
    #[cfg(windows)]
    {
        let (mut all, users, store) = std::thread::scope(|s| {
            let users = s.spawn(real::registry::users);
            let store = s.spawn(real::store::packages);
            (real::registry::machine(), users.join(), store.join())
        });
        all.extend(users.unwrap_or_default());
        // Desktop programs are still worth listing when the Store's service is off.
        if let Ok(Ok(store)) = store {
            all.extend(store);
        }
        // Edge also registers an empty Store package under the same name.
        if all.iter().any(|p| p.source != Source::Store && p.name == "Microsoft Edge") {
            all.retain(|p| !p.key.starts_with("Microsoft.MicrosoftEdge.Stable_"));
        }
        all.sort_by_cached_key(|p| p.name.to_lowercase());
        Ok(all)
    }
    #[cfg(not(windows))]
    Err(ONLY_WINDOWS.into())
}

/// When each was last opened and what of it runs now, in the same order.
pub fn facts(programs: &[Program]) -> Vec<Facts> {
    #[cfg(windows)]
    return real::usage::gather(programs, &roots());
    #[cfg(not(windows))]
    vec![Facts::default(); programs.len()]
}

/// The size of each program's own folder on disk, in the same order.
pub fn sizes(programs: &[Program]) -> Vec<Option<u64>> {
    pctools_core::uninstall::facts::measure(programs, &roots(), || {})
}

/// Icons for the programs, one call of `found` each. Meant for its own thread.
pub fn icons(programs: &[Program], size: i32, mut found: impl FnMut(usize, Icon)) {
    #[cfg(windows)]
    {
        real::icons::init_thread();
        for (i, p) in programs.iter().enumerate() {
            if let Some(icon) = real::icons::source(p).and_then(|file| real::icons::load(&file, size)) {
                found(i, icon);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (programs, size, &mut found);
}

/// How `program` would be removed. `quiet` asks for no window where the
/// installer documents a switch for that.
pub fn plan(program: &Program, quiet: bool) -> Plan {
    #[cfg(windows)]
    let nsis = real::runner::uses_nsis(program);
    #[cfg(not(windows))]
    let nsis = false;
    plan::plan(program, quiet, nsis)
}

/// What `program` left behind, or would. Only reads.
pub fn leftovers(program: &Program, installed: &[Program], depth: Depth) -> Vec<Leftover> {
    let files = leftovers::files(program, installed, &roots(), depth);
    let mut found = files.found;
    #[cfg(windows)]
    {
        found.extend(real::registry::leftover_keys(program, &files.short, files.skip_named));
        if depth == Depth::Deep {
            found.extend(real::registry::deep_leftovers(&files.home));
            found.extend(real::registry::class_leftovers(&files.home));
        }
    }
    leftovers::sort(&mut found);
    found
}

/// What the plan says will happen, as a preview.
pub fn preview(program: &Program, plan: &Plan) -> ActionResult {
    let (status, detail, what) = match plan {
        Plan::Blocked(why) => (Status::Skipped, format!("{} stays: {why}.", program.name), None),
        Plan::Run(c) => (
            Status::Success,
            format!(
                "Would uninstall {} {}.",
                program.name,
                if c.quiet {
                    "without a window"
                } else {
                    "with its own uninstaller's window"
                }
            ),
            Some(format!("run {} {}", c.program, c.args).trim_end().to_string()),
        ),
        Plan::RemovePackage { full_name } => (
            Status::Success,
            format!("Would remove {} for your account.", program.name),
            Some(format!("remove the package {full_name}")),
        ),
        Plan::EntryOnly => (
            Status::Success,
            format!("Would run nothing for {}: only what is left of it is listed.", program.name),
            None,
        ),
        Plan::Recipe(r) => (Status::Success, format!("Would remove {}. {}", program.name, r.explanation()), None),
    };
    let mut r = ActionResult::simple(&program.key, Mode::Preview, status, detail);
    r.changes = what
        .map(|what| Change {
            target: program.name.clone(),
            what,
            bytes: None,
        })
        .into_iter()
        .collect();
    r
}

/// Removes one program and waits until it is really gone.
pub fn run(program: &Program, plan: &Plan, is_admin: bool, stop_waiting: &AtomicBool, steps: &Steps) -> Outcome {
    #[cfg(windows)]
    return real::runner::run(program, plan, is_admin, stop_waiting, steps);
    #[cfg(not(windows))]
    {
        let _ = (program, plan, is_admin, stop_waiting, steps);
        Outcome::Failed(ONLY_WINDOWS.into())
    }
}

/// The outcome as a result line, for the page, the log and the journal.
pub fn result(program: &Program, outcome: &Outcome) -> ActionResult {
    let name = &program.name;
    let (status, detail) = match outcome {
        Outcome::Removed if program.broken => (Status::Success, format!("{name}: nothing had to run.")),
        Outcome::Removed => (Status::Success, format!("{name} is uninstalled.")),
        Outcome::RebootNeeded => (
            Status::Success,
            format!("{name} is uninstalled. Windows wants a restart to finish."),
        ),
        Outcome::Quarantined(Some(_)) => (
            Status::Success,
            format!("{name} is removed. It is in quarantine and can be put back."),
        ),
        Outcome::Quarantined(None) => (Status::Success, format!("{name} is removed by its own uninstaller.")),
        Outcome::Cancelled => (Status::Skipped, format!("{name}: cancelled, nothing was removed.")),
        Outcome::StillInstalled => (
            Status::Warning,
            format!("{name} is still installed: its uninstaller closed without removing it."),
        ),
        Outcome::Failed(why) => (Status::Failed, format!("{name}: {why}")),
    };
    let mut r = ActionResult::simple(&program.key, Mode::Apply, status, detail);
    r.restart_required = *outcome == Outcome::RebootNeeded;
    if outcome.removed() {
        r.changes = vec![Change {
            target: name.clone(),
            what: "uninstall".into(),
            bytes: None,
        }];
    }
    r
}

/// How the journal names an uninstall, and its undo when there is one.
pub fn journal(program: &Program, outcome: &Outcome) -> (String, Option<Undo>) {
    let undo = match outcome {
        Outcome::Quarantined(Some(dir)) => session_id(dir).map(|session| Undo::Quarantine { session }),
        _ => None,
    };
    (format!("Uninstalled: {}", program.name), undo)
}

fn session_id(dir: &std::path::Path) -> Option<String> {
    Some(dir.file_name()?.to_string_lossy().into_owned())
}

/// Programs still there once `gone` is removed, for the leftover scan.
pub fn without(installed: &[Program], gone: &Program) -> Vec<Program> {
    installed.iter().filter(|p| !p.same(gone)).cloned().collect()
}

// ---------------------------------------------------------- quarantine ---

/// A new, empty session. Two in the same second get their own folders.
pub(crate) fn new_session(roots: &Roots, program: &str) -> Result<Session, String> {
    let home = quarantine::home(roots);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let id = (0..100)
        .map(|n| if n == 0 { stamp.clone() } else { format!("{stamp}-{n:02}") })
        .find(|id| !home.join(id).exists())
        .ok_or("Could not name a quarantine folder")?;
    Session::create(&home, &id, program)
}

fn with_rules<R>(f: impl FnOnce(&Rules) -> R) -> R {
    let roots = roots();
    let refuse = |item: &Item| quarantine::refused(item, &roots);
    #[cfg(windows)]
    let keys = real::registry::RealKeys;
    #[cfg(not(windows))]
    let keys = NoKeys;
    f(&Rules {
        keys: &keys,
        refuse: &refuse,
    })
}

/// Moves the chosen leftovers of one program into quarantine.
pub fn clear(program: &str, chosen: &[Leftover], steps: &Steps) -> (ActionResult, Option<Undo>) {
    let done = |status, detail: String| ActionResult::simple("leftovers", Mode::Apply, status, detail);
    let mut session = match new_session(&roots(), program) {
        Ok(s) => s,
        Err(why) => return (done(Status::Failed, why), None),
    };
    let mut changes = Vec::new();
    let mut failed = Vec::new();
    with_rules(|rules| {
        for l in chosen.iter().filter(|l| l.movable()) {
            let Some(item) = l.item.clone() else { continue };
            if quarantine::gone(&item, rules.keys) {
                steps.line(&format!("Already gone: {}", l.path));
                continue;
            }
            match session.take(item, &l.path, rules) {
                Ok(()) => {
                    steps.line(&format!("Moved to quarantine: {}", l.path));
                    changes.push(Change {
                        target: l.path.clone(),
                        what: "move to quarantine".into(),
                        bytes: (l.bytes > 0).then_some(l.bytes),
                    });
                }
                Err(why) => {
                    steps.line(&format!("Left in place: {}: {why}", l.path));
                    failed.push(format!("{}: {why}", l.path));
                }
            }
        }
    });
    let denied = session.denied();
    let mut detail = format!(
        "{} of {program} moved to quarantine.",
        pctools_core::format::count(changes.len() as u64, "leftover")
    );
    if denied > 0 {
        detail.push_str(&format!(
            " {} administrator rights: restart PC Tools as administrator and finish it from the quarantine list.",
            if denied == 1 {
                "One needs".into()
            } else {
                format!("{denied} need")
            }
        ));
    } else if let Some(first) = failed.first() {
        detail.push_str(&format!(" {} left in place, the first: {first}", failed.len()));
    }
    let undo = (!changes.is_empty()).then(|| session_id(&session.dir)).flatten();
    if changes.is_empty() && denied == 0 {
        // Nothing in it: don't leave an empty session behind.
        let _ = session.delete();
    }
    let mut r = done(
        match (changes.is_empty(), failed.is_empty()) {
            (_, true) => Status::Success,
            (false, false) => Status::Warning,
            (true, false) => Status::Failed,
        },
        detail,
    );
    r.changes = changes;
    (r, undo.map(|session| Undo::Quarantine { session }))
}

/// Sessions with something in them, newest first.
pub fn sessions() -> Vec<Session> {
    quarantine::sessions(&quarantine::home(&roots()))
        .into_iter()
        .filter(|s| s.held() > 0 || s.denied() > 0 || s.entries.iter().any(|e| e.state == State::Pending))
        .collect()
}

/// The session with this id. An id is a folder's name, never a path.
fn session(id: &str) -> Result<Session, String> {
    let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_digit() || c == '-');
    plain
        .then(|| Session::load(&quarantine::home(&roots()).join(id)))
        .flatten()
        .ok_or_else(|| format!("There is no quarantine '{id}' any more."))
}

/// Puts back everything a session holds.
pub fn put_back(id: &str) -> ActionResult {
    let done = |status, detail: String| ActionResult::simple("leftovers", Mode::Apply, status, detail);
    let mut s = match session(id) {
        Ok(s) => s,
        Err(why) => return done(Status::Skipped, why),
    };
    let held = s.held();
    let failed = with_rules(|rules| s.restore_all(rules));
    match failed.first() {
        None => done(
            Status::Success,
            format!("{} of {} put back.", pctools_core::format::count(held as u64, "item"), s.app),
        ),
        Some((label, why)) => done(
            Status::Warning,
            format!(
                "{} of {held} of {} put back. The rest stays in quarantine, the first: {label}: {why}",
                held.saturating_sub(failed.len()),
                s.app
            ),
        ),
    }
}

/// Tries again what needed administrator rights.
pub fn finish(id: &str) -> ActionResult {
    let done = |status, detail: String| ActionResult::simple("leftovers", Mode::Apply, status, detail);
    let run = || -> Result<(usize, String), String> {
        let mut s = session(id)?;
        s.requeue_denied()?;
        Ok((with_rules(|rules| s.finish(rules)), s.app))
    };
    match run() {
        Ok((0, app)) => done(Status::Success, format!("The rest of {app} is in quarantine too.")),
        Ok((n, app)) => done(
            Status::Warning,
            format!(
                "{} of {app} could still not be moved; it may be in use.",
                pctools_core::format::count(n as u64, "item")
            ),
        ),
        Err(why) => done(Status::Failed, why),
    }
}

/// Deletes a session's files for good.
pub fn delete(id: &str) -> ActionResult {
    let done = |status, detail: String| ActionResult::simple("leftovers", Mode::Apply, status, detail);
    match session(id).and_then(|s| {
        let app = s.app.clone();
        s.delete().map(|()| app)
    }) {
        Ok(app) => done(Status::Success, format!("What was left of {app} is deleted for good.")),
        Err(why) => done(Status::Failed, why),
    }
}

/// Who an entry is installed for, in words.
pub fn installed_for(p: &Program) -> String {
    match &p.source {
        Source::Machine64 | Source::Machine32 => "All accounts".into(),
        Source::User { current: true, .. } => "You".into(),
        Source::User { name, .. } => name.clone(),
        Source::Store => "You, from the Store".into(),
    }
}

#[cfg(not(windows))]
struct NoKeys;

#[cfg(not(windows))]
impl quarantine::Keys for NoKeys {
    fn key_exists(&self, _: quarantine::Hive, _: &str, _: bool) -> bool {
        false
    }
    fn save_key(&self, _: quarantine::Hive, _: &str, _: bool, _: &str) -> Result<(), String> {
        Err(ONLY_WINDOWS.into())
    }
    fn delete_key(&self, _: quarantine::Hive, _: &str, _: bool) -> Result<(), String> {
        Err(ONLY_WINDOWS.into())
    }
    fn load_key(&self, _: bool, _: &str) -> Result<(), String> {
        Err(ONLY_WINDOWS.into())
    }
    fn read_value(&self, _: quarantine::Hive, _: &str, _: bool, _: &str) -> Result<Option<String>, String> {
        Err(ONLY_WINDOWS.into())
    }
    fn write_value(&self, _: quarantine::Hive, _: &str, _: bool, _: &str, _: &str) -> Result<(), String> {
        Err(ONLY_WINDOWS.into())
    }
    fn delete_value(&self, _: quarantine::Hive, _: &str, _: bool, _: &str) -> Result<(), String> {
        Err(ONLY_WINDOWS.into())
    }
}
