//! Profiles, choosing actions, and running them one after another.
//!
//! Two rules live here rather than in each caller, so the GUI and the CLI
//! cannot disagree:
//! - An action whose risk is [`Risk::ByNameOnly`] can never be part of a
//!   profile. It runs only when picked by its own name.
//! - A cancelled run stops between actions and reports the rest as skipped.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use anyhow::{Result, bail};
use serde::Serialize;

use crate::action::{Action, ActionContext, ActionResult, Mode, Risk, Status};
use crate::log::Logger;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Profile {
    pub name: &'static str,
    pub description: &'static str,
    pub actions: &'static [&'static str],
}

/// The built-in maintenance profiles. Same names as the PowerShell version;
/// Storage also covers app caches and old logs.
pub const PROFILES: &[Profile] = &[
    Profile {
        name: "Quick",
        description: "Reclaim disk space. No repairs, no restart, a minute or two.",
        actions: &["temp", "recycle-bin", "browser-cache", "dns-cache"],
    },
    Profile {
        name: "Storage",
        description: "More space: app caches, update and delivery caches, crash dumps and old logs. No repairs.",
        actions: &[
            "temp",
            "recycle-bin",
            "browser-cache",
            "app-caches",
            "windows-update-cache",
            "delivery-optimization",
            "crash-dumps",
            "windows-logs",
        ],
    },
    Profile {
        name: "Repair",
        description: "Windows' own repair, in the right order: a restore point, DISM, then SFC, then a disk check. 20 to 45 minutes.",
        actions: &["system-image-repair", "system-files-repair", "disk-check"],
    },
];

pub fn profile(name: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

/// Looks up actions by id. Refuses unknown ids (so a typo fails before
/// anything runs) and refuses by-name-only actions when `from_profile`.
pub fn select<'a>(registry: &'a [Box<dyn Action>], ids: &[&str], from_profile: bool) -> Result<Vec<&'a dyn Action>> {
    let mut chosen: Vec<&dyn Action> = Vec::new();
    for id in ids {
        let Some(action) = registry.iter().find(|a| a.id().eq_ignore_ascii_case(id)) else {
            let known: Vec<_> = registry.iter().map(|a| a.id()).collect();
            bail!("unknown action '{id}'. Known actions: {}", known.join(", "));
        };
        if from_profile && action.risk() == Risk::ByNameOnly {
            bail!(
                "'{}' gives up something that cannot be got back, so it is never part of a profile; ask for it by name",
                action.id()
            );
        }
        if !chosen.iter().any(|c| c.id() == action.id()) {
            chosen.push(action.as_ref());
        }
    }
    Ok(chosen)
}

/// Runs each action in order. `on_start` is called before each one with its
/// position, for progress displays.
pub fn run(
    actions: &[&dyn Action],
    mode: Mode,
    ctx: &ActionContext,
    logger: &Logger,
    mut on_start: impl FnMut(usize, &dyn Action),
) -> Vec<ActionResult> {
    let mut results = Vec::with_capacity(actions.len());
    for (i, action) in actions.iter().enumerate() {
        if ctx.cancelled() {
            results.push(ActionResult::simple(
                action.id(),
                mode,
                Status::Skipped,
                "Cancelled before it started.",
            ));
            continue;
        }
        on_start(i, *action);
        ctx.steps.begin(action.title());
        let verb = if mode == Mode::Preview { "Previewing" } else { "Running" };
        logger.info(format!("{verb} {}", action.id()));
        let started = Instant::now();
        let mut result = catch_unwind(AssertUnwindSafe(|| action.execute(mode, ctx)))
            .unwrap_or_else(|_| ActionResult::simple(action.id(), mode, Status::Failed, "The action crashed; see the log."));
        result.duration_ms = started.elapsed().as_millis() as u64;
        let line = format!("{} {:?}: {}", action.id(), result.status, result.detail);
        match result.status {
            Status::Failed => logger.error(line),
            Status::Warning => logger.warn(line),
            _ => logger.info(line),
        }
        ctx.steps.finish(result.status.into(), result.detail.clone());
        logger.record(&result, action.title(), action.undo());
        results.push(result);
    }
    results
}

/// Total bytes freed (or, after a preview, that would be freed).
pub fn total_freed(results: &[ActionResult]) -> u64 {
    results.iter().filter_map(|r| r.freed_bytes).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        id: &'static str,
        risk: Risk,
        status: Status,
        panics: bool,
    }

    impl Action for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        fn title(&self) -> &'static str {
            self.id
        }
        fn description(&self) -> &'static str {
            ""
        }
        fn needs_admin(&self) -> bool {
            false
        }
        fn risk(&self) -> Risk {
            self.risk
        }
        fn execute(&self, mode: Mode, _ctx: &ActionContext) -> ActionResult {
            if self.panics {
                panic!("boom");
            }
            let mut r = ActionResult::simple(self.id, mode, self.status, "ok");
            r.freed_bytes = Some(10);
            r
        }
    }

    fn registry() -> Vec<Box<dyn Action>> {
        vec![
            Box::new(Fake {
                id: "temp",
                risk: Risk::Low,
                status: Status::Success,
                panics: false,
            }),
            Box::new(Fake {
                id: "prefetch",
                risk: Risk::ByNameOnly,
                status: Status::Success,
                panics: false,
            }),
            Box::new(Fake {
                id: "crashy",
                risk: Risk::Low,
                status: Status::Success,
                panics: true,
            }),
            Box::new(Fake {
                id: "warny",
                risk: Risk::Low,
                status: Status::Warning,
                panics: false,
            }),
        ]
    }

    fn quiet_logger() -> Logger {
        Logger::at(None)
    }

    #[test]
    fn selection_rules() {
        let reg = registry();
        assert_eq!(
            select(&reg, &["TEMP", "temp"], true).unwrap().len(),
            1,
            "case-insensitive, no duplicates"
        );
        assert!(select(&reg, &["prefetch"], false).is_ok(), "by name is fine");
        let err = select(&reg, &["temp", "prefetch"], true).err().unwrap().to_string();
        assert!(err.contains("never part of a profile"), "{err}");
        let err = select(&reg, &["tmep"], false).err().unwrap().to_string();
        assert!(err.contains("unknown action 'tmep'") && err.contains("temp, prefetch"), "{err}");
    }

    #[test]
    fn a_crash_becomes_a_failed_result_and_the_run_continues() {
        let reg = registry();
        let chosen = select(&reg, &["crashy", "temp"], false).unwrap();
        let mut started = Vec::new();
        let ctx = ActionContext::new(false);
        let results = run(&chosen, Mode::Apply, &ctx, &quiet_logger(), |i, a| started.push((i, a.id())));
        assert_eq!(started, vec![(0, "crashy"), (1, "temp")]);
        assert_eq!(results[0].status, Status::Failed);
        assert_eq!(results[1].status, Status::Success);
        // Each action is a step, ended the way its result ended.
        let steps = ctx.steps.snapshot();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].outcome, crate::steps::Outcome::Failed);
        assert_eq!(steps[0].detail, results[0].detail);
        assert_eq!(steps[1].outcome, crate::steps::Outcome::Done);
        assert_eq!(crate::exit::from_results(&results), crate::exit::FAILED);
    }

    #[test]
    fn cancelled_runs_skip_the_rest() {
        let reg = registry();
        let chosen = select(&reg, &["temp", "warny"], false).unwrap();
        let ctx = ActionContext::new(false);
        ctx.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        let results = run(&chosen, Mode::Apply, &ctx, &quiet_logger(), |_, _| {});
        assert!(results.iter().all(|r| r.status == Status::Skipped));
        assert_eq!(total_freed(&results), 0);
    }

    #[test]
    fn history_keeps_what_ran_and_not_what_needed_admin() {
        let dir = std::env::temp_dir().join(format!("pctools-runner-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let journal = || crate::journal::Journal::at(dir.join("journal.jsonl"));
        let logger = Logger::at(None).with_journal(Some(journal()));
        let admin = crate::cleanup::CleanupAction::new("old", "Old", "old", Box::new(Vec::new)).needs_admin();
        let reg = registry();
        let temp = select(&reg, &["temp"], false).unwrap();
        let chosen: Vec<&dyn Action> = vec![&admin, temp[0]];
        let results = run(&chosen, Mode::Apply, &ActionContext::new(false), &logger, |_, _| {});
        assert_eq!(results[0].detail, crate::cleanup::NEEDS_ADMIN);
        let titles: Vec<String> = journal().read().entries.into_iter().map(|e| e.title).collect();
        assert_eq!(titles, ["temp"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn totals_and_exit_codes() {
        let reg = registry();
        let chosen = select(&reg, &["temp", "warny"], false).unwrap();
        let results = run(&chosen, Mode::Preview, &ActionContext::new(false), &quiet_logger(), |_, _| {});
        assert_eq!(total_freed(&results), 20);
        assert_eq!(crate::exit::from_results(&results), crate::exit::WARNING);
    }

    #[test]
    fn profiles_have_unique_names_and_no_duplicates() {
        for p in PROFILES {
            let mut ids = p.actions.to_vec();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), p.actions.len(), "{} lists an action twice", p.name);
        }
        assert!(profile("quick").is_some() && profile("STORAGE").is_some() && profile("nope").is_none());
    }
}
