//! TS-1: the conformance kit on this plugin. Debug builds run Options::quick() (the Stop hook);
//! release builds run every rate and block size (the commit tester).

use og_plugin::AudioGridder;
use openplugin::testing::{Options, conformance};

openplugin::testing::install_allocator!();

/// What this plug-in really does (ST-1, ST-7):
/// - input and output gain add up to +48 dB (251x) on a +/-1 test signal;
/// - the latency profile parameter changes `latency()`.
fn describe(options: Options) -> Options {
    Options { max_output: 512.0, latency_depends_on_params: true, ..options }
}

#[test]
fn conforms() {
    let options = if cfg!(debug_assertions) { Options::quick() } else { Options::default() };
    conformance(AudioGridder::default, describe(options)).assert_pass();
}
