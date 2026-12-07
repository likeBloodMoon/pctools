//! Win32 pieces the cleanup actions need: running processes, pausing a
//! service, the Recycle Bin, free space, restarting Explorer.

use std::collections::HashSet;
use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE, SC_MANAGER_CONNECT,
    SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOP_PENDING,
    SERVICE_STOPPED, StartServiceW,
};
use windows::Win32::UI::Shell::{
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW,
};
use windows::core::{HSTRING, PCWSTR};

/// Lower-case executable names of everything running, e.g. "chrome.exe".
pub fn running_processes() -> HashSet<String> {
    let mut names = HashSet::new();
    // SAFETY: the snapshot handle is closed below; the entry is a plain
    // struct whose size field is set before the first call.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return names;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                names.insert(String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase());
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    names
}

struct Handle(SC_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenSCManagerW/OpenServiceW.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn open_service(name: &str, access: u32) -> Result<(Handle, Handle), String> {
    // SAFETY: the returned handles are wrapped so they are always closed.
    unsafe {
        let manager =
            Handle(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(|e| format!("service manager: {e}"))?);
        let service = Handle(OpenServiceW(manager.0, &HSTRING::from(name), access).map_err(|e| format!("{name}: {e}"))?);
        Ok((manager, service))
    }
}

fn state(service: &Handle) -> Option<u32> {
    let mut status = SERVICE_STATUS::default();
    // SAFETY: out-parameter owned by this frame.
    unsafe { QueryServiceStatus(service.0, &mut status) }.ok()?;
    Some(status.dwCurrentState.0)
}

/// A service stopped for the length of a cleanup. Started again on drop,
/// including when the cleanup panics.
pub struct PausedService {
    name: String,
}

impl Drop for PausedService {
    fn drop(&mut self) {
        let Ok((_m, service)) = open_service(&self.name, SERVICE_START | SERVICE_QUERY_STATUS) else {
            return;
        };
        // A service still stopping refuses to start; wait it out first.
        let deadline = Instant::now() + Duration::from_secs(60);
        while state(&service) == Some(SERVICE_STOP_PENDING.0) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(250));
        }
        for _ in 0..3 {
            // SAFETY: valid handle; no arguments.
            if unsafe { StartServiceW(service.0, None) }.is_ok() || state(&service) == Some(SERVICE_RUNNING.0) {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

/// Stops `name` and waits up to 30 s for it. `Ok(None)` if it was not
/// running (or does not exist), so there is nothing to restart.
pub fn pause_service(name: &str) -> Result<Option<PausedService>, String> {
    let Ok((_manager, service)) = open_service(name, SERVICE_STOP | SERVICE_QUERY_STATUS) else {
        return Ok(None);
    };
    if state(&service) != Some(SERVICE_RUNNING.0) {
        return Ok(None);
    }
    let mut status = SERVICE_STATUS::default();
    // SAFETY: valid handle, out-parameter owned by this frame.
    unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) }.map_err(|e| format!("could not stop {name}: {e}"))?;
    let paused = PausedService { name: name.to_string() };
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if state(&service) == Some(SERVICE_STOPPED.0) {
            return Ok(Some(paused));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    // Dropping `paused` starts it again.
    Err(format!("{name} did not stop within 30 seconds"))
}

/// (bytes, items) in the Recycle Bin across all drives.
pub fn recycle_bin_size() -> Result<(u64, u64), String> {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: struct sized and owned by this frame; null root means all drives.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.map_err(|e| e.to_string())?;
    Ok((info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64))
}

pub fn empty_recycle_bin() -> Result<(), String> {
    // SAFETY: no window, all drives, no UI.
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) }
        .map_err(|e| e.to_string())
}

/// Free bytes on the volume holding `path`.
pub fn free_space(path: &str) -> Option<u64> {
    let mut free = 0u64;
    // SAFETY: out-parameter owned by this frame.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(path), None, None, Some(&mut free)) }.ok()?;
    Some(free)
}

/// Explorer stopped so its cache files can be deleted. Started again on drop.
pub struct StoppedExplorer;

impl Drop for StoppedExplorer {
    fn drop(&mut self) {
        let _ = std::process::Command::new(crate::process::windows_tool("explorer.exe")).spawn();
    }
}

/// Stops Explorer. Refuses when elevated: an Explorer started from an
/// elevated process would run elevated, which is not something to leave a
/// desktop in.
pub fn stop_explorer(elevated: bool) -> Option<StoppedExplorer> {
    if elevated || !running_processes().contains("explorer.exe") {
        return None;
    }
    let ok = crate::process::run_hidden("taskkill.exe", &["/F", "/IM", "explorer.exe"], Duration::from_secs(15))
        .map(|o| o.code == Some(0))
        .unwrap_or(false);
    if !ok {
        return None;
    }
    std::thread::sleep(Duration::from_millis(800));
    Some(StoppedExplorer)
}
