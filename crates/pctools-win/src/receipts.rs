//! Taking the measurements for before-and-after receipts.

use chrono::Local;
use pctools_core::receipts::{Measure, Receipt, Receipts, usual_start};

#[cfg(not(windows))]
use crate::stub::sys;
#[cfg(windows)]
use crate::windows::sys;

/// "C:", where Windows lives.
pub fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
}

/// Bytes free on the system drive, for a cleanup's "before".
pub fn free_now() -> Option<f64> {
    sys::free_space(&format!("{}\\", system_drive())).map(|b| b as f64)
}

/// Records a cleanup's receipt: `before` taken before it ran, the "after"
/// now.
pub fn record_free_space(what: &str, before: Option<f64>) {
    let (Some(before), Some(after)) = (before, free_now()) else {
        return;
    };
    Receipts::append(Receipt {
        when: Local::now(),
        what: what.into(),
        measure: Measure::FreeSpace { drive: system_drive() },
        before,
        after: Some(after),
        measured: Some(Local::now()),
    });
}

/// Opens a start-time receipt for a change that may make Windows start
/// faster, measured at the next start. Reads the boot log in the
/// background; without readable starts (it needs admin) there is no
/// receipt, because there is no "before".
pub fn open_start_time(what: String) {
    std::thread::spawn(move || {
        let boots = crate::boot::report(pctools_core::receipts::STARTS_AVERAGED).boots;
        if let Some(before) = usual_start(&boots) {
            Receipts::append(Receipt {
                when: Local::now(),
                what,
                measure: Measure::StartTime,
                before,
                after: None,
                measured: None,
            });
        }
    });
}

/// All receipts, with any start-time ones whose start has come filled in.
pub fn settled() -> Receipts {
    let path = Receipts::default_path();
    let mut all = Receipts::load(&path);
    if all.0.iter().any(|r| r.measure == Measure::StartTime && r.after.is_none()) && all.settle(&crate::boot::report(20).boots) > 0 {
        let _ = all.save(&path);
    }
    all
}
