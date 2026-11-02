//! Kenshi's sound (AudioSystemGlobal, F028264 - F028322): its Wwise banks (data/audio) loaded,
//! their events posted as the game does, their sounds played through Bevy's audio.
//!
//! - Banks: Init, SFX_General_Bank, VO_Bank, SFX_Amb_Indoors_Bank, SFX_Amb_Weather_Bank and
//!   MT_Music_Bank at the start (F028319); a region's "SFX_Amb_<ambience>" and
//!   "<music>_Music_Bank" when the camera is in it (F028312, F028318), the one left unloaded.
//! - An event's actions: play a node (a sound, or what its containers pick by the switches set
//!   and their weights; a continuous container its children one after another), stop the nodes
//!   it started, set a state.
//! - The regions (BIOME_GROUP "ambience": enum Ambience; "music": enum BiomeMusic, 4 none):
//!   "Leave_<old>" and "Enter_<new>_Day" or "_Night" (F028313); the state Time_in_Game day or
//!   night.
//! - The menu: "Boot_Up_Game" (the main theme), a game begun "Create_or_Load_Game".
//! - Buses (Init.bnk, kenshi_audio::tree::Bus): each sound plays on its nodes' output bus,
//!   at the bus's and its parents' volumes and volume RTPCs. The volume options are those
//!   RTPCs: settings.cfg's Music, Ambient, Footstep, Sfx, VO and UI volume x 100 set as
//!   User_Volume_Music, User_Volume_Ambient_SFX, Footstep_Volume, User_Volume_SFX,
//!   User_Volume_VO and User_Volume_UI (F028291 - F028296, at the start F028320 and on a
//!   change F032926), which the buses' curves turn into their gains (at the default 0.5: SFX
//!   -8.4 dB, ambience -8.6, footsteps +6, VO -6, UI -8.1, music -9.2).
//!
//! - Music (F028312, F028318): the region's music sets the Biomes switch and the event to post,
//!   Music_<music>_Play, which is posted every 0.8 to 1.4 x the "Music frequency" minutes of
//!   real time (whether or not a piece still plays); a region's music bank goes 60 s after it is
//!   left.
//!
//! - Interactive music (kenshi_audio::music; MusicPlay): a music node an event plays is played
//!   as Wwise plays it: a switch its child by the switches set (its decision tree), changed as
//!   they change; a playlist its segments one after another as its items' types, loops, weights
//!   and avoid-repeat walk them; a segment its tracks' clips at their places (from their begin to
//!   their end trims), the next segment's entry cue at its exit cue; the play and stop actions'
//!   fades. A change goes by its transition rule (the last that fits the source's segment and
//!   its parents and the destination, F057770 / F057776): Wwise in kenshi_x64.exe (switch
//!   F058205, playlist F058221) syncs it no sooner than the source's fade-out (time - offset)
//!   and the destination's pre-entry allow, then at once, at the next grid line, bar or beat of
//!   the segment's meter (its own or its parent's, F057911, 0x140b77f20) or at its exit cue
//!   (F057856), in a later segment if past this one's exit; the source's fade-out ends at the
//!   sync point + its offset (none: stopped there, or plays its post-exit at the exit cue); the
//!   destination starts at its fade-in offset (not before its entry cue without its pre-entry,
//!   F057805) and fades in from there; the curves are Wwise's (F053495); a jump to starts a
//!   playlist at that item. A region's music event plays three such nodes: the day / night
//!   pieces (Time_in_Game) and two layers of shorter ones, each a step at random (a piece or a
//!   silence) each time it is posted. Kenshi's banks have no stingers, transition segments,
//!   pre-entries, cue syncs or entry types but the entry cue (music_rules survey), so those are
//!   not played. (assumption) The fades act on the voices' linear gain.
//!
//! - Attenuation: a sound posted at a place plays at its nodes' summed volume times its
//!   attenuation's dry volume curve at its distance from the listener (the camera, F041483),
//!   panned by Bevy's spatial audio.
//! - RTPCs (`game_params`): the nodes' and layers' curves (volume, pitch; a layer's cross-fade)
//!   at the game parameters Kenshi sets: Camera_Zoom and Time_in_Game (F041483), Intensity (the
//!   wind, F051184; an emitter's own, F028308 / F028315), Building_Integrity (F041483); others at
//!   their defaults.
//! - Filters (`source`, kenshi_audio::dsp): each voice's low-pass and high-pass (Wwise's 0 -
//!   100), the sum of its nodes' LPF / HPF properties, their RTPCs, the set-property actions on
//!   them and its attenuation's filter curves at the listener's distance, set each frame. The
//!   filter itself is Wwise's (F055792 / F056948: its cutoff curve; a Butterworth).
//! - Bus volume actions (AkActionType 0x0c / 0x0d): Pause_Game fades the SFX bus to -96 dB
//!   and the ambience's to -9 dB over 1 s, Resume_Game back over 3 s.
//! - Bus effects (Init.bnk): the voices on the SFX child bus 1919282061 (85 sounds) through its
//!   Parametric EQ (a 490 Hz high-pass, -2 dB), the VO bus's (465) through its Compressor
//!   (-20 dB, 3:1) and EQ (a -16 dB low shelf at 620 Hz): the SFX child bus's on each voice
//!   (its own copy: an EQ is linear), the VO bus's on its voices' mix (source.rs MixBus: the
//!   voices at their gain into it, with the voice volumes (0x00) of their bus and all its
//!   parents, F055630 caching F055624(bus, 1, 0x00) at bus +0x13c for the voice, F054960;
//!   the bus volumes (0x05) of a mixing bus (F055522: effects, aux, master, ...) and its
//!   parents after the effects: F056680 / F056702 from F056730, while a voice's own
//!   non-mixing bus's go on the voice, bus +0x138); the bypass actions
//!   (`Sound::fx_bypass`) and the banks' bypass bits, each frame.
//! - Reverb (`source`: SendCtl, AuxSound; kenshi_audio::roomverb): a voice's user auxiliary
//!   sends (kenshi_audio::tree::Library::aux_sends: the SFX_General and VO actor-mixers' 0 dB to
//!   Reverb_Indoor and Reverb_Outdoor, the indoor ambience's -3 dB to Reverb_Indoor) at its
//!   gain (its attenuation's user send curve is its dry one in every bank), to those buses'
//!   RoomVerbs (Reverb_Indoor's 566610741 slot 0 and 310702859 slot 1, Reverb_Outdoor's
//!   1013619388 with its Camera_Zoom RTPCs on width and the reverb level) as the regions' and
//!   buildings' BypassFX actions switch them (`Sound::fx_bypass`): Enter_<biome> the outdoor
//!   on; Enter_Building the indoor slot 1 on and the outdoor off; Enter_Building_Big slot 0;
//!   Leave_Building the indoor off: bypass with mask 0x11, its all-effects bit (bit 4) kept,
//!   which Enter_Building (mask 0x02) and Enter_Building_Big (0x01) don't clear: the indoor
//!   reverb plays in the first building only (no reset action 0x1b is in the banks). Wwise in
//!   kenshi_x64.exe: the action (F056853, 0x140b44bb0: types 0x1a02/0x1a03 call F053511 with
//!   bits = bypass ? mask : 0) sets the node's bits masked, new = (old & !mask) | (bits & mask)
//!   (F053511, 0x140a9b6d0), and the bus's mix node's the same way bit by bit, bit 4 its
//!   bypass-all flag (F054773 -> F056669, 0x140b3cb40). A bus mixes its sends into its buffer
//!   and runs each effect in place on it in slot order, skipping one whose bit or the
//!   bypass-all bit is set (resetting it as it becomes bypassed) (F056729 0x140b400b0,
//!   F056727); its output is that buffer either way (F056730 0x140b40250): a bus with all its
//!   effects bypassed passes its sends on dry, at its gain. So SFX and VO are louder outdoors
//!   by the indoor bus's copy (+6 dB: the banks' bits 0x03 leave Reverb_Indoor's two slots
//!   bypassed), indoors by the outdoor bus's (-9 dB). The voice carries its bus tree's voice
//!   volumes (property 0x00 and its RTPCs: the volume options; F055630 / F054960), not a mixing
//!   bus's bus volume (0x05; the Pause_Game fade: F056680); (assumption) its sends leave it at
//!   that volume. The interactive music sends nothing: all its nodes' aux bits are 0 (no game-
//!   defined sends, no user sends of their own or inherited; the six music banks' 687 nodes).
//! Day is from "sunrise" to "sunset" (F040780).
use super::{Game, MainCam, WorldReady};
use bevy::audio::{AudioPlayer, PlaybackMode, PlaybackSettings, SpatialListener, SpatialScale, Volume};
use bevy::prelude::*;
use bevy::audio::{AudioSink, AudioSinkPlayback};
use kenshi_audio::bnk::{name_id, Bank};
use kenshi_audio::music::{interpolate, Music, MusicKind, PlaylistWalk, Rule};
use kenshi_audio::tree::{Action, Kind, Library, PlaylistState, Prop, Switches};
use std::collections::HashMap;
use std::sync::Arc;

#[path = "sound/source.rs"]
mod source;
pub use source::{AuxSound, FilterCtl, WwiseSound};
use source::{AuxBus, AuxBuses, MixBus, SendCtl, AUX_BUSES};

/// A voice playing (a sound of the banks through its filters).
type Player = AudioPlayer<WwiseSound>;

/// Which user volume a sound is under.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
    Music,
    Ambient,
    Footstep,
    Sfx,
    Ui,
    Vo,
}

/// An event to post: its id, where (scene coordinates; none: everywhere), the switches it
/// plays with (group, value), its channel.
pub struct Post {
    pub event: u32,
    pub at: Option<Vec3>,
    pub switches: Vec<(u32, u32)>,
    pub channel: Channel,
    /// What started it (an emitter's building), to stop its sounds by.
    pub tag: Option<u64>,
}

struct Voice {
    entity: Entity,
    tag: Option<u64>,
    /// The node the playing started from (an action's target) and the sound's own.
    root: u32,
    /// The user volume it plays under.
    channel: Channel,
    /// Its sound node, its gain (its nodes' volume) and speed (pitch), and the play action's
    /// fade-in (start, length) on it.
    node: u32,
    gain: f32,
    speed: f32,
    fade_in: Option<(f32, f32)>,
    /// Where it plays (scene), for its attenuation; none: everywhere (2D).
    at: Option<Vec3>,
    /// Its filters (low-pass, high-pass), and whether it loops.
    ctl: Arc<FilterCtl>,
    looped: bool,
    /// The bus it plays on, and its effects (bus, slot) in its sound's order.
    bus: Option<u32>,
    fx: Vec<(u32, u8)>,
    /// Its user sends (auxiliary bus, dB) and their gains' control.
    sends: Vec<(u32, f32)>,
    send_ctl: Option<Arc<SendCtl>>,
}

/// A continuous container playing its children one after another.
struct Seq {
    node: u32,
    root: u32,
    at: Option<Vec3>,
    switches: Switches,
    channel: Channel,
    next: f32,
    /// Passes through its playlist left (its loop count; none: forever).
    left: Option<u32>,
    /// Its own playlist memory when it resets the playlist at each play (flag 0x02), else the
    /// container's (`Sound::playlists`).
    state: Option<PlaylistState>,
    tag: Option<u64>,
}

/// A music node playing (kenshi_audio::music): the action's target (a switch, playlist or
/// segment), what it plays now and when the next segment starts.
struct MusicPlay {
    root: u32,
    tag: Option<u64>,
    /// A switch root's child playing, and the one to change to at the next segment (with the
    /// transition's jump to, and where the destination starts against its entry cue, s).
    child: Option<u32>,
    switch_to: Option<u32>,
    jump: Option<u32>,
    dest_start: f32,
    /// A switch's change waiting for its sync point: (to, its rule, the earliest time).
    switching: Option<(u32, Rule, f32)>,
    /// The playlist walked (and its walk); a segment root played once.
    playlist: Option<u32>,
    walk: PlaylistWalk,
    played: bool,
    /// When the next segment's entry cue comes (s); the segments played (their fades); each
    /// switch child played (`child_no`) and its fades; the clips waiting; the voices.
    next_at: f32,
    segs: Vec<SegPlay>,
    child_no: u32,
    gens: Vec<(u32, Env, Env)>,
    next_inst: u32,
    pending: Vec<MusicClip>,
    voices: Vec<MusicVoice>,
    /// The fade (start, length, from, to) on the play's gain; stopping when it reaches 0.
    fade: (f32, f32, f32, f32),
    stopping: bool,
    /// No segment is left: gone once its voices end.
    done: bool,
}

/// A fade on music voices (a transition rule's, by Wwise's curves: kenshi_audio::music::
/// interpolate): from `from` at `t0` to `to` over `len` s; the voices stop at `stop`.
#[derive(Clone, Copy, Debug)]
struct Env {
    t0: f32,
    len: f32,
    from: f32,
    to: f32,
    curve: u32,
    stop: f32,
}

impl Env {
    const NONE: Env = Env { t0: 0.0, len: 0.0, from: 1.0, to: 1.0, curve: 4, stop: f32::INFINITY };

    fn at(&self, now: f32) -> f32 {
        if now < self.t0 {
            self.from
        } else if self.len <= 0.0 {
            self.to
        } else {
            interpolate(((now - self.t0) / self.len).min(1.0), self.from, self.to, self.curve)
        }
    }

    /// A transition's source fade-out from its sync point `sync` (F058205, F058221): the fade
    /// ends at the sync point + its offset and starts its time before (not before now: then
    /// shorter); the source stops at its end. Without one: stopped at the sync point (+ its
    /// offset), unless it plays its post-exit at its exit cue (`tail`: its clips play out).
    fn fade_out(rule: &Rule, sync: f32, now: f32, tail: bool) -> Env {
        let (time, off) = (rule.fade_out as f32 / 1000.0, rule.fade_out_offset as f32 / 1000.0);
        if time > 0.0 {
            let end = sync + off;
            let t0 = (end - time).max(now);
            return Env { t0, len: end - t0, from: 1.0, to: 0.0, curve: rule.fade_out_curve, stop: end };
        }
        let stop = if off == 0.0 && rule.play_post_exit && tail { f32::INFINITY } else { sync + off };
        Env { stop, ..Env::NONE }
    }

    /// A transition's destination fade-in, from where it starts (`start` s after its sync point).
    fn fade_in(rule: &Rule, sync: f32, start: f32) -> Env {
        let time = rule.fade_in as f32 / 1000.0;
        if time > 0.0 {
            Env { t0: sync + start, len: time, from: 0.0, to: 1.0, curve: rule.fade_in_curve, stop: f32::INFINITY }
        } else {
            Env::NONE
        }
    }
}

/// Where a transition's destination starts against its entry cue (s; F057805): with a fade-in
/// at its offset, not before the entry cue unless it plays its pre-entry; without, at the entry
/// cue, or its pre-entry's start (`pre` s before it) when it plays it.
fn dest_start(rule: &Rule, pre: f32) -> f32 {
    if rule.fade_in > 0 {
        let off = rule.fade_in_offset as f32 / 1000.0;
        if off < 0.0 && !rule.play_pre_entry { 0.0 } else { off }
    } else if rule.play_pre_entry {
        -pre
    } else {
        0.0
    }
}

/// A segment of a music play: its instance, segment, switch child (`child_no`), entry and exit cue
/// times, and its playlist transitions' fades (in, and out to the next segment).
struct SegPlay {
    inst: u32,
    seg: u32,
    child_no: u32,
    entry_at: f32,
    exit_at: f32,
    fade_in: Env,
    fade_out: Env,
}

/// A clip waiting: when it starts, its source, gain (dB), seek into the source (s), its segment
/// instance and when it ends (its end trim).
struct MusicClip {
    start: f32,
    source: u32,
    db: f32,
    seek: f32,
    inst: u32,
    end: f32,
}

/// A clip playing: its voice, gain, segment instance, end, when it was spawned.
struct MusicVoice {
    entity: Entity,
    base: f32,
    inst: u32,
    end: f32,
    born: f32,
}

impl MusicPlay {
    fn gain(&self, now: f32) -> f32 {
        let (t0, len, a, b) = self.fade;
        if len <= 0.0 || now >= t0 + len {
            b
        } else {
            a + (b - a) * ((now - t0) / len).clamp(0.0, 1.0)
        }
    }

    /// A segment instance's transition fades now (its playlist's in and out, its switch
    /// child's) and when its voices stop.
    fn env(&self, inst: u32, now: f32) -> (f32, f32) {
        let Some(g) = self.segs.iter().find(|g| g.inst == inst) else { return (1.0, f32::INFINITY) };
        let (fin, fout) = self.gens.iter().find(|e| e.0 == g.child_no).map_or((Env::NONE, Env::NONE), |e| (e.1, e.2));
        (g.fade_in.at(now) * g.fade_out.at(now) * fin.at(now) * fout.at(now), g.fade_out.stop.min(fout.stop))
    }
}

/// A switch transition's sync point in a segment of the child playing, at or after `min`
/// (F057856, from its entry cue in its meter, F057911): 0 immediate, 1 the next grid line
/// (from the grid offset), 2 the next bar, 3 the next beat, 7 its exit cue; none past its exit
/// cue (then the next segment's). (assumption) 4 - 6 (cues) as its exit cue: no Kenshi rule
/// syncs to a cue but the exit.
fn sync_point(music: &Music, g: &SegPlay, sync: u32, min: f32) -> Option<f32> {
    let pos = (min - g.entry_at).max(0.0) as f64;
    let len = (g.exit_at - g.entry_at) as f64;
    let meter = music.meter_of(g.seg);
    let next = |step: f64, from: f64| {
        if step <= 0.0 {
            return pos;
        }
        let mut v = from;
        while v <= pos {
            v += step;
        }
        v
    };
    let at = match sync {
        0 => pos,
        1 => next(meter.grid_s(), meter.grid_offset_s()),
        2 => next(meter.bar(), 0.0),
        3 => next(meter.beat(), 0.0),
        _ => len,
    };
    (at <= len + 1e-4 && g.entry_at + at as f32 >= min - 1e-3).then(|| g.entry_at + at as f32)
}

/// How far before a segment's exit cue its playlist's next one is chosen: its rules' longest
/// lead (a fade-out starting before the sync point, a pre-entry).
fn playlist_lead(music: &Music, pl: Option<u32>) -> f32 {
    let Some(MusicKind::Playlist { rules, .. }) = pl.and_then(|p| music.nodes.get(&p)).map(|n| &n.kind) else { return 0.0 };
    rules.iter().map(|r| ((r.fade_out - r.fade_out_offset) as f32 / 1000.0).max(-dest_start(r, 0.0))).fold(0.0, f32::max)
}

/// A sound waiting its initial delay.
struct Delayed {
    at_time: f32,
    source: u32,
    node: u32,
    root: u32,
    at: Option<Vec3>,
    channel: Channel,
    tag: Option<u64>,
}

#[derive(Resource)]
pub struct Sound {
    dir: std::path::PathBuf,
    lib: Library,
    banks: Vec<(String, Arc<Bank>)>,
    /// Event -> the bank it came from.
    event_bank: HashMap<u32, usize>,
    /// Sound (WEM) -> its Ogg Vorbis.
    cache: HashMap<u32, Arc<[u8]>>,
    /// Sound (WEM) -> its length (s).
    lengths: HashMap<u32, f32>,
    pub switches: Switches,
    posts: Vec<Post>,
    voices: Vec<Voice>,
    seqs: Vec<Seq>,
    delayed: Vec<Delayed>,
    /// The banks' interactive music, and the music playing (MusicPlay) and fading out.
    imusic: Music,
    music_plays: Vec<MusicPlay>,
    music_fading: Vec<(Entity, f32, f32, f32)>,
    now: f32,
    /// The listener (the camera, F041483: SetListenerPosition each frame), scene coordinates.
    listener: Option<Vec3>,
    /// The game parameters set (SetRTPCValue): everywhere, and on one emitter's sounds (by its
    /// tag); unset ones are at their defaults (Init.bnk).
    rtpc: HashMap<u32, f32>,
    rtpc_tag: HashMap<(u64, u32), f32>,
    /// The play action's fade-in of the sound being started (s).
    cur_fade: f32,
    /// The set-property actions in force (SetVolume / SetPitch, AkActionType 0x0a / 0x08):
    /// (node, property) -> the offset (dB, cents) fading from `from` to `to` over (start,
    /// length), on the node and what is under it.
    props_set: HashMap<(u32, Prop), (f32, f32, f32, f32)>,
    /// Each playlist's step and avoid-repeat memories (kept between plays), each sequence step
    /// track's next sub-track, the late clips to seek once their sinks are there.
    music_memory: HashMap<u32, (HashMap<u32, usize>, HashMap<u32, Vec<usize>>)>,
    music_memory_tracks: HashMap<u32, u32>,
    music_seek: Vec<(Entity, f32)>,
    /// The effects' bypass bits set by actions, by bus (else the bank's).
    fx_bypass: HashMap<u32, u8>,
    /// The auxiliary buses (the reverbs, `source::AuxBuses`), the RTPCs on their effects (by
    /// `AuxBus::new`'s order), whether their voice plays; the listener's ears (scene).
    aux: Option<Arc<AuxBuses>>,
    aux_rtpcs: Vec<Vec<kenshi_audio::tree::Rtpc>>,
    /// The mix buses' effects (bus, slot), by `AuxBuses::mix`' order.
    mix_fx: Vec<Vec<(u32, u8)>>,
    aux_playing: bool,
    ears: Option<(Vec3, Vec3)>,
    /// Each random / sequence container's playlist memory (avoid-repeat, shuffle round,
    /// sequence step) by (container, game object; none for a global one, flag 0x10).
    playlists: HashMap<(u32, Option<u64>), PlaylistState>,
    rng: u64,
    /// The volume options (settings.cfg, 0 .. 1).
    volumes: HashMap<&'static str, f32>,
    music_frequency: f32,
    /// The region's ambience event suffix ("Desert") and day, its music bank.
    ambience: Option<(String, bool)>,
    music: Option<String>,
    music_next: f32,
    /// Music banks left, unloaded at the time (F028318: 60 s after).
    music_leaving: Vec<(String, f32)>,
    /// When the piece playing ends (the next is counted from then).
    music_until: f32,
    /// (testing) KENSHI_AUDIO_POST's "day" / "night": the region's day test forced.
    force_day: Option<bool>,
    in_world: bool,
    pub enabled: bool,
    /// The tag of the post being started, and the tags to stop.
    cur_tag: Option<u64>,
    stops: Vec<u64>,
    /// Each character's Surface_Material switch value (Character +0x688, F039207).
    surfaces: HashMap<usize, &'static str>,
    /// (testing) KENSHI_AUDIO_LOG: the events posted and sounds started, counted each second.
    log: Option<AudioLog>,
}

/// (testing) KENSHI_AUDIO_LOG=1: once a second, "audio: <phase> t=<s> posts=<n> started=<n>
/// live=<n> ..." and the events posted that second by name (`audio_log`).
#[derive(Default)]
struct AudioLog {
    names: HashMap<u32, String>,
    posts: std::collections::BTreeMap<String, u32>,
    started: u32,
    since: f32,
    /// The buses' gains last printed, and the reverbs' state.
    buses: String,
    reverb: String,
}

/// A character's sound object (its game object for Wwise: the RTPCs set on it, the playlists
/// of the containers it plays), as a tag apart from the emitters' (0x1000_0000_0000 + k).
pub fn char_tag(id: usize) -> u64 {
    0x2000_0000_0000 + id as u64
}

/// The volume options and the game parameters they set (F028291 - F028296: SetRTPCValue of the
/// option x 100 on the global object).
const USER_VOLUMES: [(&str, &str); 6] = [
    ("Music volume", "User_Volume_Music"),
    ("Ambient volume", "User_Volume_Ambient_SFX"),
    ("Footstep volume", "Footstep_Volume"),
    ("Sfx volume", "User_Volume_SFX"),
    ("VO volume", "User_Volume_VO"),
    ("UI volume", "User_Volume_UI"),
];

/// The banks loaded at the start (F028319, F028314, F028312).
const START_BANKS: [&str; 6] = ["Init.bnk", "SFX_General_Bank.bnk", "VO_Bank.bnk", "SFX_Amb_Indoors_Bank.bnk", "SFX_Amb_Weather_Bank.bnk", "MT_Music_Bank.bnk"];
/// enum Ambience (fcs_enums.def) -> the bank's and events' name.
const AMBIENCE: [&str; 10] = ["Ashlands", "BoneYard", "Canyons", "Coast", "Desert", "Forest", "Jungle", "Plains", "Swamplands", "Tarsands"];
const AMBIENCE_BANK: [&str; 10] = ["Ashlands", "Boneyard", "Canyons", "Coast", "Desert", "Forest", "Jungle", "Plains", "Swamplands", "Tarsands"];
/// enum BiomeMusic -> its bank (4 none).
const MUSIC: [&str; 4] = ["Dunes", "Savannah", "Swamplands", "Tarsands"];
/// The auxiliary buses (Init.bnk, kind 20): Reverb_Indoor, Reverb_Outdoor.
const AUX_BUS_IDS: [u32; AUX_BUSES] = [603224157, 1578973140];
/// One unit of distance in Bevy's spatial audio: small enough that its own distance fall-off
/// (1 / distance squared past 1) never acts, the banks' attenuation curves doing it
/// (`Voice::at`); it pans only.
const SPATIAL_SCALE: f32 = 1.0e-5;

impl Sound {
    /// Set a volume option (settings.cfg's "Music volume" and the like, 0 .. 1) while playing
    /// (F032926): its game parameter (F028291 - F028296: the value x 100), which the buses'
    /// volume curves follow, the sounds playing too.
    pub fn set_volume(&mut self, key: &str, v: f32) {
        if let Some(&(k, param)) = USER_VOLUMES.iter().find(|(k, _)| *k == key) {
            let v = v.clamp(0.0, 1.0);
            self.volumes.insert(k, v);
            self.set_rtpc(param, v * 100.0);
        }
    }

    /// Set the "Music frequency" option (minutes, at least half a minute) while playing
    /// (F032926): the next piece's wait is drawn from it.
    pub fn set_music_frequency(&mut self, minutes: f32) {
        self.music_frequency = minutes.max(0.5) * 60.0;
    }

    pub fn new(root: &std::path::Path) -> Sound {
        let cfg = kenshi_io::cfg::text(root, "settings.cfg");
        let get = |k: &str, d: f32| cfg.lines().find_map(|l| l.strip_prefix(&format!("{k}=")).and_then(|v| v.trim().parse().ok())).unwrap_or(d);
        let mut volumes = HashMap::new();
        let mut rtpc = HashMap::new();
        // F028320: each volume option's game parameter set at the start
        for (k, param) in USER_VOLUMES {
            let v = get(k, 0.5);
            volumes.insert(k, v);
            rtpc.insert(name_id(param), v * 100.0);
        }
        let mut s = Sound {
            dir: root.join("data/audio"),
            lib: Library::default(),
            banks: Vec::new(),
            event_bank: HashMap::new(),
            cache: HashMap::new(),
            lengths: HashMap::new(),
            switches: Switches::new(),
            posts: Vec::new(),
            voices: Vec::new(),
            seqs: Vec::new(),
            delayed: Vec::new(),
            imusic: Music::default(),
            music_plays: Vec::new(),
            music_fading: Vec::new(),
            cur_fade: 0.0,
            now: 0.0,
            listener: None,
            rtpc,
            rtpc_tag: HashMap::new(),
            props_set: HashMap::new(),
            music_memory: HashMap::new(),
            music_memory_tracks: HashMap::new(),
            music_seek: Vec::new(),
            playlists: HashMap::new(),
            fx_bypass: HashMap::new(),
            aux: None,
            aux_rtpcs: Vec::new(),
            mix_fx: Vec::new(),
            aux_playing: false,
            ears: None,
            rng: 0x9e37_79b9_7f4a_7c15,
            volumes,
            music_frequency: get("Music frequency", 5.0).max(0.5) * 60.0,
            ambience: None,
            music: None,
            music_next: 0.0,
            music_leaving: Vec::new(),
            music_until: -1.0e9,
            force_day: None,
            in_world: false,
            enabled: std::env::var("KENSHI_NO_SOUND").is_err(),
            cur_tag: None,
            stops: Vec::new(),
            surfaces: HashMap::new(),
            log: std::env::var("KENSHI_AUDIO_LOG").is_ok().then(AudioLog::default),
        };
        for b in START_BANKS {
            s.load(b);
        }
        s.make_aux(root);
        s
    }

    /// The auxiliary buses (Init.bnk: Reverb_Indoor, Reverb_Outdoor) with their RoomVerbs
    /// (plugin 0x00760003, F058449: at Wwise's 48 kHz, in send mode; the early reflection
    /// patterns read from kenshi_x64.exe's table) and the RTPCs on them.
    fn make_aux(&mut self, root: &std::path::Path) {
        use kenshi_audio::roomverb::{er_patterns, RoomVerb, RoomVerbParams};
        let pats = er_patterns(&root.join("kenshi_x64.exe"));
        if pats.is_none() {
            eprintln!("sound: (stand-in) no early reflection patterns from kenshi_x64.exe: the reverbs without them");
        }
        let mut buses = Vec::new();
        let mut rtpcs = Vec::new();
        for id in AUX_BUS_IDS {
            let Some(b) = self.lib.buses.get(&id) else { continue };
            let mut fx = Vec::new();
            let mut params = Vec::new();
            let mut rs = Vec::new();
            let mut slots = b.fx.clone();
            slots.sort_by_key(|f| f.0);
            for (slot, fid, _) in slots {
                let Some((plugin, block)) = self.lib.effects.get(&fid) else { continue };
                let Some(p) = (*plugin == 0x0076_0003).then(|| RoomVerbParams::parse(block)).flatten() else { continue };
                fx.push((slot, RoomVerb::new(p, 48000, true, pats.as_ref())));
                for r in self.lib.effect_rtpcs.get(&fid).into_iter().flatten() {
                    let x = self.rtpc.get(&r.param).or_else(|| self.lib.params.get(&r.param)).copied().unwrap_or(0.0);
                    params.push((slot, r.prop as u16, r.value(x)));
                    rs.push(r.clone());
                }
            }
            buses.push(AuxBus::new(id, fx, params, b.fx_bypass));
            rtpcs.push(rs);
        }
        // the buses with a compressor (Init.bnk: VO), mixed before their effects run: theirs and
        // their parents' (`source::MixBus`)
        let mut ids: Vec<u32> = self.lib.buses.iter().filter(|(_, b)| b.fx.iter().any(|f| self.lib.effects.get(&f.1).is_some_and(|e| e.0 == 0x006c_0003))).map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let mut mix = Vec::new();
        let mut mix_fx = Vec::new();
        for id in ids {
            let chain = self.fx_chain(Some(id));
            mix_fx.push(chain.iter().map(|c| (c.0, c.1)).collect());
            mix.push(MixBus::new(id, chain.into_iter().map(|c| c.2).collect()));
        }
        if buses.len() == AUX_BUS_IDS.len() {
            self.aux = Some(Arc::new(AuxBuses::new(buses, mix)));
            self.aux_rtpcs = rtpcs;
            self.mix_fx = mix_fx;
        }
    }

    /// Mix bus `k`'s volume after its effects: its and its parents' bus volumes (0x05, the
    /// actions' bus volumes; F056680 sets the mix node's volume from F055624(bus, 0, 0x05),
    /// F056702 applies it to the buffer after the effects, the mixing buses above theirs in
    /// turn), the voice volumes (0x00) of the whole tree being the voices' (F055630:
    /// F055624(bus, 1, 0x00); `bus_voice_gain`).
    fn mix_post(&self, k: usize) -> f32 {
        let Some(m) = self.aux.as_ref().and_then(|a| a.mix.get(k)) else { return 1.0 };
        let vg = self.lib.bus_voice_gain(m.id, &|p| self.rtpc.get(&p).copied());
        if vg > 0.0 { self.bus_mix(Some(m.id)).0 / vg } else { 0.0 }
    }

    /// A voice's gain into mix bus `k`: `pre` x its buses' gains less the mix bus's volume after.
    fn mix_in(&self, k: usize, bus: Option<u32>, pre: f32) -> f32 {
        let post = self.mix_post(k);
        if post > 0.0 { pre * self.bus_mix(bus).0 / post } else { 0.0 }
    }

    /// The mix bus a voice's effects chain reaches, and where in it that bus's effects start.
    fn mix_of(&self, chain: &[(u32, u8, kenshi_audio::dsp::Effect)]) -> Option<(usize, usize)> {
        let aux = self.aux.as_ref()?;
        chain.iter().enumerate().find_map(|(i, c)| aux.mix.iter().position(|m| m.id == c.0).map(|k| (k, i)))
    }

    /// An auxiliary bus's effects all bypassed now (the actions' bits, else the bank's; bit 4
    /// all): it passes its sends on as they are (F056729 skips each effect, F056730 outputs
    /// the bus's buffer).
    fn aux_bypassed(&self, k: usize) -> bool {
        let Some(aux) = self.aux.as_ref() else { return true };
        let b = &aux.buses[k];
        let bits = self.fx_bypass.get(&b.id).copied().unwrap_or_else(|| self.lib.buses.get(&b.id).map_or(0, |x| x.fx_bypass));
        bits & 0x10 != 0 || b.slots().all(|s| bits & (1 << s) != 0)
    }

    /// A voice's sends now: what it passes on through the bypassed auxiliary buses (each
    /// send x the bus's gain), its gain into the active ones (`pre` x the send), its panning
    /// (rodio's Spatial::set_positions at the scale Bevy gives it: each ear's distance
    /// difference over the ears' distance, and 1 / distance squared up to 1).
    fn sends_now(&self, sends: &[(u32, f32)], dry_bus: Option<u32>, pre: f32, at: Option<Vec3>) -> (f32, [f32; AUX_BUSES], Option<[f32; 2]>) {
        let (mut pass, mut send) = (0.0, [0.0; AUX_BUSES]);
        let Some(aux) = self.aux.as_ref() else { return (0.0, send, None) };
        // the dry bus's voice volume (the volume options) is the voice's
        let vg = dry_bus.map_or(1.0, |b| self.lib.bus_voice_gain(b, &|p| self.rtpc.get(&p).copied()));
        for &(bus, db) in sends {
            let Some(k) = aux.buses.iter().position(|b| b.id == bus) else { continue };
            let g = vg * 10f32.powf(db / 20.0);
            if self.aux_bypassed(k) {
                pass += g * self.bus_mix(Some(bus)).0;
            } else {
                send[k] += pre * g;
            }
        }
        let pan = at.map(|e| {
            let (l, r) = self.ears.unwrap_or((Vec3::new(-2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)));
            let (e, l, r) = (e * SPATIAL_SCALE, l * SPATIAL_SCALE, r * SPATIAL_SCALE);
            let (ld2, rd2) = (l.distance_squared(e), r.distance_squared(e));
            let max = l.distance(r);
            let (ld, rd) = (ld2.sqrt(), rd2.sqrt());
            let lm = (((ld - rd) / max + 1.0) / 4.0 + 0.5).min(1.0);
            let rm = (((rd - ld) / max + 1.0) / 4.0 + 0.5).min(1.0);
            [lm * (1.0 / ld2).min(1.0), rm * (1.0 / rd2).min(1.0)]
        });
        (pass, send, pan)
    }

    fn load(&mut self, file: &str) -> bool {
        if self.banks.iter().any(|(n, _)| n == file) {
            return true;
        }
        let Ok(bytes) = std::fs::read(self.dir.join(file)) else { return false };
        let Some(bank) = Bank::parse(bytes) else { return false };
        self.lib.add(&bank);
        self.imusic.add(&bank);
        let k = self.banks.len();
        for o in bank.objects.iter().filter(|o| o.kind == 4) {
            self.event_bank.insert(o.id, k);
        }
        self.banks.push((file.to_string(), Arc::new(bank)));
        true
    }

    /// (assumption) A bank left: its sounds no longer cached (its nodes stay known).
    fn unload(&mut self, file: &str) {
        if let Some(k) = self.banks.iter().position(|(n, _)| n == file) {
            let (_, bank) = &self.banks[k];
            for id in bank.sounds.keys() {
                self.cache.remove(id);
            }
            // its containers go, and their playlist memories with them
            let ids: std::collections::HashSet<u32> = bank.objects.iter().map(|o| o.id).collect();
            self.playlists.retain(|(n, _), _| !ids.contains(n));
            // keep the index stable: an empty bank in its place
            self.banks[k].1 = Arc::new(Bank::default());
            self.banks[k].0 = String::new();
        }
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % 1_000_000) as f32 / 1_000_000.0
    }

    /// Post event `name` everywhere.
    pub fn post(&mut self, name: &str, channel: Channel) {
        self.post_with(name, None, &[], channel);
    }

    /// Post event `name` at a place with switches (group, value names).
    pub fn post_with(&mut self, name: &str, at: Option<Vec3>, switches: &[(&str, &str)], channel: Channel) {
        if !self.enabled {
            return;
        }
        self.name(name);
        self.posts.push(Post { event: name_id(name), at, switches: switches.iter().map(|(g, v)| (name_id(g), name_id(v))).collect(), channel, tag: None });
    }

    /// [`Sound::post_with`] its sounds tagged (stopped with [`Sound::stop_tag`]).
    pub fn post_tagged(&mut self, name: &str, at: Option<Vec3>, switches: &[(&str, &str)], channel: Channel, tag: u64) {
        if !self.enabled {
            return;
        }
        self.name(name);
        self.posts.push(Post { event: name_id(name), at, switches: switches.iter().map(|(g, v)| (name_id(g), name_id(v))).collect(), channel, tag: Some(tag) });
    }

    /// (testing) The event's name kept for the log.
    fn name(&mut self, name: &str) {
        if let Some(l) = self.log.as_mut() {
            l.names.entry(name_id(name)).or_insert_with(|| name.to_string());
        }
    }

    /// Set game parameter `name` everywhere (SetRTPCValue on no object / the global object).
    pub fn set_rtpc(&mut self, name: &str, v: f32) {
        self.rtpc.insert(name_id(name), v);
    }

    /// Set game parameter `name` on the sounds tagged `tag` (an emitter's or a character's game
    /// object).
    pub fn set_rtpc_tagged(&mut self, tag: u64, name: &str, v: f32) {
        self.rtpc_tag.insert((tag, name_id(name)), v);
    }

    /// The RTPCs' gain and pitch (cents) on sound node `node` started under `tag`.
    fn rtpc_mix(&self, node: u32, tag: Option<u64>) -> (f32, f32) {
        self.lib.rtpc_mix(node, &|p| tag.and_then(|t| self.rtpc_tag.get(&(t, p))).or_else(|| self.rtpc.get(&p)).copied())
    }

    /// Stop the sounds tagged `tag` (and their sequences).
    pub fn stop_tag(&mut self, tag: u64) {
        self.stops.push(tag);
        self.rtpc_tag.retain(|(t, _), _| *t != tag);
    }

    /// The game is unloaded (super::unload_world): what was to play dropped, the region's
    /// ambience and music banks unloaded; the voices playing are returned to be despawned.
    pub fn leave_world(&mut self) -> Vec<Entity> {
        self.posts.clear();
        self.seqs.clear();
        let mut gone: Vec<Entity> = self.music_plays.drain(..).flat_map(|m| m.voices.into_iter().map(|v| v.entity)).collect();
        gone.extend(self.music_fading.drain(..).map(|f| f.0));
        self.props_set.clear();
        self.rtpc_tag.clear();
        // the next game posts its own Create_or_Load_Game (F034836 / F048548 at each load)
        self.in_world = false;
        self.delayed.clear();
        self.stops.clear();
        if let Some((old, _)) = self.ambience.take()
            && let Some(k) = AMBIENCE.iter().position(|x| *x == old)
        {
            self.unload(&format!("SFX_Amb_{}.bnk", AMBIENCE_BANK[k]));
        }
        if let Some(old) = self.music.take() {
            self.unload(&format!("{old}_Music_Bank.bnk"));
        }
        for (old, _) in std::mem::take(&mut self.music_leaving) {
            self.unload(&format!("{old}_Music_Bank.bnk"));
        }
        self.music_until = -1.0e9;
        gone.extend(self.voices.drain(..).map(|v| v.entity));
        gone
    }

    /// The sounds and music started from these action targets stopped now.
    fn stop_roots(&mut self, commands: &mut Commands, roots: &[u32]) {
        let stop: Vec<Entity> = self.voices.iter().filter(|v| roots.contains(&v.root)).map(|v| v.entity).collect();
        for e in stop {
            commands.entity(e).despawn();
        }
        self.voices.retain(|v| !roots.contains(&v.root));
        for m in self.music_plays.iter_mut().filter(|m| roots.contains(&m.root)) {
            for v in m.voices.drain(..) {
                commands.entity(v.entity).despawn();
            }
            m.pending.clear();
            m.done = true;
        }
    }

    /// The music volume option (0 .. 1).
    fn music_volume(&self) -> f32 {
        self.volumes.get("Music volume").copied().unwrap_or(0.5)
    }

    /// A bus's gain and filters now (its volumes and the RTPCs on it and its parents; buses
    /// have no game object: the global values); no bus: none.
    fn bus_mix(&self, bus: Option<u32>) -> (f32, f32, f32) {
        let Some(b) = bus else { return (1.0, 0.0, 0.0) };
        let (mut g, l, h) = self.lib.bus_mix(b, &|p| self.rtpc.get(&p).copied());
        // the bus volumes set by actions (Pause_Game: SFX -96 dB, ambience -9 dB over 1 s;
        // Resume_Game resets them over 3 s) on it and its parents
        if !self.props_set.is_empty() {
            let mut id = b;
            for _ in 0..16 {
                if let Some(&(a, z, t0, len)) = self.props_set.get(&(id, Prop::BusVolume)) {
                    let x = if len <= 0.0 || self.now >= t0 + len { z } else { a + (z - a) * (self.now - t0) / len };
                    g *= 10f32.powf(x / 20.0);
                }
                match self.lib.buses.get(&id) {
                    Some(bb) if bb.parent != 0 => id = bb.parent,
                    _ => break,
                }
            }
        }
        (g, l, h)
    }

    /// A sound's audio, made once.
    fn audio(&mut self, source: u32) -> Option<Arc<[u8]>> {
        if let Some(h) = self.cache.get(&source) {
            return Some(h.clone());
        }
        let bank = self.banks.iter().find(|(_, b)| b.sounds.contains_key(&source))?.1.clone();
        let wem = bank.sound(source)?;
        if let Ok(info) = kenshi_audio::wem::info(wem) {
            self.lengths.insert(source, info.samples as f32 / info.sample_rate.max(1) as f32);
        }
        let ogg = match kenshi_audio::wem::to_ogg(wem) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("sound: {source}: {e}");
                return None;
            }
        };
        let h: Arc<[u8]> = ogg.into();
        self.cache.insert(source, h.clone());
        Some(h)
    }

    /// A voice's filters now (Wwise's 0 - 100): its nodes' properties, their RTPCs, the
    /// low-pass set on it or above it (`sets`: set-property actions in force) and its
    /// attenuation's curves at the listener's distance, summed ((assumption) Wwise adds them as
    /// it adds its relative properties), clamped to 0 - 100 by the filter.
    fn voice_filters(&self, node: u32, tag: Option<u64>, at: Option<Vec3>, sets: &[(u32, Prop, f32)]) -> (f32, f32) {
        let (mut l, mut h) = self.lib.filters(node);
        let (_, bl, bh) = self.bus_mix(self.lib.bus_of(node));
        l += bl;
        h += bh;
        let (_, _, rl, rh) = self.lib.rtpc_all(node, &|p| tag.and_then(|t| self.rtpc_tag.get(&(t, p))).or_else(|| self.rtpc.get(&p)).copied());
        l += rl;
        h += rh;
        for &(n, p, x) in sets {
            if p == Prop::LowPass && under_static(&self.lib, node, n) {
                l += x;
            }
        }
        if let (Some(at), Some(li), Some(a)) = (at, self.listener, self.lib.attenuation(node)) {
            let (al, ah) = a.filters(at.distance(li));
            l += al;
            h += ah;
        }
        (l, h)
    }

    /// The effects a voice on `bus` goes through (bus, slot, effect id): its bus's and its
    /// parents' up to the master, in slot order, those ported (kenshi_audio::dsp::Effect).
    fn fx_chain(&self, bus: Option<u32>) -> Vec<(u32, u8, kenshi_audio::dsp::Effect)> {
        let mut out = Vec::new();
        let mut id = match bus {
            Some(b) => b,
            None => return out,
        };
        for _ in 0..16 {
            let Some(b) = self.lib.buses.get(&id) else { break };
            let mut fx = b.fx.clone();
            fx.sort_by_key(|f| f.0);
            for (slot, fid, _) in fx {
                if let Some(e) = self.lib.effects.get(&fid).and_then(|(plugin, p)| kenshi_audio::dsp::Effect::new(*plugin, p)) {
                    out.push((id, slot, e));
                }
            }
            if b.parent == 0 {
                break;
            }
            id = b.parent;
        }
        out
    }

    /// Which of a voice's effects are bypassed now (bit k its effect k): its bus's bypass bits
    /// (the actions', else the bank's), bit n slot n, bit 4 all.
    fn fx_off(&self, fx: &[(u32, u8)]) -> u32 {
        let mut off = 0;
        for (k, &(bus, slot)) in fx.iter().enumerate() {
            let bits = self.fx_bypass.get(&bus).copied().unwrap_or_else(|| self.lib.buses.get(&bus).map_or(0, |b| b.fx_bypass));
            if bits & (1 << slot) != 0 || bits & 0x10 != 0 {
                off |= 1 << k;
            }
        }
        off
    }

    /// The set-property actions in force now: (node, property, offset).
    fn sets_now(&self) -> Vec<(u32, Prop, f32)> {
        let now = self.now;
        let at = |&(a, b, t0, len): &(f32, f32, f32, f32)| if len <= 0.0 || now >= t0 + len { b } else { a + (b - a) * (now - t0) / len };
        self.props_set.iter().map(|(&(n, p), v)| (n, p, at(v))).collect()
    }
}

/// Spawn one sound.
#[allow(clippy::too_many_arguments)]
fn spawn_sound(commands: &mut Commands, s: &mut Sound, assets: &mut Assets<WwiseSound>, source: u32, node: u32, root: u32, at: Option<Vec3>, channel: Channel) {
    let Some(bytes) = s.audio(source) else { return };
    let (db, cents) = s.lib.mix(node);
    let gain = 10f32.powf(db / 20.0);
    let bus = s.lib.bus_of(node);
    let (bg, _, _) = s.bus_mix(bus);
    let looped = s.lib.looped(node);
    // the play action's fade-in: from silence (raised each frame in `play`); the attenuation
    // at the listener's distance
    let fade = s.cur_fade;
    let att = attenuation_gain(s, node, at);
    let (rg, rc) = s.rtpc_mix(node, s.cur_tag);
    // its filters from the start
    let ctl = Arc::new(FilterCtl::default());
    let sets = s.sets_now();
    let (lpf, hpf) = s.voice_filters(node, s.cur_tag, at, &sets);
    ctl.set(lpf, hpf);
    // its buses' effects, those below a mix bus (whose own run on its mix)
    let mut chain = s.fx_chain(bus);
    let mixk = s.mix_of(&chain);
    if let Some((_, i)) = mixk {
        chain.truncate(i);
    }
    let mixk = mixk.map(|m| m.0);
    let fx: Vec<(u32, u8)> = chain.iter().map(|c| (c.0, c.1)).collect();
    ctl.set_fx(s.fx_off(&fx), gain * att * rg);
    let effects: Arc<[kenshi_audio::dsp::Effect]> = chain.into_iter().map(|c| c.2).collect();
    // its user sends: the dry bus's gain then in the source, the sink at the voice's own
    let sends = if s.aux.is_some() { s.lib.aux_sends(node) } else { Vec::new() };
    let send_ctl = (!sends.is_empty() || mixk.is_some()).then(|| {
        let c = Arc::new(SendCtl::new(mixk));
        let (pass, send, pan) = s.sends_now(&sends, bus, gain * att * rg, at);
        // on a mix bus its pass with its gain (the pass ring's), from silence if it fades in
        // (raised each frame in `play`)
        let pre = if fade > 0.0 { 0.0 } else { gain * att * rg };
        c.set(bg, if mixk.is_some() { pass * pre } else { pass }, send, pan, 2f32.powf((cents + rc) / 1200.0));
        if let Some(k) = mixk {
            c.set_mix(if pre > 0.0 { s.mix_in(k, bus, pre) } else { 0.0 });
        }
        c
    });
    let sink_bg = if send_ctl.is_some() { 1.0 } else { bg };
    // a looping sound loops in its source (`source`): played once, it never ends
    let settings = PlaybackSettings {
        mode: if looped { PlaybackMode::Once } else { PlaybackMode::Despawn },
        volume: Volume::Linear(if fade > 0.0 { 0.0 } else { gain * sink_bg * att * rg }),
        speed: 2f32.powf((cents + rc) / 1200.0),
        spatial: at.is_some(),
        spatial_scale: at.map(|_| SpatialScale::new(SPATIAL_SCALE)),
        ..PlaybackSettings::ONCE
    };
    if std::env::var("KENSHI_SOUND_DEBUG").is_ok() {
        eprintln!("sound: play {source} (node {node}) gain {gain:.2}{}{}", if looped { " looped" } else { "" }, at.map_or(String::new(), |a| format!(" at {a:.0}")));
    }
    let handle = assets.add(WwiseSound { bytes, ctl: ctl.clone(), looped, fx: effects, sends: send_ctl.clone().zip(s.aux.clone()) });
    let e = commands.spawn((AudioPlayer(handle), settings, Transform::from_translation(at.unwrap_or_default()))).id();
    if let Some(l) = s.log.as_mut() {
        l.started += 1;
        // each filtered voice's start: its values and cutoffs, its distance
        if lpf > 0.0 || hpf > 0.0 {
            let dist = at.zip(s.listener).map_or(-1.0, |(a, b)| a.distance(b));
            eprintln!(
                "audio: filter t={:.2} node={node} src={source} lpf={lpf:.1} ({:.0} Hz) hpf={hpf:.1} ({:.0} Hz) dist={dist:.0} {channel:?}",
                s.now,
                kenshi_audio::dsp::lpf_cutoff(lpf).unwrap_or(0.0),
                kenshi_audio::dsp::hpf_cutoff(hpf).unwrap_or(0.0)
            );
        }
        // each voice through bus effects: its chain (bus:slot) and those bypassed
        if !fx.is_empty() {
            let chain: Vec<String> = fx.iter().map(|(b, k)| format!("{b}:{k}")).collect();
            eprintln!("audio: fx t={:.2} node={node} src={source} bus={} chain={} off={:#x} level={:.2} {channel:?}", s.now, bus.unwrap_or(0), chain.join(","), s.fx_off(&fx), gain * att * rg);
        }
        // each voice with sends: them, what the bypassed buses pass on, the active ones' gains
        if !sends.is_empty() {
            let (pass, send, _) = s.sends_now(&sends, bus, gain * att * rg, at);
            eprintln!("audio: sends t={:.2} node={node} src={source} sends={sends:?} pass={pass:.3} into={send:.3?} {channel:?}", s.now);
        }
        // each ambient voice's start (the region's beds and bird calls), to check repeats
        if channel == Channel::Ambient {
            eprintln!("audio: voice t={:.2} node={node} src={source} root={root}", s.now);
        }
    }
    let speed = 2f32.powf(cents / 1200.0);
    s.voices.push(Voice { entity: e, root, tag: s.cur_tag, channel, node, gain, speed, fade_in: (fade > 0.0).then_some((s.now, fade)), at, ctl, looped, bus, fx, sends, send_ctl });
}

/// A sound's attenuation at the listener: its node's (or a parent's) attenuation curve at the
/// distance (game units, as Kenshi gives Wwise its positions); a sound everywhere, or without
/// one, 1.
fn attenuation_gain(s: &Sound, node: u32, at: Option<Vec3>) -> f32 {
    match (at, s.listener, s.lib.attenuation(node)) {
        (Some(at), Some(l), Some(a)) => a.gain(at.distance(l)),
        _ => 1.0,
    }
}

/// Start node `id` (from the action's target `root`): a continuous container as a sequence,
/// else what it picks now.
#[allow(clippy::too_many_arguments)]
fn start(commands: &mut Commands, s: &mut Sound, assets: &mut Assets<WwiseSound>, time: f32, id: u32, root: u32, at: Option<Vec3>, sw: &Switches, channel: Channel, depth: u32) {
    if depth > 16 {
        return;
    }
    let Some(n) = s.lib.nodes.get(&id).cloned() else { return };
    let delay = n.props.delay;
    match &n.kind {
        Kind::Sound { source, silent } => {
            if *silent {
                return;
            }
            if delay > 0.05 {
                s.delayed.push(Delayed { at_time: time + delay, source: *source, node: id, root, at, channel, tag: s.cur_tag });
            } else {
                spawn_sound(commands, s, assets, *source, id, root, at, channel);
            }
        }
        Kind::RanSeq { continuous: true, loops, flags, .. } => {
            let state = (flags & 0x02 != 0).then(PlaylistState::default);
            s.seqs.push(Seq { node: id, root, at, switches: sw.clone(), channel, next: time + delay, left: if *loops == 0 { None } else { Some(*loops as u32) }, state, tag: s.cur_tag });
        }
        Kind::RanSeq { .. } => {
            if let Some((c, _)) = choose(s, id, None) {
                start(commands, s, assets, time, c, root, at, sw, channel, depth + 1);
            }
        }
        Kind::Switch { group, default, map, .. } => {
            let want = sw.get(group).copied().unwrap_or(*default);
            let items = map.iter().find(|(v, _)| *v == want).or_else(|| map.iter().find(|(v, _)| v == default)).map(|(_, i)| i.clone()).unwrap_or_default();
            for c in items {
                start(commands, s, assets, time, c, root, at, sw, channel, depth + 1);
            }
        }
        Kind::Layer => {
            for c in n.children.clone() {
                start(commands, s, assets, time, c, root, at, sw, channel, depth + 1);
            }
        }
        Kind::Mixer => {}
    }
}

/// A random / sequence container's next child (and whether it ends a pass through its
/// playlist), by Wwise's rules as the bank stores them (`PlaylistState::next`: random or
/// sequence, standard or shuffle, avoid repeat, weights, restart backward); from `own` (a
/// continuous play's own memory) or the container's, kept between plays: one for all when it
/// is global (flag 0x10), else its game object's ((stand-in) the post's tag for the game object
/// Kenshi posts on; untagged posts share one).
fn choose(s: &mut Sound, id: u32, own: Option<&mut PlaylistState>) -> Option<(u32, bool)> {
    let kind = s.lib.nodes.get(&id)?.kind.clone();
    let Kind::RanSeq { flags, .. } = &kind else { return None };
    let mut rng = s.rng;
    let mut rand = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % 1_000_000) as f32 / 1_000_000.0
    };
    let out = match own {
        Some(st) => st.next(&kind, &mut rand),
        None => {
            let key = (id, if flags & 0x10 != 0 { None } else { s.cur_tag });
            s.playlists.entry(key).or_default().next(&kind, &mut rand)
        }
    };
    s.rng = rng;
    out
}

/// The longest sound a node would play (s), for a sequence's next start; a looping sound
/// never ends (infinite: the sequence stays on it, as Wwise's continuous container waits for
/// its child to end).
fn length_of(s: &Sound, id: u32, depth: u32) -> f32 {
    if depth > 8 {
        return 0.0;
    }
    let Some(n) = s.lib.nodes.get(&id) else { return 0.0 };
    match &n.kind {
        Kind::Sound { .. } if s.lib.looped(id) => f32::INFINITY,
        Kind::Sound { source, .. } => s.lengths.get(source).copied().unwrap_or(2.0) + n.props.delay,
        _ => n.children.iter().map(|&c| length_of(s, c, depth + 1)).fold(0.0, f32::max),
    }
}

/// Start the posted events, the sequences' next sounds and the delayed ones; drop the voices
/// done.
#[allow(clippy::too_many_arguments)]
pub fn play(
    mut commands: Commands,
    mut s: ResMut<Sound>,
    mut assets: ResMut<Assets<WwiseSound>>,
    time: Res<Time>,
    live: Query<Entity, With<Player>>,
    mut sinks: Query<&mut AudioSink>,
    listener: Query<(&GlobalTransform, &SpatialListener)>,
    mut aux_assets: ResMut<Assets<AuxSound>>,
) {
    let now = time.elapsed_secs();
    let s = &mut *s;
    s.now = now;
    s.listener = listener.iter().next().map(|g| g.0.translation());
    s.ears = listener.iter().next().map(|(g, l)| (g.transform_point(l.left_ear_offset), g.transform_point(l.right_ear_offset)));
    // the reverbs' voice, once; their bypass bits, gains and RTPCs each frame
    if let Some(aux) = s.aux.clone() {
        if !s.aux_playing && s.enabled {
            s.aux_playing = true;
            let h = aux_assets.add(AuxSound { aux: aux.clone() });
            commands.spawn((AudioPlayer(h), PlaybackSettings::ONCE));
        }
        for (k, b) in aux.buses.iter().enumerate() {
            let bits = s.fx_bypass.get(&b.id).copied().unwrap_or_else(|| s.lib.buses.get(&b.id).map_or(0, |x| x.fx_bypass));
            let vals: Vec<f32> = s.aux_rtpcs[k].iter().map(|r| r.value(s.rtpc.get(&r.param).or_else(|| s.lib.params.get(&r.param)).copied().unwrap_or(0.0))).collect();
            b.set(bits, s.bus_mix(Some(b.id)).0, &vals);
        }
        for (k, m) in aux.mix.iter().enumerate() {
            m.set(s.fx_off(&s.mix_fx[k]), s.mix_post(k));
        }
    }
    s.voices.retain(|v| live.get(v.entity).is_ok());
    // tags stopped: their sounds, sequences and waiting sounds
    for tag in std::mem::take(&mut s.stops) {
        for v in s.voices.iter().filter(|v| v.tag == Some(tag)) {
            commands.entity(v.entity).despawn();
        }
        s.voices.retain(|v| v.tag != Some(tag));
        s.seqs.retain(|q| q.tag != Some(tag));
        s.delayed.retain(|d| d.tag != Some(tag));
        for m in s.music_plays.iter_mut().filter(|m| m.tag == Some(tag)) {
            for v in m.voices.drain(..) {
                commands.entity(v.entity).despawn();
            }
            m.pending.clear();
            m.done = true;
        }
    }
    let posts = std::mem::take(&mut s.posts);
    for p in posts {
        s.cur_tag = p.tag;
        if let Some(l) = s.log.as_mut() {
            let n = l.names.get(&p.event).cloned().unwrap_or_else(|| p.event.to_string());
            if p.channel == Channel::Ambient {
                eprintln!("audio: post t={now:.2} {n} tag={:?}", p.tag);
            }
            *l.posts.entry(n).or_insert(0) += 1;
        }
        let mut sw = s.switches.clone();
        sw.extend(p.switches.iter().copied());
        let Some(actions) = s.lib.events.get(&p.event).cloned() else { continue };
        if std::env::var("KENSHI_SOUND_DEBUG").is_ok() {
            eprintln!("sound: event {} ({} actions)", p.event, actions.len());
        }
        for a in actions {
            match a {
                Action::Play(t) => {
                    if s.lib.nodes.contains_key(&t) {
                        // its fade-in (an ambience's 10 s)
                        s.cur_fade = s.lib.fades.get(&(p.event, t)).copied().unwrap_or(0.0);
                        start(&mut commands, s, &mut assets, now, t, t, p.at, &sw, p.channel, 0);
                        s.cur_fade = 0.0;
                    } else if s.imusic.nodes.contains_key(&t) {
                        // interactive music: from now, faded in over the action's fade
                        let fade = s.lib.fades.get(&(p.event, t)).copied().unwrap_or(0.0);
                        if std::env::var("KENSHI_SOUND_DEBUG").is_ok() {
                            eprintln!("sound: music {t} starts (fade {fade} s)");
                        }
                        s.music_plays.push(MusicPlay {
                            root: t,
                            tag: p.tag,
                            child: None,
                            switch_to: None,
                            jump: None,
                            dest_start: 0.0,
                            switching: None,
                            playlist: None,
                            walk: PlaylistWalk::default(),
                            played: false,
                            next_at: now,
                            segs: Vec::new(),
                            child_no: 0,
                            gens: vec![(0, Env::NONE, Env::NONE)],
                            next_inst: 0,
                            pending: Vec::new(),
                            voices: Vec::new(),
                            fade: (now, fade, if fade > 0.0 { 0.0 } else { 1.0 }, 1.0),
                            stopping: false,
                            done: false,
                        });
                    }
                }
                Action::Stop(t) => {
                    // interactive music: faded out over the action's fade, then gone
                    let fade = s.lib.fades.get(&(p.event, t)).copied().unwrap_or(0.0);
                    for k in 0..s.music_plays.len() {
                        if s.music_plays[k].root != t || s.music_plays[k].stopping {
                            continue;
                        }
                        let g = s.music_plays[k].gain(now);
                        let m = &mut s.music_plays[k];
                        m.stopping = true;
                        m.pending.clear();
                        m.fade = (now, fade, g, 0.0);
                    }
                    let under = |s: &Sound, mut n: u32| {
                        for _ in 0..32 {
                            if n == t {
                                return true;
                            }
                            match s.lib.nodes.get(&n) {
                                Some(x) => n = x.parent,
                                None => return false,
                            }
                        }
                        false
                    };
                    // the sounds: faded out over the action's fade (as the music), else at once
                    let stop: Vec<Entity> = s.voices.iter().filter(|v| v.root == t || under(s, v.root)).map(|v| v.entity).collect();
                    for e in stop {
                        match sinks.get(e) {
                            Ok(sink) if fade > 0.0 => s.music_fading.push((e, now, fade, sink.volume().to_linear())),
                            _ => commands.entity(e).despawn(),
                        }
                    }
                    s.voices.retain(|v| !(v.root == t || under_static(&s.lib, v.root, t)));
                    s.seqs.retain(|q| !(q.root == t || under_static(&s.lib, q.root, t)));
                }
                Action::SetState { group, state } => {
                    s.switches.insert(group, state);
                }
                // a property set on a node (an interior's Enter_Building: the outdoor ambience
                // -9 dB and -150 cents over 1.5 s; Leave_Building resets them over 1 s)
                Action::SetProp { target, prop, value, offset } => {
                    let fade = s.lib.fades.get(&(p.event, target)).copied().unwrap_or(0.0);
                    let own = match prop {
                        Prop::BusVolume => s.lib.buses.get(&target).map_or(0.0, |b| b.volume),
                        _ => s.lib.nodes.get(&target).map_or(0.0, |n| match prop {
                            Prop::Volume => n.props.volume,
                            Prop::Pitch => n.props.pitch,
                            _ => n.props.lpf,
                        }),
                    };
                    // absolute (independent): the node's own value replaced
                    let to = value.map_or(0.0, |v| if offset { v } else { v - own });
                    let from = s.props_set.get(&(target, prop)).map_or(0.0, |&(a, b, t0, len)| if len <= 0.0 || now >= t0 + len { b } else { a + (b - a) * (now - t0) / len });
                    s.props_set.insert((target, prop), (from, to, now, fade));
                    if std::env::var("KENSHI_SOUND_DEBUG").is_ok() {
                        eprintln!("sound: {prop:?} on {target}: {from:.1} -> {to:.1} over {fade} s");
                    }
                }
                // an effect bypassed or not (the regions' Enter_*: the outdoor reverb on; a
                // building's: the indoor one on, the outdoor off): the slots' bits over the bank's,
                // masked (F053511: (old & !mask) | (bits & mask); a reset puts the bank's back, F053512)
                Action::BypassFx { target, bypass, mask } => {
                    let bank = s.lib.buses.get(&target).map_or(0, |b| b.fx_bypass);
                    let cur = s.fx_bypass.get(&target).copied().unwrap_or(bank);
                    let new = match bypass {
                        Some(true) => cur | mask,
                        Some(false) => cur & !mask,
                        None => (cur & !mask) | (bank & mask),
                    };
                    s.fx_bypass.insert(target, new);
                }
                Action::Other(_) => {}
            }
        }
    }
    // the sequences
    let mut k = 0;
    while k < s.seqs.len() {
        if s.seqs[k].next > now {
            k += 1;
            continue;
        }
        let (node, root, at, sw, channel) = {
            let q = &s.seqs[k];
            (q.node, q.root, q.at, q.switches.clone(), q.channel)
        };
        s.cur_tag = s.seqs[k].tag;
        let mut own = s.seqs[k].state.take();
        let picked = choose(s, node, own.as_mut());
        s.seqs[k].state = own;
        let Some((c, pass_end)) = picked else {
            s.seqs.remove(k);
            continue;
        };
        start(&mut commands, s, &mut assets, now, c, root, at, &sw, channel, 0);
        // its loop count: passes through the playlist; the last pass's last child ends it
        let mut done = false;
        if pass_end && let Some(l) = s.seqs[k].left.as_mut() {
            *l = l.saturating_sub(1);
            done = *l == 0;
        }
        let (mode, t, lo, hi) = match s.lib.nodes.get(&node).map(|n| &n.kind) {
            Some(Kind::RanSeq { transition, .. }) => *transition,
            _ => (0, 0.0, 0.0, 0.0),
        };
        // the container's transition (AkTransitionMode): 0 none and 4 sample accurate (the next
        // as this one ends), 1 / 2 cross-fades (the next that long before the end; (stand-in)
        // without the fades), 3 a delay (that long after), 5 trigger rate (the next that long
        // after this one's start), with its random range; (stand-in) at least 0.5 s apart
        let t = (t + lo + (hi - lo) * s.rand()) / 1000.0;
        let next = match mode {
            5 => now + t.max(0.5),
            1 | 2 => now + (length_of(s, c, 0) - t).max(0.5),
            3 => now + (length_of(s, c, 0) + t).max(0.5),
            _ => now + length_of(s, c, 0).max(0.5),
        };
        if done {
            s.seqs.remove(k);
            continue;
        }
        s.seqs[k].next = next;
        k += 1;
    }
    // the delayed
    let due: Vec<Delayed> = {
        let (a, b): (Vec<_>, Vec<_>) = std::mem::take(&mut s.delayed).into_iter().partition(|d| d.at_time <= now);
        s.delayed = b;
        a
    };
    for d in due {
        s.cur_tag = d.tag;
        spawn_sound(&mut commands, s, &mut assets, d.source, d.node, d.root, d.at, d.channel);
    }
    s.cur_tag = None;
    // each sound's volume, speed and filters: its gain, its fade-in, the properties set on it
    // or above
    let sets = s.sets_now();
    s.props_set.retain(|_, v| !(v.1 == 0.0 && (v.3 <= 0.0 || now >= v.2 + v.3)));
    let mut voices = std::mem::take(&mut s.voices);
    for v in &mut voices {
        let Ok(mut sink) = sinks.get_mut(v.entity) else { continue };
        let (mut db, mut cents) = (0.0, 0.0);
        for &(n, p, x) in &sets {
            if under_static(&s.lib, v.node, n) {
                match p {
                    Prop::Volume => db += x,
                    Prop::Pitch => cents += x,
                    Prop::LowPass | Prop::BusVolume => {}
                }
            }
        }
        let (lpf, hpf) = s.voice_filters(v.node, v.tag, v.at, &sets);
        v.ctl.set(lpf, hpf);
        let k = match v.fade_in {
            Some((t0, len)) => {
                let k = ((now - t0) / len).clamp(0.0, 1.0);
                if k >= 1.0 {
                    v.fade_in = None;
                }
                k
            }
            None => 1.0,
        };
        let (rg, rc) = s.rtpc_mix(v.node, v.tag);
        cents += rc;
        let pre = v.gain * k * 10f32.powf(db / 20.0) * attenuation_gain(s, v.node, v.at) * rg;
        if !v.fx.is_empty() {
            v.ctl.set_fx(s.fx_off(&v.fx), pre);
        }
        let sp = v.speed * 2f32.powf(cents / 1200.0);
        // with sends: the dry bus's gain in the source (`SendCtl`), the sink at `pre`
        let g = match v.send_ctl.as_ref() {
            Some(c) => {
                let (pass, send, pan) = s.sends_now(&v.sends, v.bus, pre, v.at);
                c.set(s.bus_mix(v.bus).0, if c.mix_bus().is_some() { pass * pre } else { pass }, send, pan, sp);
                if let Some(k) = c.mix_bus() {
                    c.set_mix(s.mix_in(k, v.bus, pre));
                }
                pre
            }
            None => pre * s.bus_mix(v.bus).0,
        };
        if (sink.volume().to_linear() - g).abs() > 1e-4 {
            sink.set_volume(Volume::Linear(g));
        }
        if (sink.speed() - sp).abs() > 1e-4 {
            sink.set_speed(sp);
        }
    }
    s.voices = voices;
}

/// The next segment music play `k` plays (its switch's child, playlist walk or segment); None:
/// none left.
fn next_segment(s: &mut Sound, k: usize) -> Option<u32> {
    let switches = s.switches.clone();
    let mut node = {
        let m = &mut s.music_plays[k];
        if let Some(c) = m.switch_to.take() {
            m.child = Some(c);
            m.playlist = None;
            m.walk = PlaylistWalk::default();
            m.played = false;
        }
        m.child.unwrap_or(m.root)
    };
    for _ in 0..8 {
        let kind = s.imusic.nodes.get(&node)?.kind.clone();
        match kind {
            MusicKind::Segment { .. } => {
                let m = &mut s.music_plays[k];
                if m.played {
                    return None;
                }
                m.played = true;
                return Some(node);
            }
            MusicKind::Playlist { items, .. } => {
                if s.music_plays[k].playlist != Some(node) {
                    let m = &mut s.music_plays[k];
                    m.playlist = Some(node);
                    m.walk = PlaylistWalk::default();
                }
                // the step and avoid-repeat memories are the playlist's own, kept between plays
                let mut walk = std::mem::take(&mut s.music_plays[k].walk);
                if walk.step.is_empty() && walk.recent.is_empty() {
                    if let Some((st, re)) = s.music_memory.get(&node) {
                        walk.step = st.clone();
                        walk.recent = re.clone();
                    }
                }
                // a transition's jump to: the walk starts at that item
                if let Some(j) = s.music_plays[k].jump.take() {
                    walk.jump(&items, j);
                }
                let mut rng = s.rng;
                let mut rand = || {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    (rng % 1_000_000) as f32 / 1_000_000.0
                };
                let next = walk.next(&items, &mut rand);
                s.rng = rng;
                s.music_memory.insert(node, (walk.step.clone(), walk.recent.clone()));
                s.music_plays[k].walk = walk;
                return next;
            }
            MusicKind::Switch { .. } => {
                let c = s.imusic.switch_child(node, &|g| switches.get(&g).copied());
                if c == 0 {
                    return None;
                }
                node = c;
            }
            MusicKind::Track { .. } => return None,
        }
    }
    None
}

/// Interactive music, each frame: switches following their values, segments started at their
/// entry cues, clips at their places, fades.
pub fn music(mut commands: Commands, mut s: ResMut<Sound>, mut assets: ResMut<Assets<WwiseSound>>, time: Res<Time>, mut sinks: Query<&mut AudioSink>, live: Query<Entity, With<Player>>) {
    let now = time.elapsed_secs();
    let s = &mut *s;
    let debug = std::env::var("KENSHI_SOUND_DEBUG").is_ok();
    // the voices fading out after a switch's immediate change
    s.music_fading.retain(|&(e, t0, len, g)| {
        let left = if len > 0.0 { 1.0 - (now - t0) / len } else { 0.0 };
        if left <= 0.0 || live.get(e).is_err() {
            if live.get(e).is_ok() {
                commands.entity(e).despawn();
            }
            return false;
        }
        if let Ok(mut sink) = sinks.get_mut(e) {
            sink.set_volume(Volume::Linear(g * left));
        }
        true
    });
    for k in 0..s.music_plays.len() {
        let root = s.music_plays[k].root;
        // a switch following its value: the transition rule (the last that fits the segment
        // playing and the child wanted, F057770) waits for its sync point
        if !s.music_plays[k].stopping
            && !s.music_plays[k].done
            && s.music_plays[k].child.is_some()
            && s.music_plays[k].switch_to.is_none()
            && let Some(MusicKind::Switch { .. }) = s.imusic.nodes.get(&root).map(|n| &n.kind)
        {
            let switches = s.switches.clone();
            let want = s.imusic.switch_child(root, &|g| switches.get(&g).copied());
            let m = &s.music_plays[k];
            let target = m.switching.as_ref().map(|x| x.0).or(m.child);
            if m.switching.is_some() && Some(want) == m.child {
                // back to the child playing before the sync point: no change
                s.music_plays[k].switching = None;
            } else if target != Some(want) {
                let cur = m.child.unwrap_or(0);
                let playing = m.segs.iter().filter(|g| g.child_no == m.child_no && g.entry_at <= now).last().map_or(cur, |g| g.seg);
                let rule = s.imusic.rule(root, &s.imusic.chain(playing, root), &s.imusic.chain(want, root));
                // the earliest sync point: the source's fade-out (its time less its offset before
                // it) and the destination's start (a pre-entry) not before now (F058205;
                // (assumption) the destination's first segment has no pre-entry: none in Kenshi)
                let lead = ((rule.fade_out - rule.fade_out_offset) as f32 / 1000.0).max(-dest_start(&rule, 0.0)).max(0.0);
                if debug {
                    eprintln!(
                        "sound: music {root} switches {cur} -> {want}: sync {} after +{lead:.2} s, out {} ms curve {} offset {}, in {} ms curve {} offset {}, post-exit {} pre-entry {} jump {}",
                        rule.sync, rule.fade_out, rule.fade_out_curve, rule.fade_out_offset, rule.fade_in, rule.fade_in_curve, rule.fade_in_offset, rule.play_post_exit, rule.play_pre_entry, rule.jump_to
                    );
                }
                s.music_plays[k].switching = Some((want, rule, now + lead));
            }
        }
        // the switch's sync point: in the child's segments from the one playing, the first that
        // holds one (F057856: immediate, next grid, bar or beat from the entry cue, the exit cue)
        if let Some((want, rule, min)) = s.music_plays[k].switching.clone() {
            let m = &s.music_plays[k];
            let sync = m.segs.iter().filter(|g| g.child_no == m.child_no && g.exit_at >= now).find_map(|g| sync_point(&s.imusic, g, rule.sync, min));
            if let Some(at) = sync {
                // the source fades out (or stops) by the rule; its segments after the sync point
                // never play; the destination starts at it, fading in from its start
                let out = Env::fade_out(&rule, at, now, rule.sync == 7);
                let start = dest_start(&rule, 0.0);
                let fin = Env::fade_in(&rule, at, start);
                let m = &mut s.music_plays[k];
                let old = m.child_no;
                let gone: Vec<u32> = m.segs.iter().filter(|g| g.child_no == old && g.entry_at >= at).map(|g| g.inst).collect();
                m.segs.retain(|g| !gone.contains(&g.inst));
                m.pending.retain(|c| !gone.contains(&c.inst));
                if let Some(e) = m.gens.iter_mut().find(|e| e.0 == old) {
                    e.2 = out;
                }
                m.child_no += 1;
                m.gens.push((m.child_no, fin, Env::NONE));
                m.switch_to = Some(want);
                m.jump = (rule.jump_to != 0).then_some(rule.jump_to);
                m.dest_start = start;
                m.next_at = at;
                m.switching = None;
                if debug {
                    eprintln!(
                        "sound: music {root} syncs to {want} at t={at:.2} (+{:.2} s): source fade {:.2}..{:.2} stop {:.2}, destination from t={:.2} fade {:.2} s",
                        at - now,
                        out.t0,
                        out.t0 + out.len,
                        out.stop,
                        at + start,
                        fin.len
                    );
                }
            }
        }
        // the next segment at its entry cue, chosen ahead by its playlist's transitions' lead (a
        // fade-out that starts before the exit cue)
        let lead = if s.music_plays[k].switch_to.is_some() { 0.0 } else { playlist_lead(&s.imusic, s.music_plays[k].playlist) };
        if !s.music_plays[k].stopping && !s.music_plays[k].done && s.music_plays[k].next_at - lead <= now {
            if s.music_plays[k].child.is_none()
                && let Some(MusicKind::Switch { .. }) = s.imusic.nodes.get(&root).map(|n| &n.kind)
            {
                let switches = s.switches.clone();
                let c = s.imusic.switch_child(root, &|g| switches.get(&g).copied());
                s.music_plays[k].child = Some(c);
            }
            // the segment before it in the same child and playlist: their transition rule
            let prev = {
                let m = &s.music_plays[k];
                if m.switch_to.is_none() { m.playlist.and_then(|pl| m.segs.iter().rposition(|g| g.child_no == m.child_no).map(|i| (i, pl))) } else { None }
            };
            match next_segment(s, k) {
                Some(seg) => {
                    let Some(n) = s.imusic.nodes.get(&seg).cloned() else { continue };
                    let MusicKind::Segment { entry, exit, .. } = n.kind else { continue };
                    let at = s.music_plays[k].next_at;
                    let pre = (entry / 1000.0) as f32;
                    // a playlist's transition (F058221): the previous segment fades out (or
                    // stops) by it ((assumption) at its exit cue whatever its sync: every
                    // playlist rule in Kenshi syncs to it), this one fades in from its start
                    let (fin, start) = match prev {
                        Some((i, pl)) if s.music_plays[k].playlist == Some(pl) => {
                            let ps = s.music_plays[k].segs[i].seg;
                            let rule = s.imusic.rule(pl, &s.imusic.chain(ps, pl), &s.imusic.chain(seg, pl));
                            let out = Env::fade_out(&rule, at, now, true);
                            s.music_plays[k].segs[i].fade_out = out;
                            let start = dest_start(&rule, pre);
                            if debug && (rule.fade_out > 0 || rule.fade_in > 0 || !rule.play_post_exit) {
                                eprintln!(
                                    "sound: music {root} playlist {pl}: {ps} -> {seg} at t={at:.2}: out {} ms curve {} offset {} (fade {:.2}..{:.2}, stop {:.2}), in {} ms curve {} offset {} from t={:.2}",
                                    rule.fade_out,
                                    rule.fade_out_curve,
                                    rule.fade_out_offset,
                                    out.t0,
                                    out.t0 + out.len,
                                    out.stop,
                                    rule.fade_in,
                                    rule.fade_in_curve,
                                    rule.fade_in_offset,
                                    at + start
                                );
                            }
                            (Env::fade_in(&rule, at, start), start)
                        }
                        _ => (Env::NONE, std::mem::take(&mut s.music_plays[k].dest_start)),
                    };
                    let inst = s.music_plays[k].next_inst;
                    s.music_plays[k].next_inst += 1;
                    let child_no = s.music_plays[k].child_no;
                    if debug {
                        eprintln!("sound: music {root} plays segment {seg} at t={at:.2} ({:.1} s{})", (exit - entry) / 1000.0, if n.children.is_empty() { ", silent" } else { "" });
                    }
                    // where it starts sounding: its start against the entry cue, no sooner than
                    // its pre-entry
                    let from = at + start.max(-pre);
                    for t in &n.children {
                        let Some(MusicKind::Track { clips, kind, sub_tracks, switch }) = s.imusic.nodes.get(t).map(|x| x.kind.clone()) else { continue };
                        // the sub-track: a random step track's at random, a switch track's by its
                        // switch, a sequence step track's in turn (assumption: from the first)
                        let sub = match kind {
                            1 => Some((s.rand() * sub_tracks.max(1) as f32) as u32),
                            2 => {
                                let c = s.music_memory_tracks.entry(*t).or_insert(0);
                                let v = *c % sub_tracks.max(1);
                                *c += 1;
                                Some(v)
                            }
                            3 => switch.as_ref().map(|(g, d, ids)| {
                                let v = s.switches.get(g).copied().unwrap_or(*d);
                                ids.iter().position(|x| *x == v).unwrap_or(0) as u32
                            }),
                            _ => None,
                        };
                        let db = s.imusic.volume(*t);
                        for c in clips.iter().filter(|c| sub.is_none_or(|v| c.sub_track == v)) {
                            // a clip plays its source from its begin trim to its end trim
                            let start = at + ((c.play_at + c.begin_trim - entry) / 1000.0) as f32;
                            let end = at + ((c.play_at + c.duration + c.end_trim - entry) / 1000.0) as f32;
                            if end <= from {
                                continue;
                            }
                            let seek = (c.begin_trim / 1000.0) as f32 + (from - start).max(0.0);
                            s.music_plays[k].pending.push(MusicClip { start: start.max(from), source: c.source, db, seek, inst, end });
                        }
                    }
                    let exit_at = at + ((exit - entry) / 1000.0).max(0.05) as f32;
                    let m = &mut s.music_plays[k];
                    m.segs.push(SegPlay { inst, seg, child_no, entry_at: at, exit_at, fade_in: fin, fade_out: Env::NONE });
                    m.next_at = exit_at;
                    s.music_until = exit_at;
                }
                None => s.music_plays[k].done = true,
            }
        }
        // the clips due (a late one seeks to where it should be)
        let due: Vec<MusicClip> = {
            let m = &mut s.music_plays[k];
            let (a, b): (Vec<_>, Vec<_>) = std::mem::take(&mut m.pending).into_iter().partition(|c| c.start <= now);
            m.pending = b;
            a
        };
        let bus = s.imusic.bus_of(s.music_plays[k].root);
        for c in due {
            if c.end <= now {
                continue;
            }
            let Some(bytes) = s.audio(c.source) else { continue };
            let h = assets.add(WwiseSound { bytes, ctl: Arc::default(), looped: false, fx: Arc::from([]), sends: None });
            let base = 10f32.powf(c.db / 20.0);
            let bg = s.bus_mix(bus).0;
            let m = &s.music_plays[k];
            let g = m.gain(now) * m.env(c.inst, now).0;
            let e = commands.spawn((AudioPlayer(h), PlaybackSettings { mode: PlaybackMode::Despawn, volume: Volume::Linear(base * bg * g), ..PlaybackSettings::ONCE })).id();
            if let Some(l) = s.log.as_mut() {
                l.started += 1;
            }
            let late = (now - c.start).max(0.0) + c.seek;
            if late > 0.05 {
                s.music_seek.push((e, late));
            }
            s.music_plays[k].voices.push(MusicVoice { entity: e, base, inst: c.inst, end: c.end, born: now });
        }
        // fades (the play's, its segments' and children's transitions', its bus's gain now);
        // voices past their stop or their clip's end gone
        let g = s.music_plays[k].gain(now) * s.bus_mix(bus).0;
        let m = &mut s.music_plays[k];
        // (a voice spawned this frame is not in the query yet)
        m.voices.retain(|v| v.born == now || live.get(v.entity).is_ok());
        let mut keep = Vec::new();
        for v in std::mem::take(&mut m.voices) {
            let (env, stop) = m.env(v.inst, now);
            if now >= stop || now >= v.end {
                commands.entity(v.entity).despawn();
                continue;
            }
            if let Ok(mut sink) = sinks.get_mut(v.entity) {
                sink.set_volume(Volume::Linear(v.base * g * env));
            }
            keep.push(v);
        }
        m.voices = keep;
        let stops: Vec<(u32, f32)> = m.pending.iter().map(|c| (c.inst, m.env(c.inst, now).1)).collect();
        let mut i = 0;
        m.pending.retain(|c| {
            let ok = c.start < stops[i].1;
            i += 1;
            ok
        });
        // the segments and children long past
        let live_insts: Vec<u32> = m.voices.iter().map(|v| v.inst).chain(m.pending.iter().map(|c| c.inst)).collect();
        let cur = m.child_no;
        m.segs.retain(|g| g.child_no == cur && g.exit_at > now - 30.0 || live_insts.contains(&g.inst));
        let gens: Vec<u32> = m.segs.iter().map(|g| g.child_no).collect();
        m.gens.retain(|e| e.0 == cur || gens.contains(&e.0));
        if m.stopping && g <= 0.0 {
            for v in m.voices.drain(..) {
                commands.entity(v.entity).despawn();
            }
            m.done = true;
        }
    }
    // seeks once the sinks are there
    s.music_seek.retain(|&(e, at)| match sinks.get_mut(e) {
        Ok(sink) => {
            let _ = sink.try_seek(std::time::Duration::from_secs_f32(at));
            false
        }
        Err(_) => live.get(e).is_ok(),
    });
    s.music_plays.retain(|m| !(m.done && m.voices.is_empty() && m.pending.is_empty()));
}

fn under_static(lib: &Library, mut n: u32, t: u32) -> bool {
    for _ in 0..32 {
        if n == t {
            return true;
        }
        match lib.nodes.get(&n) {
            Some(x) => n = x.parent,
            None => return false,
        }
    }
    false
}

/// The listener on the camera.
pub fn listener(mut commands: Commands, cams: Query<Entity, (MainCam, Without<SpatialListener>)>) {
    for e in &cams {
        commands.entity(e).insert(SpatialListener::new(4.0));
    }
}

/// The menu's theme until a game begins (MainMenu: "Boot_Up_Game"; "Create_or_Load_Game").
pub fn menu_music(mut commands: Commands, mut s: ResMut<Sound>, ready: Option<Res<WorldReady>>, mut started: Local<bool>) {
    if !*started {
        *started = true;
        if ready.is_none() {
            s.post("Boot_Up_Game", Channel::Music);
        }
    }
    if ready.is_some() && !s.in_world {
        s.in_world = true;
        // "Create_or_Load_Game": its own sound and the theme stopped (its stop action)
        s.post("Create_or_Load_Game", Channel::Music);
        let _ = &mut commands;
    }
}

/// The region's ambience and music: on a change of region (or of day and night) "Leave_" the
/// old and "Enter_<new>_<Day|Night>"; music every "Music frequency" minutes.
pub fn regions(
    mut commands: Commands,
    mut s: ResMut<Sound>,
    game: Res<Game>,
    weather: Option<Res<super::WeatherState>>,
    time: Res<Time>,
    _ready: Res<WorldReady>,
) {
    let Some(w) = weather else { return };
    let Some(r) = w.current else { return };
    let Some(group) = game.sim.data.get(&w.regions[r].biome_group) else { return };
    let int = |k: &str| group.ints.get(k).copied();
    // Sky's day test (F040780): the hour between the GLOBAL CONSTANTS "sunrise" and "sunset"
    let hour = game.sim.hour();
    let day = (game.sim.sunrise as f64) < hour && hour < game.sim.sunset as f64;
    let day = s.force_day.unwrap_or(day);
    // the state the ambience switches on
    s.switches.insert(name_id("Time_in_Game"), name_id(if day { "day" } else { "night" }));
    if let Some(a) = int("ambience").and_then(|a| AMBIENCE.get(a as usize)) {
        let k = AMBIENCE.iter().position(|x| x == a).unwrap_or(0);
        let want = (a.to_string(), day);
        if s.ambience.as_ref() != Some(&want) {
            if let Some((old, _)) = s.ambience.clone() {
                // F028313: "Leave_<old>" only for another ambience (its state's low byte); day
                // and night of one ambience just post the other "Enter_" (its stop actions end
                // the one playing)
                if old != *a {
                    s.post(&format!("Leave_{old}"), Channel::Ambient);
                    // a new region: the notification (the banner's "New_Biome")
                    s.post_with("Notifications", None, &[("Notifications", "New_Biome")], Channel::Ui);
                }
                if old != *a {
                    let ok = AMBIENCE.iter().position(|x| *x == old).unwrap_or(0);
                    s.unload(&format!("SFX_Amb_{}.bnk", AMBIENCE_BANK[ok]));
                }
            }
            s.load(&format!("SFX_Amb_{}.bnk", AMBIENCE_BANK[k]));
            s.post(&format!("Enter_{a}_{}", if day { "Day" } else { "Night" }), Channel::Ambient);
            if std::env::var("KENSHI_SOUND_DEBUG").is_ok() {
                eprintln!("sound: ambience {a} {}", if day { "day" } else { "night" });
            }
            s.ambience = Some(want);
        }
    }
    // music: the region's (F028312): the Biomes switch and Music_<music>_Play to post; the one
    // left plays on until its bank goes 60 s later (F028318)
    let now = time.elapsed_secs();
    let music = int("music").and_then(|m| MUSIC.get(m as usize)).map(|m| m.to_string());
    if music != s.music {
        if let Some(old) = s.music.take() {
            s.music_leaving.push((old, now + 60.0));
        }
        if let Some(m) = &music {
            s.music_leaving.retain(|(o, _)| o != m);
            s.load(&format!("{m}_Music_Bank.bnk"));
            s.switches.insert(name_id("Biomes"), name_id(m));
        }
        s.music = music.clone();
    }
    for (old, _) in s.music_leaving.iter().filter(|(_, at)| now > *at).cloned().collect::<Vec<_>>() {
        // (stand-in for UnloadBank stopping its sounds) the music playing from it stops
        let roots: Vec<u32> = s.lib.events.get(&name_id(&format!("Music_{old}_Play"))).map(|a| a.iter().filter_map(|x| if let Action::Play(t) = x { Some(*t) } else { None }).collect()).unwrap_or_default();
        s.stop_roots(&mut commands, &roots);
        s.unload(&format!("{old}_Music_Bank.bnk"));
    }
    s.music_leaving.retain(|(_, at)| now <= *at);
    // F028318: on the real-time clock, every 0.8 to 1.4 x the "Music frequency" (the unit random),
    // the region's music posted when the music volume is above 0 (none posted without one)
    if now > s.music_next {
        let u = s.rand();
        let (lo, hi) = (s.music_frequency * 0.8, s.music_frequency * 1.4);
        s.music_next = u * (hi - lo) + lo + now;
        if let Some(m) = music
            && s.music_volume() > 0.0
        {
            s.post(&format!("Music_{m}_Play"), Channel::Music);
        }
    }
}

/// Kenshi's RaceSound (fcs_enums.def; a RACE's "sounds"): its voice (VO_Races, by gender for
/// humans and shek) or creature (Creature_VO, WEAPONS, Armor_Worn).
fn race_sound(game: &Game, id: usize) -> (Option<&'static str>, Option<&'static str>) {
    let p = &game.sim.folk[id];
    let race = p.race.clone().or_else(|| game.looks.get(&id).map(|l| l.race.clone()));
    let rec = race.as_deref().and_then(|r| game.sim.data.get(r).or_else(|| game.sim.data.of_type(kenshi_data::ItemType::Race).find(|x| x.name == r)));
    let female = game.looks.get(&id).is_some_and(|l| l.female);
    let k = rec.and_then(|r| r.ints.get("sounds").copied()).unwrap_or(0);
    match k {
        0 => (Some(if female { "human_female" } else { "human_male" }), None),
        1 => (Some(if female { "shek_female" } else { "shek_male" }), None),
        2 => (Some("Hive"), None),
        3 => (Some("SKELETON"), None),
        4 => (None, Some("beak")),
        5 => (None, Some("Bull")),
        6 => (None, Some("cage")),
        7 => (None, Some("dog")),
        8 => (None, Some("duck")),
        9 => (None, Some("Gar")),
        10 => (None, Some("goat")),
        11 => (None, Some("Gorillo")),
        12 => (None, Some("IronSpider")),
        13 => (None, Some("Leviathan")),
        14 => (None, Some("pack")),
        15 => (None, Some("Spider")),
        16 => (None, Some("Turtle")),
        _ => (Some("human_male"), None),
    }
}

fn place(game: &Game, id: usize) -> Vec3 {
    Vec3::from(game.sim.folk[id].mover.position_units()) - game.zone.origin + Vec3::Y * 10.0
}

/// The fights: a swing "Attack" (WEAPONS: the weapon kind, a creature attack, unarmed
/// "HtH_Punch" or "HtH_Kick" by the striking limb, "_Robot" for a robot or a robotic limb), now
/// and then the attacker "VO_ATTACK"; a hit "Impact" (Impacts: "Heavy_Hit"
/// from 25 damage, else "Light_Hit"; unarmed "HtH_Impacts") and the victim "VO_Get_Hit"; a block
/// "Impact" "Parry"; someone falling "VO_Drop" (a creature dying "VO_Creature_Die").
/// (assumption) The timing within the swing and the voice chance are not decompiled: the swing
/// start, one voice in three.
#[allow(clippy::too_many_arguments)]
pub fn fights(
    mut s: ResMut<Sound>,
    mut game: ResMut<Game>,
    mut down: Local<Vec<bool>>,
    look: Res<kenshi_render::terrain_material::TerrainLook>,
    mut overlays: Local<super::Overlays>,
    _ready: Res<WorldReady>,
) {
    let cues = std::mem::take(&mut game.sim.arena.sh.cues);
    let near = |game: &Game, id: usize| place(game, id).distance(game.focus) < 1500.0;
    for c in cues {
        match c {
            kenshi_combat::arena::Cue::Swing(me) => {
                if !near(&game, me) {
                    continue;
                }
                use kenshi_combat::weapon_category::WeaponCategory as W;
                let (voice, creature) = race_sound(&game, me);
                // AttackState::tryAttack (F029615): an unarmed attack's striking limb (its last
                // frame's) picks a punch (an arm, 0 / 1) or a kick; a robot's, or a robotic limb's
                // (MedicalSystem limb state 2), the robot one
                let limb = game.sim.arena.f[me].last_attack.and_then(|k| game.sim.arena.sh.attacks.get(k)).and_then(|t| t.frame(i32::MAX)).map(|f| f.limb);
                let kick = limb.is_some_and(|l| l != 0 && l != 1);
                let robotic = limb.and_then(|l| game.sim.folk[me].limbs.get(l as usize)).is_some_and(|x| x.is_some());
                let robot = voice == Some("SKELETON") || robotic;
                let weapon = match (creature, Some(game.sim.arena.f[me].wielded.category)) {
                    (Some("Gorillo"), _) => "Gorillo_Fhand",
                    (Some(c), _) => c,
                    // drawWeapon (F039274) sets Weapons by the weapon's category (the table at
                    // 0x141e60c50; unarmed sets none): polearms sound blunt
                    (None, Some(W::SkillKatanas)) => "Katanas",
                    (None, Some(W::SkillSabres)) => "Sabres",
                    (None, Some(W::SkillBlunt | W::AttackPolearms)) => "Blunt",
                    (None, Some(W::SkillHeavy)) => "Heavy",
                    (None, Some(W::SkillHackers)) => "Hackers",
                    (None, Some(W::SkillBow)) => "Bow",
                    (None, Some(W::SkillTurret)) => "Turret",
                    _ => match (kick, robot) {
                        (false, false) => "HtH_Punch",
                        (false, true) => "HtH_Punch_Robot",
                        (true, false) => "HtH_Kick",
                        (true, true) => "HtH_Kick_Robot",
                    },
                };
                let at = Some(place(&game, me));
                s.post_with("Attack", at, &[("WEAPONS", weapon)], Channel::Sfx);
                if let Some(v) = voice
                    && s.rand() < 0.33
                {
                    s.post_with("VO_ATTACK", at, &[("VO_Races", v)], Channel::Vo);
                }
            }
            kenshi_combat::arena::Cue::Hit(a, v, dmg) => {
                if !near(&game, v) {
                    continue;
                }
                let unarmed = game.sim.arena.f[a].wielded.category == kenshi_combat::weapon_category::WeaponCategory::SkillUnarmed && race_sound(&game, a).1.is_none();
                let impact = if unarmed {
                    if race_sound(&game, v).0 == Some("SKELETON") { "HtH_Impacts_Robot" } else { "HtH_Impacts" }
                } else if dmg >= 25.0 {
                    "Heavy_Hit"
                } else {
                    "Light_Hit"
                };
                let at = Some(place(&game, v));
                s.post_with("Impact", at, &[("Impacts", impact)], Channel::Sfx);
                match race_sound(&game, v) {
                    (Some(voice), _) => s.post_with("VO_Get_Hit", at, &[("VO_Races", voice)], Channel::Vo),
                    (_, Some(c)) => s.post_with("VO_Creature_Alert", at, &[("Creature_VO", c)], Channel::Vo),
                    _ => {}
                }
            }
            kenshi_combat::arena::Cue::Block(d, _, dodged) => {
                if !dodged && near(&game, d) {
                    s.post_with("Impact", Some(place(&game, d)), &[("Impacts", "Parry")], Channel::Sfx);
                }
            }
            // a crossbow shot: "Attack" with WEAPONS its "shoot sound" (F033867, F033877)
            kenshi_combat::arena::Cue::Shoot(me, weapon) => {
                if near(&game, me) {
                    s.post_with("Attack", Some(place(&game, me)), &[("WEAPONS", weapon)], Channel::Sfx);
                }
            }
            // (assumption) the reload clip's "Reload Crossbow" event posts "Reload" (WEAPONS
            // Crossbow) as the reload begins
            kenshi_combat::arena::Cue::Reload(me) => {
                if near(&game, me) {
                    s.post_with("Reload", Some(place(&game, me)), &[("WEAPONS", "Crossbow")], Channel::Sfx);
                }
            }
            // a bolt in someone (F033863): "Impact", or off armour "Deflection" with Armor_Worn
            // the material; the victim's voice as for any hit
            kenshi_combat::arena::Cue::Bolt(_, v, material) => {
                if !near(&game, v) {
                    continue;
                }
                let at = Some(place(&game, v));
                match ["Cloth", "Leather", "Chain", "Plate"].get(material as usize).filter(|_| material >= 0) {
                    Some(m) => s.post_with("Deflection", at, &[("Armor_Worn", m)], Channel::Sfx),
                    None => s.post_with("Impact", at, &[], Channel::Sfx),
                }
                match race_sound(&game, v) {
                    (Some(voice), _) => s.post_with("VO_Get_Hit", at, &[("VO_Races", voice)], Channel::Vo),
                    (_, Some(c)) => s.post_with("VO_Creature_Alert", at, &[("Creature_VO", c)], Channel::Vo),
                    _ => {}
                }
            }
            // a turret's head turning (F033784)
            kenshi_combat::arena::Cue::TurretMove(at, start) => {
                let at = Vec3::from(at) - game.zone.origin;
                if at.distance(game.focus) < 1500.0 {
                    s.post_with(if start { "Turret_Mvt_Start" } else { "Turret_Mvt_Stop" }, Some(at), &[], Channel::Sfx);
                }
            }
            // a bolt into the ground (F033856): "Impact"; Impacts the terrain's ground type there
            // (hit type 2: F051636, the GroundType's name, F051635 as footsteps take it), else
            // "Stone"
            kenshi_combat::arena::Cue::BoltGround(world, terrain) => {
                let at = Vec3::from(world) - game.zone.origin;
                if at.distance(game.focus) < 1500.0 {
                    let impacts = if terrain {
                        let zone = kenshi_world::zone_of(world[0], world[2]);
                        let layer = if zone == game.home || game.zones.contains_key(&zone) { overlays.layer(&game.root, world[0], world[2]) } else { None };
                        let kind = terrain_surface(&game.sim.data, look.biome_at(world[0], world[2]), layer);
                        usize::try_from(kind).ok().and_then(|k| SURFACES.get(k)).copied().unwrap_or(SURFACES[0])
                    } else {
                        "Stone"
                    };
                    if std::env::var("KENSHI_RANGED_DEBUG").is_ok() {
                        eprintln!("bolt impact at {world:?}: Impacts {impacts}");
                    }
                    s.post_with("Impact", Some(at), &[("Impacts", impacts)], Channel::Sfx);
                }
            }
        }
    }
    let n = game.sim.folk.len();
    // a game loaded in the program: those down already make no sound
    if game.is_added() {
        *down = game.sim.folk.iter().map(|p| p.down || p.dead).collect();
    }
    down.resize(n, false);
    for id in 0..n {
        let p = &game.sim.folk[id];
        let now = p.down || p.dead;
        if now && !down[id] && near(&game, id) {
            let at = Some(place(&game, id));
            match race_sound(&game, id) {
                (Some(voice), _) => s.post_with("VO_Drop", at, &[("VO_Races", voice)], Channel::Vo),
                (_, Some(c)) if p.dead => s.post_with("VO_Creature_Die", at, &[("Creature_VO", c)], Channel::Vo),
                _ => {}
            }
        }
        down[id] = now;
    }
}

/// GroundType (fcs_enums: sand, grass, concrete, wood, metal, water, mud, snow, dirt): the
/// Surface_Material values F051548 gives, shod and barefoot (its two tables; past them, 9 as
/// some biomes have, a null name: the switch is left as it was).
const SURFACES: [&str; 9] = ["Sand", "Grass", "Concrete", "Wood", "Metal", "Water", "Mud", "Snow", "Dirt"];
const SURFACES_BAREFOOT: [&str; 9] =
    ["BFoot_Sand", "BFoot_Grass", "Concrete", "BFoot_Wood", "BFoot_Metal", "Water", "Mud", "Snow", "BFoot_Dirt"];
/// F040611 works the terrain's surface out only this near the camera's target (squared).
const SURFACE_NEAR: f32 = 120_000.0;
/// Standing lower than this is in water (F040611).
const SURFACE_WATER: f32 = 100.0;

/// @fn F051635
///
/// The ground type of the terrain under a point: its BIOMES' "ground type", "slope type",
/// "grass type", "dirt type" or "road type" (F051626's five, by the terrain layer there,
/// F051634); off the map (no layer) concrete.
pub fn terrain_surface(data: &kenshi_data::GameDataContainer, biome: Option<&str>, layer: Option<usize>) -> i32 {
    const KEYS: [&str; 5] = ["ground type", "slope type", "grass type", "dirt type", "road type"];
    let Some(layer) = layer else { return 2 };
    let b = biome.and_then(|b| data.get(b));
    KEYS.get(layer).and_then(|k| b.and_then(|b| b.ints.get(*k).copied())).unwrap_or(0)
}

/// A footstep's switches (the animations' "Footsteps" events, `kenshi.rs` footsteps): the
/// Surface_Material and Armor_Worn of person `id` at `at` (scene).
///
/// Surface (F040611, kept per character as F039207 does): standing below 100 water; on the
/// terrain, within ~346 of the camera's target, `terrain` (`terrain_surface`), farther the
/// value it had; inside a building its "interior material" (Building +0x21c), on one's floor
/// outside its "exterior material" (+0x220). Barefoot (no boots, not a creature; (assumption)
/// the original asks the character's sound object) takes the BFoot_ names where there are
/// some.
/// (stand-in) The building of a floor outside is the nearest placed one (the original takes
/// the physics object under the feet).
///
/// Armour: the heaviest worn (cloth, leather, chain, plate), a creature its own body.
pub fn footstep_switches(s: &mut Sound, game: &Game, id: usize, at: Vec3, terrain: i32) -> (&'static str, &'static str) {
    let p = &game.sim.folk[id];
    let (_, creature) = race_sound(game, p.id);
    let ground = game.ground(at.x, at.z);
    let floor = at.y > ground + 3.0;
    let boots = p.inventory.equipped().any(|i| i.kind == Some(kenshi_data::ItemType::Armour) && i.slot == 9);
    let barefoot = !(boots || creature.is_some());
    let stands = p.mover.position_units()[1];
    let near = (at - game.focus).length_squared() < SURFACE_NEAR;
    let index = if stands < SURFACE_WATER {
        Some(5)
    } else if let Some(b) = p.inside {
        let rec = game.sim.placed.get(b).and_then(|pl| game.sim.data.get(&pl.building));
        Some(rec.and_then(|r| r.ints.get("interior material").copied()).unwrap_or(0))
    } else if floor {
        // (stand-in for the physics object under the feet) the nearest building's
        let me = p.mover.position_units();
        let nearest = game.sim.placed.iter().min_by(|a, b| {
            let d = |q: &[f32; 3]| (q[0] - me[0]).powi(2) + (q[2] - me[2]).powi(2);
            d(&a.position).total_cmp(&d(&b.position))
        });
        let rec = nearest.and_then(|pl| game.sim.data.get(&pl.building));
        Some(rec.and_then(|r| r.ints.get("exterior material").copied()).unwrap_or(0))
    } else if near || !s.surfaces.contains_key(&id) {
        Some(terrain)
    } else {
        None
    };
    let table = if barefoot { &SURFACES_BAREFOOT } else { &SURFACES };
    if let Some(name) = index.and_then(|i| usize::try_from(i).ok()).and_then(|i| table.get(i)) {
        s.surfaces.insert(id, name);
    }
    let surface = s.surfaces.get(&id).copied().unwrap_or(table[0]);
    let armour = match creature {
        Some(c) => c,
        None => {
            let heaviest = p
                .inventory
                .equipped()
                .filter(|i| i.kind == Some(kenshi_data::ItemType::Armour))
                .filter_map(|i| game.sim.data.get(&i.record).and_then(|r| r.ints.get("material type").copied()))
                .max()
                .unwrap_or(0);
            ["Cloth", "Leather", "Chain", "Plate"][heaviest.clamp(0, 3) as usize]
        }
    };
    (surface, armour)
}

/// The interface: a button "General_Click"; a right click with people selected "Right_Click";
/// the inventory, the map and the stats window opening and closing; the game paused, resumed
/// and sped up.
///
/// The character editor (CharacterEditWindow): a tab button "Tab" (F039461, no click sound),
/// its other buttons "General_Click" (F039443, F039460); CONFIRM no click, but
/// "Create_Character" as the editor closes on it (F039444).
#[allow(clippy::too_many_arguments)]
pub fn interface(
    mut s: ResMut<Sound>,
    game: Option<Res<Game>>,
    mut clicks: MessageReader<kenshi_gui::GuiClick>,
    buttons: Res<ButtonInput<MouseButton>>,
    windows: (Option<Res<super::inventory_ui::InventoryWindow>>, Option<Res<super::stats_ui::StatsWindow>>, Option<Res<super::research_ui::ResearchWindow>>),
    mut was: Local<(bool, bool, bool, bool, f32)>,
    (editor, mut editing): (Option<Res<super::editor::Editor>>, Local<bool>),
) {
    let mut click = None;
    for c in clicks.read() {
        let e = match c.name.as_str() {
            "BodyTabButton" | "FaceTabButton" | "HairTabButton" if editor.is_some() => Some("Tab"),
            "ConfirmButton" if editor.is_some() => None,
            // the orders panel's own (hud_ui, prospect_ui: F042962 .. F042970, F045578)
            n if n.starts_with("Orders") && n.ends_with("Button") => None,
            _ => Some("General_Click"),
        };
        // (one a frame, as before)
        click = click.or(e);
    }
    if let Some(e) = click {
        s.post(e, Channel::Ui);
    }
    if *editing && editor.is_none() && game.is_some() {
        s.post("Create_Character", Channel::Ui);
    }
    *editing = editor.is_some();
    // (the menu: no game yet)
    let (Some(game), (Some(inv), Some(stats), Some(overview))) = (game, windows) else { return };
    if buttons.just_pressed(MouseButton::Right) && !game.selected.is_empty() {
        s.post("Right_Click", Channel::Ui);
    }
    let (i, st, m) = (inv.is_open(), stats.is_open(), overview.tab() == Some(2));
    if i != was.0 {
        s.post(if i { "Inventory_Open" } else { "Inventory_Close" }, Channel::Ui);
    }
    if st != was.1 {
        s.post(if st { "Stats_Open" } else { "Stats_Close" }, Channel::Ui);
    }
    if m != was.2 {
        s.post(if m { "Map_Open" } else { "Map_Close" }, Channel::Ui);
    }
    if game.paused != was.3 {
        s.post(if game.paused { "Pause_Game" } else { "Resume_Game" }, Channel::Ui);
    }
    if game.speed != was.4 && !game.paused {
        let e = if game.speed >= 4.0 { "Game_Speed_x4" } else if game.speed >= 2.0 { "Game_Speed_x2" } else { "Game_Speed_Normal" };
        s.post(e, Channel::Ui);
    }
    *was = (i, st, m, game.paused, game.speed);
}

/// @fn F051184
///
/// The weather's sound (its update): the rain (the weather's rain intensity x strength) begun
/// "Weather_Rain_Start" as it goes above 0, ended "Weather_Rain_End" as it falls to 0, the
/// "Rain_Intensity" game parameter set to it (no RTPC in the banks uses it); the wind (wind
/// intensity x wind speed x 0.01) the "Intensity" game parameter, "Weather_Wind_Start" as it
/// goes above 0, "Weather_Wind_Stop" as it falls to 0. A game loaded in the program starts
/// afresh (its sounds went with the last one's).
pub fn weather(mut s: ResMut<Sound>, weather: Option<Res<super::WeatherState>>, game: Res<Game>, mut was: Local<(f32, f32)>, _ready: Res<WorldReady>) {
    if game.is_added() {
        *was = (0.0, 0.0);
    }
    let Some(w) = weather else { return };
    let rain = w.outputs.rain;
    if rain > 0.0 {
        if was.0 == 0.0 {
            s.post("Weather_Rain_Start", Channel::Ambient);
        }
        if rain != was.0 {
            s.set_rtpc("Rain_Intensity", rain);
        }
    } else if was.0 > 0.0 {
        s.post("Weather_Rain_End", Channel::Ambient);
    }
    was.0 = rain;
    let wind = w.outputs.wind_intensity;
    if wind != was.1 {
        s.set_rtpc("Intensity", wind);
        if was.1 > 0.0 {
            if wind <= 0.0 {
                s.post("Weather_Wind_Stop", Channel::Ambient);
            }
        } else {
            s.post("Weather_Wind_Start", Channel::Ambient);
        }
        was.1 = wind;
    }
}

/// @fn F041483
///
/// The camera's game parameters each frame: "Camera_Zoom" its height over the ground there /
/// 2000 x 100 (unless the ground is -99, none); "Time_in_Game" a clock of the frames' time,
/// its minutes modulo 10 (t / 60 - floor(t / 600) x 10).
/// (assumption) The clock's frame time (0x142133790) is the real one.
pub fn game_params(mut s: ResMut<Sound>, game: Res<Game>, cams: Query<&GlobalTransform, MainCam>, time: Res<Time<Real>>, mut clock: Local<f32>, _ready: Res<WorldReady>) {
    if let Some(c) = cams.iter().next() {
        let at = c.translation();
        let ground = game.ground(at.x, at.z);
        if ground != -99.0 {
            s.set_rtpc("Camera_Zoom", (at.y - ground) / 2000.0 * 100.0);
        }
    }
    *clock += time.delta_secs();
    let t = *clock;
    s.set_rtpc("Time_in_Game", t / 60.0 - (t / 600.0).floor() * 10.0);
}

/// Items picked up and put down by the hand ("Item_Lift", "Item_Drop"; Inventory_Items: an
/// ITEM's "inventory sound" (enum InventorySound), a weapon's "material" (Metal, Wood), armour
/// by its material).
/// (assumption) Armour without an "inventory sound" sounds as its material: cloth "Fabric",
/// leather "Leather", chain "Steel_Bar", plate "Armor_Plating"; anything else "Tools".
pub fn items(mut s: ResMut<Sound>, mut inv: ResMut<super::inventory_ui::InventoryWindow>, game: Res<Game>) {
    for (lift, record) in std::mem::take(&mut inv.cues) {
        let Some(r) = game.sim.data.get(&record) else { continue };
        s.post_with(if lift { "Item_Lift" } else { "Item_Drop" }, None, &[("Inventory_Items", item_sound(r))], Channel::Ui);
    }
}

/// An item's Inventory_Items switch: an ITEM's "inventory sound" (enum InventorySound), a
/// weapon's "material" (Metal, Wood), armour by its material (see `items`).
fn item_sound(r: &kenshi_data::GameData) -> &'static str {
    const INVENTORY: [&str; 20] = [
        "Backpack", "Building_Material", "Fabric", "Flour", "Food", "Kits", "Leather", "Luxury", "Narcotics", "Ore", "Potato",
        "Robotic_Component", "Rum", "Steel_Bar", "Tools", "Water", "Wheat", "Armor_Plating", "BLUEPRINTS", "Meat",
    ];
    let int = |k: &str| r.ints.get(k).copied();
    match r.item_type() {
        Some(kenshi_data::ItemType::Weapon) => if int("material") == Some(1) { "Weapon_Wood" } else { "Weapon_Metal" },
        _ => match int("inventory sound") {
            Some(k) => INVENTORY.get(k as usize).copied().unwrap_or("Tools"),
            None => match int("material type") {
                Some(0) => "Fabric",
                Some(1) => "Leather",
                Some(2) => "Steel_Bar",
                Some(3) => "Armor_Plating",
                _ => "Tools",
            },
        },
    }
}

/// A loose item picked up by Task_Pickup (F031289 -> F039184 / F039186): the picker's
/// "Character_Pick_Up_Ground" with the item's Inventory_Items.
pub fn ground_pickups(mut s: ResMut<Sound>, mut game: ResMut<Game>, _ready: Res<WorldReady>) {
    if game.sim.ground_pickups.is_empty() {
        return;
    }
    for (who, record) in std::mem::take(&mut game.sim.ground_pickups) {
        let (Some(p), Some(r)) = (game.sim.folk.get(who), game.sim.data.get(&record)) else { continue };
        let at = Some(Vec3::from(p.mover.position_units()) - game.zone.origin);
        s.post_with("Character_Pick_Up_Ground", at, &[("Inventory_Items", item_sound(r))], Channel::Sfx);
    }
}

/// Inside a building (a selected character in it, the building opened): "Enter_Building" with
/// Indoors its "interior ambience" (enum InteriorSound: none, Metal, Stone, Wicker, Wood), or
/// "Enter_Building_Big" for a "cavernous" one, "Leave_Building" on going out (F041483). A
/// building of interior ambience none plays none.
/// Entering, the "Building_Integrity" game parameter is set to its "interior integrity".
/// (stand-in) The building is the one opened, where F041483 asks the physics under the camera's
/// target.
pub fn indoors(mut s: ResMut<Sound>, open: Res<super::OpenBuildings>, views: Query<&kenshi_render::zone::BuildingView>, game: Res<Game>, mut inside: Local<Option<(String, bool, u32)>>) {
    let now = open.open.iter().next().and_then(|key| views.iter().find(|v| (v.zone, v.building) == *key)).and_then(|v| {
        let rec = game.sim.data.get(&v.record)?;
        let kind = rec.ints.get("interior ambience").copied()?;
        let big = rec.bools.get("cavernous").copied().unwrap_or(false);
        let integrity = rec.floats.get("interior integrity").copied().unwrap_or(0.0);
        ["", "Metal", "Stone", "Wicker", "Wood"].get(kind as usize).filter(|k| !k.is_empty()).map(|k| (k.to_string(), big, integrity.to_bits()))
    });
    if now != *inside {
        if inside.is_some() {
            s.post("Leave_Building", Channel::Ambient);
        }
        if let Some((k, big, integrity)) = &now {
            s.set_rtpc("Building_Integrity", f32::from_bits(*integrity));
            s.post_with(if *big { "Enter_Building_Big" } else { "Enter_Building" }, None, &[("Indoors", k)], Channel::Ambient);
        }
        *inside = now;
    }
}

/// An emitter's state (F028321's): playing (+0x14), the intensity last set (+0x24) and the RTPC
/// on its game object, its place and cutoff squared.
pub struct EmitterSlot {
    playing: bool,
    last: f32,
    rtpc: Option<f32>,
    at: Vec3,
    cutoff2: f32,
}

/// The buildings' emitters (BUILDING "sounds" -> AMBIENT_SOUND: its "emitter" played by
/// "Start_Emitter" with Emitters at the building, kenshi_game::sound_emitters): each frame, for
/// each emitter made (F037835, `Sim::sounding`), its building's update: F028316 (far, past its
/// cutoff from the camera's focus: stopped; near and not playing: started when it runs or
/// needs no power), then F028315 with its efficiency and running (`Sim::emitter`: started or
/// stopped by running when it needs power, its "Intensity" RTPC set when changed, both only
/// near). An emitter gone (its building or zone) is stopped.
#[allow(clippy::type_complexity)]
pub fn emitters(
    mut s: ResMut<Sound>,
    game: Res<Game>,
    mut slots: Local<HashMap<kenshi_game::sound_emitters::EmitterOf, EmitterSlot>>,
    mut made: Local<(usize, usize, Vec<kenshi_game::sound_emitters::EmitterOf>)>,
    _ready: Res<WorldReady>,
) {
    use kenshi_game::sound_emitters::EmitterOf;
    let tag = |of: EmitterOf| match of {
        EmitterOf::Town(f) => 0x1000_0000_0000 + f as u64,
        EmitterOf::Base(b) => 0x1800_0000_0000 + b as u64,
    };
    // a game loaded in the program: its emitters made afresh
    if game.is_added() {
        slots.clear();
        *made = (usize::MAX, usize::MAX, Vec::new());
    }
    let done = game.sim.buildings.iter().filter(|b| b.done).count();
    if made.0 != game.sim.furn.len() || made.1 != done {
        *made = (game.sim.furn.len(), done, game.sim.sounding());
    }
    let focus = game.focus + game.zone.origin;
    let origin = game.zone.origin;
    // (testing) KENSHI_SOUND_DEBUG: each emitter started, stopped or its intensity set
    let debug = std::env::var("KENSHI_SOUND_DEBUG").is_ok();
    let mut alive = std::collections::HashSet::new();
    for &of in &made.2 {
        let t = tag(of);
        // F028321: made with its intensity, not playing; its place and cutoff kept
        if !slots.contains_key(&of) {
            let Some(e) = game.sim.emitter(of) else { continue };
            slots.insert(of, EmitterSlot { playing: false, last: e.first_intensity, rtpc: (e.first_intensity != 0.0).then_some(e.first_intensity), at: Vec3::from(e.at), cutoff2: e.cutoff2 });
        }
        alive.insert(of);
        let slot = slots.get_mut(&of).expect("made above");
        let far = slot.at.distance_squared(focus) > slot.cutoff2;
        if far {
            // F028316: far, stopped (F028315 does nothing far but keep its running, read
            // here as the emitter is near again)
            if slot.playing {
                if debug {
                    eprintln!("emitter {of:?} stop (far) t {:.1}", game.sim.t);
                }
                s.stop_tag(t);
                slot.playing = false;
            }
            continue;
        }
        let Some(e) = game.sim.emitter(of) else { continue };
        let start = |s: &mut Sound, slot: &mut EmitterSlot| {
            if let Some(v) = slot.rtpc {
                s.set_rtpc_tagged(t, "Intensity", v);
            }
            if debug {
                eprintln!("emitter {of:?} start {} intensity {:?} running {} needs power {} t {:.1}", e.emitter, slot.rtpc, e.running, e.needs_power, game.sim.t);
            }
            s.post_tagged("Start_Emitter", Some(slot.at - origin), &[("Emitters", &e.emitter)], Channel::Ambient, t);
            slot.playing = true;
        };
        // F028316
        if !slot.playing && (e.running || !e.needs_power) {
            start(&mut s, slot);
        }
        // F028315
        if e.needs_power {
            if e.running && !slot.playing {
                start(&mut s, slot);
            } else if !e.running && slot.playing {
                if debug {
                    eprintln!("emitter {of:?} stop (not running) t {:.1}", game.sim.t);
                }
                s.stop_tag(t);
                slot.playing = false;
            }
        }
        if e.intensity != slot.last {
            slot.last = e.intensity;
            slot.rtpc = Some(e.intensity);
            if debug {
                eprintln!("emitter {of:?} {} intensity {:.1} t {:.1}", e.emitter, e.intensity, game.sim.t);
            }
            s.set_rtpc_tagged(t, "Intensity", e.intensity);
        }
    }
    let gone: Vec<EmitterOf> = slots.keys().copied().filter(|of| !alive.contains(of)).collect();
    for of in gone {
        if slots.remove(&of).is_some_and(|slot| slot.playing) {
            s.stop_tag(tag(of));
        }
    }
}

/// The squad at work and carrying: first aid "Character_Medic_Start" / "_Stop", building
/// "Character_Build_Loop_Start" / "_Stop" (as their work begins and ends, staying put), lifting
/// someone "Character_Pick_Up_Person", putting them down "Character_Drop_Person"; a site begun
/// "Building_Place" (Outdoors), a building finished the notification "Building_Complete".
/// (assumption) Kenshi starts these from its tasks (not decompiled): here from the state.
pub fn work(mut s: ResMut<Sound>, game: Res<Game>, mut was: Local<HashMap<usize, (bool, bool, bool)>>, mut sites: Local<(usize, usize)>, _ready: Res<WorldReady>) {
    if game.is_added() {
        was.clear();
        *sites = (0, 0);
    }
    for p in game.sim.folk.iter().filter(|p| p.player) {
        let at = Some(Vec3::from(p.mover.position_units()) - game.zone.origin);
        let still = p.speed < 2.0 && !p.down;
        let now = (p.first_aid.is_some() && still, p.build.is_some() && still, p.carrying.is_some());
        let before = was.get(&p.id).copied().unwrap_or((false, false, false));
        if now.0 != before.0 {
            s.post_with(if now.0 { "Character_Medic_Start" } else { "Character_Medic_Stop" }, at, &[], Channel::Sfx);
        }
        if now.1 != before.1 {
            s.post_with(if now.1 { "Character_Build_Loop_Start" } else { "Character_Build_Loop_Stop" }, at, &[], Channel::Sfx);
        }
        if now.2 != before.2 {
            s.post_with(if now.2 { "Character_Pick_Up_Person" } else { "Character_Drop_Person" }, at, &[], Channel::Sfx);
        }
        was.insert(p.id, now);
    }
    let count = game.sim.buildings.len();
    let done = game.sim.buildings.iter().filter(|b| b.done).count();
    if count > sites.0 && sites.0 > 0 {
        s.post_with("Building_Place", None, &[("Building_Place", "Outdoors")], Channel::Ui);
    }
    if done > sites.1 && sites.0 > 0 {
        s.post_with("Notifications", None, &[("Notifications", "Building_Complete")], Channel::Ui);
    }
    *sites = (count.max(1), done);
}

/// A building of the player's dismantled ("Thing_Complete", F029409).
pub fn dismantled(mut s: ResMut<Sound>, game: Res<Game>, mut was: Local<u32>, _ready: Res<WorldReady>) {
    if game.sim.dismantled > *was {
        s.post_with("Thing_Complete", None, &[], Channel::Ui);
    }
    *was = game.sim.dismantled;
}

/// A research finished ("Thing_Complete" with its "Research complete: {1}" line, F046264): the
/// queue's first one joined the done list.
pub fn research(mut s: ResMut<Sound>, game: Res<Game>, mut was: Local<(usize, Option<String>)>, _ready: Res<WorldReady>) {
    let done = game.sim.research_done.len();
    if done == was.0 + 1 && was.1.is_some() && game.sim.research_done.last() == was.1.as_ref() {
        s.post_with("Thing_Complete", None, &[], Channel::Ui);
    }
    *was = (done, game.sim.research_queue.first().cloned());
}

/// Doors as they move (F029271, F029334, F029337): "Door_Open" as one starts opening,
/// "Door_Close" as it starts closing, "Door_Shut" as it comes to a stop either way; "Break" as
/// one is bashed in (F029386).
pub fn doors(mut s: ResMut<Sound>, game: Res<Game>, mut was: Local<Vec<(i32, bool)>>, _ready: Res<WorldReady>) {
    use kenshi_game::sim::{DOOR_CLOSED, DOOR_CLOSING, DOOR_OPEN, DOOR_OPENING};
    let doors = &game.sim.door_states;
    if was.len() != doors.len() || game.is_added() {
        *was = doors.iter().map(|d| (d.phase, d.broken)).collect();
        return;
    }
    for (d, (before, broken)) in doors.iter().zip(was.iter_mut()) {
        if d.broken && !*broken {
            s.post_with("Break", Some(Vec3::from(d.door.position) - game.zone.origin), &[], Channel::Sfx);
        }
        *broken = d.broken;
        if d.phase == *before {
            continue;
        }
        let event = match (*before, d.phase) {
            (_, DOOR_OPENING) => Some("Door_Open"),
            (_, DOOR_CLOSING) => Some("Door_Close"),
            (DOOR_OPENING, DOOR_OPEN) | (DOOR_CLOSING, DOOR_CLOSED) => Some("Door_Shut"),
            _ => None,
        };
        *before = d.phase;
        if let Some(e) = event {
            let at = Some(Vec3::from(d.door.position) - game.zone.origin);
            s.post_with(e, at, &[], Channel::Sfx);
        }
    }
}

/// @fn F039241
///
/// CharacterAnimal's update (vtable slot 29): each animal, once its timer is past (the real-time
/// clock at 0x1421349b0, F028343: microseconds since it started, running while paused too),
/// unless it is down, calls out "VO_Creature_Passive" (its Creature_VO) when not fighting
/// (F02f220) and within 1000 of the camera's target (F039186: squared 1e6), and its next call
/// comes 20 to 60 s later (20 + the unit random x 40).
/// (assumption) The timer starts at 0: its first call comes at once.
pub fn creatures(mut s: ResMut<Sound>, game: Res<Game>, time: Res<Time>, mut next: Local<HashMap<usize, f32>>, _ready: Res<WorldReady>) {
    if game.is_added() {
        next.clear();
    }
    let now = time.elapsed_secs();
    for p in &game.sim.folk {
        if p.dead || p.down {
            continue;
        }
        let (_, Some(c)) = race_sound(&game, p.id) else { continue };
        if now <= next.get(&p.id).copied().unwrap_or(0.0) {
            continue;
        }
        if !game.sim.arena.f.get(p.id).is_some_and(|f| f.active) {
            let at = place(&game, p.id);
            if at.distance_squared(game.focus) < 1.0e6 {
                s.post_with("VO_Creature_Passive", Some(at), &[("Creature_VO", c)], Channel::Vo);
            }
        }
        let u = s.rand();
        next.insert(p.id, now + u * 40.0 + 20.0);
    }
}

/// @fn F029299
///
/// @fn F037659
///
/// A door's lock turned (the building panel's "Security:" button): "Building_Lock_Unlock" with
/// its "Build_Lock" switch set first by the lock wanted before the turn, "Lock_Building" while
/// it was wanted, else "Unlock_Building".
pub fn door_locks(mut s: ResMut<Sound>, game: Res<Game>, mut was: Local<Vec<bool>>, _ready: Res<WorldReady>) {
    let now: Vec<bool> = game.sim.door_states.iter().map(|d| d.wants_lock).collect();
    if was.len() == now.len() {
        for (before, after) in was.iter().zip(&now) {
            if before != after {
                s.post_with("Building_Lock_Unlock", None, &[("Build_Lock", if *before { "Lock_Building" } else { "Unlock_Building" })], Channel::Ui);
            }
        }
    }
    *was = now;
}

/// A machine's power switched on or off (the building panel's "Power" tick): "UI_Generator"
/// with its "Generator" switch "On" or "Off".
pub fn machines(mut s: ResMut<Sound>, game: Res<Game>, mut was: Local<Vec<(String, [f32; 3], bool)>>, _ready: Res<WorldReady>) {
    let now: Vec<(String, [f32; 3], bool)> = game.sim.buildings.iter().map(|b| (b.record.clone(), b.at, b.switched_on)).collect();
    for (r, at, on) in &now {
        if let Some((_, _, before)) = was.iter().find(|(r2, a2, _)| r2 == r && a2 == at)
            && before != on
        {
            s.post_with("UI_Generator", None, &[("Generator", if *on { "On" } else { "Off" })], Channel::Ui);
        }
    }
    *was = now;
}

/// (testing) KENSHI_AUDIO_LOG: once a second of real time, the phase (menu, editor: the
/// character editor over a new game, game), the events posted and sounds started that second,
/// the sounds playing (looped ones among them), the sequences, delayed sounds and music plays
/// running, and each event posted with its count.
/// (testing) KENSHI_AUDIO_POST="Pause_Game@20,Resume_Game@30": those events posted (2D, UI)
/// ("day" / "night": the region's day test forced from then)
/// at those seconds of real time in the game.
pub fn audio_log(mut s: ResMut<Sound>, time: Res<Time<Real>>, phase: (Option<Res<super::editor::Editor>>, Option<Res<super::editor::Pending>>, Option<Res<WorldReady>>), mut script: Local<Option<Vec<(String, f32)>>>) {
    let now = time.elapsed_secs();
    let s = &mut *s;
    let script = script.get_or_insert_with(|| {
        std::env::var("KENSHI_AUDIO_POST").ok().map_or(Vec::new(), |v| v.split(',').filter_map(|x| x.split_once('@')).filter_map(|(e, t)| Some((e.to_string(), t.parse().ok()?))).collect())
    });
    if phase.2.is_some() {
        script.retain(|(e, t)| {
            if now < *t {
                return true;
            }
            eprintln!("audio: script t={now:.2} posts {e}");
            match e.as_str() {
                "day" => s.force_day = Some(true),
                "night" => s.force_day = Some(false),
                _ => s.post(e, Channel::Ui),
            }
            false
        });
    }
    let Some(l) = s.log.as_mut() else { return };
    if now < l.since + 1.0 {
        return;
    }
    l.since = now;
    let phase = match phase {
        (Some(_), _, _) | (_, Some(_), _) => "editor",
        (_, _, Some(_)) => "game",
        _ => "menu",
    };
    // the buses' gains (dB) and the voices on each, when they change
    let mut ids: Vec<u32> = s.lib.buses.keys().copied().collect();
    ids.sort();
    let buses: Vec<String> = ids
        .iter()
        .map(|&b| {
            let g = s.bus_mix(Some(b)).0;
            format!("{b}:{:.1}dB", 20.0 * g.max(1e-6).log10())
        })
        .collect();
    let buses = buses.join(" ");
    // the reverbs: each auxiliary bus's bypass bits, whether it passes its sends on (all
    // bypassed), its gain, its RTPC values; the voices sending
    let reverb = match s.aux.clone() {
        Some(aux) => {
            let mut parts: Vec<String> = aux
                .buses
                .iter()
                .enumerate()
                .map(|(k, b)| {
                    let bits = s.fx_bypass.get(&b.id).copied().unwrap_or_else(|| s.lib.buses.get(&b.id).map_or(0, |x| x.fx_bypass));
                    let vals: Vec<String> = s.aux_rtpcs[k].iter().map(|r| format!("{:#x}={:.1}", r.prop, r.value(s.rtpc.get(&r.param).or_else(|| s.lib.params.get(&r.param)).copied().unwrap_or(0.0)))).collect();
                    format!("{}:bits={bits:#x}{} {:.1}dB [{}]", b.id, if s.aux_bypassed(k) { ":pass" } else { ":on" }, 20.0 * s.bus_mix(Some(b.id)).0.max(1e-6).log10(), vals.join(" "))
                })
                .collect();
            parts.push(format!("sending={}", s.voices.iter().filter(|v| v.send_ctl.is_some()).count()));
            // what a sending voice puts out through them (per unit of its gain): passed on dry
            // through the bypassed buses, sent into the active ones' effects
            if let Some(v) = s.voices.iter().find(|v| v.send_ctl.is_some()) {
                let (pass, send, _) = s.sends_now(&v.sends, v.bus, 1.0, None);
                let db = |g: f32| if g > 0.0 { format!("{:.1}dB", 20.0 * g.log10()) } else { "off".to_string() };
                parts.push(format!("out(pass={} fx=[{}])", db(pass), send.iter().map(|&g| db(g)).collect::<Vec<_>>().join(" ")));
            }
            parts.join(" ")
        }
        None => "none".to_string(),
    };
    // the mix buses playing: their voices, peaks into and out of their effects, volume after
    if let Some(aux) = s.aux.as_ref() {
        for (k, m) in aux.mix.iter().enumerate() {
            let (pin, pout) = m.take_peaks();
            if pin > 0.0 {
                let n = s.voices.iter().filter(|v| v.send_ctl.as_ref().is_some_and(|c| c.mix_bus() == Some(k))).count();
                let db = |g: f32| 20.0 * g.max(1e-6).log10();
                eprintln!("audio: mixbus t={now:.0} {} voices={n} peak in {:.1} dB out {:.1} dB off={:#x} volume {:.1} dB", m.id, db(pin), db(pout), s.fx_off(&s.mix_fx[k]), db(s.mix_post(k)));
            }
        }
    }
    let Some(l) = s.log.as_mut() else { return };
    if buses != l.buses {
        eprintln!("audio: buses {buses}");
        l.buses = buses;
    }
    if reverb != l.reverb {
        eprintln!("audio: reverb t={now:.0} {reverb}");
        l.reverb = reverb;
    }
    let posts: u32 = l.posts.values().sum();
    let top: Vec<String> = std::mem::take(&mut l.posts).into_iter().map(|(n, c)| format!("{n} x{c}")).collect();
    let started = std::mem::take(&mut l.started);
    let looped = s.voices.iter().filter(|v| v.looped).count();
    // the voices filtered now, and their strongest low-pass
    let filtered = s.voices.iter().filter(|v| {
        let (l, h) = v.ctl.get();
        l > 0.0 || h > 0.0
    });
    let (nfilt, maxlpf) = filtered.fold((0, 0.0f32), |(n, m), v| (n + 1, m.max(v.ctl.get().0)));
    // the sounds at a place, and those of them the attenuation leaves audible (over -40 dB)
    let placed = s.voices.iter().filter(|v| v.at.is_some()).count();
    let heard = s.voices.iter().filter(|v| v.at.is_some() && attenuation_gain(s, v.node, v.at) > 0.01).count();
    eprintln!(
        "audio: {phase} t={now:.0} posts={posts} started={started} live={} looped={looped} filtered={nfilt} maxlpf={maxlpf:.0} placed={placed} heard={heard} seqs={} delayed={} music={} zoom={:.0} wind={:.0} ambgain={:.2} | {}",
        s.voices.len(),
        s.seqs.len(),
        s.delayed.len(),
        s.music_plays.len(),
        s.rtpc.get(&name_id("Camera_Zoom")).copied().unwrap_or(-1.0),
        s.rtpc.get(&name_id("Intensity")).copied().unwrap_or(-1.0),
        // the RTPC gain on the region's bird calls / beds now (the loudest ambient voice's)
        s.voices.iter().filter(|v| v.channel == Channel::Ambient).map(|v| s.rtpc_mix(v.node, v.tag).0).fold(0.0, f32::max),
        top.join(", ")
    );
    // the music voices' transition fades now (segment instance: gain), in the music's time
    let mt = s.now;
    let mv: Vec<String> = s
        .music_plays
        .iter()
        .filter(|m| !m.voices.is_empty())
        .map(|m| format!("{}:[{}]", m.root, m.voices.iter().map(|v| format!("{}:{:.2}", v.inst, m.env(v.inst, mt).0)).collect::<Vec<_>>().join(" ")))
        .collect();
    if !mv.is_empty() {
        eprintln!("audio: music t={mt:.1} {}", mv.join(" "));
    }
}
