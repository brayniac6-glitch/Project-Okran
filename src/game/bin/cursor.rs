//! The mouse pointer by what it is over (F042089, PlayerInterface's setMouseMode): Kenshi's own
//! pointers (data/gui/pointer/kenshi_pointers.xml, their images in kenshi_images.xml) put on the
//! window as the cursor. `Pointer::mode` is F042089's mode; `hover` (kenshi.rs) sets it each
//! frame from what a right click there would do.
use bevy::prelude::*;
use bevy::window::{CursorIcon, CustomCursor, CustomCursorImage, PrimaryWindow};
use kenshi_gui::GuiRes;
use std::collections::HashMap;

/// @fn F042089
///
/// The modes and the pointer each sets: 0 "arrow" (the default; "invisible" while
/// 0x1421334d2 is set), 1 "med", 2 "search", 3 "lift", 4 "pick_item", 5 "attk", 7 "talk", 8 and
/// 10 "s_talk", 9 "use", 11 "build", 12 "door", 13 "door_escape", 14 "lock", 15 "lockpick", 16
/// "house", 17 "green", 18 "mine", 19 "spanner", 20 "light", 21 "steal", 22 "hand", 23
/// "invalidmove", 24 "scavenge", 25 "knockout"; 6 and any other leave the pointer as it was.
/// Whatever the mode, the "invisible" pointer while the camera is turned with the mouse (the
/// object at 0x142133310's +0xbf, F042089's first test; `Pointer::hidden`). (not ported) The
/// arrow's "invisible" while 0x1421334d2 is set (its setter not found).
pub const MODES: [(u8, &str); 25] = [
    (0, "arrow"),
    (1, "med"),
    (2, "search"),
    (3, "lift"),
    (4, "pick_item"),
    (5, "attk"),
    (7, "talk"),
    (8, "s_talk"),
    (9, "use"),
    (10, "s_talk"),
    (11, "build"),
    (12, "door"),
    (13, "door_escape"),
    (14, "lock"),
    (15, "lockpick"),
    (16, "house"),
    (17, "green"),
    (18, "mine"),
    (19, "spanner"),
    (20, "light"),
    (21, "steal"),
    (22, "hand"),
    (23, "invalidmove"),
    (24, "scavenge"),
    (25, "knockout"),
];

pub const ARROW: u8 = 0;
pub const MED: u8 = 1;
pub const SEARCH: u8 = 2;
pub const LIFT: u8 = 3;
pub const PICK_ITEM: u8 = 4;
pub const ATTACK: u8 = 5;
pub const TALK: u8 = 7;
pub const S_TALK: u8 = 8;
pub const USE: u8 = 9;
pub const BUILD: u8 = 11;
pub const DOOR: u8 = 12;
pub const DOOR_ESCAPE: u8 = 13;
pub const LOCK: u8 = 14;
pub const LOCKPICK: u8 = 15;
pub const GREEN: u8 = 17;
pub const MINE: u8 = 18;
pub const SPANNER: u8 = 19;
pub const LIGHT: u8 = 20;
pub const STEAL: u8 = 21;
pub const HAND: u8 = 22;
pub const INVALID_MOVE: u8 = 23;
pub const SCAVENGE: u8 = 24;
pub const KNOCKOUT: u8 = 25;
/// Not one of F042089's modes: the "invisible" pointer it puts up while the camera turns.
const INVISIBLE: u8 = 0xff;

/// The pointer wanted (F042089's mode, +0x38), whether it is hidden (the camera turning with
/// the mouse), and the one on the window.
#[derive(Resource, Default)]
pub struct Pointer {
    pub mode: u8,
    pub hidden: bool,
    shown: Option<u8>,
    icons: HashMap<u8, Option<CursorIcon>>,
}

/// What F045582 (the player interface's handler for the character under the mouse) reads of
/// that character and of the player's selected character nearest it (F045532, "sel").
#[derive(Debug, Clone, Default)]
pub struct CharFacts {
    /// Carried (+0x3d4) by someone not the player's (F044443): the handler does nothing.
    pub carried_by_other: bool,
    /// F044573: one the player's side has to fight.
    pub hostile: bool,
    /// Down or dead (vtable 0x30), or its stance past 2 (vtable 0x368).
    pub down: bool,
    /// Dead (F040010).
    pub dead: bool,
    /// One of the player's (F044443).
    pub player: bool,
    /// Carried (+0x3d4).
    pub carried: bool,
    /// It is the selected one itself.
    pub is_sel: bool,
    /// The selected one sneaking (F039177).
    pub sneaking: bool,
    /// An animal (vtable 0x248).
    pub animal: bool,
    /// In a fight (F033833 with its flag).
    pub in_combat: bool,
    /// A diplomat (F044534 without its biome test: NPC class 5).
    pub vip: bool,
    /// F040895: its dialogue has something to say (+0xc8, or an EV_PLAYER_TALK_TO_ME dialogue
    /// that would open, F040894).
    pub can_talk: bool,
    /// F040896: as F040895, for a slave (F039148 1).
    pub talk_ready: bool,
    /// Its dialogue's +0xc8 set: "s_talk" rather than "talk".
    pub special_talk: bool,
    /// Character +0x2f8: 1 in a bed, 2 in a cage.
    pub place: i32,
    /// The selected one hostile to it (vtable 0x3e8).
    pub sel_hostile: bool,
    /// It counts the selected one an ally (vtable 0x3f0).
    pub ally: bool,
    /// Its first aid need, flesh and robotic (F040406 with 0 and 1).
    pub aid: (f32, f32),
    /// Its NPC class (CharacterTypeEnum, the state object's +0xdc).
    pub npc_class: i32,
}

/// @fn F045582
///
/// The pointer over a character (the handler's mode, its orders left out; the interface's
/// +0x268 and +0x2f1 taken as unset). Its 0.01 for first aid is 0x141682ad8.
/// (stand-in) The carried one's +0x2e0 +0x7a (one of the player's down, not carried, not the
/// selected one) taken as set, and the platoon's +0x1d0 (a down one's to search) as unset.
pub fn character_mode(c: &CharFacts) -> u8 {
    if c.carried_by_other {
        return ARROW;
    }
    let talk = if c.special_talk { S_TALK } else { TALK };
    if c.hostile {
        if c.down {
            return SEARCH;
        }
        if !c.sneaking || c.animal {
            if c.in_combat || (!c.vip && !c.talk_ready) || !c.can_talk {
                return if c.place != 2 { ATTACK } else { SEARCH };
            }
            return talk;
        }
        if c.place == 1 && !c.sel_hostile {
            return SCAVENGE;
        }
        return KNOCKOUT;
    }
    if c.player {
        if c.dead {
            return SEARCH;
        }
        if 0.01 < c.aid.0 || 0.01 < c.aid.1 {
            return MED;
        }
        if !c.down || (!c.carried && c.is_sel) {
            return ARROW;
        }
        return LIFT;
    }
    let mode = if c.ally { GREEN } else { ARROW };
    if !c.down {
        if !c.sneaking || c.animal {
            return if c.can_talk { talk } else { mode };
        }
        if c.place == 2 {
            return LOCKPICK;
        }
        if c.place == 1 && !c.sel_hostile {
            return SCAVENGE;
        }
        return KNOCKOUT;
    }
    // a bandit's or a slave's body is searched; anyone else's scavenged
    if matches!(c.npc_class, 6 | 8) { SEARCH } else { SCAVENGE }
}

/// @fn F045583
///
/// The pointer over an item lying about: "pick_item", or "steal" when it is someone's (its
/// owner, vtable 0x2a8, a character not the player's whose platoon's +0x1d0 is unset).
pub fn item_mode(others: bool) -> u8 {
    if others { STEAL } else { PICK_ITEM }
}

/// @fn F037679
///
/// A door's own pointer (DoorStuff, vtable 0x410): a broken one (vtable 0x308) "spanner"; the
/// player's (its platoon's +0x250) "lock" when locked, else "door"; another's "lockpick" when
/// locked, else "door". (Its health share's test against -1.07e8 never passes.)
pub fn door_mode(broken: bool, players: bool, locked: bool) -> u8 {
    if broken {
        SPANNER
    } else if locked {
        if players { LOCK } else { LOCKPICK }
    } else {
        DOOR
    }
}

/// @fn F037673
///
/// The own pointer of a storage, research bench, turret or useable thing (vtable 0x410), by
/// its BuildingFunction `function`: a table (16) none; the player's "use"; one with an
/// inventory "lockpick" when locked, else "scavenge"; a cage (8) "lockpick" when locked, else
/// "door_escape"; else "use".
pub fn useable_mode(function: i32, players: bool, inventory: bool, locked: bool) -> u8 {
    if function == 16 {
        ARROW
    } else if players {
        USE
    } else if inventory {
        if locked { LOCKPICK } else { SCAVENGE }
    } else if function == 8 {
        if locked { LOCKPICK } else { DOOR_ESCAPE }
    } else {
        USE
    }
}

/// @fn F037649
///
/// A production building's own pointer (vtable 0x410: production, farm, furnace, crafting,
/// generators, torture, rain collector): a mine (BF_MINE 1, BF_MINE_NATURAL 27) "mine", else
/// "use".
pub fn production_mode(function: i32) -> u8 {
    if function == 1 || function == 27 { MINE } else { USE }
}

/// A pointer's cursor as MyGUI's PointerManager draws it (ResourceImageSetPointer): its image
/// set's first frame of Kenshi_UI.png (none of Kenshi's pointers is animated: one frame each)
/// stretched to its "Size" (pick_item's 32 x 32 to 35 x 35, lift's 34 x 30 to 35 x 35, hand's
/// 33 x 35 to 32 x 32), the hot spot its "Point" in that size. None until the texture is loaded.
/// (assumption: the software pointer, unscaled by the UI scale)
fn icon(gui: &kenshi_gui::Gui, assets: &AssetServer, images: &mut Assets<Image>, name: &str) -> Option<Option<CursorIcon>> {
    let Some(p) = gui.pointers.get(name) else { return Some(None) };
    let Some((_, g)) = gui.images.get(&p.resource).and_then(|v| v.first()) else { return Some(None) };
    let Some((_, at)) = g.frames.first() else { return Some(None) };
    let handle: Handle<Image> = assets.load(g.texture.clone());
    let src = images.get(&handle)?;
    let (sw, sh) = (src.width() as i64, src.height() as i64);
    let data = src.data.as_ref()?;
    if data.len() < (sw * sh * 4) as usize {
        return Some(None);
    }
    let (w, h) = (g.size[0].max(1.0), g.size[1].max(1.0));
    let (dw, dh) = (if p.size[0] > 0.0 { p.size[0] } else { w }, if p.size[1] > 0.0 { p.size[1] } else { h });
    let (dw, dh) = (dw.round().max(1.0) as u32, dh.round().max(1.0) as u32);
    // bilinear, as the pointer's quad is drawn
    let px = |x: i64, y: i64, k: usize| {
        let x = x.clamp(at[0] as i64, (at[0] + w) as i64 - 1).clamp(0, sw - 1);
        let y = y.clamp(at[1] as i64, (at[1] + h) as i64 - 1).clamp(0, sh - 1);
        data[((y * sw + x) * 4) as usize + k] as f32
    };
    let mut out = Vec::with_capacity((dw * dh * 4) as usize);
    for y in 0..dh {
        for x in 0..dw {
            let fx = at[0] + (x as f32 + 0.5) * w / dw as f32 - 0.5;
            let fy = at[1] + (y as f32 + 0.5) * h / dh as f32 - 0.5;
            let (x0, y0) = (fx.floor() as i64, fy.floor() as i64);
            let (tx, ty) = (fx - fx.floor(), fy - fy.floor());
            for k in 0..4 {
                let a = px(x0, y0, k) * (1.0 - tx) + px(x0 + 1, y0, k) * tx;
                let b = px(x0, y0 + 1, k) * (1.0 - tx) + px(x0 + 1, y0 + 1, k) * tx;
                out.push((a * (1.0 - ty) + b * ty).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    let img = Image::new(
        bevy::render::render_resource::Extent3d { width: dw, height: dh, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        out.clone(),
        src.texture_descriptor.format,
        bevy::asset::RenderAssetUsages::default(),
    );
    let hot = (p.point[0].clamp(0.0, dw as f32 - 1.0) as u16, p.point[1].clamp(0.0, dh as f32 - 1.0) as u16);
    // test hook: KENSHI_POINTER_SAVE=<dir> writes each cursor made, as given to the window, as
    // raw RGBA "<name>_<w>x<h>_<hot x>_<hot y>.rgba"
    if let Ok(dir) = std::env::var("KENSHI_POINTER_SAVE") {
        let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{name}_{dw}x{dh}_{}_{}.rgba", hot.0, hot.1)), &out);
    }
    Some(Some(CursorIcon::Custom(CustomCursor::Image(CustomCursorImage { handle: images.add(img), hotspot: hot, ..default() }))))
}

/// The window's cursor follows `Pointer::mode` (an unknown mode leaves it as it is, as F042089
/// does).
pub fn apply(
    mut commands: Commands,
    mut ptr: ResMut<Pointer>,
    gui: Option<Res<GuiRes>>,
    assets: Res<AssetServer>,
    windows: Query<Entity, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(gui) = gui else { return };
    let Ok(win) = windows.single() else { return };
    let mode = if ptr.hidden { INVISIBLE } else { ptr.mode };
    if ptr.shown == Some(mode) {
        return;
    }
    let Some(name) = MODES.iter().find(|(m, _)| *m == mode).map(|(_, n)| *n).or((mode == INVISIBLE).then_some("invisible")) else { return };
    if !ptr.icons.contains_key(&mode) {
        // the texture not loaded yet: again next frame
        let Some(made) = icon(&gui.0, &assets, &mut images, name) else { return };
        ptr.icons.insert(mode, made);
    }
    let made = ptr.icons.get(&mode).cloned().flatten();
    if let Some(c) = made {
        commands.entity(win).insert(c);
    }
    ptr.shown = Some(mode);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_names() {
        let name = |m: u8| MODES.iter().find(|(k, _)| *k == m).map(|(_, n)| *n);
        assert_eq!(name(HAND), Some("hand"));
        assert_eq!(name(INVALID_MOVE), Some("invalidmove"));
        assert_eq!(name(SCAVENGE), Some("scavenge"));
        assert_eq!(name(KNOCKOUT), Some("knockout"));
    }

    #[test]
    fn character_pointers() {
        let base = CharFacts::default();
        // a neutral with something to say; one with nothing, an ally of the selected one
        assert_eq!(character_mode(&CharFacts { can_talk: true, ..base.clone() }), TALK);
        assert_eq!(character_mode(&CharFacts { can_talk: true, special_talk: true, ..base.clone() }), S_TALK);
        assert_eq!(character_mode(&CharFacts { ally: true, ..base.clone() }), GREEN);
        assert_eq!(character_mode(&base), ARROW);
        // sneaking up on someone: knocked out; in a cage, its lock picked
        let sneak = CharFacts { sneaking: true, ..base.clone() };
        assert_eq!(character_mode(&sneak), KNOCKOUT);
        assert_eq!(character_mode(&CharFacts { place: 2, ..sneak.clone() }), LOCKPICK);
        assert_eq!(character_mode(&CharFacts { place: 1, ..sneak.clone() }), SCAVENGE);
        assert_eq!(character_mode(&CharFacts { animal: true, ..sneak.clone() }), ARROW);
        // an enemy: attacked, its body searched; a diplomat with something to say talked to
        let foe = CharFacts { hostile: true, ..base.clone() };
        assert_eq!(character_mode(&foe), ATTACK);
        assert_eq!(character_mode(&CharFacts { down: true, ..foe.clone() }), SEARCH);
        assert_eq!(character_mode(&CharFacts { vip: true, can_talk: true, ..foe.clone() }), TALK);
        assert_eq!(character_mode(&CharFacts { vip: true, can_talk: true, in_combat: true, ..foe.clone() }), ATTACK);
        assert_eq!(character_mode(&CharFacts { sneaking: true, ..foe.clone() }), KNOCKOUT);
        // a neutral down: a bandit's searched, a civilian's scavenged
        assert_eq!(character_mode(&CharFacts { down: true, npc_class: 8, ..base.clone() }), SEARCH);
        assert_eq!(character_mode(&CharFacts { down: true, npc_class: 4, ..base.clone() }), SCAVENGE);
        // the player's own: bleeding "med", down "lift", dead "search", well nothing
        let mine = CharFacts { player: true, ..base.clone() };
        assert_eq!(character_mode(&mine), ARROW);
        assert_eq!(character_mode(&CharFacts { aid: (0.5, 0.0), ..mine.clone() }), MED);
        assert_eq!(character_mode(&CharFacts { down: true, ..mine.clone() }), LIFT);
        assert_eq!(character_mode(&CharFacts { down: true, is_sel: true, ..mine.clone() }), ARROW);
        assert_eq!(character_mode(&CharFacts { down: true, dead: true, ..mine.clone() }), SEARCH);
        assert_eq!(character_mode(&CharFacts { carried_by_other: true, ..mine }), ARROW);
    }

    #[test]
    fn building_pointers() {
        assert_eq!(door_mode(false, true, true), LOCK);
        assert_eq!(door_mode(false, false, true), LOCKPICK);
        assert_eq!(door_mode(false, false, false), DOOR);
        assert_eq!(door_mode(true, false, true), SPANNER);
        assert_eq!(useable_mode(13, false, true, false), SCAVENGE);
        assert_eq!(useable_mode(13, true, true, false), USE);
        assert_eq!(useable_mode(8, false, false, false), DOOR_ESCAPE);
        assert_eq!(useable_mode(8, false, false, true), LOCKPICK);
        assert_eq!(useable_mode(16, true, false, false), ARROW);
        assert_eq!(production_mode(27), MINE);
        assert_eq!(production_mode(4), USE);
        assert_eq!(item_mode(true), STEAL);
    }
}
