//! Kenshi's character editor (Kenshi_CharacterEditor.layout) after a new game loads: each of the
//! squad's characters gets a name, a race and subrace, a gender and a look (the race's editor
//! limits file: its Face and Body ranges; hair and beard from the race's hairs), shown live on the
//! character; Confirm starts the game.
//!
//! (stand-in) races are grouped by their body mesh's folder (human: Greenlander, Scorchlander;
//! stick_person: the Hive; robot: Skeleton; bone: Shek), Kenshi's own grouping not being found.
//! The Body sliders size the bones (`body_shapes`, F037414), the Face sliders move the head's
//! poses (`appearance`, F021065); RANDOMISE rolls the tab's sliders as Kenshi does (F021064).
//! EXPORT and IMPORT save and read looks (`SavedLook`).
//!
//! The tabs' rows as F039456 makes them: FACE a list slider "Face" (the race's heads, F021080)
//! first; BODY an "Idle stance" slider (F039450) and the "Skin Tone" ColourRange's slider
//! (F039448) before the Body ranges; HAIR list sliders "Hair" and "Beard" (attach slots 2 and 13,
//! F021080) and the multi-slider "Hair colour" (Colour, Saturation, Brightness 0..100, F039449).
//! RESET is F021090 (hair kept), RANDOMISE F039464 (Face: a head and the face; Body: the body,
//! its skin tone and the idle stance by personality, F021063; Hair: F021091), RANDOMISE ALL
//! F039463; each keeps "Posture".
use super::{Game, WorldReady};
use bevy::prelude::*;
use kenshi_data::ItemType;
use kenshi_gui::{Built, GuiClick, GuiEdit, GuiRes, GuiScroll, SetCaption};
use kenshi_render::character::CharacterSpec;
use std::collections::HashMap;

/// Open the editor once the world is ready.
#[derive(Resource)]
pub struct Pending(pub Vec<String>);

#[derive(Clone, Debug)]
struct RaceChoice {
    name: String,
    /// The subraces: race record names.
    subs: Vec<String>,
}

#[derive(Clone, Debug)]
struct Range {
    name: String,
    min: f32,
    max: f32,
    mid: f32,
}

#[derive(Clone, Debug, Default)]
struct Look {
    name: String,
    race: usize,
    sub: usize,
    female: bool,
    /// The head, hair and beard: indices into the race's lists (`Lists`); no hair or beard
    /// (the appearance's string empty, F021071) shows "-".
    head: usize,
    hair: Option<usize>,
    beard: Option<usize>,
    /// The appearance's floats: the Body and Face sliders, the face's poses, "Hair Colour",
    /// "Hair Saturation", "Hair Brightness" (0..100) and "Posture".
    values: HashMap<String, f32>,
    /// The appearance's colours (its vec3s): "Skin Tone".
    colours: HashMap<String, [f32; 3]>,
    /// The appearance's "idle stance" (an ANIMATION's anim name).
    idle: String,
}

/// F021090's idle stance.
const IDLE_DEFAULT: &str = "idle_stand_normal";

/// A race's appearance lists for a sex (F021080): its heads (the "heads male" / "heads
/// female" with a "texture map"), hairs (its "hairs" of attach slot 2) and beards (slot 13, a
/// man's only), by name, each with its cumulative share (the reference's first value; a hair's
/// clamped to 1..100) for the weighted picks (F021039).
#[derive(Default)]
struct Lists {
    heads: Vec<(String, f32)>,
    hairs: Vec<(String, f32)>,
    beards: Vec<(String, f32)>,
}

/// Shares made cumulative and normalised (F021080).
fn cumulative(v: &mut [(String, f32)]) {
    let total: f32 = v.iter().map(|x| x.1).sum();
    let mut acc = 0.0;
    for x in v.iter_mut() {
        acc += x.1 / total;
        x.1 = acc;
    }
}

/// @fn F021039
///
/// A weighted pick: the first whose cumulative share is at least r (0..1), else the last.
fn pick(v: &[(String, f32)], r: f32) -> Option<usize> {
    if v.is_empty() {
        return None;
    }
    Some(v.iter().position(|x| r <= x.1).unwrap_or(v.len() - 1))
}

/// The editor's Idle stance list (F039439 copies it from the animation registry, F038935, then
/// F039470 keeps those without weapons or crouching): the ANIMATION records not "disabled",
/// "weather type" under 1, "layer" not "overlay", "idle", whose "has weapon L" and "has weapon R"
/// are 0 and not "crouched", their anim names. (assumption) In the data's order.
fn idle_stances(data: &kenshi_data::GameDataContainer) -> Vec<String> {
    let b = |r: &kenshi_data::GameData, k: &str| r.bools.get(k).copied().unwrap_or(false);
    let i = |r: &kenshi_data::GameData, k: &str| r.ints.get(k).copied().unwrap_or(0);
    data.of_type(ItemType::Animation)
        .filter(|r| !b(r, "disabled") && i(r, "weather type") < 1 && r.strings.get("layer").map(String::as_str) != Some("overlay") && b(r, "idle"))
        .filter(|r| i(r, "has weapon L") == 0 && i(r, "has weapon R") == 0 && !b(r, "crouched"))
        .map(|r| r.strings.get("anim name").cloned().filter(|n| !n.is_empty()).unwrap_or_else(|| r.name.clone()))
        .collect()
}

/// A look saved by EXPORT, read back by IMPORT: names, not indices, so it survives other races'
/// lists. (stand-in) Kenshi's own character files are not ported: these are the rewrite's,
/// in %APPDATA%\kenshi-rewrite\characters, one RON file each named after the character.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
struct SavedLook {
    name: String,
    race: String,
    female: bool,
    hair: Option<String>,
    beard: Option<String>,
    values: HashMap<String, f32>,
    #[serde(default)]
    head: Option<String>,
    #[serde(default)]
    colours: HashMap<String, [f32; 3]>,
    #[serde(default)]
    idle: Option<String>,
}

fn looks_dir() -> std::path::PathBuf {
    kenshi_io::cfg::user_dir().join("characters")
}

/// The saved looks, by file name.
fn saved_looks() -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(looks_dir()).map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ron")).collect()).unwrap_or_default();
    v.sort();
    v
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Body,
    Face,
    Hair,
}

#[derive(Resource)]
pub struct Editor {
    ui: Built,
    races: Vec<RaceChoice>,
    chars: Vec<usize>,
    idx: usize,
    looks: Vec<Look>,
    tab: Tab,
    /// The tab's rows: their entities, and each slider's scroll bar and range name.
    rows: Vec<Entity>,
    sliders: Vec<(Entity, String, Option<Entity>)>,
    /// The tab's list sliders (Kenshi_ListSlider: Start / End buttons stepping it, its value and
    /// "k/n" texts, F039440).
    lists: Vec<ListRow>,
    /// The Idle stance slider's list (`idle_stances`).
    stances: Vec<String>,
    /// The look changed: rebuild the body.
    rebuild: bool,
    /// The tab's rows need making again.
    refresh_rows: bool,
    /// CLOTHES: the characters shown in what they wear (else bare, to see the body and face).
    clothes: bool,
    /// The character the camera was last turned to face.
    framed: Option<usize>,
    /// The editor camera's whole-body mode (F039437 / F039436: its +0x60, the BODY tab's; the
    /// FACE and HAIR tabs' the head), as last framed.
    whole: Option<bool>,
    /// The rows' list (moved up as it scrolls), its scroll bar, the rows scrolled past, the
    /// rows' height and how many show at once.
    list: Option<Entity>,
    vbar: Option<Entity>,
    scroll: f32,
    row_h: f32,
    visible: usize,
    max_scroll: f32,
    /// The stage (its root) and where it stands.
    stage: Option<Entity>,
    stage_at: Option<Vec3>,
    /// The camera's haze before the stage's (put back on leaving).
    saved_fog: Option<DistanceFog>,
    /// The background picture's quad (on the camera).
    backdrop: Option<Entity>,
    /// The game camera's distance, tilt and turn before the stage framed the character (put
    /// back on leaving: Kenshi's editor turns a camera of its own, F039441, the game's
    /// CameraClass left as it was).
    saved_cam: Option<(f32, f32, f32)>,
    /// Editing a character already in the world (DA_CHARACTER_EDITOR, the plastic surgeon):
    /// (assumption) its race, subrace and gender kept.
    locked: bool,
    /// IMPORT: the saved look it reads next (each press the next one).
    import_next: usize,
}

const NAMES: [&str; 24] = [
    "Beep", "Hamut", "Ruka", "Kral", "Daro", "Seto", "Ishi", "Mara", "Tinfist", "Kana", "Burn", "Ozu", "Shiro",
    "Yuki", "Sadneil", "Ihara", "Ryu", "Moll", "Grim", "Lin", "Tasha", "Bo", "Esata", "Vex",
];

fn races(data: &kenshi_data::GameDataContainer) -> Vec<RaceChoice> {
    let mut groups: Vec<(String, RaceChoice)> = Vec::new();
    for r in data.of_type(ItemType::Race) {
        if !r.bools.get("playable").copied().unwrap_or(false) || r.name.starts_with('-') {
            continue;
        }
        let mesh = r.files.get("male mesh").cloned().unwrap_or_default().replace('\\', "/").to_lowercase();
        let folder = mesh.rsplit('/').nth(1).unwrap_or("").to_string();
        let display = match folder.as_str() {
            "human" => "Human",
            "stick_person" => "Hive",
            "robot" => "Skeleton",
            "bone" => "Shek",
            "fishman" => "Fishman",
            _ => r.name.as_str(),
        }
        .to_string();
        match groups.iter_mut().find(|(f, _)| *f == folder) {
            Some((_, g)) => g.subs.push(r.name.clone()),
            None => groups.push((folder, RaceChoice { name: display, subs: vec![r.name.clone()] })),
        }
    }
    let order = ["Human", "Shek", "Hive", "Skeleton"];
    let mut out: Vec<RaceChoice> = groups.into_iter().map(|(_, g)| g).collect();
    out.sort_by_key(|g| order.iter().position(|o| *o == g.name).unwrap_or(order.len()));
    for g in &mut out {
        // Greenlander before Scorchlander, the plain kinds before the odd ones
        g.subs.sort_by_key(|s| (s.contains("Flayed") as u8, s.clone()));
    }
    out
}

impl Editor {
    fn race_record<'a>(&self, game: &'a Game) -> Option<&'a kenshi_data::GameData> {
        let l = &self.looks[self.idx];
        let name = self.races.get(l.race)?.subs.get(l.sub)?;
        game.sim.data.of_type(ItemType::Race).find(|r| &r.name == name)
    }

    /// The race's editor ranges for the gender, by tab.
    fn ranges(&self, game: &Game, tab: Tab) -> Vec<Range> {
        let Some(r) = self.race_record(game) else { return Vec::new() };
        let Some(file) = r.files.get("editor limits").and_then(|f| game.res.find(f)) else { return Vec::new() };
        let Ok(text) = std::fs::read_to_string(game.root.join(file)) else { return Vec::new() };
        let doc = kenshi_gui::xml::parse(&text);
        let gender = if self.looks[self.idx].female { "Female" } else { "Male" };
        let cat = match tab {
            Tab::Body => "Body",
            Tab::Face => "Face",
            Tab::Hair => return Vec::new(),
        };
        let num = |e: &kenshi_gui::xml::Elem, k: &str| e.attr(k).and_then(|v| v.parse::<f32>().ok());
        doc.descendants()
            .into_iter()
            .filter(|c| c.name == "Config" && c.attr("gender") == Some(gender))
            .flat_map(|c| c.kids("Category").filter(|k| k.attr("name") == Some(cat)).flat_map(|k| k.kids("Range")).collect::<Vec<_>>())
            .filter_map(|r| {
                let (min, max) = (num(r, "min")?, num(r, "max")?);
                Some(Range { name: r.attr("name")?.to_string(), min, max, mid: num(r, "mid").unwrap_or((min + max) * 0.5) })
            })
            .collect()
    }

    /// @fn F021080
    fn lists(&self, game: &Game) -> Lists {
        let Some(r) = self.race_record(game) else { return Lists::default() };
        let female = self.looks[self.idx].female;
        let data = &game.sim.data;
        let mut out = Lists::default();
        for (sid, v) in r.refs(if female { "heads female" } else { "heads male" }) {
            if let Some(h) = data.get(sid).filter(|h| h.files.get("texture map").is_some_and(|f| !f.is_empty())) {
                out.heads.push((h.name.clone(), v[0] as f32));
            }
        }
        for (sid, v) in r.refs("hairs") {
            let Some(h) = data.get(sid) else { continue };
            let w = (v[0].min(100)).max(1) as f32;
            match h.ints.get("attach slot") {
                Some(2) => out.hairs.push((h.name.clone(), w)),
                Some(13) if !female => out.beards.push((h.name.clone(), w)),
                _ => {}
            }
        }
        cumulative(&mut out.heads);
        cumulative(&mut out.hairs);
        cumulative(&mut out.beards);
        out
    }

    /// The race's appearance limits for the character's sex.
    fn limits(&self, game: &Game) -> Option<std::sync::Arc<super::appearance::Limits>> {
        let r = self.race_record(game)?;
        super::appearance::limits(game, &r.string_id, self.looks[self.idx].female)
    }

    /// @fn F021090
    ///
    /// The look reset (the editor's RESET with `all` false; a new appearance with it true): the
    /// sex kept; with `all`, no hair or beard and the hair colour the race's first "hair colors"
    /// "color 1" as getHSB x 100; the first head; the Body and Face sliders at their middles (a
    /// face slider's poses from it); each Body ColourRange its first colour (F021042 at 0);
    /// "Posture" kept; the idle stance "idle_stand_normal".
    fn reset(&mut self, game: &Game, all: bool) {
        let i = self.idx;
        let limits = self.limits(game);
        let race = self.race_record(game).cloned();
        let l = &mut self.looks[i];
        let posture = l.values.get("Posture").copied();
        if all {
            l.hair = None;
            l.beard = None;
            let first = race.as_ref().and_then(|r| r.refs("hair colors").first().map(|(c, _)| c.clone())).and_then(|c| game.sim.data.get(&c)).and_then(|c| c.ints.get("color 1").copied());
            if let Some(c) = first {
                let c = c as u32;
                let rgb = [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0];
                for (k, v) in kenshi_game::body_file::hair_sliders(rgb) {
                    l.values.insert(k.to_string(), v);
                }
            }
        }
        l.head = 0;
        if let Some(lim) = &limits {
            for s in lim.body.iter().chain(&lim.face) {
                l.values.insert(s.name.clone(), s.mid);
                super::appearance::put_poses(s, s.mid, &mut l.values);
            }
            for c in &lim.body_colours {
                l.colours.insert(c.name.clone(), c.colour_at(0));
            }
        }
        match posture {
            Some(p) => l.values.insert("Posture".into(), p),
            None => l.values.remove("Posture"),
        };
        l.idle = IDLE_DEFAULT.to_string();
    }

    /// A new appearance for the current character (F039470: F021090 with the hair, then
    /// F021091). (assumption) A race, subrace or sex change makes one.
    fn new_look(&mut self, game: &Game, rng: &mut u64) {
        self.reset(game, true);
        self.random_hair(game, &mut || rnd(rng));
    }

    /// @fn F021091
    ///
    /// Hair rolled (the editor's HAIR randomise, a new appearance): a beard by the beards'
    /// shares (a woman none), a hair the same way, and the hair colour one of the race's "hair
    /// colors" by their shares as getHSB x 100 (none: brightness 100, saturation 0).
    fn random_hair(&mut self, game: &Game, r: &mut impl FnMut() -> f32) {
        let lists = self.lists(game);
        let race = self.race_record(game).cloned();
        let l = &mut self.looks[self.idx];
        l.beard = if l.female { None } else { pick(&lists.beards, r()) };
        l.hair = pick(&lists.hairs, r());
        let colours: Vec<(String, f32)> = race.map(|rc| rc.refs("hair colors").iter().map(|(c, v)| (c.clone(), v[0] as f32)).collect()).unwrap_or_default();
        let mut colours = colours;
        cumulative(&mut colours);
        match pick(&colours, r()).and_then(|k| game.sim.data.get(&colours[k].0)).and_then(|c| c.ints.get("color 1").copied()) {
            Some(c) => {
                let c = c as u32;
                let rgb = [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0];
                for (k, v) in kenshi_game::body_file::hair_sliders(rgb) {
                    l.values.insert(k.to_string(), v);
                }
            }
            None => {
                l.values.insert("Hair Brightness".into(), 100.0);
                // (assumption) the decompiled store's value lost: 0
                l.values.insert("Hair Saturation".into(), 0.0);
            }
        }
    }

    /// The character's look as a body to load.
    fn spec(&self, game: &Game) -> Option<CharacterSpec> {
        let l = &self.looks[self.idx];
        let race = self.races.get(l.race)?.subs.get(l.sub)?.clone();
        let mut spec = CharacterSpec::new(&race);
        spec.female = l.female;
        let lists = self.lists(game);
        spec.head = lists.heads.get(l.head).map(|h| h.0.clone());
        if let Some(h) = l.hair.and_then(|k| lists.hairs.get(k)) {
            spec.hairs.push(h.0.clone());
        }
        if let Some(b) = l.beard.and_then(|k| lists.beards.get(k)) {
            spec.hairs.push(b.0.clone());
        }
        // F037428: the hair colour of its three sliders; F037421: its skin tone
        spec.hair_colour = kenshi_game::body_file::hair_colour(|k| l.values.get(k).copied());
        spec.skin_tone = l.colours.get("Skin Tone").copied().unwrap_or([1.0; 3]);
        spec.idle = Some(l.idle.clone());
        // the clothes the character wears (its inventory's equipped armour), with CLOTHES on
        if self.clothes
            && let Some(&id) = self.chars.get(self.idx)
        {
            spec.wear = game.sim.folk[id]
                .inventory
                .equipped()
                .filter(|i| i.kind == Some(ItemType::Armour))
                .map(|i| i.name.clone())
                .collect();
        }
        Some(spec)
    }
}

/// A xorshift draw in 0..1 for the editor's rolls. (stand-in) Kenshi's generator (F050500) is
/// not the same.
fn rnd(rng: &mut u64) -> f32 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 7;
    *rng ^= *rng << 17;
    (*rng >> 40) as f32 / (1u64 << 24) as f32
}

fn caption(commands: &mut Commands, ui: &Built, name: &str, text: impl Into<String>) {
    if let Some(e) = ui.get(name) {
        commands.queue(SetCaption(e, text.into()));
    }
}

/// Open the editor over the loaded world.
#[allow(clippy::too_many_arguments)]
pub fn open(
    mut commands: Commands,
    gui: Res<GuiRes>,
    assets: Res<AssetServer>,
    mut game: ResMut<Game>,
    windows: Query<&Window>,
    _ready: Res<WorldReady>,
    pending: Res<Pending>,
) {
    commands.remove_resource::<Pending>();
    let size = windows.iter().next().map_or([1600.0, 900.0], |w| kenshi_gui::ui::screen(w));
    let mut races = races(&game.sim.data);
    // the game start's "force race": only those subraces (and their races) offered
    // (assumption: a forced race the list lacks leaves the list whole)
    let mut forced = races.clone();
    for g in &mut forced {
        g.subs.retain(|s| pending.0.contains(s));
    }
    forced.retain(|g| !g.subs.is_empty());
    if !forced.is_empty() {
        races = forced;
    }
    let chars = game.selected.clone();
    let looks = chars
        .iter()
        .enumerate()
        .map(|(k, _)| Look { name: NAMES[k % NAMES.len()].to_string(), idle: IDLE_DEFAULT.to_string(), ..Default::default() })
        .collect();
    start(&mut commands, &gui, &assets, &mut game, size, races, chars, looks, false);
    // F039470: each character a new appearance (F021090 with the hair, then F021091)
    commands.queue(move |w: &mut World| {
        let mut rng = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
        w.resource_scope(|w, mut ed: Mut<Editor>| {
            let game = w.resource::<Game>();
            for k in 0..ed.looks.len() {
                ed.idx = k;
                ed.new_look(game, &mut rng);
            }
            ed.idx = 0;
            ed.rebuild = true;
            ed.refresh_rows = true;
        });
    });
}

/// DA_CHARACTER_EDITOR (F040912 0xb: the conversation ends, the editor opens on the one spoken
/// for): the editor on that character as it looks now, its race, subrace and gender kept.
/// (testing) KENSHI_SURGERY=<frame>: at that frame the editor opens on the first selected
/// character as the surgeon's does.
pub fn open_surgery(mut commands: Commands, gui: Res<GuiRes>, assets: Res<AssetServer>, mut game: ResMut<Game>, windows: Query<&Window>, mut frames: Local<u32>) {
    *frames += 1;
    if std::env::var("KENSHI_SURGERY").ok().and_then(|v| v.parse::<u32>().ok()) == Some(*frames) {
        game.surgery = game.selected.first().copied();
    }
    let Some(id) = game.surgery.take() else { return };
    let size = windows.iter().next().map_or([1600.0, 900.0], |w| kenshi_gui::ui::screen(w));
    let races = races(&game.sim.data);
    let race_name = game.sim.race_of(id).and_then(|r| game.sim.data.get(&r)).map(|r| r.name.clone()).unwrap_or_default();
    let (race, sub) = races.iter().enumerate().find_map(|(k, g)| g.subs.iter().position(|s| *s == race_name).map(|j| (k, j))).unwrap_or((0, 0));
    // its sliders as they are (the face ones from its poses where a body file keeps only those)
    let mut values = game.body_values.get(&id).cloned().unwrap_or_default();
    if let Some(r) = game.sim.race_of(id)
        && let Some(l) = super::appearance::limits(&game, &r, game.sim.is_female(id))
    {
        super::appearance::fill_sliders(&l, &mut values);
    }
    let look = Look {
        name: game.sim.folk[id].name.clone(),
        race,
        sub,
        female: game.sim.is_female(id),
        values,
        ..Default::default()
    };
    let spec = game.looks.get(&id).cloned();
    let worn: Vec<String> = spec.as_ref().map(|s| s.hairs.clone()).unwrap_or_default();
    let head = spec.as_ref().and_then(|s| s.head.clone());
    let look = Look {
        idle: spec.as_ref().and_then(|s| s.idle.clone()).unwrap_or_else(|| IDLE_DEFAULT.to_string()),
        colours: spec.as_ref().map(|s| HashMap::from([("Skin Tone".to_string(), s.skin_tone)])).unwrap_or_default(),
        ..look
    };
    start(&mut commands, &gui, &assets, &mut game, size, races, vec![id], vec![look], true);
    // its hair and beard as they are
    commands.queue(move |w: &mut World| {
        w.resource_scope(|w, mut ed: Mut<Editor>| {
            let game = w.resource::<Game>();
            let lists = ed.lists(game);
            let names = |v: &[(String, f32)]| v.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
            let (hair, beards) = (names(&lists.hairs), names(&lists.beards));
            ed.looks[0].hair = worn.iter().find_map(|h| hair.iter().position(|x| x == h));
            ed.looks[0].beard = worn.iter().find_map(|h| beards.iter().position(|x| x == h));
            if let Some(k) = head.as_ref().and_then(|h| lists.heads.iter().position(|x| &x.0 == h)) {
                ed.looks[0].head = k;
            }
            if std::env::var("KENSHI_EDITOR_DEBUG").is_ok() {
                eprintln!("editor: surgery on hairs {worn:?}: hair {:?} of {hair:?}, beard {:?} of {beards:?}", ed.looks[0].hair, ed.looks[0].beard);
            }
            ed.rebuild = true;
            ed.refresh_rows = true;
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn start(commands: &mut Commands, gui: &GuiRes, assets: &AssetServer, game: &mut Game, size: [f32; 2], races: Vec<RaceChoice>, chars: Vec<usize>, looks: Vec<Look>, locked: bool) {
    let defs = gui.0.layout("Kenshi_CharacterEditor.layout");
    let ui = kenshi_gui::ui::spawn(commands, &gui.0, assets, &defs, None, size);
    for r in &ui.roots {
        commands.entity(*r).insert(GlobalZIndex(80));
    }
    for (name, text) in [
        ("lbRace", "Race"),
        ("lbSubRace", "Subrace"),
        ("lbGender", "Gender"),
        ("lbChangeCharacter", "Character"),
        ("lbRaceDescription", "Race Description"),
        ("lbRaceStats", "Race Stats"),
        ("BodyTabButton", "BODY"),
        ("FaceTabButton", "FACE"),
        ("HairTabButton", "HAIR"),
        ("RandomiseButton", "RANDOMISE"),
        ("RandomiseAllButton", "RANDOMISE ALL"),
        ("ResetButton", "RESET"),
        ("ConfirmButton", "CONFIRM"),
        ("ImportButton", "IMPORT"),
        ("ExportButton", "EXPORT"),
        ("ClothesButton", "CLOTHES"),
    ] {
        caption(commands, &ui, name, text);
    }
    // a character in the world keeps its race and gender
    if locked {
        for b in ["RaceLeftButton", "RaceRightButton", "SubRaceLeftButton", "SubRaceRightButton", "GenderLeftButton", "GenderRightButton"] {
            if let Some(e) = ui.get(b) {
                commands.entity(e).insert(kenshi_gui::ui::Disabled);
            }
        }
    }
    game.paused = true;
    commands.insert_resource(Editor {
        ui,
        races,
        chars,
        idx: 0,
        looks,
        tab: Tab::Body,
        rows: Vec::new(),
        sliders: Vec::new(),
        lists: Vec::new(),
        stances: idle_stances(&game.sim.data),
        rebuild: true,
        refresh_rows: true,
        clothes: false,
        framed: None,
        whole: None,
        list: None,
        vbar: None,
        scroll: 0.0,
        row_h: 55.0,
        visible: 0,
        max_scroll: 0.0,
        stage: None,
        stage_at: None,
        saved_fog: None,
        backdrop: None,
        saved_cam: None,
        locked,
        import_next: 0,
    });
}

/// The current character's Body and Face values (every range, its middle where unset) onto its
/// body: its bones are sized from them (`body_shapes`).
fn sync_body(ed: &Editor, game: &mut Game) {
    let Some(&id) = ed.chars.get(ed.idx) else { return };
    let mids: Vec<(String, f32)> = [Tab::Body, Tab::Face].iter().flat_map(|&t| ed.ranges(game, t)).map(|r| (r.name, r.mid)).collect();
    let mut values = kenshi_render::body_shape::with_defaults(&ed.looks[ed.idx].values, &mids);
    // the face sliders as the head's poses (F021065)
    if let Some(r) = ed.race_record(game)
        && let Some(l) = super::appearance::limits(game, &r.string_id, ed.looks[ed.idx].female)
    {
        for s in &l.face {
            let v = values.get(&s.name).copied().unwrap_or(s.mid);
            super::appearance::put_poses(s, v, &mut values);
        }
    }
    if std::env::var("KENSHI_EDITOR_DEBUG").is_ok() {
        let mut l: Vec<_> = ed.looks[ed.idx].values.iter().collect();
        l.sort_by(|a, b| a.0.cmp(b.0));
        eprintln!("editor: sync {l:?}");
    }
    game.body_values.insert(id, values);
}

/// The panels' texts for the current character.
fn texts(commands: &mut Commands, ed: &Editor, game: &Game) {
    let l = &ed.looks[ed.idx];
    let race = ed.races.get(l.race);
    caption(commands, &ed.ui, "RaceText", race.map_or("", |r| r.name.as_str()));
    caption(commands, &ed.ui, "SubRaceText", race.and_then(|r| r.subs.get(l.sub)).map_or("", |s| s.as_str()));
    caption(commands, &ed.ui, "GenderText", if l.female { "Female" } else { "Male" });
    caption(commands, &ed.ui, "CharIndexText", format!("{}/{}", ed.idx + 1, ed.chars.len()));
    caption(commands, &ed.ui, "NameText", l.name.clone());
    if let Some(r) = ed.race_record(game) {
        caption(commands, &ed.ui, "DescriptionPanelText", r.strings.get("description").cloned().unwrap_or_default());
        if let Some(p) = ed.ui.get("StatsPanelText") {
            commands.queue(SetRows(p, race_stats(r, ed.chars.get(ed.idx).map(|&id| &game.sim.arena.f[id].medical))));
        }
    }
}

/// @fn F039457
///
/// The race stats panel's rows: "Hit Points:" and the character's health (+ 0.01, in
/// #afa68b), "+No bleeding" in #a8b774 for a race bleeding under 0.1, then the race's skill
/// multipliers (RaceData +0xa0, F033689: 1.2 its "stats good", 0.8 its "stats bad"), first
/// those over 1 ("+{1,num}%" of (mult - 1) x 100 in #a8b774), then those under ((mult - 0.999)
/// x 100, rounded, "{1,num}%" in #bf4834), each named in #afa68b. (stand-in) Kenshi walks its
/// hash map of them; here the record's order. The health is the most a body part of the
/// character takes.
fn race_stats(r: &kenshi_data::GameData, medical: Option<&kenshi_char::medical::Medical>) -> Vec<(String, Color, String, Color)> {
    let hp = medical.map_or(100.0, |m| m.parts.iter().map(|p| p.max_health()).fold(0.0, f32::max));
    let mut rows = vec![("Hit Points:".to_string(), STAT_TEXT, format!("{}", (hp + 0.01) as i32), STAT_TEXT)];
    if r.floats.get("bleed rate").copied().unwrap_or(1.0) < 0.1 {
        rows.push(("+No bleeding".to_string(), STAT_GOOD, String::new(), STAT_TEXT));
    }
    for (key, mult) in [("stats good", 1.2f32), ("stats bad", 0.8)] {
        for k in 0..8 {
            let Some(&id) = r.ints.get(&format!("{key}{k}")) else { break };
            let Some(n) = super::stats_ui::stat_name(id) else { continue };
            let (v, c) = if mult > 1.0 {
                (format!("+{}%", ((mult - 1.0) * 100.0).round() as i32), STAT_GOOD)
            } else {
                (format!("{}%", ((mult - 0.999) * 100.0).round() as i32), STAT_BAD)
            };
            rows.push((format!("{n}"), STAT_TEXT, v, c));
        }
    }
    rows
}

/// The stats panel's colours, the game's colour strings (`hud_ui::tag`): 0x141f49248
/// "#afa68b", 0x141f49310 "#a8b774", 0x141f492e8 "#bf4834".
const STAT_TEXT: Color = super::hud_ui::TAN;
const STAT_GOOD: Color = super::hud_ui::GREEN;
const STAT_BAD: Color = super::hud_ui::tag(0xbf4834);

/// A plain panel's rows: a label at its left and a value in a column at its right (made again
/// each time).
struct SetRows(Entity, Vec<(String, Color, String, Color)>);

impl Command for SetRows {
    type Out = ();
    fn apply(self, world: &mut World) {
        if let Some(old) = world.get::<Children>(self.0).map(|c| c.iter().collect::<Vec<_>>()) {
            for c in old {
                world.entity_mut(c).despawn();
            }
        }
        let font = world.get_resource::<GuiRes>().and_then(|g| g.0.fonts.get("Kenshi_StandardFont_Medium").map(|f| (f.file.clone(), f.screen_px())));
        let font = font.map(|(file, px)| (world.resource::<AssetServer>().load::<Font>(file), px));
        let tf = || {
            let mut tf = TextFont { font_size: bevy::text::FontSize::Px(font.as_ref().map_or(15.0, |f| f.1)), ..default() };
            if let Some((h, _)) = &font {
                tf.font = bevy::text::FontSource::Handle(h.clone());
            }
            tf
        };
        let col = world
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                ..default()
            })
            .id();
        for (label, label_colour, value, colour) in self.1 {
            let a = world.spawn((Node { width: Val::Percent(68.0), ..default() }, Text::new(label), tf(), TextColor(label_colour))).id();
            let b = world.spawn((Node { width: Val::Percent(32.0), ..default() }, Text::new(value), tf(), TextColor(colour))).id();
            let row = world.spawn(Node { flex_direction: FlexDirection::Row, width: Val::Percent(100.0), ..default() }).add_children(&[a, b]).id();
            world.entity_mut(col).add_child(row);
        }
        world.entity_mut(self.0).add_child(col);
    }
}

/// One of a tab's rows (F039456).
enum Row {
    /// A Kenshi_Slider: its key (the range's name, "Idle stance" or a ColourRange's), caption,
    /// range and position.
    Slider { key: String, min: f32, max: f32, value: f32 },
    /// A Kenshi_ListSlider: its values and the one selected (none: "-").
    List { kind: ListKind, caption: String, values: Vec<String>, selected: Option<usize> },
    /// A Kenshi_MultiSlider: its caption and three sliders (appearance key, caption, 0..100).
    Multi { caption: String, sliders: Vec<(String, String, f32)> },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ListKind {
    Face,
    Hair,
    Beard,
}

/// A list slider on the tab: its arrows, its value and number texts, its values.
#[derive(Clone, Debug)]
struct ListRow {
    kind: ListKind,
    start: Option<Entity>,
    end: Option<Entity>,
    value: Option<Entity>,
    number: Option<Entity>,
    values: Vec<String>,
}

/// ListScrollBar::valueChanged (MyGUIEngine): its value text the selected value and its number
/// "k/n" (1-based), or both "-" with none selected.
fn list_texts(commands: &mut Commands, row: &ListRow, selected: Option<usize>) {
    let (v, n) = match selected.filter(|&k| k < row.values.len()) {
        Some(k) => (row.values[k].clone(), format!("{}/{}", k + 1, row.values.len())),
        None => ("-".to_string(), "-".to_string()),
    };
    if let Some(e) = row.value {
        commands.queue(SetCaption(e, v));
    }
    if let Some(e) = row.number {
        commands.queue(SetCaption(e, n));
    }
}

/// A template's copy with `key` set to `value` on its widget named `name` (every one).
fn set_prop(d: &mut kenshi_gui::WidgetDef, name: &str, key: &str, value: &str) {
    if d.name == name {
        d.props.retain(|(k, _)| k != key);
        d.props.push((key.to_string(), value.to_string()));
    }
    for c in &mut d.children {
        set_prop(c, name, key, value);
    }
}

/// @fn F039456
///
/// The current tab's rows, down the content one under another (Kenshi_Slider and
/// Kenshi_ListSlider 55 high, Kenshi_MultiSlider 220, the layouts' 1080 lines scaled): FACE the
/// "Face" list (the race's heads; its arrows only with more than one) then the Face ranges;
/// BODY "Idle stance" (1..the stances, at the current one's place + 1), the "Skin Tone"
/// ColourRange (with more than one colour; 0..max at F021043 of the look's colour), then the
/// Body ranges; HAIR the "Hair" and "Beard" lists then the "Hair colour" multi-slider.
fn rows(commands: &mut Commands, ed: &mut Editor, game: &Game, gui: &kenshi_gui::Gui, assets: &AssetServer, sizes: &Query<&ComputedNode>) {
    for r in ed.rows.drain(..) {
        commands.entity(r).despawn();
    }
    ed.sliders.clear();
    ed.lists.clear();
    let _ = sizes;
    if let Some(l) = ed.list.take() {
        commands.entity(l).despawn();
    }
    if let Some(b) = ed.vbar.take() {
        commands.entity(b).despawn();
    }
    let Some(content) = ed.ui.get("TabsPanelContent") else { return };
    // the content's size as the layout made it (the window's pixels)
    let [full_w, full_h] = ed.ui.sizes.get(&content).copied().unwrap_or([400.0, 600.0]);
    // the rows beside a Kenshi_ScrollBarV (17 wide)
    let scale = kenshi_gui::res::ui_scale();
    let row_h = 55.0 * scale;
    let bar_w = 17.0 * scale;
    let width = full_w - bar_w - 4.0 * scale;
    commands.queue(move |w: &mut World| {
        if let Some(mut n) = w.get_mut::<Node>(content) {
            n.overflow = Overflow::clip();
        }
    });
    let l = ed.looks[ed.idx].clone();
    let mut entries: Vec<Row> = Vec::new();
    let lists = ed.lists(game);
    let limits = ed.limits(game);
    match ed.tab {
        Tab::Face => {
            entries.push(Row::List { kind: ListKind::Face, caption: "Face".into(), values: lists.heads.iter().map(|h| h.0.clone()).collect(), selected: (l.head < lists.heads.len()).then_some(l.head) });
        }
        Tab::Body => {
            if !ed.stances.is_empty() {
                let at = ed.stances.iter().position(|s| *s == l.idle).map_or(1, |k| k + 1);
                entries.push(Row::Slider { key: "Idle stance".into(), min: 1.0, max: ed.stances.len() as f32, value: at as f32 });
            }
            if let Some(c) = limits.as_ref().and_then(|lim| lim.body_colours.iter().find(|c| c.name == "Skin Tone")).filter(|c| c.colours.len() > 1) {
                let pos = c.pos_of(l.colours.get(&c.name).copied().unwrap_or(c.colour_at(0)));
                entries.push(Row::Slider { key: c.name.clone(), min: c.min as f32, max: c.max as f32, value: pos as f32 });
            }
        }
        Tab::Hair => {
            entries.push(Row::List { kind: ListKind::Hair, caption: "Hair".into(), values: lists.hairs.iter().map(|h| h.0.clone()).collect(), selected: l.hair });
            if !lists.beards.is_empty() {
                entries.push(Row::List { kind: ListKind::Beard, caption: "Beard".into(), values: lists.beards.iter().map(|h| h.0.clone()).collect(), selected: l.beard });
            }
            let v = |k: &str| l.values.get(k).copied().unwrap_or(0.0).trunc();
            entries.push(Row::Multi {
                caption: "Hair colour".into(),
                sliders: vec![
                    ("Hair Colour".into(), "Colour".into(), v("Hair Colour")),
                    ("Hair Saturation".into(), "Saturation".into(), v("Hair Saturation")),
                    ("Hair Brightness".into(), "Brightness".into(), v("Hair Brightness")),
                ],
            });
        }
    }
    if ed.tab != Tab::Hair {
        for r in ed.ranges(game, ed.tab) {
            let v = l.values.get(&r.name).copied().unwrap_or(r.mid);
            entries.push(Row::Slider { key: r.name, min: r.min, max: r.max, value: v });
        }
    }
    if std::env::var("KENSHI_EDITOR_DEBUG").is_ok() {
        let names: Vec<String> = entries
            .iter()
            .map(|e| match e {
                Row::Slider { key, min, max, value } => format!("{key} {min}..{max} = {value}"),
                Row::List { caption, values, selected, .. } => format!("{caption} {selected:?} of {}", values.len()),
                Row::Multi { caption, sliders } => format!("{caption} {:?}", sliders.iter().map(|s| (&s.1, s.2)).collect::<Vec<_>>()),
            })
            .collect();
        eprintln!("editor: rows {:?}: {names:?}", ed.tab);
    }
    let heights: Vec<f32> = entries.iter().map(|e| if matches!(e, Row::Multi { .. }) { 220.0 * scale } else { row_h }).collect();
    let total: f32 = heights.iter().sum();
    ed.row_h = row_h;
    ed.visible = ((full_h / row_h).floor() as usize).max(1);
    let max_scroll = ((total - full_h) / row_h).ceil().max(0.0);
    ed.scroll = ed.scroll.clamp(0.0, max_scroll);
    ed.max_scroll = max_scroll;
    let list = commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(-ed.scroll * row_h),
            width: Val::Px(width),
            height: Val::Px(total),
            ..default()
        })
        .id();
    commands.entity(content).add_child(list);
    ed.list = Some(list);
    // the scroll bar, its range the rows that do not fit
    let bar = kenshi_gui::WidgetDef {
        kind: "ScrollBar".into(),
        skin: "Kenshi_ScrollBarV".into(),
        // at the content's right edge in pixels (MyGUI's int coordinates; a share of the
        // content's width was 0 / 0 with the content 0 wide: the window minimized as the editor
        // opened, the GUI's sizes NaN and bevy_ui's rects panicking)
        pos: kenshi_gui::res::Pos::Px([full_w - bar_w, 0.0, bar_w, full_h]),
        align: kenshi_gui::res::Align::parse("Right VStretch"),
        name: "EditorRowsBar".into(),
        layer: None,
        props: vec![("Range".into(), format!("{max_scroll}"))],
        user: Vec::new(),
        children: Vec::new(),
    };
    let built = kenshi_gui::ui::spawn(commands, gui, assets, &[bar], Some(content), [full_w, full_h]);
    if let Some(b) = built.get("EditorRowsBar") {
        commands.queue(kenshi_gui::ui::SetScroll(b, ed.scroll));
        if max_scroll <= 0.0 {
            commands.queue(kenshi_gui::ui::SetVisible(b, false));
        }
        ed.vbar = Some(b);
    }
    let template = |name: &str, w: f32, h: f32| {
        let mut def = gui.templates.get(name).cloned().unwrap_or_else(|| kenshi_gui::WidgetDef {
            kind: "Widget".into(),
            skin: "PanelEmpty".into(),
            pos: kenshi_gui::res::Pos::Real([0.0, 0.0, 1.0, 1.0]),
            align: Default::default(),
            name: String::new(),
            layer: None,
            props: Vec::new(),
            user: Vec::new(),
            children: Vec::new(),
        });
        // the template at its own size (455 x 55, 455 x 220), stretched to the row
        let design = match def.pos {
            kenshi_gui::res::Pos::Px(p) => [p[2], p[3]],
            _ => [w, h],
        };
        def.pos = kenshi_gui::res::Pos::Px([0.0, 0.0, design[0], design[1]]);
        def.align = kenshi_gui::res::Align::parse("Stretch");
        (def, design)
    };
    let mut y = 0.0;
    for (entry, h) in entries.into_iter().zip(heights) {
        let holder = commands
            .spawn(Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(y),
                width: Val::Px(width),
                height: Val::Px(h),
                ..default()
            })
            .id();
        y += h;
        commands.entity(list).add_child(holder);
        ed.rows.push(holder);
        match entry {
            Row::Slider { key, min, max, value } => {
                let (mut def, design) = template("Kenshi_Slider", width, h);
                let range = (max - min).round().max(1.0);
                set_prop(&mut def, "ElementText", "Caption", &key);
                set_prop(&mut def, "NumberText", "Caption", &format!("{value:.0}"));
                set_prop(&mut def, "Slider", "Range", &format!("{range}"));
                let built = kenshi_gui::ui::spawn_design(commands, gui, assets, &[def], Some(holder), design, [width, h]);
                if let Some(bar) = built.get("Slider") {
                    commands.queue(kenshi_gui::ui::SetScroll(bar, value - min));
                    ed.sliders.push((bar, key.clone(), built.get("NumberText")));
                }
            }
            Row::List { kind, caption, values, selected } => {
                let (mut def, design) = template("Kenshi_ListSlider", width, h);
                set_prop(&mut def, "ElementText", "Caption", &caption);
                let built = kenshi_gui::ui::spawn_design(commands, gui, assets, &[def], Some(holder), design, [width, h]);
                let row = ListRow { kind, start: built.get("Start"), end: built.get("End"), value: built.get("ElementValueText"), number: built.get("NumberText"), values };
                list_texts(commands, &row, selected);
                // setEnabled(more than one value)
                if row.values.len() < 2 {
                    for b in [row.start, row.end].into_iter().flatten() {
                        commands.entity(b).insert(kenshi_gui::ui::Disabled);
                    }
                }
                ed.lists.push(row);
            }
            Row::Multi { caption, sliders } => {
                let (mut def, design) = template("Kenshi_MultiSlider", width, h);
                set_prop(&mut def, "Name", "Caption", &caption);
                // its "Slider1".."Slider3" (Slider widgets of skin Kenshi_Slider, the template's
                // layout): each that layout at the child's place, captioned (F039449: the
                // captions and 0..100)
                let (one, _) = template("Kenshi_Slider", width, h);
                for (k, (_, cap, v)) in sliders.iter().enumerate() {
                    let n = format!("Slider{}", k + 1);
                    if let Some(c) = def.children.iter_mut().find(|c| c.name == n) {
                        let mut d = one.clone();
                        d.pos = c.pos.clone();
                        d.align = c.align.clone();
                        set_prop(&mut d, "ElementText", "Caption", cap);
                        set_prop(&mut d, "NumberText", "Caption", &format!("{v:.0}"));
                        set_prop(&mut d, "Slider", "Range", "100");
                        *c = d;
                    }
                }
                let built = kenshi_gui::ui::spawn_design(commands, gui, assets, &[def], Some(holder), design, [width, h]);
                let all = |n: &str| built.named.iter().filter(|(k, _)| k == n).map(|(_, e)| *e).collect::<Vec<_>>();
                let (bars, numbers) = (all("Slider"), all("NumberText"));
                if std::env::var("KENSHI_EDITOR_DEBUG").is_ok() {
                    eprintln!("editor: multi {caption}: {} bars, {} numbers", bars.len(), numbers.len());
                }
                for (k, (key, _, v)) in sliders.into_iter().enumerate() {
                    if let Some(&b) = bars.get(k) {
                        commands.queue(kenshi_gui::ui::SetScroll(b, v));
                        ed.sliders.push((b, key, numbers.get(k).copied()));
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    mut ed: ResMut<Editor>,
    mut game: ResMut<Game>,
    gui: Res<GuiRes>,
    assets: Res<AssetServer>,
    mut clicks: MessageReader<GuiClick>,
    mut scrolls: MessageReader<GuiScroll>,
    mut edits: MessageReader<GuiEdit>,
    sizes: Query<&ComputedNode>,
    time: Res<Time>,
    mut bodies: Query<&mut Transform>,
    windows: Query<&Window>,
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    (mut meshes, mut objects, mut standard, mut look): (
        ResMut<Assets<Mesh>>,
        ResMut<Assets<kenshi_render::object_material::KenshiObjectMaterial>>,
        ResMut<Assets<StandardMaterial>>,
        ResMut<kenshi_render::terrain_material::TerrainLook>,
    ),
    (cams, mut hdr): (Query<(Entity, &Projection), super::MainCam>, ResMut<kenshi_render::hdr::KenshiHdr>),
    (anims, globals): (Query<&kenshi_render::character::Animated>, Query<&GlobalTransform>),
) {
    let mut changed = false;
    let mut rng = (time.elapsed_secs_f64() * 1e6) as u64 | 1;
    // (testing) KENSHI_EDITOR_SET="Height=120;Arm bulk=145;Skin Tone=30": those values on the
    // first character (a ColourRange's, as its slider at that place sets it)
    if let Ok(v) = std::env::var("KENSHI_EDITOR_SET")
        && !ed.looks.is_empty()
        && !ed.looks[0].values.contains_key("__set")
    {
        let colours = ed.limits(&game).map(|l| l.body_colours.clone()).unwrap_or_default();
        for kv in v.split(';') {
            if let Some((k, x)) = kv.split_once('=')
                && let Ok(x) = x.trim().parse::<f32>()
            {
                match colours.iter().find(|c| c.name == k.trim()) {
                    Some(c) => {
                        ed.looks[0].colours.insert(c.name.clone(), c.colour_at(x as i32));
                    }
                    None => {
                        ed.looks[0].values.insert(k.trim().to_string(), x);
                    }
                }
            }
        }
        ed.looks[0].values.insert("__set".to_string(), 1.0);
        ed.refresh_rows = true;
        ed.rebuild = true;
    }
    for e in edits.read() {
        if Some(e.widget) == ed.ui.get("NameText") {
            let i = ed.idx;
            ed.looks[i].name = e.text.clone();
        }
    }
    // the rows' list scrolled: by its bar, or the wheel over the right panel
    let mut scroll_to = None;
    let over_rows = windows.iter().next().and_then(|w| Some(w.cursor_position()?.x > w.width() * 0.7)).unwrap_or(false);
    let notches: f32 = wheel.read().map(|w| w.y.signum()).sum();
    if over_rows && notches != 0.0 {
        scroll_to = Some(ed.scroll - notches);
        if let Some(b) = ed.vbar {
            commands.queue(kenshi_gui::ui::SetScroll(b, ed.scroll - notches));
        }
    }
    for s in scrolls.read() {
        if Some(s.widget) == ed.vbar {
            scroll_to = Some(s.pos);
            continue;
        }
        let Some((_, name, number)) = ed.sliders.iter().find(|(b, _, _)| *b == s.widget).cloned() else { continue };
        if std::env::var("KENSHI_EDITOR_DEBUG").is_ok() {
            eprintln!("editor: scroll {name} to {}", s.pos);
        }
        let i = ed.idx;
        match (ed.tab, name.as_str()) {
            // F039450: the stance at the slider's place (1-based) as the "idle stance"
            (Tab::Body, "Idle stance") => {
                let k = s.pos.round() as usize;
                if let Some(st) = ed.stances.get(k).cloned() {
                    ed.looks[i].idle = st;
                }
                if let Some(n) = number {
                    commands.queue(SetCaption(n, format!("{}", k + 1)));
                }
                ed.rebuild = true;
            }
            // F039448: the ColourRange's colour at the slider's place (F021042)
            (Tab::Body, "Skin Tone") => {
                let pos = s.pos.round() as i32;
                if let Some(c) = ed.limits(&game).and_then(|l| l.body_colours.iter().find(|c| c.name == name).cloned()) {
                    ed.looks[i].colours.insert(name.clone(), c.colour_at(c.min + pos));
                }
                if let Some(n) = number {
                    commands.queue(SetCaption(n, format!("{pos}")));
                }
                ed.rebuild = true;
            }
            // F039449: the slider's place as the appearance float its "appearance_key" names
            (Tab::Hair, _) => {
                let v = s.pos.round();
                ed.looks[i].values.insert(name.clone(), v);
                if let Some(n) = number {
                    commands.queue(SetCaption(n, format!("{v:.0}")));
                }
                ed.rebuild = true;
            }
            (tab, _) => {
                let min = ed.ranges(&game, tab).iter().find(|r| r.name == name).map_or(0.0, |r| r.min);
                ed.looks[i].values.insert(name.clone(), min + s.pos);
                // the number beside the slider, and the body (its bones, F037414)
                if let Some(n) = number {
                    commands.queue(SetCaption(n, format!("{:.0}", min + s.pos)));
                }
                sync_body(&ed, &mut game);
            }
        }
    }
    for c in clicks.read() {
        let i = ed.idx;
        // a list slider's arrow (MyGUI ScrollBar: Start one back, End one on, within the list),
        // then F039440 by its "Type": Face the head (F039432), Hair / Beard the attachment of
        // slot 2 / 13 (F039430 -> F021071)
        if let Some(row) = ed.lists.iter().find(|r| r.start == Some(c.widget) || r.end == Some(c.widget)).cloned() {
            let n = row.values.len();
            let cur = match row.kind {
                ListKind::Face => Some(ed.looks[i].head),
                ListKind::Hair => ed.looks[i].hair,
                ListKind::Beard => ed.looks[i].beard,
            };
            let back = row.start == Some(c.widget);
            // (MyGUI) none selected: the arrows start from the first
            let next = match cur.filter(|&k| k < n) {
                Some(k) if back => k.saturating_sub(1),
                Some(k) => (k + 1).min(n.saturating_sub(1)),
                None => 0,
            };
            if n == 0 || cur == Some(next) {
                continue;
            }
            match row.kind {
                ListKind::Face => ed.looks[i].head = next,
                ListKind::Hair => ed.looks[i].hair = Some(next),
                ListKind::Beard => ed.looks[i].beard = Some(next),
            }
            if std::env::var("KENSHI_EDITOR_DEBUG").is_ok() {
                eprintln!("editor: {:?} -> {} ({})", row.kind, next, row.values[next]);
            }
            list_texts(&mut commands, &row, Some(next));
            ed.rebuild = true;
            continue;
        }
        let n_races = ed.races.len().max(1);
        let n_subs = ed.races.get(ed.looks[i].race).map_or(1, |r| r.subs.len().max(1));
        let step = |v: usize, n: usize, d: i32| ((v as i32 + d).rem_euclid(n as i32)) as usize;
        match c.name.as_str() {
            "RaceLeftButton" | "RaceRightButton" | "SubRaceLeftButton" | "SubRaceRightButton" | "GenderLeftButton" | "GenderRightButton" if ed.locked => continue,
            "RaceLeftButton" | "RaceRightButton" => {
                let d = if c.name == "RaceLeftButton" { -1 } else { 1 };
                ed.looks[i].race = step(ed.looks[i].race, n_races, d);
                ed.looks[i].sub = 0;
                ed.new_look(&game, &mut rng);
                ed.rebuild = true;
                ed.refresh_rows = true;
            }
            "SubRaceLeftButton" | "SubRaceRightButton" => {
                let d = if c.name == "SubRaceLeftButton" { -1 } else { 1 };
                ed.looks[i].sub = step(ed.looks[i].sub, n_subs, d);
                ed.new_look(&game, &mut rng);
                ed.rebuild = true;
                ed.refresh_rows = true;
            }
            "GenderLeftButton" | "GenderRightButton" => {
                let single = ed.race_record(&game).and_then(|r| r.bools.get("single gender").copied()).unwrap_or(false);
                if !single {
                    ed.looks[i].female = !ed.looks[i].female;
                    ed.new_look(&game, &mut rng);
                    ed.rebuild = true;
                    ed.refresh_rows = true;
                }
            }
            "CharLeftArrow" | "CharRightArrow" if !ed.chars.is_empty() => {
                let d = if c.name == "CharLeftArrow" { -1 } else { 1 };
                ed.idx = step(ed.idx, ed.chars.len(), d);
                ed.refresh_rows = true;
                let id = ed.chars[ed.idx];
                game.focus = Vec3::from(game.sim.folk[id].mover.position_units()) - game.zone.origin;
            }
            "ClothesButton" => {
                ed.clothes = !ed.clothes;
                ed.rebuild = true;
            }
            "BodyTabButton" => {
                ed.tab = Tab::Body;
                ed.refresh_rows = true;
            }
            "FaceTabButton" => {
                ed.tab = Tab::Face;
                ed.refresh_rows = true;
            }
            "HairTabButton" => {
                ed.tab = Tab::Hair;
                ed.refresh_rows = true;
            }
            "RandomiseButton" | "RandomiseAllButton" => {
                let all = c.name == "RandomiseAllButton";
                let deviation = super::appearance::deviation(&game);
                let limits = ed.limits(&game);
                let mut r = || rnd(&mut rng);
                let posture = ed.looks[i].values.get("Posture").copied();
                // F039463 (RANDOMISE ALL: F021102 then F021094) and F039464 (the tab's): the
                // sliders rolled as Kenshi rolls them (F021064)
                let face = all || ed.tab == Tab::Face;
                let body = all || ed.tab == Tab::Body;
                if all || ed.tab == Tab::Hair {
                    ed.random_hair(&game, &mut r);
                }
                if face {
                    // F021092: a head by the heads' shares
                    let lists = ed.lists(&game);
                    if let Some(k) = pick(&lists.heads, r()) {
                        ed.looks[i].head = k;
                    }
                    if let Some(l) = &limits {
                        super::appearance::roll(&l.face, deviation, &mut r, &mut ed.looks[i].values);
                    }
                }
                if body && let Some(l) = &limits {
                    super::appearance::roll(&l.body, deviation, &mut r, &mut ed.looks[i].values);
                    // F021066: each ColourRange's place round(spread x (2r - 1) + mid), its
                    // colour F021042's; (assumption) the spread a Range's default,
                    // round((max - min) x the deviation)
                    for c in &l.body_colours {
                        let spread = ((c.max - c.min) as f32 * deviation).round();
                        let pos = (spread * (r() * 2.0 - 1.0) + c.mid as f32).round() as i32;
                        ed.looks[i].colours.insert(c.name.clone(), c.colour_at(pos.clamp(c.min, c.max)));
                    }
                }
                if !all
                    && ed.tab == Tab::Body
                    && let Some(&id) = ed.chars.get(i)
                {
                    // F021063: the idle stance by personality (brave "idle_stand_guard",
                    // fearful "idle_stand_timid", else "idle_stand_normal")
                    ed.looks[i].idle = match game.sim.folk[id].personality {
                        9 => "idle_stand_guard",
                        10 => "idle_stand_timid",
                        _ => IDLE_DEFAULT,
                    }
                    .to_string();
                }
                // "Posture" kept (F021095 / F021102)
                if let Some(p) = posture {
                    ed.looks[i].values.insert("Posture".into(), p);
                }
                ed.rebuild = true;
                ed.refresh_rows = true;
            }
            // EXPORT: the look saved under the character's name
            "ExportButton" => {
                let l = ed.looks[i].clone();
                let lists = ed.lists(&game);
                let saved = SavedLook {
                    name: l.name.clone(),
                    race: ed.races.get(l.race).and_then(|g| g.subs.get(l.sub)).cloned().unwrap_or_default(),
                    female: l.female,
                    hair: l.hair.and_then(|k| lists.hairs.get(k)).map(|h| h.0.clone()),
                    beard: l.beard.and_then(|k| lists.beards.get(k)).map(|h| h.0.clone()),
                    values: l.values.clone(),
                    head: lists.heads.get(l.head).map(|h| h.0.clone()),
                    colours: l.colours.clone(),
                    idle: Some(l.idle.clone()),
                };
                let file: String = l.name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
                let path = looks_dir().join(format!("{}.ron", if file.trim().is_empty() { "character" } else { file.trim() }));
                let ok = std::fs::create_dir_all(looks_dir()).is_ok() && ron::ser::to_string_pretty(&saved, Default::default()).ok().is_some_and(|t| std::fs::write(&path, t).is_ok());
                eprintln!("editor: exported {} to {} ({ok})", l.name, path.display());
                continue;
            }
            // IMPORT: the next saved look (its race and gender only where they may change)
            "ImportButton" => {
                let files = saved_looks();
                if files.is_empty() {
                    continue;
                }
                let path = &files[ed.import_next % files.len()];
                ed.import_next += 1;
                let Some(saved) = std::fs::read_to_string(path).ok().and_then(|t| ron::from_str::<SavedLook>(&t).ok()) else { continue };
                if !ed.locked
                    && let Some((r, sub)) = ed.races.iter().enumerate().find_map(|(k, g)| g.subs.iter().position(|x| *x == saved.race).map(|j| (k, j)))
                {
                    ed.looks[i].race = r;
                    ed.looks[i].sub = sub;
                    ed.looks[i].female = saved.female;
                }
                ed.looks[i].name = saved.name.clone();
                ed.looks[i].values = saved.values.clone();
                ed.looks[i].colours = saved.colours.clone();
                ed.looks[i].idle = saved.idle.clone().unwrap_or_else(|| IDLE_DEFAULT.to_string());
                let lists = ed.lists(&game);
                let at = |v: &[(String, f32)], n: &Option<String>| n.as_ref().and_then(|n| v.iter().position(|x| &x.0 == n));
                ed.looks[i].head = at(&lists.heads, &saved.head).unwrap_or(0);
                ed.looks[i].hair = at(&lists.hairs, &saved.hair);
                ed.looks[i].beard = at(&lists.beards, &saved.beard);
                eprintln!("editor: imported {}", path.display());
                ed.rebuild = true;
                ed.refresh_rows = true;
            }
            // F039462: F021090 without the hair
            "ResetButton" => {
                ed.reset(&game, false);
                ed.rebuild = true;
                ed.refresh_rows = true;
            }
            "ConfirmButton" => {
                // names onto the characters; the game starts
                // each in their clothes again
                ed.clothes = true;
                for (k, &id) in ed.chars.clone().iter().enumerate() {
                    game.sim.folk[id].name = ed.looks[k].name.clone();
                    ed.idx = k;
                    if let Some(spec) = ed.spec(&game) {
                        game.looks.insert(id, spec.clone());
                        game.sim.folk[id].female = Some(spec.female);
                        let race_id = game.sim.data.of_type(kenshi_data::ItemType::Race).find(|r| r.name == spec.race).map(|r| r.string_id.clone());
                game.sim.folk[id].look_race = race_id;
                        game.rebody.push((id, spec));
                    }
                }
                for r in &ed.ui.roots {
                    commands.entity(*r).despawn();
                }
                if let Some(s) = ed.stage {
                    commands.entity(s).despawn();
                }
                if let Some(b) = ed.backdrop.take() {
                    commands.entity(b).despawn();
                }
                hdr.plain = false;
                commands.queue(|w: &mut World| {
                    if let Some(mut l) = w.get_resource_mut::<kenshi_render::light_buffer::SharedLight>() {
                        l.editor = false;
                    }
                });
                if let Some(old) = ed.saved_fog.take() {
                    commands.queue(move |w: &mut World| {
                        let mut q = w.query::<&mut DistanceFog>();
                        for mut f in q.iter_mut(w) {
                            *f = old.clone();
                        }
                    });
                }
                game.stage = None;
                // the camera back on the squad where they stand
                if let Some(&id) = ed.chars.first() {
                    game.focus = Vec3::from(game.sim.folk[id].mover.position_units()) - game.zone.origin;
                }
                game.paused = false;
                // the game camera as it was before the editor (F039441 turns the editor's own
                // camera nodes, never the CameraClass): at a new game F041481's 150 back, 30
                // degrees down, unturned
                let (dist, pitch, yaw) = ed.saved_cam.unwrap_or((super::ZOOM_START, super::PITCH_START, super::YAW_START));
                game.dist = dist;
                game.pitch = pitch;
                game.yaw = yaw;
                commands.remove_resource::<Editor>();
                return;
            }
            _ => continue,
        }
        changed = true;
    }
    if let Some(to) = scroll_to {
        ed.scroll = to.clamp(0.0, ed.max_scroll);
        if let Some(l) = ed.list {
            let top = -ed.scroll * ed.row_h;
            commands.queue(move |w: &mut World| {
                if let Some(mut n) = w.get_mut::<Node>(l) {
                    n.top = Val::Px(top);
                }
            });
        }
    }
    if ed.rebuild {
        ed.rebuild = false;
        if let (Some(spec), Some(&id)) = (ed.spec(&game), ed.chars.get(ed.idx)) {
            game.looks.insert(id, spec.clone());
            game.sim.folk[id].female = Some(spec.female);
            let race_id = game.sim.data.of_type(kenshi_data::ItemType::Race).find(|r| r.name == spec.race).map(|r| r.string_id.clone());
                game.sim.folk[id].look_race = race_id;
            game.rebody.push((id, spec));
        }
        changed = true;
    }
    if ed.refresh_rows {
        ed.refresh_rows = false;
        let ed = &mut *ed;
        rows(&mut commands, ed, &game, &gui.0, &assets, &sizes);
        changed = true;
    }
    if changed {
        sync_body(&ed, &mut game);
        texts(&mut commands, &ed, &game);
    }
    // the character being made on the editor's stage (F039470, F039441): Kenshi's editor
    // platform 3000 below where the camera was, the character on it facing the camera; the
    // camera free to turn (middle mouse) and zoom within reach of them
    if let Some(&id) = ed.chars.get(ed.idx) {
        if ed.stage_at.is_none() {
            let at = Vec3::from(game.sim.folk[id].mover.position_units()) - game.zone.origin;
            // F039441 stages it at the height -3000, under the world, where Kenshi draws its sandy
            // ground; (stand-in) here it stands as far above the ground instead, on its own sand
            // floor, the world's underside and shadow not over it
            let floor = game.ground(at.x, at.z) + STAGE_HEIGHT;
            if std::env::var("KENSHI_EDITOR_DEBUG").is_ok() {
                eprintln!("editor: stage at {:.0} {floor:.0} {:.0} (origin {:.0}, ground {:.0})", at.x, at.z, game.zone.origin, game.ground(at.x, at.z));
            }
            ed.stage_at = Some(Vec3::new(at.x, floor, at.z));
            if let Some(stage) = ed.stage_at {
                ed.stage = Some(spawn_stage(&mut commands, &game, &assets, &mut meshes, &mut objects, &mut look, stage));
                // Kenshi's editor workspace (Kenshi_Character_Editor, F039474): the background
                // picture behind the stage, the scene drawn without the HDR chain, the post
                // effects or the world's fog (Character_Editor's simple lighting has none); the
                // background drawn as it is (Basic_Texture_FP: unlit, untinted)
                if let Some((cam, _)) = cams.iter().next() {
                    let quad = commands
                        .spawn((
                            Mesh3d(meshes.add(Rectangle::new(1.0, 1.0))),
                            MeshMaterial3d(standard.add(StandardMaterial {
                                base_color_texture: Some(assets.load_builder().with_settings(|s: &mut bevy::image::ImageLoaderSettings| s.is_srgb = false).load(BACKGROUND)),
                                unlit: true,
                                fog_enabled: false,
                                ..default()
                            })),
                            bevy::light::NotShadowCaster,
                            bevy::light::NotShadowReceiver,
                            Transform::from_xyz(0.0, 0.0, -BACKGROUND_DIST),
                        ))
                        .id();
                    commands.entity(cam).add_child(quad);
                    ed.backdrop = Some(quad);
                }
                hdr.plain = true;
                // its lighting (F039474's workspace: Character_Editor's CharacterEditorLighting,
                // kenshi_lighting rtt_light)
                commands.queue(|w: &mut World| {
                    if let Some(mut l) = w.get_resource_mut::<kenshi_render::light_buffer::SharedLight>() {
                        l.editor = true;
                    }
                });
                commands.queue(|w: &mut World| {
                    let mut q = w.query::<&mut DistanceFog>();
                    let mut old = None;
                    for mut f in q.iter_mut(w) {
                        old.get_or_insert_with(|| f.clone());
                        *f = DistanceFog { falloff: FogFalloff::Linear { start: 1.0e9, end: 2.0e9 }, ..default() };
                    }
                    if let Some(mut ed) = w.get_resource_mut::<Editor>() {
                        ed.saved_fog = old;
                    }
                });
            }
        }
        let stage = ed.stage_at.unwrap_or_default();
        game.stage = Some((id, stage));
        // the background filling the view (Character_Editor's render_quad)
        if let (Some(b), Some((_, Projection::Perspective(p)))) = (ed.backdrop, cams.iter().next())
            && let Ok(mut t) = bodies.get_mut(b)
        {
            let h = 2.0 * BACKGROUND_DIST * (p.fov * 0.5).tan();
            t.scale = Vec3::new(h * p.aspect_ratio, h, 1.0);
        }
        if std::env::var("KENSHI_EDITOR_DEBUG").is_ok()
            && let Some(t) = game.bodies.get(id).and_then(|&b| bodies.get(b).ok())
        {
            eprintln!("editor: body of {id} at {:.1} scale {:.2} (stage {stage:.1})", t.translation, t.scale);
        }
        // the editor camera (F039442, F039441 / F039435): a pivot node turned by pitch then
        // yaw, the camera on it at (-3, 0, -30) + its direction x the zoom (so 30 x (1 + zoom /
        // 30.15) before the pivot, a tenth of that to its side); the BODY tab's whole-body mode
        // (F039456: FACE and HAIR the head's) with its pivot 12 over the stage's root (where they
        // stand: charedit_root_node, F039470, 12 under it) and pitch 0.15 pi, zoom 0 (-9..7,
        // pitch 0.025 pi..0.2 pi, F039433); the head's with its pivot at the "Bip01 Head" bone's
        // height over their feet (- 12 + 12), level, zoom -21 (-23..-17, pitch -0.1 pi..0.25 pi);
        // the yaw 0. The camera put back (F039435 with the angles) when the mode or the
        // character changes (F039438). (assumption) The bone's height in the skeleton's space
        // (its derived position) and their body's +0x2c8 - +0x2cc (unknown) 0.
        let whole = ed.tab == Tab::Body;
        let pi = std::f32::consts::PI;
        let fwd = |zoom: f32| 30.0 * (1.0 + zoom / 30.15);
        let (zmin, zmax, zoom0, pmin, pmax, pitch0) = if whole { (-9.0, 7.0, 0.0, 0.025 * pi, 0.2 * pi, 0.15 * pi) } else { (-23.0, -17.0, -21.0, -0.1 * pi, 0.25 * pi, 0.0) };
        if ed.framed != Some(id) || ed.whole != Some(whole) {
            if ed.framed.is_none() {
                ed.saved_cam = Some((game.dist, game.pitch, game.yaw));
            }
            ed.framed = Some(id);
            ed.whole = Some(whole);
            game.dist = fwd(zoom0);
            game.pitch = pitch0;
            game.yaw = 0.0;
            // the character turned to face the camera
            let (s, c) = game.yaw.sin_cos();
            game.sim.folk[id].facing = [s, 0.0, c];
            if let Some(mut t) = game.bodies.get(id).and_then(|&b| bodies.get_mut(b).ok()) {
                t.rotation = Quat::from_rotation_y(game.yaw);
            }
        }
        game.dist = game.dist.clamp(fwd(zmin), fwd(zmax));
        game.pitch = game.pitch.clamp(pmin, pmax);
        let head = game
            .bodies
            .get(id)
            .and_then(|&b| anims.get(b).ok())
            .and_then(|a| a.rig.names.iter().position(|n| n == "Bip01 Head").and_then(|k| a.joints.get(k)))
            .and_then(|&j| globals.get(j).ok())
            .map(|g| g.translation().y - stage.y);
        let height = if whole { 12.0 } else { head.unwrap_or(17.0) };
        let (s, c) = game.yaw.sin_cos();
        game.focus = stage + Vec3::Y * height + Vec3::new(c, 0.0, -s) * (game.dist * 0.1);
        if std::env::var("KENSHI_EDITOR_DEBUG").is_ok() {
            eprintln!("editor: camera {} pivot {height:.1} (head {head:?}) dist {:.1} pitch {:.2}", if whole { "body" } else { "head" }, game.dist, game.pitch);
        }
    }
}

/// F039441: the editor's stage 3000 from the world's ground (Kenshi's below it, here above).
const STAGE_HEIGHT: f32 = 3000.0;
/// charedit.compositor: CharacterEditorBackground, the picture Character_Editor draws over the
/// whole view before the characters (render_quad, depth off), shown as it is (Basic_Texture_FP).
const BACKGROUND: &str = "data/gui/gfx/SandyGround.dds";
/// (stand-in for a quad drawn behind everything, depth off) the picture's quad this far before
/// the camera: past the stage (the camera within 70 of it), in front of the world 3000 below
/// and the sky, which it hides.
const BACKGROUND_DIST: f32 = 600.0;
/// BUILDING_PART "character_editor_platform_part" (F039470): the platform the characters stand on.
const PLATFORM: &str = "5370-platform_otto.mod";

/// The stage: the platform part's meshes, turned so its front faces the camera's first side.
fn spawn_stage(
    commands: &mut Commands,
    game: &Game,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    objects: &mut Assets<kenshi_render::object_material::KenshiObjectMaterial>,
    look: &mut kenshi_render::terrain_material::TerrainLook,
    at: Vec3,
) -> Entity {
    let root = commands.spawn((Transform::from_translation(at).with_rotation(Quat::from_rotation_y(std::f32::consts::PI)), Visibility::default())).id();
    // (no floor: Kenshi's editor shows its background picture under the platform)
    let Some(r) = game.sim.data.get(PLATFORM) else { return root };
    let mat = r.refs("material").first().and_then(|(sid, _)| game.sim.data.get(sid));
    let o = kenshi_render::object_material::ObjectLook::from_record(mat, |f| game.res.find(f)).for_building();
    let Some(file) = r.files.get("phs or mesh").and_then(|f| game.res.find(f)) else { return root };
    let Ok(mesh) = kenshi_io::ogre_mesh::read(&game.root.join(&file)) else { return root };
    let origin = game.zone.origin;
    let ground = look.ground_colour(at.x + origin.x, at.z + origin.z);
    for (_, m) in kenshi_render::to_bevy(&mesh) {
        if std::env::var("KENSHI_EDITOR_DEBUG").is_ok()
            && let Some(a) = bevy::camera::primitives::MeshAabb::compute_aabb(&m)
        {
            eprintln!("editor: platform mesh {:?} .. {:?}", a.min(), a.max());
        }
        let colours = m.attribute(Mesh::ATTRIBUTE_COLOR).is_some();
        let h = objects.add(look.object(assets, &o, origin, colours, ground));
        let e = commands.spawn((Mesh3d(meshes.add(m)), MeshMaterial3d(h), Transform::default())).id();
        commands.entity(root).add_child(e);
    }
    root
}



/// (testing) KENSHI_EDITOR_TYPE="frame@text": that many frames after the editor opens, its name
/// box is clicked into (as a click does: its text kept) and `text` typed (key presses, as the
/// keyboard sends them; each '<' a Backspace).
pub fn type_script(
    mut frames: Local<u32>,
    ed: Option<Res<Editor>>,
    mut boxes: Query<&mut kenshi_gui::EditText>,
    windows: Query<Entity, With<Window>>,
    mut keys: MessageWriter<bevy::input::keyboard::KeyboardInput>,
) {
    use bevy::input::ButtonState;
    use bevy::input::keyboard::{Key, KeyboardInput};
    let Some(ed) = ed else { return };
    let Ok(v) = std::env::var("KENSHI_EDITOR_TYPE") else { return };
    let Some((at, text)) = v.split_once('@') else { return };
    *frames += 1;
    if at.parse::<u32>().ok() != Some(*frames) {
        return;
    }
    let (Some(name), Ok(window)) = (ed.ui.get("NameText"), windows.single()) else { return };
    if let Ok(mut t) = boxes.get_mut(name) {
        t.focused = true;
    }
    for c in text.chars() {
        let s: bevy::platform::prelude::String = c.to_string();
        let back = c == '<';
        keys.write(KeyboardInput {
            key_code: if back { KeyCode::Backspace } else { KeyCode::KeyA },
            logical_key: if back { Key::Backspace } else { Key::Character(s.clone().into()) },
            state: ButtonState::Pressed,
            text: (!back).then(|| s.into()),
            repeat: false,
            window,
        });
    }
}
