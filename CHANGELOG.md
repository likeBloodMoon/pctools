# Changelog

## 0.1.0 (unreleased)

The first release of the Rust rewrite. Read-only.

- Dashboard with a health score out of 100, a grade, and findings sorted worst first. Penalties match pc-powershelltools v0.5.2.
- Storage page: free space per drive with a pressure grade, and a multi-threaded scan for the largest folders and files that can be stopped at any time.
- Health page: system info, disk health and wear, battery wear, crashes and disk errors from the System log, and startup programs.
- Security check for Defender, other antivirus, firewall profiles (group policy included), BitLocker, UAC, SmartScreen and a pending restart. Defender being off no longer counts against the score when another antivirus is registered.
- `pctools-cli` with `health`, `storage`, `security`, `system` and `startup`, `--json`, `--quiet`, `--profile Health`, and the old exit codes.
- Local log at `%LOCALAPPDATA%\PCTools\logs`, rotated at 2 MB.
- Not yet ported: boot performance timing and the scheduled-task startup source.
