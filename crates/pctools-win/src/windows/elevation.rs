//! Am I elevated, and if not, start an elevated copy of myself.

use std::ffi::c_void;
use std::mem::size_of;

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

/// True when this process has an elevated (administrator) token.
pub fn is_elevated() -> bool {
    // SAFETY: plain Win32 calls with stack-owned out-parameters; the token
    // handle is closed on every path that opened it.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Starts this executable again through the UAC prompt. The caller exits
/// afterwards. Fails if the person declines the prompt.
pub fn relaunch_as_admin(args: &str) -> Result<()> {
    let exe = std::env::current_exe().context("could not find this program's path")?;
    let exe = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(args);
    // SAFETY: every string argument outlives the call.
    let instance = unsafe { ShellExecuteW(None, w!("runas"), &exe, &params, PCWSTR::null(), SW_SHOWNORMAL) };
    // ShellExecute reports success as a value greater than 32.
    if instance.0 as isize <= 32 {
        bail!("Windows did not start the elevated copy (the prompt may have been declined)");
    }
    Ok(())
}
