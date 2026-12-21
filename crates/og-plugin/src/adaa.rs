//! Fitted-slope Hann-B1 ADAA (antiderivative anti-aliasing), one sample of delay at the rate
//! it runs at. Ported from OpenClipMultiband's `clip-api/src/shaper.rs` (same author, MIT);
//! method and measurements: DSP Engineering Wiki, topics/adaa/fitted-slope-hann-b1-adaa.md.

use openplugin::dsp::SaturationMode;

/// Highest rate the stage runs at: 768 kHz host times 4x.
const MAX_RATE: f64 = 3_072_000.0;
const EPS: f64 = 1e-24;
/// Under this interval width the box mean is the curve at the midpoint.
const CLOSE: f64 = 1e-7;

fn ftz(v: f64) -> f64 {
    if v.abs() < 1e-30 { 0.0 } else { v }
}

/// Four trailing moving sums in lockstep, one row per sample: dx^2 and its moving sum, dx*df and
/// its moving sum (two cascades, about 4 ms of triangular weight). Each column is re-added from
/// its buffer at every wrap so rounding left by loud values never outlives them.
#[derive(Clone)]
struct MovSums {
    rows: Vec<[f64; 4]>,
    len: usize,
    pos: usize,
    sum: [f64; 4],
}

impl MovSums {
    fn new(cap: usize) -> Self {
        Self { rows: vec![[0.0; 4]; cap], len: 1, pos: 0, sum: [0.0; 4] }
    }

    fn restart(&mut self, len: usize) {
        self.len = len.clamp(1, self.rows.len());
        self.rows[..self.len].fill([0.0; 4]);
        self.pos = 0;
        self.sum = [0.0; 4];
    }

    /// Pushes dx^2 and dx*df and returns the second-stage sums of each.
    fn push(&mut self, p: f64, c: f64) -> (f64, f64) {
        let rows = &mut self.rows[..self.len];
        let pos = self.pos;
        let wrap = pos + 1 >= rows.len();
        self.pos = if wrap { 0 } else { pos + 1 };
        let s = &mut self.sum;
        let row = &mut rows[pos];
        s[0] += p - row[0];
        row[0] = p;
        s[2] += c - row[2];
        row[2] = c;
        if wrap {
            s[0] = rows.iter().map(|r| r[0]).sum();
            s[2] = rows.iter().map(|r| r[2]).sum();
        }
        let row = &mut rows[pos];
        s[1] += s[0] - row[1];
        row[1] = s[0];
        s[3] += s[2] - row[3];
        row[3] = s[2];
        if wrap {
            s[1] = rows.iter().map(|r| r[1]).sum();
            s[3] = rows.iter().map(|r| r[3]).sum();
        }
        (s[1], s[3])
    }
}

/// One channel of state. `new` allocates; everything else is realtime safe.
#[derive(Clone)]
pub struct HannB1 {
    x1: f64,
    x2: f64,
    seg1: f64,
    /// `seg1` belongs to `x1`, `x2`; false after samples went by without the curve.
    seg_current: bool,
    sums: MovSums,
    window: usize,
    /// Rate `window` was sized for; `follow` skips the rounding while it holds.
    rate: f64,
    /// Value and antiderivative at `x1` for the curve keyed by these k bits and mode.
    memo: Option<(u64, SaturationMode, f64, f64)>,
}

impl HannB1 {
    pub fn new() -> Self {
        let sums = MovSums::new((MAX_RATE * 2e-3) as usize + 1);
        Self { x1: 0.0, x2: 0.0, seg1: 0.0, seg_current: true, sums, window: 0, rate: f64::NAN, memo: None }
    }

    /// Clears the state and sizes the slope window for `rate`.
    pub fn restart(&mut self, rate: f64) {
        self.window = Self::window_for(rate);
        self.rate = rate;
        self.memo = None;
        self.sums.restart(self.window);
        (self.x1, self.x2, self.seg1, self.seg_current) = (0.0, 0.0, 0.0, true);
    }

    fn window_for(rate: f64) -> usize {
        (rate * 2e-3).round() as usize
    }

    /// Restarts only when the processing rate moved (a quality change mid-stream).
    pub fn follow(&mut self, rate: f64) {
        if rate.to_bits() == self.rate.to_bits() {
            return;
        }
        if self.window != Self::window_for(rate) {
            self.restart(rate);
        }
        self.rate = rate;
    }

    /// Keeps the input history while the curve is switched off.
    pub fn skip(&mut self, x: f64) {
        (self.x2, self.x1, self.seg_current, self.memo) = (self.x1, x, false, None);
    }

    /// One sample. `curve` returns the value and antiderivative at an input; `max_slope` is the
    /// steepest slope the curve has, which bounds the fitted slope. `max_slope` and `mode` must
    /// together name `curve`: equal keys reuse the last sample's evaluation at `x1`.
    pub fn tick(&mut self, x0: f64, max_slope: f64, mode: SaturationMode, curve: impl Fn(f64) -> (f64, f64)) -> f64 {
        let (x1, x2) = (self.x1, self.x2);
        let (f0, big0) = curve(x0);
        // The previous points are evaluated with the current settings, so a moving drive never
        // subtracts an antiderivative that belongs to another curve; with the same settings
        // that evaluation is last sample's, bit for bit.
        let key = max_slope.to_bits();
        let (f1, big1) = match self.memo {
            Some((k, m, f, big)) if k == key && m == mode => (f, big),
            _ => curve(x1),
        };
        self.memo = Some((key, mode, f0, big0));
        let mean = |a: f64, b: f64, big_a: f64, big_b: f64| {
            if (a - b).abs() < CLOSE { curve(0.5 * (a + b)).0 } else { (big_a - big_b) / (a - b) }
        };
        if !self.seg_current {
            self.seg1 = mean(x1, x2, big1, curve(x2).1);
            self.seg_current = true;
        }
        let d = x0 - x1;
        let m = mean(x0, x1, big0, big1);
        let (pw, cw) = self.sums.push(d * d, d * (f0 - f1));
        let k = ((cw + EPS * max_slope) / (pw + EPS)).clamp(0.0, max_slope);
        let y = 0.5 * (m + self.seg1) - 0.25 * k * (x0 - 2.0 * x1 + x2);
        (self.x2, self.x1, self.seg1) = (x1, x0, m);
        ftz(y)
    }
}
