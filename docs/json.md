# JSON for scripts

[← Back to the README](../README.md)

With `--json`, every `pctools-cli` command prints exactly one JSON document on stdout. Progress and warnings go to stderr, so stdout can be piped straight into a parser. `report --format json` saves the same document to a file.

```json
{
  "schema": 1,
  "command": "duplicates",
  "pctools": "0.12.0",
  "data": { "group_count": 1, "wasted": 3145728, "groups": [ … ] }
}
```

| Field | Meaning |
|---|---|
| `schema` | The format's version. Check it before reading `data`. |
| `command` | The command as typed: `health`, `storage`, `net speed`, `apps updates`. `--profile` runs are `clean`, `--diagnose` is `net diagnose`. |
| `pctools` | The version of PC Tools that wrote it. |
| `data` | The result. Its fields for each command are listed in [`json/`](json/). |
| `error` | In place of `data` when the command failed, with the reason in words. The exit code is then `2`. |

Commands that only confirm something, such as `profiles save` or `schedule add`, put it in `data.message`. A wrong argument is a usage error: clap prints it as text on stderr with exit code `2`, and stdout stays empty.

## What schema 1 promises

- A field listed in [`json/`](json/) keeps its name, its place and its type for as long as `schema` is `1`.
- New fields can appear in any release. Ignore the ones you don't know.
- A field can be `null` when PC Tools couldn't read it, and a list can be empty.
- Removing, renaming or retyping a field raises `schema` to `2`, and the changelog says so.
- Each Windows and hardware check under `health`'s `data.checks` is `{"Ok": …}` when it could be read and `{"Err": "why"}` when it couldn't.
- Sizes are bytes, durations are milliseconds, times are ISO 8601 with the PC's offset.

A test holds the release to this: it runs the commands listed below and fails if any field in their file is gone or has another type.

| File | Command |
|---|---|
| [health](json/health.txt) | `pctools-cli health --json` and `report --format json` |
| [storage](json/storage.txt) | `storage --path …` |
| [duplicates](json/duplicates.txt) | `duplicates` |
| [clean](json/clean.txt) | `clean …`, `--profile …`, also with `--preview` |
| [clean-list](json/clean-list.txt) | `clean --list` |
| [repair-list](json/repair-list.txt) | `repair --list` |
| [explain](json/explain.txt) | `explain` |
| [profiles](json/profiles.txt) | `profiles` |
| [profiles-save](json/profiles-save.txt) | any command that answers with a message |
| [history](json/history.txt) | `history` |
| [error](json/error.txt) | any command that failed |

The other commands follow the same rules.

## Reading it from PowerShell

```powershell
$r = pctools-cli health --json | ConvertFrom-Json
if ($r.schema -ne 1) { throw "PC Tools changed its JSON format; check the changelog" }
"Score $($r.data.score): $($r.data.summary)"
$r.data.findings | Where-Object severity -eq 'Critical' | ForEach-Object message
```

The exit codes are in [Command line](command-line.md).
