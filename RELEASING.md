# Releasing

1. Update `version` in `Cargo.toml`, and add the version's section to `CHANGELOG.md`. Leave `packaging/scoop/pctools.json` for step 6.
2. Wait for CI to pass on `main`.
3. Tag and push: `git tag v0.7.0 && git push origin v0.7.0`. The Release workflow tests, builds with the pinned toolchain and `--locked`, writes `SHA256SUMS`, attaches a build provenance attestation and publishes the release.
4. Before announcing it, upload both `.exe` files to Microsoft's [Security Intelligence portal](https://www.microsoft.com/wdsi/filesubmission) as a software developer, so Defender learns them.
5. winget: `wingetcreate update likeBloodMoon.PCTools --version 0.7.0 --urls https://github.com/likeBloodMoon/pctools/releases/download/v0.7.0/pctools-0.7.0-x64.zip --submit` (the first time, `wingetcreate new` with the same URL, as a portable package).
6. Scoop: put the new version, its URL and the zip's hash from `SHA256SUMS` into `packaging/scoop/pctools.json`. The website shows this file's version as the one to download, so this step also switches the site over.

## Checking a build

Anyone can rebuild a release and compare: check out the tag, run `.\build\reproducible.ps1` on Windows with the toolchain from `rust-toolchain.toml`, and compare the SHA-256 of `target\release\pctools.exe` and `pctools-cli.exe` with `SHA256SUMS`. The script writes the checkout's folder and the Cargo home into the programs as `.` and `/cargo`, so the folder you cloned into doesn't matter. The Reproducible build workflow does this every week from two different folders and fails if the results differ. Once releases are code signed, the signature changes the file, so the release also lists the hashes from before signing.

Each release also carries `pctools-sbom.spdx.json`, the software bill of materials: every crate in `Cargo.lock` with its version and licence, with an attestation tying it to the two programs (`gh attestation verify pctools.exe --repo likeBloodMoon/pctools --predicate-type https://spdx.dev/Document/v2.3`). `Cargo.lock` locks the crates for every platform, so the list also names a few that only build elsewhere.
