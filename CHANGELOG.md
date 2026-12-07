# Changelog

## 0.2.0

Cleanup, with a preview of exactly what goes.

- Maintenance page with 16 cleanup actions in three groups (everyday, deeper, by name only), the Quick and Storage profiles, and a Preview button. "Clean now" is offered only for a preview of exactly what is ticked. By-name-only actions also need an "I understand this cannot be undone" tick.
- New compared with the PowerShell version: graphics shader caches (DirectX, NVIDIA, AMD, Intel), app caches (Discord, Slack, Teams classic, VS Code, Steam), developer caches (npm, Yarn, pip, NuGet, Go, Cargo, Gradle), old Windows logs and CHKDSK fragments, live kernel reports, the component store through DISM with its own analysis as the preview, and Windows upgrade leftovers. Browser caches now cover every profile, Opera and Opera GX.
- Temp files from the last 24 hours are kept, so a running installer is not broken.
- One engine for every location: protected folders and roots are refused, links and junctions are never followed, files in use are counted and left, and the same folder reached by two names (8.3 short paths) is counted once.
- Paused services restart even if a cleanup fails. Ownership of Windows.old is taken with the Administrators SID, so it works on any display language.
- `pctools-cli clean`, `clean --list`, `--preview`, and `--profile Quick|Storage`.
- The dashboard shows what the last cleanup freed and links to Maintenance; the health report refreshes after a cleanup.

## 0.1.0

The first release of the Rust rewrite. Read-only.

- Dashboard with a health score out of 100, a grade, and findings sorted worst first. Penalties match pc-powershelltools v0.5.2.
- Storage page: free space per drive with a pressure grade, and a multi-threaded scan for the largest folders and files that can be stopped at any time.
- Health page: system info, disk health and wear, battery wear, crashes and disk errors from the System log, and startup programs.
- Security check for Defender, other antivirus, firewall profiles (group policy included), BitLocker, UAC, SmartScreen and a pending restart. Defender being off no longer counts against the score when another antivirus is registered.
- `pctools-cli` with `health`, `storage`, `security`, `system` and `startup`, `--json`, `--quiet`, `--profile Health`, and the old exit codes.
- Local log at `%LOCALAPPDATA%\PCTools\logs`, rotated at 2 MB.
- Not yet ported: boot performance timing and the scheduled-task startup source.
