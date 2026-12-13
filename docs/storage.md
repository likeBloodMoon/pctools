# Storage

[← Back to the README](../README.md)

<img src="images/identical-files.png" alt="Identical files on the Storage page" width="820">

The Storage page shows free space per drive, scans for the largest folders and files, and finds files with identical bytes. The scan is described in [What each page shows](pages.md).

On the Storage page, **Find identical files** looks through a folder (your user folder unless you pick another) for files with exactly the same bytes, and lists them in groups, the most wasted space first. Each group opens into its copies, each with a button to show it in Explorer and one to copy its path. PC Tools never deletes, moves or links any of them; what to remove is your call.

- Files are only compared with files of the same size, then by their first and last 4 KB, and then read side by side and compared byte for byte. The verdict never rests on a hash, so two different files can't be reported as the same.
- Several names for one file (hard links) are one file: they're listed together and counted once. A file with more names than the search found is asked for all of them, so names the folder listing missed are added and names outside the folder are shown as such. A file that lives on under another name frees nothing when removed here, and the space you could get back says so.
- Files that are only in OneDrive or another cloud, or marked offline, are counted and never opened, so nothing is downloaded. Links and junctions aren't followed. Every file is opened as the name itself and never recalled, so a link that takes a file's name mid-search is opened as a link and passed over, and a file that goes back to the cloud mid-search isn't fetched. Windows still hands over the real bytes of files it compressed (CompactOS).
- On a drive that gives no file IDs (some network shares), hard links can't be told from copies, so files there aren't compared, and the result says how many.
- A file that changes while it's being read is left out rather than judged.
- The space you could get back is what the copies take on disk, so a compressed or sparse copy counts for what removing it really frees, and the copy kept is the one that takes the least. If a copy's size on disk can't be read, its full size counts and the figure says "up to".
- Windows, Program Files, ProgramData, the Recycle Bin and System Volume Information are left out by default: Windows and programs keep copies there on purpose, and removing one breaks them. They're compared by their real paths, so a short 8.3 name or a junction doesn't get around them, and a folder whose real path can't be found isn't searched. `--include-system` on the command line looks there too.
- Files under 1 MB are skipped unless you choose otherwise; empty files are never compared.
