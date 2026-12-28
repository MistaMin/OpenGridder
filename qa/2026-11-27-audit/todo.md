# OpenGridder to-do: audit and QA, 2026-11-27

Audit of the working tree (976f627 + uncommitted). Found by reading code; nothing below was
reproduced by running it. Paths are under `crates/` unless they start with `scripts/` or `README`.

## Must fix

- [x] 1. Format test still expects a flat `.clap` (broken by the QA change). `og-plugin/tests/formats.rs:31`
- [x] 2. Server audio arrives late by the hosted plug-in's latency. `og-plugin/src/lib.rs:483`
- [x] 3. 2x/4x processes only part of each block; 64-bit ignores it. `og-server/src/chain.rs:1209`, `native.rs:213`, `host.rs:434`
- [x] 4. MIDI never reaches VST3, CLAP or LV2 instruments. `og-server/src/native.rs:209`
- [x] 5. CLAP and LV2 builds never connect to a server. `og-formats/src/clap.rs`, `lv2.rs`
- [x] 6. DAW save can lose plug-ins; reconnect loses oversampling. `og-formats/src/bridge.rs:428`, `og-plugin/src/session.rs:355`
- [x] 7. VST3 and AU hosts are not told when latency changes; profile change reports max, not sum. `og-formats/src/bridge.rs:307`
- [x] 8. Offline bounce can contain dry blocks. `og-plugin/src/live.rs:347`
- [x] 9. Worker port accepts any machine, without the token. `og-server/src/worker.rs:775`

## Should fix

- [x] 10. Open editor points at the wrong slot after delete or move. `og-server/src/chain.rs:872`, `:542`
- [x] 11. A failed load makes the next settings restore do nothing. `og-server/src/chain.rs:342`, `:764`
- [x] 12. A bad plug-in list can crash the DAW. `og-protocol/src/command.rs:306`
- [x] 13. CLAP hosting reads past two channel pointers. `og-server/native/host.cpp:1750`
- [x] 14. Hosted CLAP and LV2 get no tempo or transport. `og-server/native/host.cpp:2073`
- [x] 15. `--sandbox chain` is unreachable from another Mac. `og-server/src/worker.rs:181`
- [x] 16. Delete unused tray, mDNS responder and `serve_one`.

## Nice to have

- [x] 17. VST3 shows numbers for choices and rejects parameter flushes. `og-formats/native/vst3.cpp`
- [x] 18. README says there is no authentication. `README.md:82`
- [x] 19. Two servers on first start can create different tokens. `og-protocol/src/token.rs:40`

## Open from plugin QA (ledger: `../2026-11-26-hann-adaa-qa/ledger.md`)

- [x] 20. `slot_0`..`slot_15` do nothing. Needs a decision: connect or remove.
- [ ] 21. PARTLY: macOS is universal; Windows/Linux plug-ins have build scripts and a workflow. Release manifest says `universal`; build is arm64 only. `scripts/package-release-macos.sh:292`
- [x] 22. Release notes give 2 and 3 samples of oversampling delay; now 12 and 14. `scripts/package-release-macos.sh:285` (see 3)
- [x] 23. Gain knobs move in 0.1 dB; some button text is under 8 pt.
- [x] 24. Old `plugin_cache.json` has 230 VST3 entries without a valid ID; this code does not write it.

## Also open

- Intermittent `acustica_comparison` null failure, cause not found.
- Benchmark baseline to retake on a quiet machine.

## Status after the fixes (2026-11-27)

Evidence in this folder: `cargo-test-release.log`, `cargo-clippy.log`, `test-plugin-logs/`,
`universal-build.log`, validator logs, `editor-after.png`.

Open:

- [ ] Port the server to Windows and Linux (not started).
- [ ] Run the Windows/Linux workflow (needs a push). Windows library only cross-built; Linux only type-checked.
- [ ] Editor for CLAP, LV2, Windows and Linux plug-ins (none today).
- [ ] DAW tests: automation recording, latency notices, oversampling and MIDI with real plug-ins, offline export, saving with a missing plug-in.
- [ ] No automated test yet for 3 (with a real plug-in), 4, 6, 7, 8, 14.
- [ ] Intel hardware test (Rosetta only so far).
- Correction to 17: the audit was wrong about parameter flushes; VST3 already accepted them.
- Update server and plug-ins together: automation now travels in the audio request.
