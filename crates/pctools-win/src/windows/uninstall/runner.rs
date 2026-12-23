//! Runs one planned removal and reports how it ended. Every step goes to the
//! activity log, so the window can show what is happening in the background.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Management::Deployment::PackageManager;
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use pctools_core::steps::Steps;
use pctools_core::uninstall::plan::{Command, Plan, is_nsis};
use pctools_core::uninstall::{Installer, Program, split_command};

use super::{edge, registry};
use crate::uninstall::Outcome;

/// After the uninstaller and everything it started have exited, how long the
/// entry gets to disappear before the app counts as still installed.
const GRACE: Duration = Duration::from_secs(3);

/// True when the app's uninstaller file is an NSIS one. Reads the first megabyte.
pub fn uses_nsis(app: &Program) -> bool {
    use std::io::Read;
    if app.installer != Installer::Unknown {
        return false;
    }
    let Some((program, _)) = app.uninstall_string.as_deref().and_then(split_command) else {
        return false;
    };
    let mut start = Vec::new();
    let read = std::fs::File::open(program).and_then(|f| f.take(1 << 20).read_to_end(&mut start));
    read.is_ok() && is_nsis(&start)
}

/// Blocks until the removal is over. `stop_waiting` lets the caller give up on
/// an uninstaller that never finishes; it does not kill anything.
pub fn run(app: &Program, plan: &Plan, is_admin: bool, stop_waiting: &AtomicBool, steps: &Steps) -> Outcome {
    match plan {
        Plan::Blocked(reason) => Outcome::Failed(reason.to_string()),
        Plan::RemovePackage { full_name } => remove_package(full_name, steps),
        Plan::EntryOnly => {
            steps.line("Nothing to run: the program is already gone, or was picked by its folder");
            Outcome::Removed
        }
        Plan::Recipe(_) if !is_admin => Outcome::Failed("This one needs PC Tools restarted as administrator.".into()),
        Plan::Recipe(_) => match edge::force_uninstall(steps) {
            Ok(session) => Outcome::Quarantined(session),
            Err(reason) => Outcome::Failed(reason),
        },
        Plan::Run(command) => run_command(app, command, stop_waiting, steps),
    }
}

fn run_command(app: &Program, command: &Command, stop_waiting: &AtomicBool, steps: &Steps) -> Outcome {
    let how = match (command.quiet, command.needs_admin) {
        (true, true) => "quietly, as administrator",
        (true, false) => "quietly",
        (false, true) => "with its own window, as administrator",
        (false, false) => "with its own window",
    };
    steps.line(&format!("Running the app's uninstaller {how}"));
    steps.line(&format!("Command: {} {}", command.program, command.args));
    let code = match execute(command, stop_waiting, steps) {
        Ok(code) => code,
        Err(outcome) => return outcome,
    };
    if matches!(app.installer, Installer::Msi(_)) {
        let meaning = match code {
            0 => "success",
            1605 => "not installed (already gone)",
            1614 => "already uninstalled",
            1641 => "success, restart started",
            3010 => "success, restart needed",
            1602 => "cancelled by the user",
            1603 => "fatal error",
            1618 => "another installation is running",
            _ => "error",
        };
        steps.line(&format!("Windows Installer returned {code} ({meaning})"));
        return match code {
            0 | 1605 | 1614 => Outcome::Removed,
            1641 | 3010 => Outcome::RebootNeeded,
            1602 => Outcome::Cancelled,
            1618 => Outcome::Failed("Another installation is running. Try again when it has finished.".into()),
            other => Outcome::Failed(format!("Windows Installer reported error {other}")),
        };
    }
    // Other installers: trust the registry, not the exit code. By now the
    // uninstaller and every process it started have exited.
    steps.line(&format!(
        "Uninstaller exited with code {code}; checking whether the app is still registered"
    ));
    let deadline = Instant::now() + GRACE;
    while registry::exists(app) {
        if Instant::now() > deadline {
            steps.line(&format!(
                "The app's entry is still registered {} s after its uninstaller closed",
                GRACE.as_secs()
            ));
            return Outcome::StillInstalled;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    steps.line("The app's entry is gone from the registry");
    Outcome::Removed
}

/// Starts the program the way Explorer would (so a UAC prompt can appear) and
/// waits for it and for every process it starts. Returns its exit code.
///
/// Many uninstallers copy themselves to a temp folder, start the copy and exit
/// at once, so waiting for the first process alone would end far too early.
fn execute(command: &Command, stop_waiting: &AtomicBool, steps: &Steps) -> Result<u32, Outcome> {
    let (file, args) = (HSTRING::from(full_path(&command.program)), HSTRING::from(&command.args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: if command.needs_admin { w!("runas") } else { w!("open") },
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if command.needs_admin {
        steps.line("Asking Windows for administrator rights");
    }
    let started = Instant::now();
    unsafe {
        if let Err(error) = ShellExecuteExW(&mut info) {
            return Err(if error.code() == ERROR_CANCELLED.to_hresult() {
                steps.line("Administrator rights were not given");
                Outcome::Cancelled
            } else {
                steps.line(&format!("Could not start it: {}", error.message()));
                Outcome::Failed(format!("Could not start the uninstaller: {}", error.message()))
            });
        }
        let process = info.hProcess;
        if process.is_invalid() {
            steps.line("Started, but Windows gave no handle to wait on");
            return Ok(0);
        }
        let first = GetProcessId(process);
        steps.line(&format!("Started process {first}"));

        let mut family = vec![first];
        let mut code = None;
        loop {
            if code.is_none() && WaitForSingleObject(process, 0) != WAIT_TIMEOUT {
                let mut exit = 0u32;
                let _ = GetExitCodeProcess(process, &mut exit);
                steps.line(&format!("Process {first} exited with code {exit}"));

                code = Some(exit);
            }
            let running = running_family(&mut family, steps);
            if code.is_some() && !running {
                break;
            }
            if stop_waiting.load(Ordering::Relaxed) {
                steps.line("Stopped waiting at the user's request; nothing was closed");
                let _ = CloseHandle(process);
                return Err(Outcome::StillInstalled);
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        let _ = CloseHandle(process);
        if family.len() > 1 {
            steps.line(&format!(
                "All {} processes it started have exited after {:.1} s",
                family.len(),
                started.elapsed().as_secs_f32()
            ));
        }
        Ok(code.unwrap_or(0))
    }
}

/// Every running process as (id, parent id, file name).
pub fn processes() -> Vec<(u32, u32, String)> {
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let length = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            found.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

/// Adds newly started children of `family` to it, logs them, and says whether
/// any descendant (not the first process) is still running.
fn running_family(family: &mut Vec<u32>, steps: &Steps) -> bool {
    let all = processes();
    let pairs: Vec<(u32, u32)> = all.iter().map(|(id, parent, _)| (*id, *parent)).collect();
    let known = family.len();
    let running = pctools_core::uninstall::family::descendants(family, &pairs);
    for id in family[known..].iter() {
        let (parent, name) = all
            .iter()
            .find(|(pid, _, _)| pid == id)
            .map(|(_, parent, name)| (*parent, name.as_str()))
            .unwrap_or((0, "?"));
        steps.line(&format!("It started {name} (process {id}, from {parent})"));
    }
    running
}

/// The full path of a running process's program, when this process may ask.
pub fn process_path(id: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length);
        let _ = CloseHandle(handle);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }
}

/// Ends one process. Used only by recipes, for the app's own processes.
pub fn end_process(id: u32) -> bool {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, id) else {
            return false;
        };
        let ended = TerminateProcess(handle, 1).is_ok();
        let _ = CloseHandle(handle);
        ended
    }
}

/// A bare name ("msiexec.exe") is taken from System32, never from the folder
/// PC Tools happens to run in.
fn full_path(program: &str) -> String {
    if program.contains('\\') {
        return program.to_string();
    }
    crate::process::windows_tool(program).to_string_lossy().into_owned()
}

fn remove_package(full_name: &str, steps: &Steps) -> Outcome {
    steps.line(&format!("Asking Windows to remove the Store package {full_name}"));
    let removal = PackageManager::new()
        .and_then(|manager| manager.RemovePackageAsync(&HSTRING::from(full_name)))
        .and_then(|operation| operation.join());
    match removal {
        Ok(_) => Outcome::Removed,
        Err(error) => Outcome::Failed(format!("Windows could not remove the package: {}", error.message())),
    }
}
