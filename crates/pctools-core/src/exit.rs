//! Exit codes, unchanged from the PowerShell CLI so scripts keep working.
//!
//! | Code | Meaning |
//! |------|---------|
//! | 0    | every action succeeded |
//! | 1    | at least one warning, nothing failed |
//! | 2    | at least one action failed |
//! | 3010 | succeeded, but a restart is required |

use crate::action::{ActionResult, Status};

pub const SUCCESS: i32 = 0;
pub const WARNING: i32 = 1;
pub const FAILED: i32 = 2;
pub const RESTART_REQUIRED: i32 = 3010;

/// Failure outranks a warning, a warning outranks a pending restart.
pub fn from_results(results: &[ActionResult]) -> i32 {
    if results.iter().any(|r| r.status == Status::Failed) {
        FAILED
    } else if results.iter().any(|r| r.status == Status::Warning) {
        WARNING
    } else if results.iter().any(|r| r.restart_required) {
        RESTART_REQUIRED
    } else {
        SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::Mode;

    fn result(status: Status, restart: bool) -> ActionResult {
        ActionResult {
            action: "x".into(),
            mode: Mode::Apply,
            status,
            changes: vec![],
            freed_bytes: None,
            detail: String::new(),
            restart_required: restart,
            duration_ms: 0,
        }
    }

    #[test]
    fn precedence() {
        assert_eq!(from_results(&[]), SUCCESS);
        assert_eq!(
            from_results(&[result(Status::Success, false), result(Status::Skipped, false)]),
            SUCCESS
        );
        assert_eq!(from_results(&[result(Status::Success, true)]), RESTART_REQUIRED);
        assert_eq!(
            from_results(&[result(Status::Warning, false), result(Status::Success, true)]),
            WARNING
        );
        assert_eq!(
            from_results(&[result(Status::Warning, false), result(Status::Failed, false)]),
            FAILED
        );
    }
}
