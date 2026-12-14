# Building from source

[← Back to the README](../README.md)

You need Rust 1.95 or newer.

```powershell
git clone https://github.com/likeBloodMoon/pctools
cd pctools
cargo build --release
.\target\release\pctools.exe
```

To build exactly what a release ships, run `.\build\reproducible.ps1` instead of `cargo build --release`; the result matches the release's `SHA256SUMS`.

`cargo test --workspace` runs the unit tests and, on Windows, live tests that call every check and preview every cleanup on your own machine. Those only read. The tests that really delete run only when `PCTOOLS_DESTRUCTIVE_TESTS=1` is set, which CI does on its throwaway GitHub Windows runner, so running the tests on your own PC never cleans anything. SFC, CHKDSK and the component store analysis take minutes each, so they run only with `PCTOOLS_SLOW_TESTS=1`, which a separate workflow sets once a week and whenever the repair code changes.

```
crates/
  pctools-core   models, health score, disk scan, cleanup engine, network diagnosis, logging (no Windows code)
  pctools-win    WMI, registry, IP Helper, WLAN and Win32 calls; cleanup and network actions
  pctools-app    the window (egui)
  pctools-cli    the command line
```

Actions that change things are tested on CI runners, in Windows Sandbox or in a VM, never on a main PC.
