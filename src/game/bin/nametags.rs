//! Name tags over heads (Kenshi_CharacterNamePanel.layout, F042118 makes it, F042119 fills it).
//!
//! A name tag: the character's name in the panel's NameText (Kenshi_TextboxStandardText_Large,
//! shadowed), coloured "NameTagSelected" (#ffffff) for the selected, "NameTagUnselected"
//! (#b3b3b3) otherwise (kenshi_colours.xml); its StealthImage shown while sneaking.
//! Only the player's characters have one (CharacterNameTag, F042138, is made only for one of
//! the player's: F040027 on F044443, F039228 on its platoon's +0x250; the panel's layout is
//! loaded nowhere else, F042118): no name shows over anyone else, hovered or not. The options'
//! "Show character names" off, the tags keep their stealth eye but not their name (F039228 /
//! F042059: the panel's name flag, F042119). (assumption) The tag sits 22 units over the feet.
//! (The mouse pointer: `cursor`.)
use super::{Game, MainCam};
use bevy::prelude::*;
use kenshi_gui::{Built, GuiRes, SetCaption, SetVisible};
use std::collections::HashMap;

#[derive(Resource, Default)]
pub struct NameTags {
    tags: HashMap<usize, Built>,
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    mut tags: ResMut<NameTags>,
    game: Res<Game>,
    gui: Res<GuiRes>,
    assets: Res<AssetServer>,
    windows: Query<&Window>,
    cams: Query<(&Camera, &GlobalTransform), MainCam>,
    mut nodes: Query<&mut Node>,
    mut colours: Query<&mut TextColor>,
    captions: Query<&kenshi_gui::ui::Caption>,
    (children, mut images): (Query<&Children>, Query<&mut ImageNode>),
    (speech, settings, hud): (Option<Res<super::speech_ui::Speech>>, Option<Res<super::options_ui::Settings>>, Option<Res<super::hud_ui::Hud>>),
) {
    let show_names = settings.as_ref().is_none_or(|s| s.on("Show names"));
    // F042062: the main panel hidden ("Toggle main gui"), the player's tags go with it while
    // names are shown
    let gui_hidden = show_names && hud.as_ref().is_some_and(|h| h.is_hidden());
    let (Ok(win), Ok((cam, at))) = (windows.single(), cams.single()) else { return };
    let size = [win.width(), win.height()];
    // the tags wanted: the player's people standing
    let origin = game.zone.origin;
    let want: Vec<usize> = game.sim.folk.iter().filter(|p| !gui_hidden && p.player && !p.dead && !p.away && p.carried_by.is_none()).map(|p| p.id).collect();
    tags.tags.retain(|id, b| {
        let keep = want.contains(id);
        if !keep {
            for r in &b.roots {
                commands.entity(*r).despawn();
            }
        }
        keep
    });
    for &id in &want {
        let p = &game.sim.folk[id];
        let b = tags.tags.entry(id).or_insert_with(|| {
            let defs = gui.0.layout("Kenshi_CharacterNamePanel.layout");
            let b = kenshi_gui::ui::spawn(&mut commands, &gui.0, &assets, &defs, None, size);
            for r in &b.roots {
                commands.entity(*r).insert(GlobalZIndex(5));
            }
            b
        });
        let name = if p.name.is_empty() { game.sim.display_name(id) } else { p.name.clone() };
        if let Some(e) = b.get("NameText") {
            commands.queue(SetVisible(e, show_names));
            let selected = game.selected.contains(&id);
            // F042119: the selected's name in brackets ("[" name "]"), the others' as it is
            commands.queue(SetCaption(e, if selected { format!("[{name}]") } else { name }));
            let c = if selected { Color::WHITE } else { Color::srgb(0.702, 0.702, 0.702) };
            // the caption's text entity is the widget's child: colour it there
            if let Ok(cap) = captions.get(e)
                && let Ok(mut t) = colours.get_mut(cap.0)
                && t.0 != c
            {
                t.0 = c;
            }
        }
        // sneaking (F042119): the eye coloured by who sees them (kenshi_colours.xml's
        // NameTagStealthHidden / AlmostSeen / Seen) and the light they are in (F042054: frame
        // (1 - light) x 6 of the LightLevel group, sun to moon)
        let state = game.sim.stealth_state(id);
        if std::env::var("KENSHI_SNEAK_DEBUG").is_ok() && p.player {
            let kids = b.get("StealthImage").map(|e| children.get(e).map(|c| c.len()).unwrap_or(0));
            eprintln!("nametag {id}: sneaking {} state {state} eye widget {:?} children {kids:?}", p.sneaking, b.get("StealthImage"));
        }
        for (name, show) in [("StealthImage", state != 0), ("LightLevelImage", state != 0)] {
            if let Some(e) = b.get(name) {
                commands.queue(SetVisible(e, show));
            }
        }
        if state != 0 {
            let eye = match state {
                1 => Color::srgb_u8(0x40, 0x85, 0xbe),
                2 => Color::srgb_u8(0xbe, 0xb8, 0x40),
                _ => Color::srgb_u8(0xbe, 0x40, 0x4a),
            };
            if let Some(e) = b.get("StealthImage") {
                for c in children.get(e).into_iter().flat_map(|c| c.iter()) {
                    if let Ok(mut img) = images.get_mut(c)
                        && img.color != eye
                    {
                        img.color = eye;
                    }
                }
            }
            let frame = ((1.0 - game.sim.light_on(id)) * 6.0).round().clamp(0.0, 6.0);
            let rect = Rect::new(270.0 + frame * 32.0, 2.0, 302.0 + frame * 32.0, 34.0);
            if let Some(e) = b.get("LightLevelImage") {
                for c in children.get(e).into_iter().flat_map(|c| c.iter()) {
                    if let Ok(mut img) = images.get_mut(c) {
                        if img.rect != Some(rect) {
                            img.rect = Some(rect);
                        }
                        // the layout's colour for it
                        let sun = Color::srgb(0.94152, 0.805549, 0.34137);
                        if img.color != sun {
                            img.color = sun;
                        }
                    }
                }
            }
        }
        // over the head on screen
        let head = Vec3::from(p.mover.position_units()) - origin + Vec3::Y * 22.0;
        let root = b.roots[0];
        if let Ok(mut n) = nodes.get_mut(root) {
            match cam.world_to_viewport(at, head) {
                Ok(v) => {
                    let w = size[0] * 0.105729;
                    let h = size[1] * 0.0296296;
                    n.display = Display::Flex;
                    // over a speech bubble when speaking (speech_ui)
                    let lift = speech.as_ref().and_then(|s| s.lift.get(&id).copied()).unwrap_or(0.0);
                    n.left = Val::Px(v.x - w * 0.5);
                    n.top = Val::Px(v.y - h - lift);
                }
                Err(_) => n.display = Display::None,
            }
        }
    }
}
