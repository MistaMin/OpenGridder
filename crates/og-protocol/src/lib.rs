//! AudioGridder protocol v13, as explicit little-endian bytes.
//!
//! The layout matches the OpenGridder port of Andreas Pohl's AudioGridder
//! structs. Audio frames are not a `sizeof` of a JUCE type.

pub mod command;
pub mod realtime;
pub mod token;

pub const PROTOCOL_VERSION: i32 = 13;
pub const SERVER_PORT: u16 = 54056;

#[derive(Clone, Debug, PartialEq)]
pub struct HandshakeRequest {
    pub version: i32,
    pub channels_in: i32,
    pub channels_out: i32,
    pub channels_sc: i32,
    pub sample_rate: f64,
    pub samples_per_block: i32,
    pub double_precision: bool,
    pub client_id: u64,
    pub flags: u8,
    pub active_channels: u64,
    /// Server secret, see [`token`]. Bytes 56..64.
    pub token: u64,
}

impl Default for HandshakeRequest {
    fn default() -> Self {
        Self {
            version: PROTOCOL_VERSION,
            channels_in: 2,
            channels_out: 2,
            channels_sc: 0,
            sample_rate: 48_000.0,
            samples_per_block: 512,
            double_precision: false,
            client_id: 0,
            flags: 0,
            active_channels: u64::MAX,
            token: token::load(),
        }
    }
}

impl HandshakeRequest {
    pub const WIRE_SIZE: usize = 64;

    pub fn to_bytes(&self) -> [u8; Self::WIRE_SIZE] {
        let mut buf = [0u8; Self::WIRE_SIZE];
        buf[0..4].copy_from_slice(&self.version.to_le_bytes());
        buf[4..8].copy_from_slice(&self.channels_in.to_le_bytes());
        buf[8..12].copy_from_slice(&self.channels_out.to_le_bytes());
        buf[12..16].copy_from_slice(&self.channels_sc.to_le_bytes());
        buf[16..24].copy_from_slice(&self.sample_rate.to_le_bytes());
        buf[24..28].copy_from_slice(&self.samples_per_block.to_le_bytes());
        buf[28] = u8::from(self.double_precision);
        buf[32..40].copy_from_slice(&self.client_id.to_le_bytes());
        buf[40] = self.flags;
        buf[48..56].copy_from_slice(&self.active_channels.to_le_bytes());
        buf[56..64].copy_from_slice(&self.token.to_le_bytes());
        buf
    }

    pub fn from_bytes(buf: &[u8]) -> Option<Self> {
        if buf.len() < Self::WIRE_SIZE {
            return None;
        }
        Some(Self {
            version: i32::from_le_bytes(buf[0..4].try_into().ok()?),
            channels_in: i32::from_le_bytes(buf[4..8].try_into().ok()?),
            channels_out: i32::from_le_bytes(buf[8..12].try_into().ok()?),
            channels_sc: i32::from_le_bytes(buf[12..16].try_into().ok()?),
            sample_rate: f64::from_le_bytes(buf[16..24].try_into().ok()?),
            samples_per_block: i32::from_le_bytes(buf[24..28].try_into().ok()?),
            double_precision: buf[28] != 0,
            client_id: u64::from_le_bytes(buf[32..40].try_into().ok()?),
            flags: buf[40],
            active_channels: u64::from_le_bytes(buf[48..56].try_into().ok()?),
            token: u64::from_le_bytes(buf[56..64].try_into().ok()?),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandshakeResponse {
    pub version: i32,
    pub flags: u32,
    pub port: i32,
}

impl HandshakeResponse {
    pub const WIRE_SIZE: usize = 36;

    pub fn to_bytes(self) -> [u8; Self::WIRE_SIZE] {
        let mut buf = [0u8; Self::WIRE_SIZE];
        buf[0..4].copy_from_slice(&self.version.to_le_bytes());
        buf[4..8].copy_from_slice(&self.flags.to_le_bytes());
        buf[8..12].copy_from_slice(&self.port.to_le_bytes());
        buf
    }

    pub fn from_bytes(buf: &[u8]) -> Option<Self> {
        if buf.len() < Self::WIRE_SIZE {
            return None;
        }
        Some(Self {
            version: i32::from_le_bytes(buf[0..4].try_into().ok()?),
            flags: u32::from_le_bytes(buf[4..8].try_into().ok()?),
            port: i32::from_le_bytes(buf[8..12].try_into().ok()?),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioRequestHeader {
    pub channels: i32,
    pub samples: i32,
    pub channels_requested: i32,
    pub samples_requested: i32,
    pub midi_events: i32,
    pub is_double: bool,
    pub trace_id: [u8; 16],
}

impl AudioRequestHeader {
    pub const WIRE_SIZE: usize = 40;

    pub fn to_bytes(&self) -> [u8; Self::WIRE_SIZE] {
        let mut buf = [0u8; Self::WIRE_SIZE];
        buf[0..4].copy_from_slice(&self.channels.to_le_bytes());
        buf[4..8].copy_from_slice(&self.samples.to_le_bytes());
        buf[8..12].copy_from_slice(&self.channels_requested.to_le_bytes());
        buf[12..16].copy_from_slice(&self.samples_requested.to_le_bytes());
        buf[16..20].copy_from_slice(&self.midi_events.to_le_bytes());
        buf[20] = u8::from(self.is_double);
        buf[21..37].copy_from_slice(&self.trace_id);
        buf
    }

    pub fn from_bytes(buf: &[u8]) -> Option<Self> {
        if buf.len() < Self::WIRE_SIZE {
            return None;
        }
        let mut trace_id = [0u8; 16];
        trace_id.copy_from_slice(&buf[21..37]);
        Some(Self {
            channels: i32::from_le_bytes(buf[0..4].try_into().ok()?),
            samples: i32::from_le_bytes(buf[4..8].try_into().ok()?),
            channels_requested: i32::from_le_bytes(buf[8..12].try_into().ok()?),
            samples_requested: i32::from_le_bytes(buf[12..16].try_into().ok()?),
            midi_events: i32::from_le_bytes(buf[16..20].try_into().ok()?),
            is_double: buf[20] != 0,
            trace_id,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioResponseHeader {
    pub channels: i32,
    pub samples: i32,
    pub midi_events: i32,
    pub latency_samples: i32,
}

impl AudioResponseHeader {
    pub const WIRE_SIZE: usize = 16;

    pub fn to_bytes(self) -> [u8; Self::WIRE_SIZE] {
        let mut buf = [0u8; Self::WIRE_SIZE];
        buf[0..4].copy_from_slice(&self.channels.to_le_bytes());
        buf[4..8].copy_from_slice(&self.samples.to_le_bytes());
        buf[8..12].copy_from_slice(&self.midi_events.to_le_bytes());
        buf[12..16].copy_from_slice(&self.latency_samples.to_le_bytes());
        buf
    }

    pub fn from_bytes(buf: &[u8]) -> Option<Self> {
        if buf.len() < Self::WIRE_SIZE {
            return None;
        }
        Some(Self {
            channels: i32::from_le_bytes(buf[0..4].try_into().ok()?),
            samples: i32::from_le_bytes(buf[4..8].try_into().ok()?),
            midi_events: i32::from_le_bytes(buf[8..12].try_into().ok()?),
            latency_samples: i32::from_le_bytes(buf[12..16].try_into().ok()?),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionInfo {
    pub bpm: f64,
    pub time_sig_numerator: i32,
    pub time_sig_denominator: i32,
    pub time_in_samples: i64,
    pub time_in_seconds: f64,
    pub ppq_position: f64,
    pub playing: bool,
    pub recording: bool,
    pub looping: bool,
}

impl Default for PositionInfo {
    fn default() -> Self {
        Self {
            bpm: 120.0,
            time_sig_numerator: 4,
            time_sig_denominator: 4,
            time_in_samples: 0,
            time_in_seconds: 0.0,
            ppq_position: 0.0,
            playing: false,
            recording: false,
            looping: false,
        }
    }
}

impl PositionInfo {
    pub const WIRE_SIZE: usize = 48;

    pub fn to_bytes(self) -> [u8; Self::WIRE_SIZE] {
        let mut buf = [0u8; Self::WIRE_SIZE];
        buf[0..8].copy_from_slice(&self.bpm.to_le_bytes());
        buf[8..12].copy_from_slice(&self.time_sig_numerator.to_le_bytes());
        buf[12..16].copy_from_slice(&self.time_sig_denominator.to_le_bytes());
        buf[16..24].copy_from_slice(&self.time_in_samples.to_le_bytes());
        buf[24..32].copy_from_slice(&self.time_in_seconds.to_le_bytes());
        buf[32..40].copy_from_slice(&self.ppq_position.to_le_bytes());
        buf[40] = u8::from(self.playing);
        buf[41] = u8::from(self.recording);
        buf[42] = u8::from(self.looping);
        buf
    }

    pub fn from_bytes(buf: &[u8]) -> Option<Self> {
        if buf.len() < Self::WIRE_SIZE {
            return None;
        }
        Some(Self {
            bpm: f64::from_le_bytes(buf[0..8].try_into().ok()?),
            time_sig_numerator: i32::from_le_bytes(buf[8..12].try_into().ok()?),
            time_sig_denominator: i32::from_le_bytes(buf[12..16].try_into().ok()?),
            time_in_samples: i64::from_le_bytes(buf[16..24].try_into().ok()?),
            time_in_seconds: f64::from_le_bytes(buf[24..32].try_into().ok()?),
            ppq_position: f64::from_le_bytes(buf[32..40].try_into().ok()?),
            playing: buf[40] != 0,
            recording: buf[41] != 0,
            looping: buf[42] != 0,
        })
    }
}

/// A parameter change carried in the audio request's event list, so it takes effect on exactly
/// the block it was automated in (offline renders included). It is told apart from MIDI by its
/// length and marker.
pub const PARAM_EVENT_SIZE: usize = 16;
const PARAM_EVENT_MARK: &[u8; 4] = b"OGPV";

pub fn param_event(slot: i32, param: i32, value: f32) -> [u8; PARAM_EVENT_SIZE] {
    let mut bytes = [0u8; PARAM_EVENT_SIZE];
    bytes[0..4].copy_from_slice(PARAM_EVENT_MARK);
    bytes[4..8].copy_from_slice(&slot.to_le_bytes());
    bytes[8..12].copy_from_slice(&param.to_le_bytes());
    bytes[12..16].copy_from_slice(&value.to_le_bytes());
    bytes
}

/// `(slot, param, value)` when `bytes` is a parameter change.
pub fn read_param_event(bytes: &[u8]) -> Option<(i32, i32, f32)> {
    if bytes.len() != PARAM_EVENT_SIZE || &bytes[0..4] != PARAM_EVENT_MARK {
        return None;
    }
    let word = |at: usize| [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
    Some((i32::from_le_bytes(word(4)), i32::from_le_bytes(word(8)), f32::from_le_bytes(word(12))))
}

/// Mono or stereo, 1 to 8192 frames. Double precision and MIDI are legal shapes.
/// The f32 helpers still refuse them because they read 4-byte samples.
/// Most MIDI events one audio block may carry. The server reads them into memory, so this bounds that.
pub const MAX_MIDI_EVENTS: i32 = 4096;

pub fn audio_shape_ok(channels: i32, samples: i32, midi_events: i32, _is_double: bool) -> bool {
    (channels == 1 || channels == 2) && (1..=8192).contains(&samples) && (0..=MAX_MIDI_EVENTS).contains(&midi_events)
}

fn f32_audio_shape(channels: i32, samples: i32, midi_events: i32, is_double: bool) -> bool {
    audio_shape_ok(channels, samples, midi_events, is_double) && midi_events == 0 && !is_double
}

fn write_audio_samples(out: &mut Vec<u8>, channels: &[Vec<f32>]) {
    for channel in channels {
        #[cfg(target_endian = "little")]
        {
            // SAFETY: Every byte of the initialized f32 slice is readable as u8.
            let bytes = unsafe {
                std::slice::from_raw_parts(channel.as_ptr().cast::<u8>(), std::mem::size_of_val(channel.as_slice()))
            };
            out.extend_from_slice(bytes);
        }
        #[cfg(target_endian = "big")]
        for sample in channel {
            out.extend_from_slice(&sample.to_le_bytes());
        }
    }
}

fn read_audio_samples(bytes: &[u8], channels: usize, samples: usize, out: &mut Vec<Vec<f32>>) {
    debug_assert_eq!(bytes.len(), channels * samples * 4);
    out.resize_with(channels, Vec::new);
    for (wire, channel) in bytes.chunks_exact(samples * 4).zip(out) {
        channel.clear();
        channel.reserve_exact(samples);
        #[cfg(target_endian = "little")]
        {
            let spare = &mut channel.spare_capacity_mut()[..samples];
            // SAFETY: The slices are disjoint, the byte copy permits unaligned input,
            // and it initializes every byte of samples valid f32 values.
            unsafe {
                std::ptr::copy_nonoverlapping(wire.as_ptr(), spare.as_mut_ptr().cast::<u8>(), wire.len());
                channel.set_len(samples);
            }
        }
        #[cfg(target_endian = "big")]
        channel.extend(wire.chunks_exact(4).map(|sample| f32::from_le_bytes(sample.try_into().unwrap())));
    }
}

pub fn write_audio_request(channels: &[Vec<f32>], position: &PositionInfo) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    write_audio_request_into(channels, position, &mut out)?;
    Some(out)
}

/// Replaces the request in `out` and allocates only if its capacity is too small.
pub fn write_audio_request_into(channels: &[Vec<f32>], position: &PositionInfo, out: &mut Vec<u8>) -> Option<()> {
    let count = channels.len() as i32;
    let samples = channels.first().map(|c| c.len()).unwrap_or(0) as i32;
    if !f32_audio_shape(count, samples, 0, false) || channels.iter().any(|c| c.len() != samples as usize) {
        return None;
    }
    let header = AudioRequestHeader {
        channels: count,
        samples,
        channels_requested: count,
        samples_requested: samples,
        midi_events: 0,
        is_double: false,
        trace_id: [0; 16],
    };
    out.clear();
    out.reserve_exact(AudioRequestHeader::WIRE_SIZE + channels.len() * samples as usize * 4 + PositionInfo::WIRE_SIZE);
    out.extend_from_slice(&header.to_bytes());
    write_audio_samples(out, channels);
    out.extend_from_slice(&position.to_bytes());
    Some(())
}

pub fn read_audio_request(bytes: &[u8]) -> Option<(AudioRequestHeader, Vec<Vec<f32>>, PositionInfo)> {
    let mut audio = Vec::new();
    let (header, position) = read_audio_request_into(bytes, &mut audio)?;
    Some((header, audio, position))
}

/// Decodes into reusable planes. Keep the channel count fixed and reserve each
/// plane for the largest block to avoid allocations on subsequent calls.
pub fn read_audio_request_into(bytes: &[u8], audio: &mut Vec<Vec<f32>>) -> Option<(AudioRequestHeader, PositionInfo)> {
    let header = AudioRequestHeader::from_bytes(bytes)?;
    if !f32_audio_shape(header.channels, header.samples, header.midi_events, header.is_double) {
        return None;
    }
    let channels = header.channels as usize;
    let samples = header.samples as usize;
    let audio_at = AudioRequestHeader::WIRE_SIZE;
    let pos_at = audio_at + channels * samples * 4;
    let position = PositionInfo::from_bytes(bytes.get(pos_at..)?)?;
    read_audio_samples(&bytes[audio_at..pos_at], channels, samples, audio);
    Some((header, position))
}

pub fn write_audio_response(channels: &[Vec<f32>], latency_samples: i32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    write_audio_response_into(channels, latency_samples, &mut out)?;
    Some(out)
}

/// Replaces the response in `out` and allocates only if its capacity is too small.
pub fn write_audio_response_into(channels: &[Vec<f32>], latency_samples: i32, out: &mut Vec<u8>) -> Option<()> {
    let count = channels.len() as i32;
    let samples = channels.first().map(|c| c.len()).unwrap_or(0) as i32;
    if !f32_audio_shape(count, samples, 0, false) || channels.iter().any(|c| c.len() != samples as usize) {
        return None;
    }
    let header = AudioResponseHeader {
        channels: count,
        samples,
        midi_events: 0,
        latency_samples,
    };
    out.clear();
    out.reserve_exact(AudioResponseHeader::WIRE_SIZE + channels.len() * samples as usize * 4);
    out.extend_from_slice(&header.to_bytes());
    write_audio_samples(out, channels);
    Some(())
}

pub fn read_audio_response(bytes: &[u8]) -> Option<(AudioResponseHeader, Vec<Vec<f32>>)> {
    let mut audio = Vec::new();
    let header = read_audio_response_into(bytes, &mut audio)?;
    Some((header, audio))
}

/// Decodes into reusable planes. Keep the channel count fixed and reserve each
/// plane for the largest block to avoid allocations on subsequent calls.
pub fn read_audio_response_into(bytes: &[u8], audio: &mut Vec<Vec<f32>>) -> Option<AudioResponseHeader> {
    let header = AudioResponseHeader::from_bytes(bytes)?;
    // The MIDI body follows the samples. Callers that only need the audio
    // can stop here. `numMidiEvents` is allowed to be nonzero.
    if !audio_shape_ok(header.channels, header.samples, header.midi_events, false) {
        return None;
    }
    let channels = header.channels as usize;
    let samples = header.samples as usize;
    let audio_at = AudioResponseHeader::WIRE_SIZE;
    let wire = bytes.get(audio_at..audio_at + channels * samples * 4)?;
    read_audio_samples(wire, channels, samples, audio);
    Some(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_keeps_the_v13_offsets() {
        let req = HandshakeRequest {
            client_id: 0x4F47_5253_5431_3231,
            flags: 1,
            channels_sc: 2,
            active_channels: 0x03,
            ..HandshakeRequest::default()
        };
        let bytes = req.to_bytes();
        assert_eq!(bytes.len(), 64);
        assert_eq!(&bytes[0..4], &13i32.to_le_bytes());
        assert_eq!(bytes[28], 0);
        assert_eq!(&bytes[32..40], &req.client_id.to_le_bytes());
        assert_eq!(bytes[40], 1);
        assert_eq!(HandshakeRequest::from_bytes(&bytes), Some(req));

        let resp = HandshakeResponse { version: 13, flags: 2, port: 55056 };
        let raw = resp.to_bytes();
        assert_eq!(raw.len(), 36);
        assert_eq!(HandshakeResponse::from_bytes(&raw), Some(resp));
    }

    #[test]
    fn protocol_codecs_and_wire_offsets_roundtrip() {
        // P49 & P51: HandshakeRequest unused1 (byte 41..48) and unused2 (byte 56..64) stay zero
        let req = HandshakeRequest {
            version: PROTOCOL_VERSION,
            channels_in: 2,
            channels_out: 2,
            channels_sc: 0,
            sample_rate: 48000.0,
            samples_per_block: 512,
            double_precision: false,
            client_id: 0x1234_5678_9ABC_DEF0,
            flags: 0x01,
            active_channels: 0x03,
            token: 0xA1B2_C3D4_E5F6_0718,
        };
        let req_bytes = req.to_bytes();
        assert_eq!(req_bytes.len(), 64);
        // unused1 at byte 41..48
        assert_eq!(&req_bytes[41..48], &[0u8; 7], "P49: unused1 at byte 41..48 must stay zero");
        // OpenGridder's token takes the old unused2 slot at byte 56..64
        assert_eq!(&req_bytes[56..64], &req.token.to_le_bytes(), "token at byte 56..64");

        // P53, P55, P57: HandshakeResponse wire structure
        // flags at byte 4, port at byte 8, 6 unused u32s at bytes 12..36
        let resp_default = HandshakeResponse {
            version: PROTOCOL_VERSION,
            flags: 0, // P53: default server writes 0
            port: 55056,
        };
        let resp_bytes = resp_default.to_bytes();
        assert_eq!(resp_bytes.len(), 36, "P57: response wire size is 36 bytes");
        assert_eq!(&resp_bytes[0..4], &PROTOCOL_VERSION.to_le_bytes(), "version at byte 0");
        assert_eq!(&resp_bytes[4..8], &0u32.to_le_bytes(), "P53: flags at byte 4 is 0");
        assert_eq!(&resp_bytes[8..12], &55056i32.to_le_bytes(), "port at byte 8");
        // P55: RESP_LOCAL_MODE (bit 2) is not set
        assert_eq!(resp_default.flags & command::RESP_LOCAL_MODE, 0, "P55: RESP_LOCAL_MODE is not set");
        // P57: Six unused u32s (24 bytes from byte 12 to 36) stay zero on wire
        assert_eq!(&resp_bytes[12..36], &[0u8; 24], "P57: six unused response u32s stay zero");

        // P64: AudioRequestHeader trace_id is 16 bytes. Default write writes zero id
        let pos = PositionInfo::default();
        let audio_req_bytes = write_audio_request(&[vec![0.0; 16], vec![0.0; 16]], &pos).unwrap();
        let (audio_header, _, _) = read_audio_request(&audio_req_bytes).unwrap();
        assert_eq!(audio_header.trace_id, [0u8; 16], "P64: default written traceId is zero");
        assert_eq!(&audio_req_bytes[21..37], &[0u8; 16], "P64: traceId byte offset 21..37 is 16 zero bytes");

        // P16 & P19: UPDATE_SCREEN_CAPTURE_AREA = 65 and CLIPBOARD = 68 command message codes
        assert_eq!(command::UPDATE_SCREEN_CAPTURE_AREA, 65, "P16: UpdateScreenCaptureArea = 65");
        assert_eq!(command::CLIPBOARD, 68, "P19: Clipboard = 68");
        // Verify roundtrip encoding/decoding of UPDATE_SCREEN_CAPTURE_AREA payload
        let nudge_msg = command::encode(command::UPDATE_SCREEN_CAPTURE_AREA, &command::number(30));
        let nudge_ty = i32::from_le_bytes(nudge_msg[0..4].try_into().unwrap());
        let nudge_len = i32::from_le_bytes(nudge_msg[4..8].try_into().unwrap()) as usize;
        assert_eq!(nudge_ty, 65);
        assert_eq!(command::read_number(&nudge_msg[8..8 + nudge_len]), Some(30));
        // Verify roundtrip encoding/decoding of CLIPBOARD payload
        let clip_text = "test_clipboard_data";
        let clip_msg = command::encode(command::CLIPBOARD, &command::length_prefixed(clip_text.as_bytes()));
        let clip_ty = i32::from_le_bytes(clip_msg[0..4].try_into().unwrap());
        let clip_len = i32::from_le_bytes(clip_msg[4..8].try_into().unwrap()) as usize;
        assert_eq!(clip_ty, 68);
        assert_eq!(command::read_length_prefixed(&clip_msg[8..8 + clip_len]), Some(clip_text.as_bytes()));
    }

    #[test]
    fn audio_block_roundtrip_is_planar_f32() {
        let channels = vec![vec![0.25f32, -0.5], vec![0.0, 1.0]];
        let position = PositionInfo { playing: true, recording: true, looping: true, bpm: 140.0, time_sig_numerator: 3, time_sig_denominator: 8, time_in_samples: 48000, time_in_seconds: 1.0, ppq_position: 2.5 };

        let bytes = write_audio_request(&channels, &position).unwrap();
        let (header, audio, pos) = read_audio_request(&bytes).unwrap();
        assert_eq!(header.channels, 2);
        assert_eq!(header.samples, 2);
        assert!(!header.is_double);
        assert_eq!(audio, channels);
        assert_eq!(pos, position);

        let response = write_audio_response(&channels, 18).unwrap();
        let (res, back) = read_audio_response(&response).unwrap();
        assert_eq!(res.latency_samples, 18);
        assert_eq!(back, channels);
    }

    #[test]
    fn reusable_codec_buffers_keep_wire_and_sample_bits() {
        let special = [0.0f32, -0.0, 1.0, -2.5, f32::from_bits(1), f32::from_bits(0x7fc0_1234), f32::MIN_POSITIVE, -f32::MAX];
        let position = PositionInfo { playing: true, bpm: 128.5, ..PositionInfo::default() };
        let mut out = Vec::new();
        let mut planes = Vec::new();
        for channels in [2usize, 1] {
            for samples in [1usize, special.len(), 64] {
                let input: Vec<Vec<f32>> =
                    (0..channels).map(|c| (0..samples).map(|i| special[(i + c) % special.len()]).collect()).collect();
                assert!(write_audio_request_into(&input, &position, &mut out).is_some());
                assert_eq!(out, write_audio_request(&input, &position).unwrap());
                let (header, pos) = read_audio_request_into(&out, &mut planes).unwrap();
                assert_eq!((header.channels, header.samples), (channels as i32, samples as i32));
                assert_eq!(pos, position);
                let check = |planes: &[Vec<f32>]| {
                    assert_eq!(planes.len(), input.len());
                    for (got, want) in planes.iter().zip(&input) {
                        let got: Vec<u32> = got.iter().map(|s| s.to_bits()).collect();
                        let want: Vec<u32> = want.iter().map(|s| s.to_bits()).collect();
                        assert_eq!(got, want);
                    }
                };
                check(&planes);

                assert!(write_audio_response_into(&input, 7, &mut out).is_some());
                assert_eq!(out, write_audio_response(&input, 7).unwrap());
                assert_eq!(read_audio_response_into(&out, &mut planes).unwrap().latency_samples, 7);
                check(&planes);
            }
        }
        let before = out.clone();
        assert!(write_audio_response_into(&[vec![0.0; 3], vec![0.0; 4]], 0, &mut out).is_none());
        assert_eq!(out, before);
        assert!(read_audio_response_into(&out[..8], &mut planes).is_none());
    }

    #[test]
    fn sidechain_and_wide_layouts_are_refused() {
        assert!(audio_shape_ok(2, 64, 0, true));
        assert!(audio_shape_ok(2, 64, 1, false));
        assert!(!audio_shape_ok(8, 64, 0, false));
        assert!(!audio_shape_ok(2, 0, 0, false));
        assert!(!audio_shape_ok(2, 64, -1, false));
        assert!(audio_shape_ok(2, 64, MAX_MIDI_EVENTS, false));
        assert!(!audio_shape_ok(2, 64, MAX_MIDI_EVENTS + 1, false));
    }
}
