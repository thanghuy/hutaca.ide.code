# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

*(Signing is being set up: releases are signed once the SignPath Foundation application is approved. Until then the Windows files are unsigned; see [docs/SECURITY.md](docs/SECURITY.md).)*

## What is signed

Only files built from this repository's public source code, by the GitHub Actions workflow [`.github/workflows/release.yml`](.github/workflows/release.yml), when a version tag (`v*`) is pushed:

- `hutaca.exe` (Hutaca IDE)
- `Hutaca-<version>-windows-x64-setup.exe` (Inno Setup installer)
- `Hutaca-<version>-windows-x64.msi` (MSI installer)

No file built on a developer's machine is ever signed. Third-party programs that Hutaca can use (netcoredbg, js-debug, language servers) are not part of the releases and are not signed by this project.

## Team roles

| Role | Members |
|---|---|
| Committers and reviewers | [Members of the repository](https://github.com/thanghuy/hutaca.ide.code/graphs/contributors) with write access |
| Approvers | [thanghuy](https://github.com/thanghuy) (repository owner) |

Every change reaches `main` through a commit by a committer; every signing request is approved by hand by an approver. All team members use multi-factor authentication on GitHub and SignPath.

## Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

In detail: Hutaca IDE has no telemetry and no update check. On its own it connects only to `127.0.0.1` (the debuggers it starts) and to the address of the app being debugged, as set in the user's launch configuration (by default `http://localhost:…`). The commands the user runs (Run, Terminal) and the optional `scripts/install-debuggers.*`, which downloads the debuggers from GitHub releases, go to the network only because the user runs them.

## Reporting

Security issues: see [docs/SECURITY.md](docs/SECURITY.md#báo-lỗ-hổng). A wrongly signed file: open an issue or contact the approver above.
