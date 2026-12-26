# Safety and trust

[← Back to the README](../README.md)

## Safety

- Nothing is deleted without a preview. In the window, **Clean now** only exists for a finished preview of exactly what is ticked; a preview you stopped halfway doesn't count.
- Actions that give up something for good (Prefetch, `Windows.old`, upgrade leftovers, a network reset) are never part of a profile. In the window you also have to tick "I understand this cannot be undone", and on the command line you have to add `--yes`.
- Every change goes into the journal with its value before and after. Tweaks, services, startup apps, DNS, removed apps, quarantined leftovers, older parts of Windows brought back and schedules can be undone from History, and only while nothing else has changed them since.
- Repairs and resets take a restore point first and stop if one can't be created, unless you choose otherwise in a separate tick box or with `--no-restore-point`.
- Uninstalling a program can't be undone, and the plan says so. What it leaves behind goes to [quarantine](#quarantine), not away.
- Service changes and app removal work from allowlists, each with a refusal list that wins: services that break Windows, and apps you need to get anything back (the Store, App Installer) or to stay safe.
- Security settings are reported and never changed. A maintenance tool that turns off your antivirus looks exactly like malware.
- No telemetry, no accounts, nothing running in the background. PC Tools only goes online when you ask it to, and these are all the places it can reach:
  - the network check: the addresses Windows' own connection test uses (`www.msftconnecttest.com`, `dns.msftncsi.com`), 1.1.1.1 and 8.8.8.8, and the public DNS servers it compares
  - the speed test: Cloudflare's speed test servers
  - the Software page: Microsoft, through Windows Update and winget
  - an older part of Windows you bring back: Windows Update, when Windows has to download it
  - GitHub, when you install Plumedeck from Classic Windows
  - a Store page or a page of Microsoft's you open to get something back
- Windows tools such as DISM, netsh and ipconfig are started from `System32` by full path, never by bare name, so a file with the same name sitting next to `pctools.exe` can't run in their place.
- Everything is logged to `%LOCALAPPDATA%\PCTools\logs`, rotated at 2 MB. In [technician mode](technician.md) the log, the journal and everything else PC Tools keeps stay on the USB stick. Quarantined leftovers are the exception: they stay on the PC they came from.

## Quarantine

Leftovers of an uninstalled program are moved to `%LOCALAPPDATA%\PCTools\Quarantine`, or to `PCTools.Quarantine` on their own drive, with a list of where each came from. These rules hold however a leftover was found, and they are checked when it is offered, right before it is moved, and again before it is put back:

- Never Windows, Program Files itself, the shared folders in it, a whole drive or a folder at the top of one.
- Never your Documents, Desktop, Downloads, Pictures, Music, Videos, Saved Games or OneDrive, also when you moved them to another drive.
- Never another account's files, or anything another installed program uses.
- Links are followed first, so one that leads into Windows is refused. So is a shortened name such as `PROGRA~1`, which could stand for anything.
- A registry key is saved before it is removed. Before it is read back, the file is checked to write only inside that same key.
- Putting back never overwrites something that exists by then. It stays in quarantine and you are told.

## Code signing policy

Releases are built only by this repository's Release workflow, from the tagged source, with the toolchain pinned in `rust-toolchain.toml` and dependencies locked by `Cargo.lock`. Each release lists SHA-256 hashes and carries a build provenance attestation, so anyone can check a file came from that workflow:

```powershell
gh attestation verify pctools.exe --repo likeBloodMoon/pctools
```

The build is reproducible: check out the tag and run `.\build\reproducible.ps1`, and the programs come out byte for byte the same as the release's, whatever folder you cloned into. Each release also lists every crate it is built from, with versions and licences, in `pctools-sbom.spdx.json`. [How to check a release.](../RELEASING.md#checking-a-build)

Signing is being set up through a free open-source code signing program. Once it is, every release will be signed, and each signing will be approved by hand by the maintainer, [@likeBloodMoon](https://github.com/likeBloodMoon). The program's certificate will be named here.

Found a security problem? See [SECURITY.md](../SECURITY.md).

## Speed

Every check in the health report runs at the same time, so the report takes as long as its slowest check rather than the sum of all of them. `pctools-cli health` prints which check was slowest, and the JSON output has a timing for each one.

The storage scan reads directories on several threads from one shared queue. A user profile is lopsided, with AppData often holding most of the files, and the shared queue keeps every thread busy instead of leaving one stuck on the biggest folder. It doesn't follow links or junctions, so nothing is counted twice and it can't loop. On a test tree of 194,000 files it finished in 0.16 seconds, about twice as fast as `du` on the same machine. You can stop a scan at any point and keep the partial totals.
