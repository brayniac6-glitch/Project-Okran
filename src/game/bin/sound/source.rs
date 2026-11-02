//! A Wwise voice as Bevy plays it: the sound's Ogg Vorbis (its WEM rebuilt) decoded through the
//! voice's filters (kenshi_audio::dsp: Wwise's per-voice low-pass and high-pass), then its
//! buses' effects below a mix bus (the EQ of the SFX child bus: its own copy, an EQ being
//! linear, the same on each voice as on their mix), which the player sets each frame through
//! the voice's [`FilterCtl`] (the filter values, the effects bypassed, the voice's level).
//!
//! A bus with a compressor (Init.bnk: the VO bus, Compressor then Parametric EQ) is a
//! [`MixBus`]: its voices write their signal (filtered, through their effects below it, at
//! their gain into it, panned as rodio pans them, resampled to 48 kHz) into its ring, and what
//! their bypassed auxiliary buses pass on into [`AuxBuses`]' pass ring (the same delay as
//! their mix: the two copies in step), and play nothing themselves; [`AuxSound`]'s voice
//! sums the ring, runs the bus's and its parents' effects on that mix in order (Wwise's bus:
//! F056729 / F056727, each effect in place on the bus buffer) and outputs it at the bus
//! volume (F056730 calls F056702: the mix node's volume, +0x90 dB set by F056680 from the
//! bus's bus volumes 0x05 up to the next mixing bus, F055624, applied to the buffer after the
//! effects).
//!
//! The reverb (Wwise's user auxiliary sends, the SFX_General and VO actor-mixers' to
//! Reverb_Indoor / Reverb_Outdoor): each voice with sends gives its filtered signal (before its
//! bus's effects: a send leaves the voice, not its bus) at its [`SendCtl`] gains to the
//! auxiliary buses. An auxiliary bus whose effects are all bypassed passes it on as it is
//! ((assumption) Wwise: a bypassed effect is skipped), added to the voice itself (no delay
//! against the dry signal); one with a RoomVerb on gets it through [`AuxBuses`]' rings, which
//! the single [`AuxSound`] voice runs through the bus's effects (kenshi_audio::roomverb) at
//! Wwise's 48 kHz. (stand-in) The rings' delay: the sends reach the reverb about 512 / 48000 s
//! (11 ms) late; a voice's send resampled to 48 kHz linearly.
//!
//! A looping sound loops here, in the source (Bevy's own loop replays its first pass from a
//! buffer, which would keep that pass's filtering): it is played once and never ends.
use bevy::audio::{Decodable, Sample, Source};
use bevy::prelude::*;
use kenshi_audio::dsp::{Effect, VoiceFilter};
use std::sync::Arc;
use kenshi_audio::roomverb::RoomVerb;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

/// A voice's filter values (Wwise's 0 - 100), set by the player, read by the audio thread.
#[derive(Debug, Default)]
pub struct FilterCtl {
    lpf: AtomicU32,
    hpf: AtomicU32,
    /// The effects bypassed (bit k the voice's effect k), the voice's gain into its bus.
    fx_off: AtomicU32,
    level: AtomicU32,
}

impl FilterCtl {
    pub fn set(&self, lpf: f32, hpf: f32) {
        self.lpf.store(lpf.clamp(0.0, 100.0).to_bits(), Ordering::Relaxed);
        self.hpf.store(hpf.clamp(0.0, 100.0).to_bits(), Ordering::Relaxed);
    }

    pub fn get(&self) -> (f32, f32) {
        (f32::from_bits(self.lpf.load(Ordering::Relaxed)), f32::from_bits(self.hpf.load(Ordering::Relaxed)))
    }

    pub fn set_fx(&self, off: u32, level: f32) {
        self.fx_off.store(off, Ordering::Relaxed);
        self.level.store(level.to_bits(), Ordering::Relaxed);
    }

    pub fn get_fx(&self) -> (u32, f32) {
        (self.fx_off.load(Ordering::Relaxed), f32::from_bits(self.level.load(Ordering::Relaxed)))
    }
}

fn load_f(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

fn store_f(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

/// Add to an f32 kept in an atomic.
fn add_f(a: &AtomicU32, v: f32) {
    let _ = a.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| Some((f32::from_bits(x) + v).to_bits()));
}

/// A voice's mix with its user sends, set by the player each frame: its dry bus's gain (the
/// sink then plays at the voice's own gain), the gain it passes on through the auxiliary buses
/// bypassed (the sends x those buses' gains), its sends into the active ones (by
/// [`AuxBuses`] index: the voice's gain x the send), its spatial panning (rodio's per ear
/// gains; none 2D) and speed. A voice on a mix bus: its pass with the voice's gain (it goes
/// into the pass ring, not through the voice's sink).
#[derive(Debug)]
pub struct SendCtl {
    dry: AtomicU32,
    pass: AtomicU32,
    send: [AtomicU32; AUX_BUSES],
    pan: [AtomicU32; 2],
    spatial: AtomicBool,
    speed: AtomicU32,
    /// The voice's [`MixBus`] (by index) and its gain into it.
    mix_bus: Option<usize>,
    mix: AtomicU32,
}

impl Default for SendCtl {
    fn default() -> SendCtl {
        SendCtl::new(None)
    }
}

impl SendCtl {
    pub fn new(mix_bus: Option<usize>) -> SendCtl {
        SendCtl { dry: AtomicU32::new(1f32.to_bits()), pass: AtomicU32::new(0), send: Default::default(), pan: Default::default(), spatial: AtomicBool::new(false), speed: AtomicU32::new(1f32.to_bits()), mix_bus, mix: AtomicU32::new(0) }
    }

    /// The voice's gain into its mix bus.
    pub fn set_mix(&self, g: f32) {
        store_f(&self.mix, g);
    }

    pub fn mix_bus(&self) -> Option<usize> {
        self.mix_bus
    }

    pub fn set(&self, dry: f32, pass: f32, send: [f32; AUX_BUSES], pan: Option<[f32; 2]>, speed: f32) {
        store_f(&self.dry, dry);
        store_f(&self.pass, pass);
        for (a, v) in self.send.iter().zip(send) {
            store_f(a, v);
        }
        if let Some(p) = pan {
            store_f(&self.pan[0], p[0]);
            store_f(&self.pan[1], p[1]);
        }
        self.spatial.store(pan.is_some(), Ordering::Relaxed);
        store_f(&self.speed, speed);
    }
}

/// The auxiliary buses a voice can send to (Kenshi's two: Reverb_Indoor, Reverb_Outdoor).
pub const AUX_BUSES: usize = 2;
/// Their rings (48 kHz frames), the delay a voice's send is written at and how far it may
/// drift before it is put back.
const RING: usize = 8192;
const AHEAD: f64 = 512.0;
const AHEAD_MIN: f64 = 32.0;
const AHEAD_MAX: f64 = 4096.0;

/// One auxiliary bus (Init.bnk): its id, its effects (slot, RoomVerb as the bank sets it), the
/// RTPCs on them ((slot, parameter id), value now), its bypass bits (bit n slot n, bit 4 all),
/// its gain, the sends summed (stereo frames, a ring).
pub struct AuxBus {
    pub id: u32,
    fx: Vec<(u8, RoomVerb)>,
    params: Vec<(u8, u16, AtomicU32)>,
    off: AtomicU32,
    gain: AtomicU32,
    ring: Box<[AtomicU32]>,
}

impl AuxBus {
    pub fn new(id: u32, fx: Vec<(u8, RoomVerb)>, params: Vec<(u8, u16, f32)>, off: u8) -> AuxBus {
        AuxBus {
            id,
            fx,
            params: params.into_iter().map(|(s, p, v)| (s, p, AtomicU32::new(v.to_bits()))).collect(),
            off: AtomicU32::new(off as u32),
            gain: AtomicU32::new(1f32.to_bits()),
            ring: (0..2 * RING).map(|_| AtomicU32::new(0)).collect(),
        }
    }

    /// Its bypass bits, gain and RTPC values now (in `params`' order).
    pub fn set(&self, off: u8, gain: f32, params: &[f32]) {
        self.off.store(off as u32, Ordering::Relaxed);
        store_f(&self.gain, gain);
        for (p, v) in self.params.iter().zip(params) {
            store_f(&p.2, *v);
        }
    }

    /// Its effects' slots.
    pub fn slots(&self) -> impl Iterator<Item = u8> + '_ {
        self.fx.iter().map(|f| f.0)
    }
}

/// A bus whose effects run on its voices' mix (one with a compressor): its id, its effects and
/// its parents' (in order; the decoder its own copies, at 48 kHz), which of them are bypassed
/// (bit k effect k), its bus volume (its and its parents', after the effects), its voices'
/// signal summed (stereo frames, a ring), its peaks in and out of the effects (for the log).
pub struct MixBus {
    pub id: u32,
    fx: Vec<Effect>,
    off: AtomicU32,
    gain: AtomicU32,
    ring: Box<[AtomicU32]>,
    peak: [AtomicU32; 2],
}

impl MixBus {
    pub fn new(id: u32, fx: Vec<Effect>) -> MixBus {
        MixBus { id, fx, off: AtomicU32::new(0), gain: AtomicU32::new(1f32.to_bits()), ring: (0..2 * RING).map(|_| AtomicU32::new(0)).collect(), peak: Default::default() }
    }

    /// Its peaks into and out of its effects since last asked.
    pub fn take_peaks(&self) -> (f32, f32) {
        (f32::from_bits(self.peak[0].swap(0, Ordering::Relaxed)), f32::from_bits(self.peak[1].swap(0, Ordering::Relaxed)))
    }

    /// Its effects bypassed and bus volume now.
    pub fn set(&self, off: u32, gain: f32) {
        self.off.store(off, Ordering::Relaxed);
        store_f(&self.gain, gain);
    }
}

/// The auxiliary buses and mix buses (shared by the voices and [`AuxSound`]): the frame their
/// voice is at, whether it plays.
pub struct AuxBuses {
    pub buses: Vec<AuxBus>,
    pub mix: Vec<MixBus>,
    /// The mix buses' voices' passes (bypassed auxiliary buses) summed, played as they are.
    passed: Box<[AtomicU32]>,
    clock: AtomicU64,
    running: AtomicBool,
}

impl AuxBuses {
    pub fn new(buses: Vec<AuxBus>, mix: Vec<MixBus>) -> AuxBuses {
        AuxBuses { buses, mix, passed: (0..2 * RING).map(|_| AtomicU32::new(0)).collect(), clock: AtomicU64::new(0), running: AtomicBool::new(false) }
    }
}

/// The buses' voice: the auxiliary buses' sends and the mix buses' voices through their
/// effects, at their gains.
#[derive(Asset, TypePath, Clone)]
pub struct AuxSound {
    pub aux: Arc<AuxBuses>,
}

pub struct AuxDecoder {
    aux: Arc<AuxBuses>,
    /// Each bus's effects (slot, effect, on), its RTPC values last given them.
    fx: Vec<Vec<(u8, RoomVerb, bool)>>,
    vals: Vec<Vec<f32>>,
    /// Each mix bus's effects (effect, on).
    mix_fx: Vec<Vec<(Effect, bool)>>,
    frame: [f32; 2],
    at: usize,
    n: u32,
}

impl Decodable for AuxSound {
    type Decoder = AuxDecoder;

    fn decoder(&self) -> AuxDecoder {
        let fx = self.aux.buses.iter().map(|b| b.fx.iter().map(|(s, r)| (*s, r.clone(), false)).collect()).collect();
        let vals = self.aux.buses.iter().map(|b| vec![f32::NAN; b.params.len()]).collect();
        let mix_fx = self
            .aux
            .mix
            .iter()
            .map(|m| {
                m.fx.iter()
                    .map(|e| {
                        let mut e = e.clone();
                        e.set_rate(48000.0);
                        (e, false)
                    })
                    .collect()
            })
            .collect();
        self.aux.running.store(true, Ordering::Relaxed);
        AuxDecoder { aux: self.aux.clone(), fx, vals, mix_fx, frame: [0.0; 2], at: 2, n: 0 }
    }
}

impl AuxDecoder {
    fn fill(&mut self) {
        let c = self.aux.clock.load(Ordering::Relaxed) as usize % RING;
        let block = self.n.is_multiple_of(256);
        self.n = self.n.wrapping_add(1);
        let mut out = [f32::from_bits(self.aux.passed[2 * c].swap(0, Ordering::Relaxed)), f32::from_bits(self.aux.passed[2 * c + 1].swap(0, Ordering::Relaxed))];
        for (k, b) in self.aux.buses.iter().enumerate() {
            let mut x = [f32::from_bits(b.ring[2 * c].swap(0, Ordering::Relaxed)), f32::from_bits(b.ring[2 * c + 1].swap(0, Ordering::Relaxed))];
            let off = b.off.load(Ordering::Relaxed);
            // the RTPCs (Camera_Zoom on Reverb_Outdoor's), taken at Wwise's blocks
            if block {
                for (j, p) in b.params.iter().enumerate() {
                    let v = load_f(&p.2);
                    if v != self.vals[k][j] {
                        self.vals[k][j] = v;
                        if let Some(e) = self.fx[k].iter_mut().find(|e| e.0 == p.0) {
                            e.1.set_param(p.1, v);
                        }
                    }
                }
            }
            // each effect in place, in slot order, unless its bit or the bypass-all bit is set
            // (F056729, F056727: (all | slot) & 1)
            let mut active = false;
            for (slot, e, on) in &mut self.fx[k] {
                if off & (1 << *slot) != 0 || off & 0x10 != 0 {
                    // Wwise resets an effect as it is bypassed (F056727: Reset, vtable +0x10,
                    // when its last state was not bypassed)
                    if *on {
                        e.reset();
                        *on = false;
                    }
                } else {
                    *on = true;
                    active = true;
                    e.process(&mut x);
                }
            }
            // all bypassed: the bus outputs its buffer, the sends dry (F056730); the voices
            // pass their sends on themselves (`SendCtl::pass`)
            if active {
                let g = load_f(&b.gain);
                out[0] += x[0] * g;
                out[1] += x[1] * g;
            }
        }
        // the mix buses: their voices' sum through the effects not bypassed, in order (one
        // reset as it is bypassed, as above), then the bus volume (F056730 / F056702)
        for (k, m) in self.aux.mix.iter().enumerate() {
            let mut x = [f32::from_bits(m.ring[2 * c].swap(0, Ordering::Relaxed)), f32::from_bits(m.ring[2 * c + 1].swap(0, Ordering::Relaxed))];
            let off = m.off.load(Ordering::Relaxed);
            m.peak[0].fetch_max(x[0].abs().max(x[1].abs()).to_bits(), Ordering::Relaxed);
            for (j, (e, on)) in self.mix_fx[k].iter_mut().enumerate() {
                if off & (1 << j) != 0 {
                    if *on {
                        e.reset();
                        *on = false;
                    }
                } else {
                    *on = true;
                    e.process_frame(&mut x, 1.0);
                }
            }
            m.peak[1].fetch_max(x[0].abs().max(x[1].abs()).to_bits(), Ordering::Relaxed);
            let g = load_f(&m.gain);
            out[0] += x[0] * g;
            out[1] += x[1] * g;
        }
        self.aux.clock.fetch_add(1, Ordering::Relaxed);
        self.frame = out;
        self.at = 0;
    }
}

impl Iterator for AuxDecoder {
    type Item = Sample;

    #[inline]
    fn next(&mut self) -> Option<Sample> {
        if self.at >= 2 {
            self.fill();
        }
        self.at += 1;
        Some(self.frame[self.at - 1])
    }
}

impl Source for AuxDecoder {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> bevy::audio::ChannelCount {
        std::num::NonZero::new(2).unwrap()
    }

    fn sample_rate(&self) -> bevy::audio::SampleRate {
        std::num::NonZero::new(48000).unwrap()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }

    fn try_seek(&mut self, _: Duration) -> Result<(), rodio::source::SeekError> {
        Ok(())
    }
}

/// One voice's sound: its Ogg bytes (shared with the cache), its filters, whether it loops,
/// its buses' effects (in order, its bus's first; each decoder its own copy), its user sends
/// and the auxiliary buses (none: it has none).
#[derive(Asset, TypePath, Clone)]
pub struct WwiseSound {
    pub bytes: Arc<[u8]>,
    pub ctl: Arc<FilterCtl>,
    pub looped: bool,
    pub fx: Arc<[Effect]>,
    pub sends: Option<(Arc<SendCtl>, Arc<AuxBuses>)>,
}

/// A voice's sends being written: the 48 kHz frame its next one goes at, its last frame given
/// each bus, its gains (dry, pass, sends, pan) and the 48 kHz frames per source frame.
struct Sending {
    ctl: Arc<SendCtl>,
    aux: Arc<AuxBuses>,
    pos: f64,
    prev: [[f32; 2]; AUX_BUSES],
    dry: f32,
    pass: f32,
    send: [f32; AUX_BUSES],
    pan: Option<[f32; 2]>,
    step: f64,
    /// Its mix bus, its gain into it and its last frame given it.
    mix_bus: Option<usize>,
    mix: f32,
    mix_prev: [f32; 2],
    pass_prev: [f32; 2],
}

impl Sending {
    fn read(&mut self, rate: f32) {
        let c = &self.ctl;
        self.dry = load_f(&c.dry);
        self.pass = load_f(&c.pass);
        for (s, a) in self.send.iter_mut().zip(&c.send) {
            *s = load_f(a);
        }
        self.pan = c.spatial.load(Ordering::Relaxed).then(|| [load_f(&c.pan[0]), load_f(&c.pan[1])]);
        self.mix = load_f(&c.mix);
        self.step = 48000.0 / (rate as f64 * load_f(&c.speed).max(0.01) as f64);
    }

    /// A filtered frame's sends into the active buses' rings (as rodio pans it: spatial, its
    /// channels summed (ChannelVolume: not divided) x each ear's gain; else its first two
    /// channels, mono to both), resampled to 48 kHz; `bus`: the frame through its effects
    /// below its mix bus, into that one's ring the same way.
    fn write(&mut self, f: &[f32], bus: Option<&[f32]>) {
        if !self.aux.running.load(Ordering::Relaxed) {
            return;
        }
        let pan = self.pan;
        let panned = |f: &[f32]| match pan {
            Some(p) => {
                let m: f32 = f.iter().sum();
                [m * p[0], m * p[1]]
            }
            None => [f[0], *f.get(1).unwrap_or(&f[0])],
        };
        let v = panned(f);
        let clock = self.aux.clock.load(Ordering::Relaxed) as f64;
        if self.pos < clock + AHEAD_MIN || self.pos > clock + AHEAD_MAX {
            self.pos = clock + AHEAD;
            self.prev = [[0.0; 2]; AUX_BUSES];
            self.mix_prev = [0.0; 2];
            self.pass_prev = [0.0; 2];
        }
        let (p0, p1) = (self.pos, self.pos + self.step);
        let step = self.step;
        let lerp = |ring: &[AtomicU32], prev: [f32; 2], cur: [f32; 2]| {
            let mut j = p0.ceil();
            while j < p1 {
                let t = ((j - p0) / step) as f32;
                let slot = (j as u64 as usize) % RING;
                for ch in 0..2 {
                    add_f(&ring[2 * slot + ch], prev[ch] + (cur[ch] - prev[ch]) * t);
                }
                j += 1.0;
            }
        };
        for (k, b) in self.aux.buses.iter().enumerate().take(AUX_BUSES) {
            let g = self.send[k];
            let cur = [v[0] * g, v[1] * g];
            if g != 0.0 || self.prev[k] != [0.0; 2] {
                lerp(&b.ring, self.prev[k], cur);
            }
            self.prev[k] = cur;
        }
        if let (Some(m), Some(x)) = (self.mix_bus.and_then(|k| self.aux.mix.get(k)), bus) {
            let w = panned(x);
            let cur = [w[0] * self.mix, w[1] * self.mix];
            lerp(&m.ring, self.mix_prev, cur);
            self.mix_prev = cur;
            let cur = [v[0] * self.pass, v[1] * self.pass];
            if cur != [0.0; 2] || self.pass_prev != [0.0; 2] {
                lerp(&self.aux.passed, self.pass_prev, cur);
            }
            self.pass_prev = cur;
        }
        self.pos = p1;
    }
}


impl WwiseSound {
    fn ogg(&self) -> <AudioSource as Decodable>::Decoder {
        AudioSource { bytes: self.bytes.clone() }.decoder()
    }
}

/// How many frames between reads of the filter values.
const CTL_EVERY: u32 = 64;

pub struct Filtered {
    inner: <AudioSource as Decodable>::Decoder,
    sound: WwiseSound,
    filter: VoiceFilter,
    fx: Vec<Effect>,
    fx_off: u32,
    level: f32,
    sending: Option<Sending>,
    /// The frame being given out (its samples, how many, the next).
    frame: [f32; 8],
    n: usize,
    at: usize,
    frames: u32,
}

impl Decodable for WwiseSound {
    type Decoder = Filtered;

    fn decoder(&self) -> Filtered {
        let inner = self.ogg();
        let rate = inner.sample_rate().get() as f32;
        let mut filter = VoiceFilter::default();
        let (l, h) = self.ctl.get();
        filter.set(l, h, rate);
        let mut fx = self.fx.to_vec();
        fx.iter_mut().for_each(|e| e.set_rate(rate));
        let (fx_off, level) = self.ctl.get_fx();
        let sending = self.sends.as_ref().map(|(ctl, aux)| {
            let mut s = Sending { ctl: ctl.clone(), aux: aux.clone(), pos: 0.0, prev: [[0.0; 2]; AUX_BUSES], dry: 1.0, pass: 0.0, send: [0.0; AUX_BUSES], pan: None, step: 1.0, mix_bus: ctl.mix_bus, mix: 0.0, mix_prev: [0.0; 2], pass_prev: [0.0; 2] };
            s.read(rate);
            s
        });
        Filtered { inner, sound: self.clone(), filter, fx, fx_off, level, sending, frame: [0.0; 8], n: 0, at: 0, frames: 0 }
    }
}

impl Filtered {
    /// The next frame decoded, filtered and through the effects; false at the end.
    fn fill(&mut self) -> bool {
        let channels = (self.inner.channels().get() as usize).clamp(1, 8);
        let mut n = 0;
        let mut restarted = false;
        while n < channels {
            match self.inner.next() {
                Some(x) => {
                    self.frame[n] = x;
                    n += 1;
                }
                // the loop's next pass (from a frame's start), the filter running on through it
                None if self.sound.looped && n == 0 && !restarted => {
                    self.inner = self.sound.ogg();
                    restarted = true;
                }
                None => break,
            }
        }
        if n == 0 {
            return false;
        }
        self.frames += 1;
        if self.frames >= CTL_EVERY {
            self.frames = 0;
            let (l, h) = self.sound.ctl.get();
            self.filter.set(l, h, self.inner.sample_rate().get() as f32);
            (self.fx_off, self.level) = self.sound.ctl.get_fx();
            let rate = self.inner.sample_rate().get() as f32;
            if let Some(s) = self.sending.as_mut() {
                s.read(rate);
            }
        }
        let f = &mut self.frame[..n];
        if self.filter.active() {
            for (c, x) in f.iter_mut().enumerate() {
                *x = self.filter.process(c, *x);
            }
        }
        // the sends leave the voice before its bus's effects
        let mut sent = [0f32; 8];
        if self.sending.is_some() {
            sent[..n].copy_from_slice(f);
        }
        for (k, e) in self.fx.iter_mut().enumerate() {
            if self.fx_off & (1 << k) == 0 {
                e.process_frame(f, self.level);
            }
        }
        if let Some(s) = self.sending.as_mut() {
            let mixed = s.mix_bus.is_some();
            s.write(&sent[..n], mixed.then_some(&*f));
            // its dry bus's gain and what the bypassed auxiliary buses pass on (on a mix bus
            // none: the bus plays it, the pass ring its pass)
            if mixed {
                f.fill(0.0);
            } else {
                for (x, y) in f.iter_mut().zip(&sent[..n]) {
                    *x = *x * s.dry + *y * s.pass;
                }
            }
        }
        self.n = n;
        self.at = 0;
        true
    }
}

impl Iterator for Filtered {
    type Item = Sample;

    #[inline]
    fn next(&mut self) -> Option<Sample> {
        if self.at >= self.n && !self.fill() {
            return None;
        }
        self.at += 1;
        Some(self.frame[self.at - 1])
    }
}

impl Source for Filtered {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    fn channels(&self) -> bevy::audio::ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> bevy::audio::SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        if self.sound.looped { None } else { self.inner.total_duration() }
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        (self.n, self.at) = (0, 0);
        self.filter.reset();
        self.inner.try_seek(pos)
    }
}
