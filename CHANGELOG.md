# Changelog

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
