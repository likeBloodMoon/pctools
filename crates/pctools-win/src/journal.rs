//! Undoing a change from the journal. Each kind goes back through the same
//! code that made it, and only if nothing else has changed it since.

use pctools_core::action::{ActionContext, ActionResult, Mode, Status};
use pctools_core::journal::{Entry, Undo};
use pctools_core::log::Logger;
use pctools_core::model::StartupToggle;
use pctools_core::services::{self, ServiceBackups};
use pctools_core::tweaks::{self, Backups, Registry, State};

use crate::servicectl::{self, Target};

/// Where undo reads and writes: the real registry and services, or the
/// demo window's stand-ins.
pub struct Undoer<'a> {
    pub registry: &'a dyn Registry,
    pub service_lookup: &'a servicectl::Lookup,
    pub is_admin: bool,
}

impl Undoer<'_> {
    /// Undoes `e`, writes the undo to the journal when it worked, and
    /// returns what happened.
    pub fn undo(&self, e: &Entry, logger: &Logger) -> ActionResult {
        let r = self.apply(e);
        logger.info(format!("undo #{} {}: {:?}, {}", e.seq, e.action, r.status, r.detail));
        if let Some(j) = logger.journal() {
            j.record_undo(e, &r);
        }
        r
    }

    fn apply(&self, e: &Entry) -> ActionResult {
        let done = |status, detail: String| ActionResult::simple(&e.action, Mode::Apply, status, detail);
        let changed = |what: &str| {
            done(
                Status::Skipped,
                format!(
                    "{what} has been changed since by something else, so it was left as it is. Change it on its own page if you still want to."
                ),
            )
        };
        let Some(undo) = &e.undo else {
            return done(Status::Skipped, "This change can't be undone.".into());
        };
        match undo {
            Undo::Tweak { id, on } => {
                let Some(t) = tweaks::catalogue::find(id) else {
                    return done(
                        Status::Failed,
                        format!("This version of PC Tools no longer knows the setting '{id}'."),
                    );
                };
                let back = if *on { State::On } else { State::Off };
                match tweaks::state(self.registry, t) {
                    Ok(s) if s == back => done(
                        Status::Skipped,
                        format!("{} is already {}.", t.title, if *on { "on" } else { "off" }),
                    ),
                    Ok(State::Partly) => changed(t.title),
                    Ok(_) => {
                        let path = Backups::default_path();
                        let mut backups = Backups::load(&path);
                        let r = tweaks::set(self.registry, t, *on, Mode::Apply, self.is_admin, &mut backups);
                        if let Err(err) = backups.save(&path) {
                            return done(Status::Warning, format!("{} Its backup could not be saved: {err}", r.detail));
                        }
                        r
                    }
                    Err(err) => done(Status::Failed, err),
                }
            }
            Undo::Service { id, now } => {
                let Some(svc) = services::find(id) else {
                    return done(
                        Status::Failed,
                        format!("This version of PC Tools no longer knows the service '{id}'."),
                    );
                };
                let current = svc.names.iter().find_map(|n| (self.service_lookup)(n)).map(|(t, _)| t);
                if current != Some(*now) {
                    return changed(svc.title);
                }
                let path = ServiceBackups::default_path();
                let mut backups = ServiceBackups::load(&path);
                let r = servicectl::change_with(svc, Target::Restore, Mode::Apply, self.is_admin, &mut backups, self.service_lookup);
                let _ = backups.save(&path);
                r
            }
            Undo::Startup { hive, key, name, enabled } => {
                let toggle = StartupToggle {
                    hive: *hive,
                    key: key.clone(),
                    name: name.clone(),
                };
                match crate::set_startup_enabled(&toggle, *enabled) {
                    Ok(()) => done(
                        Status::Success,
                        format!("{name} {} start with Windows again.", if *enabled { "will" } else { "won't" }),
                    ),
                    Err(err) => done(Status::Failed, format!("{err:#}")),
                }
            }
            Undo::Dns => {
                let reg = crate::netsettings::registry();
                match reg.iter().find(|a| a.id() == "dns-restore") {
                    Some(a) => a.run(&ActionContext::new(self.is_admin)),
                    None => done(Status::Failed, "DNS restore is missing.".into()),
                }
            }
            Undo::App { family } => {
                crate::apps::open_store_page(family);
                // Not Success: it is undone only once the app is back.
                done(
                    Status::Warning,
                    "Opened its Microsoft Store page. Press Get there to install it again.".into(),
                )
            }
            Undo::Quarantine { session } => crate::uninstall::put_back(session),
            Undo::Classic { id } => match pctools_core::classic::find(id) {
                Some(item) => crate::classic::take_away(item, Mode::Apply, self.is_admin, &Default::default()),
                None => done(Status::Failed, format!("This version of PC Tools no longer knows '{id}'.")),
            },
            Undo::Schedule { profile } => match crate::schedule::remove(profile) {
                Ok(()) => done(Status::Success, format!("The schedule for {profile} is removed.")),
                Err(err) => done(Status::Failed, err),
            },
        }
    }
}
