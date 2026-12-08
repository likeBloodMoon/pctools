//! Speed test with a bufferbloat grade.
//!
//! Downloads and uploads run through `curl.exe`, which ships with Windows 10
//! 1803 and later, against Cloudflare's speed-test endpoints (the ones behind
//! speed.cloudflare.com): `GET /__down?bytes=N` and `POST /__up`. Several
//! streams run at once so one TCP connection's ramp-up does not cap the
//! result. While each direction runs, the target is pinged to measure how
//! much latency the load adds: that difference is "bufferbloat", and it is
//! what makes calls and games stutter while someone else is downloading.
//!
//! The grading scale is the one Waveform's bufferbloat test popularised.

use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::NetProbe;
use super::stats::median;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum BloatGrade {
    APlus,
    A,
    B,
    C,
    D,
    F,
}

impl BloatGrade {
    /// From the latency added under load, in milliseconds.
    pub fn from_added_ms(ms: f64) -> Self {
        match ms {
            m if m < 5.0 => BloatGrade::APlus,
            m if m < 30.0 => BloatGrade::A,
            m if m < 60.0 => BloatGrade::B,
            m if m < 200.0 => BloatGrade::C,
            m if m < 400.0 => BloatGrade::D,
            _ => BloatGrade::F,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BloatGrade::APlus => "A+",
            BloatGrade::A => "A",
            BloatGrade::B => "B",
            BloatGrade::C => "C",
            BloatGrade::D => "D",
            BloatGrade::F => "F",
        }
    }

    pub fn advice(self) -> &'static str {
        match self {
            BloatGrade::APlus | BloatGrade::A => "Latency barely moves under load. Calls and games stay smooth while others download.",
            BloatGrade::B => "A little lag under load. Most people will not notice.",
            BloatGrade::C | BloatGrade::D => {
                "Latency climbs a lot when the line is busy, so calls and games stutter during downloads. \
                 If your router has SQM, Smart Queue or \"QoS\" with fq_codel or CAKE, turn it on and set it to about 90% of these speeds."
            }
            BloatGrade::F => {
                "Latency explodes under load: expect dropouts in calls and games whenever the line is busy. \
                 Turn on SQM or Smart Queue on the router (fq_codel or CAKE), or ask your provider about a better modem."
            }
        }
    }
}

/// Megabits per second from bytes over seconds.
pub fn mbps(bytes: u64, secs: f64) -> f64 {
    if secs <= 0.0 {
        0.0
    } else {
        bytes as f64 * 8.0 / secs / 1_000_000.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Phase {
    Idle,
    Download,
    Upload,
    Done,
}

#[derive(Debug, Clone)]
pub struct SpeedTargets {
    /// Hosts that serve `/__down` and `/__up`; streams spread across them.
    pub hosts: Vec<String>,
    pub scheme: String,
    pub latency_target: Ipv4Addr,
    pub streams: usize,
    /// Each direction runs at most this long.
    pub phase_secs: f64,
    /// Bytes asked for per download request; a stream asks again when done.
    pub request_bytes: u64,
    pub curl: PathBuf,
}

impl Default for SpeedTargets {
    fn default() -> Self {
        Self {
            hosts: (0..4).map(|i| format!("t{i}.speed.cloudflare.com")).collect(),
            scheme: "https".into(),
            latency_target: Ipv4Addr::new(1, 1, 1, 1),
            streams: 4,
            phase_secs: 8.0,
            // Cloudflare refuses 100 MB and more with 403 Forbidden.
            request_bytes: 50_000_000,
            curl: default_curl(),
        }
    }
}

/// System32's curl.exe on Windows, so a stray curl earlier on PATH is not used.
pub fn default_curl() -> PathBuf {
    if cfg!(windows)
        && let Some(root) = std::env::var_os("SystemRoot")
    {
        let p = PathBuf::from(root).join("System32").join("curl.exe");
        if p.exists() {
            return p;
        }
    }
    PathBuf::from("curl")
}

/// Live state for the UI's graphs. Every field can be read while the test runs.
#[derive(Debug, Default)]
pub struct SpeedProgress {
    pub cancel: AtomicBool,
    phase: Mutex<Option<Phase>>,
    bytes: AtomicU64,
    /// (seconds since test start, Mbit/s over the last half second, phase)
    pub throughput: Mutex<Vec<(f64, f64, Phase)>>,
    /// (seconds since test start, ms, phase); `None` when a ping was lost.
    pub latency: Mutex<Vec<(f64, Option<f64>, Phase)>>,
}

impl SpeedProgress {
    pub fn phase(&self) -> Phase {
        self.phase.lock().map(|p| p.unwrap_or(Phase::Idle)).unwrap_or(Phase::Idle)
    }

    pub fn set_phase(&self, p: Phase) {
        if let Ok(mut g) = self.phase.lock() {
            *g = Some(p);
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SpeedResult {
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub idle_ms: Option<f64>,
    pub download_loaded_ms: Option<f64>,
    pub upload_loaded_ms: Option<f64>,
    /// Worst of the two directions.
    pub added_ms: Option<f64>,
    pub grade: Option<BloatGrade>,
    pub bytes_used: u64,
    pub notes: Vec<String>,
    pub cancelled: bool,
}

struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn curl_command(targets: &SpeedTargets, args: &[&str]) -> Command {
    let mut cmd = Command::new(&targets.curl);
    cmd.args([
        "--silent",
        "--show-error",
        "--fail",
        "--noproxy",
        "localhost,127.0.0.1",
        "--connect-timeout",
        "5",
    ]);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Is curl there at all? Windows 10 before 1803 has none.
pub fn curl_available(targets: &SpeedTargets) -> bool {
    curl_command(targets, &["--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Pings the latency target until `stop`, recording into `progress.latency`.
fn ping_loop(
    probe: &dyn NetProbe,
    target: Ipv4Addr,
    test_start: Instant,
    phase: Phase,
    stop: &AtomicBool,
    progress: &SpeedProgress,
) -> Vec<f64> {
    let mut got = Vec::new();
    while !stop.load(Ordering::Relaxed) && !progress.cancelled() {
        let sent = Instant::now();
        let r = probe.ping(target, Duration::from_millis(1000));
        if let Ok(mut l) = progress.latency.lock() {
            l.push((test_start.elapsed().as_secs_f64(), r, phase));
        }
        if let Some(ms) = r {
            got.push(ms);
        }
        std::thread::sleep(Duration::from_millis(250).saturating_sub(sent.elapsed()));
    }
    got
}

/// Samples the shared byte counter twice a second until `stop`. Times are
/// stored from the start of the whole test, like the pings, so both share
/// one time axis.
fn sampler(phase: Phase, start: Instant, test_start: Instant, stop: &AtomicBool, progress: &SpeedProgress) {
    let offset = start.saturating_duration_since(test_start).as_secs_f64();
    let mut last = (0.0f64, progress.bytes.load(Ordering::Relaxed));
    while !stop.load(Ordering::Relaxed) && !progress.cancelled() {
        std::thread::sleep(Duration::from_millis(100));
        let t = start.elapsed().as_secs_f64();
        if t - last.0 >= 0.5 {
            let b = progress.bytes.load(Ordering::Relaxed);
            if let Ok(mut s) = progress.throughput.lock() {
                s.push((offset + t, mbps(b - last.1, t - last.0), phase));
            }
            last = (t, b);
        }
    }
}

/// Bytes counted from the end of ramp-up (a quarter of the time, at most
/// two seconds) to the end, over that span. Falls back to the whole run.
fn steady_mbps(marks: &[(f64, u64)]) -> f64 {
    let Some(&(end_t, end_b)) = marks.last() else { return 0.0 };
    let skip = (end_t * 0.25).min(2.0);
    match marks.iter().find(|(t, _)| *t >= skip) {
        Some(&(t0, b0)) if end_t - t0 >= 1.0 => mbps(end_b - b0, end_t - t0),
        _ => mbps(end_b, end_t),
    }
}

struct PhaseOutcome {
    mbps: f64,
    loaded: Vec<f64>,
    bytes: u64,
    error: Option<String>,
}

fn run_phase(probe: &dyn NetProbe, targets: &SpeedTargets, phase: Phase, test_start: Instant, progress: &SpeedProgress) -> PhaseOutcome {
    progress.set_phase(phase);
    progress.bytes.store(0, Ordering::Relaxed);
    let start = Instant::now();
    let deadline = start + Duration::from_secs_f64(targets.phase_secs);
    let stop = AtomicBool::new(false);
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let marks: Mutex<Vec<(f64, u64)>> = Mutex::new(Vec::new());

    let loaded = std::thread::scope(|s| {
        let pinger = s.spawn(|| ping_loop(probe, targets.latency_target, test_start, phase, &stop, progress));
        let sample = s.spawn(|| sampler(phase, start, test_start, &stop, progress));
        let marker = s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
                if let Ok(mut m) = marks.lock() {
                    m.push((start.elapsed().as_secs_f64(), progress.bytes.load(Ordering::Relaxed)));
                }
            }
        });
        let workers: Vec<_> = (0..targets.streams.max(1))
            .map(|i| {
                let host = targets.hosts[i % targets.hosts.len().max(1)].clone();
                let errors = &errors;
                s.spawn(move || {
                    let mut failures = 0;
                    while Instant::now() < deadline && !progress.cancelled() && failures < 3 {
                        let left = deadline.saturating_duration_since(Instant::now()).as_secs_f64().max(1.0);
                        let result = match phase {
                            Phase::Upload => upload_once(targets, &host, deadline, left, progress),
                            _ => download_once(targets, &host, deadline, left, progress),
                        };
                        if let Err(e) = result {
                            failures += 1;
                            if let Ok(mut errs) = errors.lock() {
                                errs.push(e);
                            }
                            std::thread::sleep(Duration::from_millis(200));
                        }
                    }
                })
            })
            .collect();
        for w in workers {
            let _ = w.join();
        }
        stop.store(true, Ordering::Relaxed);
        let _ = sample.join();
        let _ = marker.join();
        pinger.join().unwrap_or_default()
    });

    let mut marks = marks.into_inner().unwrap_or_default();
    let bytes = progress.bytes.load(Ordering::Relaxed);
    marks.push((start.elapsed().as_secs_f64(), bytes));
    let errors = errors.into_inner().unwrap_or_default();
    PhaseOutcome {
        mbps: steady_mbps(&marks),
        loaded,
        bytes,
        error: if bytes == 0 {
            Some(format!("failed: {}", errors.first().map_or("no data transferred", String::as_str)))
        } else {
            errors.first().map(|first| {
                format!(
                    "{} failed ({first}); the result may be low",
                    crate::format::count(errors.len() as u64, "request")
                )
            })
        },
    }
}

fn download_once(targets: &SpeedTargets, host: &str, deadline: Instant, left: f64, progress: &SpeedProgress) -> Result<(), String> {
    let url = format!("{}://{host}/__down?bytes={}", targets.scheme, targets.request_bytes);
    let max = format!("{:.0}", left.ceil() + 1.0);
    let child = curl_command(targets, &["--max-time", &max, "--output", "-", &url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start curl: {e}"))?;
    let mut child = KillOnDrop(child);
    let mut out = child.0.stdout.take().ok_or("no stdout")?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0u64;
    loop {
        if Instant::now() >= deadline || progress.cancelled() {
            return Ok(()); // KillOnDrop ends the transfer
        }
        match out.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                got += n as u64;
                progress.bytes.fetch_add(n as u64, Ordering::Relaxed);
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let status = child.0.wait().map_err(|e| e.to_string())?;
    if got == 0 || !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.0.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        if got == 0 {
            return Err(if err.trim().is_empty() {
                format!("curl exited with {status}")
            } else {
                err.trim().to_string()
            });
        }
    }
    Ok(())
}

fn upload_once(targets: &SpeedTargets, host: &str, deadline: Instant, left: f64, progress: &SpeedProgress) -> Result<(), String> {
    let url = format!("{}://{host}/__up", targets.scheme);
    let max = format!("{:.0}", left.ceil() + 1.0);
    // Each request carries a fixed size, a whole number of chunks, as a plain
    // Content-Length body: some servers refuse chunked uploads. Smaller than
    // a download request so a stalled connection is replaced, not waited on.
    let chunk = vec![0u8; 64 * 1024];
    let budget = (targets.request_bytes / 4 / chunk.len() as u64).max(1) * chunk.len() as u64;
    let length = format!("Content-Length: {budget}");
    let child = curl_command(
        targets,
        // `-T -` streams stdin as it is written (`--data-binary @-` would read
        // it all into memory first); the empty Expect header skips curl's
        // one-second wait for "100 Continue".
        &[
            "--max-time",
            &max,
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "-X",
            "POST",
            "-H",
            "Expect:",
            "-H",
            "Transfer-Encoding:",
            "-H",
            &length,
            "-H",
            "Content-Type: application/octet-stream",
            "-T",
            "-",
            &url,
        ],
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .spawn()
    .map_err(|e| format!("could not start curl: {e}"))?;
    let mut child = KillOnDrop(child);
    let mut input = child.0.stdin.take().ok_or("no stdin")?;
    let mut sent = 0u64;
    while sent < budget && Instant::now() < deadline && !progress.cancelled() {
        match input.write_all(&chunk) {
            Ok(()) => {
                sent += chunk.len() as u64;
                progress.bytes.fetch_add(chunk.len() as u64, Ordering::Relaxed);
            }
            Err(e) if sent == 0 => return Err(e.to_string()),
            Err(_) => break,
        }
    }
    drop(input);
    if Instant::now() >= deadline || progress.cancelled() {
        return Ok(());
    }
    let status = child.0.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.0.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        return Err(if err.trim().is_empty() {
            format!("curl exited with {status}")
        } else {
            err.trim().to_string()
        });
    }
    Ok(())
}

/// Idle latency, download, then upload. Blocks for about
/// `2 × phase_secs + 2` seconds; watch `progress` from another thread.
pub fn run(probe: &dyn NetProbe, targets: &SpeedTargets, progress: &SpeedProgress) -> SpeedResult {
    let test_start = Instant::now();
    progress.set_phase(Phase::Idle);
    let mut notes = Vec::new();

    let mut idle = Vec::new();
    for _ in 0..8 {
        if progress.cancelled() {
            break;
        }
        let sent = Instant::now();
        let r = probe.ping(targets.latency_target, Duration::from_millis(1000));
        if let Ok(mut l) = progress.latency.lock() {
            l.push((test_start.elapsed().as_secs_f64(), r, Phase::Idle));
        }
        idle.extend(r);
        std::thread::sleep(Duration::from_millis(150).saturating_sub(sent.elapsed()));
    }
    let idle_ms = median(idle);
    if idle_ms.is_none() {
        notes.push(format!(
            "{} does not answer pings here, so bufferbloat could not be graded.",
            targets.latency_target
        ));
    }

    let down = run_phase(probe, targets, Phase::Download, test_start, progress);
    let up = if progress.cancelled() {
        PhaseOutcome {
            mbps: 0.0,
            loaded: vec![],
            bytes: 0,
            error: None,
        }
    } else {
        run_phase(probe, targets, Phase::Upload, test_start, progress)
    };
    progress.set_phase(Phase::Done);

    for (what, o) in [("Download", &down), ("Upload", &up)] {
        if let Some(e) = &o.error {
            notes.push(format!("{what} {e}"));
        }
    }

    let download_loaded_ms = median(down.loaded);
    let upload_loaded_ms = median(up.loaded);
    let added_ms = idle_ms.and_then(|i| {
        [download_loaded_ms, upload_loaded_ms]
            .into_iter()
            .flatten()
            .map(|l| (l - i).max(0.0))
            .max_by(f64::total_cmp)
    });

    SpeedResult {
        download_mbps: down.mbps,
        upload_mbps: up.mbps,
        idle_ms,
        download_loaded_ms,
        upload_loaded_ms,
        added_ms,
        grade: added_ms.map(BloatGrade::from_added_ms),
        bytes_used: down.bytes + up.bytes,
        notes,
        cancelled: progress.cancelled(),
    }
}

/// What a test at this speed will use, for the warning before it starts.
pub fn estimate_bytes(expected_mbps: f64, targets: &SpeedTargets) -> u64 {
    (expected_mbps * 1_000_000.0 / 8.0 * targets.phase_secs * 2.0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades_follow_the_scale() {
        assert_eq!(BloatGrade::from_added_ms(2.0), BloatGrade::APlus);
        assert_eq!(BloatGrade::from_added_ms(5.0), BloatGrade::A);
        assert_eq!(BloatGrade::from_added_ms(45.0), BloatGrade::B);
        assert_eq!(BloatGrade::from_added_ms(150.0), BloatGrade::C);
        assert_eq!(BloatGrade::from_added_ms(399.0), BloatGrade::D);
        assert_eq!(BloatGrade::from_added_ms(900.0), BloatGrade::F);
        assert_eq!(BloatGrade::APlus.label(), "A+");
    }

    #[test]
    fn throughput_maths() {
        assert_eq!(mbps(125_000_000, 1.0), 1000.0);
        assert_eq!(mbps(10, 0.0), 0.0);
        // Slow first second, then a steady 100 Mbit/s: the ramp-up is skipped.
        let mut marks = vec![(0.5, 100_000), (1.0, 500_000)];
        for i in 1..=8 {
            marks.push((1.0 + i as f64, 500_000 + i * 12_500_000));
        }
        let m = steady_mbps(&marks);
        assert!((m - 100.0).abs() < 1.0, "{m}");
        assert_eq!(steady_mbps(&[]), 0.0);
        assert_eq!(steady_mbps(&[(0.5, 625_000)]), 10.0);
    }

    #[test]
    fn estimate_is_both_directions() {
        let t = SpeedTargets {
            phase_secs: 8.0,
            ..Default::default()
        };
        assert_eq!(estimate_bytes(100.0, &t), 200_000_000);
    }
}
