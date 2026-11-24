# Scope ledger: OpenGridder server hardening and access token (delta QA)

Project: OpenGridder   Branch / commit: main / 8227586 + uncommitted tests   Date: 2026-11-17   Agent: Claude Code
Scope was chosen by the user: delta since `v0.1.1-alpha`, no REAPER, plug-in folders and Kimi's run
(`qa/2026-11-13-opengridder-0.1.1-alpha`) left alone. This is NOT the full release QA.

Sources of scope: the audit findings 1-9 of this session; commits c944b51, f36d454, 8227586; legacy wrappers 99eb86a.

| ID | Item | Code | Test | Evidence | Status |
|---|---|---|---|---|---|
| D1 | Handshake needs the server token; wrong, zero, max token dropped with no answer | og-protocol/src/token.rs; og-server/src/lib.rs `validate_handshake` | `tests/access_token.rs`; real Release binary | delta_checks.log | PASS |
| D2 | Token file is created on first start, mode 0600, non-zero, kept across restart; `OG_TOKEN` overrides | token.rs | real binary, throwaway HOME | delta_checks.log | PASS |
| D3 | Client sends the token by default (`HandshakeRequest::default`), legacy client too | lib.rs `Default`; legacy wire.rs | protocol round-trip test; legacy `wire` tests (10) | cargo-test-workspace-lib.log; legacy run in session | PASS (legacy not run against a live server) |
| D4 | At most 4096 MIDI events per block, server and client; server stops reading on a bigger count | `MAX_MIDI_EVENTS`; session.rs `read_response_midi` | protocol unit test; 64 MB flood against the real binary (accepted well under the cap) | delta_checks.log | PASS |
| D5 | An idle connection does not block other clients; pending handshakes capped at 64 | worker.rs `serve_loop` | unit test; 20 idle sockets vs real binary (answered in 0 ms) | delta_checks.log | PASS |
| D6 | Chain sandbox: 16 children at most, finished children reaped, no zombies | worker.rs `chain_handshake` | real binary: 20 handshakes -> 16 answered; kill children -> next client answered; 0 zombies | delta_checks.log | PASS |
| D7 | Client parsers survive hostile sizes (screen size near usize::MAX, negative or huge length prefix, burst count) | session.rs `parse_screen`; command.rs `read_length_prefixed`; worker.rs `read_burst` | two new unit tests | cargo-test-workspace-lib.log | PASS |
| D8 | Workspace library tests (CI command `--locked --workspace --lib`) | all | cargo test | cargo-test-workspace-lib.log | PASS after the editor test fix below |
| D9 | Release configuration builds with `--locked` and reports its commit | build.rs | `cargo build --release --locked -p og-server` | cargo-build-release-server.log | PASS (`8227586+dirty`) |
| D10 | `og-formats` library tests compile and pass after the GoodLookinDri pin | og-formats/Cargo.toml | cargo test | cargo-test-workspace-lib.log | PASS |

## Failures found and fixed during this run

1. `editor_is_720_by_420_and_draws_chain_buttons` failed (721.35 x 421.35, control edge 725.66). Cause: the
   faceplate now draws shadow and bevel layers around the 720 x 420 panel; the test measured the largest
   rectangle at the origin and counted the shadow as a control. Product layout is unchanged. Fix: the test
   now looks for the 720 x 420 panel rectangle and measures controls only among the commands drawn after
   the faceplate (`crates/og-plugin/src/lib.rs`). The 721.5 limit for controls is unchanged.
2. My first MIDI check assumed the server closes the socket. It does not: it stops reading and keeps the
   connection half-open (a cloned handle holds it). The check now measures what matters, that the server
   stops reading.

## Exceptions and skipped (not PASS)

- NEW: the faceplate panel is drawn at (0.80, 2.19), so about 0.8 px of its right edge and 2.2 px of its
  bottom edge fall outside the 720 x 420 window, and bevel layers fill the other side. Looks deliberate in the
  library but nobody has looked at a screenshot: SKIPPED (needs the native editor; Kimi's run owns the GUI sweep).
- NEW: after a rejected audio block the server leaves the audio socket half-open, so the client is never told
  the audio channel died. Pre-existing behaviour for every bad frame; not changed.
- NEW: 64 pending handshakes is a hard cap. An attacker who holds 64 idle sockets can still lock out new
  clients (before: one socket did). The token keeps strangers from getting past the handshake, not from
  holding sockets open.
- `plugin_sandbox` and `sandbox_chain` integration tests: not run to a pass. They call `lsof` before connecting,
  and `lsof` took over 2 minutes on this machine under load, past the worker's 2 s accept window. Re-run on a quiet machine.
- SKIPPED: REAPER suite, auval, VST3/CLAP/AAX validators, installed bundles, GUI screenshots, state round trip
  in a host, performance sampling, meter ballistics, build_class manifest check, Pro Tools. All belong to the
  full run (`2026-11-13-opengridder-0.1.1-alpha`, 37 rows still `todo`).
- SKIPPED: legacy RTAS/TDM bundles against the new server (needs the Leopard build machine).

## Result

Delta scope: 10/10 items pass, 20/20 real-binary checks, workspace library tests green.
Release gate: NOT met. The full ledger has no evidence yet.
