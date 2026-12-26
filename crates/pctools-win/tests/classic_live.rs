//! Older parts of Windows against a real one. Reads always; changes only
//! with PCTOOLS_DESTRUCTIVE_TESTS=1, which CI sets on its throwaway runner.

#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::time::Instant;

use pctools_core::action::{Mode, Status};
use pctools_core::classic::{Entry, How, State, find};
use pctools_core::exe::Kind;
use pctools_core::log::Logger;
use pctools_core::steps::Steps;
use pctools_win::classic::{change, list};
use pctools_win::{is_elevated, program};

/// The record of what was brought back is one file, so tests that change
/// something take turns.
fn my_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

fn destructive() -> bool {
    std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() == Ok("1")
}

fn entry(id: &str) -> Entry {
    list(is_elevated()).into_iter().find(|e| e.id == id).unwrap()
}

fn go(id: &str, back: bool, source: Option<&Path>, mode: Mode) -> pctools_core::action::ActionResult {
    let r = change(
        find(id).unwrap(),
        back,
        source,
        mode,
        is_elevated(),
        &Steps::new(),
        &Logger::at(None),
    );
    println!("{id} back={back} {mode:?}: {:?} {}", r.status, r.detail);
    r
}

#[test]
fn every_item_has_an_answer() {
    for admin in [false, is_elevated()] {
        let t = Instant::now();
        let all = list(admin);
        println!("as administrator: {admin}, {:.1} s", t.elapsed().as_secs_f32());
        for e in &all {
            println!("  {:<16} {:?} open={:?}", e.id, e.state, e.open);
            assert!(!matches!(e.state, State::Unknown(_)), "{}: {:?}", e.id, e.state);
        }
        let photo = all.iter().find(|e| e.id == "photo-viewer").unwrap();
        assert!(matches!(photo.state, State::Here | State::Off), "Windows still has it");
    }
}

/// DirectPlay is off by default everywhere, and has a parent to put back.
#[test]
fn a_component_comes_back_and_goes_again() {
    let _turn = my_turn();
    if !destructive() || !is_elevated() {
        return;
    }
    let features = || {
        ["DirectPlay", "LegacyComponents"].map(|name| {
            let name = format!("/FeatureName:{name}");
            let args = ["/English", "/Online", "/Get-FeatureInfo", &name];
            let out = pctools_win::process::run_hidden("dism.exe", &args, std::time::Duration::from_secs(120)).unwrap();
            out.stdout.lines().find(|l| l.starts_with("State")).unwrap().to_string()
        })
    };
    let before = features();
    assert_eq!(entry("directplay").state, State::Off);
    let p = go("directplay", true, None, Mode::Preview);
    assert_eq!((p.status, p.changes.len()), (Status::Success, 2));
    assert_eq!(features(), before, "a preview changes nothing");

    assert_eq!(go("directplay", true, None, Mode::Apply).status, Status::Success);
    let e = entry("directplay");
    assert!(e.state == State::Here && e.can_undo);
    assert_eq!(go("directplay", true, None, Mode::Apply).status, Status::Skipped, "twice");
    assert_eq!(go("directplay", false, None, Mode::Apply).status, Status::Success);
    assert_eq!(features(), before, "its parent went back too");
    assert_eq!(go("directplay", false, None, Mode::Apply).status, Status::Skipped);
}

/// A started program that is closed again also when a check fails: one left
/// open would keep the test run waiting for its output.
struct Running(std::process::Child);

impl Running {
    fn start(exe: &Path) -> Self {
        use std::process::{Command, Stdio};
        let child = Command::new(exe)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        Self(child.unwrap())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Windows Server still has the old Paint and Calculator, so it stands in
/// for an older Windows: they must start from the folder they are copied to.
#[test]
fn a_program_copied_from_an_older_windows_starts() {
    let _turn = my_turn();
    if !destructive() {
        return;
    }
    let system = PathBuf::from(std::env::var("SystemRoot").unwrap());
    for id in ["paint", "calculator", "wordpad"] {
        let How::Copy(what) = find(id).unwrap().how else { panic!() };
        if pctools_core::classic::find_in(what, system.parent().unwrap()).is_none() {
            println!("{id}: this Windows doesn't have it, so there is nothing to copy");
            let r = go(id, true, Some(&std::env::temp_dir()), Mode::Apply);
            assert_eq!(r.status, Status::Failed, "an empty folder is said to be one");
            continue;
        }
        assert_eq!(go(id, true, Some(&system), Mode::Apply).status, Status::Success);
        let e = entry(id);
        let exe = e.open.expect("it can be opened");
        assert!(exe.to_string_lossy().contains("PC Tools Classic"), "{exe:?}");
        let mut child = Running::start(&exe);
        std::thread::sleep(std::time::Duration::from_secs(4));
        let ended = child.0.try_wait().unwrap();
        println!("{id}: {exe:?} after 4 s: {ended:?}");
        assert!(ended.is_none(), "{id} closed by itself");
        let r = go(id, false, None, Mode::Apply);
        assert_eq!(r.status, Status::Failed, "it is open, so nothing is deleted");
        assert!(exe.is_file());
        drop(child);
        assert_eq!(go(id, false, None, Mode::Apply).status, Status::Success);
        assert!(!exe.parent().unwrap().exists());
        let link = PathBuf::from(std::env::var("APPDATA").unwrap()).join(r"Microsoft\Windows\Start Menu\Programs");
        assert!(!link.join(format!("{}.lnk", find(id).unwrap().title)).exists());
    }
}

/// On Windows 11 the classic Notepad starts off the Open with list.
#[test]
fn hidden_parts_are_shown_and_hidden_again() {
    let _turn = my_turn();
    if !destructive() || !is_elevated() {
        return;
    }
    for id in ["photo-viewer", "notepad", "context-menu"] {
        if entry(id).state != State::Off {
            println!("{id}: already on");
            continue;
        }
        assert_eq!(go(id, true, None, Mode::Apply).status, Status::Success);
        let e = entry(id);
        assert!(e.state == State::Here && e.can_undo);
        assert_eq!(go(id, false, None, Mode::Apply).status, Status::Success);
        assert_eq!(entry(id).state, State::Off);
    }
}

#[test]
fn programs_of_windows_itself_lack_nothing() {
    let root = std::env::var("SystemRoot").unwrap();
    for (file, wide) in [
        (r"System32\notepad.exe", true),
        (r"SysWOW64\cmd.exe", false),
        (r"System32\mmc.exe", true),
    ] {
        let r = program::read(&format!("\"{root}\\{file}\"")).unwrap();
        println!("{file}: {:?} {} files, missing {:?}", r.needs.kind, r.needs.dlls.len(), r.missing);
        assert!(!r.needs.dlls.is_empty());
        assert_eq!(r.missing, Vec::<String>::new(), "{file}");
        assert_eq!(r.needs.kind == Kind::X86, !wide);
        assert!(r.net35.is_some() && r.directplay.is_some());
    }
    assert!(program::read(&root).unwrap_err().contains("folder"));
}

/// Explorer opens Documents for a link it can't read, so this opens a real
/// one with a `=` in it and looks for the Settings app.
#[test]
fn a_link_opens_its_page_and_not_documents() {
    if !destructive() {
        return;
    }
    let How::Tweak { settings, .. } = find("photo-viewer").unwrap().how else {
        panic!()
    };
    assert!(settings.contains('='), "{settings}");
    let run = |tool: &str, args: &[&str]| pctools_win::process::run_hidden(tool, args, std::time::Duration::from_secs(30)).unwrap();
    run("taskkill.exe", &["/F", "/IM", "SystemSettings.exe"]);
    pctools_win::process::open_link(settings);
    let opened = (0..30).any(|_| {
        std::thread::sleep(std::time::Duration::from_secs(1));
        run("tasklist.exe", &["/FI", "IMAGENAME eq SystemSettings.exe"])
            .stdout
            .contains("SystemSettings.exe")
    });
    run("taskkill.exe", &["/F", "/IM", "SystemSettings.exe"]);
    assert!(opened, "Settings didn't open");
}

/// A download is kept only when it is the file that was meant.
#[test]
fn a_download_with_the_wrong_checksum_is_refused() {
    use pctools_core::classic::Download;
    let dir = std::env::temp_dir().join(format!("pctools-fetch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join("SUMS.txt");
    let mut file = Download {
        url: "https://github.com/likeBloodMoon/pctools/releases/download/v0.12.0/SHA256SUMS",
        file: "SHA256SUMS",
        sha256: "d18930c5cd84c52e75a9a6413d2be364eb810534f9af81f4eb918187b8d11cf2",
        max_bytes: 1 << 20,
    };
    let steps = pctools_core::steps::Steps::new();
    let empty = || std::fs::read_dir(&dir).unwrap().count() == 0;
    pctools_win::classic::fetch(&file, &to, &steps).unwrap();
    assert!(to.is_file());
    std::fs::remove_file(&to).unwrap();

    file.sha256 = "0000000000000000000000000000000000000000000000000000000000000000";
    let why = pctools_win::classic::fetch(&file, &to, &steps).unwrap_err();
    assert!(why.contains("isn't the file") && empty(), "{why}");

    file.url = "https://github.com/likeBloodMoon/pctools/releases/download/v0.12.0/no-such-file";
    let why = pctools_win::classic::fetch(&file, &to, &steps).unwrap_err();
    assert!(why.contains("didn't work") && empty(), "{why}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The whole way: from GitHub to the Start menu, running, and gone again.
#[test]
fn plumedeck_installs_runs_and_goes_again() {
    if !destructive() {
        return;
    }
    let _turn = my_turn();
    let item = find("plumedeck").unwrap();
    let steps = Steps::new();
    let state = || pctools_win::classic::list(false).into_iter().find(|e| e.id == "plumedeck").unwrap();
    assert_eq!(state().state, State::Off);

    let (r, _, _) = pctools_win::classic::bring_back(item, None, Mode::Preview, false, &steps);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert_eq!(state().state, State::Off, "a preview changes nothing");

    let (r, title, undo) = pctools_win::classic::bring_back(item, None, Mode::Apply, false, &steps);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert!(title.starts_with("Installed") && undo.is_some());
    let entry = state();
    assert!(entry.state == State::Here && entry.can_undo);
    let exe = entry.open.unwrap();
    let mut game = std::process::Command::new(&exe).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(game.try_wait().unwrap().is_none(), "it closed by itself");
    let r = pctools_win::classic::take_away(item, Mode::Apply, false, &steps);
    assert_eq!(r.status, Status::Failed, "it is open: {}", r.detail);
    game.kill().unwrap();
    game.wait().unwrap();

    let r = pctools_win::classic::take_away(item, Mode::Apply, false, &steps);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert!(!exe.exists() && state().state == State::Off);
}
