# Releasing

1. Update `version` in `Cargo.toml`, add the version's section to `CHANGELOG.md`, and update `packaging/scoop/pctools.json`.
2. Wait for CI to pass on `main`.
3. Tag and push: `git tag v0.7.0 && git push origin v0.7.0`. The Release workflow tests, builds with the pinned toolchain and `--locked`, writes `SHA256SUMS`, attaches a build provenance attestation and publishes the release.
4. Before announcing it, upload both `.exe` files to Microsoft's [Security Intelligence portal](https://www.microsoft.com/wdsi/filesubmission) as a software developer, so Defender learns them.
5. winget: `wingetcreate update likeBloodMoon.PCTools --version 0.7.0 --urls https://github.com/likeBloodMoon/pctools/releases/download/v0.7.0/pctools-0.7.0-x64.zip --submit` (the first time, `wingetcreate new` with the same URL, as a portable package).
6. Scoop: copy the hash for the zip from `SHA256SUMS` into `packaging/scoop/pctools.json`.

## Checking a build

Anyone can rebuild a release and compare: check out the tag, run `cargo build --release --locked --workspace` on Windows, and compare the SHA-256 of the result with `SHA256SUMS`. Once releases are code signed, the signature changes the file, so the release also lists the hashes from before signing.
