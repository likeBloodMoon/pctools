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
    pub stdout: String,
    pub timed_out: bool,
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

/// Runs a Windows tool with no window and no input, waiting at most `timeout`.
pub fn run_hidden(program: &str, args: &[&str], timeout: Duration) -> Result<ProcessOutput, String> {
    let mut command = Command::new(windows_tool(program));
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| format!("could not start {program}: {e}"))?;

    // Read stdout on a thread so a chatty tool cannot fill the pipe and stall.
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(out) = stdout.as_mut() {
            let _ = out.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    });

    let started = Instant::now();
    let (code, timed_out) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (status.code(), false),
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                break (None, true);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("{program}: {e}")),
        }
    };
    let stdout = reader.join().unwrap_or_default();
    Ok(ProcessOutput { code, stdout, timed_out })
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
    fn a_missing_program_is_an_error() {
        assert!(run_hidden("definitely-not-a-program-xyz", &[], Duration::from_secs(1)).is_err());
    }
}
