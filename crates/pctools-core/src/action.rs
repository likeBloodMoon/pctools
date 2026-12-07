//! The contract every mutating action will implement, from v0.2 on.
//!
//! The safety model is in the shape of the trait: an action has exactly one
//! `execute` function, and `preview` and `run` are that function called with
//! a different [`Mode`]. The plan the GUI shows under "Preview" is produced by
//! the same code that does the work, so the two cannot drift apart.
//!
//! v0.1 is read-only and ships no actions; this module fixes the contract so
//! the cleanup actions in v0.2 have a stable shape to land in.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde::Serialize;

use crate::usage::ScanProgress;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Mode {
    /// Work out what would change and report it. Must not change anything.
    Preview,
    /// Make the changes.
    Apply,
}

/// How much an action gives up that cannot be got back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Risk {
    /// Safe to include in a profile.
    Low,
    /// Needs a restore point first.
    Repair,
    /// Never part of a profile; must be chosen by name (Prefetch, Winsock
    /// reset, Windows.old, event logs, app removal).
    ByNameOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Status {
    Success,
    Warning,
    Failed,
    Skipped,
}

/// One thing an action would change, or did.
#[derive(Debug, Clone, Serialize)]
pub struct Change {
    /// A path, a service name, a registry value.
    pub target: String,
    /// "delete", "disable", "set to Manual", ...
    pub what: String,
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActionResult {
    pub action: String,
    pub mode: Mode,
    pub status: Status,
    pub changes: Vec<Change>,
    pub freed_bytes: Option<u64>,
    pub detail: String,
    pub restart_required: bool,
    pub duration_ms: u64,
}

/// What an action is allowed to know about the run it is part of.
#[derive(Debug, Clone, Default)]
pub struct ActionContext {
    pub is_admin: bool,
    /// Files and bytes handled so far, and the cancel flag. Shared with
    /// whoever is watching the run.
    pub progress: Arc<ScanProgress>,
}

impl ActionContext {
    pub fn new(is_admin: bool) -> Self {
        Self {
            is_admin,
            progress: Arc::new(ScanProgress::default()),
        }
    }

    pub fn cancelled(&self) -> bool {
        self.progress.cancel.load(Ordering::Relaxed)
    }
}

impl ActionResult {
    /// A result with no changes, for the early returns every action has.
    pub fn simple(action: &str, mode: Mode, status: Status, detail: impl Into<String>) -> Self {
        Self {
            action: action.into(),
            mode,
            status,
            changes: Vec::new(),
            freed_bytes: None,
            detail: detail.into(),
            restart_required: false,
            duration_ms: 0,
        }
    }
}

pub trait Action: Send + Sync {
    /// Stable identifier used in profiles and on the command line.
    fn id(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn needs_admin(&self) -> bool;
    fn risk(&self) -> Risk;

    /// The single code path. In [`Mode::Preview`] it must not change anything.
    fn execute(&self, mode: Mode, ctx: &ActionContext) -> ActionResult;

    fn preview(&self, ctx: &ActionContext) -> ActionResult {
        self.execute(Mode::Preview, ctx)
    }

    fn run(&self, ctx: &ActionContext) -> ActionResult {
        self.execute(Mode::Apply, ctx)
    }
}
