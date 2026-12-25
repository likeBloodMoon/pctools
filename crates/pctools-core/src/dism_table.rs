//! The tables DISM prints with `/English /Format:Table`: a name and a state
//! per line, for optional features and Features on Demand.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub state: String,
}

pub fn parse(output: &str) -> Vec<Row> {
    output
        .lines()
        // The heading's own row comes before the dashed line under it.
        .skip_while(|l| !l.trim_start().starts_with("---"))
        .filter_map(|l| l.split_once('|'))
        .map(|(name, state)| Row {
            name: name.trim().into(),
            state: state.trim().into(),
        })
        .filter(|r| !r.name.is_empty() && !r.name.starts_with('-') && !r.state.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_real_table() {
        let text = "\r\nDeployment Image Servicing and Management tool\r\nVersion: 10.0.26100.5074\r\n\r\nImage Version: 10.0.26100.34034\r\n\r\nFeatures listing for package : Microsoft-Windows-Foundation-Package~31bf3856ad364e35~amd64~~10.0.26100.1\r\n\r\n\r\n------------------------------------------- | --------\r\nFeature Name                                | State\r\n------------------------------------------- | --------\r\nNetFx3                                      | Disabled with Payload Removed\r\nDirectPlay                                  | Disabled\r\n\r\nThe operation completed successfully.\r\n";
        let rows = parse(text);
        assert!(
            rows.iter()
                .any(|r| r.name == "NetFx3" && r.state == "Disabled with Payload Removed")
        );
        assert!(rows.iter().any(|r| r.name == "DirectPlay" && r.state == "Disabled"));
        assert!(parse("Error: 740\r\n\r\nElevated permissions are required to run DISM.").is_empty());
    }
}
