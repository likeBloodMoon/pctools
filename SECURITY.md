# Security

PC Tools runs as administrator for some tasks, deletes files and changes Windows settings, so security reports are welcome and taken seriously.

## Reporting a problem

Please report it privately through GitHub: **Security**, then **Report a vulnerability** on this repository. Don't open a public issue for it.

Say what you found, which version, and how to reproduce it. You'll get an answer within a week. A fix ships in a release with the reporter credited, unless you'd rather not be.

## What counts

- Anything PC Tools deletes, changes or runs that it shouldn't, especially outside its allowlists or without a preview.
- A way to make the elevated app run code or delete files chosen by someone without admin rights (a planted file, a junction, a crafted profile, journal or snapshot file).
- A preview that doesn't match what a run does.
- Any network traffic PC Tools makes that the README doesn't list.

## Supported versions

The latest release. Fixes are not backported.
