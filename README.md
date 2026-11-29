# OpenGridder

OpenGridder offloads audio plug-ins to another Mac on the network and carries
their audio and editors back into the DAW. The current pre-release is
**0.3.0-alpha** (not yet tested in any DAW).

## Download

Files are on the [0.3.0-alpha release page](https://github.com/MistaMin/OpenGridder/releases/tag/v0.3.0-alpha):

- [macOS installer](https://github.com/MistaMin/OpenGridder/releases/download/v0.3.0-alpha/OpenGridder-0.3.0-alpha-macos.pkg) (server, AU, VST3, CLAP, LV2, AAX; signed and notarized)
- [Windows installer](https://github.com/MistaMin/OpenGridder/releases/download/v0.3.0-alpha/OpenGridder-0.3.0-alpha-windows-x64-setup.exe) (CLAP, LV2, VST3; not code signed)
- [Linux archive](https://github.com/MistaMin/OpenGridder/releases/download/v0.3.0-alpha/OpenGridder-0.3.0-alpha-linux-x86_64.tar.gz) (CLAP, LV2, VST3)
- [Legacy RTAS and TDM plug-ins](https://github.com/MistaMin/OpenGridder/releases/download/v0.3.0-alpha/OpenGridder-Legacy-0.3.0-alpha.dmg) for Mac OS X 10.5.8 and 10.6 (freeware binaries, untested in Pro Tools; signed, not notarized)

See [the release notes](RELEASE_NOTES.md) and [changelog](CHANGELOG.md).

Server, plug-in formats and the legacy RTAS/TDM bundles are stamped with the
same product version and build number so a release is identifiable across every
format.

## Screenshots

The AU, VST3 and AAX plug-ins share one editor: console input, wet/dry,
drive and output controls, remote plug-in slots, and VU meters.

![OpenGridder editor (AU, VST3, AAX)](Documentation/images/editor.png)

## Crates

| Crate | Role |
| --- | --- |
| `og-plugin` | Plug-in instance: gains, drive, wet/dry, bypass, latency profiles, state, editor model |
| `og-protocol` | Wire protocol v13 as explicit little-endian bytes |
| `og-server` | Plugin host, network server, isolated chains and AU/VST3 hosting |
| `og-formats` | macOS AU, VST3, AAX, CLAP and LV2 entry points and the Cocoa editor |
| `og-insert` | CLAP, LV2 and VST3 entry points for Windows and Linux |
| `og-legacy` | TDM transport contract (Q1.23 PCM, timeslots, schedule). Not a `.dpm`; no Avid SDK |

```sh
cargo test --workspace
cargo build --release -p og-server -p og-formats
```

`og-server` does not depend on the Avid SDK and does not link `og-legacy`.

## Platforms

| Part | macOS 11+ (Apple silicon and Intel) | Windows x64 | Linux x86_64 |
| --- | --- | --- | --- |
| Server | yes | no | no |
| AU, AAX | yes | no | no |
| VST3, CLAP, LV2 | yes | build from source, untested | build from source, untested |
| Editor with plug-in browser and meters | AU, VST3, AAX | no | no |

The Windows and Linux plug-ins send audio to a server on a Mac. They have no editor of their
own: set the server with the `OG_SERVER` environment variable (`host:port`) or open a session
saved on a Mac, and use the host's parameter list. CLAP and LV2 on macOS work the same way.

## Remote plug-ins and automation

Load remote plug-ins into the chain from the editor. Every parameter a remote plug-in lets a
host automate gets one of 4096 DAW automation slots, named `Plug-in: Parameter`. A plug-in keeps
its slots when it is moved or when the session is reopened, so written automation keeps its
target. Automation travels with the audio block it belongs to, offline renders included. In the
AU, VST3 and AAX plug-ins, moving a control in the remote plug-in's window records automation in
the DAW. CLAP and LV2 hosts receive the new value but no recording gesture; LV2 hosts show the
generic names `Slot N`. A server missing a saved plug-in keeps it in the session, with its
settings and slots, for the next server that has it.

Up to 4096 parameters can be automated per insert; the editor reports any that do not fit.

Hosted VST3, CLAP, LV2 and AudioUnit plug-ins receive MIDI notes and the DAW's tempo and
position. 2x and 4x oversampling reload the remote plug-in at the higher sample rate.

## Controls

Input gain and output trim move in whole dB by dragging. Click the value under a knob to type
any value from -24 to +24 dB; automation may use fractions too. Double-click resets.

## Access token

The server only answers clients that send its token. It creates the token on
first start in `~/Library/Application Support/OpenGridder/token` (mode 0600).
Plug-ins on the same Mac read that file. For a plug-in on another computer, copy
the file there, or set `OG_TOKEN` to its contents. The location is
`~/Library/Application Support/OpenGridder/token` on macOS,
`%APPDATA%\OpenGridder\token` on Windows and `~/.config/OpenGridder/token`
(or under `$XDG_CONFIG_HOME`) on Linux. A client with no token is dropped
without an answer, and the session ports accept only the address that sent it.
OpenGridder is not wire-compatible with AudioGridder clients.

## Bundles and release scripts

```sh
bash scripts/build-all-bundles.sh       # universal AU, VST3, AAX, CLAP, LV2, Server.app
bash scripts/package-release-macos.sh   # signed installer, manifest, notices
```

The macOS build needs the Rust targets `aarch64-apple-darwin` and `x86_64-apple-darwin`,
Homebrew `lilv`, `serd`, `sord`, `sratom`, `zix` and `lv2` (their sources are built for both
architectures by `scripts/build-lilv.sh`), the VST3 and CLAP SDKs, and for AAX the Avid AAX
SDK (`scripts/build-aax-library.sh` compiles its library for Intel).

Windows and Linux plug-ins build on those systems with `scripts/build-windows.ps1` and
`scripts/build-linux.sh`, or with the `OpenGridder Windows and Linux plug-ins` workflow.

AAX is 64-bit only. No 32-bit AAX is built for Pro Tools 10; Pro Tools 10 uses
the experimental RTAS beta described below. AAX, AU and VST3
loading in real hosts has not been tested; this is an ALPHA.

## Legacy RTAS/TDM

For Pro Tools 10 (32-bit) there is an experimental RTAS beta, a freeware binary
distributed separately. It builds and passes tests against a modern host, but it
has not yet been tested inside Pro Tools, so it is not a qualified release.

The RTAS and TDM plug-ins are not built from this repository. They live in the
private, closed-source integration layer
`MistaMin/OpenGridder-Legacy-Wrappers`, because they compile against the
licensed Avid SDK. The compiled RTAS/TDM bundles are freeware, not open source;
their source is not published. No Avid SDK source, headers or tools are in this
repository. The compiled AAX plug-in links the AAX SDK runtime under Avid's
licence; the RTAS/TDM bundles do the same with the separately licensed RTAS/TDM
SDK in the private repository. See [LEGACY.md](LEGACY.md).

The private wrappers tree also contains the ppc/i386 OS X 10.5.8 Leopard build,
the DSP56321 firmware and its differential emulator checks. Those builds use
the same `OG_VERSION`, `OG_BUILD_NUMBER`, `OG_GIT_COMMIT` and `OG_BUILD_DATE`
values as this project so every format shows one release identity.

## Status

- ALPHA, not tested in any DAW and not qualified by Avid or any DAW vendor.
- Pro Tools AAX loading, PowerPC/Leopard execution and HD Accel DMA/timing are
  not yet verified on hardware.
- No 32-bit AAX; no RTAS/TDM source in this repository.
- Intel Mac binaries are tested under Rosetta only; Windows and Linux plug-ins are untested.
- The access token travels unencrypted and audio is not encrypted. Use OpenGridder on a
  trusted studio network only.

## Licensing

OpenGridder source in this repository is MIT-licensed (see `LICENSE` and
`COPYING`) unless a file says otherwise. Externally supplied SDKs keep their own
licences. RTAS/TDM binaries are freeware and their adapter source is private and
proprietary; see [LEGACY.md](LEGACY.md) and
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

Avid, Pro Tools, AAX, RTAS, TDM and HD Accel are trademarks of Avid Technology,
Inc. This project is not affiliated with or endorsed by Avid.
