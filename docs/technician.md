# Technician mode

[← Back to the README](../README.md)

<img src="images/technician.png" alt="The Technician page with three checked PCs" width="820">

For anyone who looks after more than one PC, whether that is a small office or the family. PC Tools runs from a USB stick, saves a report of each PC on the stick, writes a page its owner can read, and compares all of them.

## Set up a stick

Press **Ctrl+K**, open **Technician**, enter the stick's letter and press **Set up**. Or on the command line:

```powershell
pctools-cli technician set-up E:\
```

That copies the two programs and makes a folder named `PC Tools data` beside them. The folder is what turns technician mode on: you can also make it yourself, and deleting it turns the mode off. Setting up again updates the programs and keeps the reports.

## What stays where

Started from the stick, PC Tools keeps everything it writes in `PC Tools data`:

| Folder | What is in it |
|---|---|
| `Reports` | Every PC's reports and owner's pages |
| `PCs\<name>-<id>` | One PC's history, undo values, snapshots, log, driver backups and window settings |

Each PC has a folder of its own, so undo values never reach another PC, even if two PCs have the same name. The `<id>` is a short hash, not the PC's real identifier. To undo something later, start PC Tools from the same stick on the same PC.

PC Tools writes none of its own files to the PC. If the stick is full or write-protected it says so and saves nothing, rather than using the PC instead. Three things to know:

- Changes you make, such as a cleanup, a tweak or a repair, are changes to the PC and stay when you unplug.
- Windows keeps its own record of which programs ran, as it does for every program.
- Schedules are off in technician mode, because Windows couldn't start a program that left with the stick.

The reports hold details about other people's PCs: the computer name, serial numbers, installed startup programs. Treat the stick accordingly.

## Check a PC

On the Technician page, write a note for the owner if you like and press **Check and save this PC**. It saves two files in `Reports`:

- **The full report** as JSON, the same document as `report --format json`, for the comparison.
- **The owner's page**, one HTML page in plain words: how the PC is doing, your note, what was done today, what still needs attention and how soon, and what is fine. If you checked the PC before, it says what the score was. What was done comes from the journal, without anything you undid. What couldn't be read is named instead of guessed at. It prints on paper or to PDF.

Do the work first and check the PC last, so that the page tells the whole story.

```powershell
pctools-cli technician collect --note "New SSD next time."
```

## Compare

**Open the comparison** puts every PC side by side, the one that needs the most work first: score, critical findings and warnings, the fullest drive, Windows version and memory. Below that are each PC's findings, and which ones have gone since your first visit.

```powershell
pctools-cli technician compare
pctools-cli technician compare D:\Reports --html office.html
```

Reports saved by other versions of PC Tools can be compared too. Without a stick, reports go to `Documents\PC Tools` and the rest works the same.
