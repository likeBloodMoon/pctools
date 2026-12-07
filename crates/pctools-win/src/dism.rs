//! Reading DISM's output and exit codes. Pure, so tested everywhere.
//! PC Tools always runs DISM with `/English`, so the field names are fixed
//! whatever the Windows display language.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComponentStoreAnalysis {
    /// (label, value) pairs as DISM prints them, e.g. ("Actual Size of
    /// Component Store", "8.21 GB").
    pub fields: Vec<(String, String)>,
    pub cleanup_recommended: Option<bool>,
    pub reclaimable_packages: Option<u32>,
}

pub fn parse_analysis(output: &str) -> ComponentStoreAnalysis {
    let mut analysis = ComponentStoreAnalysis::default();
    for line in output.lines() {
        let Some((label, value)) = line.split_once(" : ") else { continue };
        let (label, value) = (label.trim(), value.trim());
        if label.is_empty() || value.is_empty() {
            continue;
        }
        if label.eq_ignore_ascii_case("Component Store Cleanup Recommended") {
            analysis.cleanup_recommended = Some(value.eq_ignore_ascii_case("Yes"));
        }
        if label.eq_ignore_ascii_case("Number of Reclaimable Packages") {
            analysis.reclaimable_packages = value.parse().ok();
        }
        analysis.fields.push((label.to_string(), value.to_string()));
    }
    analysis
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DismOutcome {
    Success,
    RestartRequired,
    Failed,
}

/// DISM's exit code, interpreted. A failed run must never look like a
/// successful one.
pub fn outcome(code: Option<i32>) -> (DismOutcome, String) {
    match code {
        Some(0) => (DismOutcome::Success, "DISM finished.".into()),
        Some(3010) => (
            DismOutcome::RestartRequired,
            "DISM finished; a restart is needed to complete it.".into(),
        ),
        Some(740) => (DismOutcome::Failed, "DISM needs administrator rights.".into()),
        Some(87) => (DismOutcome::Failed, "DISM rejected the command (error 87).".into()),
        Some(1726) | Some(1910) => (
            DismOutcome::Failed,
            "DISM lost contact with the servicing stack; restart Windows and try again.".into(),
        ),
        Some(c) if c as u32 == 0x800f_0806 => (
            DismOutcome::Failed,
            "Another servicing operation is pending; restart Windows first.".into(),
        ),
        Some(c) if c as u32 == 0x8007_0005 => (DismOutcome::Failed, "Access denied; run as administrator.".into()),
        Some(c) => (DismOutcome::Failed, format!("DISM failed with code {c} (0x{:08X}).", c as u32)),
        None => (DismOutcome::Failed, "DISM did not finish in time and was stopped.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
Deployment Image Servicing and Management tool
Version: 10.0.26100.1

Image Version: 10.0.26100.2454

[===========================100.0%==========================]

Component Store (WinSxS) information:

Windows Explorer Reported Size of Component Store : 9.52 GB

Actual Size of Component Store : 9.21 GB

    Shared with Windows : 5.83 GB
    Backups and Disabled Features : 3.01 GB
    Cache and Temporary Data :  366.55 MB

Date of Last Cleanup : 2026-11-02 03:12:44

Number of Reclaimable Packages : 3
Component Store Cleanup Recommended : Yes

The operation completed successfully.
";

    #[test]
    fn parses_the_analysis() {
        let a = parse_analysis(SAMPLE);
        assert_eq!(a.cleanup_recommended, Some(true));
        assert_eq!(a.reclaimable_packages, Some(3));
        assert!(a.fields.contains(&("Backups and Disabled Features".into(), "3.01 GB".into())));
        assert!(a.fields.contains(&("Cache and Temporary Data".into(), "366.55 MB".into())));
        assert!(
            !a.fields.iter().any(|(l, _)| l.starts_with("Version")),
            "only ' : ' separated lines"
        );
    }

    #[test]
    fn parses_a_not_recommended_analysis() {
        let a = parse_analysis("Number of Reclaimable Packages : 0\nComponent Store Cleanup Recommended : No\n");
        assert_eq!((a.cleanup_recommended, a.reclaimable_packages), (Some(false), Some(0)));
        assert_eq!(parse_analysis("garbage"), ComponentStoreAnalysis::default());
    }

    #[test]
    fn exit_codes() {
        assert_eq!(outcome(Some(0)).0, DismOutcome::Success);
        assert_eq!(outcome(Some(3010)).0, DismOutcome::RestartRequired);
        assert_eq!(outcome(Some(740)).0, DismOutcome::Failed);
        assert_eq!(outcome(None).0, DismOutcome::Failed);
        let (o, text) = outcome(Some(0x800f_0806_u32 as i32));
        assert_eq!(o, DismOutcome::Failed);
        assert!(text.contains("pending"));
        assert!(outcome(Some(5)).1.contains("code 5"));
    }
}
