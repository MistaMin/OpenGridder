//! The whole insert as one OpenPluginSDK `Plugin`: the console processor, the connection to
//! the server and the automation slots. The SDK's CLAP, LV2 and shell entries export this, on
//! macOS, Windows and Linux. (The macOS AU, VST3 and AAX shells in `og-formats` do the same
//! job through their own bridge, for the Cocoa editor.)

use crate::live::{LiveAudio, LiveController};
use crate::{AudioGridder, CONSOLE_PARAMS};
use og_protocol::{HandshakeRequest, PositionInfo};
use openplugin::prelude::*;
use std::sync::Mutex;
use std::time::Duration;

const MAX_BLOCK: usize = 8192;

pub struct NetworkInsert {
    plugin: AudioGridder,
    live: Mutex<LiveAudio>,
    control: LiveController,
    scratch: Vec<Vec<f32>>,
    position: PositionInfo,
    offline: bool,
    /// Format of the open connection: rate, block, channels.
    connected_format: (u32, usize, usize),
    format: (u32, usize, usize),
    notifier: Option<openplugin::core::HostNotifier>,
    seen_names: u64,
}

impl Default for NetworkInsert {
    fn default() -> Self {
        let (live, control) = LiveAudio::new();
        control.name_parameters();
        Self {
            plugin: AudioGridder::new(),
            live: Mutex::new(live),
            control,
            scratch: vec![vec![0.0; MAX_BLOCK]; 2],
            position: PositionInfo::default(),
            offline: false,
            connected_format: (0, 0, 0),
            format: (48_000f32.to_bits(), 512, 2),
            notifier: None,
            seen_names: 0,
        }
    }
}

impl NetworkInsert {
    /// `OG_SERVER` (`host:port`) wins over the server saved in the session.
    fn endpoint(&self) -> String {
        std::env::var("OG_SERVER").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| self.plugin.active_server().to_string())
    }

    fn connect(&mut self) {
        let (rate, frames, channels) = self.format;
        self.connected_format = self.format;
        self.control.connect(
            &self.endpoint(),
            HandshakeRequest {
                sample_rate: f64::from(f32::from_bits(rate)),
                samples_per_block: frames as i32,
                channels_in: channels as i32,
                channels_out: channels as i32,
                ..Default::default()
            },
        );
    }

    /// The controller, for an editor or a test.
    pub fn control(&self) -> &LiveController {
        &self.control
    }
}

impl Plugin for NetworkInsert {
    fn info(&self) -> &'static PluginInfo {
        self.control.named_info().unwrap_or_else(|| self.plugin.info())
    }

    fn prepare(&mut self, sample_rate: f32, max_block: usize, channels: usize) {
        self.plugin.prepare(sample_rate, max_block, channels);
        self.format = (sample_rate.to_bits(), max_block.clamp(1, MAX_BLOCK), channels.clamp(1, 2));
        if !self.control.connected() || self.format != self.connected_format {
            self.connect();
        }
    }

    fn reset(&mut self) {
        self.plugin.reset();
    }

    fn set_param(&mut self, id: &str, value: f32) -> bool {
        let before = self.plugin.param(id);
        let known = self.plugin.set_param(id, value);
        // Only a change is automation: hosts also repeat every value they hold.
        if let (Some(slot), Some(now)) = (crate::slot_index(id), self.plugin.param(id)) {
            if before != Some(now) {
                self.control.host_write(slot, now);
            }
        }
        known
    }

    fn param(&self, id: &str) -> Option<f32> {
        self.plugin.param(id)
    }

    fn process(&mut self, io: &mut [&mut [f32]], frames: usize) {
        let channels = io.len().min(2);
        let frames = io.iter().take(channels).map(|c| c.len()).min().unwrap_or(0).min(frames).min(MAX_BLOCK);
        if channels == 0 || frames == 0 {
            return;
        }
        // Only this thread takes the lock; it exists to keep the type `Sync`.
        let Ok(live) = self.live.get_mut() else { return };
        // Values the server changed: keep them, and tell the host to read them again.
        let mut changed = false;
        while let Some((slot, value)) = self.control.try_take_slot_value() {
            self.plugin.note_slot_value(usize::from(slot), value);
            changed = true;
        }
        let names = self.control.lane_revision();
        if changed || names != self.seen_names {
            self.seen_names = names;
            if let Some(notifier) = &self.notifier {
                notifier.param_info_changed();
            }
        }
        for (scratch, input) in self.scratch.iter_mut().zip(io.iter()).take(channels) {
            scratch[..frames].copy_from_slice(&input[..frames]);
        }
        // A failed offline block cannot be reported through this interface; the controller
        // keeps the error text.
        live.process(&mut self.plugin, &mut self.scratch[..channels], frames, self.position, self.offline);
        for (output, scratch) in io.iter_mut().zip(&self.scratch).take(channels) {
            output[..frames].copy_from_slice(&scratch[..frames]);
        }
    }

    fn latency(&self) -> usize {
        self.plugin.latency()
    }

    fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    fn set_transport(&mut self, transport: &Transport) {
        self.position = PositionInfo {
            bpm: transport.tempo,
            time_sig_numerator: transport.numerator as i32,
            time_sig_denominator: transport.denominator as i32,
            time_in_samples: transport.sample_pos,
            time_in_seconds: transport.seconds,
            ppq_position: transport.quarter_notes,
            playing: transport.playing,
            recording: transport.recording,
            looping: false,
        };
    }

    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        self.plugin.midi(offset, msg);
    }

    fn set_host_notifier(&mut self, notifier: openplugin::core::HostNotifier) {
        self.notifier = Some(notifier);
    }

    /// The class id of the macOS VST3, so a session opens on every platform.
    fn vst3_ids(&self) -> Option<openplugin::core::Vst3Ids> {
        Some(openplugin::core::Vst3Ids {
            processor: [0xA1, 0x1D, 0x0A, 0x6D, 0x6E, 0x72, 0x00, 0x01, 0x8F, 0x3C, 0x4B, 0x21, 0xC0, 0xFF, 0xEE, 0x01],
            controller: None,
        })
    }

    fn lv2_uri(&self) -> Option<&'static str> {
        Some("https://opengrid.studio/plugins/audiogridder")
    }

    fn save_state(&mut self) -> Option<Vec<u8>> {
        self.control.sync_settings(Duration::from_secs(3));
        if let Some(chain) = self.control.with_info(|info| info.chain.clone()) {
            self.plugin.set_loaded_plugins(chain.iter().map(Into::into).collect());
        }
        self.plugin.save_state()
    }

    fn load_state(&mut self, data: &[u8]) -> bool {
        if !self.plugin.load_state(data) {
            return false;
        }
        self.control.restore(self.plugin.loaded_plugins().iter().map(Into::into).collect());
        self.connect();
        true
    }
}

const _: () = assert!(CONSOLE_PARAMS < crate::AUTOMATION_SLOTS);

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn the_sdk_insert_reaches_a_server_names_its_slots_and_automates_them() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || og_server::serve_worker(listener));
        let mut insert = NetworkInsert::default();
        let state = format!(
            r#"{{"version":7,"latencyProfile":3,"activeServer":"127.0.0.1:{port}","loadedPlugins":[["Builtin-gain","Builtin-gain","6",null,[],false,"Stereo",0]]}}"#
        );
        insert.prepare(48_000.0, 64, 2);
        assert!(insert.load_state(state.as_bytes()));
        let limit = Instant::now() + Duration::from_secs(10);
        while (!insert.control.connected() || insert.control.lane_revision() == 0) && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(insert.control.connected(), "{:?}", insert.control.with_info(|i| i.error.clone()));
        let slot = &insert.info().params[CONSOLE_PARAMS];
        assert_eq!((slot.id, slot.name), ("slot_0", "OpenGridder Host Gain: Gain"));
        insert.set_offline(true);
        let render = |insert: &mut NetworkInsert| {
            let mut io = vec![vec![1.0f32; 64]; 2];
            for _ in 0..40 {
                io.iter_mut().for_each(|c| c.fill(1.0));
                insert.process(&mut ChannelsMut::new(&mut io), 64);
            }
            io[0][63]
        };
        let loud = render(&mut insert);
        assert!((loud - 10f32.powf(6.0 / 20.0)).abs() < 1.0e-4, "restored gain {loud}");
        insert.set_param("slot_0", 0.375); // -6 dB
        let quiet = render(&mut insert);
        assert!((quiet - 10f32.powf(-6.0 / 20.0)).abs() < 1.0e-4, "automated gain {quiet}");
        let saved = insert.save_state().unwrap();
        assert!(String::from_utf8(saved.clone()).unwrap().contains("Builtin-gain"));
        // A save with no audio block after the change must still hold it.
        let settings = |bytes: &[u8]| serde_json::from_slice::<serde_json::Value>(bytes).unwrap()["loadedPlugins"][0][2].clone();
        insert.set_param("slot_0", 0.25);
        let immediate = settings(&insert.save_state().unwrap());
        assert_ne!(immediate, settings(&saved), "the change was not saved");
        render(&mut insert);
        assert_eq!(immediate, settings(&insert.save_state().unwrap()));
    }
}
