# Scope ledger: delta QA for legacy compatibility

Project: OpenGridder (31d7c9f) and OpenGridder-Legacy-Wrappers (b3e7f7c + uncommitted test fix). Date: 2026-11-27.
Builds: release, universal (arm64 + x86_64), macOS 11.0, unsigned. Nothing installed or pushed.
Autogain and Delta mode: no change in scope. Host: Pro Tools and the installed server were running and left alone.

| ID | Item | Evidence | Status |
|---|---|---|---|
| L1 | C client sends the access token; refused without it | c-selftest*.log, c-wire.log | verified (native) |
| L2 | C client builds for ppc and i386 (Leopard toolchain, 0 warnings) | c-client-*.log | verified build only; not run |
| L3 | C client processes audio through AULowpass on the new server (RMS 0.014392, dry 0.176777) | c-lowpass.log | verified |
| L4 | Rust client: audio, editor, load, 2x/4x, reorder, bypass, preset, unload | rust-client-live.log, rust-client-chain.log (scratch test) | verified on the current Rust compiler |
| L5 | Oversampling keeps rate-dependent parameters | cargo-test-release.log, rust-client-chain.log | verified |
| L6 | Clippy, workspace release tests (192 passed, 2 ignored) | cargo-*.log | verified |
| L7 | Plug-in full tier: lint, clippy, test, soak, fuzz, bench | test-plugin.txt | verified |
| L8 | VST3 validator 47/47; CLAP 37 passed, 7 skipped; LV2 0 errors; AAX Validator 6/6 (warnings: slot parameters not in default page table, many discrete steps) | *-validator.log, aax/ | verified |
| L9 | VST3 class IDs in server-bundle-cache.json: 2036 entries, 0 invalid | vst3-catalog.txt | verified |
| L10 | Rust client library tests: race on OPENGRIDDER_SERVER between test threads. FIXED in the test guard; 20 runs without it | rust-client-flaky.log, rust-client-after-fix.log | fixed, uncommitted |
| L11 | Rust client: 3 tests need the missing pt10-rtas-grok workspace; 2 use removed server options | rust-client-after-fix.log | unverified |
| L12 | Rust 1.41 build of the client: this Mac's linker cannot link its libraries (also with -ld_classic). Only the new guard code was type-checked with 1.41 | rust-client-1.41.log, rust-1.41-guard.log | unverified |

## Skipped (not PASS)

REAPER/OpenGrid9 host suite and auval (the installed release in /Library shadows a test build). Pro Tools, RTAS and TDM on old hardware. GUI coverage, screenshots and performance (no GUI change in these commits). Listening. Windows and Linux.

Release gate: NOT met.
