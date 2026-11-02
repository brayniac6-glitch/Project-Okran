//! Items on the ground (`kenshi_game::loot`) drawn by their "ground mesh" (else their "mesh",
//! else steel1.mesh: F043900),
//! its appearance material's texture and normal map, where they lie; right-clicked, the
//! selection goes and picks one up.
//! (stand-in) The item's own material settings (shininess, colour tints) are not read.
//! A severed limb (one with a `LimbLook`) is drawn as Kenshi's SeveredLimbItem draws it
//! (F022548): its own "SeveredLimb" character material, its blood mapping in its mesh's vertex
//! colours, its node scaled by its look's scale.

use super::Game;
use bevy::prelude::*;
use kenshi_io::ogre_mesh;
use kenshi_render::character_material::KenshiCharacterMaterial;
use kenshi_render::object_material::KenshiObjectMaterial;
use kenshi_render::terrain_material::TerrainLook;
use kenshi_render::{appearance_material, to_bevy};
use std::collections::HashMap;

#[derive(Resource, Default)]
pub struct GroundItems {
    /// Ground item -> its entity.
    shown: HashMap<u64, Entity>,
    /// Item record -> its meshes and material (None: no mesh found).
    looks: HashMap<String, Option<(Vec<Handle<Mesh>>, Handle<KenshiObjectMaterial>)>>,
    /// Severed limb item record -> its meshes with the blood mapping (F022548), and its
    /// material record's "texture map", "normal map" and "color map".
    limbs: HashMap<String, Option<(Vec<Handle<Mesh>>, [Option<String>; 3])>>,
}

impl GroundItems {
    /// @fn F022548
    ///
    /// A severed limb's meshes (its "ground mesh", else its "mesh") as SeveredLimbItem draws
    /// them: its blood mapping in the vertex colours, its own "SeveredLimb" material from its
    /// look. Unparented entities at the origin; the caller scales their node by the look's
    /// scale.
    #[allow(clippy::too_many_arguments)]
    pub fn limb_parts(
        &mut self,
        game: &Game,
        record: &str,
        limb: &kenshi_char::inventory::LimbLook,
        commands: &mut Commands,
        assets: &AssetServer,
        meshes: &mut Assets<Mesh>,
        look: &mut TerrainLook,
        characters: &mut Assets<KenshiCharacterMaterial>,
        images: &mut Assets<Image>,
    ) -> Vec<Entity> {
        let made = self
            .limbs
            .entry(record.to_string())
            .or_insert_with(|| {
                let data = &game.sim.data;
                let r = data.get(record)?;
                let path = ["ground mesh", "mesh"].iter().filter_map(|k| r.files.get(*k)).find(|p| !p.is_empty()).and_then(|p| game.res.path(p))?;
                let mesh = ogre_mesh::read(&path).ok()?;
                let mat = appearance_material(data, r);
                let maps = ["texture map", "normal map", "color map"].map(|k| mat.and_then(|m| m.files.get(k)).filter(|f| !f.is_empty()).and_then(|f| game.res.find(f)));
                let mut hs: Vec<Mesh> = to_bevy(&mesh).into_iter().map(|(_, m)| m).collect();
                for m in &mut hs {
                    if m.attribute(Mesh::ATTRIBUTE_TANGENT).is_none() {
                        let _ = m.generate_tangents();
                    }
                    let pos = m.attribute(Mesh::ATTRIBUTE_POSITION).and_then(|a| a.as_float3()).map(|a| a.to_vec()).unwrap_or_default();
                    let nor = m.attribute(Mesh::ATTRIBUTE_NORMAL).and_then(|a| a.as_float3()).map(|a| a.to_vec()).unwrap_or_default();
                    if pos.len() == nor.len() {
                        let uv: Vec<[f32; 4]> = pos.iter().zip(&nor).map(|(p, n)| kenshi_render::character_material::severed_limb_blood_uv(*p, *n)).collect();
                        m.insert_attribute(Mesh::ATTRIBUTE_COLOR, uv);
                    }
                }
                Some((hs.into_iter().map(|m| meshes.add(m)).collect(), maps))
            })
            .clone();
        let Some((hs, maps)) = made else { return vec![] };
        let m = look.severed_limb(assets, images, [maps[0].as_deref(), maps[1].as_deref(), maps[2].as_deref()], limb.skin, limb.blood, game.zone.origin);
        let mat = characters.add(m);
        hs.into_iter().map(|h| commands.spawn((Mesh3d(h), MeshMaterial3d(mat.clone()), Transform::default())).id()).collect()
    }

    /// An item's meshes and material from mesh file `name` (cached by record and file).
    #[allow(clippy::too_many_arguments)]
    pub fn item_look(
        &mut self,
        game: &Game,
        record: &str,
        name: &str,
        assets: &AssetServer,
        meshes: &mut Assets<Mesh>,
        look: &mut TerrainLook,
        objects: &mut Assets<KenshiObjectMaterial>,
    ) -> Option<(Vec<Handle<Mesh>>, Handle<KenshiObjectMaterial>)> {
        self.looks
            .entry(format!("{record}|{name}"))
            .or_insert_with(|| {
                let data = &game.sim.data;
                let r = data.get(record)?;
                let path = game.res.path(name)?;
                let mesh = ogre_mesh::read(&path).ok()?;
                let mat = appearance_material(data, r);
                // (assumption) Kenshi's object material, as the scene's other objects (the
                // item shader is not ported)
                let o = kenshi_render::object_material::ObjectLook::from_record(mat, |f| game.res.find(f));
                let material = objects.add(look.object(assets, &o, game.zone.origin, false, [0.0; 3]));
                let mut hs: Vec<Mesh> = to_bevy(&mesh).into_iter().map(|(_, m)| m).collect();
                for m in &mut hs {
                    if m.attribute(Mesh::ATTRIBUTE_TANGENT).is_none() {
                        let _ = m.generate_tangents();
                    }
                    // (assumption) a weapon has no "ground mesh": its held mesh, modelled upright
                    // along y, lies flat on its side
                    if r.item_type() == Some(kenshi_data::ItemType::Weapon) || r.item_type() == Some(kenshi_data::ItemType::Crossbow) {
                        m.rotate_by(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2));
                    }
                }
                Some((hs.into_iter().map(|m| meshes.add(m)).collect(), material))
            })
            .clone()
    }
}

/// An item lying on the ground (its `GroundItem` number).
#[derive(Component)]
#[allow(dead_code)]
pub struct GroundMark(pub u64);

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    mut items: ResMut<GroundItems>,
    mut game: ResMut<Game>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut look: ResMut<TerrainLook>,
    mut objects: ResMut<Assets<KenshiObjectMaterial>>,
    mut characters: ResMut<Assets<KenshiCharacterMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let origin = game.zone.origin;
    // gone from the ground: gone from the world
    let present: std::collections::HashSet<u64> = game.sim.ground.iter().map(|g| g.id).collect();
    items.shown.retain(|id, e| {
        let keep = present.contains(id);
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    // the severed limbs whose entity is made now, their timeout not yet set (F022548)
    let mut stamp: Vec<u64> = Vec::new();
    {
    let game: &Game = &game;
    for g in &game.sim.ground {
        if items.shown.contains_key(&g.id) {
            continue;
        }
        let record = g.item.record.clone();
        if let Some(limb) = g.item.limb {
            if limb.timeout == 0.0 {
                stamp.push(g.id);
            }
            let at = Vec3::from(g.at) - origin;
            let turn = game.limb_turns.get(&g.id).copied().unwrap_or(Quat::from_rotation_y(g.yaw));
            let root = commands.spawn((GroundMark(g.id), Transform::from_translation(at).with_rotation(turn).with_scale(Vec3::from(limb.scale)), Visibility::default())).id();
            for e in items.limb_parts(game, &record, &limb, &mut commands, &assets, &mut meshes, &mut look, &mut characters, &mut images) {
                commands.entity(root).add_child(e);
            }
            items.shown.insert(g.id, root);
            continue;
        }
        let name = game.sim.data.get(&record).map_or_else(|| "steel1.mesh".to_string(), |r| ground_mesh(r, g.item.bare, id_rand(g.id)));
        let parts = items.item_look(game, &record, &name, &assets, &mut meshes, &mut look, &mut objects);
        let at = Vec3::from(g.at) - origin;
        let turn = game.limb_turns.get(&g.id).copied().unwrap_or(Quat::from_rotation_y(g.yaw));
        let root = commands.spawn((GroundMark(g.id), Transform::from_translation(at).with_rotation(turn), Visibility::default())).id();
        match parts {
            Some((hs, mat)) => {
                for h in hs {
                    let e = commands.spawn((Mesh3d(h), MeshMaterial3d(mat.clone()), Transform::default())).id();
                    commands.entity(root).add_child(e);
                }
            }
            // a mesh file missing from the install: nothing drawn (Ogre's load fails)
            None => {}
        }
        items.shown.insert(g.id, root);
    }
    }
    // F022548: its timeout the game's hour (F040783) + 24
    let now = game.sim.hours_gone();
    for id in stamp {
        if let Some(l) = game.sim.ground.iter_mut().find(|g| g.id == id).and_then(|g| g.item.limb.as_mut()) {
            l.timeout = now + LIMB_HOURS;
        }
    }
}

/// @fn F043900
///
/// Item::getGroundMesh (Item vtable slot 96): its "ground mesh", else its "mesh", that else, for
/// a weapon (WEAPON) put down bare (+0x191), its "bare sword"; none: "steel1.mesh"
/// (data/items/misc). NestItem's (F043902) is its "ground mesh", else "mesh", else "steel1.mesh";
/// with a "number of meshes" of 2 or more, that name less its extension (F050564) and its last
/// letter, randInt(1, n) (F050548) after it, and ".mesh".
pub fn ground_mesh(r: &kenshi_data::GameData, bare: bool, rand01: f32) -> String {
    let file = |k: &str| r.files.get(k).filter(|p| !p.is_empty()).cloned();
    let Some(mut name) = file("ground mesh").or_else(|| {
        let mesh = file("mesh");
        if r.item_type() == Some(kenshi_data::ItemType::Weapon) && bare { file("bare sword") } else { mesh }
    }) else {
        return "steel1.mesh".to_string();
    };
    if r.item_type() == Some(kenshi_data::ItemType::NestItem) {
        let n = r.ints.get("number of meshes").copied().unwrap_or(0);
        if n >= 2 {
            if let Some(dot) = name.rfind('.') {
                name.truncate(dot);
            }
            name.pop();
            name = format!("{name}{}.mesh", kenshi_ai::bar::rand_int(1, n, rand01));
        }
    }
    name
}

/// (stand-in) rand() for an item's mesh (Kenshi draws it as the entity is made): from its id, so
/// it keeps its look each time it is drawn.
fn id_rand(id: u64) -> f32 {
    let h = id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
    h as f32 / (1u64 << 24) as f32
}

/// F022548: the hours a severed limb lies before it times out.
const LIMB_HOURS: f64 = 24.0;

/// @fn F024560
///
/// The ground items' timeouts (the ground item manager's tick; F024558 keeps the items with a
/// timeout, SeveredLimbItem's slot 100 F022631, in order of it): once the game's hour has passed
/// the soonest, they are taken in order: one not yet due is the next to wait for; one due whose
/// place is inside the camera's view (F041469: in front of all six planes of its frustum) stops
/// the round, to be tried again the next frame; others are destroyed ("Timeout", F044557).
/// (assumption) F024558 runs after F022548 has set the timeout, as the item is shown.
pub fn timeouts(mut game: ResMut<Game>, cams: Query<(&Camera, &GlobalTransform), super::MainCam>) {
    let now = game.sim.hours_gone();
    let origin = game.zone.origin;
    let mut due: Vec<(f64, u64, [f32; 3])> = game.sim.ground.iter().filter_map(|g| g.item.limb.filter(|l| l.timeout != 0.0).map(|l| (l.timeout, g.id, g.at))).collect();
    due.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let seen = |at: [f32; 3]| {
        cams.iter().any(|(cam, gt)| cam.world_to_ndc(gt, Vec3::from(at) - origin).is_some_and(|n| n.x.abs() <= 1.0 && n.y.abs() <= 1.0 && (0.0..=1.0).contains(&n.z)))
    };
    let gone = timed_out(due, now, seen);
    if !gone.is_empty() {
        if std::env::var("KENSHI_RAGDOLL_DEBUG").is_ok() {
            eprintln!("limbs timed out at hour {now:.2}: {gone:?}");
        }
        game.sim.ground.retain(|g| !gone.contains(&g.id));
    }
}

/// F024560's round over the items with a timeout (in its order: timeout, then id): those
/// destroyed, up to the first not yet due or in view (`seen`).
fn timed_out(due: Vec<(f64, u64, [f32; 3])>, now: f64, seen: impl Fn([f32; 3]) -> bool) -> Vec<u64> {
    let mut gone = Vec::new();
    for (timeout, id, at) in due {
        if now < timeout || seen(at) {
            break;
        }
        gone.push(id);
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limbs_time_out_in_order_unless_seen() {
        let due = vec![(10.0, 1, [0.0; 3]), (12.0, 2, [5.0, 0.0, 0.0]), (30.0, 3, [0.0; 3])];
        // all due but the last: the first two go
        assert_eq!(timed_out(due.clone(), 20.0, |_| false), vec![1, 2]);
        // not yet: none
        assert!(timed_out(due.clone(), 9.0, |_| false).is_empty());
        // the second in view stops the round there (tried again the next frame)
        assert_eq!(timed_out(due, 40.0, |at| at[0] == 5.0), vec![1]);
    }

    #[test]
    fn ground_mesh_as_getgroundmesh() {
        let mut w = kenshi_data::GameData { kind: kenshi_data::ItemType::Weapon as i32, ..Default::default() };
        w.files.insert("mesh".into(), "sword.mesh".into());
        w.files.insert("bare sword".into(), "sword_bare.mesh".into());
        assert_eq!(ground_mesh(&w, false, 0.5), "sword.mesh");
        assert_eq!(ground_mesh(&w, true, 0.5), "sword_bare.mesh");
        w.files.insert("ground mesh".into(), "sword_ground.mesh".into());
        assert_eq!(ground_mesh(&w, true, 0.5), "sword_ground.mesh");
        let mut n = kenshi_data::GameData { kind: kenshi_data::ItemType::NestItem as i32, ..Default::default() };
        assert_eq!(ground_mesh(&n, false, 0.5), "steel1.mesh");
        n.files.insert("mesh".into(), "bones1.mesh".into());
        assert_eq!(ground_mesh(&n, false, 0.5), "bones1.mesh");
        n.ints.insert("number of meshes".into(), 3);
        assert_eq!(ground_mesh(&n, false, 0.0), "bones1.mesh");
        assert_eq!(ground_mesh(&n, false, 0.99), "bones3.mesh");
    }
}

/// A severed limb lying as a physics body is drawn where its body is, as it lies (F043917).
pub fn follow_bodies(game: Res<Game>, mut marks: Query<(&GroundMark, &mut Transform)>) {
    let origin = game.zone.origin;
    for (m, mut tr) in &mut marks {
        let Some(&turn) = game.limb_turns.get(&m.0) else { continue };
        let Some(g) = game.sim.ground.iter().find(|g| g.id == m.0) else { continue };
        tr.translation = Vec3::from(g.at) - origin;
        tr.rotation = turn;
    }
}

/// The ground item under the cursor (scene point `at`, from `ground_at`): the nearest within 12
/// units.
pub fn under(game: &Game, at: Vec3) -> Option<u64> {
    let w = at + game.zone.origin;
    game.sim.ground_item_near(w.to_array(), 12.0)
}

/// The item lying under the cursor on screen (within 22 pixels of it, the nearest): items on a
/// floor or a platform over the ground included, which the ground under the cursor misses.
pub fn under_cursor(cam: &Camera, at: &GlobalTransform, game: &Game, cursor: Vec2) -> Option<u64> {
    let eye = at.translation();
    game.sim
        .ground
        .iter()
        .filter_map(|g| {
            let p = Vec3::from(g.at) - game.zone.origin + Vec3::Y * 1.0;
            if p.distance(eye) > 3000.0 {
                return None;
            }
            let d = cam.world_to_viewport(at, p).ok()?.distance(cursor);
            (d < 22.0).then_some((g.id, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// An item drop label (Kenshi_ItemDropLabel): the ground item it names.
#[derive(Component)]
pub struct DropLabel(pub u64);

/// A drop label's name text and its colour (the item's, `item_tip::item_colour`).
#[derive(Component)]
pub struct LabelLook {
    text: Option<Entity>,
    colour: Color,
    /// Taking it is stealing (F024557's +0xc0).
    stolen: bool,
}

/// kenshi_colours.xml's "DropItemLabelTextSelected" and "DropItemLabelBackSelected" (#66ff66):
/// a label under the mouse (F024538).
const LABEL_SELECTED: Color = Color::srgb(0.4, 1.0, 0.4);
/// "DropItemLabelBackSelectedStealing" and "DropItemLabelTextSelectedStealing" (#ff6666): a
/// stolen item's label's back, and its text too under the mouse (F024538 - F024540).
const LABEL_STEALING: Color = Color::srgb(1.0, 0.4, 0.4);

/// @fn F024557
///
/// Kenshi's "highlight" (controls.cfg: Left Alt) held: an item drop label
/// (Kenshi_ItemDropLabel.layout) over each item on the ground in sight, its name and, for more
/// than one, the count in brackets ("{1,num}"), the label as wide as its text; the items glow.
/// Clicking a label (F024551) sends the first selected character to pick the item up.
/// The label's text and its skin in the item's colour (F024557, F024540: `item_tip::item_colour`),
/// under the mouse both #66ff66 (F024538). An item someone owns (its owner not the player's
/// faction nor "not real", F024557) is stolen if taken: its label's back #ff6666, its text
/// #ff6666 too under the mouse ("DropItemLabelBackSelectedStealing", "...TextSelectedStealing").
/// The glow is the object shader's emissive,
/// Kenshi's own highlight look not being ported.
#[allow(clippy::too_many_arguments)]
pub fn highlight(
    mut commands: Commands,
    act: super::bindings::Actions,
    mut game: ResMut<Game>,
    items: Res<GroundItems>,
    mut objects: ResMut<Assets<KenshiObjectMaterial>>,
    cams: Query<(&Camera, &GlobalTransform), super::MainCam>,
    mut labels: Local<HashMap<u64, Entity>>,
    mut glowing: Local<bool>,
    mut traced: Local<f32>,
    gui: Res<kenshi_gui::GuiRes>,
    assets: Res<AssetServer>,
    windows: Query<&Window>,
    mut nodes: Query<&mut Node>,
    pressed: Query<(&Interaction, &DropLabel), Changed<Interaction>>,
    looks: Query<(Entity, &Interaction, &LabelLook), Changed<Interaction>>,
) {
    // F024538 / F024540: a label under the mouse, its text and back in #66ff66, else in its
    // item's colour
    for (e, i, l) in &looks {
        let over = *i != Interaction::None;
        let (text, back) = match (over, l.stolen) {
            (false, false) => (l.colour, l.colour),
            (false, true) => (l.colour, LABEL_STEALING),
            (true, false) => (LABEL_SELECTED, LABEL_SELECTED),
            (true, true) => (LABEL_STEALING, LABEL_STEALING),
        };
        if let Some(t) = l.text {
            commands.queue(kenshi_gui::SetTextColour(t, text));
        }
        commands.queue(kenshi_gui::SetColour(e, back));
    }
    // a game loaded in the program: its own labels
    if game.is_added() {
        labels.clear();
        *glowing = false;
    }
    // (testing) KENSHI_HIGHLIGHT: held on
    let on = act.held("highlight") || std::env::var("KENSHI_HIGHLIGHT").is_ok();
    if on != *glowing {
        *glowing = on;
        for (h, _) in items.looks.values().flatten().map(|(m, h)| (h, m)) {
            // the object shader's emissive brightness (its texture's own glow, by the normal
            // map's alpha) as the glow
            if let Some(mut m) = objects.get_mut(h) {
                m.params.flags.x = if on { 1.0 } else { 0.0 };
            }
        }
    }
    // a label clicked: picked up (F024551)
    if on
        && let Some(id) = pressed.iter().find(|(i, _)| **i == Interaction::Pressed).map(|(_, l)| l.0)
    {
        let selected = game.selected.clone();
        if std::env::var("KENSHI_INPUT").is_ok() {
            let g = game.sim.ground.iter().find(|g| g.id == id);
            eprintln!("ground: label of {id} clicked ({:?} at {:?}), {selected:?} pick it up", g.map(|g| &g.item.name), g.map(|g| g.at.map(|v| v as i32)));
        }
        game.sim.order_pick_item(&selected, id);
    }
    // (testing) KENSHI_INPUT: each second, where the people fetching an item are, and their path
    if std::env::var("KENSHI_INPUT").is_ok() && game.sim.t >= *traced + 1.0 {
        *traced = game.sim.t;
        for p in game.sim.folk.iter().filter(|p| p.fetch.is_some()) {
            let to = game.sim.ground.iter().find(|g| Some(g.id) == p.fetch).map(|g| g.at.map(|v| v as i32));
            let edge = p.pathing.follow.as_ref().map(|f| (f.path.next, f.path.edges.len()));
            eprintln!("ground: t {:.1} {} at {:?} fetching {:?} at {to:?}; goal {:?} edge {edge:?} face {:?}", game.sim.t, p.id, p.mover.position_units().map(|v| v as i32), p.fetch, p.pathing.goal.map(|g| g.map(|v| (v * 10.0) as i32)), p.pathing.face.map(|f| (f.section, f.face)));
        }
    }
    let Ok((cam, at)) = cams.single() else { return };
    let size = windows.iter().next().map_or([1600.0, 900.0], |w| kenshi_gui::ui::screen(w));
    let origin = game.zone.origin;
    let mut seen = std::collections::HashSet::new();
    if on {
        for g in &game.sim.ground {
            let p = Vec3::from(g.at) - origin + Vec3::Y * 4.0;
            if p.distance(at.translation()) > 2500.0 {
                continue;
            }
            let Ok(v) = cam.world_to_viewport(at, p) else { continue };
            seen.insert(g.id);
            let e = *labels.entry(g.id).or_insert_with(|| {
                let text = if g.item.quantity > 1 { format!("{} ({})", g.item.name, g.item.quantity) } else { g.item.name.clone() };
                let mut defs = gui.0.layout("Kenshi_ItemDropLabel.layout");
                // as wide as its text (the layout's height kept)
                let px = gui.0.fonts.get("Kenshi_StandardFont_Medium").map_or(14.0, |f| f.screen_px());
                let w = (text.chars().count() as f32 * px * 0.52 + px) / size[0];
                if let Some(d) = defs.first_mut()
                    && let kenshi_gui::res::Pos::Real(r) = d.pos
                {
                    d.pos = kenshi_gui::res::Pos::Real([0.0, 0.0, w.max(r[2] * 0.5), r[3]]);
                }
                let ui = kenshi_gui::ui::spawn(&mut commands, &gui.0, &assets, &defs, None, size);
                let colour = super::hud_ui::tag(super::item_tip::item_colour(&game.sim.data, &g.item));
                let name = ui.get("ItemNameText");
                if let Some(t) = name {
                    commands.queue(kenshi_gui::SetCaption(t, text));
                    commands.queue(kenshi_gui::SetTextColour(t, colour));
                }
                let root = ui.roots[0];
                // F024557: stolen when its owner (the item spot's town, else the item's own) is a
                // faction not the player's nor "not real"
                let owner = game.sim.spots.iter().find(|s| s.item == Some(g.id)).and_then(|s| s.owner.clone()).or_else(|| g.item.owner.clone());
                let mine = game.sim.folk.iter().find(|p| p.player).and_then(|p| p.faction.clone()).unwrap_or_else(|| kenshi_game::sim::PLAYER_FACTION.to_string());
                let stolen = owner.is_some_and(|f| f != mine && !game.sim.faction_not_real(&f));
                commands.queue(kenshi_gui::SetColour(root, if stolen { LABEL_STEALING } else { colour }));
                commands.entity(root).insert((DropLabel(g.id), LabelLook { text: name, colour, stolen }, Interaction::default(), Button, GlobalZIndex(4)));
                root
            });
            if let Ok(mut n) = nodes.get_mut(e) {
                let w = match n.width {
                    Val::Px(w) => w,
                    _ => 60.0,
                };
                n.left = Val::Px(v.x - w * 0.5);
                n.top = Val::Px(v.y - 12.0);
            }
        }
    }
    labels.retain(|id, e| {
        let keep = seen.contains(id);
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
}
