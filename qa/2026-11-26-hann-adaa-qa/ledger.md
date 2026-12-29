# Scope ledger: delta QA after the SDK 19fac89 port and the Hann-B1 drive stage

Project: OpenGridder   Branch: openplugin-1.0   Commit: 976f627 + uncommitted changes   Date: 2026-11-26   Agent: Claude Code
Builds: release, arm64, unsigned bundles staged in the session scratchpad; modern (macOS 11.0). Nothing installed.
Load average during the run: 79 to 170 on 10 cores (other sessions were testing). Not the release QA.
Earlier rows: `../2026-11-24-sdk-1.0-port/ledger.md`.

| ID | Item | Evidence | Status |
|---|---|---|---|
| Q1 | Release build, clippy `-D warnings`, workspace release tests (183 passed, `plugin_sandbox` skipped) | cargo-*.log | PASS, one intermittent failure, see Q2 |
| Q2 | `acustica_comparison` OG null: one run read -104.25 dBFS (limit -140); passed alone 3 times, in the next full run and in earlier runs. Cause not found; test unchanged | cargo-test-release-flaky-run.log, acustica-rerun.log | INTERMITTENT |
| Q3 | og-plugin full tier: lint, clippy, test, soak, fuzz, bench (median 1.17 to 1.21 of a provisional baseline, limit 1.25) | test-plugin-logs/ (last run) | PASS |
| Q4 | CLAP: the shipped flat file does not open in clap-validator 0.4.1. FIXED: packaged as a macOS bundle (new template, build and package scripts, non-relocatable component, preinstall removing the old file) | clap-validator*.log, clap-pkgbuild.log; validator 37 passed, 0 failed, 7 skipped | PASS after fix; installer not run on a machine |
| Q5 | LV2 metadata: `lv2:project` object untyped. FIXED in AudioGridder.ttl; lv2apply processes audio | lv2-validate*.log, lv2apply | PASS after fix |
| Q6 | VST3 validator | vst3-validator.log, 47 of 47 | PASS |
| Q7 | Editor Character and Quality buttons wrote parameters 23/24 (automation slots 14/15), not 7/8, and did not tell the host. FIXED | editor-harness.log (offscreen clicks), test `cocoa_editor_writes_only_console_parameters` | PASS after fix (harness, not a DAW) |
| Q8 | Editor meters showed the Input/Output gain knob positions. FIXED: VU from the processor's IEC VU (+3.01 dB, so a -18 dBFS sine reads 0 VU), PPM from the SDK EBU PPM, run only while the editor reads it (running it always made the bench 3.3 to 5.3 times slower) | test `editor_meters_read_the_audio_not_the_gain_knobs`, editor-vu.png, editor-ppm.png | PASS after fix (harness) |
| Q9 | Latency footer assumed 44.1 kHz. FIXED: uses the host rate | editor-vu.png (256 samples = 5.33 ms at 48 kHz) | PASS after fix |
| Q10 | Parameters `slot_0..slot_15`: `assign_slot` and `apply_slot_writes` are called only by tests; no control, no effect | grep | FAIL, needs a design decision |
| Q11 | Release manifest says `universal`; the binaries are arm64 only | lipo; package-release-macos.sh | FAIL, needs a decision |
| Q12 | Release notes in package-release-macos.sh still say oversampling adds 2/3 samples; now 12/14 | script, chain tests | FAIL, fix with the release notes |
| Q13 | Display rules: gain knobs move in 0.1 dB, not whole dB; header buttons use 7.4 to 7.5 pt text (minimum 8) | editor-vu.png, source | FAIL, not changed |
| Q14 | VST3 class-ID catalog: 230 of 1593 entries in the old plugin_cache.json (file not written by this code) | script | FAIL on a stale file, open since 2026-11-24 |

## Skipped (not PASS)

- REAPER and any DAW: other sessions were running REAPER and the installed release in `/Library/Audio/Plug-Ins` shadows a test build.
- auval (needs installation), AAX validator and Pro Tools (needs signing), legacy RTAS/TDM.
- Meter ballistics through the editor in a live host; PPM ballistics rely on the SDK's tests. Meters hold their last value if a host stops calling process.
- Meter numeric readouts (none drawn). Performance and frame benchmark of the editor. Listening. Quiet-machine CPU and bench baseline.
- `plugin_sandbox`. Autogain and Delta mode: no change in scope.

Release gate: NOT met.
