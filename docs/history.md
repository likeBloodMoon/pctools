# History

[← Back to the README](../README.md)

**PC Tools' changes** lists everything PC Tools ever changed on this PC, newest first: cleanups, repairs, tweaks, services, startup apps, DNS, updates, removed apps and schedules. Each entry says how to undo it, or that it is permanent (a cleanup can't be undone, and the list says so instead of pretending). **Undo** goes back through the same code that made the change, and only if the setting is still the way PC Tools left it. If something else has changed it since, Undo says so and leaves it alone.

The journal is a plain text file, `%LOCALAPPDATA%\PCTools\journal.jsonl`, one change per line. Lines are only ever added; an undo is a new line pointing back at the change it undid.

**What changed on this PC** answers "it was fine last week". A snapshot records how the PC is set up:

- what starts with Windows, services and drivers, and scheduled tasks
- installed programs and Store apps
- proxy, hand-set DNS servers and `hosts` entries
- hooks into Windows that unwanted software likes (a program set to run in place of another, the sign-in shell, DLLs loaded into every app, WMI commands)
- trusted root certificates

Opening the tab takes a snapshot when the last one is a day old, so there is always something to compare with. Any saved snapshot can be compared with the newest. Changes are grouped, with the places unwanted software settles listed first. A part that couldn't be read (often for lack of admin rights) is left out of the comparison rather than shown as removed. The newest 12 snapshots are kept.
