# Repair

[← Back to the README](../README.md)

The Repair page runs the tools Microsoft's own support pages send you to, in the order they recommend.

**Check and repair** does three things one after another: DISM repairs the Windows component store (the copies Windows fixes its own files from), SFC then replaces any damaged system files from that store, and CHKDSK scans the system drive. It shows the plan first, then a progress bar with DISM's and SFC's own percentages. The whole run takes 20 to 45 minutes and you can keep using the PC.

Each tool can also run on its own. The checks change nothing and run straight away:

| Check | What it runs |
|---|---|
| Check the Windows image | `DISM /ScanHealth` |
| Check system files | `SFC /verifyonly` |
| Check the system drive | `CHKDSK C: /scan` |

The fixes show a plan first:

| Fix | What it does |
|---|---|
| Repair the Windows image | `DISM /RestoreHealth`, with good copies from Windows Update |
| Repair system files | `SFC /scannow` |
| Repair the system drive at the next restart | Marks the drive so Windows repairs it before anything has files open |
| Reset Windows Update | Stops the update services, renames the download folder and signature database (nothing is deleted), and starts them again |
| Clear stuck print jobs | Stops the spooler, empties the queue, starts it again |
| Sync the clock | `w32tm /resync`; a wrong clock breaks sign-ins and secure websites |
| Check and repair WMI | Verifies the WMI repository and salvages it only if it is inconsistent |

SFC only says "some files could not be repaired". PC Tools reads the lines SFC wrote to `CBS.log` during this run and lists those files by name, with the next step (repair the image, then run SFC again).

Before any fix that changes Windows, a System Restore point is made. Windows normally allows one restore point a day and silently skips the rest, so PC Tools lifts that limit for the moment it needs and puts your setting back. One point covers every repair in the next hour. If System Protection is off and no restore point can be made, the repair stops and changes nothing. The page then explains how to turn System Protection on, and offers "Repair without a restore point" as a separate tick box (`--no-restore-point` on the command line).

Stop ends a check at once. A repair is never cut off halfway: Stop waits for the step that is running and skips the rest.
