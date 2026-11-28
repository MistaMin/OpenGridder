//! AudioGridder host for protocol v13.
//!
//! The worker hosts a builtin gain plus scanned AudioUnit, LV2, and VST3
//! plug-ins. Socket reads and writes stay in the worker. The insert's audio
//! callback does not touch a socket.
//!
//! One socket: the handshake answer carries the listen port, and the same
//! connection carries the audio block. Four sockets wait until a screen
//! exists. The handshake does not set the OpenGridder `STATE_ACK` flag.

mod chain;
mod channels;
mod clipboard;
mod screen;
pub mod ui;
pub mod bundle_scan;
mod cpu;
pub mod host;
mod native;
pub mod menu;
pub mod scanner;
pub mod mdns;
pub mod vst2;
mod worker;

pub use worker::{restart_requested, sandbox_chain_child, sandbox_plugin_child, serve_chain, serve_clients, serve_plugin, serve_worker};

#[cfg(test)]
mod feature_tests;

use og_protocol::{HandshakeRequest, PositionInfo, PROTOCOL_VERSION};
use openplugin::prelude::*;

/// Release version (the VERSION file), stamped at build time.
pub const VERSION: &str = env!("OG_VERSION");
/// Commit count of the build's HEAD.
pub const BUILD_NUMBER: &str = env!("OG_BUILD_NUMBER");
/// Short commit hash, "+dirty" when built with uncommitted changes.
pub const GIT_COMMIT: &str = env!("OG_GIT_COMMIT");
/// Local time the build ran.
pub const BUILD_DATE: &str = env!("OG_BUILD_DATE");

/// "0.3.0-alpha build 16 (a44b7bb) 2026-11-08 15:42 CET"
pub fn build_label() -> String {
    format!("{VERSION} build {BUILD_NUMBER} ({GIT_COMMIT}) {BUILD_DATE}")
}

static GAIN_PARAMS: [ParamInfo; 1] = [ParamInfo::new("gain", "Gain", -24.0, 24.0, 0.0, Unit::Db)];

static GAIN_INFO: PluginInfo = PluginInfo::new(
    "com.opengrid.audiogridder.hostgain",
    "OpenGridder Host Gain",
    "OpenGrid",
    VERSION,
    Category::Utility,
    &GAIN_PARAMS,
)
.with_url("https://opengrid.studio")
.with_email("contact@mistamin.com");

/// Builtin gain the alpha host can run. Not a substitute for a plugin scanner.
pub struct HostedGain {
    gain_db: f32,
    linear: f32,
    transport: Transport,
}

impl Default for HostedGain {
    fn default() -> Self {
        Self::new()
    }
}

impl HostedGain {
    pub fn new() -> Self {
        Self {
            gain_db: 0.0,
            linear: 1.0,
            transport: Transport::default(),
        }
    }

    pub fn set_gain_db(&mut self, db: f32) {
        let db = if db.is_nan() { 0.0 } else { db.clamp(-24.0, 24.0) };
        self.gain_db = db;
        self.linear = if db.abs() < 1.0e-6 { 1.0 } else { 10.0f32.powf(db / 20.0) };
    }

    pub fn gain_db(&self) -> f32 {
        self.gain_db
    }

    /// 0 dB is exactly 1.0. Other gains use an f64 power, not the f32 coefficient.
    pub fn linear_f64(&self) -> f64 {
        if self.gain_db.abs() < 1.0e-6 {
            1.0
        } else {
            10.0f64.powf(f64::from(self.gain_db) / 20.0)
        }
    }

    pub fn transport(&self) -> Transport {
        self.transport
    }
}

impl Plugin for HostedGain {
    fn info(&self) -> &'static PluginInfo {
        &GAIN_INFO
    }

    fn prepare(&mut self, _sample_rate: f32, _max_block: usize, _channels: usize) {}

    fn reset(&mut self) {}

    fn set_param(&mut self, id: &str, value: f32) -> bool {
        if id != "gain" {
            return false;
        }
        self.set_gain_db(value);
        true
    }

    fn param(&self, id: &str) -> Option<f32> {
        (id == "gain").then_some(self.gain_db)
    }

    fn process(&mut self, io: &mut [&mut [f32]], frames: usize) {
        let linear = self.linear;
        for channel in io.iter_mut() {
            let count = frames.min(channel.len());
            for sample in &mut channel[..count] {
                *sample *= linear;
            }
        }
    }

    fn set_transport(&mut self, transport: &Transport) {
        self.transport = *transport;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    Version,
    Sidechain,
    Channels,
    Rate,
    Block,
    Double,
    AudioShape,
    Token,
}

static REQUIRED_TOKEN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// Make every handshake carry `token`. `main` calls this; tests and sandbox children do not,
/// because the parent already checked the client.
pub fn require_token(token: u64) {
    let _ = REQUIRED_TOKEN.set(token);
}

pub fn validate_handshake(req: &HandshakeRequest) -> Result<(), RejectReason> {
    if REQUIRED_TOKEN.get().is_some_and(|token| *token != req.token) {
        return Err(RejectReason::Token);
    }
    if req.version != PROTOCOL_VERSION {
        return Err(RejectReason::Version);
    }
    if req.channels_sc < 0 || req.channels_sc > 8 {
        return Err(RejectReason::Sidechain);
    }
    if req.channels_in < 0 || req.channels_in > 64 || req.channels_out <= 0 || req.channels_out > 64 {
        return Err(RejectReason::Channels);
    }
    if !req.sample_rate.is_finite() || !(8_000.0..=192_000.0).contains(&req.sample_rate) {
        return Err(RejectReason::Rate);
    }
    if !(1..=8192).contains(&req.samples_per_block) {
        return Err(RejectReason::Block);
    }
    Ok(())
}

pub(crate) fn transport_from(position: &PositionInfo) -> Transport {
    let mut transport = Transport::default();
    transport.playing = position.playing;
    transport.recording = position.recording;
    transport.tempo = position.bpm;
    transport.numerator = position.time_sig_numerator.max(0) as u32;
    transport.denominator = position.time_sig_denominator.max(0) as u32;
    transport.sample_pos = position.time_in_samples;
    transport.seconds = position.time_in_seconds;
    transport.quarter_notes = position.ppq_position;
    transport
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;
    const IO_TIMEOUT: Duration = Duration::from_secs(2);
    use og_protocol::{HandshakeResponse, PROTOCOL_VERSION};
    use std::net::TcpStream;
    use std::thread;

    fn expected_linear(db: f32) -> f32 {
        10.0f32.powf(db / 20.0)
    }

    #[test]
    fn hosted_gain_is_minus_6_db() {
        let mut plugin = HostedGain::new();
        plugin.set_gain_db(-6.0);
        plugin.prepare(48_000.0, 64, 1);
        let mut io = vec![vec![1.0f32; 8]];
        plugin.process(&mut ChannelsMut::new(&mut io), 8);
        let expected = expected_linear(-6.0);
        assert!((io[0][0] - expected).abs() < 1.0e-6, "{} vs {expected}", io[0][0]);
        assert!((plugin.gain_db() + 6.0).abs() < 1.0e-6);
    }

    fn handshake(channels: i32, sidechain: i32) -> HandshakeRequest {
        HandshakeRequest {
            channels_in: channels,
            channels_out: channels,
            channels_sc: sidechain,
            samples_per_block: 64,
            ..HandshakeRequest::default()
        }
    }

    #[test]
    fn the_handshake_moves_the_client_to_a_worker_port() {
        // Handshake answer moves client to a distinct worker port (answer.port != listen_port).
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let listen_port = listener.local_addr().unwrap().port();
            let _server = thread::spawn(move || serve_clients(listener));

            let mut stream = TcpStream::connect(("127.0.0.1", listen_port)).unwrap();
            stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
            stream.set_write_timeout(Some(IO_TIMEOUT)).unwrap();
            stream.write_all(&handshake(2, 0).to_bytes()).unwrap();
            let mut raw = [0u8; HandshakeResponse::WIRE_SIZE];
            stream.read_exact(&mut raw).unwrap();
            let answer = HandshakeResponse::from_bytes(&raw).unwrap();
            assert_eq!(answer.version, PROTOCOL_VERSION);
            assert_eq!(answer.flags, 0);
            assert_ne!(
                answer.port,
                i32::from(listen_port),
                "worker port mode must assign a distinct ephemeral worker port"
            );
            assert!(answer.port > 0 && answer.port <= i32::from(u16::MAX));
            drop(stream);
        }
    }

    #[test]
    fn an_idle_connection_does_not_block_the_next_client() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let _server = thread::spawn(move || serve_clients(listener));
        // Sends nothing. The old accept loop waited out IO_TIMEOUT (2 s) on this socket.
        let _idle = TcpStream::connect(("127.0.0.1", port)).unwrap();

        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        stream.write_all(&handshake(2, 0).to_bytes()).unwrap();
        let mut raw = [0u8; HandshakeResponse::WIRE_SIZE];
        stream.read_exact(&mut raw).expect("answered while another client sat idle");
    }

    #[test]
    fn sidechain_and_wide_layouts_close_without_an_answer() {
        for (channels, sidechain, reason) in [(2, -1, RejectReason::Sidechain), (128, 0, RejectReason::Channels)] {
            assert_eq!(validate_handshake(&handshake(channels, sidechain)), Err(reason));
            let listener_worker = TcpListener::bind("127.0.0.1:0").unwrap();
            let worker_listen_port = listener_worker.local_addr().unwrap().port();
            let worker_thread = thread::spawn(move || serve_worker(listener_worker));
            let mut worker_stream = TcpStream::connect(("127.0.0.1", worker_listen_port)).unwrap();
            worker_stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
            worker_stream.write_all(&handshake(channels, sidechain).to_bytes()).unwrap();
            let mut raw_worker = [0u8; 8];
            let err_worker = worker_stream.read_exact(&mut raw_worker).unwrap_err();
            assert_eq!(err_worker.kind(), std::io::ErrorKind::UnexpectedEof);
            let worker_res = worker_thread.join().unwrap();
            assert!(worker_res.is_err(), "serve_worker should return error on rejected handshake");
        }
    }
}
