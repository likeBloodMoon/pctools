//! Authenticode signatures through WinVerifyTrust, offline: no revocation
//! lookups, so a check never waits on the network.

use std::path::{Path, PathBuf};

use pctools_core::autostart::Signature;
use windows::Win32::Foundation::{HANDLE, HWND, TRUST_E_NOSIGNATURE, TRUST_E_PROVIDER_UNKNOWN, TRUST_E_SUBJECT_FORM_UNKNOWN};
use windows::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE,
    WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain,
    WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::core::HSTRING;

/// `%windir%\x` and friends with their variables filled in; `\SystemRoot\`
/// and a bare `system32\` as services write them; a bare program name found
/// in System32 or the Windows folder, as Windows would find it.
pub fn resolve(program: &str) -> PathBuf {
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut p = String::new();
    let mut rest = program.trim().trim_matches('"');
    // %NAME% → its value; unknown ones stay as written.
    while let Some(start) = rest.find('%') {
        p.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(v) => p.push_str(&v),
                    Err(_) => {
                        p.push('%');
                        p.push_str(name);
                        p.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                p.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    p.push_str(rest);
    let lower = p.to_ascii_lowercase();
    if let Some(tail) = lower.strip_prefix(r"\systemroot\") {
        return Path::new(&windir).join(&p[p.len() - tail.len()..]);
    }
    if lower.starts_with(r"system32\") {
        return Path::new(&windir).join(&p);
    }
    if lower.starts_with(r"\??\") {
        return PathBuf::from(&p[4..]);
    }
    if !p.contains(['\\', '/']) {
        for dir in [Path::new(&windir).join("System32"), PathBuf::from(&windir)] {
            let mut candidate = dir.join(&p);
            if candidate.extension().is_none() {
                candidate.set_extension("exe");
            }
            if candidate.exists() {
                return candidate;
            }
        }
    }
    PathBuf::from(p)
}

/// The signature of the program a command names.
pub fn check(program: &str) -> Signature {
    let path = resolve(program);
    if !path.is_file() {
        return Signature::Missing;
    }
    let windir = std::env::var("SystemRoot")
        .unwrap_or_else(|_| r"C:\Windows".into())
        .to_ascii_lowercase();
    if path.to_string_lossy().to_ascii_lowercase().starts_with(&format!("{windir}\\")) {
        return Signature::WindowsFile;
    }
    verify(&path)
}

/// WinVerifyTrust on one file, with the signer's name when it holds.
pub fn verify(path: &Path) -> Signature {
    let wide = HSTRING::from(path.as_os_str());
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: windows::core::PCWSTR(wide.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `data` and `file` outlive both calls, and the state opened by
    // the verify call is closed by the second one on every path.
    unsafe {
        let status = WinVerifyTrust(HWND(-1isize as _), &mut action, (&mut data as *mut WINTRUST_DATA).cast());
        let result = if status == 0 {
            Signature::Signed(signer(data.hWVTStateData).unwrap_or_default())
        } else if [TRUST_E_NOSIGNATURE.0, TRUST_E_SUBJECT_FORM_UNKNOWN.0, TRUST_E_PROVIDER_UNKNOWN.0].contains(&status) {
            Signature::Unsigned
        } else {
            Signature::Invalid(status as u32)
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND(-1isize as _), &mut action, (&mut data as *mut WINTRUST_DATA).cast());
        result
    }
}

/// The name on the signing certificate, from a verify call's open state.
///
/// # Safety
/// `state` must be the state of a successful WinVerifyTrust call that has
/// not been closed yet.
unsafe fn signer(state: HANDLE) -> Option<String> {
    // SAFETY: the pointers come from WinTrust for the open state and are
    // only read while it is open; each is checked for null.
    unsafe {
        let data = WTHelperProvDataFromStateData(state);
        if data.is_null() {
            return None;
        }
        let sgnr = WTHelperGetProvSignerFromChain(data, 0, false, 0);
        if sgnr.is_null() || (*sgnr).csCertChain == 0 || (*sgnr).pasCertChain.is_null() {
            return None;
        }
        let cert = (*(*sgnr).pasCertChain).pCert;
        if cert.is_null() {
            return None;
        }
        let mut buf = [0u16; 256];
        let n = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf));
        let name = String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]);
        (!name.is_empty()).then_some(name)
    }
}

/// The autostart audit: a fresh snapshot, the newest saved one to compare
/// with, and each program's signature checked in parallel.
pub fn audit() -> pctools_core::autostart::Audit {
    use pctools_core::snapshot;
    let now = super::snapshot::take();
    let previous = snapshot::list(&snapshot::default_dir()).last().and_then(|p| snapshot::load(p).ok());
    // Signatures are the slow part; check each program once, eight at a time.
    let programs: std::collections::BTreeSet<String> = pctools_core::autostart::candidates(&now)
        .iter()
        .filter_map(|(_, _, c)| pctools_core::autostart::program_of(c))
        .collect();
    let programs: Vec<String> = programs.into_iter().collect();
    let checked: std::collections::HashMap<String, Signature> = std::thread::scope(|s| {
        programs
            .chunks(programs.len().div_ceil(8).max(1))
            .map(|chunk| s.spawn(move || chunk.iter().map(|p| (p.clone(), check(p))).collect::<Vec<_>>()))
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    pctools_core::autostart::audit(&now, previous.as_ref(), |p| {
        checked.get(p).cloned().unwrap_or(Signature::NotChecked)
    })
}
