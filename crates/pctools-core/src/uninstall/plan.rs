//! Decides how an app gets removed: which program to run, with which switches.
//!
//! Quiet switches are only used where the installer documents them. For
//! anything else the app's own uninstaller window is shown; nothing is guessed.

use super::recipe::Recipe;
use super::split_command;
use super::{Installer, Program, Source};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Command {
    pub program: String,
    pub args: String,
    /// Runs without showing the uninstaller's own window.
    pub quiet: bool,
    /// Machine-wide installs need administrator rights to remove.
    pub needs_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum Plan {
    Run(Command),
    /// The app's own uninstaller refuses to run; a known recipe lifts the block
    /// first. Needs administrator rights.
    Recipe(Recipe),
    /// Store / MSIX package, removed through Windows for the current user.
    RemovePackage {
        full_name: String,
    },
    /// The program is already gone and only its entry is left: nothing runs,
    /// and the entry is offered as a leftover to move into quarantine.
    EntryOnly,
    /// Cannot be removed this way; the text says why.
    Blocked(&'static str),
}

/// `nsis` says the uninstaller file was recognised as NSIS (see [`is_nsis`]).
pub fn plan(app: &Program, quiet: bool, nsis: bool) -> Plan {
    if matches!(app.source, Source::User { current: false, .. }) {
        // Its uninstaller belongs to another account: running it from this
        // one removes the wrong thing, or runs their command with your rights.
        return Plan::Blocked("Installed for another account; sign in there to remove it");
    }
    // Before the mark below: Edge's entry often carries it, and that is what
    // the recipe is for.
    if let Some(recipe) = Recipe::for_app(app) {
        return Plan::Recipe(recipe);
    }
    if app.no_remove {
        return Plan::Blocked("Its installer marked it as not removable");
    }
    if app.source == Source::Store {
        return if app.hidden || crate::software::apps::is_never(app.key.split('_').next().unwrap_or_default()) {
            Plan::Blocked("Part of Windows, or needed to get apps back")
        } else {
            Plan::RemovePackage {
                full_name: app.key.clone(),
            }
        };
    }
    if app.broken {
        return Plan::EntryOnly;
    }
    let needs_admin = matches!(app.source, Source::Machine64 | Source::Machine32);
    let command = |program: String, args: String, quiet| {
        Plan::Run(Command {
            program,
            args,
            quiet,
            needs_admin,
        })
    };

    if let Installer::Msi(code) = &app.installer {
        let switches = if quiet { " /qn /norestart" } else { "" };
        return command("msiexec.exe".into(), format!("/x {code}{switches}"), quiet);
    }
    if quiet && let Some((program, args)) = app.quiet_uninstall_string.as_deref().and_then(split_command) {
        return command(program, args, true);
    }
    let Some((program, args)) = app.uninstall_string.as_deref().and_then(split_command) else {
        return Plan::Blocked("No uninstaller is registered");
    };
    let switches = match (quiet, &app.installer, nsis) {
        (true, Installer::Inno, _) => Some("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"),
        (true, _, true) => Some("/S"),
        _ => None,
    };
    match switches {
        Some(switches) => command(program, format!("{args} {switches}").trim().to_string(), true),
        None => command(program, args, false),
    }
}

/// Recognises an NSIS uninstaller from the start of its file. NSIS stubs carry
/// the name "Nullsoft.NSIS" in their manifest.
pub fn is_nsis(file_start: &[u8]) -> bool {
    const MARK: &[u8] = b"Nullsoft.NSIS";
    file_start.windows(MARK.len()).any(|window| window == MARK)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(key: &str, installer: Installer, uninstall: Option<&str>) -> Program {
        Program {
            name: "Demo".into(),
            version: None,
            publisher: None,
            source: Source::Machine64,
            key: key.into(),
            install_location: None,
            uninstall_string: uninstall.map(String::from),
            quiet_uninstall_string: None,
            icon: None,
            estimated_size_kib: None,
            installed: None,
            installer,
            hidden: false,
            no_remove: false,
            broken: false,
        }
    }

    fn run(plan: Plan) -> Command {
        match plan {
            Plan::Run(command) => command,
            other => panic!("expected a command, got {other:?}"),
        }
    }

    #[test]
    fn msi_uses_the_product_code_and_ignores_the_registered_string() {
        let code = "{0A1B2C3D-0000-1111-2222-333344445555}";
        let msi = app(
            code,
            Installer::Msi(code.into()),
            Some("MsiExec.exe /I{0A1B2C3D-0000-1111-2222-333344445555}"),
        );
        let quiet = run(plan(&msi, true, false));
        assert_eq!(
            (quiet.program.as_str(), quiet.args.as_str()),
            ("msiexec.exe", &*format!("/x {code} /qn /norestart"))
        );
        assert!(quiet.quiet && quiet.needs_admin);
        let shown = run(plan(&msi, false, false));
        assert_eq!(shown.args, format!("/x {code}"));
        assert!(!shown.quiet);
    }

    #[test]
    fn inno_and_nsis_get_their_documented_switches() {
        let inno = app("Demo_is1", Installer::Inno, Some(r#""C:\Program Files\Demo\unins000.exe""#));
        let c = run(plan(&inno, true, false));
        assert_eq!(c.program, r"C:\Program Files\Demo\unins000.exe");
        assert_eq!(c.args, "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART");

        let nsis = app("Demo", Installer::Unknown, Some(r"C:\Program Files\Demo\uninst.exe /keep"));
        assert_eq!(run(plan(&nsis, true, true)).args, "/keep /S");
        assert!(run(plan(&nsis, true, true)).quiet);
    }

    #[test]
    fn unknown_installers_are_never_given_guessed_switches() {
        let other = app("Demo", Installer::Unknown, Some(r"C:\Program Files\Demo\remove.exe --uninstall"));
        let c = run(plan(&other, true, false));
        assert_eq!(c.args, "--uninstall");
        assert!(!c.quiet);
    }

    #[test]
    fn registered_quiet_command_wins_when_quiet_is_wanted() {
        let mut a = app("Demo", Installer::Unknown, Some(r"C:\Demo\remove.exe"));
        a.quiet_uninstall_string = Some(r#""C:\Demo\remove.exe" --silent"#.into());
        assert_eq!(run(plan(&a, true, false)).args, "--silent");
        assert_eq!(run(plan(&a, false, false)).args, "");
    }

    #[test]
    fn blocked_cases() {
        let mut a = app("Demo", Installer::Unknown, None);
        assert!(matches!(plan(&a, true, false), Plan::Blocked(_)));
        a.uninstall_string = Some(r"C:\Demo\remove.exe".into());
        a.no_remove = true;
        assert!(matches!(plan(&a, true, false), Plan::Blocked(_)));

        let mut store = app("Pkg_1.0_x64__abc", Installer::Msix, None);
        store.source = Source::Store;
        assert_eq!(
            plan(&store, true, false),
            Plan::RemovePackage {
                full_name: "Pkg_1.0_x64__abc".into()
            }
        );
        store.hidden = true;
        assert!(matches!(plan(&store, true, false), Plan::Blocked(_)));
    }

    #[test]
    fn broken_entries_only_remove_the_entry() {
        let mut a = app("Gone", Installer::Unknown, Some(r"C:\Gone\uninst.exe"));
        a.broken = true;
        assert_eq!(plan(&a, true, false), Plan::EntryOnly);
        a.no_remove = true;
        assert!(matches!(plan(&a, true, false), Plan::Blocked(_)), "a not-removable flag still wins");
    }

    #[test]
    fn another_accounts_program_and_the_store_itself_are_left_alone() {
        let mut a = app("Demo", Installer::Unknown, Some(r"C:\Users\other\Demo\remove.exe"));
        a.source = Source::User {
            sid: "S-1-5-21-2".into(),
            name: "other".into(),
            current: false,
        };
        assert!(matches!(plan(&a, true, false), Plan::Blocked(_)));
        let mut store = app("Microsoft.WindowsStore_22_x64__8wekyb3d8bbwe", Installer::Msix, None);
        store.source = Source::Store;
        assert!(matches!(plan(&store, true, false), Plan::Blocked(_)));
    }

    #[test]
    fn user_installs_do_not_ask_for_admin() {
        let mut a = app("Demo", Installer::Unknown, Some(r"C:\Users\me\AppData\Local\Demo\remove.exe"));
        a.source = Source::User {
            sid: "S-1-5-21-1".into(),
            name: "me".into(),
            current: true,
        };
        assert!(!run(plan(&a, false, false)).needs_admin);
    }

    #[test]
    fn edge_gets_its_recipe_instead_of_a_plain_command() {
        let setup = r#""C:\Program Files (x86)\Microsoft\Edge\Application\159.0\Installer\setup.exe""#;
        let mut edge = app(
            "Microsoft Edge",
            Installer::Unknown,
            Some(&format!("{setup} --uninstall --msedge --system-level")),
        );
        edge.source = Source::Machine32;
        assert_eq!(plan(&edge, true, false), Plan::Recipe(Recipe::Edge));
        edge.no_remove = true;
        assert_eq!(plan(&edge, true, false), Plan::Recipe(Recipe::Edge));
    }

    #[test]
    fn nsis_marker() {
        assert!(is_nsis(b"....<assemblyIdentity name=\"Nullsoft.NSIS.exehead\"...."));
        assert!(!is_nsis(b"MZ just another program"));
    }
}
