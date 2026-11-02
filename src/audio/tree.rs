//! The banks' sound hierarchy (bank version 112, Wwise 2016) and what an event plays.
//!
//! Read from the banks (found by their bytes, the format not documented):
//! - every node (sound 2, random / sequence container 5, switch container 6, actor-mixer 7,
//!   layer container 9) starts: FX (override u8, count u8, [bypass u8, count x 7]), a byte,
//!   output bus u32, parent u32, a flag byte, then its properties (count u8, ids, 4 byte values;
//!   0 volume dB, 2 pitch cents, 3 low pass, 0x3a loop count (0 forever), 0x3b initial delay s);
//!   a sound has its source first (plugin u32, stream type u8, source id u32, file id u32, file
//!   offset u32, size u32, flags u8: 22 bytes);
//! - a container's children are the nodes naming it parent: their list (count u32, ids) found in
//!   it by them; a random / sequence container has 24 bytes before it (loop count u16, ...,
//!   avoid repeat u16, transition mode u8, random mode u8, mode u8 (0 random, 1 sequence), flags
//!   u8 (bit 3 continuous)) and its playlist after it (count u16, (id u32, weight i32)); a switch
//!   container has 10 before it (group type u8 (0 switch, 1 state), group u32, default u32, u8)
//!   and its switches after it (count u32, (switch u32, count u32, ids));
//! - an event: count u32, action ids; an action: type u16 (0x0403 play, 0x0102 / 0x0103 stop,
//!   0x1204 set state), target u32, ...; a set state: its group and state after its properties.

use crate::bnk::{Bank, Object};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Props {
    pub volume: f32,
    pub pitch: f32,
    /// Low-pass and high-pass filter (AkPropID 0x03 / 0x04, Wwise's 0 - 100 scale; 0 none).
    pub lpf: f32,
    pub hpf: f32,
    /// Its output bus when it overrides its parent's (0: its parent's).
    pub bus: u32,
    /// Times played (0 forever), when set.
    pub loops: Option<u32>,
    pub delay: f32,
    /// Its user auxiliary send volumes (AkPropID 0x12 - 0x15, dB; relative, summed up the
    /// hierarchy as the volume).
    pub aux_send: [f32; 4],
    /// Its user auxiliary sends when it has its own (the aux bits after its positioning: bit 2
    /// it overrides its parent's, bit 3 it has them; then 4 aux bus ids): (overrides, buses).
    pub aux: Option<(bool, [u32; 4])>,
}

#[derive(Clone, Debug)]
pub enum Kind {
    /// A sound: its source (a WEM in some bank), or silence.
    Sound { source: u32, silent: bool },
    /// Random (or sequence) container: its playlist (child, weight), whether it plays them one
    /// after another (continuous), how often it loops (0 forever).
    /// Between children of a continuous one: the transition (AkTransitionMode: 0 none, 1 / 2
    /// cross-fade, 3 delay, 4 sample accurate, 5 trigger rate), its time and random offset (ms,
    /// min .. max).
    RanSeq {
        random: bool,
        continuous: bool,
        loops: u16,
        avoid_repeat: u16,
        playlist: Vec<(u32, i32)>,
        transition: (u8, f32, f32, f32),
        /// AkRandomMode: shuffle (1) else standard (0).
        shuffle: bool,
        /// Its bit vector: 0x01 using weights, 0x02 reset the playlist at each play, 0x04
        /// restart backward, 0x08 continuous, 0x10 global (one history for every game object).
        flags: u8,
    },
    /// Switch container: its group (a state group when `state`), default, switch -> children.
    Switch { state: bool, group: u32, default: u32, map: Vec<(u32, Vec<u32>)> },
    /// Layer container: all its children at once.
    Layer,
    /// Actor-mixer: not played itself.
    Mixer,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub parent: u32,
    pub props: Props,
    pub children: Vec<u32>,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub enum Action {
    Play(u32),
    Stop(u32),
    SetState { group: u32, state: u32 },
    /// Set (or reset, to none) a property on a node and what is under it: AkActionType 0x08 /
    /// 0x09 pitch (cents), 0x0a / 0x0b volume (dB), 0x0c / 0x0d a bus's volume (dB), 0x0e /
    /// 0x0f low-pass; `offset` its AkValueMeaning 2 (added to the node's own) else absolute
    /// (1, independent of it).
    SetProp { target: u32, prop: Prop, value: Option<f32>, offset: bool },
    /// Bypass (or not) the effects of a node or bus (AkActionType 0x1a bypass, 0x1b reset to
    /// the bank's): `mask` the slots (bit n slot n, bit 4 all of them). Its bytes after its
    /// properties and ranged ones: bypass u8, mask u8.
    BypassFx { target: u32, bypass: Option<bool>, mask: u8 },
    Other(u16),
}

/// The properties a set-property action changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prop {
    Pitch,
    Volume,
    LowPass,
    /// A bus's volume (dB; AkActionType 0x0c set / 0x0d reset, the target a bus).
    BusVolume,
}

/// The hierarchies of the banks loaded.
#[derive(Default)]
pub struct Library {
    pub nodes: HashMap<u32, Node>,
    pub events: HashMap<u32, Vec<Action>>,
    /// A play or stop action's fade (s; its property 0x0f, ms) by (event, target).
    pub fades: HashMap<(u32, u32), f32>,
    /// The attenuations (HIRC kind 14) by id, and the nodes naming one in their positioning.
    pub attenuations: HashMap<u32, Attenuation>,
    pub node_attenuation: HashMap<u32, u32>,
    /// The game parameters (Init.bnk's STMG: id, default value), each node's RTPCs, and the
    /// layers each layer container's child is associated with.
    pub params: HashMap<u32, f32>,
    pub rtpcs: HashMap<u32, Vec<Rtpc>>,
    pub layers: HashMap<u32, Vec<LayerFx>>,
    /// The buses (HIRC 8, auxiliary 20; Init.bnk) by id.
    pub buses: HashMap<u32, Bus>,
    /// The effects (HIRC 18 share sets, 19 custom; Init.bnk): their plugin id (AkPluginID:
    /// company << 16 | type << 4 | 3 an effect) and parameter block (bank v112: plugin u32,
    /// size u32, the block, then media and RTPCs).
    pub effects: HashMap<u32, (u32, Vec<u8>)>,
    /// The effects' RTPCs (after the parameter block: media count u8 (index u8, source id u32
    /// each), RTPCs count u16, entries as a node's; the property byte the plugin's parameter id,
    /// F058470 for RoomVerb). Kenshi's: Reverb_Outdoor's RoomVerb (1013619388) by Camera_Zoom,
    /// its stereo width (0x10), dry (0x3c) and reverb (0x3e) levels.
    pub effect_rtpcs: HashMap<u32, Vec<Rtpc>>,
}

/// A bus (HIRC kind 8, an auxiliary bus 20; bank v112, CAkBus::SetInitialValues): its parent
/// bus u32 (0 the master), its properties (count u8, ids, 4 byte values: 0x00 voice volume,
/// 0x05 bus volume dB, 0x03 / 0x04 low / high-pass, 0x1a - 0x1f HDR), positioning and
/// instance bits (2 u8), max instances u16, channel config u32, HDR bits u8, ducking (recovery
/// time ms i32, max duck volume f32, count u32, (bus u32, volume f32, fade out / in ms i32,
/// curve u8, property u8)), effects (count u8, [bypass bits u8, (slot u8, effect id u32,
/// share set u8, rendered u8)]), the mixer plugin (id u32, share set u8) and an attachment
/// byte, RTPCs (count u16, as a node's), states.
///
/// Kenshi's (Init.bnk): the master (3803692087) over Music (3127962312, -4 dB, its volume by
/// User_Volume_Music), SFX (1502772432, User_Volume_SFX) with the footsteps' (16064149, +6 dB,
/// Footstep_Volume) and another (1919282061, a parametric EQ) under it, ambience
/// (2508418636, User_Volume_Ambient_SFX), VO (2018813558, User_Volume_VO; a compressor and an
/// EQ), UI (3217363488, User_Volume_UI), the reverbs Reverb_Indoor / Reverb_Outdoor (aux,
/// -9 dB) and the secondary master (805203703). No ducking.
#[derive(Clone, Debug, Default)]
pub struct Bus {
    pub parent: u32,
    /// Volume (voice volume 0x00 plus bus volume 0x05), dB; the filters (0 - 100).
    pub volume: f32,
    /// Its voice volume alone (0x00, dB).
    pub voice_volume: f32,
    pub lpf: f32,
    pub hpf: f32,
    /// Its effects (slot, effect id, share set) and their bypass bits (bit n slot n, bit 4 all).
    pub fx: Vec<(u8, u32, bool)>,
    pub fx_bypass: u8,
    /// Its ducks (bus ducked, volume dB, fade out s, fade in s) and their recovery time (s).
    pub ducks: Vec<(u32, f32, f32, f32)>,
    pub recovery: f32,
    pub rtpcs: Vec<Rtpc>,
}

impl Bus {
    fn parse(b: &[u8], params: &HashMap<u32, f32>) -> Option<Bus> {
        let mut bus = Bus { parent: u32le(b, 0)?, ..Bus::default() };
        let n = *b.get(4)? as usize;
        let ids = b.get(5..5 + n)?;
        for (k, &id) in ids.iter().enumerate() {
            let v = f32::from_bits(u32le(b, 5 + n + 4 * k)?);
            match id {
                0x00 | 0x05 => {
                    bus.volume += v;
                    if id == 0 {
                        bus.voice_volume = v;
                    }
                }
                0x03 => bus.lpf = v,
                0x04 => bus.hpf = v,
                _ => {}
            }
        }
        let mut p = 5 + 5 * n + 8 + 1;
        bus.recovery = u32le(b, p)? as i32 as f32 / 1000.0;
        p += 8;
        let ducks = u32le(b, p)? as usize;
        p += 4;
        for _ in 0..ducks.min(64) {
            let f = |k: usize| u32le(b, p + k);
            bus.ducks.push((f(0)?, f32::from_bits(f(4)?), f(8)? as i32 as f32 / 1000.0, f(12)? as i32 as f32 / 1000.0));
            p += 18;
        }
        let nfx = *b.get(p)? as usize;
        p += 1;
        if nfx > 0 {
            bus.fx_bypass = *b.get(p)?;
            p += 1;
            for _ in 0..nfx {
                bus.fx.push((*b.get(p)?, u32le(b, p + 1)?, *b.get(p + 5)? != 0));
                p += 7;
            }
        }
        p += 6;
        let nr = u16le(b, p)? as usize;
        p += 2;
        for _ in 0..nr.min(64) {
            let (r, end) = Rtpc::at(b, p, params)?;
            bus.rtpcs.push(r);
            p = end;
        }
        Some(bus)
    }
}

/// An attenuation (HIRC kind 14): its dry volume curve over distance (game units), the points
/// (distance, value, interpolation). Its bytes: cone enabled u8 (then 5 f32: inside, outside
/// angles, outside volume, low-pass, high-pass), the curve each property uses (7 i8: dry
/// volume, game and user wet volume, low-pass, spread, focus, high-pass; -1 none), the curves
/// (count u8; each scaling u8, count u16, (from f32, to f32, interpolation u32)), RTPCs.
/// A dB-scaled curve (scaling 2) keeps its values as linear amplitude - 1 (0 full, -1 silence).
/// Its low-pass and high-pass curves (the 4th and 7th uses; Wwise's 0 - 100 filter scale over
/// distance): every attenuation in Kenshi's banks but one has a low-pass curve (none near, 49 -
/// 100 at its end), none a high-pass one.
#[derive(Clone, Debug, Default)]
pub struct Attenuation {
    pub volume: Vec<(f32, f32, u32)>,
    pub db_scaled: bool,
    pub lpf: Vec<(f32, f32, u32)>,
    pub hpf: Vec<(f32, f32, u32)>,
}

impl Attenuation {
    fn parse(b: &[u8]) -> Option<Attenuation> {
        let mut p = if *b.first()? != 0 { 21 } else { 1 };
        let uses: Vec<i8> = b.get(p..p + 7)?.iter().map(|&x| x as i8).collect();
        p += 7;
        let n = *b.get(p)? as usize;
        p += 1;
        let mut curves = Vec::new();
        for _ in 0..n {
            let scaling = *b.get(p)?;
            let count = u16le(b, p + 1)? as usize;
            p += 3;
            let mut pts = Vec::new();
            for _ in 0..count {
                pts.push((f32::from_bits(u32le(b, p)?), f32::from_bits(u32le(b, p + 4)?), u32le(b, p + 8)?));
                p += 12;
            }
            curves.push((scaling, pts));
        }
        let curve = |u: i8| usize::try_from(u).ok().and_then(|k| curves.get(k).cloned()).unwrap_or((0, Vec::new()));
        let (scaling, volume) = curve(uses[0]);
        Some(Attenuation { volume, db_scaled: scaling == 2, lpf: curve(uses[3]).1, hpf: curve(uses[6]).1 })
    }

    /// The low-pass and high-pass (0 - 100) at `distance`: its curves (none: 0), as `gain`.
    pub fn filters(&self, distance: f32) -> (f32, f32) {
        let at = |c: &Vec<(f32, f32, u32)>| if c.is_empty() { 0.0 } else { curve_at(c, distance) };
        (at(&self.lpf), at(&self.hpf))
    }

    /// The gain (linear) at `distance`: its curve there (`curve_at`).
    pub fn gain(&self, distance: f32) -> f32 {
        if self.volume.is_empty() {
            return 1.0;
        }
        let v = curve_at(&self.volume, distance);
        if self.db_scaled { (1.0 + v).clamp(0.0, 1.0) } else { 10f32.powf(v / 20.0) }
    }
}

/// A curve's value at `x`, as Wwise's conversion table (F053549, 0x140a9cc60): at or before
/// its first point that point's value, past its last the last's; between two points the
/// first one's interpolation (AkCurveInterpolation): 4 linear, 9 constant (the first's value),
/// any other Wwise's fade curve (F053495, `music::interpolate`) of the way between them.
/// Kenshi's attenuations use log1 (2) and exp1 (6) segments as well (example curve_survey).
pub fn curve_at(pts: &[(f32, f32, u32)], x: f32) -> f32 {
    match pts {
        [] => 0.0,
        [only] => only.1,
        pts => {
            let k = pts.iter().position(|q| q.0 > x).unwrap_or(pts.len());
            if k == 0 {
                pts[0].1
            } else if k == pts.len() {
                pts[k - 1].1
            } else {
                let (a, b) = (pts[k - 1], pts[k]);
                if a.2 == 9 || b.0 <= a.0 {
                    a.1
                } else if a.2 == 4 {
                    a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)
                } else {
                    crate::music::interpolate((x - a.0) / (b.0 - a.0), a.1, b.1, a.2)
                }
            }
        }
    }
}

/// An RTPC: a game parameter's curve on a property of a node (and what is under it). Its bytes:
/// the parameter u32, its type u8 (0 a game parameter), accumulation u8, the property u8
/// (AkRTPC_ParameterID: 0 volume, 2 pitch, 3 low-pass, ...), the curve's id u32, scaling u8,
/// count u16, (from f32, to f32, interpolation u32). A dB-scaled (2) volume curve keeps linear
/// amplitude - 1, as an attenuation's.
#[derive(Clone, Debug)]
pub struct Rtpc {
    pub param: u32,
    pub prop: u8,
    pub db_scaled: bool,
    pub curve: Vec<(f32, f32, u32)>,
}

impl Rtpc {
    /// Its curve at `x`, as the value it sets: a dB-scaled curve's (linear amplitude - 1) as
    /// dB (an effect parameter's; -96.3 dB and below for silence).
    pub fn value(&self, x: f32) -> f32 {
        let y = curve_at(&self.curve, x);
        if self.db_scaled { 20.0 * (1.0 + y).max(1.5e-5).log10() } else { y }
    }

    /// The entry at `i`, when its bytes read as one (a known parameter, a valid curve); and
    /// where it ends.
    fn at(b: &[u8], i: usize, known: &HashMap<u32, f32>) -> Option<(Rtpc, usize)> {
        let param = u32le(b, i)?;
        if !known.contains_key(&param) || *b.get(i + 4)? != 0 || *b.get(i + 5)? > 3 || *b.get(i + 6)? >= 0x80 {
            return None;
        }
        let prop = b[i + 6];
        let scaling = *b.get(i + 11)?;
        let n = u16le(b, i + 12)? as usize;
        if scaling > 4 || n == 0 || n > 64 {
            return None;
        }
        let mut curve = Vec::new();
        let mut p = i + 14;
        for _ in 0..n {
            let (x, y, interp) = (f32::from_bits(u32le(b, p)?), f32::from_bits(u32le(b, p + 4)?), u32le(b, p + 8)?);
            if interp > 9 || !x.is_finite() || !y.is_finite() || curve.last().is_some_and(|q: &(f32, f32, u32)| q.0 > x) {
                return None;
            }
            curve.push((x, y, interp));
            p += 12;
        }
        Some((Rtpc { param, prop, db_scaled: scaling == 2, curve }, p))
    }
}

/// A layer of a layer container, on the children it is associated with: its RTPCs, and its
/// cross-fade curve (the parameter, the child's gain over it).
#[derive(Clone, Debug, Default)]
pub struct LayerFx {
    pub rtpcs: Vec<Rtpc>,
    pub cross: Option<(u32, Vec<(f32, f32, u32)>)>,
}

fn u16le(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The node header at `o`: (parent, properties).
fn header(b: &[u8], o: usize) -> Option<(u32, Props)> {
    let nfx = *b.get(o + 1)? as usize;
    let mut p = o + 2 + if nfx > 0 { 1 + 7 * nfx } else { 0 };
    let bus = u32le(b, p + 1)?;
    p += 1 + 4;
    let parent = u32le(b, p)?;
    p += 4 + 1;
    let n = *b.get(p)? as usize;
    let ids = b.get(p + 1..p + 1 + n)?;
    let vals = p + 1 + n;
    let mut props = Props { bus, ..Props::default() };
    for (k, &id) in ids.iter().enumerate() {
        let raw = u32le(b, vals + 4 * k)?;
        let f = f32::from_bits(raw);
        match id {
            0x00 => props.volume = f,
            0x02 => props.pitch = f,
            0x03 => props.lpf = f,
            0x04 => props.hpf = f,
            0x3a => props.loops = Some(raw),
            0x3b => props.delay = f,
            0x12..=0x15 => props.aux_send[(id - 0x12) as usize] = f,
            _ => {}
        }
    }
    props.aux = aux_params(b, vals + 4 * n);
    Some((parent, props))
}

/// A node's user auxiliary sends, from the end of its properties (`p`): its ranged properties
/// (count u8, ids, 8-byte ranges), its positioning (bits u8: bit 0 it overrides its parent's,
/// bit 3 3D, bit 5 a 3D path; overriding in 3D: 3D bits u8, attenuation u32, and with a path
/// its mode u8, transition s32, vertices (count u32, 16 bytes each), playlist (count u32, 8
/// bytes each) and a 12-byte range per playlist item), then the aux bits (bit 0 / 1 game-defined
/// sends, bit 2 it overrides its parent's user sends, bit 3 it has them: 4 aux bus ids u32).
/// (assumption) The positioning layout read from Kenshi's banks (bank v112): the nodes with
/// their own sends all parse to aux buses this way.
fn aux_params(b: &[u8], p: usize) -> Option<(bool, [u32; 4])> {
    let n = *b.get(p)? as usize;
    let mut p = p + 1 + 9 * n;
    let pos = *b.get(p)?;
    p += 1;
    if pos & 0x01 != 0 && pos & 0x08 != 0 {
        p += 1 + 4;
        if pos & 0x20 != 0 {
            p += 1 + 4;
            let verts = u32le(b, p)? as usize;
            p += 4 + 16 * verts.min(4096);
            let items = u32le(b, p)? as usize;
            p += 4 + 8 * items.min(4096) + 12 * items.min(4096);
        }
    }
    let bits = *b.get(p)?;
    if bits & 0x08 == 0 {
        return (bits & 0x04 != 0).then_some((true, [0; 4]));
    }
    let ids = [u32le(b, p + 1)?, u32le(b, p + 5)?, u32le(b, p + 9)?, u32le(b, p + 13)?];
    Some((bits & 0x04 != 0, ids))
}

impl Library {
    /// Add a bank's hierarchy.
    pub fn add(&mut self, bank: &Bank) {
        let objects: HashMap<u32, &Object> = bank.objects.iter().map(|o| (o.id, o)).collect();
        // the game parameters and their defaults (STMG, after the state and switch groups:
        // count u32, (id u32, default f32, ramp type u32, ramp up f32, down f32, built-in u8))
        if let Some(r) = bank.stmg.clone() {
            let b = &bank.bytes[r];
            // (assumption) the list found as the one whose count fits the chunk's end exactly
            if let Some(at) = (0..b.len().saturating_sub(4)).find(|&i| u32le(b, i).is_some_and(|n| n > 0 && i + 4 + 21 * n as usize == b.len())) {
                let n = u32le(b, at).unwrap_or(0) as usize;
                for k in 0..n {
                    let e = at + 4 + 21 * k;
                    if let (Some(id), Some(v)) = (u32le(b, e), u32le(b, e + 4)) {
                        self.params.insert(id, f32::from_bits(v));
                    }
                }
            }
        }
        for o in bank.objects.iter().filter(|o| o.kind == 8 || o.kind == 20) {
            if let Some(b) = Bus::parse(bank.body(o), &self.params) {
                self.buses.insert(o.id, b);
            }
        }
        for o in bank.objects.iter().filter(|o| o.kind == 18 || o.kind == 19) {
            let b = bank.body(o);
            if let (Some(plugin), Some(n)) = (u32le(b, 0), u32le(b, 4))
                && let Some(params) = b.get(8..8 + n as usize)
            {
                self.effects.insert(o.id, (plugin, params.to_vec()));
                let mut p = 8 + n as usize;
                let media = *b.get(p).unwrap_or(&0) as usize;
                p += 1 + 5 * media;
                let nr = u16le(b, p).unwrap_or(0) as usize;
                p += 2;
                let mut rs = Vec::new();
                for _ in 0..nr.min(64) {
                    let Some((r, end)) = Rtpc::at(b, p, &self.params) else { break };
                    rs.push(r);
                    p = end;
                }
                if !rs.is_empty() {
                    self.effect_rtpcs.insert(o.id, rs);
                }
            }
        }
        for o in bank.objects.iter().filter(|o| o.kind == 14) {
            if let Some(a) = Attenuation::parse(bank.body(o)) {
                self.attenuations.insert(o.id, a);
            }
        }
        let known = |id: u32| objects.contains_key(&id) || self.nodes.contains_key(&id);
        let mut parsed: Vec<(u32, u8, u32, Props, usize)> = Vec::new();
        for o in &bank.objects {
            let b = bank.body(o);
            match o.kind {
                2 => {
                    // the header after the source (a source plugin's has its parameters first)
                    let heads: &[usize] = if u32le(b, 0) == Some(0x0065_0002) { &[26, 27, 30, 34, 22] } else { &[22, 26, 27, 30, 34] };
                    for &h in heads {
                        if let Some((parent, props)) = header(b, h)
                            && (parent == 0 || known(parent))
                        {
                            parsed.push((o.id, 2, parent, props, h));
                            break;
                        }
                    }
                }
                5 | 6 | 7 | 9 => {
                    if let Some((parent, props)) = header(b, 0) {
                        parsed.push((o.id, o.kind, parent, props, 0));
                    }
                }
                _ => {}
            }
        }
        let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
        for (id, _, parent, _, _) in &parsed {
            kids.entry(*parent).or_default().push(*id);
        }
        for (id, kind, parent, props, _) in parsed {
            let b = bank.body(objects[&id]);
            let children = kids.get(&id).cloned().unwrap_or_default();
            // the child list in the container's bytes
            let list_at = || -> Option<usize> {
                let n = children.len();
                if n == 0 {
                    return None;
                }
                (0..b.len().saturating_sub(4 + 4 * n)).find(|&i| u32le(b, i) == Some(n as u32) && (0..n).all(|j| u32le(b, i + 4 + 4 * j).is_some_and(|c| children.contains(&c))))
            };
            let kind_layer = kind == 9;
            let kind = match kind {
                2 => Kind::Sound { source: u32le(b, 5).unwrap_or(0), silent: u32le(b, 0) == Some(0x0065_0002) },
                5 => match list_at() {
                    Some(i) if i >= 24 => {
                        let s = i - 24;
                        let loops = u16le(b, s).unwrap_or(1);
                        let avoid_repeat = u16le(b, s + 18).unwrap_or(0);
                        let f = |k: usize| u32le(b, s + k).map_or(0.0, f32::from_bits);
                        let transition = (b[s + 20], f(6), f(10), f(14));
                        let mode = b[s + 22];
                        let flags = b[s + 23];
                        let mut playlist = Vec::new();
                        let mut p = i + 4 + 4 * children.len();
                        let count = u16le(b, p).unwrap_or(0) as usize;
                        p += 2;
                        for _ in 0..count {
                            if let (Some(c), Some(w)) = (u32le(b, p), u32le(b, p + 4)) {
                                playlist.push((c, w as i32));
                            }
                            p += 8;
                        }
                        if playlist.is_empty() {
                            playlist = children.iter().map(|&c| (c, 50000)).collect();
                        }
                        Kind::RanSeq { random: mode == 0, continuous: flags & 0x08 != 0, loops, avoid_repeat, playlist, transition, shuffle: b[s + 21] == 1, flags }
                    }
                    _ => Kind::RanSeq {
                        random: true,
                        continuous: false,
                        loops: 1,
                        avoid_repeat: 0,
                        playlist: children.iter().map(|&c| (c, 50000)).collect(),
                        transition: (0, 0.0, 0.0, 0.0),
                        shuffle: false,
                        flags: 0,
                    },
                },
                6 => match list_at() {
                    Some(i) if i >= 10 => {
                        let s = i - 10;
                        let state = b[s] == 1;
                        let group = u32le(b, s + 1).unwrap_or(0);
                        let default = u32le(b, s + 5).unwrap_or(0);
                        let mut p = i + 4 + 4 * children.len();
                        let groups = u32le(b, p).unwrap_or(0) as usize;
                        p += 4;
                        let mut map = Vec::new();
                        for _ in 0..groups.min(4096) {
                            let (Some(sw), Some(n)) = (u32le(b, p), u32le(b, p + 4)) else { break };
                            p += 8;
                            let items: Vec<u32> = (0..n as usize).filter_map(|k| u32le(b, p + 4 * k)).collect();
                            p += 4 * n as usize;
                            map.push((sw, items));
                        }
                        Kind::Switch { state, group, default, map }
                    }
                    _ => Kind::Switch { state: false, group: 0, default: 0, map: Vec::new() },
                },
                9 => Kind::Layer,
                _ => Kind::Mixer,
            };
            // its RTPCs: the entries in its bytes (before a layer container's child list; the
            // layers after it, read in turn: count u32, (id u32, RTPCs (count u16, entries), the
            // cross-fade parameter u32, type u8, children count u32, (child u32, count u32,
            // points)))
            let list_end = if kind_layer { list_at().map(|i| i + 4 + 4 * children.len()) } else { None };
            let mut found = Vec::new();
            let mut i = 0;
            while i + 14 < list_end.map_or(b.len(), |e| e.min(b.len())) {
                match Rtpc::at(b, i, &self.params) {
                    Some((r, end)) => {
                        found.push(r);
                        i = end;
                    }
                    None => i += 1,
                }
            }
            if !found.is_empty() {
                self.rtpcs.insert(id, found);
            }
            if let Some(mut p) = list_end {
                let read = |p: &mut usize, params: &HashMap<u32, f32>| -> Option<Vec<(u32, LayerFx)>> {
                    let n = u32le(b, *p)? as usize;
                    *p += 4;
                    let mut out = Vec::new();
                    for _ in 0..n.min(64) {
                        *p += 4;
                        let m = u16le(b, *p)? as usize;
                        *p += 2;
                        let mut fx = LayerFx::default();
                        for _ in 0..m {
                            let (r, end) = Rtpc::at(b, *p, params)?;
                            fx.rtpcs.push(r);
                            *p = end;
                        }
                        let cross = u32le(b, *p)?;
                        *p += 5;
                        let k = u32le(b, *p)? as usize;
                        *p += 4;
                        for _ in 0..k.min(256) {
                            let child = u32le(b, *p)?;
                            let c = u32le(b, *p + 4)? as usize;
                            *p += 8;
                            let mut pts = Vec::new();
                            for _ in 0..c.min(64) {
                                pts.push((f32::from_bits(u32le(b, *p)?), f32::from_bits(u32le(b, *p + 4)?), u32le(b, *p + 8)?));
                                *p += 12;
                            }
                            let mut f = fx.clone();
                            f.cross = (cross != 0 && !pts.is_empty()).then_some((cross, pts));
                            out.push((child, f));
                        }
                    }
                    Some(out)
                };
                if let Some(out) = read(&mut p, &self.params) {
                    for (child, f) in out {
                        self.layers.entry(child).or_default().push(f);
                    }
                }
            }
            // (assumption) its attenuation: the first attenuation id in its bytes (in its
            // positioning, after the properties); a node without one takes its parent's
            if let Some(a) = (0..b.len().saturating_sub(3)).filter_map(|i| u32le(b, i)).find(|v| self.attenuations.contains_key(v)) {
                self.node_attenuation.insert(id, a);
            }
            self.nodes.insert(id, Node { parent, props, children, kind });
        }
        // events and their actions
        for o in bank.objects.iter().filter(|o| o.kind == 4) {
            let b = bank.body(o);
            let n = u32le(b, 0).unwrap_or(0) as usize;
            let mut acts = Vec::new();
            for k in 0..n.min(256) {
                let Some(aid) = u32le(b, 4 + 4 * k) else { break };
                let Some(a) = objects.get(&aid) else { continue };
                let ab = bank.body(a);
                let (Some(t), Some(target)) = (u16le(ab, 0), u32le(ab, 2)) else { continue };
                // its properties (after the bus flag): the fade time (0x0f, ms)
                let n = *ab.get(7).unwrap_or(&0) as usize;
                for k in 0..n {
                    if ab.get(8 + k) == Some(&0x0f)
                        && let Some(ms) = u32le(ab, 8 + n + 4 * k)
                    {
                        self.fades.insert((o.id, target), ms as i32 as f32 / 1000.0);
                    }
                }
                acts.push(match t {
                    0x0403 => Action::Play(target),
                    0x0102 | 0x0103 | 0x0104 | 0x0105 => Action::Stop(target),
                    0x1204 => {
                        // after its properties: group, state
                        let mut p = 7;
                        let n = *ab.get(p).unwrap_or(&0) as usize;
                        p += 1 + 5 * n;
                        let m = *ab.get(p).unwrap_or(&0) as usize;
                        p += 1 + 9 * m;
                        Action::SetState { group: u32le(ab, p).unwrap_or(0), state: u32le(ab, p + 4).unwrap_or(0) }
                    }
                    t if matches!(t >> 8, 0x1a | 0x1b) && matches!(t & 0xff, 0x02..=0x05) => {
                        let mut p = 7;
                        let n = *ab.get(p).unwrap_or(&0) as usize;
                        p += 1 + 5 * n;
                        let m = *ab.get(p).unwrap_or(&0) as usize;
                        p += 1 + 9 * m;
                        let bypass = *ab.get(p).unwrap_or(&0) != 0;
                        let mask = *ab.get(p + 1).unwrap_or(&0x1f);
                        Action::BypassFx { target, bypass: (t >> 8 == 0x1a).then_some(bypass), mask }
                    }
                    t if matches!(t >> 8, 0x08..=0x0f) && matches!(t & 0xff, 0x02..=0x05) => {
                        // after its properties and ranged ones: the fade curve, the value
                        // meaning, the value (and its random range)
                        let mut p = 7;
                        let n = *ab.get(p).unwrap_or(&0) as usize;
                        p += 1 + 5 * n;
                        let m = *ab.get(p).unwrap_or(&0) as usize;
                        p += 1 + 9 * m;
                        let meaning = *ab.get(p + 1).unwrap_or(&1);
                        let value = u32le(ab, p + 2).map_or(0.0, f32::from_bits);
                        let prop = match t >> 8 {
                            0x08 | 0x09 => Prop::Pitch,
                            0x0a | 0x0b => Prop::Volume,
                            0x0c | 0x0d => Prop::BusVolume,
                            _ => Prop::LowPass,
                        };
                        let reset = (t >> 8) & 1 == 1;
                        Action::SetProp { target, prop, value: if reset { None } else { Some(value) }, offset: meaning == 2 }
                    }
                    t => Action::Other(t),
                });
            }
            self.events.insert(o.id, acts);
        }
    }

    /// The RTPCs on node `id` and above it, at the parameters' values (`value`: the one set, or
    /// the parameter's default): the gain (linear) and pitch (cents) they give. A layer's on the
    /// children associated with it, with its cross-fade.
    pub fn rtpc_mix(&self, id: u32, value: &dyn Fn(u32) -> Option<f32>) -> (f32, f32) {
        let m = self.rtpc_all(id, value);
        (m.0, m.1)
    }

    /// [`Library::rtpc_mix`] with the filters: (gain, cents, low-pass, high-pass), the filters
    /// (AkRTPC_ParameterID 3 / 4, Wwise's 0 - 100) added up the hierarchy as its properties.
    /// (In Kenshi's banks: a low-pass by Movement_Speed on the footsteps' armour switch, 32 at
    /// rest to none from 50; one by Camera_Zoom on a weather layer, none zoomed in to 29 zoomed
    /// out.)
    pub fn rtpc_all(&self, mut id: u32, value: &dyn Fn(u32) -> Option<f32>) -> (f32, f32, f32, f32) {
        let mut m = (1.0f32, 0.0f32, 0.0f32, 0.0f32);
        let at = |p: u32| value(p).or_else(|| self.params.get(&p).copied()).unwrap_or(0.0);
        let apply = |r: &Rtpc, m: &mut (f32, f32, f32, f32)| {
            let y = curve_at(&r.curve, at(r.param));
            match r.prop {
                0 => m.0 *= if r.db_scaled { (1.0 + y).max(0.0) } else { 10f32.powf(y / 20.0) },
                2 => m.1 += y,
                3 => m.2 += y,
                4 => m.3 += y,
                _ => {}
            }
        };
        for _ in 0..32 {
            for r in self.rtpcs.get(&id).into_iter().flatten() {
                apply(r, &mut m);
            }
            for l in self.layers.get(&id).into_iter().flatten() {
                for r in &l.rtpcs {
                    apply(r, &mut m);
                }
                if let Some((p, pts)) = &l.cross {
                    m.0 *= curve_at(pts, at(*p)).clamp(0.0, 1.0);
                }
            }
            match self.nodes.get(&id) {
                Some(n) => id = n.parent,
                None => break,
            }
        }
        m
    }

    /// The low-pass and high-pass (Wwise's 0 - 100) a node plays with from its properties: its
    /// own and its parents' summed (relative properties, as volume and pitch).
    pub fn filters(&self, mut id: u32) -> (f32, f32) {
        let (mut l, mut h) = (0.0, 0.0);
        for _ in 0..32 {
            let Some(n) = self.nodes.get(&id) else { break };
            l += n.props.lpf;
            h += n.props.hpf;
            id = n.parent;
        }
        (l, h)
    }

    /// The user auxiliary sends of node `id` (CAkParameterNodeBase's aux params): the aux buses
    /// of the nearest node (itself or a parent) that overrides its parent's (aux bits bit 2) or
    /// has no parent, with the send volumes (dB) of it and its parents summed. In Kenshi's
    /// banks: the SFX_General actor-mixers 7932003 / 990639368 and the VO actor-mixer 346005340
    /// send to Reverb_Indoor (603224157) and Reverb_Outdoor (1578973140) at 0 dB; an indoor
    /// ambience switch (12666088, a 3D path) to Reverb_Indoor alone at -3 dB.
    pub fn aux_sends(&self, id: u32) -> Vec<(u32, f32)> {
        let mut vol = [0f32; 4];
        let mut buses = None;
        let mut n = id;
        for _ in 0..32 {
            let Some(node) = self.nodes.get(&n) else { break };
            for (v, a) in vol.iter_mut().zip(node.props.aux_send) {
                *v += a;
            }
            if buses.is_none() && (node.props.aux.is_some_and(|a| a.0) || node.parent == 0 || !self.nodes.contains_key(&node.parent)) {
                buses = Some(node.props.aux.map_or([0; 4], |a| a.1));
            }
            n = node.parent;
        }
        buses.unwrap_or_default().iter().zip(vol).filter(|(b, _)| **b != 0).map(|(b, v)| (*b, v)).collect()
    }

    /// The bus node `id` plays on: its own (an override) or its nearest parent's.
    pub fn bus_of(&self, mut id: u32) -> Option<u32> {
        for _ in 0..32 {
            let n = self.nodes.get(&id)?;
            if n.props.bus != 0 {
                return Some(n.props.bus);
            }
            id = n.parent;
        }
        None
    }

    /// A bus's gain (linear) and filters (0 - 100) with its parents' up to the master: their
    /// volumes and their volume RTPCs (AkRTPC_ParameterID 0 volume, 5 bus volume) at the
    /// parameters' values (`value`, else their defaults), their low / high-pass.
    pub fn bus_mix(&self, mut id: u32, value: &dyn Fn(u32) -> Option<f32>) -> (f32, f32, f32) {
        let (mut gain, mut lpf, mut hpf) = (1.0f32, 0.0f32, 0.0f32);
        let at = |p: u32| value(p).or_else(|| self.params.get(&p).copied()).unwrap_or(0.0);
        for _ in 0..16 {
            let Some(b) = self.buses.get(&id) else { break };
            gain *= 10f32.powf(b.volume / 20.0);
            lpf += b.lpf;
            hpf += b.hpf;
            for r in &b.rtpcs {
                let y = curve_at(&r.curve, at(r.param));
                match r.prop {
                    0 | 5 => gain *= if r.db_scaled { (1.0 + y).max(0.0) } else { 10f32.powf(y / 20.0) },
                    3 => lpf += y,
                    4 => hpf += y,
                    _ => {}
                }
            }
            id = b.parent;
        }
        (gain, lpf, hpf)
    }

    /// The voice volume of bus `id` and its parents (their properties 0x00 and the RTPCs on
    /// them; not their bus volumes 0x05): Wwise applies it to each voice on the bus (F055630
    /// caches F055624(bus, 1 = the whole tree, 0x00) at bus +0x13c, added to the voice's own
    /// volume: F054960), so a voice has it at its user sends as well. Kenshi's volume options
    /// are such RTPCs.
    pub fn bus_voice_gain(&self, mut id: u32, value: &dyn Fn(u32) -> Option<f32>) -> f32 {
        let mut gain = 1.0f32;
        let at = |p: u32| value(p).or_else(|| self.params.get(&p).copied()).unwrap_or(0.0);
        for _ in 0..16 {
            let Some(b) = self.buses.get(&id) else { break };
            gain *= 10f32.powf(b.voice_volume / 20.0);
            for r in b.rtpcs.iter().filter(|r| r.prop == 0) {
                let y = curve_at(&r.curve, at(r.param));
                gain *= if r.db_scaled { (1.0 + y).max(0.0) } else { 10f32.powf(y / 20.0) };
            }
            id = b.parent;
        }
        gain
    }

    /// The attenuation node `id` plays with: its own or its nearest parent's.
    pub fn attenuation(&self, mut id: u32) -> Option<&Attenuation> {
        for _ in 0..32 {
            if let Some(a) = self.node_attenuation.get(&id) {
                return self.attenuations.get(a);
            }
            id = self.nodes.get(&id)?.parent;
        }
        None
    }

    /// The volume (dB) and pitch (cents) a node plays at: its own and its parents' summed.
    pub fn mix(&self, mut id: u32) -> (f32, f32) {
        let (mut v, mut p) = (0.0, 0.0);
        for _ in 0..32 {
            let Some(n) = self.nodes.get(&id) else { break };
            v += n.props.volume;
            p += n.props.pitch;
            id = n.parent;
        }
        (v, p)
    }
}

/// A random / sequence container's playlist memory (Wwise's CAkRandomInfo / CAkSequenceInfo):
/// kept by the container (for its game object, or one for all when global) between plays, a
/// continuous play's own when it resets the playlist at each play.
#[derive(Clone, Debug, Default)]
pub struct PlaylistState {
    /// Random: the positions avoided (the last "avoid repeat" picks, oldest first), those
    /// played this round (shuffle), the picks made this pass.
    avoid: std::collections::VecDeque<usize>,
    played: Vec<bool>,
    picks: usize,
    /// Sequence: the last position played, and the direction (restart backward).
    last: Option<usize>,
    backward: bool,
}

impl PlaylistState {
    /// The container's next child, and whether picking it ends a pass through the playlist (a
    /// continuous container's loop counts passes):
    /// - random standard: by weight (equal ones unless it uses weights, its flag 0x01) among
    ///   the children not avoided; a pick is avoided for the next "avoid repeat" picks (at most
    ///   the playlist's length - 1, so one is always left); a pass is the playlist's length in
    ///   picks;
    /// - random shuffle: the same among those not played this round; a round (a pass) ends
    ///   when all are played, the avoided ones staying avoided into the next;
    /// - sequence: the next in order (the first at first); at the end the first again, or with
    ///   restart backward (0x04) back down the list (assumption: from the one before the end,
    ///   turning again at the first), each end a pass.
    pub fn next(&mut self, kind: &Kind, rand: &mut dyn FnMut() -> f32) -> Option<(u32, bool)> {
        let Kind::RanSeq { random, avoid_repeat, playlist, shuffle, flags, .. } = kind else { return None };
        let n = playlist.len();
        if n == 0 {
            return None;
        }
        if !*random {
            let i = match self.last {
                None => 0,
                Some(l) if !self.backward && l + 1 >= n => {
                    if flags & 0x04 != 0 && n > 1 {
                        self.backward = true;
                        n - 2
                    } else {
                        0
                    }
                }
                Some(l) if !self.backward => l + 1,
                Some(0) => {
                    self.backward = false;
                    1.min(n - 1)
                }
                Some(l) => l - 1,
            }
            .min(n - 1);
            self.last = Some(i);
            let end = if self.backward { i == 0 } else { i + 1 == n };
            return Some((playlist[i].0, end));
        }
        if self.played.len() != n {
            self.played = vec![false; n];
        }
        let keep = (*avoid_repeat as usize).min(n - 1);
        let weighted = flags & 0x01 != 0;
        let open: Vec<usize> = (0..n).filter(|i| !self.avoid.contains(i) && !(*shuffle && self.played[*i])).collect();
        let weight = |i: usize| if weighted { playlist[i].1.max(0) as f32 } else { 1.0 };
        let total: f32 = open.iter().map(|&i| weight(i)).sum();
        let i = if open.is_empty() {
            0
        } else if total <= 0.0 {
            open[((rand() * open.len() as f32) as usize).min(open.len() - 1)]
        } else {
            let mut x = rand() * total;
            *open.iter().find(|&&i| {
                x -= weight(i);
                x < 0.0
            }).unwrap_or(open.last().unwrap())
        };
        if keep > 0 {
            self.avoid.push_back(i);
            while self.avoid.len() > keep {
                self.avoid.pop_front();
            }
        }
        self.played[i] = true;
        self.picks += 1;
        let end = if *shuffle { self.played.iter().all(|&p| p) } else { self.picks >= n };
        if end {
            self.picks = 0;
            self.played.iter_mut().for_each(|p| *p = false);
        }
        Some((playlist[i].0, end))
    }
}

/// What a node plays, picked now: the sounds (source, node) to start together, and for a
/// continuous container the rest to follow one after another.
#[derive(Clone, Debug, Default)]
pub struct Pick {
    pub sounds: Vec<(u32, u32)>,
}

/// Switches and states set by the game (group -> value).
pub type Switches = HashMap<u32, u32>;

impl Library {
    /// The sounds node `id` plays now (a random container one of its children by weight, a
    /// switch container the children of the switch set, else its default; a layer all).
    pub fn pick(&self, id: u32, sw: &Switches, rand: &mut dyn FnMut() -> f32, out: &mut Pick, depth: u32) {
        if depth > 16 {
            return;
        }
        let Some(n) = self.nodes.get(&id) else { return };
        match &n.kind {
            Kind::Sound { source, silent } => {
                if !silent {
                    out.sounds.push((*source, id));
                }
            }
            Kind::RanSeq { random, playlist, .. } => {
                if playlist.is_empty() {
                    return;
                }
                let c = if *random {
                    let total: f32 = playlist.iter().map(|(_, w)| (*w).max(0) as f32).sum();
                    let mut x = rand() * total.max(1.0);
                    playlist.iter().find(|(_, w)| {
                        x -= (*w).max(0) as f32;
                        x <= 0.0
                    }).or(playlist.last()).map(|p| p.0)
                } else {
                    playlist.first().map(|p| p.0)
                };
                if let Some(c) = c {
                    self.pick(c, sw, rand, out, depth + 1);
                }
            }
            Kind::Switch { group, default, map, .. } => {
                let want = sw.get(group).copied().unwrap_or(*default);
                let items = map.iter().find(|(s, _)| *s == want).or_else(|| map.iter().find(|(s, _)| s == default)).map(|(_, i)| i.clone());
                for c in items.unwrap_or_default() {
                    self.pick(c, sw, rand, out, depth + 1);
                }
            }
            Kind::Layer => {
                for &c in &n.children {
                    self.pick(c, sw, rand, out, depth + 1);
                }
            }
            Kind::Mixer => {}
        }
    }

    /// Whether sound `id` loops: its own loop property (0x3a) at 0, forever. Wwise's loop is
    /// the sound's own, not inherited: a continuous container's loop count repeats its playlist
    /// (each child played once a turn, `Seq` in the game's player), it does not loop the sounds
    /// in it. (In Kenshi's banks only sounds carry 0x3a, all of them 0.)
    pub fn looped(&self, id: u32) -> bool {
        self.nodes.get(&id).is_some_and(|n| n.props.loops == Some(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_segments_by_their_interpolation() {
        // F053549: before / at the first point its value, past the last the last's
        let c = [(0.0, -10.0, 2), (10.0, 0.0, 6), (20.0, 10.0, 4), (30.0, 20.0, 9), (40.0, 0.0, 4)];
        assert_eq!(curve_at(&c, -5.0), -10.0);
        assert_eq!(curve_at(&c, 50.0), 0.0);
        // log1 (2): t (3 - t) / 2 of the way, exp1 (6): t (t + 1) / 2
        assert!((curve_at(&c, 5.0) - (-10.0 + 10.0 * 0.5 * 2.5 / 2.0)).abs() < 1e-5);
        assert!((curve_at(&c, 15.0) - 10.0 * 0.5 * 1.5 / 2.0).abs() < 1e-5);
        assert!((curve_at(&c, 25.0) - 15.0).abs() < 1e-5);
        // constant holds its first point's value
        assert_eq!(curve_at(&c, 39.0), 20.0);
    }

    fn ranseq(random: bool, shuffle: bool, avoid: u16, n: u32, flags: u8) -> Kind {
        Kind::RanSeq { random, continuous: true, loops: 0, avoid_repeat: avoid, playlist: (0..n).map(|c| (c, 50000)).collect(), transition: (0, 0.0, 0.0, 0.0), shuffle, flags }
    }

    fn rng() -> impl FnMut() -> f32 {
        let mut r = 0x9e37_79b9_7f4a_7c15u64;
        move || {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            (r % 1_000_000) as f32 / 1_000_000.0
        }
    }

    #[test]
    fn standard_avoids_the_last_n() {
        // the desert's day birds: 18 calls, avoid 6
        let k = ranseq(true, false, 6, 18, 0x1a);
        let (mut st, mut r) = (PlaylistState::default(), rng());
        let picks: Vec<u32> = (0..2000).map(|_| st.next(&k, &mut r).unwrap().0).collect();
        for w in picks.windows(7) {
            assert!(!w[..6].contains(&w[6]), "{w:?}");
        }
        // all of them still come
        for c in 0..18 {
            assert!(picks.contains(&c));
        }
    }

    #[test]
    fn avoid_capped_below_the_playlist() {
        let k = ranseq(true, false, 6, 3, 0);
        let (mut st, mut r) = (PlaylistState::default(), rng());
        let picks: Vec<u32> = (0..30).map(|_| st.next(&k, &mut r).unwrap().0).collect();
        // avoid 2 of 3: a fixed rotation
        for w in picks.windows(3) {
            assert!(w[0] != w[1] && w[1] != w[2] && w[0] != w[2]);
        }
    }

    #[test]
    fn shuffle_plays_all_each_round() {
        let k = ranseq(true, true, 2, 5, 0);
        let (mut st, mut r) = (PlaylistState::default(), rng());
        let mut all = Vec::new();
        for _ in 0..20 {
            let mut round: Vec<u32> = Vec::new();
            loop {
                let (c, end) = st.next(&k, &mut r).unwrap();
                round.push(c);
                if end {
                    break;
                }
            }
            let mut sorted = round.clone();
            sorted.sort();
            assert_eq!(sorted, vec![0, 1, 2, 3, 4]);
            all.extend(round);
        }
        for w in all.windows(3) {
            assert!(w[0] != w[2] && w[0] != w[1]);
        }
    }

    #[test]
    fn sequence_orders() {
        let mut st = PlaylistState::default();
        let mut r = rng();
        let k = ranseq(false, false, 0, 3, 0);
        let v: Vec<(u32, bool)> = (0..6).map(|_| st.next(&k, &mut r).unwrap()).collect();
        assert_eq!(v, vec![(0, false), (1, false), (2, true), (0, false), (1, false), (2, true)]);
        let mut st = PlaylistState::default();
        let k = ranseq(false, false, 0, 3, 0x04);
        let v: Vec<u32> = (0..8).map(|_| st.next(&k, &mut r).unwrap().0).collect();
        assert_eq!(v, vec![0, 1, 2, 1, 0, 1, 2, 1]);
    }
}
