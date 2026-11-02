//! Wwise's DSP as Kenshi's AkSoundEngine (linked into kenshi_x64.exe) runs it, ported from it:
//!
//! - [`VoiceFilter`]: the low-pass and high-pass Wwise puts on every voice, set on its 0 - 100
//!   scale (the nodes' LPF / HPF properties, their RTPCs, the attenuation's curves over distance,
//!   set-property actions, the buses'), 0 none. F055792 (low-pass) / F055793 (high-pass): a
//!   value at or under 0.1 bypasses; else the cutoff of F056948 ([`cutoff`]; the high-pass's at
//!   100 - its value), a 2nd order Butterworth (F055785 low-pass, F055786 high-pass);
//! - [`ParamEq`]: the Wwise Parametric EQ effect (plugin 0x00690003; its parameters F058417 -
//!   F058416, coefficients F058406, the biquad F058407, the output level F058410);
//! - [`Compressor`]: the Wwise Compressor effect (plugin 0x006c0003; parameters F058525, set-up
//!   F058521, the processing F058519 per channel / F058520 channels linked).

/// F056948: the cutoff (Hz) of a voice filter at `v` (0 - 100) at sample rate `rate`: under 30
/// linear from 20 kHz (0) to 7 kHz (30), above it 16.797 x 2^((100 - v) x 0.12433) (Wwise's
/// fast power of two, ported bit for bit: 7 kHz at 30, 1.25 kHz at 50, 16.8 Hz at 100), at most
/// 0.45 x the rate. (assumption) Its other branch (a flag from the voice, a frequency from the
/// buffer size) is not the one voices take.
pub fn cutoff(v: f32, rate: f32) -> f32 {
    let f = if v < 30.0 { (30.0 - v) * 433.333_34 + 7000.0 } else { 16.797_443 * fast_pow2((100.0 - v) * 1_042_939.9 + 1_065_353_216.0) };
    f.min(rate * 0.45)
}

/// Wwise's fast power (F056948, F058519): `x` taken as float bits (2^(e) x m), the mantissa
/// corrected by (m x 0.32519 + 0.020806) x m + 0.653043.
fn fast_pow2(x: f32) -> f32 {
    let i = x as i64 as u32;
    let m = f32::from_bits((i & 0x7f_ffff) + 0x3f80_0000);
    let e = f32::from_bits(i & 0xff80_0000);
    ((m * 0.325_189_77 + 0.020_805_772) * m + 0.653_043_45) * e
}

/// The low-pass cutoff (Hz) at 48 kHz for a value on Wwise's 0 - 100 scale; none at 0.1 or
/// below (as the filter bypasses).
pub fn lpf_cutoff(v: f32) -> Option<f32> {
    (v > 0.1).then(|| cutoff(v.min(100.0), 48_000.0))
}

/// The high-pass cutoff (Hz) at 48 kHz for a value on Wwise's 0 - 100 scale; none at 0.1 or
/// below.
pub fn hpf_cutoff(v: f32) -> Option<f32> {
    (v > 0.1).then(|| cutoff(100.0 - v.min(100.0), 48_000.0))
}

/// A biquad's coefficients (b0, b1, b2, a1, a2), y = b0 x + b1 x1 + b2 x2 - a1 y1 - a2 y2.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coefs(pub f32, pub f32, pub f32, pub f32, pub f32);

/// F055785: a 2nd order Butterworth low-pass at `f`.
pub fn butter_lpf(f: f32, rate: f32) -> Coefs {
    let c = 1.0 / (f / rate * std::f32::consts::PI).tan();
    let c2 = c * c;
    let b0 = 1.0 / (c * std::f32::consts::SQRT_2 + 1.0 + c2);
    Coefs(b0, b0 * 2.0, b0, (1.0 - c2) * 2.0 * b0, (1.0 - c * std::f32::consts::SQRT_2 + c2) * b0)
}

/// F055786: a 2nd order Butterworth high-pass at `f`.
pub fn butter_hpf(f: f32, rate: f32) -> Coefs {
    let t = (f / rate * std::f32::consts::PI).tan();
    let s = t * t + 1.0;
    let b0 = 1.0 / (s + t * std::f32::consts::SQRT_2);
    Coefs(b0, b0 * -2.0, b0, (t * t - 1.0) * b0 * 2.0, (s - t * std::f32::consts::SQRT_2) * b0)
}

/// A biquad's state for up to 8 channels (x1, x2, y1, y2).
#[derive(Clone, Debug, Default)]
pub struct Biquad {
    pub c: Coefs,
    s: [[f32; 4]; 8],
}

impl Biquad {
    pub fn new(c: Coefs) -> Biquad {
        Biquad { c, ..Biquad::default() }
    }

    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        let s = &mut self.s[ch & 7];
        let Coefs(b0, b1, b2, a1, a2) = self.c;
        let y = b0 * x + b1 * s[0] + b2 * s[1] - a1 * s[2] - a2 * s[3];
        s[1] = s[0];
        s[0] = x;
        s[3] = s[2];
        s[2] = y;
        y
    }

    pub fn reset(&mut self) {
        self.s = [[0.0; 4]; 8];
    }
}

/// A voice's low-pass and high-pass over interleaved samples (up to 8 channels), each channel
/// its own state. With both at or under 0.1 it passes the samples through untouched.
#[derive(Clone, Debug, Default)]
pub struct VoiceFilter {
    lpf: f32,
    hpf: f32,
    rate: f32,
    lp: Option<Biquad>,
    hp: Option<Biquad>,
}

impl VoiceFilter {
    /// Set the values (0 - 100) and the sample rate; the coefficients recomputed when changed
    /// (the state kept: Wwise ramps the cutoff over its buffer, F055797).
    pub fn set(&mut self, lpf: f32, hpf: f32, rate: f32) {
        if lpf == self.lpf && hpf == self.hpf && rate == self.rate {
            return;
        }
        self.lpf = lpf;
        self.hpf = hpf;
        self.rate = rate;
        let fresh = |b: &mut Option<Biquad>, c: Option<Coefs>| match (b.as_mut(), c) {
            (Some(b), Some(c)) => b.c = c,
            (None, Some(c)) => *b = Some(Biquad { c, ..Biquad::default() }),
            (_, None) => *b = None,
        };
        fresh(&mut self.lp, (lpf > 0.1).then(|| butter_lpf(cutoff(lpf.min(100.0), rate), rate)));
        fresh(&mut self.hp, (hpf > 0.1).then(|| butter_hpf(cutoff(100.0 - hpf.min(100.0), rate), rate)));
    }

    /// Whether it changes the sound at all.
    pub fn active(&self) -> bool {
        self.lp.is_some() || self.hp.is_some()
    }

    /// One sample of channel `ch`.
    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        let mut y = x;
        if let Some(b) = self.lp.as_mut() {
            y = b.process(ch, y);
        }
        if let Some(b) = self.hp.as_mut() {
            y = b.process(ch, y);
        }
        y
    }

    /// Forget the state (a seek).
    pub fn reset(&mut self) {
        for b in [self.lp.as_mut(), self.hp.as_mut()].into_iter().flatten() {
            b.reset();
        }
    }
}

fn f32le(b: &[u8], o: usize) -> Option<f32> {
    b.get(o..o + 4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}

/// The Wwise Parametric EQ: three bands (filter type, gain dB, frequency, Q, on) and an output
/// level (dB). Its parameter block (F058417's SetParam ids 0 - 16 in order): per band type
/// (u32: 0 low-pass, 1 high-pass, 2 band-pass, 3 notch, 4 low shelf, 5 high shelf, 6 peaking;
/// its defaults F058415: 4, 6, 5), gain f32, frequency f32, Q f32, on u8; output level f32,
/// process LFE u8.
#[derive(Clone, Debug, Default)]
pub struct ParamEq {
    pub bands: [(u32, f32, f32, f32, bool); 3],
    pub output_db: f32,
    rate: f32,
    filters: [Biquad; 3],
    out: f32,
}

impl ParamEq {
    pub fn parse(p: &[u8]) -> Option<ParamEq> {
        let mut eq = ParamEq::default();
        for (k, band) in eq.bands.iter_mut().enumerate() {
            let o = 17 * k;
            *band = (u32::from_le_bytes(p.get(o..o + 4)?.try_into().ok()?), f32le(p, o + 4)?, f32le(p, o + 8)?, f32le(p, o + 12)?, *p.get(o + 16)? != 0);
        }
        eq.output_db = f32le(p, 51)?;
        Some(eq)
    }

    /// F058406: a band's coefficients (RBJ's formulas; low / high-pass Butterworth by tan, the
    /// Q unused; shelves with slope 1; the frequency at most 0.45 x the rate).
    pub fn coefs(band: (u32, f32, f32, f32, bool), rate: f32) -> Coefs {
        let (kind, gain, freq, q, _) = band;
        let f = freq.min(rate * 0.5 * 0.9);
        let sq2 = std::f32::consts::SQRT_2;
        let (b0, b1, b2, a0, a1, a2) = match kind {
            0 => return butter_lpf(f, rate),
            1 => return butter_hpf(f, rate),
            2 | 3 | 6 => {
                let w = f * std::f32::consts::TAU / rate;
                let alpha = w.sin() / (q * 2.0);
                let cs = w.cos();
                match kind {
                    2 => (alpha, 0.0, -alpha, alpha + 1.0, cs * -2.0, 1.0 - alpha),
                    3 => (1.0, cs * -2.0, 1.0, alpha + 1.0, cs * -2.0, 1.0 - alpha),
                    _ => {
                        let a = 10f32.powf(gain * 0.025);
                        (1.0 + alpha * a, cs * -2.0, 1.0 - alpha * a, 1.0 + alpha / a, cs * -2.0, 1.0 - alpha / a)
                    }
                }
            }
            _ => {
                // 4 low shelf, 5 high shelf
                let a = 10f32.powf(gain * 0.025);
                let w = f * std::f32::consts::TAU / rate;
                let (cs, sn) = (w.cos(), w.sin());
                let k = sn * 0.5 * sq2 * a.sqrt() * 2.0;
                let (ap, am) = (a + 1.0, a - 1.0);
                if kind == 4 {
                    (a * (ap - am * cs + k), 2.0 * a * (am - ap * cs), a * (ap - am * cs - k), ap + am * cs + k, -2.0 * (am + ap * cs), ap + am * cs - k)
                } else {
                    (a * (ap + am * cs + k), -2.0 * a * (am + ap * cs), a * (ap + am * cs - k), ap - am * cs + k, 2.0 * (am - ap * cs), ap - am * cs - k)
                }
            }
        };
        Coefs(b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0)
    }

    pub fn set_rate(&mut self, rate: f32) {
        if rate == self.rate {
            return;
        }
        self.rate = rate;
        for (k, b) in self.bands.iter().enumerate() {
            self.filters[k].c = Self::coefs(*b, rate);
        }
        self.out = 10f32.powf(self.output_db * 0.05);
    }

    /// One sample of channel `ch` through the bands that are on (F058410), then the output level.
    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        let mut y = x;
        for k in 0..3 {
            if self.bands[k].4 {
                y = self.filters[k].process(ch, y);
            }
        }
        y * self.out
    }
}

/// The Wwise Compressor: threshold (dB), ratio, attack and release (s), output gain (dB),
/// process LFE, channel link (its parameter block in that order, F058525: f32 x 5, u8, u8).
///
/// F058519 / F058520, each sample: the power (x² + 1e-25; channels linked: their mean) smoothed
/// by a one-pole of e^(-1 / (rate x 0.02322)); its level over the threshold (10 log10, at least
/// 0) followed by a one-pole of e^(-2.2 / (rate x attack)) while rising, release while falling;
/// the gain 10^(over x (1 / ratio - 1) / 20) (0 below -740 dB), times the output gain.
#[derive(Clone, Debug, Default)]
pub struct Compressor {
    pub threshold: f32,
    pub ratio: f32,
    pub attack: f32,
    pub release: f32,
    pub gain_db: f32,
    pub link: bool,
    rate: f32,
    k_rms: f32,
    k_att: f32,
    k_rel: f32,
    out: f32,
    /// Per channel (or one linked): the smoothed power and the smoothed level over.
    st: [(f32, f32); 8],
}

impl Compressor {
    pub fn parse(p: &[u8]) -> Option<Compressor> {
        Some(Compressor { threshold: f32le(p, 0)?, ratio: f32le(p, 4)?, attack: f32le(p, 8)?, release: f32le(p, 12)?, gain_db: f32le(p, 16)?, link: *p.get(21)? != 0, ..Compressor::default() })
    }

    pub fn set_rate(&mut self, rate: f32) {
        if rate == self.rate {
            return;
        }
        self.rate = rate;
        self.k_rms = (-1.0 / (rate * 0.02322)).exp();
        self.k_att = (-2.2 / (rate * self.attack)).exp();
        self.k_rel = (-2.2 / (rate * self.release)).exp();
        self.out = 10f32.powf(self.gain_db * 0.05);
        self.st = [(0.0, 0.0); 8];
    }

    /// The gain for a frame whose (level-scaled) power is `power`, on state `k`.
    #[inline]
    fn gain(&mut self, k: usize, power: f32) -> f32 {
        let (p, over) = &mut self.st[k & 7];
        let x = power + 1e-25;
        *p = (*p - x) * self.k_rms + x;
        let mut o = 10.0 * p.log10() - self.threshold;
        if o <= 0.0 {
            o = 0.0;
        }
        let coef = if o - *over >= 0.0 { self.k_att } else { self.k_rel };
        *over = (*over - o) * coef + o;
        let l = *over * (1.0 / self.ratio - 1.0) * 0.05;
        if l >= -37.0 { fast_pow2(l * 27_866_352.0 + 1_065_353_216.0) * self.out } else { 0.0 }
    }

    /// A frame of `ch` interleaved samples compressed in place, `level` the gain the signal
    /// reaches the bus with (the game runs it on its bus's mix, `level` 1: sound::source's
    /// MixBus).
    pub fn process_frame(&mut self, frame: &mut [f32], level: f32) {
        let n = frame.len();
        if self.link && n > 1 {
            let p = frame.iter().map(|x| (x * level) * (x * level)).sum::<f32>() / n as f32;
            let g = self.gain(0, p);
            frame.iter_mut().for_each(|x| *x *= g);
        } else {
            for (c, x) in frame.iter_mut().enumerate() {
                let g = self.gain(c, (*x * level) * (*x * level));
                *x *= g;
            }
        }
    }
}

/// A bus effect a voice goes through: the plugins Kenshi registers (F028320) that its buses
/// use (Init.bnk: the Parametric EQ on the SFX child bus 1919282061 and the VO bus, the
/// Compressor on the VO bus). The RoomVerb (0x00760003) of the auxiliary reverb buses
/// (Reverb_Indoor 603224157, Reverb_Outdoor 1578973140), which the SFX_General and VO
/// actor-mixers' user auxiliary sends feed, is crate::roomverb, run on the buses' mix (the
/// game's sound::source::AuxSound), not per voice (Kenshi's game-defined sends are unused:
/// SetGameObjectAuxSendValues is never called).
#[derive(Clone, Debug)]
pub enum Effect {
    Eq(ParamEq),
    Comp(Compressor),
}

impl Effect {
    /// The effect of a plugin id and parameter block (an Init.bnk FxCustom / FxShareSet), if
    /// ported.
    pub fn new(plugin: u32, params: &[u8]) -> Option<Effect> {
        match plugin {
            0x0069_0003 => ParamEq::parse(params).map(Effect::Eq),
            0x006c_0003 => Compressor::parse(params).map(Effect::Comp),
            _ => None,
        }
    }

    pub fn set_rate(&mut self, rate: f32) {
        match self {
            Effect::Eq(e) => e.set_rate(rate),
            Effect::Comp(c) => c.set_rate(rate),
        }
    }

    /// Forget the state (Wwise resets an effect as it becomes bypassed: F056727, vtable +0x10).
    pub fn reset(&mut self) {
        match self {
            Effect::Eq(e) => e.filters.iter_mut().for_each(Biquad::reset),
            Effect::Comp(c) => c.st = [(0.0, 0.0); 8],
        }
    }

    /// A frame (interleaved, one sample per channel) in place; `level` the voice's gain into
    /// the bus.
    #[inline]
    pub fn process_frame(&mut self, frame: &mut [f32], level: f32) {
        match self {
            Effect::Eq(e) => {
                for (c, x) in frame.iter_mut().enumerate() {
                    *x = e.process(c, *x);
                }
            }
            Effect::Comp(c) => c.process_frame(frame, level),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    fn sine(f: f32, rate: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * std::f32::consts::PI * f * i as f32 / rate).sin()).collect()
    }

    #[test]
    fn zero_is_bypass() {
        let mut v = VoiceFilter::default();
        v.set(0.0, 0.1, 44100.0);
        assert!(!v.active());
        for x in [0.3, -0.7, 1.0] {
            assert_eq!(v.process(0, x), x);
        }
    }

    #[test]
    fn wwise_cutoff_curve() {
        // F056948: 20 kHz at 0 (under 0.45 x 48 kHz = 21.6 kHz), 7 kHz at 30, then octaves
        assert!((cutoff(0.0, 48000.0) - 20000.0).abs() < 1.0);
        assert!((cutoff(30.0, 48000.0) - 7000.0).abs() < 25.0, "{}", cutoff(30.0, 48000.0));
        assert!((cutoff(50.0, 48000.0) - 1250.0).abs() < 15.0, "{}", cutoff(50.0, 48000.0));
        assert!((cutoff(100.0, 48000.0) - 16.8).abs() < 0.2, "{}", cutoff(100.0, 48000.0));
        assert_eq!(cutoff(0.0, 44100.0), 44100.0 * 0.45);
        assert_eq!(lpf_cutoff(0.1), None);
        assert!((hpf_cutoff(100.0).unwrap() - 20000.0).abs() < 1.0);
    }

    #[test]
    fn low_pass_cuts_highs_keeps_lows() {
        let rate = 44100.0;
        let mut v = VoiceFilter::default();
        v.set(50.0, 0.0, rate);
        let hi: Vec<f32> = sine(8000.0, rate, 44100).iter().map(|&x| v.process(0, x)).collect();
        v.reset();
        let lo: Vec<f32> = sine(100.0, rate, 44100).iter().map(|&x| v.process(0, x)).collect();
        // 2nd order at 1.25 kHz: 8 kHz about -32 dB, 100 Hz unchanged
        assert!(rms(&hi[1000..]) < 0.05 * 0.7071, "{}", rms(&hi[1000..]));
        assert!(rms(&lo[1000..]) > 0.98 * 0.7071, "{}", rms(&lo[1000..]));
    }

    #[test]
    fn high_pass_cuts_lows() {
        let rate = 44100.0;
        let mut v = VoiceFilter::default();
        v.set(0.0, 50.0, rate);
        let lo: Vec<f32> = sine(40.0, rate, 44100).iter().map(|&x| v.process(0, x)).collect();
        assert!(rms(&lo[4000..]) < 0.01 * 0.7071, "{}", rms(&lo[4000..]));
    }

    #[test]
    fn eq_low_shelf_cuts_its_band() {
        // Kenshi's VO bus EQ (750059360): band 2 a low shelf -16 dB at 620 Hz, Q 8.9
        let mut p = Vec::new();
        for (t, g, f, q, on) in [(1u32, 0.0f32, 600.0f32, 1.0f32, 0u8), (4, -16.0, 620.0, 8.9, 1), (5, 0.0, 12000.0, 1.0, 0)] {
            p.extend(t.to_le_bytes());
            p.extend(g.to_le_bytes());
            p.extend(f.to_le_bytes());
            p.extend(q.to_le_bytes());
            p.push(on);
        }
        p.extend(0f32.to_le_bytes());
        p.push(1);
        let mut eq = ParamEq::parse(&p).unwrap();
        assert_eq!(eq.bands[1].0, 4);
        eq.set_rate(44100.0);
        let lo: Vec<f32> = sine(100.0, 44100.0, 44100).iter().map(|&x| eq.process(0, x)).collect();
        let hi: Vec<f32> = sine(5000.0, 44100.0, 44100).iter().map(|&x| eq.process(0, x)).collect();
        let db = |v: &[f32]| 20.0 * (rms(v) / 0.7071).log10();
        assert!((db(&lo[4000..]) + 16.0).abs() < 1.0, "{}", db(&lo[4000..]));
        assert!(db(&hi[4000..]).abs() < 1.0, "{}", db(&hi[4000..]));
    }

    #[test]
    fn compressor_ratio() {
        // Kenshi's VO compressor (962236159): -20 dB, 3:1, 0.1 s / 0.1 s
        let mut c = Compressor { threshold: -20.0, ratio: 3.0, attack: 0.1, release: 0.1, gain_db: 0.0, link: true, ..Compressor::default() };
        c.set_rate(44100.0);
        // a sine at -3 dB rms: 17 dB over, settles at 17 / 3 over: -3 - 11.33 dB
        let s: Vec<f32> = sine(440.0, 44100.0, 88200).iter().map(|x| x * 1.0).collect();
        let mut out = s.clone();
        for x in out.iter_mut() {
            c.process_frame(std::slice::from_mut(x), 1.0);
        }
        let db = 20.0 * (rms(&out[66150..]) / rms(&s[66150..])).log10();
        assert!((db + 11.33).abs() < 1.0, "{db}");
    }
}
