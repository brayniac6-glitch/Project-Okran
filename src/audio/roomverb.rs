//! The Wwise RoomVerb effect (plugin 0x00760003) as Kenshi's AkSoundEngine runs it, ported from
//! kenshi_x64.exe (registered by F028320: its creation F058449, its parameters F058475):
//!
//! - parameters (F058474 SetParamsBlock, F058470 SetParam, defaults F058469);
//! - set-up (F058450 Init): the reverb units (F058468: 4 delay lines each, their lengths from
//!   the density and room shape, F058420, made odd primes F058423, dealt to the units in turn;
//!   each unit's input delay F058421; the lines' gains and high-frequency damping F058488 /
//!   F058487), the 4 diffusion all-passes (F058462, F058422, F058505), the pre-delay (F058453),
//!   the early reflections (F058452, F058455 / F058483: a pattern's taps, scaled by the room
//!   size), the output DC filters (F058424);
//! - processing (F058448 Execute; F058442 the stereo case) in blocks of 256 frames: the input
//!   mixed to mono (F058511), the pre-delay (F058482), the reflections' delay (F058481) and taps
//!   (F058486), the all-passes (F058508), each unit (F058493: a 4-line feedback delay network,
//!   Householder feedback, a one-pole low-pass per line) into the left or right output in turn,
//!   the DC filters (F058510), then the mix (F058513): the dry input, the reverb and the
//!   reflections across the stereo width, each level ramped over the block from its last value.
//!
//! In send mode (an auxiliary bus's effect, Kenshi's) the dry level is held at 0 (F058450,
//! F058439). The tone controls (F058440 / F058441, F058464) are off in all of Kenshi's
//! RoomVerbs (their "enable tone controls" byte is 0) and are not run.

/// RoomVerb's parameter block (F058474: its offsets in the bank's block).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomVerbParams {
    /// Decay time (s), high-frequency damping (ratio), diffusion (0 - 100), stereo width (0 -
    /// 180 degrees).
    pub decay: f32,
    pub hf_damping: f32,
    pub diffusion: f32,
    pub width: f32,
    /// The tone controls' 3 bands (gain dB, frequency, Q), their insert positions and curves.
    pub filters: [(f32, f32, f32); 3],
    pub filter_pos: [(u32, u32); 3],
    /// Output levels (linear: the block's dB as 10^(dB / 20); the reverb level's dB less 3).
    pub front: f32,
    pub rear: f32,
    pub center: f32,
    pub lfe: f32,
    pub dry: f32,
    pub er: f32,
    pub reverb: f32,
    pub enable_er: bool,
    pub er_pattern: u32,
    /// Reverb delay (ms), room size (-100 - 100), the reflections' front-back delay (ms),
    /// density and room shape (0 - 100), reverb units.
    pub reverb_delay: f32,
    pub room_size: f32,
    pub er_front_back: f32,
    pub density: f32,
    pub room_shape: f32,
    pub units: u32,
    pub enable_tone: bool,
    /// Input center and LFE levels (linear).
    pub input_center: f32,
    pub input_lfe: f32,
    /// The 11 tuning values after them (F058474 +0x8e; F058469's defaults from 0x142105310):
    /// 0 / 1 the longest line at density 0 / 100 (ms), 2 its random spread (%), 3 / 4 the
    /// shortest line's share at room shape 0 / 100, 5 - 7 the all-passes (the first's ms, each
    /// next's %, spread %), 8 the DC filter's frequency (Hz), 9 / 10 the units' input delays
    /// (total ms, spread %).
    pub tail: [f32; 11],
}

fn f32le(b: &[u8], o: usize) -> Option<f32> {
    b.get(o..o + 4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}

fn u32le(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}

/// A level's dB as F058474 turns it: 10^(dB x 0.05).
pub fn db_lin(db: f32) -> f32 {
    10f32.powf(db * 0.05)
}

impl RoomVerbParams {
    /// The bank's parameter block (186 bytes).
    pub fn parse(p: &[u8]) -> Option<RoomVerbParams> {
        let f = |o: usize| f32le(p, o);
        let mut filters = [(0.0, 0.0, 0.0); 3];
        for (k, x) in filters.iter_mut().enumerate() {
            *x = (f(0x10 + 12 * k)?, f(0x14 + 12 * k)?, f(0x18 + 12 * k)?);
        }
        let mut filter_pos = [(0, 0); 3];
        for (k, x) in filter_pos.iter_mut().enumerate() {
            *x = (u32le(p, 0x6e + 8 * k)?, u32le(p, 0x72 + 8 * k)?);
        }
        let mut tail = [0.0; 11];
        for (k, x) in tail.iter_mut().enumerate() {
            *x = f(0x8e + 4 * k)?;
        }
        Some(RoomVerbParams {
            decay: f(0)?,
            hf_damping: f(4)?,
            diffusion: f(8)?,
            width: f(0xc)?,
            filters,
            filter_pos,
            front: db_lin(f(0x34)?),
            rear: db_lin(f(0x38)?),
            center: db_lin(f(0x3c)?),
            lfe: db_lin(f(0x40)?),
            dry: db_lin(f(0x44)?),
            er: db_lin(f(0x48)?),
            reverb: db_lin(f(0x4c)? - 3.0),
            enable_er: *p.get(0x50)? != 0,
            er_pattern: u32le(p, 0x51)?,
            reverb_delay: f(0x55)?,
            room_size: f(0x59)?,
            er_front_back: f(0x5d)?,
            density: f(0x61)?,
            room_shape: f(0x65)?,
            units: u32le(p, 0x69)?,
            enable_tone: *p.get(0x6d)? != 0,
            input_center: db_lin(f(0x86)?),
            input_lfe: db_lin(f(0x8a)?),
            tail,
        })
    }

    /// F058470 SetParam (an RTPC's value): the ids Kenshi's banks drive (0x10 stereo width, 0x3c
    /// dry, 0x3d reflections and 0x3e reverb levels, dB) and the other output levels (0x32 -
    /// 0x35 front, rear, center, LFE); decay (10) and damping (11) too. (not ported) The other
    /// ids (the set-up ones, which rebuild the effect, F058447): no RTPC in Kenshi's banks sets
    /// them.
    pub fn set(&mut self, id: u16, v: f32) {
        match id {
            0x0a => self.decay = v,
            0x0b => self.hf_damping = v,
            0x0f => self.diffusion = v,
            0x10 => self.width = v,
            0x32 => self.front = db_lin(v),
            0x33 => self.rear = db_lin(v),
            0x34 => self.center = db_lin(v),
            0x35 => self.lfe = db_lin(v),
            0x3c => self.dry = db_lin(v),
            0x3d => self.er = db_lin(v),
            0x3e => self.reverb = db_lin(v - 3.0),
            _ => {}
        }
    }
}

/// The early reflection patterns (the table at 0x141777fc0 in kenshi_x64.exe, 31 entries of
/// 0x28 bytes: name pointer, left taps count u32, pointer, right taps count u32, pointer; each
/// tap (time ms f32, gain f32)), read from the game's exe at run time (Audiokinetic's data,
/// not copied into this source).
pub type ErPatterns = Vec<(Vec<(f32, f32)>, Vec<(f32, f32)>)>;

/// Read [`ErPatterns`] from kenshi_x64.exe (its PE sections; the Steam build's address).
pub fn er_patterns(exe: &std::path::Path) -> Option<ErPatterns> {
    let d = std::fs::read(exe).ok()?;
    let u16le = |o: usize| d.get(o..o + 2).map(|x| u16::from_le_bytes([x[0], x[1]]));
    let pe = u32le(&d, 0x3c)? as usize;
    let nsec = u16le(pe + 6)? as usize;
    let opt = u16le(pe + 20)? as usize;
    let base = u64::from_le_bytes(d.get(pe + 48..pe + 56)?.try_into().ok()?);
    let mut secs = Vec::new();
    for i in 0..nsec {
        let o = pe + 24 + opt + i * 40;
        secs.push((u32le(&d, o + 12)? as u64, u32le(&d, o + 16)? as u64, u32le(&d, o + 20)? as u64));
    }
    let off = |va: u64| -> Option<usize> {
        let r = va.checked_sub(base)?;
        secs.iter().find(|(v, size, _)| *v <= r && r < v + size).map(|(v, _, raw)| (raw + r - v) as usize)
    };
    let u64at = |va: u64| off(va).and_then(|o| d.get(o..o + 8)).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
    let taps = |ptr: u64, n: u32| -> Option<Vec<(f32, f32)>> { (0..n as u64).map(|i| off(ptr + 8 * i).and_then(|o| Some((f32le(&d, o)?, f32le(&d, o + 4)?)))).collect() };
    let mut out = Vec::new();
    for k in 0..31u64 {
        let e = 0x1_4177_7fc0 + k * 0x28;
        let cl = u32le(&d, off(e + 8)?)?;
        let cr = u32le(&d, off(e + 0x18)?)?;
        if cl == 0 || cl > 64 || cr == 0 || cr > 64 {
            return None;
        }
        out.push((taps(u64at(e + 0x10)?, cl)?, taps(u64at(e + 0x20)?, cr)?));
    }
    Some(out)
}

/// Wwise's random numbers (F058420 / F058421 / F058422): x = x * 0xbb38435 + 0x3619636b, as
/// a fraction x / 2^32.
fn lcg(x: &mut u32) -> f32 {
    *x = x.wrapping_mul(0x0bb3_8435).wrapping_add(0x3619_636b);
    (*x as f32) * 2.328_306_4e-10
}

/// Sort ascending (qsort with the comparator at 0x140b96040).
fn sort(v: &mut [f32]) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
}

/// F058420: the delay lines' lengths (ms), `n` of them: from the shortest to past the longest
/// evenly, each spread up by a random share, sorted.
fn line_times(density: f32, shape: f32, n: usize, t: &[f32; 11]) -> Vec<f32> {
    let longest = (t[1] - t[0]) * 0.01 * density + t[0];
    let shortest = ((t[4] - t[3]) * 0.01 * shape + t[3]) * longest;
    let top = (longest - shortest) + longest;
    let mut seed = 0x006b_4cc7u32;
    let mut v: Vec<f32> = (0..n)
        .map(|i| {
            let x = (i as f32 * (top - shortest)) / (n - 1).max(1) as f32 + shortest;
            let r = lcg(&mut seed);
            t[2] * 0.01 * x * r + x
        })
        .collect();
    sort(&mut v);
    v
}

/// F058421: each unit's input delay (ms): the total over the units, spread up at random.
fn unit_delays(n: usize, t: &[f32; 11]) -> Vec<f32> {
    let mut seed = 0x01bc_0f99u32;
    (0..n)
        .map(|_| {
            let x = (1.0 / n as f32) * t[9];
            let r = lcg(&mut seed);
            t[10] * 0.01 * x * r + x
        })
        .collect()
}

/// F058422: the 4 all-passes' delays (ms): the first t[6], each next t[5] % of it, spread.
fn allpass_times(t: &[f32; 11]) -> Vec<f32> {
    let mut seed = 0x002e_e007u32;
    let mut d = t[6];
    let mut v: Vec<f32> = (0..4)
        .map(|_| {
            let r = lcg(&mut seed);
            let x = t[7] * 0.01 * d * r + d;
            d = d * t[5] * 0.01;
            x
        })
        .collect();
    sort(&mut v);
    v
}

/// F058423: times (ms) as sample counts at `rate`, each made odd and then the next number not
/// divisible by an odd number from 3 up to the square root of the first count tried (Wwise's
/// bound, not the current one's), and not the same as the one before.
fn prime_lengths(ms: &[f32], rate: u32) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::with_capacity(ms.len());
    for (k, &t) in ms.iter().enumerate() {
        let mut n = (t * 0.001 * rate as f32) as i64 as u32;
        if n & 1 == 0 {
            n += 1;
        }
        let bound = (n as f64).sqrt() as i32 + 1;
        let prev = if k > 0 { Some(out[k - 1]) } else { None };
        loop {
            let mut divisible = false;
            let mut i = 3i32;
            while i < bound {
                if n % i as u32 == 0 {
                    divisible = true;
                    break;
                }
                i += 2;
            }
            if !divisible && (if let Some(p) = prev { n != p } else { n != 0 }) {
                break;
            }
            n += 2;
        }
        out.push(n);
    }
    out
}

/// A delay line (F058478; at least 4 samples): a sample in, the one `len` samples ago out
/// (F058481 / F058482).
#[derive(Clone, Debug)]
struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    fn new(len: u32) -> Delay {
        Delay { buf: vec![0.0; len.max(4) as usize], pos: 0 }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = std::mem::replace(&mut self.buf[self.pos], x);
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        y
    }

    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|x| *x = 0.0);
        self.pos = 0;
    }
}

/// A Schroeder all-pass (F058505 / F058508): its line keeps (input, output) pairs; y = (x -
/// y[n - len]) g + x[n - len].
#[derive(Clone, Debug)]
struct Allpass {
    buf: Vec<(f32, f32)>,
    pos: usize,
    g: f32,
}

impl Allpass {
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let (x0, y0) = self.buf[self.pos];
        let y = (x - y0) * self.g + x0;
        self.buf[self.pos] = (x, y);
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        y
    }
}

/// F058488: the damping ratio a unit's filters use, from its longest line `m`: the high
/// frequency damping, bounded so the filters stay stable.
fn damping_ratio(m: u32, decay: f32, hf: f32, rate: u32) -> f32 {
    let mut d = (1.0f32 - hf * hf) as f64;
    let g = 10f64.powf((m as f64 * -3.0) / (decay as f64 * rate as f64));
    let k = 20.0 * g.log10() * 10f64.ln() * 0.0125;
    if k * d > 1.0 {
        d = 1.0 / k;
    }
    (1.0 - d).sqrt() as f32
}

/// F058487: a line's gain and low-pass (Jot's): its gain g = 10^(-3 m / (decay x rate)), the
/// pole b = ln 10 / 80 x 20 log10 g x (1 - ratio²) (at most 0.999); y = (1 - b) g x + b y.
fn line_filter(m: u32, decay: f32, ratio: f32, rate: u32) -> (f32, f32) {
    let g = 10f64.powf((m as f64 * -3.0) / (decay as f64 * rate as f64));
    let mut b = 20.0 * g.log10() * 10f64.ln() * 0.0125 * (1.0f32 - ratio * ratio) as f64;
    if b > 0.999 {
        b = 0.999;
    }
    (((1.0 - b) * g) as f32, b as f32)
}

/// A reverb unit (F058490 / F058493): 4 delay lines, each through its one-pole low-pass; out
/// y0 - y1 + y2 - y3; fed back through a Householder matrix (-0.5 x their sum added to each)
/// rotated a line, with the input.
#[derive(Clone, Debug)]
struct Unit {
    input: Delay,
    lines: [Delay; 4],
    /// Per line: (a, b, state).
    filt: [(f32, f32, f32); 4],
    lens: [u32; 4],
}

impl Unit {
    fn set_decay(&mut self, decay: f32, hf: f32, rate: u32) {
        let ratio = damping_ratio(self.lens[3], decay, hf, rate);
        for k in 0..4 {
            let (a, b) = line_filter(self.lens[k], decay, ratio, rate);
            self.filt[k].0 = a;
            self.filt[k].1 = b;
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let mut y = [0f32; 4];
        for k in 0..4 {
            let r = self.lines[k].buf[self.lines[k].pos];
            let f = &mut self.filt[k];
            f.2 = r * f.0 + f.1 * f.2;
            y[k] = f.2;
        }
        let out = y[0] * 1.0 + y[2] * 1.0 + y[1] * -1.0 + y[3] * -1.0;
        let s = -0.5 * y[0] + -0.5 * y[2] + -0.5 * y[1] + -0.5 * y[3];
        let w = [y[1] + s + x, y[2] + s + x, y[3] + s + x, y[0] + s + x];
        for k in 0..4 {
            let l = &mut self.lines[k];
            l.buf[l.pos] = w[k];
            l.pos += 1;
            if l.pos == l.buf.len() {
                l.pos = 0;
            }
        }
        out
    }

    fn clear(&mut self) {
        self.input.clear();
        self.lines.iter_mut().for_each(Delay::clear);
        self.filt.iter_mut().for_each(|f| f.2 = 0.0);
    }
}

/// The early reflections (F058483 / F058486): a multi-tap delay; each side's taps at their
/// pattern times scaled by 2^(room size / 100), less the earliest (which the reflections'
/// delay line gives), in samples rounded down to 4, each at its gain.
#[derive(Clone, Debug)]
struct Er {
    buf: Vec<f32>,
    pos: usize,
    left: Vec<(usize, f32)>,
    right: Vec<(usize, f32)>,
}

impl Er {
    fn new(room: f32, l: &[(f32, f32)], r: &[(f32, f32)], rate: u32) -> Option<(Er, f32)> {
        if l.is_empty() || r.is_empty() || l.len() > 64 || r.len() > 64 {
            return None;
        }
        let s = 2f32.powf(room * 0.01);
        let first = l[0].0.min(r[0].0) * s;
        let last = l[l.len() - 1].0.max(r[r.len() - 1].0);
        let fs = rate as f32;
        let mut n = ((last * s - first) * 0.001 * fs) as i64 as u32;
        if n < 4 {
            n = 4;
        } else if n > 0xffff {
            return None;
        }
        let len = (n & 0xfffc) as usize;
        let taps = |v: &[(f32, f32)]| {
            let mut out = Vec::new();
            let mut prev = u32::MAX;
            for &(t, g) in v {
                let mut d = ((s * t - first) * 0.001 * fs) as i64 as u32 & 0xffff_fffc;
                if d as usize >= len {
                    d = len as u32 - 4;
                }
                if d != prev {
                    out.push((d as usize, g));
                }
                prev = d;
            }
            out
        };
        Some((Er { buf: vec![0.0; len], pos: 0, left: taps(l), right: taps(r) }, first))
    }

    #[inline]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        let n = self.buf.len();
        self.buf[self.pos] = x;
        let at = |d: usize| (self.pos + n - d) % n;
        let l = self.left.iter().map(|&(d, g)| self.buf[at(d)] * g).sum();
        let r = self.right.iter().map(|&(d, g)| self.buf[at(d)] * g).sum();
        self.pos += 1;
        if self.pos == n {
            self.pos = 0;
        }
        (l, r)
    }

    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|x| *x = 0.0);
        self.pos = 0;
    }
}

/// F058510: the output DC filter: y = g x - g x[n - 1] + R y[n - 1].
#[derive(Clone, Copy, Debug, Default)]
struct Dc {
    gx: f32,
    y: f32,
    r: f32,
}

/// A RoomVerb instance (F058449) on stereo, processing a frame at a time with Wwise's 256-frame
/// blocks kept for its level ramps.
#[derive(Clone, Debug)]
pub struct RoomVerb {
    pub params: RoomVerbParams,
    rate: u32,
    send_mode: bool,
    predelay: Option<Delay>,
    er_delay: Option<Delay>,
    er: Option<Er>,
    allpass: Vec<Allpass>,
    units: Vec<Unit>,
    /// 1 / sqrt(units) (1 for one unit), F058468.
    out_gain: f32,
    dc: [Dc; 2],
    /// The levels at the block's start and their steps over it: dry, reverb, reflections (each
    /// side's: x width, x sqrt(1 - width²)).
    ramp: [f32; 5],
    step: [f32; 5],
    left_in_block: u32,
    /// The levels the last block ended at (F058442: the previous parameters' copy).
    prev: (f32, f32, f32, f32),
}

/// F058442's width factor: width / 180 x 0.292894 + 0.707106, and sqrt(1 - it²).
fn width_gains(width: f32) -> (f32, f32) {
    let w = width * 0.005_555_555_7 * 0.292_894 + 0.707_106;
    let o = 1.0 - w * w;
    (w, if o <= 0.0 { 0.0 } else { o.sqrt() })
}

/// The block Wwise runs RoomVerb on (F058442).
const BLOCK: u32 = 256;

impl RoomVerb {
    /// F058450 Init at `rate` (Wwise's mixing rate); `send_mode` on an auxiliary bus (the dry
    /// level held at 0); `patterns` the early reflection patterns (none: no reflections,
    /// (stand-in) when the exe's table can't be read).
    pub fn new(params: RoomVerbParams, rate: u32, send_mode: bool, patterns: Option<&ErPatterns>) -> RoomVerb {
        let mut params = params;
        if send_mode {
            params.dry = 0.0;
        }
        let p = &params;
        let t = &p.tail;
        let nu = p.units.max(1) as usize;
        // the units (F058468)
        let lines = prime_lengths(&line_times(p.density, p.room_shape, 4 * nu, t), rate);
        let ins = unit_delays(nu, t);
        let units: Vec<Unit> = (0..nu)
            .map(|k| {
                let lens = [lines[k], lines[k + nu], lines[k + 2 * nu], lines[k + 3 * nu]];
                let mut u = Unit {
                    input: Delay::new((ins[k] * 0.001 * rate as f32) as i64 as u32),
                    lines: lens.map(Delay::new),
                    filt: [(0.0, 0.0, 0.0); 4],
                    lens,
                };
                u.set_decay(p.decay, p.hf_damping, rate);
                u
            })
            .collect();
        let out_gain = if nu > 1 { 1.0 / (nu as f32).sqrt() } else { 1.0 };
        // the all-passes (F058462)
        let ap = prime_lengths(&allpass_times(t), rate);
        let allpass = (0..4)
            .map(|k| {
                let mut g = p.diffusion * 0.01 * 0.618_03 * 4.0 - (3 - k) as f32 * 0.618_03;
                if g <= 0.0 {
                    g = 0.0;
                } else if 0.618_03 <= g {
                    g = 0.618_03;
                }
                Allpass { buf: vec![(0.0, 0.0); ap[k as usize].max(1) as usize], pos: 0, g }
            })
            .collect();
        // the pre-delay (F058453)
        let pd = (p.reverb_delay * 0.001 * rate as f32) as i32;
        let predelay = (pd != 0).then(|| Delay::new(pd as u32));
        // the reflections (F058452, F058455)
        let (mut er, mut er_delay) = (None, None);
        if p.enable_er
            && let Some((l, r)) = patterns.and_then(|v| v.get(p.er_pattern as usize))
            && let Some((e, first)) = Er::new(p.room_size, l, r, rate)
        {
            let n = (rate as f32 * first * 0.001) as u64 as u32;
            if n != 0 {
                er_delay = Some(Delay::new(n));
            }
            er = Some(e);
        }
        // the DC filters (F058424): R = 1 - 2 pi f / rate
        let r = 1.0 - (t[8] * std::f32::consts::TAU) / rate as f32;
        let dc = [Dc { r, ..Dc::default() }; 2];
        let prev = (p.width, p.dry, p.er, p.reverb);
        RoomVerb { params, rate, send_mode, predelay, er_delay, er, allpass, units, out_gain, dc, ramp: [0.0; 5], step: [0.0; 5], left_in_block: 0, prev }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// An RTPC's value (F058470); in send mode the dry level stays 0 (F058439).
    pub fn set_param(&mut self, id: u16, v: f32) {
        let (decay, hf) = (self.params.decay, self.params.hf_damping);
        self.params.set(id, v);
        if self.send_mode {
            self.params.dry = 0.0;
        }
        // F058439: a new decay or damping recomputes the lines' filters (F058457 / F058489)
        if decay != self.params.decay || hf != self.params.hf_damping {
            let (d, h, r) = (self.params.decay, self.params.hf_damping, self.rate);
            self.units.iter_mut().for_each(|u| u.set_decay(d, h, r));
        }
    }

    /// F058438 Reset: the lines, filters and taps emptied (Wwise resets a bus effect when it is
    /// bypassed).
    pub fn reset(&mut self) {
        for d in [self.predelay.as_mut(), self.er_delay.as_mut()].into_iter().flatten() {
            d.clear();
        }
        if let Some(e) = self.er.as_mut() {
            e.clear();
        }
        for a in &mut self.allpass {
            a.buf.iter_mut().for_each(|x| *x = (0.0, 0.0));
            a.pos = 0;
        }
        self.units.iter_mut().for_each(Unit::clear);
        for d in &mut self.dc {
            d.gx = 0.0;
            d.y = 0.0;
        }
        self.left_in_block = 0;
    }

    /// A block's start: each level's ramp from where the last block ended to its value now.
    fn start_block(&mut self) {
        let p = &self.params;
        let (pw, pd, pe, pr) = self.prev;
        let (w0, o0) = width_gains(pw);
        let (w1, o1) = width_gains(p.width);
        let from = [pd, pr * w0, pr * o0, pe * w0, pe * o0];
        let to = [p.dry, p.reverb * w1, p.reverb * o1, p.er * w1, p.er * o1];
        let n = BLOCK as f32;
        for k in 0..5 {
            self.ramp[k] = from[k];
            // F058513: unchanged levels are not ramped
            self.step[k] = if from == to { 0.0 } else { (to[k] - from[k]) / n };
        }
        self.prev = (p.width, p.dry, p.er, p.reverb);
        self.left_in_block = BLOCK;
    }

    /// One stereo frame through the effect (in place).
    #[inline]
    pub fn process(&mut self, frame: &mut [f32; 2]) {
        if self.left_in_block == 0 {
            self.start_block();
        }
        self.left_in_block -= 1;
        // F058511: the channels to mono at sqrt(1 / 2) each
        let k = std::f32::consts::FRAC_1_SQRT_2;
        let a = frame[0] * k + frame[1] * k;
        let mut b = match self.predelay.as_mut() {
            Some(d) => d.tick(a),
            None => a,
        };
        let er = match self.er.as_mut() {
            Some(e) => {
                let x = match self.er_delay.as_mut() {
                    Some(d) => d.tick(a),
                    None => a,
                };
                Some(e.tick(x))
            }
            None => None,
        };
        for ap in &mut self.allpass {
            b = ap.tick(b);
        }
        let mut out = [0f32; 2];
        for (i, u) in self.units.iter_mut().enumerate() {
            b = u.input.tick(b);
            out[i & 1] += u.tick(b);
        }
        let g = self.out_gain * std::f32::consts::SQRT_2;
        for (o, d) in out.iter_mut().zip(self.dc.iter_mut()) {
            let gx = g * *o;
            d.y = (gx - d.gx) + d.y * d.r;
            d.gx = gx;
            *o = d.y;
        }
        let [dry, rw, ro, ew, eo] = self.ramp;
        let l = frame[0] * dry + out[0] * rw + out[1] * ro;
        let r = frame[1] * dry + out[0] * ro + out[1] * rw;
        frame[0] = l;
        frame[1] = r;
        if let Some((el, erx)) = er {
            frame[0] = frame[0] + el * ew + erx * eo;
            frame[1] = frame[1] + el * eo + erx * ew;
        }
        for k in 0..5 {
            self.ramp[k] += self.step[k];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(decay: f32, units: u32) -> RoomVerbParams {
        RoomVerbParams {
            decay,
            hf_damping: 1.0,
            diffusion: 100.0,
            width: 180.0,
            front: 1.0,
            rear: 1.0,
            center: 1.0,
            lfe: 0.0,
            dry: 1.0,
            er: 0.0,
            reverb: 1.0,
            enable_er: false,
            reverb_delay: 25.0,
            density: 80.0,
            room_shape: 100.0,
            units,
            tail: [8.0, 50.0, 2.0, 0.1, 0.8, 66.0, 15.0, 5.0, 40.0, 100.0, 50.0],
            ..RoomVerbParams::default()
        }
    }

    #[test]
    fn primes_odd_distinct() {
        let v = prime_lengths(&[10.0, 10.0, 10.0, 20.0], 48000);
        // 480 -> 481 = 13 x 37 -> 483 = 3 x 7 x 23 -> 485 = 5 x 97 -> 487 prime
        assert_eq!(v[0], 487);
        assert_eq!(v[1], 491);
        assert_ne!(v[2], v[1]);
        assert!(v.iter().all(|x| x & 1 == 1));
    }

    #[test]
    fn decays_at_its_decay_time() {
        // an impulse: the tail's energy 60 dB down about the decay time later (Jot's gains)
        let rate = 48000;
        let mut rv = RoomVerb::new(params(1.0, 8), rate, true, None);
        let n = rate as usize * 2;
        let mut e = vec![0f32; n];
        for (i, x) in e.iter_mut().enumerate() {
            let mut f = [if i == 0 { 1.0 } else { 0.0 }; 2];
            rv.process(&mut f);
            *x = f[0] * f[0] + f[1] * f[1];
        }
        let win = |a: usize| e[a..a + 4800].iter().sum::<f32>() / 4800.0;
        // (after the units' staggered input delays have all come in)
        let early = win(19200);
        let late = win(19200 + 24000);
        let db = 10.0 * (late / early).log10();
        // half the decay time: about -30 dB
        assert!((db + 30.0).abs() < 6.0, "{db}");
        // send mode: no dry
        let mut rv = RoomVerb::new(params(1.0, 8), rate, true, None);
        let mut f = [1.0, 1.0];
        rv.process(&mut f);
        assert_eq!(f, [0.0, 0.0]);
    }

    #[test]
    fn levels_ramp_over_a_block() {
        let mut rv = RoomVerb::new(params(0.5, 4), 48000, false, None);
        rv.set_param(0x3c, -96.0);
        rv.set_param(0x3e, -200.0);
        let mut f = [1.0, 1.0];
        rv.process(&mut f);
        // the block's first frame: still the old dry level
        assert!((f[0] - 1.0).abs() < 1e-3, "{f:?}");
        for _ in 0..300 {
            let mut f = [0.5, 0.5];
            rv.process(&mut f);
        }
        let mut f = [1.0, 1.0];
        rv.process(&mut f);
        assert!(f[0].abs() < 0.2, "{f:?}");
    }
}
