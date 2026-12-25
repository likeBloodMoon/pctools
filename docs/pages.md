# What each page shows

[← Back to the README](../README.md)

| Page | What you get |
|---|---|
| **Dashboard** | A score out of 100, a grade, and a list of what pulled the score down, worst first. Each finding says where to go next. |
| **Storage** | Free space per drive with a plain grade (Comfortable, Tight, Low, Critical), a fast scan for the largest folders and files, and files with identical bytes. Click any result to show it in Explorer. |
| **Health** | Your PC's model, Windows build, CPU, memory, Secure Boot and how old the firmware is; disk health from Windows' own verdict plus wear and temperature; battery wear; crashes and disk errors from the last 7 days; and every program that starts with Windows. |
| **Windows and hardware** (on Health) | Whether this version of Windows still gets security updates and until when, whether the PC has Microsoft's 2023 Secure Boot certificates, activation, devices with a problem in Device Manager and what their code means, memory errors, Defender exclusions that let a lot through, backups (System Restore, File History, OneDrive folder sync, BitLocker recovery keys) and, on Windows 10, whether the PC can take Windows 11. Reported only; these don't change the score. |
| **Security** | Defender, any other antivirus, the three firewall profiles, BitLocker, UAC, SmartScreen and a pending restart. Reported only. |
| **Network** | Which part of the connection fails, a speed test that also measures lag under load, Wi-Fi signal and channels, a DNS comparison and DNS settings. [More.](network.md) |
| **Tweaks** | 68 Windows settings as switches, startup apps, and optional services. [More.](tweaks.md) |
| **Diagnose** | Blue screens, freezes, hardware errors and app crashes over 30 days with the driver they point at, how long each start took, a 15-second check for what makes sound crackle and games stutter, an autostart audit of everything that starts by itself with its signature, and a privacy overview of what used the camera and what your browser extensions may do. [More.](diagnose.md) |
| **Repair** | DISM, SFC and CHKDSK in the right order, behind a restore point. [More.](repair.md) |
| **Software** | Windows Update, app updates with winget, uninstalling programs and clearing up what they leave behind, built-in apps to remove, older parts of Windows to bring back, and drivers with their age and signer, backed up and restored through Windows' own pnputil. [More.](software.md) |
| **History** | Every change PC Tools made, with Undo; "Did it help?", which measures a cleanup in free space and a startup change in start time, before and after; and what changed on the PC from any cause. [More.](history.md) |
| **Technician** | For several PCs from one USB stick: a report of each, a page for its owner, and a comparison. In the sidebar when PC Tools runs from a stick; elsewhere Ctrl+K opens it. [More.](technician.md) |
| **Log** | Everything the session did, also saved to `%LOCALAPPDATA%\PCTools\logs`. |

Press **Ctrl+K** anywhere, or click Search in the sidebar, to find any page, tab, tweak or help page by name and go straight there.

Some details need administrator rights to read: BitLocker status, SSD wear and the battery's design capacity. So do the system cleanup locations. PC Tools starts without admin, marks what needs it, and offers **Restart as admin**.

### How the score works

The score starts at 100 and loses points for each finding. The penalties are the same as in the PowerShell version, so old and new scores compare directly.

| Finding | Points |
|---|---:|
| A disk Windows marks as failing, or over 80% worn | −30 |
| A drive under 5% free | −25 |
| A crash or unexpected shutdown in the last 7 days | −20 |
| Disk or filesystem errors in the event log | −15 |
| A drive under 10% free | −12 |
| Each security finding (firewall off, UAC off, old signatures…) | −8 |
| A battery under 60% of its design capacity | −8 |
| More than 15 programs starting with Windows | −5 |
| A drive under 20% free | −4 |
| A battery under 80% of its design capacity | −3 |
| A pending restart | −3 |

90 and up is Excellent, 75 Good, 55 Fair, 35 Poor, and anything lower is Critical. If a check can't be read (BitLocker on Windows Home, a battery on a desktop), it costs nothing, and the dashboard tells you how many of the seven checks the score is based on.
