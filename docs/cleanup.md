# Cleanup, profiles and reports

[← Back to the README](../README.md)

## Cleanup

The Maintenance page lists 16 cleanup actions. Pick some, or start from the Quick or Storage profile, and press **Preview**. Each action then shows what it would delete and how much space that frees. **Clean now** appears only for a preview of exactly what is ticked: change a checkbox and you preview again.

| Action | What goes | In profiles |
|---|---|---|
| Temporary files | Your temp folder and `C:\Windows\Temp`, except anything from the last 24 hours | Quick, Storage |
| Recycle Bin | Everything in it, on every drive | Quick, Storage |
| Browser caches | Chrome, Edge, Brave, Vivaldi, Opera and Firefox caches, every profile. Logins, history and bookmarks stay. | Quick, Storage |
| DNS cache | Cached website addresses. Frees no space. | Quick |
| App caches | Web caches of Discord, Slack, Teams (classic), VS Code and Steam | Storage |
| Windows Update downloads | Updates that are already installed. The update service is paused and restarted. | Storage |
| Delivery Optimization | Update pieces Windows keeps to share with other PCs | Storage |
| Crash dumps | `MEMORY.DMP`, live kernel reports and queued error reports. Minidumps stay. | Storage |
| Old Windows logs | CBS, DISM, setup and update logs older than a week, and CHKDSK fragments | Storage |
| Thumbnail cache | Explorer's thumbnail and icon caches. Explorer restarts, so open Explorer windows close. | |
| Graphics shader caches | DirectX, NVIDIA, AMD and Intel shader caches, often several GB | |
| Developer caches | npm, Yarn, pip, NuGet, Go, Cargo and Gradle download caches | |
| Component store | Superseded update components, cleaned by DISM. Takes 5 to 30 minutes. | |
| Prefetch | Windows' record of how programs start | by name only |
| Previous Windows installation | `Windows.old`, once it is at least 10 days old | by name only |
| Windows upgrade leftovers | `$Windows.~BT`, `$Windows.~WS`, `ESD` and other setup folders | by name only |

The list goes further than the old PowerShell version. It draws on the categories Windows' own Disk Cleanup registers, on Storage Sense, on BleachBit's cleaners and on the folders NVIDIA, AMD and Intel document for their shader caches.

A few things are left out on purpose. Minidumps are small and are the only evidence after a blue screen. Event logs hold the crash history the Health page reads. Spotify's cache shares a folder with your offline downloads. Downloads and Documents hold your files, so they aren't junk.

Every location goes through the same engine, with these rules:

- The preview and the real run are the same walk, so the preview can't promise what the cleanup won't do.
- A filesystem root, a protected folder (Windows, System32, Program Files, your profile, AppData) or any folder above one is refused outright. The check compares real paths, so letter case, trailing slashes and short 8.3 names don't slip past it.
- Links and junctions are never followed, so a cleanup can't wander out of the folder it was given. Each folder's real path is checked before it is cleaned, and a cleanup running as admin holds the folder open while it works, so nothing can swap it for a junction halfway. When a whole folder goes, such as `Windows.old`, the links inside it are removed without following them.
- "Recent" means the newer of a file's modified and created times. An installer that copies or unpacks files keeps their old modified time, so checking that alone would delete files an install is still using.
- Files in use are left in place and counted. The result tells you, for example, to close Chrome to clear the rest.
- Services that are paused for a cleanup are started again afterwards, even if the cleanup fails.
- Taking ownership of `Windows.old` uses the Administrators group's SID, so it works on German, Hungarian or any other language of Windows.

On a test tree of 194,000 files the preview took 0.3 seconds and deleting everything took 14 seconds, against 20 seconds for `rm -rf` on the same machine.

## Profiles and schedules

Tick some actions on the Maintenance page, type a name and press **Save ticked as a profile**. Your profile then sits next to Quick and Storage, works with `--profile` on the command line, and follows the same rule: actions that can't be undone are never part of one. Profiles are kept in `%LOCALAPPDATA%\PCTools\profiles.json`.

Under the cleanup list, **Schedules** runs a profile (or saves a health report) every day, every week or on a day of the month, through Windows Task Scheduler. The tasks live in Task Scheduler's `PC Tools` folder and PC Tools never touches any other task. They run only while you are signed in, so no password is stored. A run that was missed because the PC was off happens at the next chance, and on battery a run waits for the charger. Set one up while running as admin and it runs as admin; otherwise the system-wide parts are skipped. The list shows each task's next run and how the last one went.

Schedules run `pctools-cli.exe`, so keep it in the same folder as `pctools.exe`.

## Reports

The Health page saves the health report as a single HTML page, a CSV file or JSON, into `Documents\PC Tools`. The HTML page loads nothing from the internet, follows light and dark mode, and prints cleanly. The CSV file has one fact per row (section, item, value, note), and a value that starts like a spreadsheet formula is defused so opening it can't run anything.
