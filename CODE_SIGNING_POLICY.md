# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

Release builds of `alt-shift-fix.exe` are built by GitHub Actions from this repository ([build workflow](.github/workflows/build.yml)) and signed through SignPath. Nothing built on a personal machine is signed.

## Team roles

| Role | Members |
|---|---|
| Committers and reviewers | [TheWeaklessOne](https://github.com/TheWeaklessOne) |
| Approvers | [TheWeaklessOne](https://github.com/TheWeaklessOne) |

Every signing request is approved by hand. The maintainer uses multi-factor authentication for GitHub and SignPath.

## Privacy

This program does not transfer any information to other networked systems. It reads keyboard events only to recognise the Alt+Shift chord and does not store them, except in `debug.log` when you start it with `--debug` yourself.
