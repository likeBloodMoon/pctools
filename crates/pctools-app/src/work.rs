//! One change to Windows at a time. Windows Update, DISM and SFC all go
//! through the servicing stack and wait on or trip over each other; a
//! cleanup of downloaded updates during an install breaks the install. So
//! while one page is changing the system, every other page's start button
//! waits, and says what it is waiting for.

use eframe::egui::{Context, Id, RichText, Ui};

fn slot() -> Id {
    Id::unique("pctools-system-change")
}

/// Set by the window each frame: what is changing the system now.
pub fn set(ctx: &Context, running: Option<&'static str>) {
    ctx.data_mut(|d| match running {
        Some(what) => {
            d.insert_temp(slot(), what);
        }
        None => d.remove::<&'static str>(slot()),
    });
}

/// What is changing the system now, if anything.
pub fn running(ctx: &Context) -> Option<&'static str> {
    ctx.data(|d| d.get_temp(slot()))
}

/// Whether a new change may start now.
pub fn free(ctx: &Context) -> bool {
    running(ctx).is_none()
}

/// Under a start button that is waiting: what for.
pub fn note(ui: &mut Ui) {
    if let Some(what) = running(ui.ctx()) {
        ui.label(
            RichText::new(format!(
                "Waits for {what} to finish: PC Tools changes Windows one thing at a time, so two don't trip over each other."
            ))
            .small()
            .color(crate::theme::p().caution),
        );
    }
}
