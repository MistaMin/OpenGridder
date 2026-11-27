//! VU needle ballistics of the console meters (IEC 60268-17: a steady tone brings the needle to 99 % of
//! its final reading in 300 ms with 1 % to 1.5 % overshoot; a sine reads its RMS). Measured through the
//! plug-in's own `input_vu_db`, in 64-frame host blocks, so the numbers hold with the editor closed.
use og_plugin::AudioGridder;
use openplugin::prelude::{ChannelsMut, Plugin};

const BLOCK: usize = 64;

fn plugin(rate: f32) -> AudioGridder {
    let mut p = AudioGridder::new();
    p.set_param("latency_profile", 0.0);
    p.prepare(rate, 4096, 2);
    p
}

/// Feed `seconds` of a sine (amplitude 0 = silence) and return the left needle in dB after each block.
fn run(p: &mut AudioGridder, rate: f32, hz: f32, amp: f32, seconds: f32, start: &mut usize) -> Vec<f32> {
    let blocks = (seconds * rate) as usize / BLOCK;
    let mut out = Vec::with_capacity(blocks);
    for _ in 0..blocks {
        let mut io: Vec<Vec<f32>> = (0..2)
            .map(|_| (0..BLOCK).map(|i| amp * (std::f32::consts::TAU * hz * (*start + i) as f32 / rate).sin()).collect())
            .collect();
        *start += BLOCK;
        p.process(&mut ChannelsMut::new(&mut io), BLOCK);
        out.push(p.input_vu_db(0));
    }
    out
}

fn lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[test]
fn a_steady_sine_reads_its_rms_at_three_frequencies_and_rates() {
    let amp = 0.5;
    let expected = 20.0 * (amp / 2f32.sqrt()).log10();
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        for hz in [100.0, 1_000.0, 10_000.0] {
            let mut p = plugin(rate);
            let mut t = 0;
            let trace = run(&mut p, rate, hz, amp, 2.0, &mut t);
            let tail = &trace[trace.len() - (0.1 * rate) as usize / BLOCK..];
            let mean = tail.iter().sum::<f32>() / tail.len() as f32;
            eprintln!("calibration {rate} Hz rate {hz} Hz: {mean:.3} dB (expected {expected:.3})");
            assert!((mean - expected).abs() < 0.25, "{hz} Hz at {rate}: {mean} vs {expected}");
        }
    }
}

#[test]
fn step_rise_reaches_99_percent_in_300_ms_with_small_overshoot() {
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        let mut p = plugin(rate);
        let mut t = 0;
        let trace = run(&mut p, rate, 1_000.0, 0.5, 2.0, &mut t);
        let level: Vec<f32> = trace.iter().map(|db| lin(*db)).collect();
        let final_level = level[level.len() - 1];
        let block_ms = BLOCK as f32 / rate * 1000.0;
        let rise = level.iter().position(|v| *v >= 0.99 * final_level).unwrap() as f32 * block_ms + block_ms;
        let peak = level.iter().cloned().fold(0.0, f32::max);
        let overshoot = (peak / final_level - 1.0) * 100.0;
        eprintln!("rise {rate} Hz: 99 % at {rise:.1} ms, overshoot {overshoot:.2} %");
        assert!((rise - 300.0).abs() < 20.0, "rise {rise} ms at {rate}");
        assert!((0.8..=1.8).contains(&overshoot), "overshoot {overshoot} % at {rate}");
    }
}

#[test]
fn fall_after_the_tone_stops_and_silence_floor() {
    let rate = 48_000.0;
    let mut p = plugin(rate);
    let mut t = 0;
    let silent = run(&mut p, rate, 1_000.0, 0.0, 0.2, &mut t);
    assert!(silent.iter().all(|db| *db == -100.0), "silence must read the -100 dB floor");
    run(&mut p, rate, 1_000.0, 0.5, 2.0, &mut t);
    let steady = lin(p.input_vu_db(0));
    let fall = run(&mut p, rate, 1_000.0, 0.0, 1.0, &mut t);
    let block_ms = BLOCK as f32 / rate * 1000.0;
    let to_1pct = fall.iter().position(|db| lin(*db) <= 0.01 * steady).map(|i| (i + 1) as f32 * block_ms);
    eprintln!("fall to 1 % of the reading: {to_1pct:?} ms");
    let ms = to_1pct.expect("needle never fell to 1 %");
    assert!((250.0..=400.0).contains(&ms), "fall to 1 % took {ms} ms");
    assert!(fall.iter().all(|db| db.is_finite()), "NaN or inf on the way down");
}

#[test]
fn left_and_right_needles_are_independent_and_overload_does_not_wrap() {
    let rate = 48_000.0;
    let mut p = plugin(rate);
    let mut t = 0;
    for _ in 0..(2.0 * rate) as usize / BLOCK {
        let mut io: Vec<Vec<f32>> = vec![
            (0..BLOCK).map(|i| 0.9 * (std::f32::consts::TAU * 1000.0 * (t + i) as f32 / rate).sin()).collect(),
            vec![0.0; BLOCK],
        ];
        t += BLOCK;
        p.process(&mut ChannelsMut::new(&mut io), BLOCK);
    }
    assert!(p.input_vu_db(0) > -6.0, "left {}", p.input_vu_db(0));
    assert_eq!(p.input_vu_db(1), -100.0, "right must stay at the floor");
    let mut p = plugin(rate);
    let mut t = 0;
    let loud = run(&mut p, rate, 1_000.0, 8.0, 1.0, &mut t);
    assert!(loud.iter().all(|db| db.is_finite() && *db < 20.0 && *db > -100.0), "over-full-scale input wrapped or went non-finite");
}
