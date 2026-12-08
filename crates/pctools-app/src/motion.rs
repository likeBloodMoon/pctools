//! Motion: short, eased animations. All of it follows Windows' "Animation
//! effects" setting; with it off, everything simply appears.

use std::sync::OnceLock;

use eframe::egui::{Context, Id};

/// Hover and press.
pub const FAST: f32 = 0.12;
/// Switches, tabs, the navigation pill, page entrances.
pub const NORMAL: f32 = 0.24;
/// Numbers counting up and gauges filling.
pub const SLOW: f32 = 0.9;

/// How often a page with work in progress redraws its counters.
pub const TICK: std::time::Duration = std::time::Duration::from_millis(33);

pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PCTOOLS_NO_MOTION").is_none() && pctools_win::appearance::animations_enabled())
}

/// Fast at first, gentle at the end, as Fluent's decelerate curve.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Goes from 0 to 1 over `secs`, starting the first frame `id` is asked
/// for on the current page visit.
pub fn intro(ctx: &Context, id: Id, secs: f32) -> f32 {
    if !enabled() {
        return 1.0;
    }
    let id = id.with(page_visit(ctx));
    let now = ctx.input(|i| i.time);
    let start = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    let t = ((now - start) as f32 / secs).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    ease_out(t)
}

/// Follows `target` smoothly when it changes.
pub fn follow(ctx: &Context, id: Id, target: f32, secs: f32) -> f32 {
    ctx.animate_value_with_time(id, target, if enabled() { secs } else { 0.0 })
}

/// 0 when off, 1 when on, eased in between.
pub fn toggle(ctx: &Context, id: Id, on: bool, secs: f32) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, on, if enabled() { secs } else { 0.0 }, eframe::egui::emath::easing::cubic_out)
}

fn visit_id() -> Id {
    Id::unique("pctools-page-visit")
}

/// Counts page visits, so entrances play again each time a page opens.
pub fn page_visit(ctx: &Context) -> u64 {
    ctx.data(|d| d.get_temp(visit_id()).unwrap_or(0))
}

pub fn new_page_visit(ctx: &Context) {
    ctx.data_mut(|d| {
        let n: u64 = d.get_temp(visit_id()).unwrap_or(0);
        d.insert_temp(visit_id(), n + 1);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn ease_out_ends_where_it_should() {
        assert_eq!(super::ease_out(0.0), 0.0);
        assert_eq!(super::ease_out(1.0), 1.0);
        assert_eq!(super::ease_out(2.0), 1.0);
        assert!(super::ease_out(0.5) > 0.5, "decelerates");
    }
}
