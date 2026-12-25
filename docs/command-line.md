# Command line

[← Back to the README](../README.md)

`pctools-cli` is built for scripts, remote sessions and scheduled tasks.

```powershell
pctools-cli                          # health report (the default)
pctools-cli health --days 30         # look back 30 days for crashes
pctools-cli storage                  # drives, then scan your user folder
pctools-cli storage --path D:\ --top 50
pctools-cli duplicates                       # identical files in your user folder
pctools-cli duplicates --path D:\Photos --min-size-mb 10
pctools-cli security
pctools-cli system
pctools-cli startup
pctools-cli windows                  # support status, Secure Boot, activation, devices, memory, exclusions, backups
pctools-cli autostart                # everything that starts by itself, with signatures
pctools-cli privacy                  # camera, microphone and location use, browser extensions
pctools-cli receipts                 # did each cleanup and startup change help?
pctools-cli drivers                  # drivers with age and signer
pctools-cli drivers backup D:\Drivers # needs admin
pctools-cli drivers restore D:\Drivers --yes   # after a restore point

pctools-cli health --json            # one JSON document on stdout, see JSON for scripts
pctools-cli --profile Health --quiet # old-style flag; exit code only

pctools-cli clean --list                     # every cleanup action
pctools-cli --profile Quick --preview        # what Quick would delete
pctools-cli --profile Storage                # run it
pctools-cli clean shader-cache dev-caches    # pick actions by name
pctools-cli clean windows-old --preview      # by-name-only actions work here
pctools-cli clean windows-old --yes          # and need --yes to run

pctools-cli --diagnose                       # which part of the connection fails
pctools-cli net speed                        # speed test with a bufferbloat grade
pctools-cli net dns                          # compare DNS servers
pctools-cli net trace 1.1.1.1
pctools-cli net wifi
pctools-cli net set dns-quad9 --preview      # then without --preview to switch
pctools-cli net set dns-restore              # back to what you had

pctools-cli tweaks list                      # every tweak, on or off
pctools-cli tweaks on recall file-extensions --preview
pctools-cli tweaks off recall                # back to what was there before
pctools-cli startup off Spotify              # like Task Manager
pctools-cli services list
pctools-cli services disable telemetry --preview
pctools-cli services restore telemetry

pctools-cli repair --list                    # every check and fix
pctools-cli --profile Repair --preview       # DISM, then SFC, then CHKDSK
pctools-cli --profile Repair                 # run it, restore point first
pctools-cli repair system-files-check        # one at a time, by id
pctools-cli repair windows-update-reset
pctools-cli repair --points                  # list restore points

pctools-cli updates                          # what Windows Update has waiting
pctools-cli updates install --preview        # then without --preview
pctools-cli updates install KB5071234        # just this one
pctools-cli updates show KB5071234           # its article, details and earlier tries
pctools-cli apps updates                     # app updates from winget
pctools-cli apps upgrade Git.Git 7zip.7zip
pctools-cli apps upgrade --all
pctools-cli apps removable                   # built-in apps you can remove
pctools-cli apps remove copilot news --preview
pctools-cli apps installed                   # every program; add words to narrow it down
pctools-cli apps uninstall "Old Game" --preview
pctools-cli apps uninstall "Old Game" --yes --clear   # and quarantine what it surely left behind
pctools-cli apps quarantine                  # with an id for each
pctools-cli apps put-back 20261223-091500
pctools-cli apps delete-quarantine 20261223-091500 --yes
pctools-cli apps removed                     # with Store links to get them back

pctools-cli classic list                     # older parts of Windows, and which can come back
pctools-cli classic restore photo-viewer directplay --preview
pctools-cli classic restore paint --from D:\
pctools-cli classic undo directplay

pctools-cli report                           # HTML health report in this folder
pctools-cli report C:\Reports --format csv
pctools-cli profiles save "Weekly" temp recycle-bin browser-cache dev-caches
pctools-cli --profile Weekly --preview
pctools-cli schedule add Weekly --every weekly --day sun --at 10:00
pctools-cli schedule add Health --every monthly --day 1 --at 9:00
pctools-cli schedule list
pctools-cli schedule remove Weekly

pctools-cli technician set-up E:\            # PC Tools on a USB stick, for several PCs
pctools-cli technician collect --note "New SSD next time."
pctools-cli technician compare               # every PC checked, worst first

pctools-cli crashes                          # the last 30 days, with leads
pctools-cli crashes --days 90
pctools-cli boot                             # start times and what slowed them
pctools-cli latency                          # 15 s: what holds the processor up or slows it down
pctools-cli history                          # every change PC Tools made
pctools-cli history undo 12
pctools-cli snapshot                         # take one, show what changed
pctools-cli snapshot list
pctools-cli snapshot diff 1 4
```

The exit codes are the same as in the PowerShell CLI, so existing scripts keep working:

| Code | Meaning |
|---:|---|
| `0` | Everything succeeded |
| `1` | Finished with a warning (a check couldn't be read, an action needed admin rights) |
| `2` | Failed |
| `3010` | Succeeded, but a restart is required |

With `--json` a failure is a JSON document too, with `error` in place of `data`. The format, what stays stable and the fields of each command are in [JSON for scripts](json.md).

The window takes two optional arguments: `pctools.exe --theme light --page storage`.
