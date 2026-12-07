//! Switching optional services off and back, with a preview and a saved
//! original. Only services on `pctools_core::services::OPTIONAL` can be named.

use pctools_core::action::{ActionResult, Change, Mode, Status};
use pctools_core::services::{NEVER, OptionalService, ServiceBackups, StartType};

use crate::sys;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Disabled,
    Manual,
    /// Whatever it was before PC Tools first changed it.
    Restore,
}

/// Each service name's start type and whether it runs; `None` where it
/// is not installed (Fax on Home, Xbox services removed, ...).
/// One service's start type and whether it runs; `None` if not installed.
pub fn state(name: &str) -> Option<(StartType, bool)> {
    sys::service_state(name)
}

pub fn states(svc: &OptionalService) -> Vec<(&'static str, Option<(StartType, bool)>)> {
    states_with(svc, &sys::service_state)
}

pub type Lookup = dyn Fn(&str) -> Option<(StartType, bool)>;

pub fn states_with(svc: &OptionalService, lookup: &Lookup) -> Vec<(&'static str, Option<(StartType, bool)>)> {
    svc.names.iter().map(|n| (*n, lookup(n))).collect()
}

pub fn change(svc: &OptionalService, target: Target, mode: Mode, is_admin: bool, backups: &mut ServiceBackups) -> ActionResult {
    change_with(svc, target, mode, is_admin, backups, &sys::service_state)
}

/// [`change`] with the service lookup passed in (the demo window uses this).
pub fn change_with(
    svc: &OptionalService,
    target: Target,
    mode: Mode,
    is_admin: bool,
    backups: &mut ServiceBackups,
    lookup: &Lookup,
) -> ActionResult {
    let mut result = ActionResult::simple(svc.id, mode, Status::Success, "");
    // A second guard behind the allowlist, in case the two lists ever drift.
    if let Some(n) = svc.names.iter().find(|n| NEVER.iter().any(|x| x.eq_ignore_ascii_case(n))) {
        result.status = Status::Failed;
        result.detail = format!("{n} is a service PC Tools never changes.");
        return result;
    }

    let mut plan = Vec::new();
    let current = states_with(svc, lookup);
    for (name, state) in current.iter().copied() {
        let Some((now, running)) = state else { continue };
        let want = match target {
            Target::Disabled => StartType::Disabled,
            Target::Manual => StartType::Manual,
            Target::Restore => match backups.0.get(name) {
                Some(t) => *t,
                None => continue,
            },
        };
        if want != now {
            let stop = want == StartType::Disabled && running;
            let start = target == Target::Restore && matches!(want, StartType::Automatic | StartType::AutomaticDelayed) && !running;
            let mut what = format!("{} to {}", now.label(), want.label());
            if stop {
                what.push_str(", and stop it");
            }
            if start {
                what.push_str(", and start it");
            }
            result.changes.push(Change {
                target: name.into(),
                what,
                bytes: None,
            });
            plan.push((name, now, want, stop, start));
        }
    }
    if plan.is_empty() {
        result.status = Status::Skipped;
        result.detail = match target {
            Target::Restore => "Nothing to restore: PC Tools has not changed this service.".into(),
            _ if current.iter().all(|(_, s)| s.is_none()) => "Not installed on this PC.".into(),
            _ => "Already set.".into(),
        };
        return result;
    }
    if mode == Mode::Preview {
        result.detail = format!("Would change {}.", pctools_core::format::count(plan.len() as u64, "service"));
        return result;
    }
    if !is_admin {
        result.status = Status::Failed;
        result.detail = pctools_core::cleanup::NEEDS_ADMIN.into();
        return result;
    }

    let mut errors = Vec::new();
    for (name, now, want, stop, start) in plan {
        if target != Target::Restore {
            backups.0.entry(name.to_string()).or_insert(now);
        }
        if let Err(e) = sys::set_service_start(name, want) {
            errors.push(e);
            continue;
        }
        if target == Target::Restore {
            backups.0.remove(name);
        }
        // The start type already took; a service that refuses to stop or
        // start now follows it from the next restart.
        let _ = if stop {
            sys::stop_service(name)
        } else if start {
            sys::start_service(name)
        } else {
            Ok(())
        };
    }
    if let Some(e) = errors.first() {
        result.status = Status::Failed;
        result.detail = format!("Could not change {}: {e}", svc.title);
    } else {
        result.detail = format!(
            "{} is {}.",
            svc.title,
            match target {
                Target::Disabled => "disabled",
                Target::Manual => "set to start only when needed",
                Target::Restore => "back to how it was",
            }
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_windows_nothing_is_installed() {
        let svc = pctools_core::services::find("telemetry").unwrap();
        let r = change(svc, Target::Disabled, Mode::Preview, false, &mut ServiceBackups::default());
        if cfg!(not(windows)) {
            assert_eq!(r.status, Status::Skipped);
            assert!(r.detail.contains("Not installed"));
        }
    }
}
