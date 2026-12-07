//! End-to-end: run the real binary and check its output and exit codes.

use std::path::PathBuf;
use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_pctools-cli"))
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pctools-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("big")).unwrap();
    std::fs::write(dir.join("big/file.bin"), vec![0u8; 3 * 1024 * 1024]).unwrap();
    std::fs::write(dir.join("small.txt"), b"hello").unwrap();
    dir
}

#[test]
fn version_and_help() {
    let out = cli().arg("--version").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains(env!("CARGO_PKG_VERSION")));
    let out = cli().arg("--help").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("storage"));
}

#[test]
fn storage_scan_as_json() {
    let dir = temp_dir("json");
    let out = cli()
        .args(["storage", "--json", "--min-size-mb", "1", "--path"])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        matches!(out.status.code(), Some(0 | 1)),
        "exit {:?}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON on stdout");
    let usage = &json["usage"];
    assert_eq!(usage["total_files"], 2);
    assert_eq!(usage["total_bytes"], 3 * 1024 * 1024 + 5);
    assert_eq!(usage["largest_files"].as_array().unwrap().len(), 1);
    assert!(usage["largest_folders"][0]["path"].as_str().unwrap().ends_with("big"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn quiet_prints_nothing() {
    let dir = temp_dir("quiet");
    let out = cli().args(["storage", "--quiet", "--path"]).arg(&dir).output().unwrap();
    assert!(out.stdout.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_missing_folder_fails_with_exit_2() {
    let out = cli().args(["storage", "--path", "definitely-not-a-folder-xyz"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot scan"));
}

#[test]
fn unknown_profiles_and_diagnose_fail_with_exit_2() {
    let out = cli().args(["--profile", "Quick"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let out = cli().arg("--diagnose").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[cfg(windows)]
#[test]
fn health_report_on_windows() {
    let started = std::time::Instant::now();
    let out = cli().args(["health", "--json"]).output().unwrap();
    println!("pctools-cli health took {:?}", started.elapsed());
    assert!(matches!(out.status.code(), Some(0 | 1)), "{}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let score = json["score"].as_u64().unwrap();
    assert!(score <= 100);
    assert!(json["system"]["operating_system"].as_str().unwrap().contains("Windows"));

    // The same profile through the old-style flag.
    let out = cli().args(["--profile", "health", "--quiet"]).output().unwrap();
    assert!(matches!(out.status.code(), Some(0 | 1)));
    assert!(out.stdout.is_empty());

    for sub in ["security", "system", "startup"] {
        let out = cli().args([sub, "--json"]).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{sub}: {}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap_or_else(|e| panic!("{sub} JSON: {e}"));
    }
}

#[cfg(not(windows))]
#[test]
fn health_elsewhere_fails_clearly() {
    let out = cli().arg("health").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("only available on Windows"));
}
