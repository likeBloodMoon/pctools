use super::*;
use crate::action::{ActionResult, Mode, Status};
use crate::health::{Finding, Grade};
use crate::journal::Journal;

fn report(computer: &str, score: u8, findings: &[(Severity, &str)]) -> HealthReport {
    HealthReport {
        tool_version: "1".into(),
        computer_name: computer.into(),
        generated: Local::now(),
        score,
        grade: Grade::from_score(score),
        summary: String::new(),
        findings: findings
            .iter()
            .map(|(severity, m)| Finding {
                severity: *severity,
                area: "Storage".into(),
                message: m.to_string(),
                next_step: "Free some space".into(),
            })
            .collect(),
        system: Some(crate::model::SystemInfo {
            serial_number: "SN-1".into(),
            operating_system: "Windows 11 Home".into(),
            display_version: "25H2".into(),
            ..Default::default()
        }),
        disk_space: vec![
            crate::model::DiskSpace::new("C:", "", "NTFS", 1000, 40),
            crate::model::DiskSpace::new("D:", "", "NTFS", 1000, 900),
        ],
        disk_health: vec![],
        security: None,
        events: None,
        battery: vec![],
        startup: vec![],
        startup_count: 0,
        checks: None,
        unavailable: vec![],
        sections_read: 7,
        sections_total: 7,
        timings: vec![],
        duration_ms: 1,
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pctools-tech-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn collected_reports_compare_worst_first_and_against_the_first_visit() {
    let dir = folder("compare");
    let none = Read::default();
    let full = "C: is almost full: 4.1 GB free";
    collect(&dir, &report("GOOD", 95, &[]), &none, "").unwrap();
    let a = collect(
        &dir,
        &report(
            "SHOP",
            50,
            &[(Severity::Critical, full), (Severity::Warning, "14 startup programs")],
        ),
        &none,
        "",
    )
    .unwrap();
    let b = collect(
        &dir,
        &report("SHOP", 70, &[(Severity::Critical, "C: is almost full: 3.9 GB free")]),
        &none,
        "",
    )
    .unwrap();
    assert_ne!(a.report, b.report, "a second visit in the same minute replaces nothing");
    std::fs::write(dir.join("other.json"), "{\"a\": 1}").unwrap();
    std::fs::write(dir.join("broken.json"), "{").unwrap();

    let c = read_dir(&dir).unwrap();
    assert_eq!(c.pcs.iter().map(|p| p.computer.as_str()).collect::<Vec<_>>(), ["SHOP", "GOOD"]);
    let shop = &c.pcs[0];
    assert_eq!((shop.first().score, shop.latest().score), (50, 70));
    assert_eq!(shop.latest().fullest, Some(("C:".into(), 40, 1000)));
    assert_eq!(shop.latest().windows, "Windows 11 Home 25H2");
    let (gone, new) = shop.changes();
    assert_eq!(gone.iter().map(|f| f.message.as_str()).collect::<Vec<_>>(), ["14 startup programs"]);
    assert!(new.is_empty(), "other free space is the same finding: {new:?}");
    assert_eq!(c.skipped.len(), 2, "{:?}", c.skipped);

    let page = comparison_html(&c);
    assert!(page.contains("was 50") && page.contains("14 startup programs") && page.contains("other.json"));
    let summary = std::fs::read_to_string(&b.summary).unwrap();
    assert!(summary.contains("It was 50 on"), "{summary}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn two_pcs_of_one_name_stay_apart() {
    let dir = folder("names");
    let mut other = report("PC", 60, &[]);
    collect(&dir, &report("PC", 50, &[]), &Read::default(), "").unwrap();
    other.system.as_mut().unwrap().serial_number = "SN-2".into();
    let saved = collect(&dir, &other, &Read::default(), "").unwrap();
    assert_eq!(read_dir(&dir).unwrap().pcs.len(), 2);
    assert!(!std::fs::read_to_string(saved.summary).unwrap().contains("It was"));
    std::fs::remove_dir_all(dir).unwrap();

    assert_ne!(pc_folder("PC", "one"), pc_folder("PC", "two"));
    assert_eq!(pc_folder("PC", "one"), pc_folder("PC", "one"));
    assert!(pc_folder(r"..\x", "one").starts_with("x-"), "never leaves its folder");
    assert!(pc_folder("", "").starts_with("PC-"));
}

#[test]
fn the_owners_page_says_what_was_done_and_hides_what_was_undone() {
    let dir = folder("owner");
    let j = Journal::at(dir.join("journal.jsonl"));
    let ok = |id: &str| ActionResult::simple(id, Mode::Apply, Status::Success, "done");
    j.record(&ok("temp"), "Cleaned temporary files", None);
    j.record(&ok("temp"), "Cleaned temporary files", None);
    let e = j.record(&ok("x"), "Applied: Dark mode", None).unwrap();
    j.record_undo(&e, &ok("x"));
    let mut read = j.read();
    let mut old = read.entries[0].clone();
    (old.seq, old.title) = (99, "Last month's work".into());
    old.time -= chrono::Duration::days(30);
    read.entries.push(old);

    let r = report(
        "<b>PC</b>",
        60,
        &[(Severity::Warning, "C: is <full>"), (Severity::Info, "Only a hint")],
    );
    let h = owner_html(&r, &read, "Bring the <charger>\nnext time", None);
    assert_eq!(h.matches("Cleaned temporary files").count(), 1);
    for absent in [
        "Dark mode",
        "Last month",
        "Only a hint",
        "<b>PC",
        "<charger>",
        "C: is <full>",
        "http",
        "SN-1",
    ] {
        assert!(!h.contains(absent), "{absent}: {h}");
    }
    assert!(h.contains("Bring the &lt;charger&gt;") && h.contains("Free some space"));
    // Not read, so nothing is claimed about it.
    assert!(!h.contains("enough free space"), "C: is at 4%");
    assert!(!h.contains("virus") && !h.contains("crashed") && !h.contains("healthy"));

    let h = owner_html(&report("PC", 95, &[]), &Read::default(), "", None);
    assert!(h.contains("PC Tools changed nothing") && !h.contains("From your technician"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reports_of_other_versions_read_as_far_as_they_go() {
    let bare = r#"{"score": 70, "generated": "2026-12-08T09:30:00+01:00", "computer_name": "OLD"}"#;
    let v = Visit::parse(Path::new("a.json"), bare).unwrap();
    assert_eq!((v.score, v.fullest.is_none(), v.memory_bytes), (70, true, 0));
    let with_bom = format!("\u{feff}{{\"schema\": 9, \"data\": {bare}}}");
    assert_eq!(Visit::parse(Path::new("a.json"), &with_bom).unwrap().computer, "OLD");
    for bad in ["[]", "null", r#"{"score": 300}"#, r#"{"score": 70}"#, r#"{"data": 3}"#] {
        assert!(Visit::parse(Path::new("a.json"), bad).is_err(), "{bad}");
    }
}
