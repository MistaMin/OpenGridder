# OpenGridder 0.3.0-alpha

**Alpha software.** This release has not been tested in any DAW. Do not rely on it for work you cannot redo.

OpenGridder runs audio plug-ins on a Mac on your network and brings their audio and editors back into the DAW.

## Downloads

| File | Contents | Signing |
| --- | --- | --- |
| `OpenGridder-0.3.0-alpha-macos.pkg` (also inside the `.dmg`) | Server, AU, VST3, CLAP, LV2, 64-bit AAX; macOS 11+, Apple silicon and Intel | Developer ID, notarized; AAX PACE signed |
| `OpenGridder-0.3.0-alpha-windows-x64-setup.exe` | CLAP, LV2, VST3; Windows 10+ x64 | **Not signed**: Windows will warn |
| `OpenGridder-0.3.0-alpha-linux-x86_64.tar.gz` | CLAP, LV2, VST3; built on Ubuntu 22.04 | None |
| `OpenGridder-Legacy-0.3.0-alpha.dmg` | RTAS and TDM (freeware binaries); Mac OS X 10.6 Intel, and 10.5.8 PowerPC and Intel | Disk image signed with Developer ID, **not notarized** |

Windows and Linux plug-ins need a server on a Mac. They have no editor: set `OG_SERVER=host:port` or open a session saved on a Mac.

## Before you install

- Update the server and every plug-in together. The server now requires its access token, so plug-ins from earlier releases, including the older RTAS and TDM ones, cannot connect. Use the legacy plug-ins from this release.
- For a plug-in on another computer, copy the token file from the server Mac (see `Install.txt`).
- Audio and the token are not encrypted. Use a trusted network.

## Changes

See `CHANGELOG.md`.

## Checked

Automated tests and format validators on macOS; build checks on Windows and Linux GitHub runners.

## Not tested, and known limits

- No DAW testing on any system. `auval` was not run.
- The legacy RTAS and TDM plug-ins have not been tested in Pro Tools or on an old Mac.
- Windows and Linux plug-ins have never been run in a host or against a server.
- Intel Mac binaries have not run on Intel hardware.
- Windows and Linux: the plug-in's network audio thread runs at normal priority, so dropouts are more likely under load.
- LV2: a value changed while no audio runs may not be in a saved project.
- There is no user manual yet.
