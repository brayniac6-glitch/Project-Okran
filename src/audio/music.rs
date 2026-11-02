//! Wwise's interactive music (bank version 112): music segments (10), tracks (11), switch
//! containers (12) and playlist containers (13), and how they are played one after another.
//!
//! Read from the banks (found by their bytes; the layout as Wwise 2016 writes it):
//! - every music node but a track: flags u8, then the node base: FX (override u8, count u8,
//!   [bypass u8, count x 7]), attachment u8, output bus u32, parent u32, priority bits u8,
//!   properties (count u8, ids, 4-byte values), ranged properties (count u8, ids, 8-byte values),
//!   positioning bits u8 (bits 0 and 3: 3D bits u8, attenuation u32; bit 5 a path),
//!   aux bits u8 (bit 3: 4 aux busses u32), advanced settings (6 bytes),
//!   state groups (count u32 ...), RTPCs (count u16 ...); then its children (count u32, ids),
//!   its meter (grid period f64 ms, grid offset f64, tempo f32, beats a bar u8, beat value u8),
//!   a flag u8 and its stingers (count u32, 24 bytes each);
//! - a segment then: its duration (f64 ms) and markers (count u32, (id u32, position f64 ms,
//!   name length u32, name)): the first its entry cue, the last its exit cue;
//! - a track: flags u8, sources (count u32, 22 bytes each: plugin u32, stream type u8, source id
//!   u32, file id u32, file offset u32, size u32, flags u8), clips (count u32, (sub-track u32,
//!   source id u32, play at f64 ms, begin trim f64, end trim f64, source duration f64)), sub-track
//!   count u32, clip automation (count u32, (clip u32, type u32, points count u32, points 12
//!   bytes)), the node base, its type u8 (0 normal, 1 random step, 2 sequence step, 3 switch;
//!   a switch track then its group type u8, group u32, default u32, switches (count u32, ids)
//!   and fade parameters 28 bytes), look-ahead s32;
//! - a switch or playlist then its transition rules (count u32: sources (count u32, ids),
//!   destinations (count u32, ids), the source's rule (time s32 ms, fade curve u32, fade offset
//!   s32, sync type u32, cue filter u32, play post-exit u8), the destination's (time s32, curve
//!   u32, offset s32, cue filter u32, jump to u32, entry type u16, play pre-entry u8, match cue
//!   name u8), a transition segment flag u8 (then 30 bytes));
//! - a switch: continue playback u8, its decision tree (depth u32, group ids u32 x depth, group
//!   types u8 x depth, size u32, mode u8, then 12-byte nodes: key u32, a leaf's node u32 or a
//!   branch's first child u16 and child count u16, weight u16, probability u16);
//! - a playlist: its items in pre-order (count u32, (segment u32, item id u32, children u32,
//!   type u32 (0 continuous sequence, 1 step sequence, 2 continuous random, 3 step random, -1 a
//!   segment), loops s16 (0 forever), loop min s16, loop max s16, weight u32, avoid repeat u16,
//!   use weight u8, shuffle u8)).

use crate::bnk::{Bank, Object};
use crate::tree::Props;
use std::collections::HashMap;

/// A clip of a track: its sub-track, the source (a WEM) and where it plays in the segment (ms).
#[derive(Clone, Debug)]
pub struct Clip {
    pub sub_track: u32,
    pub source: u32,
    pub play_at: f64,
    pub begin_trim: f64,
    pub end_trim: f64,
    pub duration: f64,
}

/// One transition rule of a switch or playlist (times in ms; curves AkCurveInterpolation: 0
/// log3, 1 sine, 2 log1.41, 3 inverted S, 4 linear, 5 S, 6 exp1.41, 7 sine reciprocal, 8 exp3,
/// 9 constant).
#[derive(Clone, Debug, Default)]
pub struct Rule {
    pub src: Vec<u32>,
    pub dst: Vec<u32>,
    pub fade_out: i32,
    pub fade_out_curve: u32,
    pub fade_out_offset: i32,
    /// 0 immediate, 1 next grid, 2 next bar, 3 next beat, 4 next cue, 5 next custom cue, 6 entry
    /// cue, 7 exit cue.
    pub sync: u32,
    pub cue_filter: u32,
    pub play_post_exit: bool,
    pub fade_in: i32,
    pub fade_in_curve: u32,
    pub fade_in_offset: i32,
    pub dst_cue_filter: u32,
    pub jump_to: u32,
    /// AkEntryType: 0 entry cue, 1 same time as the source, 2 random cue, 3 random custom cue.
    pub entry_type: u16,
    pub play_pre_entry: bool,
    pub match_cue_name: bool,
    /// Its transition segment (bank v112: segment u32, fade in (time s32, curve u32, offset
    /// s32), fade out (the same), play pre-entry u8, play post-exit u8).
    pub segment: Option<TransitionSegment>,
}

/// A transition rule's segment, played between the source and the destination.
#[derive(Clone, Debug, Default)]
pub struct TransitionSegment {
    pub id: u32,
    pub fade_in: (i32, u32, i32),
    pub fade_out: (i32, u32, i32),
    pub play_pre_entry: bool,
    pub play_post_exit: bool,
}

/// A stinger of a music node (24 bytes: trigger u32, segment u32, sync u32 (as a rule's),
/// cue filter u32, don't repeat time s32 ms, segment look-ahead count u32).
#[derive(Clone, Debug)]
pub struct Stinger {
    pub trigger: u32,
    pub segment: u32,
    pub sync: u32,
    pub cue_filter: u32,
    pub dont_repeat: i32,
    pub look_ahead: u32,
}

/// A music node's meter: grid period and offset (ms), tempo, time signature, and whether it is
/// its own (the flag after it; else its parent's, F057911).
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    pub grid: f64,
    pub grid_offset: f64,
    pub tempo: f32,
    pub beats: u8,
    pub beat_value: u8,
    pub own: bool,
}

impl Meter {
    /// Its beat, bar, grid period and grid offset (s), as Wwise sets them (0x140b77f20, in
    /// samples rounded): beat 4 / beat value x 60 / tempo, bar beats x beat.
    pub fn beat(&self) -> f64 {
        if self.tempo <= 0.0 || self.beat_value == 0 {
            return 0.0;
        }
        4.0 / self.beat_value as f64 * 60.0 / self.tempo as f64
    }

    pub fn bar(&self) -> f64 {
        self.beats as f64 * self.beat()
    }

    pub fn grid_s(&self) -> f64 {
        self.grid / 1000.0
    }

    pub fn grid_offset_s(&self) -> f64 {
        self.grid_offset / 1000.0
    }
}

/// Wwise's interpolation of a fade or a curve's segment (F053495, 0x140a9a4c0; the conversion
/// tables' too, F053549: `tree::curve_at`): `t` (0 .. 1) of the way from `a` to
/// `b` by curve (AkCurveInterpolation; its sines are polynomials): 0 log3, 1 sine, 2 log1.41
/// (here t (3 - t) / 2), 3 inverted S, 4 linear, 5 S, 6 exp1.41 (t (t + 1) / 2), 7 sine
/// reciprocal, 8 exp3; any other (9 constant) gives 0.
pub fn interpolate(t: f32, a: f32, b: f32, curve: u32) -> f32 {
    const HALF_PI: f32 = 1.570_796_4;
    const PI: f32 = std::f32::consts::PI;
    // half a sine: sin(x) / 2 for x in 0 .. pi/2
    let half_sin = |x: f32| {
        let x2 = x * x;
        (((0.004_153_163 - x2 * 9.181_827e-5) * x2 - 0.083_324_14) * x2 + 0.499_998_3) * x
    };
    match curve {
        0 => {
            let u = 1.0 - t;
            u * u * u * (a - b) + b
        }
        1 => {
            let x = t * HALF_PI;
            let x2 = x * x;
            (((0.008_306_325 - x2 * 0.000_183_636_54) * x2 - 0.166_648_28) * x2 + 0.999_996_6) * x * (b - a) + a
        }
        2 => (t - 3.0) * t * 0.5 * (a - b) + a,
        3 => {
            if t > 0.5 {
                let u = PI - t * PI;
                (1.0 - half_sin(u)) * (b - a) + a
            } else {
                half_sin(t * PI) * (b - a) + a
            }
        }
        4 => (b - a) * t + a,
        5 => {
            let x2 = t * PI * t * PI;
            (((x2 * 0.000_484_834 - 0.019_613_84) * x2 + 0.247_674_79) * x2 + 0.000_696_702_2) * (b - a) + a
        }
        6 => (t + 1.0) * t * 0.5 * (b - a) + a,
        7 => {
            let x2 = t * HALF_PI * t * HALF_PI;
            (((0.041_487_75 - x2 * 0.001_271_209_4) * x2 - 0.499_912_44) * x2 + 0.999_993_3) * (a - b) + b
        }
        8 => t * t * t * (b - a) + a,
        _ => 0.0,
    }
}

/// One node of a switch's decision tree.
#[derive(Clone, Debug)]
pub struct TreeNode {
    pub key: u32,
    /// A leaf's music node (0 none).
    pub node: u32,
    pub first: u16,
    pub count: u16,
    pub weight: u16,
    pub probability: u16,
}

/// One item of a playlist (pre-order: an item's children follow it).
#[derive(Clone, Debug)]
pub struct Item {
    pub segment: u32,
    pub id: u32,
    pub children: u32,
    /// 0 continuous sequence, 1 step sequence, 2 continuous random, 3 step random, -1 a
    /// segment.
    pub kind: i32,
    pub loops: i16,
    pub weight: u32,
    pub avoid_repeat: u16,
    pub shuffle: bool,
}

#[derive(Clone, Debug)]
pub enum MusicKind {
    /// Its duration and its entry and exit cues (ms); its children are its tracks.
    Segment { duration: f64, entry: f64, exit: f64, grid: (f64, f32, u8) },
    /// Its clips; its type (0 normal, 1 random step, 2 sequence step, 3 switch) and for a switch
    /// track its group, default and the sub-track of each switch.
    Track { clips: Vec<Clip>, sub_tracks: u32, kind: u8, switch: Option<(u32, u32, Vec<u32>)> },
    /// Its decision tree (group ids by depth) and transition rules.
    Switch { groups: Vec<u32>, tree: Vec<TreeNode>, continue_playback: bool, rules: Vec<Rule> },
    /// Its playlist and transition rules.
    Playlist { items: Vec<Item>, rules: Vec<Rule> },
}

#[derive(Clone, Debug)]
pub struct MusicNode {
    pub parent: u32,
    pub props: Props,
    pub children: Vec<u32>,
    pub kind: MusicKind,
    pub meter: Meter,
    pub stingers: Vec<Stinger>,
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.p)?;
        self.p += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        let v = self.b.get(self.p..self.p + 2)?;
        self.p += 2;
        Some(u16::from_le_bytes([v[0], v[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let v = self.b.get(self.p..self.p + 4)?;
        self.p += 4;
        Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }
    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }
    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits)
    }
    fn f64(&mut self) -> Option<f64> {
        let v = self.b.get(self.p..self.p + 8)?;
        self.p += 8;
        Some(f64::from_le_bytes(v.try_into().ok()?))
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        (self.p + n <= self.b.len()).then(|| self.p += n)
    }
    fn ids(&mut self, n: usize) -> Option<Vec<u32>> {
        (0..n).map(|_| self.u32()).collect()
    }
}

/// The node base (see the module's notes): its parent and properties, the reader after it.
fn node_base(r: &mut Reader) -> Option<(u32, Props)> {
    r.u8()?; // FX override
    let nfx = r.u8()? as usize;
    if nfx > 0 {
        r.skip(1 + 7 * nfx)?;
    }
    r.u8()?; // attachment parameters
    let bus = r.u32()?;
    let parent = r.u32()?;
    r.u8()?; // priority bits
    let mut props = Props { bus, ..Props::default() };
    let n = r.u8()? as usize;
    let ids: Vec<u8> = (0..n).map(|_| r.u8()).collect::<Option<_>>()?;
    for id in ids {
        let raw = r.u32()?;
        let f = f32::from_bits(raw);
        match id {
            0x00 => props.volume = f,
            0x02 => props.pitch = f,
            0x03 => props.lpf = f,
            0x04 => props.hpf = f,
            0x3a => props.loops = Some(raw),
            0x3b => props.delay = f,
            _ => {}
        }
    }
    let n = r.u8()? as usize;
    r.skip(n + 8 * n)?;
    // positioning bits (as tree::aux_params reads them): overriding its parent's in 3D (bits 0
    // and 3: the radio's playlist 874647256, its own attenuation) 3D bits u8 and attenuation
    // u32, and with a 3D path (bit 5) its mode, transition, vertices and playlist
    let pos = r.u8()?;
    if pos & 0x01 != 0 && pos & 0x08 != 0 {
        r.skip(1 + 4)?;
        if pos & 0x20 != 0 {
            r.skip(1 + 4)?;
            let verts = r.u32()? as usize;
            r.skip(16 * verts.min(4096))?;
            let items = r.u32()? as usize;
            r.skip(20 * items.min(4096))?;
        }
    }
    let aux = r.u8()?;
    if aux & 0x08 != 0 {
        r.skip(16)?;
    }
    r.skip(6)?; // advanced settings
    let states = r.u32()? as usize;
    for _ in 0..states {
        r.u32()?;
        r.u8()?;
        let n = r.u16()? as usize;
        r.skip(8 * n)?;
    }
    let rtpcs = r.u16()? as usize;
    for _ in 0..rtpcs {
        r.skip(4 + 1 + 1 + 4 + 4 + 1)?;
        let n = r.u16()? as usize;
        r.skip(12 * n)?;
    }
    Some((parent, props))
}

/// A music node's children, meter and stingers (after its node base).
fn music_children(r: &mut Reader) -> Option<(Vec<u32>, Meter, Vec<Stinger>)> {
    let n = r.u32()? as usize;
    let children = r.ids(n.min(4096))?;
    let grid = r.f64()?;
    let grid_offset = r.f64()?;
    let tempo = r.f32()?;
    let beats = r.u8()?;
    let beat_value = r.u8()?;
    let own = r.u8()? != 0;
    let n = r.u32()? as usize;
    let mut stingers = Vec::new();
    for _ in 0..n.min(256) {
        stingers.push(Stinger { trigger: r.u32()?, segment: r.u32()?, sync: r.u32()?, cue_filter: r.u32()?, dont_repeat: r.i32()?, look_ahead: r.u32()? });
    }
    Some((children, Meter { grid, grid_offset, tempo, beats, beat_value, own }, stingers))
}

fn rules(r: &mut Reader) -> Option<Vec<Rule>> {
    let n = r.u32()? as usize;
    let mut out = Vec::new();
    for _ in 0..n.min(1024) {
        let ns = r.u32()? as usize;
        let src = r.ids(ns.min(4096))?;
        let nd = r.u32()? as usize;
        let dst = r.ids(nd.min(4096))?;
        let fade_out = r.i32()?;
        let fade_out_curve = r.u32()?;
        let fade_out_offset = r.i32()?;
        let sync = r.u32()?;
        let cue_filter = r.u32()?;
        let play_post_exit = r.u8()? != 0;
        let fade_in = r.i32()?;
        let fade_in_curve = r.u32()?;
        let fade_in_offset = r.i32()?;
        let dst_cue_filter = r.u32()?;
        let jump_to = r.u32()?;
        let entry_type = r.u16()?;
        let play_pre_entry = r.u8()? != 0;
        let match_cue_name = r.u8()? != 0;
        let segment = if r.u8()? != 0 {
            let id = r.u32()?;
            let fade_in = (r.i32()?, r.u32()?, r.i32()?);
            let fade_out = (r.i32()?, r.u32()?, r.i32()?);
            let play_pre_entry = r.u8()? != 0;
            let play_post_exit = r.u8()? != 0;
            Some(TransitionSegment { id, fade_in, fade_out, play_pre_entry, play_post_exit })
        } else {
            None
        };
        out.push(Rule {
            src,
            dst,
            fade_out,
            fade_out_curve,
            fade_out_offset,
            sync,
            cue_filter,
            play_post_exit,
            fade_in,
            fade_in_curve,
            fade_in_offset,
            dst_cue_filter,
            jump_to,
            entry_type,
            play_pre_entry,
            match_cue_name,
            segment,
        });
    }
    Some(out)
}

fn parse(kind: u8, b: &[u8]) -> Option<MusicNode> {
    let mut r = Reader { b, p: 0 };
    match kind {
        10 | 12 | 13 => {
            r.u8()?; // music flags
            let (parent, props) = node_base(&mut r)?;
            let (children, meter, stingers) = music_children(&mut r)?;
            let grid = (meter.grid, meter.tempo, meter.beats);
            let kind = match kind {
                10 => {
                    let duration = r.f64()?;
                    let n = r.u32()? as usize;
                    let mut cues = Vec::new();
                    for _ in 0..n.min(256) {
                        r.u32()?;
                        let at = r.f64()?;
                        let len = r.u32()? as usize;
                        r.skip(len)?;
                        cues.push(at);
                    }
                    let entry = cues.first().copied().unwrap_or(0.0);
                    let exit = if cues.len() >= 2 { *cues.last().unwrap() } else { duration };
                    MusicKind::Segment { duration, entry, exit, grid }
                }
                12 => {
                    let rules = rules(&mut r)?;
                    let continue_playback = r.u8()? != 0;
                    let depth = r.u32()? as usize;
                    let groups = r.ids(depth.min(16))?;
                    r.skip(depth)?;
                    let size = r.u32()? as usize;
                    r.u8()?;
                    let mut tree = Vec::new();
                    for _ in 0..size / 12 {
                        let key = r.u32()?;
                        let node_or_kids = r.u32()?;
                        let weight = r.u16()?;
                        let probability = r.u16()?;
                        tree.push(TreeNode {
                            key,
                            node: node_or_kids,
                            first: (node_or_kids & 0xffff) as u16,
                            count: (node_or_kids >> 16) as u16,
                            weight,
                            probability,
                        });
                    }
                    MusicKind::Switch { groups, tree, continue_playback, rules }
                }
                _ => {
                    let rules = rules(&mut r)?;
                    let n = r.u32()? as usize;
                    let mut items = Vec::new();
                    for _ in 0..n.min(4096) {
                        let segment = r.u32()?;
                        let id = r.u32()?;
                        let children = r.u32()?;
                        let kind = r.i32()?;
                        let loops = r.u16()? as i16;
                        r.u16()?;
                        r.u16()?;
                        let weight = r.u32()?;
                        let avoid_repeat = r.u16()?;
                        r.u8()?;
                        let shuffle = r.u8()? != 0;
                        items.push(Item { segment, id, children, kind, loops, weight, avoid_repeat, shuffle });
                    }
                    MusicKind::Playlist { items, rules }
                }
            };
            Some(MusicNode { parent, props, children, kind, meter, stingers })
        }
        11 => {
            r.u8()?;
            let ns = r.u32()? as usize;
            r.skip(22 * ns)?;
            let nc = r.u32()? as usize;
            let mut clips = Vec::new();
            for _ in 0..nc.min(1024) {
                let sub_track = r.u32()?;
                let source = r.u32()?;
                let play_at = r.f64()?;
                let begin_trim = r.f64()?;
                let end_trim = r.f64()?;
                let duration = r.f64()?;
                clips.push(Clip { sub_track, source, play_at, begin_trim, end_trim, duration });
            }
            let sub_tracks = if nc > 0 { r.u32()? } else { 0 };
            let na = r.u32()? as usize;
            for _ in 0..na.min(1024) {
                r.skip(8)?;
                let n = r.u32()? as usize;
                r.skip(12 * n)?;
            }
            let (parent, props) = node_base(&mut r)?;
            let kind = r.u8()?;
            let switch = if kind == 3 {
                r.u8()?;
                let group = r.u32()?;
                let default = r.u32()?;
                let n = r.u32()? as usize;
                let ids = r.ids(n.min(256))?;
                Some((group, default, ids))
            } else {
                None
            };
            Some(MusicNode { parent, props, children: Vec::new(), kind: MusicKind::Track { clips, sub_tracks, kind, switch }, meter: Meter::default(), stingers: Vec::new() })
        }
        _ => None,
    }
}

/// The music hierarchies of the banks loaded.
#[derive(Default)]
pub struct Music {
    pub nodes: HashMap<u32, MusicNode>,
    /// Ids of objects whose layout could not be read.
    pub unread: Vec<(u8, u32)>,
}

impl Music {
    pub fn add(&mut self, bank: &Bank) {
        for o in bank.objects.iter().filter(|o: &&Object| (10..=13).contains(&o.kind)) {
            match parse(o.kind, bank.body(o)) {
                Some(n) => {
                    self.nodes.insert(o.id, n);
                }
                None => self.unread.push((o.kind, o.id)),
            }
        }
    }

    /// A music node's meter: its own, else its nearest music parent's that has one (F057911;
    /// none: its own).
    pub fn meter_of(&self, id: u32) -> Meter {
        let mut at = id;
        for _ in 0..32 {
            let Some(n) = self.nodes.get(&at) else { break };
            if n.meter.own {
                return n.meter;
            }
            at = n.parent;
        }
        self.nodes.get(&id).map(|n| n.meter).unwrap_or_default()
    }

    /// A node and its music parents up to (not with) `top`.
    pub fn chain(&self, id: u32, top: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut at = id;
        for _ in 0..32 {
            if at == top || at == 0 {
                break;
            }
            out.push(at);
            match self.nodes.get(&at) {
                Some(n) => at = n.parent,
                None => break,
            }
        }
        out
    }

    /// The transition rule of a switch or playlist from a source to a destination (each given
    /// with its music parents): searched from the last rule back, the first whose sources hold
    /// any (-1) or one of the source's and whose destinations any or one of the destination's
    /// (F057770, F057776); none: the first rule (or a default one).
    pub fn rule(&self, owner: u32, src: &[u32], dst: &[u32]) -> Rule {
        let rules = match self.nodes.get(&owner).map(|n| &n.kind) {
            Some(MusicKind::Switch { rules, .. }) | Some(MusicKind::Playlist { rules, .. }) => rules,
            _ => return Rule::default(),
        };
        let fits = |ids: &[u32], chain: &[u32]| ids.iter().any(|x| *x == u32::MAX || chain.contains(x));
        rules.iter().rev().find(|r| fits(&r.src, src) && fits(&r.dst, dst)).or(rules.first()).cloned().unwrap_or_default()
    }

    /// The bus a music node plays on: its own (an override) or its nearest music parent's.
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

    /// The volume (dB) a music node plays at: its own and its music parents' summed.
    pub fn volume(&self, mut id: u32) -> f32 {
        let mut v = 0.0;
        for _ in 0..32 {
            let Some(n) = self.nodes.get(&id) else { break };
            v += n.props.volume;
            id = n.parent;
        }
        v
    }

    /// A switch's child for the switches set (its decision tree walked from the root by the value
    /// of each depth's group: the matching key, else the key 0 branch); 0 none.
    pub fn switch_child(&self, id: u32, values: &dyn Fn(u32) -> Option<u32>) -> u32 {
        let Some(MusicNode { kind: MusicKind::Switch { groups, tree, .. }, .. }) = self.nodes.get(&id) else { return 0 };
        let Some(mut at) = tree.first().map(|_| 0usize) else { return 0 };
        for g in groups {
            let n = &tree[at];
            let kids = (n.first as usize)..(n.first as usize + n.count as usize).min(tree.len());
            let want = values(*g);
            let pick = kids.clone().find(|&k| Some(tree[k].key) == want).or_else(|| kids.clone().find(|&k| tree[k].key == 0));
            match pick {
                Some(k) => at = k,
                None => return 0,
            }
        }
        tree[at].node
    }
}

/// Walks a playlist's items, as Wwise plays them: a continuous group plays its children (in
/// order or at random by weight, avoiding the last `avoid repeat` picks) one after another, a
/// step group one each time the group is played; each item `loops` times (0 forever).
#[derive(Clone, Debug, Default)]
pub struct PlaylistWalk {
    /// The stack: (item index, its children's indices, the next child, loops left (-1 forever)).
    stack: Vec<(usize, Vec<usize>, usize, i32)>,
    /// Step groups' next child (by item id) and random groups' recent picks.
    pub step: HashMap<u32, usize>,
    pub recent: HashMap<u32, Vec<usize>>,
}

fn children_of(items: &[Item], i: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut k = i + 1;
    for _ in 0..items[i].children {
        if k >= items.len() {
            break;
        }
        out.push(k);
        k = skip_subtree(items, k);
    }
    out
}

fn skip_subtree(items: &[Item], i: usize) -> usize {
    let mut k = i + 1;
    for _ in 0..items[i].children {
        if k >= items.len() {
            break;
        }
        k = skip_subtree(items, k);
    }
    k
}

impl PlaylistWalk {
    /// Start the walk at an item (a transition rule's jump to): the groups above it take it as
    /// their child now, their later children after it ((assumption) in order: a random group's
    /// rest of the pass is its children after the item), each its loops.
    pub fn jump(&mut self, items: &[Item], item: u32) {
        let Some(target) = items.iter().position(|x| x.id == item) else { return };
        // the path from the root to the item
        fn path(items: &[Item], i: usize, target: usize, out: &mut Vec<(usize, Vec<usize>, usize)>) -> bool {
            if i == target {
                return true;
            }
            let kids = children_of(items, i);
            for (n, &c) in kids.iter().enumerate() {
                out.push((i, kids.clone(), n + 1));
                if path(items, c, target, out) {
                    return true;
                }
                out.pop();
            }
            false
        }
        let mut route = Vec::new();
        if items.is_empty() || !path(items, 0, target, &mut route) {
            return;
        }
        let loops = |i: usize| if items[i].loops == 0 { -1 } else { items[i].loops as i32 };
        self.stack = route.into_iter().map(|(i, kids, next)| (i, kids, next, loops(i))).collect();
        self.stack.push((target, Vec::new(), 0, loops(target)));
    }

    /// The next segment to play (None: the playlist is done).
    pub fn next(&mut self, items: &[Item], rand: &mut dyn FnMut() -> f32) -> Option<u32> {
        if items.is_empty() {
            return None;
        }
        if self.stack.is_empty() {
            let loops = if items[0].loops == 0 { -1 } else { items[0].loops as i32 };
            self.stack.push((0, Vec::new(), 0, loops));
        }
        for _ in 0..4096 {
            let (i, kids, next, loops) = self.stack.last()?.clone();
            let item = &items[i];
            if item.kind < 0 || item.children == 0 {
                // a segment: played `loops` times
                self.stack.pop();
                if loops > 1 || loops < 0 {
                    self.stack.push((i, kids, next, if loops < 0 { -1 } else { loops - 1 }));
                }
                if item.segment != 0 {
                    return Some(item.segment);
                }
                continue;
            }
            let all = children_of(items, i);
            let step = item.kind == 1 || item.kind == 3;
            let random = item.kind >= 2;
            if kids.is_empty() && next == 0 {
                // a new pass of the group: its order
                let order: Vec<usize> = if step {
                    vec![self.pick(items, i, &all, random, rand)]
                } else if random {
                    let mut order = Vec::new();
                    for _ in 0..all.len() {
                        order.push(self.pick(items, i, &all, true, rand));
                    }
                    order
                } else {
                    all.clone()
                };
                let top = self.stack.last_mut()?;
                top.1 = order;
                continue;
            }
            if next < kids.len() {
                let c = kids[next];
                self.stack.last_mut()?.2 = next + 1;
                let loops = if items[c].loops == 0 { -1 } else { items[c].loops as i32 };
                self.stack.push((c, Vec::new(), 0, loops));
                continue;
            }
            // the pass is done: again while loops are left
            self.stack.pop();
            if loops > 1 || loops < 0 {
                self.stack.push((i, Vec::new(), 0, if loops < 0 { -1 } else { loops - 1 }));
            }
            if self.stack.is_empty() {
                return None;
            }
        }
        None
    }

    /// A child of group `i`: the next in order (step sequence), else one at random by weight not
    /// among the last `avoid repeat` picks.
    fn pick(&mut self, items: &[Item], i: usize, all: &[usize], random: bool, rand: &mut dyn FnMut() -> f32) -> usize {
        let item = &items[i];
        if !random {
            let k = self.step.entry(item.id).or_insert(0);
            let c = all[*k % all.len()];
            *k += 1;
            return c;
        }
        let recent = self.recent.entry(item.id).or_default();
        let free: Vec<usize> = all.iter().copied().filter(|c| !recent.contains(c)).collect();
        let pool = if free.is_empty() { all.to_vec() } else { free };
        let total: f32 = pool.iter().map(|&c| items[c].weight.max(1) as f32).sum();
        let mut x = rand() * total;
        let mut c = *pool.last().unwrap_or(&all[0]);
        for &k in &pool {
            x -= items[k].weight.max(1) as f32;
            if x <= 0.0 {
                c = k;
                break;
            }
        }
        recent.push(c);
        let keep = (item.avoid_repeat as usize).min(all.len().saturating_sub(1));
        while recent.len() > keep {
            recent.remove(0);
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(segment: u32, id: u32, children: u32, kind: i32, loops: i16, avoid: u16) -> Item {
        Item { segment, id, children, kind, loops, weight: 50000, avoid_repeat: avoid, shuffle: false }
    }

    fn walk_all(items: &[Item], w: &mut PlaylistWalk) -> Vec<u32> {
        let mut seed = 7u32;
        let mut rand = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let mut out = Vec::new();
        while let Some(s) = w.next(items, &mut rand) {
            out.push(s);
            if out.len() > 50 {
                break;
            }
        }
        out
    }

    #[test]
    fn continuous_sequence_loops() {
        // a continuous sequence looped twice: its two segments in order, twice
        let items = [item(0, 1, 2, 0, 2, 0), item(10, 2, 0, -1, 1, 0), item(20, 3, 0, -1, 1, 0)];
        assert_eq!(walk_all(&items, &mut PlaylistWalk::default()), vec![10, 20, 10, 20]);
    }

    #[test]
    fn step_random_one_a_play_avoiding_repeats() {
        // a step random group (avoid 2 of 3): one segment a play, never one of the last two
        let items = [item(0, 1, 3, 3, 1, 2), item(10, 2, 0, -1, 1, 0), item(20, 3, 0, -1, 1, 0), item(30, 4, 0, -1, 1, 0)];
        let mut w = PlaylistWalk::default();
        let mut seen = Vec::new();
        for _ in 0..9 {
            let mut fresh = PlaylistWalk { step: w.step.clone(), recent: w.recent.clone(), ..Default::default() };
            let got = walk_all(&items, &mut fresh);
            assert_eq!(got.len(), 1);
            seen.push(got[0]);
            w.step = fresh.step;
            w.recent = fresh.recent;
        }
        for k in 2..seen.len() {
            assert!(seen[k] != seen[k - 1] && seen[k] != seen[k - 2], "{seen:?}");
        }
    }

    #[test]
    fn curves_as_wwise() {
        // each curve from 0 to 1 at its ends (but constant: 0), and its shape in between
        for c in 0..9 {
            assert!(interpolate(0.0, 0.0, 1.0, c).abs() < 1e-3, "{c}");
            assert!((interpolate(1.0, 0.0, 1.0, c) - 1.0).abs() < 1e-3, "{c}");
        }
        assert_eq!(interpolate(0.5, 0.0, 1.0, 9), 0.0);
        assert!((interpolate(0.5, 0.0, 1.0, 4) - 0.5).abs() < 1e-6);
        assert!((interpolate(0.5, 0.0, 1.0, 2) - 0.625).abs() < 1e-6);
        assert!((interpolate(0.5, 0.0, 1.0, 6) - 0.375).abs() < 1e-6);
        assert!((interpolate(0.5, 0.0, 1.0, 1) - (0.25f32 * std::f32::consts::PI).sin()).abs() < 1e-4);
        assert!((interpolate(0.5, 0.0, 1.0, 5) - 0.5).abs() < 1e-3);
        // a fade-out
        assert!((interpolate(0.25, 1.0, 0.0, 4) - 0.75).abs() < 1e-6);
    }

    #[test]
    fn rule_from_the_last() {
        let any = vec![u32::MAX];
        let mut m = Music::default();
        let r = |src: Vec<u32>, dst: Vec<u32>, fade_out: i32| Rule { src, dst, fade_out, ..Rule::default() };
        let rules = vec![r(any.clone(), any.clone(), 0), r(vec![5], vec![7], 1), r(any.clone(), any.clone(), 2), r(vec![5], vec![8], 3)];
        m.nodes.insert(1, MusicNode { parent: 0, props: Props::default(), children: vec![], kind: MusicKind::Switch { groups: vec![], tree: vec![], continue_playback: false, rules }, meter: Meter::default(), stingers: vec![] });
        assert_eq!(m.rule(1, &[5], &[8]).fade_out, 3);
        // a later any-to-any rule wins over an earlier exact one
        assert_eq!(m.rule(1, &[5], &[7]).fade_out, 2);
        assert_eq!(m.rule(1, &[9, 5], &[8]).fade_out, 3);
    }

    #[test]
    fn meter_lengths() {
        let m = Meter { grid: 1000.0, grid_offset: 0.0, tempo: 120.0, beats: 4, beat_value: 4, own: true };
        assert!((m.beat() - 0.5).abs() < 1e-9 && (m.bar() - 2.0).abs() < 1e-9);
        let m = Meter { tempo: 90.0, beats: 6, beat_value: 8, ..m };
        assert!((m.beat() - 1.0 / 3.0).abs() < 1e-9 && (m.bar() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn jump_to_an_item() {
        // a sequence of three segments played once; jumping to the second plays it, then the third
        let items = vec![item(0, 1, 3, 0, 1, 0), item(10, 2, 0, -1, 1, 0), item(20, 3, 0, -1, 1, 0), item(30, 4, 0, -1, 1, 0)];
        let mut w = PlaylistWalk::default();
        w.jump(&items, 3);
        let mut rand = || 0.5;
        assert_eq!(w.next(&items, &mut rand), Some(20));
        assert_eq!(w.next(&items, &mut rand), Some(30));
        assert_eq!(w.next(&items, &mut rand), None);
    }
}
