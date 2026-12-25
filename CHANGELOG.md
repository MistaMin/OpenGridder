# Changelog

## 0.4.0-alpha

### Performance
- The native editor draws its chrome once per state and redraws only the meters that changed, and nothing while hidden: a full redraw of every page is 180x faster (719 ms to 4 ms) and an open editor uses 1-4 % of a core instead of 25-56 %.
- The software-rastered editor reuses unchanged frames (over 400x faster steady frames) and rebuilds only the meters of its scene.
- Parameter changes reach the audio thread through dirty bits instead of a full scan (about 19x faster plug-in callback), meters are published with half the work, and the network codec copies audio in bulk (6-8x).
- Drive: ADAA about 1.2x faster, 2x and 4x oversampling about 1.4-3x faster.
- Audio output, latency, parameters and saved state are bit-identical to 0.3.0-alpha on Apple silicon and Intel.

### Changed
- OpenGridder can run next to AudioGridder. The server listens on port 54056 (was 55056, AudioGridder's port, which AudioGridder Server frees by killing whatever holds it) and announces itself as `_opengridder._tcp`. Update the server and every plug-in together. Saved projects that point at port 55056 move to 54056 when opened. Legacy RTAS/TDM plug-ins need a rebuild.

### Fixed
- OpenGridder Server Settings no longer write into AudioGridder's `~/.audiogridder/audiogridderserver.cfg`, whose 1/0 values crashed AudioGridder Server into a restart loop. They are kept in `~/Library/Application Support/OpenGridder/server-settings.json`. On its first start OpenGridder Server turns those 1/0 values in AudioGridder's file back into true/false (backup: `audiogridderserver.cfg.bak-opengridder`).
- The server app's Plugin Manager listed every plug-in as an AudioUnit, so it showed 0 VST3. It now shows each plug-in's real format, and plug-ins found by the background scan appear without a restart.
- Projects saved with a server on a port other than 55056 keep that port; change it in the plug-in if it pointed at an OpenGridder server.

## 0.3.0-alpha

Not yet tested in any DAW.

### Added
- Every parameter a remote plug-in lets a host automate has a DAW automation slot (4096 per insert).
- CLAP, LV2 and VST3 plug-ins for Windows x64 and Linux x86_64. They use a server on a Mac and have no editor.
- macOS binaries are universal (Apple silicon and Intel).

### Changed
- The server requires its access token. Update the server and every plug-in together; older plug-ins cannot connect.
- Ported to OpenPluginSDK 1.0.0-beta; the meters, oversampling and drive anti-aliasing come from it.
- Gain knobs move in whole dB; typed and automated values may use fractions.
- On macOS the CLAP is a bundle. The installer removes the old single file.

### Fixed
- Saving a project right after changing a remote plug-in setting, before any audio ran, keeps the new value.
- Changing 2x/4x oversampling no longer moves remote plug-in settings whose range depends on the sample rate.
- Server audio is aligned for the hosted plug-ins' delay; 2x and 4x process the whole block.
- MIDI, tempo and transport reach hosted VST3, CLAP and LV2 plug-ins.
- Sessions keep plug-ins the server is missing; reconnecting keeps oversampling.
