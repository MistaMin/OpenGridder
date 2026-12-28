# Scope ledger: OpenPluginSDK 1.0.0-beta port, VuIec meter, MinPhaseHalfband oversampling

Project: OpenGridder   Branch: openplugin-1.0   Commit: 976f627 + uncommitted (meter, oversampling, tests)   Date: 2026-11-24   Agent: Claude Code
Scope (user): port to SDK `2510303`; replace the deprecated `VuMeter` and `Oversampler2x` with the SDK's `VuIec` and `MinPhaseHalfband`.
Headless only: no REAPER, no installed bundles, no screenshots. This is NOT the release QA.

| ID | Item | Code | Test | Evidence | Status |
|---|---|---|---|---|---|
| S1 | Workspace builds against SDK 2510303 with `--locked`; release server builds | Cargo.toml, crates/* | cargo check / build --release --locked | cargo-build-release-server.log | PASS |
| S2 | Plug-in `process` takes channel slices; all callers and tests adapted | og-plugin, og-server, og-formats | workspace lib tests + og-plugin tests | cargo-test-lib.log, cargo-test-og-plugin-tests.log | PASS (the HybridEQ LV2 failure is fixed, see failure 1) |
| S3 | VU needle: spec IEC 60268-17 (99 % in 300 ms, overshoot 1 to 1.5 %, sine reads RMS) | og-plugin `VuIec` | `tests/meter_ballistics.rs` | measured below | PASS |
| S4 | VU calibration: 0.5 amplitude sine = -9.031 dB, 100 Hz / 1 kHz / 10 kHz, 44.1 / 48 / 96 kHz, tolerance 0.25 dB | same | same | worst error 0.045 dB (10 kHz, 48 kHz) | PASS |
| S5 | VU rise: 99 % at 300.4 / 301.3 / 300.7 ms (44.1 / 48 / 96 kHz, tolerance 20 ms); overshoot 1.29 % (0.8 to 1.8) | same | same | cargo-test-og-plugin-tests.log | PASS |
| S6 | VU fall: to 1 % of reading in 301 ms at 48 kHz (250 to 400 ms); digital silence reads the -100 dB floor; no NaN | same | same | same | PASS |
| S7 | VU stereo independence (loud left, silent right stays -100) and 8.0 amplitude input stays finite and below +20 dB | same | same | same | PASS |
| S8 | Oversampling x2 and x4: passband flat within 0.1 dB at 100 Hz to 18 kHz, 44.1 / 48 / 96 kHz (measured worst 0.010 dB); image of a 10 kHz tone below -90 dB (measured -103.6 to -104.3 dB, design 100 dB); latency 12 samples (x2) and 14 (x4), same at every rate, identical between calls | og-server `chain.rs` `halfband` | `chain::tests::oversampling_*` | cargo-test-lib.log | PASS |
| S9 | Existing oversampling feature tests (impulse, reported latency, finite output) | chain.rs | feature_tests, og-plugin drive tests | cargo-test-lib.log | PASS |
| S10 | LV2 control-port parameters: a plug-in with no `patch:writable` properties lists its control input ports; test hosts HybridEQ 2.0.0 (51 ports), changes the next block | `host.cpp` `open_lv2`, `set_param` | `feature_tests::lv2_effect_is_not_a_copy_of_the_input`; release run of the full workspace | cargo-test-release-after-lv2-fix.log | PASS (headless; no REAPER) |
| S11 | Release configuration: `cargo build --release --locked`, `cargo test --release` (skipping `plugin_sandbox`) | workspace | cargo | cargo-test-release-after-lv2-fix.log | PASS, 0 failed |
| S12 | VST3 class-ID catalog check on `~/Library/Application Support/OpenGridder/plugin_cache.json` | none in this repo | the skill's script | below | FAIL on the file, 230 of 1593 entries; file not written by this code (see exceptions) |

## Failures found during this run

1. `lv2_effect_is_not_a_copy_of_the_input` FAILED: "LV2 effect `HybridEQ` published no parameters". Cause (confirmed): the native
   host (`crates/og-server/native/host.cpp`, `open_lv2`) listed only `patch:writable` properties. HybridEQ 2.0.0 (reinstalled
   2026-11-23) exposes 51 plain control input ports and no patch properties, so the host published none. The plug-in itself
   loads and instantiates (checked with a lilv probe). FIXED: when a plug-in has no patch:writable properties, its control
   input ports become parameters (`enabled` and `freeWheeling` stay host-driven); `set_param` writes the port value directly.
   Evidence: `cargo-test-lib-after-lv2-fix.log` (og-server 61 of 61 pass).
2. My first stopband test was wrong, not the filter: a 21.6 kHz tone below the base Nyquist rightly passes a round trip, and a
   rectangular-window DFT leaked the tone into the image bin (read -76 dB). The check now measures the image with a Hann window
   (-103.6 dB, matching the 100 dB design) and the limit is -90 dB, tighter than the first draft.

## Exceptions and skipped (not PASS)

- NEW: the meter and oversampler change sound and timing (VuMeter was a 300 ms one-pole with no overshoot and 1.4 s to 99 %; the
  min-phase half-band has a different phase and latency than the old filter). Accepted by the user; nobody listened to it.
- SKIPPED: numeric readouts of the meters. The editor draws needles only; per the skill the readout behaviour is asked first. Not asked, not tested.
- SKIPPED: REAPER suite, auval, VST3/CLAP/AAX validators, installed bundles, GUI screenshots (the faceplate now uses style codes
  `Navy`, `Brit`, `Bk` and `Color::BLUE/RED/GREEN`; it may look different), state round trip in a host, performance and frame
  benchmark, Pro Tools, legacy RTAS/TDM.
- SKIPPED: oversampling in a host. The 2x/4x path was only measured through `oversampled_identity` and the chain unit tests.
- SKIPPED: `plugin_sandbox` and `sandbox_chain` (need a quiet machine, see the 2026-11-17 ledger).

- NEW: S12. The cache file dates from 2026-11-07 and nothing under `crates/` references `plugin_cache` (grep). The current native
  catalog ids are `vst3:<bundle path>`, not class IDs. The 230 bad entries (for example `com.sonnox.oxfordeq`) are the known
  2026-10-29 case from the older AudioGridder scanner. NOT fixed here and NOT passed: the file is stale and the check does not
  cover this server's own catalog; it needs a decision (delete the old cache, or test the scanner that writes it).
- SKIPPED in the release run: `plugin_sandbox` (needs a quiet machine; `sandbox_chain` and `sandbox_modes` did run and pass).

## Result

Port, meter and oversampling: S1 to S11 pass; S12 (stale cache outside this build) is open. The HybridEQ LV2 failure was a real host gap and is fixed.
Release gate: NOT met. Host, GUI, validator and listening checks have no evidence.

## 2026-11-26: SDK bumped to 19fac89

openplugin `2510303` -> `19fac89` (SDK main); `goodlookindri-shell` now comes from the SDK tree, not the GoodLookinDri v0.2.1 tag.
No source changes. `cargo build --release --workspace`: ok. `cargo test --workspace --locked --release -- --skip plugin_sandbox`:
175 passed, 0 failed. DSP Engineering Tool quick tier in og-plugin: T-LINT pass, T-CONF-QUICK skipped (no tests/conformance.rs).
SKIPPED: hosts, editor appearance (the new GoodLookin DRI has semibold text), listening. Earlier rows were measured on 2510303.

## 2026-11-26: DSP Engineering Tool full tier (og-plugin)

First run: T-CLIPPY FAILED (about 80 findings in og-protocol, og-plugin, og-server, og-formats, og-legacy). Fixed; `clippy.toml`
sets msrv 1.87. Exceptions, each an `allow` with its reason at the site: FFI field names, wire-message tuple types and argument
lists, `Vec<Box<Packet>>`, index loops over parallel buffers, blacklist `lines().flatten()`, `Transport` non_exhaustive,
repeated `#[link]` attribute. Dead code removed (og-formats helpers and unused `Facts` fields, two unused chain methods).
Second run: T-LINT, T-CLIPPY, T-TEST pass; T-SOAK, T-FUZZ, T-BENCH SKIPPED (no tests/soak.rs, no bench baseline);
conformance not covered (no tests/conformance.rs). `cargo clippy --workspace --all-targets -- -D warnings` clean; release
workspace tests 175 passed, 0 failed (`plugin_sandbox` skipped). Logs: `test-plugin-logs/`.

## 2026-11-26: conformance, host behaviour, soak, fuzz and bench added to og-plugin

First run: T-TEST, T-SOAK, T-FUZZ FAILED. Fixed: NaN/infinity kept in delay and drive state (input and server samples are now
cleaned); subnormal output and decaying drive state (flushed). Test options set to what the plug-in does, both NEW:
`max_output` 512 (default 64; the two gains add up to +48 dB on a +/-1 signal) and `latency_depends_on_params` (latency profile).
Second run: T-LINT, T-CLIPPY, T-TEST, T-FUZZ, T-BENCH pass. T-SOAK FAILS (seed 1: peak 927 > 512). OPEN BUG, not excused:
drive quality 0 (the default, ADAA residual in `drive.rs`) overshoots. Noise at drive 10 through the drive stage alone peaks at
4.9 / 8.5 / 31 / 118 for input levels 0.5 / 1 / 4 / 15.8; quality 1 and 2 stay at or below 2.2. Needs a decision (changes sound).
`bench/baseline.json` is PROVISIONAL: taken at load average 30 to 40 on 10 cores; retake on a quiet machine before relying on it.

## 2026-11-26: drive stage on fitted-slope Hann-B1 ADAA at 1x, 2x and 4x (closes the open drive bug)

User request. New `adaa.rs` (ported from OpenClipMultiband `shaper.rs`); `ResidualAdaa` removed; quality latencies 1 / 21 / 31
samples (were 0 / 20 / 30), removed from the wet/dry alignment, host latency unchanged. Full tier: all 6 rows pass, none
skipped; workspace release tests 181 passed, 0 failed (`plugin_sandbox` skipped). NOT done: listening, host, quiet-machine
CPU and bench baseline. Probe: five tones 1.23 to 9.97 kHz at 0.5, alias power re fundamental; noise peak at input 15.8, drive 10.

Before (c = character, q = quality):
```
c0 q0 alias(dBc) drive0.5/3/10: -76.0 -47.4 -28.5 | small-signal dB re 1k at 10k/15k/18k: 0.00 -0.00 0.00 | noise peak 117.71
c0 q1 alias(dBc) drive0.5/3/10: -118.3 -84.0 -55.1 | small-signal dB re 1k at 10k/15k/18k: -0.00 0.00 -1.00 | noise peak 1.64
c0 q2 alias(dBc) drive0.5/3/10: -118.9 -98.9 -69.4 | small-signal dB re 1k at 10k/15k/18k: -0.00 0.00 -1.00 | noise peak 1.60
c1 q0 alias(dBc) drive0.5/3/10: -46.3 -35.1 -27.7 | small-signal dB re 1k at 10k/15k/18k: 0.00 0.01 0.01 | noise peak 110.59
c1 q1 alias(dBc) drive0.5/3/10: -66.9 -56.1 -44.6 | small-signal dB re 1k at 10k/15k/18k: -0.00 0.00 -1.00 | noise peak 2.21
c1 q2 alias(dBc) drive0.5/3/10: -81.4 -71.0 -59.6 | small-signal dB re 1k at 10k/15k/18k: -0.00 0.00 -1.00 | noise peak 2.21
c2 q0 alias(dBc) drive0.5/3/10: -75.0 -47.4 -28.3 | small-signal dB re 1k at 10k/15k/18k: -0.13 -0.13 -0.13 | noise peak 117.25
c2 q1 alias(dBc) drive0.5/3/10: -113.2 -82.7 -54.8 | small-signal dB re 1k at 10k/15k/18k: -0.13 -0.13 -1.14 | noise peak 1.67
c2 q2 alias(dBc) drive0.5/3/10: -112.7 -97.2 -69.0 | small-signal dB re 1k at 10k/15k/18k: -0.13 -0.13 -1.14 | noise peak 1.66
```
After:
```
c0 q0 alias(dBc) drive0.5/3/10: -97.3 -71.7 -44.5 | small-signal dB re 1k at 10k/15k/18k: 0.00 0.00 0.00 | noise peak 1.79
c0 q1 alias(dBc) drive0.5/3/10: -122.6 -95.2 -67.4 | small-signal dB re 1k at 10k/15k/18k: -0.00 0.00 -1.00 | noise peak 1.74
c0 q2 alias(dBc) drive0.5/3/10: -119.7 -99.8 -79.4 | small-signal dB re 1k at 10k/15k/18k: -0.00 0.00 -1.00 | noise peak 1.64
c1 q0 alias(dBc) drive0.5/3/10: -60.9 -51.9 -43.5 | small-signal dB re 1k at 10k/15k/18k: 0.00 0.00 0.00 | noise peak 2.38
c1 q1 alias(dBc) drive0.5/3/10: -83.4 -73.2 -62.5 | small-signal dB re 1k at 10k/15k/18k: -0.00 0.01 -1.00 | noise peak 2.36
c1 q2 alias(dBc) drive0.5/3/10: -92.7 -82.8 -72.0 | small-signal dB re 1k at 10k/15k/18k: -0.00 0.00 -1.00 | noise peak 2.21
c2 q0 alias(dBc) drive0.5/3/10: -90.8 -69.6 -44.3 | small-signal dB re 1k at 10k/15k/18k: -0.13 -0.13 -0.13 | noise peak 1.86
c2 q1 alias(dBc) drive0.5/3/10: -114.8 -93.1 -67.1 | small-signal dB re 1k at 10k/15k/18k: -0.13 -0.13 -1.14 | noise peak 1.78
c2 q2 alias(dBc) drive0.5/3/10: -114.9 -98.1 -79.1 | small-signal dB re 1k at 10k/15k/18k: -0.13 -0.13 -1.14 | noise peak 1.68
```
CPU, ns per sample per channel, best of 7, machine heavily loaded: q0 28 -> 54, q1 81 -> 175, q2 265 -> 446.
