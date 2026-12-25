//! Running Windows' own tools (DISM, ipconfig, takeown, icacls) without a
//! console window flashing up, with a timeout, and with exit codes kept.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ProcessOutput {
    /// `None` if it was killed for running past the timeout.
    pub code: Option<i32>,
    /// Standard output, with anything written to standard error mixed in
    /// where it arrived, so error messages are not lost.
    pub stdout: String,
    pub timed_out: bool,
}

/// Raises the calling thread a step above normal priority. The window's
/// thread calls this, so a disk scan or health check using every core
/// can't make clicks and animations wait for a turn on the CPU. The window
/// sleeps between frames, so it takes nothing from other programs.
pub fn favour_this_thread() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        // SAFETY: changes only the calling thread's own priority.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    }
}

/// `%SystemRoot%\System32\name`, or `%SystemRoot%\name` (explorer.exe).
/// A bare name would be looked up in the exe's own folder first, so a
/// `dism.exe` dropped next to a downloaded pctools.exe would run instead.
pub fn windows_tool(name: &str) -> PathBuf {
    if let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from) {
        for p in [root.join("System32").join(name), root.join(name)] {
            if p.is_file() {
                return p;
            }
        }
    }
    PathBuf::from(name)
}

/// How Explorer has to be given a link. Without the quotes it takes a `=` or
/// a comma for the end of the address and opens Documents instead. None for
/// a link that could end the quotes itself.
fn link_argument(link: &str) -> Option<String> {
    (!link.contains('"')).then(|| format!("\"{link}\""))
}

/// Opens a web page, a Settings page or a Store page. Explorer opens it, so
/// the browser doesn't get PC Tools' administrator rights.
pub fn open_link(link: &str) {
    let Some(argument) = link_argument(link) else { return };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new(windows_tool("explorer.exe")).raw_arg(argument).spawn();
    }
    #[cfg(not(windows))]
    let _ = argument;
}

/// Runs a Windows tool with no window and no input, waiting at most `timeout`.
pub fn run_hidden(program: &str, args: &[&str], timeout: Duration) -> Result<ProcessOutput, String> {
    run_streaming(program, args, timeout, &mut |_| {}, &|| false)
}

/// Console text as Windows tools write it: UTF-8 (or ASCII) from most, but
/// UTF-16 from SFC and a few others when their output is redirected.
pub fn decode(bytes: &[u8]) -> String {
    let odd_zeros = bytes.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
    if bytes.len() >= 4 && odd_zeros * 3 > bytes.len() / 2 {
        let wide: Vec<u16> = bytes
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        String::from_utf16_lossy(&wide).replace('\u{feff}', "")
    } else {
        String::from_utf8_lossy(bytes).replace('\0', "")
    }
}

/// Like [`run_hidden`], but hands the output so far to `on_output` as it
/// arrives (for progress bars) and stops the tool when `cancelled` says so.
pub fn run_streaming(
    program: &str,
    args: &[&str],
    timeout: Duration,
    on_output: &mut dyn FnMut(&str),
    cancelled: &dyn Fn() -> bool,
) -> Result<ProcessOutput, String> {
    let mut command = Command::new(windows_tool(program));
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| format!("could not start {program}: {e}"))?;

    // Read both pipes on threads so a chatty tool cannot fill one and stall.
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let pipe = |mut from: Box<dyn Read + Send>, tx: std::sync::mpsc::Sender<Vec<u8>>| {
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = from.read(&mut buf) {
                let _ = tx.send(buf[..n].to_vec());
            }
        })
    };
    let readers = [
        child.stdout.take().map(|o| pipe(Box::new(o), tx.clone())),
        child.stderr.take().map(|e| pipe(Box::new(e), tx)),
    ];

    let started = Instant::now();
    let mut bytes = Vec::new();
    let (code, timed_out) = loop {
        let mut fresh = false;
        while let Ok(chunk) = rx.try_recv() {
            bytes.extend_from_slice(&chunk);
            fresh = true;
        }
        if fresh {
            on_output(&decode(&bytes));
        }
        match child.try_wait() {
            Ok(Some(status)) => break (status.code(), false),
            Ok(None) if started.elapsed() > timeout || cancelled() => {
                let _ = child.kill();
                let _ = child.wait();
                break (None, started.elapsed() > timeout);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("{program}: {e}")),
        }
    };
    // Take what is still in the pipe, but don't wait on it for long: a
    // child the tool started (DismHost) can hold the pipe open after a kill.
    let drain_until = Instant::now() + Duration::from_secs(if code.is_some() { 2 } else { 0 });
    while let Ok(chunk) = rx.recv_timeout(drain_until.saturating_duration_since(Instant::now())) {
        bytes.extend_from_slice(&chunk);
    }
    drop(readers);
    let stdout = decode(&bytes);
    on_output(&stdout);
    Ok(ProcessOutput { code, stdout, timed_out })
}

/// The CompanyName in a file's version information.
#[cfg(windows)]
pub fn file_company(path: &std::path::Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows::core::{HSTRING, PCWSTR};
    let wide = HSTRING::from(path.as_os_str());
    // SAFETY: the buffer is sized by the first call and outlives every
    // pointer VerQueryValueW hands back into it.
    unsafe {
        let size = GetFileVersionInfoSizeW(&wide, None);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        GetFileVersionInfoW(&wide, None, size, buf.as_mut_ptr().cast()).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(buf.as_ptr().cast(), &HSTRING::from(r"\VarFileInfo\Translation"), &mut ptr, &mut len).as_bool() || len < 4 {
            return None;
        }
        let pair = std::slice::from_raw_parts(ptr as *const u16, 2);
        let key = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\CompanyName", pair[0], pair[1]));
        if !VerQueryValueW(buf.as_ptr().cast(), &key, &mut ptr, &mut len).as_bool() || len == 0 {
            return None;
        }
        let s = PCWSTR(ptr as *const u16).to_string().ok()?;
        Some(s.trim().to_string())
    }
}

#[cfg(test)]
mod decode_tests {
    use super::{decode, link_argument};

    #[test]
    fn links_are_quoted_for_explorer() {
        let store = "ms-windows-store://search/?query=Microsoft%20Minesweeper";
        assert_eq!(link_argument(store), Some(format!("\"{store}\"")));
        assert_eq!(link_argument("https://x/\" /select,C:\\"), None);
    }

    #[test]
    fn utf16_and_utf8_console_output() {
        let text = "Verification 45% complete.\r\n";
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(&wide), text);
        let mut bom = vec![0xFF, 0xFE];
        bom.extend(&wide);
        assert_eq!(decode(&bom), text);
        assert_eq!(decode(text.as_bytes()), text);
        assert_eq!(decode("Größe 5%".as_bytes()), "Größe 5%");
        assert_eq!(decode(b""), "");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn captures_output_and_exit_code() {
        let out = run_hidden("sh", &["-c", "echo hello; exit 3"], Duration::from_secs(5)).unwrap();
        assert_eq!(out.code, Some(3));
        assert_eq!(out.stdout.trim(), "hello");
        assert!(!out.timed_out);
    }

    #[test]
    fn kills_on_timeout() {
        let started = Instant::now();
        let out = run_hidden("sleep", &["10"], Duration::from_millis(300)).unwrap();
        assert!(out.timed_out && out.code.is_none());
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn streams_and_cancels() {
        let mut seen = String::new();
        let started = Instant::now();
        let stop = || started.elapsed() > Duration::from_millis(600);
        let out = run_streaming(
            "sh",
            &["-c", "echo one; sleep 0.2; echo two; sleep 5"],
            Duration::from_secs(10),
            &mut |t| seen = t.into(),
            &stop,
        )
        .unwrap();
        assert!(seen.contains("one") && seen.contains("two"), "{seen:?}");
        assert!(out.code.is_none() && !out.timed_out, "stopped, not timed out");
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_missing_program_is_an_error() {
        assert!(run_hidden("definitely-not-a-program-xyz", &[], Duration::from_secs(1)).is_err());
    }
}
