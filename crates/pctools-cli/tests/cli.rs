//! End-to-end: run the real binary and check its output and exit codes.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The CLI with every per-user folder pointed at an empty sandbox, so no
/// test can ever touch the real temp folder, caches or profile of the PC
/// running the tests. Tests that need data put it inside the sandbox.
fn cli() -> Command {
    cli_in(&sandbox("default"))
}

fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pctools-cli-sandbox-{name}-{}", std::process::id()));
    for sub in ["Local/Temp", "Roaming", "Profile"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    dir
}

fn cli_in(sandbox: &std::path::Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_pctools-cli"));
    c.env("LOCALAPPDATA", sandbox.join("Local"))
        .env("APPDATA", sandbox.join("Roaming"))
        .env("USERPROFILE", sandbox.join("Profile"))
        .env("HOME", sandbox.join("Profile"))
        .env("TEMP", sandbox.join("Local/Temp"))
        .env("TMP", sandbox.join("Local/Temp"));
    c
}

/// The `data` of the one JSON document on stdout, after checking its
/// envelope.
fn data(stdout: &[u8]) -> serde_json::Value {
    let mut doc: serde_json::Value =
        serde_json::from_slice(stdout).unwrap_or_else(|e| panic!("one JSON document on stdout ({e}): {}", String::from_utf8_lossy(stdout)));
    assert_eq!(doc["schema"], 1, "{doc}");
    assert_eq!(doc["pctools"], env!("CARGO_PKG_VERSION"));
    assert!(doc["command"].is_string(), "{doc}");
    doc["data"].take()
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
    let json: serde_json::Value = data(&out.stdout);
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
fn duplicates_as_json_and_text() {
    let dir = std::env::temp_dir().join(format!("pctools-cli-dupes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let bytes: Vec<u8> = (0..2 * 1024 * 1024u32).map(|i| (i % 253) as u8).collect();
    let mut other = bytes.clone();
    other[1024 * 1024] ^= 1;
    std::fs::write(dir.join("a.bin"), &bytes).unwrap();
    std::fs::write(dir.join("sub/b.bin"), &bytes).unwrap();
    std::fs::write(dir.join("c.bin"), &bytes).unwrap();
    std::fs::write(dir.join("different.bin"), &other).unwrap();
    std::fs::write(dir.join("small.txt"), b"hello").unwrap();
    std::fs::hard_link(dir.join("a.bin"), dir.join("sub/a-link.bin")).unwrap();

    let out = cli().args(["duplicates", "--json", "--path"]).arg(&dir).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = data(&out.stdout);
    for key in [
        "root",
        "minimum_size",
        "groups",
        "group_count",
        "copies",
        "wasted",
        "estimated",
        "files",
        "skipped",
        "left_out",
        "root_left_out",
        "cancelled",
        "duration_ms",
    ] {
        assert!(json.get(key).is_some(), "{key} missing: {json}");
    }
    for key in ["not_on_this_pc", "special", "unreadable", "changed", "folders", "no_id"] {
        assert_eq!(json["skipped"][key], 0, "{key}");
    }
    assert_eq!(json["minimum_size"], 1024 * 1024);
    assert_eq!((json["group_count"].as_u64(), json["copies"].as_u64()), (Some(1), Some(3)));
    assert_eq!(json["wasted"], 2 * bytes.len());
    assert_eq!(
        (json["estimated"].as_bool(), json["root_left_out"].as_bool()),
        (Some(false), Some(false))
    );
    assert_eq!(json["files"], 5, "every name over 1 MB, the hard link included");
    let group = &json["groups"][0];
    assert_eq!(group["size"], bytes.len());
    assert_eq!(group["wasted"], 2 * bytes.len());
    let files = group["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    let linked = files
        .iter()
        .find(|f| f["names"].as_array().unwrap().len() == 2)
        .expect("hard link listed with its file");
    assert_eq!(linked["links"], 2);
    assert!(
        files
            .iter()
            .all(|f| f["names"][0].is_string() && f["elsewhere"].as_array().is_some_and(Vec::is_empty) && f["on_disk"].as_u64().is_some())
    );

    // --top limits the list, never the totals.
    let out = cli()
        .args(["duplicates", "--json", "--top", "0", "--path"])
        .arg(&dir)
        .output()
        .unwrap();
    let json: serde_json::Value = data(&out.stdout);
    assert_eq!(json["groups"].as_array().unwrap().len(), 0);
    assert_eq!(json["group_count"], 1);
    assert_eq!(json["wasted"], 2 * bytes.len());

    let out = cli().args(["duplicates", "--path"]).arg(&dir).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("4.0 MB could be freed by keeping one of each: 3 files in 1 group."),
        "{text}"
    );
    assert!(text.contains("the same file (a hard link)"), "{text}");

    let out = cli()
        .args(["duplicates", "--min-size-mb", "3", "--path"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("No files of 3.0 MB or larger here."));

    // A folder Windows and programs keep copies in says so instead of
    // claiming it holds nothing.
    let out = cli()
        .env("ProgramData", &dir)
        .args(["duplicates", "--path"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains(&format!(
            "{} is left out because Windows and programs keep copies there on purpose",
            dir.display()
        )),
        "{text}"
    );
    let out = cli()
        .env("ProgramData", &dir)
        .args(["duplicates", "--include-system", "--json", "--path"])
        .arg(&dir)
        .output()
        .unwrap();
    let json: serde_json::Value = data(&out.stdout);
    assert_eq!(json["group_count"], 1, "--include-system looks there");

    let out = cli()
        .args(["duplicates", "--path", "definitely-not-a-folder-xyz"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot search"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unknown_profiles_fail_with_exit_2() {
    let out = cli().args(["--profile", "NoSuchProfile", "--preview"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[cfg(windows)]
#[test]
fn health_report_on_windows() {
    let started = std::time::Instant::now();
    let out = cli().args(["health", "--json"]).output().unwrap();
    println!("pctools-cli health took {:?}", started.elapsed());
    assert!(matches!(out.status.code(), Some(0 | 1)), "{}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = data(&out.stdout);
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
        assert!(!data(&out.stdout).is_null(), "{sub}");
    }
}

#[cfg(windows)]
#[test]
fn windows_and_hardware_checks_on_windows() {
    let started = std::time::Instant::now();
    let out = cli().args(["windows", "--json"]).output().unwrap();
    println!("pctools-cli windows took {:?}", started.elapsed());
    assert!(matches!(out.status.code(), Some(0 | 1)), "{}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = data(&out.stdout);
    println!("{}", serde_json::to_string_pretty(&json).unwrap());
    // These read on every Windows; activation and exclusions may need rights
    // or a licence the runner lacks, so they only have to answer.
    for part in ["support", "secure_boot", "devices", "memory"] {
        assert!(json[part].get("Ok").is_some(), "{part}: {}", json[part]);
    }
    for part in ["activation", "exclusions"] {
        assert!(json[part].get("Ok").is_some() || json[part].get("Err").is_some(), "{part}");
    }
    assert!(json["memory"]["Ok"]["total"].as_u64().unwrap() > 1 << 30);
    // The checks are in the health report too.
    let out = cli().args(["health", "--json"]).output().unwrap();
    let json: serde_json::Value = data(&out.stdout);
    assert!(json["checks"]["support"].is_object());
}

#[cfg(windows)]
#[test]
fn audit_receipts_and_drivers_on_windows() {
    for args in [["autostart", "--json"], ["receipts", "--json"], ["drivers", "--json"]] {
        let out = cli().args(args).output().unwrap();
        assert!(
            matches!(out.status.code(), Some(0 | 1)),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value = data(&out.stdout);
        println!(
            "{args:?}: {}",
            serde_json::to_string(&json).unwrap().chars().take(600).collect::<String>()
        );
    }
    // Restore without --yes only says what it would do.
    let dir = std::env::temp_dir().join(format!("pctools-cli-drivers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("x.inf"), "").unwrap();
    let out = cli().args(["drivers", "restore", &dir.to_string_lossy()]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("Would make a restore point"));
    let _ = std::fs::remove_dir_all(&dir);
    let out = cli().args(["windows", "--json"]).output().unwrap();
    let json: serde_json::Value = data(&out.stdout);
    assert!(json["backup"].get("Ok").is_some(), "{}", json["backup"]);
}

#[cfg(not(windows))]
#[test]
fn health_elsewhere_fails_clearly() {
    let out = cli().arg("health").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("only available on Windows"));
}

/// A sandbox whose LOCALAPPDATA holds an npm cache. Returns the sandbox;
/// the cache is under `Local`.
fn fake_local(name: &str) -> PathBuf {
    let dir = sandbox(name);
    let cache = dir.join("Local").join("npm-cache").join("_cacache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("a"), vec![1u8; 4096]).unwrap();
    std::fs::write(cache.join("b"), vec![1u8; 4096]).unwrap();
    dir
}

#[test]
fn clean_preview_then_apply() {
    let local = fake_local("apply");
    let preview = cli_in(&local)
        .args(["clean", "dev-caches", "--preview", "--json"])
        .output()
        .unwrap();
    assert_eq!(preview.status.code(), Some(0), "{}", String::from_utf8_lossy(&preview.stderr));
    let json: serde_json::Value = data(&preview.stdout);
    assert_eq!(json["mode"], "Preview");
    assert_eq!(json["total_bytes"], 8192);
    assert!(local.join("Local/npm-cache/_cacache/a").exists(), "preview deleted something");

    let run = cli_in(&local).args(["clean", "dev-caches", "--json"]).output().unwrap();
    assert_eq!(run.status.code(), Some(0));
    let json: serde_json::Value = data(&run.stdout);
    assert_eq!(json["total_bytes"], 8192);
    assert!(!local.join("Local/npm-cache/_cacache/a").exists());
    assert!(local.join("Local/npm-cache").exists(), "the cache folder itself stays");

    let again = cli_in(&local).args(["clean", "dev-caches", "--json"]).output().unwrap();
    let json: serde_json::Value = data(&again.stdout);
    assert_eq!(json["results"][0]["status"], "Skipped");

    // The journal has the one real change (not the preview, not the skip),
    // marked permanent.
    let history = cli_in(&local).args(["history", "--json"]).output().unwrap();
    let list: serde_json::Value = data(&history.stdout);
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["action"], "dev-caches");
    assert!(list[0].get("undo").is_none());
    let undo = cli_in(&local).args(["history", "undo", "1"]).output().unwrap();
    assert_eq!(undo.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&undo.stderr).contains("can't be undone"));
    assert_eq!(
        cli_in(&local).args(["history", "undo", "9"]).output().unwrap().status.code(),
        Some(2)
    );
    std::fs::remove_dir_all(local).unwrap();
}

#[test]
fn history_reads_tweaks_as_applied_in_old_journals_too() {
    // Lines as versions before 0.10 wrote them.
    let local = sandbox("old-journal");
    let dir = local.join("Local").join("PCTools");
    std::fs::create_dir_all(&dir).unwrap();
    let line = |seq: u64, title: &str, extra: &str| {
        format!(
            r#"{{"seq":{seq},"time":"2026-12-01T10:00:00+01:00","version":"0.9.0","action":"advertising-id","title":"{title}","detail":"Changed 1 value."{extra}}}"#
        )
    };
    let undo = r#","undo":{"kind":"tweak","id":"advertising-id","on":false}"#;
    std::fs::write(
        dir.join("journal.jsonl"),
        [
            line(1, "Turned on: Turn off the advertising ID", undo),
            line(2, "Turned on: No tailored experiences", undo),
            line(3, "Undid: Turned on: No tailored experiences", r#","undoes":2"#),
        ]
        .join("\n"),
    )
    .unwrap();
    let out = cli_in(&local).arg("history").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Applied: Turn off the advertising ID"), "{text}");
    assert!(!text.contains("Turned on"), "{text}");
    let out = cli_in(&local).args(["history", "undo", "1", "--preview"]).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "Would undo #1 (Applied: Turn off the advertising ID): Undo the change."
    );
    std::fs::remove_dir_all(local).unwrap();
}

#[test]
fn clean_needs_names_and_rejects_unknown_ones() {
    let out = cli().arg("clean").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let out = cli().args(["clean", "tmep"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown action 'tmep'"));
    let out = cli().args(["--profile", "Nope"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Quick"));
}

#[test]
fn clean_list_shows_every_action() {
    let out = cli().args(["clean", "--list", "--json"]).output().unwrap();
    let list: serde_json::Value = data(&out.stdout);
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 16);
    let prefetch = list.iter().find(|a| a["id"] == "prefetch").unwrap();
    assert_eq!(prefetch["by_name_only"], true);
    assert!(prefetch["in_profiles"].as_array().unwrap().is_empty());
}

#[test]
fn profile_preview_runs_every_action_and_deletes_nothing() {
    let local = fake_local("profile");
    let out = cli_in(&local)
        .args(["--profile", "Storage", "--preview", "--json"])
        .output()
        .unwrap();
    let json: serde_json::Value = data(&out.stdout);
    assert_eq!(json["results"].as_array().unwrap().len(), 8);
    assert!(json["results"].as_array().unwrap().iter().all(|r| r["mode"] == "Preview"));
    assert!(local.join("Local/npm-cache/_cacache/a").exists());
    std::fs::remove_dir_all(local).unwrap();
}

#[test]
fn irreversible_actions_need_yes() {
    let out = cli().args(["clean", "prefetch"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("cannot be undone") && err.contains("--yes"), "{err}");
    // A preview needs no confirmation.
    let out = cli().args(["clean", "prefetch", "--preview", "--json"]).output().unwrap();
    assert!(out.status.code().unwrap() <= 2);
    data(&out.stdout);
    let out = cli().args(["net", "set", "network-reset"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("--yes"));
}

#[test]
fn net_set_knows_only_network_settings() {
    let out = cli().args(["net", "set", "temp"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("dns-cloudflare"));
}

#[test]
fn diagnose_always_gives_a_verdict() {
    let out = cli().args(["--diagnose", "--json"]).output().unwrap();
    let json: serde_json::Value = data(&out.stdout);
    assert!(json["verdict"]["title"].as_str().is_some_and(|t| !t.is_empty()));
    assert_eq!(out.status.code(), Some(if json["verdict"]["healthy"] == true { 0 } else { 2 }));
}

#[test]
fn tweaks_and_services_by_id_only() {
    let out = cli().args(["tweaks", "list", "--json"]).output().unwrap();
    let rows: serde_json::Value = data(&out.stdout);
    assert!(rows.as_array().unwrap().len() >= 30);
    assert!(rows.as_array().unwrap().iter().any(|r| r["id"] == "file-extensions"));
    // The text says applied or not, as the window does, not [on]/[off].
    let out = cli().args(["tweaks", "list"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Apply with 'pctools-cli tweaks on <id>'"), "{text}");
    assert!(!text.contains("[on") && !text.contains("[off"), "{text}");

    let out = cli().args(["tweaks", "on", "no-such-tweak"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("tweaks list"));

    // Security services are not on the list, so they cannot even be named.
    let out = cli().args(["services", "disable", "WinDefend"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not on the list"));
    let out = cli().args(["services", "list", "--json"]).output().unwrap();
    assert!(data(&out.stdout).as_array().unwrap().iter().any(|r| r["id"] == "telemetry"));
}

#[test]
fn repair_list_and_preview_change_nothing() {
    let out = cli().args(["repair", "--list", "--json"]).output().unwrap();
    let list: serde_json::Value = data(&out.stdout);
    assert_eq!(list.as_array().unwrap().len(), 11);
    let local = fake_local("repair");
    let out = cli_in(&local)
        .args(["--profile", "Repair", "--preview", "--json"])
        .output()
        .unwrap();
    let json: serde_json::Value = data(&out.stdout);
    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|r| r["mode"] == "Preview"));
    assert!(results[0]["detail"].as_str().unwrap().contains("restore point"));
}

#[test]
fn report_writes_each_format() {
    let dir = sandbox("report");
    for (format, start) in [("html", "<!DOCTYPE html>"), ("json", "{"), ("csv", "Section,Item,Value,Note")] {
        let out = cli().args(["report", dir.to_str().unwrap(), "--format", format]).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
        let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        assert!(path.starts_with(&dir) && path.extension().unwrap() == format, "{}", path.display());
        assert!(std::fs::read_to_string(&path).unwrap().starts_with(start));
    }
    let named = dir.join("mine.csv");
    let out = cli().args(["report", named.to_str().unwrap()]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(std::fs::read_to_string(&named).unwrap().starts_with("Section"));
    let out = cli().args(["report", dir.join("x.pdf").to_str().unwrap()]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn own_profiles_save_run_and_delete() {
    let local = fake_local("own");
    let run = |args: &[&str]| cli_in(&local).args(args).output().unwrap();
    let out = run(&["profiles", "save", "My clean", "temp", "dev-caches"]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    // By-name-only actions never go in a profile, and built-in names are taken.
    assert_eq!(run(&["profiles", "save", "Bad", "temp", "prefetch"]).status.code(), Some(2));
    assert_eq!(run(&["profiles", "save", "quick", "temp"]).status.code(), Some(2));
    assert_eq!(run(&["profiles", "save", "Typo", "tmep"]).status.code(), Some(2));

    let list: serde_json::Value = data(&run(&["profiles", "--json"]).stdout);
    let mine = list.as_array().unwrap().iter().find(|p| p["name"] == "My clean").unwrap();
    assert_eq!(mine["built_in"], false);
    assert_eq!(mine["actions"], serde_json::json!(["temp", "dev-caches"]));

    let out = run(&["--profile", "my clean", "--preview", "--json"]);
    let json: serde_json::Value = data(&out.stdout);
    assert_eq!(json["results"].as_array().unwrap().len(), 2);
    assert!(local.join("Local/npm-cache/_cacache/a").exists(), "a preview deletes nothing");

    assert_eq!(run(&["profiles", "delete", "My clean"]).status.code(), Some(0));
    assert_eq!(run(&["--profile", "My clean", "--preview"]).status.code(), Some(2));
}

#[test]
fn schedule_preview_describes_and_checks() {
    let out = cli()
        .args([
            "schedule",
            "add",
            "Quick",
            "--every",
            "monthly",
            "--day",
            "3",
            "--at",
            "21:15",
            "--preview",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("Run Quick on day 3 of every month at 21:15"));
    for bad in [
        &["Nope"][..],
        &["Quick", "--at", "25:00"],
        &["Quick", "--every", "weekly", "--day", "x"],
    ] {
        let mut args = vec!["schedule", "add"];
        args.extend_from_slice(bad);
        args.push("--preview");
        assert_eq!(cli().args(&args).output().unwrap().status.code(), Some(2), "{bad:?}");
    }
}

#[test]
fn apps_by_listed_id_only() {
    let out = cli().args(["apps", "remove", "notepad", "--preview"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not on the list"));
    let out = cli().args(["apps", "removed"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("has not removed any apps"));
}

#[test]
fn latency_measures_on_windows_only() {
    // Too short or too long is refused before anything runs.
    for n in ["1", "121"] {
        let out = cli().args(["latency", "--seconds", n]).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{n}");
    }
    let out = cli().args(["latency", "--seconds", "3", "--json"]).output().unwrap();
    if cfg!(not(windows)) {
        assert_eq!(out.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&out.stderr).contains("only on Windows"));
        return;
    }
    assert!(matches!(out.status.code(), Some(0 | 1)), "{}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = data(&out.stdout);
    println!("{}", serde_json::to_string_pretty(&json).unwrap());
    assert_eq!(json["planned_secs"], 3);
    assert_eq!(json["stopped"], false);
    assert!(json["measured_ms"].as_u64().unwrap() >= 3000);
    let l = &json["lateness"];
    for key in [
        "wakes",
        "median_us",
        "p99_us",
        "max_us",
        "max_second",
        "over_small_block",
        "over_default_block",
    ] {
        assert!(l[key].is_u64(), "{key}: {l}");
    }
    assert_eq!(l["per_second_us"].as_array().map(Vec::len), Some(3));
    let seconds = json["seconds"].as_array().unwrap();
    assert_eq!(seconds.len(), 3);
    for key in ["drivers", "speed_percent", "mhz", "limit_percent", "page_reads", "processors"] {
        assert!(seconds[0].get(key).is_some(), "{key}: {}", seconds[0]);
    }
    for key in ["plan", "max_state", "min_state", "on_battery", "energy_saver"] {
        assert!(json["power"].get(key).is_some(), "{key}");
    }
    assert!(json["processors"].as_u64().unwrap() >= 1);
    assert!(json["notes"].is_array());
    // And as text, led by the verdict.
    let out = cli().args(["latency", "--seconds", "3"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Wake-ups") && text.contains("Power plan"), "{text}");
}

#[test]
fn check_leads_with_what_it_established() {
    for bad in [&["check", "lag"][..], &["check", "sound", "--seconds", "2"]] {
        let out = cli().args(bad).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad:?}");
    }
    // Stutter measures first; elsewhere it says the measurement couldn't run.
    let out = cli().args(["check", "stutter", "--seconds", "3", "--json"]).output().unwrap();
    assert!(matches!(out.status.code(), Some(0 | 1)), "{}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = data(&out.stdout);
    println!("{}", serde_json::to_string_pretty(&json).unwrap());
    let steps = json.as_array().unwrap();
    assert!(steps[0]["confidence"].is_null() && steps[0]["go"].is_null());
    let detail = steps[0]["detail"].as_str().unwrap();
    if cfg!(windows) {
        assert!(detail.starts_with("Measured for 3 seconds: "), "{detail}");
    } else {
        assert!(
            detail.starts_with("The measurement didn't run. The latency check is only on Windows."),
            "{detail}"
        );
    }
    let out = cli().args(["check", "wifi-drops", "--json"]).output().unwrap();
    if cfg!(not(windows)) {
        assert_eq!(out.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&out.stderr).contains("only on Windows"));
        return;
    }
    assert!(matches!(out.status.code(), Some(0 | 1)), "{}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = data(&out.stdout);
    println!("{}", serde_json::to_string_pretty(&json).unwrap());
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        assert_eq!(json[0]["title"], "This PC has no Wi-Fi adapter");
        assert_eq!(json.as_array().map(Vec::len), Some(1));
    }
    let out = cli().args(["check", "sound", "--seconds", "3"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("[") && text.contains("Measured for 3 seconds"), "{text}");
    // The runner is a virtual machine: a possible cause, leading to the
    // CLI's own measurement command.
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        assert!(text.contains("[info] possible: This is a virtual machine"), "{text}");
        assert!(text.contains("-> pctools-cli latency"), "{text}");
    }
}

/// Schema 1 promises every field in `docs/json/`. A field may be added;
/// one that is removed, renamed or retyped fails here. `PCTOOLS_BLESS=1`
/// rewrites the files after an addition.
#[test]
fn json_keeps_its_shape() {
    let local = fake_local("shape");
    let dir = temp_dir("shape");
    std::fs::write(dir.join("big/copy.bin"), vec![0u8; 3 * 1024 * 1024]).unwrap();
    let run = |args: &[&str]| {
        let out = cli_in(&local).args(args).arg("--json").output().unwrap();
        serde_json::from_slice::<serde_json::Value>(&out.stdout)
            .unwrap_or_else(|e| panic!("{args:?}: {e}: {}", String::from_utf8_lossy(&out.stderr)))
    };
    let path = dir.to_str().unwrap();
    run(&["profiles", "save", "Mine", "temp", "dev-caches"]);
    run(&["clean", "dev-caches"]);
    let docs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/json");
    let mut broken = Vec::new();
    for (file, args) in [
        ("clean", &["clean", "dev-caches", "temp", "--preview"][..]),
        ("clean-list", &["clean", "--list"]),
        ("repair-list", &["repair", "--list"]),
        ("explain", &["explain"]),
        ("storage", &["storage", "--min-size-mb", "1", "--path", path]),
        ("duplicates", &["duplicates", "--min-size-mb", "1", "--path", path]),
        ("profiles", &["profiles"]),
        ("history", &["history"]),
        ("profiles-save", &["profiles", "save", "Mine", "temp"]),
        ("error", &["duplicates", "--path", "definitely-not-a-folder-xyz"]),
    ] {
        if let Err(e) = pctools_core::json::check(&docs.join(format!("{file}.txt")), &run(args)) {
            broken.push(e);
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n\n"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A stick keeps everything: the PC's own data folder is never made.
#[test]
fn a_stick_leaves_nothing_on_the_pc() {
    let dir = std::env::temp_dir().join(format!("pctools-stick-{}", std::process::id()));
    let (stick, profile, temp) = (dir.join("stick"), dir.join("profile"), dir.join("temp"));
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::create_dir_all(&stick).unwrap();
    std::fs::create_dir_all(&profile).unwrap();
    let run = |exe: &Path, args: &[&str]| {
        let out = Command::new(exe)
            .args(args)
            .env("LOCALAPPDATA", &profile)
            .env("COMPUTERNAME", "BENCH-PC")
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        assert_ne!(out.status.code(), Some(2), "{args:?}: {text}");
        text
    };
    let installed = Path::new(env!("CARGO_BIN_EXE_pctools-cli"));
    run(installed, &["technician", "set-up", stick.to_str().unwrap()]);
    // Setting it up is an ordinary run, which logs in the ordinary place.
    std::fs::remove_dir_all(&profile).unwrap();
    std::fs::create_dir_all(&profile).unwrap();

    let exe = stick.join(installed.file_name().unwrap());
    if cfg!(windows) {
        println!("{}", run(&exe, &["technician", "collect", "--note", "Call me"]));
        run(&exe, &["technician", "collect"]);
    }
    run(&exe, &["clean", "temp", "--preview"]);
    run(&exe, &["history"]);
    run(&exe, &["snapshot", "list"]);
    std::fs::create_dir_all(stick.join("PC Tools data/Reports")).unwrap();
    println!("{}", run(&exe, &["technician", "compare"]));

    let names = |d: &Path| -> Vec<String> {
        let list = std::fs::read_dir(d).map(|l| l.flatten().map(|e| e.file_name().to_string_lossy().into_owned()));
        list.map(Iterator::collect).unwrap_or_default()
    };
    assert_eq!(names(&profile), Vec::<String>::new(), "something was written to the PC");
    let data = stick.join("PC Tools data");
    let reports = names(&data.join("Reports"));
    let kept = |end: &str| reports.iter().filter(|n| n.ends_with(end)).count();
    let visits = if cfg!(windows) { 2 } else { 0 };
    assert_eq!((kept(".json"), kept("summary.html")), (visits, visits), "{reports:?}");
    let pcs = names(&data.join("PCs"));
    assert!(pcs.len() == 1 && pcs[0].starts_with("BENCH-PC-"), "{pcs:?}");

    // A schedule would outlive the stick.
    let out = Command::new(&exe)
        .args(["schedule", "add", "Quick", "--every", "daily"])
        .env("LOCALAPPDATA", &profile)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("runs from a stick"), "{out:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The list is the same everywhere; what is on the PC differs.
#[test]
fn classic_lists_and_refuses() {
    let out = cli().args(["classic", "list", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let list = doc["data"].as_array().unwrap();
    let photo = list.iter().find(|e| e["id"] == "photo-viewer").unwrap();
    assert!(photo["state"].is_string(), "{photo}");
    assert!(list.iter().any(|e| e["id"] == "wmic" && e["state"] == "gone"));

    let out = cli().args(["classic", "restore", "chess-titans", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("photo-viewer"),
        "it names the known ids"
    );
    let out = cli().args(["classic", "undo", "directplay", "--json"]).output().unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(doc.to_string().contains("didn't bring back"), "{doc}");
}

#[test]
fn an_old_program_is_read_not_run() {
    // Itself: a program on Windows, and not one anywhere else.
    let me = env!("CARGO_BIN_EXE_pctools-cli");
    let out = cli().args(["check", "old-program", "--program", me, "--json"]).output().unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    if cfg!(windows) {
        assert_eq!(doc["data"][0]["title"], "Nothing stood out", "{doc}");
    } else {
        assert!(doc["error"].as_str().unwrap().contains("isn't a Windows program"), "{doc}");
    }
    let out = cli().args(["check", "old-program"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "it needs the program");
}
