//! Console drive. Every quality shapes with fitted-slope Hann-B1 ADAA, at the base rate,
//! at 2x or at 4x. Quality 0 is a plain one-sample delay when drive is off.
//! ADAA adds one sample at the base rate (the oversampled paths are padded to
//! match), and the 2x and 4x linear-phase FIRs add 20 and 30 samples.
//! The insert removes that delay from the wet/dry alignment, so `latency()`
//! stays on the profile.

use openplugin::dsp::SaturationMode;

use crate::adaa::HannB1;

const FIR_LEN: usize = 41;
const DELAY_LEN: usize = 64;

pub fn quality_latency(quality: i32) -> usize {
    match quality {
        1 => (FIR_LEN - 1) / 2 + 1,
        2 => (FIR_LEN - 1) / 2 + (FIR_LEN - 1) / 4 + 1,
        _ => 1,
    }
}

const RING: usize = 64;

#[derive(Clone)]
struct Hist {
    buf: [f32; RING * 2],
    pos: usize,
}

impl Hist {
    fn new() -> Self {
        Self { buf: [0.0; RING * 2], pos: 0 }
    }

    #[inline(always)]
    fn push(&mut self, x: f32) {
        let pos = self.pos.wrapping_sub(1) & (RING - 1);
        self.pos = pos;
        self.buf[pos] = x;
        self.buf[pos + RING] = x;
    }

    #[inline(always)]
    fn convolve(&self, taps: &[f32; FIR_LEN]) -> f32 {
        // SAFETY: pos is masked to RING and RING + FIR_LEN <= RING * 2.
        let window = unsafe { self.buf.get_unchecked(self.pos..self.pos + FIR_LEN) };
        let mut acc = 0.0f32;
        for index in 0..FIR_LEN {
            acc += taps[index] * window[index];
        }
        acc
    }
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
fn convolve_lanes(buf: &[f32; RING * 2], pos: usize, taps: &[f32; FIR_LEN]) -> [f32; 2] {
    use core::arch::aarch64::*;
    // SAFETY: pos < RING and pos + 21 < RING * 2; taps pairs 0..39 are in bounds.
    unsafe {
        let mut acc = vdup_n_f32(0.0);
        for j in 0..FIR_LEN / 2 {
            let t = vld1_f32(taps.as_ptr().add(2 * j));
            let x = vdup_n_f32(*buf.get_unchecked(pos + j));
            acc = vadd_f32(acc, vmul_f32(t, x));
        }
        let [mut even, odd]: [f32; 2] = core::mem::transmute(acc);
        even += taps[FIR_LEN - 1] * *buf.get_unchecked(pos + FIR_LEN / 2);
        [even, odd]
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn convolve_lanes(buf: &[f32; RING * 2], pos: usize, taps: &[f32; FIR_LEN]) -> [f32; 2] {
    use core::arch::x86_64::*;
    // SAFETY: pos < RING and pos + 21 < RING * 2; taps pairs 0..39 are in bounds.
    unsafe {
        let mut acc = _mm_setzero_ps();
        for j in 0..FIR_LEN / 2 {
            let pair = (taps.as_ptr().add(2 * j) as *const u64).read_unaligned();
            let t = _mm_castsi128_ps(_mm_cvtsi64_si128(pair as i64));
            let x = _mm_set1_ps(*buf.get_unchecked(pos + j));
            acc = _mm_add_ps(acc, _mm_mul_ps(t, x));
        }
        let lanes: [f32; 4] = core::mem::transmute(acc);
        let even = lanes[0] + taps[FIR_LEN - 1] * *buf.get_unchecked(pos + FIR_LEN / 2);
        [even, lanes[1]]
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
#[inline(always)]
fn convolve_lanes(buf: &[f32; RING * 2], pos: usize, taps: &[f32; FIR_LEN]) -> [f32; 2] {
    let mut even = 0.0f32;
    let mut odd = 0.0f32;
    for j in 0..FIR_LEN / 2 {
        let x = buf[pos + j];
        even += taps[2 * j] * x;
        odd += taps[2 * j + 1] * x;
    }
    even += taps[FIR_LEN - 1] * buf[pos + FIR_LEN / 2];
    [even, odd]
}

// The zero-stuffed tap positions only add +0.0, which changes a sum only when it is -0.0,
// and a non-finite window can combine NaN payloads differently in SIMD. Both rare cases rerun
// the baseline's scalar 41-tap sum over a zero-stuffed window. The out-of-line call keeps
// LLVM from SLP-packing the two phases, whose packed NaN propagation differs on x86_64.
#[inline(never)]
fn convolve_scalar(window: &[f32; FIR_LEN], taps: &[f32; FIR_LEN]) -> f32 {
    let mut acc = 0.0f32;
    for index in 0..FIR_LEN {
        acc += taps[index] * window[index];
    }
    acc
}

#[cold]
fn exact_sums(history: &[f32], taps: &[f32; FIR_LEN]) -> [f32; 2] {
    let mut even_window = [0.0f32; FIR_LEN];
    let mut odd_window = [0.0f32; FIR_LEN];
    for index in 0..FIR_LEN / 2 {
        even_window[2 * index] = history[index];
        odd_window[2 * index + 1] = history[index];
    }
    even_window[FIR_LEN - 1] = history[FIR_LEN / 2];
    [convolve_scalar(&even_window, taps), convolve_scalar(&odd_window, taps)]
}

#[derive(Clone)]
struct Resampler2 {
    up: Hist,
    down: Hist,
    up_nonfinite: u32,
}

impl Resampler2 {
    fn new() -> Self {
        Self { up: Hist::new(), down: Hist::new(), up_nonfinite: 0 }
    }

    #[inline(always)]
    fn upsample(&mut self, x: f32, taps: &[f32; FIR_LEN]) -> [f32; 2] {
        // SAFETY: pos < RING and pos + FIR_LEN / 2 < RING * 2; this is the value
        // leaving the 21-sample upsample window after the push.
        let leaving = unsafe { *self.up.buf.get_unchecked(self.up.pos + FIR_LEN / 2) };
        self.up.push(x);
        self.up_nonfinite += u32::from(!x.is_finite());
        self.up_nonfinite -= u32::from(!leaving.is_finite());
        let pos = self.up.pos;
        let history = &self.up.buf[pos..pos + FIR_LEN / 2 + 1];
        let sums = if self.up_nonfinite != 0 {
            exact_sums(history, taps)
        } else {
            // Even and odd phases share history: lane 0 gets even taps, lane 1 odd taps.
            let sums = convolve_lanes(&self.up.buf, pos, taps);
            if sums[0].is_nan()
                || sums[1].is_nan()
                || sums[0].to_bits() == 0x8000_0000
                || sums[1].to_bits() == 0x8000_0000
            {
                exact_sums(history, taps)
            } else {
                sums
            }
        };
        [2.0 * sums[0], 2.0 * sums[1]]
    }

    #[inline(always)]
    fn downsample(&mut self, even: f32, odd: f32, taps: &[f32; FIR_LEN]) -> f32 {
        self.down.push(even);
        let y = self.down.convolve(taps);
        self.down.push(odd);
        y
    }
}

#[derive(Clone)]
struct Channel {
    adaa: HannB1,
    r1: Resampler2,
    r2: Resampler2,
    /// Delays the oversampled shaper output so that ADAA costs a whole base-rate sample.
    pad: [f32; 4],
    pad_pos: usize,
    dc_x1: f32,
    dc_y1: f32,
    lf: f32,
    delay: [f32; DELAY_LEN],
    delay_pos: usize,
}

impl Channel {
    fn new() -> Self {
        Self {
            adaa: HannB1::new(),
            r1: Resampler2::new(),
            r2: Resampler2::new(),
            pad: [0.0; 4],
            pad_pos: 0,
            dc_x1: 0.0,
            dc_y1: 0.0,
            lf: 0.0,
            delay: [0.0; DELAY_LEN],
            delay_pos: 0,
        }
    }

    /// In place: the ADAA buffers must not be freed or allocated on the audio thread.
    fn reset(&mut self, rate: f64) {
        self.adaa.restart(rate);
        self.r1 = Resampler2::new();
        self.r2 = Resampler2::new();
        self.pad = [0.0; 4];
        self.pad_pos = 0;
        (self.dc_x1, self.dc_y1, self.lf) = (0.0, 0.0, 0.0);
        self.delay = [0.0; DELAY_LEN];
        self.delay_pos = 0;
    }

    fn delayed(&mut self, x: f32, latency: usize) -> f32 {
        self.delay[self.delay_pos] = x;
        let read = (self.delay_pos + DELAY_LEN - latency) % DELAY_LEN;
        self.delay_pos = (self.delay_pos + 1) % DELAY_LEN;
        self.delay[read]
    }

    /// One processing-rate sample through the curve, then `pad` samples of delay.
    fn shaped(&mut self, x: f32, amount: f32, mode: SaturationMode, pad: usize) -> f32 {
        let k = f64::from(amount);
        let y = self.adaa.tick(f64::from(x), k, mode, |v| curve(v, k, mode)) as f32;
        if pad == 0 {
            return y;
        }
        self.pad[self.pad_pos] = y;
        let read = (self.pad_pos + self.pad.len() - pad) % self.pad.len();
        self.pad_pos = (self.pad_pos + 1) % self.pad.len();
        self.pad[read]
    }
}

pub struct DriveStage {
    sample_rate: f32,
    taps: [f32; FIR_LEN],
    channels: [Channel; 2],
    dc_r: f32,
    lf_a: f32,
}

fn bessel_i0(x: f32) -> f32 {
    let mut sum = 1.0f32;
    let mut term = 1.0f32;
    let quarter = x * x * 0.25;
    for k in 1..30 {
        term *= quarter / (k * k) as f32;
        sum += term;
    }
    sum
}

fn design_taps() -> [f32; FIR_LEN] {
    let cutoff = 0.22f32;
    let beta = 7.0f32;
    let middle = (FIR_LEN - 1) as f32 * 0.5;
    let mut taps = [0.0f32; FIR_LEN];
    let denom = bessel_i0(beta);
    for (index, tap) in taps.iter_mut().enumerate() {
        let x = index as f32 - middle;
        let sinc = if x.abs() < 1e-6 {
            2.0 * cutoff
        } else {
            (2.0 * std::f32::consts::PI * cutoff * x).sin() / (std::f32::consts::PI * x)
        };
        let ratio = x / middle;
        let window = bessel_i0(beta * (1.0 - ratio * ratio).max(0.0).sqrt()) / denom;
        *tap = sinc * window;
    }
    let sum: f32 = taps.iter().sum();
    for tap in &mut taps {
        *tap /= sum;
    }
    taps
}

/// `saturate_sample`'s Tape and Tube curves in `f64`, with their antiderivatives. `k >= 1`.
fn curve(x: f64, k: f64, mode: SaturationMode) -> (f64, f64) {
    let driven = k * x;
    match mode {
        SaturationMode::Tube => {
            let a = if x >= 0.0 { 1.0 } else { -0.6 };
            let f = driven / (1.0 + a * driven);
            (f, x / a - (a * driven).ln_1p() / (a * a * k))
        }
        _ => {
            let u = driven.abs();
            (driven.tanh(), (u + (-2.0 * u).exp().ln_1p() - std::f64::consts::LN_2) / k)
        }
    }
}

impl DriveStage {
    pub fn new() -> Self {
        Self::with_sample_rate(48_000.0)
    }

    pub fn with_sample_rate(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let mut channels = [Channel::new(), Channel::new()];
        for channel in &mut channels {
            channel.adaa.restart(f64::from(sr));
        }
        Self {
            sample_rate: sr,
            taps: design_taps(),
            channels,
            dc_r: (-2.0 * std::f32::consts::PI * 8.0 / sr).exp(),
            lf_a: 1.0 - (-2.0 * std::f32::consts::PI * 120.0 / sr).exp(),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8000.0);
        self.sample_rate = sr;
        self.dc_r = (-2.0 * std::f32::consts::PI * 8.0 / sr).exp();
        self.lf_a = 1.0 - (-2.0 * std::f32::consts::PI * 120.0 / sr).exp();
    }

    pub fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.reset(f64::from(self.sample_rate));
        }
    }

    /// Integer delay matching `quality_latency`. Bypass uses this instead of the
    /// FIR so the alignment buffer does not rewind when the stage turns off.
    pub fn delay_only(&mut self, channel: usize, x: f32, quality: i32) -> f32 {
        let latency = quality_latency(quality);
        self.channels[channel.min(1)].delayed(x, latency)
    }

    pub fn process_sample(&mut self, channel: usize, x: f32, drive: f32, quality: i32, character: i32) -> f32 {
        let active = drive > 1.0e-4;
        let amount = 1.0 + drive.max(0.0) * 0.9;
        let ch = channel.min(1);
        let mode = match character {
            1 => SaturationMode::Tube,
            _ => SaturationMode::Tape,
        };
        let factor = match quality {
            1 => 2.0,
            q if q >= 2 => 4.0,
            _ => 1.0,
        };

        let lf_a = self.lf_a;
        let dc_r = self.dc_r;
        let rate = f64::from(self.sample_rate) * factor;
        let c = &mut self.channels[ch];
        c.adaa.follow(rate);
        if quality <= 0 && !active {
            c.adaa.skip(f64::from(x));
            return c.delayed(x, quality_latency(0));
        }

        // Transformer (character 2): low-frequency-weighted drive (120 Hz pre-emphasis)
        let xs = if character == 2 {
            c.lf += lf_a * (x - c.lf);
            if c.lf.abs() < 1.0e-30 {
                c.lf = 0.0;
            }
            x + 0.8 * c.lf
        } else {
            x
        };

        // ADAA delays one processing-rate sample; the pad rounds that up to one base sample.
        let y = if quality >= 2 {
            let taps = &self.taps;
            let [a, b] = c.r1.upsample(xs, taps);
            let [a0, a1] = c.r2.upsample(a, taps);
            let s0 = c.shaped(a0, amount, mode, 3);
            let s1 = c.shaped(a1, amount, mode, 3);
            let shaped_a = c.r2.downsample(s0, s1, taps);
            let [b0, b1] = c.r2.upsample(b, taps);
            let s0 = c.shaped(b0, amount, mode, 3);
            let s1 = c.shaped(b1, amount, mode, 3);
            let shaped_b = c.r2.downsample(s0, s1, taps);
            c.r1.downsample(shaped_a, shaped_b, taps)
        } else if quality == 1 {
            let taps = &self.taps;
            let [a, b] = c.r1.upsample(xs, taps);
            let s0 = c.shaped(a, amount, mode, 1);
            let s1 = c.shaped(b, amount, mode, 1);
            c.r1.downsample(s0, s1, taps)
        } else {
            c.shaped(xs, amount, mode, 0)
        };

        if character == 0 {
            y
        } else {
            // DC blocker (~8 Hz) removes offset created by asymmetric bias / transformer LF saturation
            let out = y - c.dc_x1 + dc_r * c.dc_y1;
            c.dc_x1 = y;
            c.dc_y1 = if out.abs() < 1.0e-30 { 0.0 } else { out };
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_peak_matches_quality_latency() {
        let mut stage = DriveStage::new();
        for quality in [0, 1, 2] {
            stage.reset();
            let mut output = Vec::with_capacity(400);
            for n in 0..400 {
                let x = if n == 0 { 0.2 } else { 0.0 };
                output.push(stage.process_sample(0, x, 4.0, quality, 0));
            }
            let peak = output
                .iter()
                .enumerate()
                .max_by(|left, right| left.1.abs().partial_cmp(&right.1.abs()).unwrap())
                .unwrap()
                .0;
            assert_eq!(peak, quality_latency(quality), "quality {quality}");
        }
    }

    #[test]
    fn curve_is_the_sdk_saturator_and_its_antiderivative() {
        for mode in [SaturationMode::Tape, SaturationMode::Tube] {
            for k in [1.0f64, 3.7, 10.0] {
                let mut x = -4.0;
                while x < 4.0 {
                    let (f, _) = curve(x, k, mode);
                    let sdk = openplugin::dsp::saturate_sample(x as f32, k as f32, mode);
                    assert!((f - f64::from(sdk)).abs() < 1e-5, "{mode:?} k={k} x={x}: {f} {sdk}");
                    let h = 1e-6;
                    let slope = (curve(x + h, k, mode).1 - curve(x - h, k, mode).1) / (2.0 * h);
                    assert!((slope - f).abs() < 1e-4, "{mode:?} k={k} x={x}: F' {slope} f {f}");
                    x += 0.0371;
                }
            }
        }
    }

    #[test]
    fn loud_noise_at_full_drive_stays_bounded_at_every_quality() {
        for quality in 0..3 {
            for character in 0..3 {
                let mut stage = DriveStage::new();
                let mut seed = 7u32;
                for n in 0..100_000 {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    // switching drive off and on again must not spike either
                    let drive = if n / 5000 % 2 == 0 { 10.0 } else { 0.0 };
                    let x = (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * 15.8;
                    let y = stage.process_sample(0, x, drive, quality, character);
                    // Drive off at quality 0 is a delay, so the input level passes.
                    let limit = if quality == 0 && drive == 0.0 { 16.0 } else { 8.0 };
                    assert!(y.abs() < limit || n % 5000 < 100, "q{quality} c{character} sample {n}: {y}");
                }
            }
        }
    }
}
