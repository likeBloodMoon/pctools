//! An [`Action`] built from a list of [`CleanTarget`]s. Most cleanup actions
//! are only that, plus an optional step before deleting (pausing a service,
//! restarting Explorer) and a note about what was left behind.

use std::any::Any;
use std::time::Instant;

use crate::action::{Action, ActionContext, ActionResult, Change, Mode, Risk, Status};
use crate::clean::{CleanReport, CleanTarget, LocationState, clean};
use crate::format::format_bytes;

pub type TargetsFn = Box<dyn Fn() -> Vec<CleanTarget> + Send + Sync>;
/// Runs before deleting, in Apply mode only. Whatever it returns is held
/// while deleting and dropped afterwards, so a paused service restarts even
/// if deleting panics.
pub type PrepareFn = Box<dyn Fn(&ActionContext) -> Result<Option<Box<dyn Any>>, String> + Send + Sync>;
/// Adds a sentence to the result, e.g. "close Chrome to reclaim the rest".
pub type NoteFn = Box<dyn Fn(Mode, &CleanReport) -> Option<String> + Send + Sync>;

pub struct CleanupAction {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub risk: Risk,
    pub needs_admin: bool,
    pub targets: TargetsFn,
    pub prepare: Option<PrepareFn>,
    pub note: Option<NoteFn>,
}

impl CleanupAction {
    pub fn new(id: &'static str, title: &'static str, description: &'static str, targets: TargetsFn) -> Self {
        Self {
            id,
            title,
            description,
            risk: Risk::Low,
            needs_admin: false,
            targets,
            prepare: None,
            note: None,
        }
    }

    pub fn risk(mut self, risk: Risk) -> Self {
        self.risk = risk;
        self
    }

    pub fn needs_admin(mut self) -> Self {
        self.needs_admin = true;
        self
    }

    pub fn prepare(mut self, prepare: PrepareFn) -> Self {
        self.prepare = Some(prepare);
        self
    }

    pub fn note(mut self, note: NoteFn) -> Self {
        self.note = Some(note);
        self
    }
}

fn files(n: u64) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

/// Turns a clean report into the result every caller sees.
pub fn summarize(id: &str, mode: Mode, report: &CleanReport, extra: Option<String>) -> ActionResult {
    let mut changes = Vec::new();
    for l in &report.locations {
        let what = match (&l.state, mode) {
            (LocationState::Done, Mode::Preview) => format!("delete {}", files(l.files)),
            (LocationState::Done, Mode::Apply) => format!("deleted {}", files(l.files)),
            (LocationState::Missing, _) => continue,
            (LocationState::NeedsAdmin, _) => "skipped: needs administrator rights".into(),
            (LocationState::Unreadable, _) => "skipped: could not be opened".into(),
            (LocationState::Refused(reason), _) => format!("refused: {reason}"),
        };
        let mut what = what;
        if l.locked > 0 {
            what.push_str(&format!(", {} in use", l.locked));
        }
        if l.kept_recent > 0 {
            what.push_str(&format!(", {} recent kept", l.kept_recent));
        }
        changes.push(Change {
            target: format!("{} ({})", l.label, l.path.display()),
            what,
            bytes: Some(l.bytes),
        });
    }

    let needs_admin = report.with_state(&LocationState::NeedsAdmin);
    let refused = report.refused().count();
    let found = report.locations.iter().any(|l| l.state != LocationState::Missing);
    let (count, bytes) = (report.files(), report.bytes());

    let mut parts: Vec<String> = Vec::new();
    parts.push(if !found {
        "Nothing to clean on this PC".to_string()
    } else if count == 0 && report.locked() == 0 && report.kept_recent() > 0 {
        "Nothing old enough to delete".to_string()
    } else if count == 0 && report.locked() == 0 {
        "Already clean".to_string()
    } else if mode == Mode::Preview {
        format!("Would delete {}, freeing {}", files(count), format_bytes(bytes))
    } else {
        format!("Deleted {}, {} freed", files(count), format_bytes(bytes))
    });
    if report.locked() > 0 {
        parts.push(format!("{} in use and left in place", files(report.locked())));
    }
    if report.kept_recent() > 0 {
        parts.push(format!("{} too recent to delete, kept", files(report.kept_recent())));
    }
    if needs_admin > 0 {
        parts.push(format!(
            "{} administrator rights",
            if needs_admin == 1 {
                "1 location needs".to_string()
            } else {
                format!("{needs_admin} locations need")
            }
        ));
    }
    parts.extend(extra);
    let detail = format!("{}.", parts.join("; "));

    let status = if refused > 0 {
        Status::Failed
    } else if needs_admin > 0 {
        Status::Warning
    } else if count == 0 {
        Status::Skipped
    } else {
        Status::Success
    };

    ActionResult {
        action: id.into(),
        mode,
        status,
        changes,
        freed_bytes: Some(bytes),
        detail,
        restart_required: false,
        duration_ms: 0,
    }
}

impl Action for CleanupAction {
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
        self.needs_admin
    }
    fn risk(&self) -> Risk {
        self.risk
    }

    fn execute(&self, mode: Mode, ctx: &ActionContext) -> ActionResult {
        let started = Instant::now();
        if self.needs_admin && !ctx.is_admin {
            return ActionResult::simple(
                self.id,
                mode,
                Status::Warning,
                "Needs administrator rights. Restart PC Tools as admin to run this.",
            );
        }
        let targets = (self.targets)();

        let guard = match (&self.prepare, mode) {
            (Some(prepare), Mode::Apply) => match prepare(ctx) {
                Ok(guard) => guard,
                Err(error) => {
                    return ActionResult::simple(self.id, mode, Status::Failed, format!("Nothing was deleted: {error}"));
                }
            },
            _ => None,
        };
        let report = clean(&targets, mode, ctx);
        drop(guard);

        let extra = self.note.as_ref().and_then(|note| note(mode, &report));
        let mut result = summarize(self.id, mode, &report, extra);
        result.duration_ms = started.elapsed().as_millis() as u64;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::TargetKind;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("pctools-cleanup-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("a.tmp"), vec![0u8; 1024]).unwrap();
        std::fs::write(d.join("sub/b.tmp"), vec![0u8; 1024]).unwrap();
        d
    }

    fn action_for(path: PathBuf) -> CleanupAction {
        CleanupAction::new(
            "test",
            "Test",
            "test",
            Box::new(move || vec![CleanTarget::contents("Test folder", path.clone())]),
        )
    }

    #[test]
    fn preview_then_run_through_the_action_contract() {
        let d = dir("contract");
        let action = action_for(d.clone());
        let ctx = ActionContext::new(false);

        let preview = action.preview(&ctx);
        assert_eq!(preview.mode, Mode::Preview);
        assert_eq!(preview.status, Status::Success);
        assert_eq!(preview.freed_bytes, Some(2048));
        assert_eq!(preview.detail, "Would delete 2 files, freeing 2.0 KB.");
        assert_eq!(preview.changes.len(), 1);
        assert!(d.join("sub/b.tmp").exists());

        let run = action.run(&ctx);
        assert_eq!(run.status, Status::Success);
        assert_eq!(run.freed_bytes, preview.freed_bytes);
        assert_eq!(run.detail, "Deleted 2 files, 2.0 KB freed.");
        assert!(!d.join("sub/b.tmp").exists());

        let again = action.run(&ctx);
        assert_eq!(again.status, Status::Skipped);
        assert_eq!(again.detail, "Already clean.");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_missing_folder_is_nothing_to_clean() {
        let action = action_for(std::env::temp_dir().join("pctools-definitely-missing-folder"));
        let result = action.preview(&ActionContext::new(false));
        assert_eq!(result.status, Status::Skipped);
        assert_eq!(result.detail, "Nothing to clean on this PC.");
        assert!(result.changes.is_empty());
    }

    #[test]
    fn admin_only_actions_warn_without_admin_and_touch_nothing() {
        let d = dir("admin");
        let action = action_for(d.clone()).needs_admin();
        let result = action.run(&ActionContext::new(false));
        assert_eq!(result.status, Status::Warning);
        assert!(d.join("a.tmp").exists());
        assert_eq!(action.run(&ActionContext::new(true)).status, Status::Success);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn prepare_runs_only_for_the_real_run_and_its_guard_is_dropped_after() {
        let d = dir("prepare");
        let prepared = Arc::new(AtomicBool::new(false));
        let restored = Arc::new(AtomicBool::new(false));
        struct Restore(Arc<AtomicBool>);
        impl Drop for Restore {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let (p, r) = (prepared.clone(), restored.clone());
        let action = action_for(d.clone()).prepare(Box::new(move |_| {
            p.store(true, Ordering::SeqCst);
            Ok(Some(Box::new(Restore(r.clone())) as Box<dyn Any>))
        }));
        action.preview(&ActionContext::new(false));
        assert!(!prepared.load(Ordering::SeqCst), "preview never stops services");
        action.run(&ActionContext::new(false));
        assert!(prepared.load(Ordering::SeqCst) && restored.load(Ordering::SeqCst));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_prepare_deletes_nothing() {
        let d = dir("prepfail");
        let action = action_for(d.clone()).prepare(Box::new(|_| Err("the service would not stop".into())));
        let result = action.run(&ActionContext::new(true));
        assert_eq!(result.status, Status::Failed);
        assert_eq!(result.detail, "Nothing was deleted: the service would not stop");
        assert!(d.join("a.tmp").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_refused_target_fails_the_action() {
        let action = CleanupAction::new(
            "bad",
            "Bad",
            "bad",
            Box::new(|| vec![CleanTarget::new("root", "/", TargetKind::Contents)]),
        );
        assert_eq!(action.preview(&ActionContext::new(true)).status, Status::Failed);
    }

    #[test]
    fn notes_are_appended() {
        let d = dir("note");
        let action = action_for(d.clone()).note(Box::new(|_, _| Some("close Chrome to reclaim the rest".into())));
        assert_eq!(
            action.preview(&ActionContext::new(false)).detail,
            "Would delete 2 files, freeing 2.0 KB; close Chrome to reclaim the rest."
        );
        std::fs::remove_dir_all(d).unwrap();
    }
}
