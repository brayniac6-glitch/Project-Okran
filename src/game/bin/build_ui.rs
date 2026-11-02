//! Build mode (BuildModeWindow, Kenshi_BuildWindow.layout; "toggle_build": B, controls.cfg):
//! the categories and buildings the player's research allows, the chosen one's figures (F036238)
//! and description, and the commands text (F036214). The chosen building follows the cursor as a
//! ghost: left click places it, right click clears a placed one, "build_rotate_left" /
//! "build_rotate_right" (, and .) turn it, "build_undo" (Backspace) takes back the last, Confirm
//! ("build_apply": Space) makes the placed ones construction sites. A site is built by ordering
//! characters to it (a right click on it with them selected, `Sim::order_build`).
//! The player's buildings are drawn here: sites see-through, built ones with their parts'
//! object materials.
//! A placed building is drawn with Kenshi's construction material (the scaffold, see
//! kenshi_render::object_material) at its progress.
//! (stand-in) The ghost is drawn green (red where it can't go) (Kenshi's PreviewBuilding look is
//! not ported); "Constructing n%" is shown over a site in place of the game's progress bar.
//! Interior furniture ("is interior furniture") goes only inside a built building shell of the
//! player's (one with an "interior"), on its floor.
//! A place refused says why, as Kenshi's build mode does (F036251, `placement_problem`): too
//! close to a town, nothing to mine or the wrong climate for a crop, inside or outside only,
//! too close to another building, characters in the way, under water, too steep.
//! (assumption) The turn while a rotate key is held is 90 degrees a second.
use super::{Game, MainCam, ground_at, hud_ui};
use bevy::camera::primitives::MeshAabb;
use bevy::prelude::*;
use kenshi_game::base::{self, PlayerBuilding};
use kenshi_gui::{Built, GuiClick, GuiRes, SetCaption, SetVisible};
use kenshi_render::object_material::{KenshiObjectMaterial, ObjectLook};
use kenshi_render::terrain_material::TerrainLook;
use std::collections::HashMap;

/// The list rows' text colours (Kenshi_ListBoxItemSkin: normal, checked).
const ROW_TEXT: Color = Color::srgb(0.078, 0.031, 0.024);
const ROW_CHECKED: Color = Color::srgb(0.626, 0.605, 0.578);

#[derive(Resource, Default)]
pub struct BuildMode {
    open: Option<Open>,
    /// Each building record's meshes: (mesh, look, has vertex colours) and its footprint
    /// (half extents in x and z, building frame).
    meshes: HashMap<String, (Vec<PartMesh>, Vec2, f32)>,
    /// The player's buildings drawn: per building, its root, the state it was drawn in and its
    /// construction materials (updated with its progress).
    shown: Vec<(Entity, DrawnAs, Vec<Handle<KenshiObjectMaterial>>)>,
    /// The ghost's and sites' materials.
    looks: Option<Looks>,
    /// The "Constructing" labels over sites, by building.
    labels: HashMap<usize, Entity>,
}

struct Looks {
    ok: Handle<StandardMaterial>,
    bad: Handle<StandardMaterial>,
}

/// The "zone" the player's buildings' parts are marked with (BuildingFloor: their building is
/// the player's building's number).
pub const PLAYER_ZONE: (i32, i32) = (i32::MIN, i32::MIN);

/// A door of one of the player's buildings (its gate): the door state it shows, moved as it
/// opens (kenshi_game::doors), in its building's frame.
#[derive(Component)]
pub struct PlayerDoorPiece(pub usize);

#[derive(Clone, PartialEq)]
struct DrawnAs {
    record: String,
    at: [f32; 3],
    yaw: f32,
    done: bool,
    /// How many door states it has (its doors drawn once they exist).
    doors: usize,
}

struct Open {
    ui: Built,
    categories: Vec<String>,
    cat: usize,
    /// The chosen category's buildings (record ids).
    list: Vec<String>,
    chosen: Option<usize>,
    /// The list rows spawned (despawned on a refill).
    rows: Vec<Entity>,
    /// The ghost: its root, record and whether it may go where it is.
    ghost: Option<(Entity, String, bool)>,
    yaw: f32,
    /// The message shown and its time left.
    message: Option<(Entity, f32)>,
    fonts: ((Handle<Font>, f32), (Handle<Font>, f32)),
    /// A wall being laid (PreviewBuilding_Wall): where the line starts (scene units) and
    /// whether it was snapped to a wall end there (the run's +0x40, F033634).
    wall_start: Option<(Vec3, bool)>,
}

impl BuildMode {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// @fn F036192
    ///
    /// Whether a building is being placed (the preview list's current one, +0x28): the ghost.
    pub fn placing(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.ghost.is_some())
    }
}

/// A list row: which list (0 categories, 1 buildings) and its index.
#[derive(Component)]
pub struct ListRow(pub u8, pub usize);

/// One mesh of a building: its handle, look, whether it has vertex colours, its "building
/// floor", whether one of its "interior" parts, and its bounds in the building's frame.
#[derive(Clone)]
pub struct PartMesh {
    pub mesh: Handle<Mesh>,
    pub look: ObjectLook,
    pub colours: bool,
    pub floor: i32,
    pub interior: bool,
    pub lo: Vec3,
    pub hi: Vec3,
    /// A part that moves (a turret's head, a wind generator's blades, a machine's spinner): its
    /// mesh left in its own frame, and its node chain and spins (kenshi_render::zone::Swivel).
    pub moves: Option<(Vec<(Vec3, Option<i32>)>, Vec<kenshi_render::zone::SpinDef>, f32)>,
}

/// Where a part stands at rest in its building's frame: a moving part (its mesh in its own
/// frame) by its node chain, the rest where their mesh already is.
fn rest_of(moves: &Option<(Vec<(Vec3, Option<i32>)>, Vec<kenshi_render::zone::SpinDef>, f32)>) -> Transform {
    moves.as_ref().map_or(Transform::default(), |(chain, _, scale)| kenshi_render::zone::posed_chain(chain, 0.0, 0.0, *scale))
}

/// Load a building's part meshes once (its parts, and its interior's).
/// A NEST_ITEM's mesh (its "ground mesh", or with `mesh` above 0 that file's numbered
/// variant, F048851: "name" + n + ".mesh") in its "material", cached by record and number.
fn debris_meshes<'a>(cache: &'a mut HashMap<String, (Vec<PartMesh>, Vec2, f32)>, game: &Game, record: &str, mesh: i32, meshes: &mut Assets<Mesh>) -> &'a Vec<PartMesh> {
    &cache
        .entry(format!("{record}#{mesh}"))
        .or_insert_with(|| {
            let mut out = Vec::new();
            if let Some(r) = game.sim.data.get(record)
                && let Some(file) = r.files.get("ground mesh").filter(|f| !f.is_empty())
            {
                let name = std::path::Path::new(file).file_name().map_or(file.clone(), |n| n.to_string_lossy().into_owned());
                let name = if mesh > 0 { format!("{}{mesh}.mesh", name.trim_end_matches(".mesh")) } else { name };
                let material = r.refs("material").first().and_then(|(m, _)| game.sim.data.get(m));
                if let Some(path) = game.res.find(&name)
                    && let Ok(m) = kenshi_io::ogre_mesh::read(&game.root.join(&path))
                {
                    let look = ObjectLook::from_record(material, |f| game.res.find(f)).for_building();
                    for (_, bm) in kenshi_render::to_bevy(&m) {
                        let colours = bm.attribute(Mesh::ATTRIBUTE_COLOR).is_some();
                        out.push(PartMesh { mesh: meshes.add(bm), look: look.clone(), colours, floor: 0, interior: false, lo: Vec3::ZERO, hi: Vec3::ZERO, moves: None });
                    }
                }
            }
            (out, Vec2::ZERO, 0.0)
        })
        .0
}

fn meshes_of<'a>(
    cache: &'a mut HashMap<String, (Vec<PartMesh>, Vec2, f32)>,
    game: &Game,
    record: &str,
    meshes: &mut Assets<Mesh>,
) -> &'a (Vec<PartMesh>, Vec2, f32) {
    cache.entry(record.to_string()).or_insert_with(|| {
        let mut out = Vec::new();
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        if let Some(b) = game.sim.data.get(record) {
            let floors = kenshi_render::zone::mesh_floors(&game.sim.data, b);
            // each part baked where its offsets put it (a turret's head at rest), then the
            // interior's parts (shown once someone is inside)
            type Moves = Option<(Vec<(Vec3, Option<i32>)>, Vec<kenshi_render::zone::SpinDef>, f32)>;
            let mut parts: Vec<(&str, Option<&kenshi_data::GameData>, Transform, bool, Moves)> = kenshi_render::zone::part_meshes_placed(&game.sim.data, b, false)
                .into_iter()
                .map(|p| {
                    let moves = p.swivels().then(|| (p.chain.clone(), p.spins.clone(), p.scale));
                    (p.mesh, p.material, p.local, false, moves)
                })
                .collect();
            parts.extend(kenshi_render::zone::interior_parts_placed(&game.sim.data, b, false).into_iter().map(|p| (p.mesh, p.material, p.local, true, None)));
            for (name, material, local, interior, moves) in parts {
                let Some(path) = game.res.find(name) else { continue };
                let Ok(mesh) = kenshi_io::ogre_mesh::read(&game.root.join(&path)) else { continue };
                let look = ObjectLook::from_record(material, |f| game.res.find(f)).for_building();
                for (_, m) in kenshi_render::to_bevy(&mesh) {
                    // (a moving part's mesh stays in its own frame: its pose places it)
                    let m = if local == Transform::IDENTITY || moves.is_some() { m } else { m.transformed_by(local) };
                    let (mut plo, mut phi) = (Vec3::ZERO, Vec3::ZERO);
                    if let Some(a) = m.compute_aabb() {
                        (plo, phi) = (Vec3::from(a.min()), Vec3::from(a.max()));
                        if !interior {
                            lo = lo.min(plo);
                            hi = hi.max(phi);
                        }
                    }
                    let colours = m.attribute(Mesh::ATTRIBUTE_COLOR).is_some();
                    out.push(PartMesh { mesh: meshes.add(m), look: look.clone(), colours, floor: floors.get(name).copied().unwrap_or(0), interior, lo: plo, hi: phi, moves: moves.clone() });
                }
            }
        }
        let half = if lo.x <= hi.x { Vec2::new((hi.x - lo.x) * 0.5, (hi.z - lo.z) * 0.5).max(Vec2::splat(3.0)) } else { Vec2::splat(15.0) };
        // the top of its parts over its base: construction's upperPos
        let top = if lo.y <= hi.y { hi.y.max(1.0) } else { 30.0 };
        (out, half, top)
    })
}

/// Spawn the list rows of `names` into list widget `list`.
fn fill_list(commands: &mut Commands, o: &mut Open, which: u8, list: Entity, names: &[String], chosen: Option<usize>) {
    let rows: Vec<(String, bool)> = names.iter().map(|n| (n.clone(), true)).collect();
    let column = list_rows(commands, list, which, &rows, chosen, &o.fonts.0, (10.0, 17.0, 74.0, 65.0));
    o.rows.push(column);
}

/// A list's rows (Kenshi_ListBoxItem: dark text, the chosen one light on dark; a row not
/// enabled faded) in a column over `list` at `area` (left, top, width, height in percent; the
/// ListBoxEmpty template's client area is 10, 17, 74, 65), each row tagged ListRow(which, k).
pub(super) fn list_rows(commands: &mut Commands, list: Entity, which: u8, rows: &[(String, bool)], chosen: Option<usize>, font: &(Handle<Font>, f32), area: (f32, f32, f32, f32)) -> Entity {
    let scale = kenshi_gui::res::ui_scale();
    let column = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(area.0),
                top: Val::Percent(area.1),
                width: Val::Percent(area.2),
                height: Val::Percent(area.3),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::clip(),
                ..default()
            },
            ZIndex(2),
        ))
        .id();
    commands.entity(list).add_child(column);
    for (k, (name, enabled)) in rows.iter().enumerate() {
        let on = chosen == Some(k);
        let row = commands
            .spawn((
                Button,
                ListRow(which, k),
                Node { width: Val::Percent(100.0), height: Val::Px(18.0 * scale), flex_shrink: 0.0, align_items: AlignItems::Center, padding: UiRect::left(Val::Px(3.0 * scale)), ..default() },
                BackgroundColor(if on { Color::srgba(0.12, 0.07, 0.05, 0.85) } else { Color::NONE }),
            ))
            .id();
        let colour = if on {
            ROW_CHECKED
        } else if *enabled {
            ROW_TEXT
        } else {
            ROW_TEXT.with_alpha(0.45)
        };
        let t = commands
            .spawn((
                Text::new(name.clone()),
                TextFont { font: bevy::text::FontSource::Handle(font.0.clone()), font_size: bevy::text::FontSize::Px(font.1), ..default() },
                TextColor(colour),
                // one line a row (a long name cut at the list's edge, as MyGUI's list does)
                TextLayout::new(Justify::Left, bevy::text::LineBreak::NoWrap),
            ))
            .id();
        commands.entity(row).add_child(t);
        commands.entity(column).add_child(row);
    }
    column
}

/// Refill both lists (and the chosen building's panels).
fn refill(commands: &mut Commands, o: &mut Open, game: &Game) {
    for r in o.rows.drain(..) {
        commands.entity(r).despawn();
    }
    let all = base::unlocked(&game.sim.data, &game.sim.research_done);
    let cat = o.categories.get(o.cat).cloned().unwrap_or_default();
    o.list = all.iter().filter(|b| b.strings.get("building category").is_some_and(|c| *c == cat)).map(|b| b.string_id.clone()).collect();
    let names: Vec<String> = o.list.iter().filter_map(|s| game.sim.data.get(s)).map(|b| b.name.clone()).collect();
    let cats: Vec<String> = o.categories.iter().map(|c| title_case(c)).collect();
    let (cl, bl) = (o.ui.get("CategoriesList"), o.ui.get("BuildingsList"));
    if let Some(l) = cl {
        let chosen = Some(o.cat);
        fill_list(commands, o, 0, l, &cats, chosen);
    }
    if let Some(l) = bl {
        let chosen = o.chosen;
        fill_list(commands, o, 1, l, &names, chosen);
    }
    describe(commands, o, game);
}

/// "BUILDINGS" -> "Buildings".
fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c.flat_map(|c| c.to_lowercase())).collect())
}

/// @fn F036238
///
/// The chosen building's name, description and figures: materials cost, estimated build time,
/// power, people, what it produces, its type.
fn describe(commands: &mut Commands, o: &mut Open, game: &Game) {
    let data = &game.sim.data;
    let b = o.chosen.and_then(|k| o.list.get(k)).and_then(|s| data.get(s));
    if let Some(e) = o.ui.get("BuildingName") {
        commands.queue(SetCaption(e, b.map_or(String::new(), |b| b.name.clone())));
    }
    if let Some(e) = o.ui.get("DescriptionText") {
        commands.queue(SetCaption(e, b.and_then(|b| b.strings.get("Description")).cloned().unwrap_or_default()));
    }
    let Some(panel) = o.ui.get("StatsPanel") else { return };
    let mut rows = Vec::new();
    if let Some(b) = b {
        let pb = PlayerBuilding::new(b, [0.0; 3], 0.0);
        for (k, (m, n)) in pb.materials.iter().enumerate() {
            let name = data.get(m).map_or(m.clone(), |r| r.name.clone());
            rows.push(hud_ui::row(if k == 0 { "Materials cost:" } else { "" }, format!("{n} {name}")));
        }
        let h = base::estimated_hours(b);
        let hrs = if (h - 1.0).abs() < 0.05 { "hr" } else { "hrs" };
        rows.push(hud_ui::row("Estimated build time:", format!("{h:.1} {hrs}")));
        let num = |k: &str| b.floats.get(k).copied().or_else(|| b.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
        for (k, label) in [("power output", "Power Output:"), ("power consumption", "Power Consumption:"), ("power capacity", "Power Capacity:")] {
            if num(k) > 0.0 {
                rows.push(hud_ui::row(label, format!("{}", num(k))));
            }
        }
        if num("max operators") > 0.0 {
            rows.push(hud_ui::row("Num People:", format!("{}", num("max operators"))));
        }
        let produces: Vec<String> = b
            .refs("functionality")
            .iter()
            .filter_map(|(s, _)| data.get(s))
            .flat_map(|f| f.refs("produces").iter().filter_map(|(s, _)| data.get(s)).map(|r| r.name.clone()).collect::<Vec<_>>())
            .collect();
        if !produces.is_empty() {
            rows.push(hud_ui::row("Produces:", produces.join(", ")));
        }
        let bool_of = |k: &str| b.bools.get(k).copied().unwrap_or(false);
        let kind = if !b.refs("interior").is_empty() {
            "Building shell"
        } else if bool_of("is interior furniture") {
            "Interior"
        } else {
            "Exterior"
        };
        rows.push(hud_ui::row("Type:", kind));
    }
    commands.queue(hud_ui::SetRows { panel, rows, font: o.fonts.0.clone(), label_colour: hud_ui::LIGHT, centre: false });
}

/// B or a Build button: open or close build mode.
#[allow(clippy::too_many_arguments)]
pub fn toggle(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    act: super::bindings::Actions,
    mut clicks: MessageReader<GuiClick>,
    mut mode: ResMut<BuildMode>,
    mut game: ResMut<Game>,
    gui: Res<GuiRes>,
    assets: Res<AssetServer>,
    windows: Query<&Window>,
    hud: Option<Res<hud_ui::Hud>>,
    shown: Option<Res<super::OpenBuildings>>,
) {
    let mut toggled = act.just("toggle_build");
    for c in clicks.read() {
        if c.name == "BuildButton" {
            toggled = true;
        }
    }
    let escape = keys.just_pressed(KeyCode::Escape) && mode.open.is_some();
    if !(toggled || escape) {
        return;
    }
    if let Some(o) = mode.open.take() {
        close(&mut commands, o, &mut game);
        if let Some(h) = &hud {
            for r in h.roots() {
                commands.queue(SetVisible(*r, true));
            }
        }
        return;
    }
    if escape {
        return;
    }
    let size = windows.iter().next().map_or([1600.0, 900.0], |w| kenshi_gui::ui::screen(w));
    let defs = gui.0.layout("Kenshi_BuildWindow.layout");
    let ui = kenshi_gui::ui::spawn(&mut commands, &gui.0, &assets, &defs, None, size);
    for r in &ui.roots {
        commands.entity(*r).insert(GlobalZIndex(40));
    }
    if let Some(h) = &hud {
        for r in h.roots() {
            commands.queue(SetVisible(*r, false));
        }
    }
    // F036214: the commands
    if let Some(e) = ui.get("CommandsTextBox") {
        commands.queue(SetCaption(
            e,
            "Place Building: Left-Click\nClear Building: Right-Click\nRotate: , or . keys\nUndo: Backspace\nCancel All\nPress Confirm when finished".to_string(),
        ));
    }
    // the image box's layout caption ("picture") is the editor's placeholder
    if let Some(e) = ui.get("BuildingImage") {
        commands.queue(SetCaption(e, String::new()));
    }
    if let Some(e) = ui.get("FloorText") {
        // F036258: "Floor {1,num}", the floor shown
        commands.queue(SetCaption(e, format!("Floor {}", shown.as_ref().map_or(0, |o| o.floor))));
    }
    // F036258: the floor arrows' tips (the game's tooltip)
    for (name, key) in [("FloorArrowDown", "Page Down"), ("FloorArrowUp", "Page Up")] {
        if let Some(e) = ui.get(name) {
            commands.entity(e).insert(super::inventory_ui::ItemTip(format!(
                "Change the selected floor, use to move to a certain floor of a building, 0 is ground floor (also: {key} key)"
            )));
        }
    }
    let font = |name: &str| gui.0.fonts.get(name).map_or((Handle::default(), 14.0), |f| (assets.load(f.file.clone()), f.screen_px()));
    let mut categories: Vec<String> = Vec::new();
    for b in base::unlocked(&game.sim.data, &game.sim.research_done) {
        if let Some(c) = b.strings.get("building category")
            && !categories.contains(c)
        {
            categories.push(c.clone());
        }
    }
    let mut o = Open {
        ui,
        categories,
        cat: 0,
        list: Vec::new(),
        chosen: None,
        rows: Vec::new(),
        ghost: None,
        yaw: 0.0,
        message: None,
        fonts: (font("Kenshi_StandardFont_Medium"), font("Kenshi_PaintedTextFont_Small")),
        wall_start: None,
    };
    refill(&mut commands, &mut o, &game);
    mode.open = Some(o);
}

/// Close build mode: the window, the ghost and the buildings placed but not confirmed go.
fn close(commands: &mut Commands, o: Open, game: &mut Game) {
    for r in o.ui.roots.iter().chain(o.rows.iter()) {
        commands.entity(*r).despawn();
    }
    if let Some((g, _, _)) = o.ghost {
        commands.entity(g).despawn();
    }
    game.sim.buildings.retain(|b| b.confirmed);
}

/// The built shell of the player's (a building with an "interior") whose floor scene point `at`
/// is over, if any.
fn host_shell(game: &Game, at: Vec3) -> Option<usize> {
    let w = at + game.zone.origin;
    (0..game.sim.buildings.len()).find(|&k| {
        let o = &game.sim.buildings[k];
        o.done && game.sim.data.get(&o.record).is_some_and(|r| !r.refs("interior").is_empty()) && (o.at[0] - w.x).hypot(o.at[2] - w.z) < o.radius * 0.6
    })
}

/// Whether building record `b` links together (a wall section or gate, "links together").
fn links(b: &kenshi_data::GameData) -> bool {
    b.bools.get("links together").copied().unwrap_or(false)
}

/// A wall record's "link type" (WallSection: 0 NORMAL, 1 CONNECTOR, 2 LOWER_WEDGE, 3 SINGLE,
/// 4 SHORT) and its length between its link points ("link length" x its "scale", F033634).
fn link_of(b: &kenshi_data::GameData) -> (i32, f32) {
    let scale = b.floats.get("scale").copied().unwrap_or(1.0);
    (b.ints.get("link type").copied().unwrap_or(0), b.floats.get("link length").copied().unwrap_or(0.0) * scale)
}

/// A turn about the vertical that points a building's z axis (its link axis) along `d`.
/// F033634: a wall runs from its position (one link point) to its position + its orientation x
/// (0, 0, its length) (the other), as the towns' walls lie (each piece the next one's length
/// along its own z).
fn yaw_along(d: Vec3) -> f32 {
    d.x.atan2(d.z)
}

/// The middle of building `b`'s footprint standing at `at` turned `yaw`: a wall's halfway along
/// its link axis (its position is one end, F033634), any other's its position.
fn footprint_middle(b: &kenshi_data::GameData, at: Vec3, yaw: f32) -> Vec3 {
    let (_, len) = link_of(b);
    if links(b) && len > 0.0 { at + Quat::from_rotation_y(yaw) * Vec3::new(0.0, 0.0, len * 0.5) } else { at }
}

/// The ends of the player's walls (scene units): each end, the way out of it along its wall,
/// and its wall's turn.
fn wall_ends(game: &Game) -> Vec<(Vec3, Vec3, f32)> {
    let mut out = Vec::new();
    for b in &game.sim.buildings {
        let Some(r) = game.sim.data.get(&b.record) else { continue };
        if !links(r) {
            continue;
        }
        let len = link_of(r).1;
        if len <= 0.0 {
            continue;
        }
        // F033634: from its position to its position + its z x its length
        let z = Quat::from_rotation_y(b.yaw) * Vec3::Z;
        let at = Vec3::from(b.at) - game.zone.origin;
        out.push((at + z * len, z, b.yaw));
        out.push((at, -z, b.yaw));
    }
    out
}

/// The wall end within `reach` of `p`, nearest first.
fn snap_end(game: &Game, p: Vec3, reach: f32) -> Option<(Vec3, Vec3, f32)> {
    wall_ends(game).into_iter().filter(|(e, _, _)| (e.x - p.x).hypot(e.z - p.z) < reach).min_by(|a, b| (a.0 - p).length().total_cmp(&(b.0 - p).length()))
}

/// @fn F033634
///
/// The sections of wall `b` laid from `from` to `to` (scene units): the wall and its "wall
/// subsections" of link type NORMAL or SHORT, longest first, each where it fits, until what is
/// left is under half the shortest. (assumption) Kenshi also sets CONNECTOR pieces at turns and
/// LOWER_WEDGE ones on slopes; here the line is laid with the straight pieces only.
fn wall_run(data: &kenshi_data::GameDataContainer, b: &kenshi_data::GameData, from: Vec3, to: Vec3) -> Vec<(String, Vec3, f32)> {
    let mut pieces: Vec<(String, f32)> = std::iter::once(b)
        .chain(b.refs("wall subsections").iter().filter_map(|(s, _)| data.get(s)))
        .filter_map(|r| {
            let (kind, len) = link_of(r);
            (matches!(kind, 0 | 4) && len > 1.0).then(|| (r.string_id.clone(), len))
        })
        .collect();
    pieces.sort_by(|a, c| c.1.total_cmp(&a.1));
    let Some(shortest) = pieces.last().map(|p| p.1) else { return Vec::new() };
    let d = Vec3::new(to.x - from.x, 0.0, to.z - from.z);
    let length = d.length();
    if length < 1.0 {
        return Vec::new();
    }
    let dir = d / length;
    let yaw = yaw_along(dir);
    let mut out = Vec::new();
    let mut done = 0.0;
    while length - done > shortest * 0.5 && out.len() < 64 {
        let left = length - done;
        let (rec, len) = pieces.iter().find(|p| p.1 <= left + shortest * 0.25).or(pieces.last()).cloned().unwrap();
        // its position is its first link point (F033634)
        out.push((rec, from + dir * done, yaw));
        done += len;
    }
    out
}

/// Whether building record `b` is interior furniture.
fn interior_furniture(b: &kenshi_data::GameData) -> bool {
    b.bools.get("is interior furniture").copied().unwrap_or(false)
}

/// Where building `b` would stand for the ground point `at`: interior furniture on the floor of
/// the shell it is in.
fn placed_at(game: &Game, b: &kenshi_data::GameData, at: Vec3) -> Vec3 {
    match host_shell(game, at).filter(|_| interior_furniture(b)) {
        Some(k) => Vec3::new(at.x, game.sim.buildings[k].at[1] - game.zone.origin.y, at.z),
        None => at,
    }
}

/// The building shell of the player's (one with an "interior", built or not) whose inside holds
/// scene point `at`: the building a piece of interior furniture there stands in (PreviewBuilding
/// +0xd8, F036211).
fn host_any(game: &Game, at: Vec3) -> Option<usize> {
    let w = at + game.zone.origin;
    (0..game.sim.buildings.len()).find(|&k| {
        let o = &game.sim.buildings[k];
        game.sim.data.get(&o.record).is_some_and(|r| !r.refs("interior").is_empty()) && (o.at[0] - w.x).hypot(o.at[2] - w.z) < o.radius * 0.6
    })
}

/// F036220's resource threshold (0x141682ad8): a level under it is none.
const RESOURCE_MIN: f32 = 0.01;
/// F036227's town reach: a building that "creates player town" stays this many town radii out
/// (0x1416a1c84), or out of 2000 units of its centre (0x14168c118); a ruin's or a point of
/// interest's (types 4, 9) radius once (0x14167c308).
const TOWN_REACH: f32 = 2.5;
const TOWN_CENTRE_REACH: f32 = 2000.0;
/// BuildingFunction BF_RAIN_COLLECTOR: needs the sky (PreviewBuilding +0x7c, F036236).
const BF_RAIN_COLLECTOR: i32 = 26;

/// @fn F036227
///
/// The town a building placed at world point `w` comes too close to (PreviewBuilding +0x90): the
/// nearest town (F048796, any but a marker), held when `w` is within its radius x 2.5 (a ruin's
/// or point of interest's x 1, F048764) or 2000 units of its centre; the town whose radius holds
/// `w` (F048806) taken instead when `w` is within 0.9 of its radius (0.6 for a ruin's or point
/// of interest's reach); none when the first did not hold `w` or the town is the player's; and
/// for a building that does not "creates player town", none unless `w` is within the town's
/// radius once.
fn town_too_close(game: &Game, b: &kenshi_data::GameData, w: [f32; 3]) -> Option<usize> {
    let towns = &game.sim.towns;
    let near = kenshi_world::town::nearest(towns, w, 10, None)?;
    let reach = if matches!(towns[near].kind, 4 | 9) { 1.0 } else { TOWN_REACH };
    let c = towns[near].position;
    let held = towns[near].contains(w, reach) || (c[0] - w[0]).hypot(c[2] - w[2]) < TOWN_CENTRE_REACH;
    let mut town = near;
    // F048806: the town whose radius holds it, nearest
    let within = (0..towns.len()).filter(|&t| towns[t].contains(w, 1.0)).min_by(|&a, &b| {
        let d = |t: usize| (towns[t].position[0] - w[0]).powi(2) + (towns[t].position[2] - w[2]).powi(2);
        d(a).total_cmp(&d(b))
    });
    if let Some(t) = within {
        let k = if reach == 1.0 { 0.6 } else { 0.9 };
        if towns[t].contains(w, k) {
            town = t;
        }
    }
    if !held || towns[town].faction.as_deref() == Some(kenshi_game::sim::PLAYER_FACTION) {
        return None;
    }
    let creates = b.bools.get("creates player town").copied().unwrap_or(false);
    if !creates && !towns[town].contains(w, 1.0) {
        return None;
    }
    Some(town)
}

/// @fn F036220
///
/// Whether a building's place has what it works (PreviewBuilding +0x108): one whose
/// functionality has a "world resource mining" kind (+0x78) needs that resource's level there
/// (F051625, 0 - 1) at 0.01 or more; a farm's ("farm data", +0x100) level its fertility of it
/// (F022900: 1 - (1 - level) x "fertility effect", none at or under "minimum fertility") and its
/// crop's fit to the ground (F022899: the biome's "arid", "green" and "swamp" against the crop's;
/// in a building 1) at 0.01 or more too. The rest have it.
fn has_resources(game: &Game, b: &kenshi_data::GameData, w: [f32; 3]) -> bool {
    let data = &game.sim.data;
    let Some((f, _)) = kenshi_game::production::function_of(data, b) else { return true };
    let kind = f.ints.get("world resource mining").copied().unwrap_or(0);
    if kind == 0 {
        return true;
    }
    let mut level = game.sim.resource_level(kind, w).clamp(0.0, 1.0);
    let num = |r: &kenshi_data::GameData, k: &str| r.floats.get(k).copied().or_else(|| r.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
    let farm = b.refs("farm data").first().and_then(|(s, _)| data.get(s));
    if let Some(fd) = farm {
        level = if level <= num(fd, "minimum fertility") { 0.0 } else { (1.0 - (1.0 - level) * num(fd, "fertility effect")).max(0.0) };
    }
    let mut ok = level >= RESOURCE_MIN;
    if let Some(fd) = farm {
        let fit = if kenshi_world::interior::building_at(&game.sim.inner, w).is_some() {
            1.0
        } else {
            game.sim.resources_at(w[0], w[2]).map_or(1.0, |res| num(res, "arid") * num(fd, "arid") + num(res, "green") * num(fd, "green") + num(res, "swamp") * num(fd, "swamp"))
        };
        ok &= fit >= RESOURCE_MIN;
    }
    ok
}

/// What a wall preview knows of the line it is laid in (PreviewBuilding_Wall): none for a
/// building that does not link together; a wall on its own (+0x158 none) whether the cursor
/// snapped it to a wall end (+0x164 above 0, F033633); a wall in a run being laid (+0x158,
/// F033634), the run.
pub enum WallCtx<'a> {
    None,
    Single { snapped: bool },
    Run(Run<'a>),
}

/// @fn F033634
///
/// A wall run being laid (PreviewBuilding_Wall +0x158): its first link point (+0x28) and
/// whether it was snapped to a wall end there (+0x40, the first preview's +0x164 above 0), its
/// last (+0x44) and whether that was snapped (+0x5c), its pieces' lengths (+0x138, in order) and
/// which piece this one is (+0x160).
pub struct Run<'a> {
    pub start: Vec3,
    pub start_linked: bool,
    pub end: Vec3,
    pub end_linked: bool,
    pub lens: &'a [f32],
    pub index: usize,
}

/// F033614's reach of a run's end to the wall met (0x1416abf04: 400, squared) and how far into
/// the run from that end its pieces may overlap that wall (0x1416a1c88).
const RUN_END_REACH_SQ: f32 = 400.0;
const RUN_END_LENGTH: f32 = 120.0;

/// @fn F033614
///
/// Whether the piece of run `run` may overlap the wall whose link points are `a` and `b`
/// (scene units): the run's first point snapped (+0x40) and within 20 units of either, and the
/// piece among the run's first 120 units (the pieces from the first until their lengths reach
/// 120); or its last point snapped (+0x5c) and within 20 of either, and the piece among the
/// last 120 units or the first piece. (Kenshi's search for the first piece to count from never
/// runs: it stops while its index is 0, so it counts from piece 0. Its case of a run whose
/// shortest section is SHORT reads the section's length, an int, as a float, near 0, so the
/// reach stays 20.)
fn run_meets(run: &Run, a: Vec3, b: Vec3) -> bool {
    let near = |p: Vec3| p.distance_squared(a) < RUN_END_REACH_SQ || p.distance_squared(b) < RUN_END_REACH_SQ;
    let near_start = run.start_linked && near(run.start);
    let near_end = run.end_linked && near(run.end);
    let n = run.lens.len();
    let mut first = 0;
    let mut sum = 0.0;
    while first < n {
        sum += run.lens[first];
        first += 1;
        if sum >= RUN_END_LENGTH {
            break;
        }
    }
    let mut last = n as i32 - 1;
    let mut k = n as i32 - 1;
    let mut sum = 0.0;
    while k >= 0 {
        sum += run.lens[k as usize];
        last -= 1;
        k -= 1;
        if sum >= RUN_END_LENGTH {
            break;
        }
    }
    (near_start && run.index < first) || (near_end && (run.index as i32 > last || run.index == 0))
}

/// F036171's overlap query's collision groups (NxScene overlapOBBShapes' active groups,
/// 0x0fffde40): 6, 9 - 12 and 14 - 27; not the doors' (5) nor 13.
const FOOTPRINT_GROUPS: u32 = 0x0fff_de40;

/// Footprint boxes and collision of each building record, read once
/// (`kenshi_render::zone::footprint_boxes`, `building_collision`).
type Boxes = Vec<(Vec3, Vec3, Quat)>;
type Collision = Vec<(Transform, std::sync::Arc<kenshi_physics::world::Solids>, u8)>;
fn record_shapes(game: &Game, record: &str) -> (std::sync::Arc<Boxes>, std::sync::Arc<Collision>) {
    use std::sync::{Arc, Mutex, OnceLock};
    type Cache = Mutex<HashMap<String, (Arc<Boxes>, Arc<Collision>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(s) = cache.lock().ok().and_then(|c| c.get(record).cloned()) {
        return s;
    }
    let s = match game.sim.data.get(record) {
        Some(r) => (
            Arc::new(kenshi_render::zone::footprint_boxes(&game.sim.data, &game.res, r)),
            Arc::new(kenshi_render::zone::building_collision(&game.sim.data, &game.res, &game.root, r)),
        ),
        None => Default::default(),
    };
    if let Ok(mut c) = cache.lock() {
        c.insert(record.to_string(), s.clone());
    }
    s
}

/// A building whose collision is in a footprint's way: its record, position and orientation
/// (scene units), for the wall preview's test of what it meets (F033618).
struct Owner<'a> {
    record: &'a str,
    at: Vec3,
    rot: Quat,
}

/// @fn F036190
/// @fn F036171
/// @fn F036133
///
/// Whether building `b` standing at scene point `at` turned `yaw` is clear of the other
/// buildings (PreviewBuilding +0x88: every footprint's F036190):
/// - each of its footprint boxes (`kenshi_render::zone::footprint_boxes`) against the PhysX
///   shapes it overlaps (F036171, overlapOBBShapes on groups `FOOTPRINT_GROUPS`): a shape of no
///   object or of a map feature (itemType 69, PhysX group 14) is passed; inside a building
///   (`host`: interior furniture in its shell, the preview +0xd8) the ground floor's shapes
///   (group 9) are passed too (floor picking, the world's +0x1e4, is 0 here, so no upper floor's
///   shapes are weighed for thinness); any other shape's building stops it unless the preview
///   lets it (vtable +0xd8: a building preview, F036133, lets only its +0x50 building, which
///   build mode leaves empty; a wall preview, F033618, a wall or gate it meets as it may,
///   `wall_meets`);
/// - against the other previews being placed (F029257's list) with the wall's leave (F033619);
///   build mode here places one preview, and a run's pieces are all of one run, which F033619
///   lets through;
/// - against the use nodes' boxes within 100 units of its position (F031805's `NearNodes`):
///   any one it overlaps stops it.
/// (assumption) A shape's object: the zones' building of each collision piece (none for a
/// piece of none); the foliage's collision (groups 6 and 14) carries none (F041802's actors).
/// (not ported) F036171's leave for an upper floor's shapes thinner than 20 (groups 10 up to
/// the floor shown, inside a building): its thickness from two rays along the building's up
/// axis through the shape's bounds.
fn footprints_clear(game: &Game, b: &kenshi_data::GameData, at: Vec3, yaw: f32, host: Option<usize>, wall: &WallCtx, near: &NearNodes) -> bool {
    let obbs = footprint_obbs(game, b, at, yaw);
    if obbs.is_empty() {
        return true;
    }
    boxes_clear(game, &obbs, at, host, wall) && !obbs.iter().any(|o| near.values().flatten().any(|n| kenshi_physics::obb::obb_obb(o, n)))
}

/// Building `b`'s footprint boxes standing at scene point `at` turned `yaw` (F036156).
fn footprint_obbs(game: &Game, b: &kenshi_data::GameData, at: Vec3, yaw: f32) -> Vec<kenshi_physics::obb::Obb> {
    let (boxes, _) = record_shapes(game, &b.string_id);
    let turn = Quat::from_rotation_y(yaw);
    boxes
        .iter()
        .map(|(c, h, r)| kenshi_physics::obb::Obb { centre: at + turn * *c, half: *h, rot: Mat3::from_quat(turn * *r) })
        .collect()
}

/// @fn F036171
///
/// Whether boxes `obbs` of a preview standing at scene point `at` are clear of the buildings'
/// collision (F036171 on each, as `footprints_clear` says).
fn boxes_clear(game: &Game, obbs: &[kenshi_physics::obb::Obb], at: Vec3, host: Option<usize>, wall: &WallCtx) -> bool {
    // their reach round `at`
    let reach = obbs.iter().map(|o| (o.centre - at).length() + o.half.length()).fold(0.0f32, f32::max);
    let passed = |group: u8| group >= 32 || FOOTPRINT_GROUPS & (1u32 << group) == 0 || group == kenshi_render::zone::FEATURE_GROUP || (host.is_some() && group == 9);
    let hits = |frame: &bevy::math::Affine3A, solids: &kenshi_physics::world::Solids| obbs.iter().any(|o| kenshi_physics::obb::obb_solids(o, frame, solids));
    let near = |frame: &bevy::math::Affine3A, solids: &kenshi_physics::world::Solids| {
        let s = frame.matrix3.x_axis.length().max(frame.matrix3.y_axis.length()).max(frame.matrix3.z_axis.length());
        let r = solids.items.iter().map(|(p, _, e)| Vec3::from(p.translation).length() + e.length()).fold(0.0f32, f32::max) * s;
        (Vec3::from(frame.translation) - at).length() < r + reach
    };
    // the zones' buildings
    for z in std::iter::once(&game.zone).chain(game.zones.values()) {
        for (k, (t, solids)) in z.collision.iter().enumerate() {
            let group = z.collision_group.get(k).copied().unwrap_or(9);
            let Some(owner) = z.collision_building.get(k).copied().flatten() else { continue };
            if passed(group) {
                continue;
            }
            let frame = t.compute_affine();
            if !near(&frame, solids) || !hits(&frame, solids) {
                continue;
            }
            let Some(p) = game.sim.placed.get(owner) else { continue };
            let [w, x, y, zq] = p.rotation;
            let o = Owner { record: &p.building, at: Vec3::from(p.position) - game.zone.origin, rot: Quat::from_xyzw(x, y, zq, w).normalize() };
            if !wall_meets(game, wall, &o) {
                foot_debug(game, &o, group);
                return false;
            }
        }
    }
    // the player's buildings (an unfinished one's groups 14 on, F037849)
    for pb in &game.sim.buildings {
        let (_, coll) = record_shapes(game, &pb.record);
        let place = Transform::from_translation(Vec3::from(pb.at) - game.zone.origin).with_rotation(Quat::from_rotation_y(pb.yaw));
        for (local, solids, group) in coll.iter() {
            let group = if pb.done { *group } else { group + 14 };
            if passed(group) {
                continue;
            }
            let frame = (place * *local).compute_affine();
            if !near(&frame, solids) || !hits(&frame, solids) {
                continue;
            }
            let o = Owner { record: &pb.record, at: Vec3::from(pb.at) - game.zone.origin, rot: Quat::from_rotation_y(pb.yaw) };
            if !wall_meets(game, wall, &o) {
                foot_debug(game, &o, group);
                return false;
            }
        }
    }
    true
}

/// A use node's box half extents (F031795's NxBox: extents (5, 10, 5); F036218 sets a
/// FootprintNode's Aabb from (-2.5, 0, -2.5) to (2.5, 10, 2.5), 0x1416c5020 x -0.5 / 0.5 and
/// 0x14167fad4, and F036160 takes its full size as the NxBox's extents, so the same).
const USE_NODE_HALF: Vec3 = Vec3::new(5.0, 10.0, 5.0);
/// F031805's reach of the use nodes round a preview (0x14168dae4: 10000, squared).
const USE_NODE_REACH_SQ: f32 = 10000.0;
/// F036189: an outdoor use node's ground within this of its foot (0x141685344).
const USE_NODE_GROUND: f32 = 40.0;
/// F031787's ray down over a use node of a building in another (its box centre raised by
/// 0x141683188) and the PhysX groups it meets (0xf9e00: 9 - 12, 15 - 19).
const USE_NODE_RAY_RISE: f32 = 20.0;
const USE_NODE_RAY_GROUPS: u32 = 0x000f_9e00;
/// F031787's overlap query's groups (0x87fde40).
const USE_NODE_GROUPS: u32 = 0x087f_de40;

/// The building a use node in the world belongs to (UsageNode +0xd0): a zone placement and
/// which of its buildings (`kenshi_world::nodes::UseNode::owner`), or a player's building.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum NodeOwner {
    Placed(usize, usize),
    Player(usize),
}

/// F031805's answer: the usable use nodes' boxes round a point, by the building they belong to.
type NearNodes = std::collections::BTreeMap<NodeOwner, Vec<kenshi_physics::obb::Obb>>;

/// The interior and exterior layouts, read once (the sim's own are not public).
fn layouts(game: &Game) -> &'static kenshi_world::nodes::Layouts {
    static L: std::sync::OnceLock<kenshi_world::nodes::Layouts> = std::sync::OnceLock::new();
    L.get_or_init(|| kenshi_world::nodes::Layouts::load(&game.sim.install))
}

/// @fn F031795
///
/// A UsageNode's box (scene units): centred 10 over its position (not turned), half extents
/// (5, 10, 5), turned as the node; for a building in another (F031795: +0xd8 none and the
/// building's parent, vtable +0x1d8, not NULL_ITEM) 1 lower and its centre 0.5 higher.
/// (assumption) +0xd8, the owner handle's +8, is none for every node a building makes.
fn world_node_obb(game: &Game, n: &kenshi_world::nodes::UseNode) -> kenshi_physics::obb::Obb {
    let [w, x, y, z] = n.rotation;
    let mut centre = Vec3::from(n.position) - game.zone.origin + Vec3::Y * 10.0;
    let mut half = USE_NODE_HALF;
    if n.inside {
        half.y -= 1.0;
        centre.y += 0.5;
    }
    kenshi_physics::obb::Obb { centre, half, rot: Mat3::from_quat(Quat::from_xyzw(x, y, z, w).normalize()) }
}

/// @fn F031787
///
/// Whether a UsageNode is usable (+0x170): a node of a building in another needs a floor of
/// PhysX groups 9 - 12 or 15 - 19 under its box (a ray straight down from 20 over its centre,
/// F050585); then no shape of groups `USE_NODE_GROUPS` overlapping its box may be of another
/// object than its building (overlapOBBShapes, then each shape's own test).
/// (stand-in) The zones' collision carries its placement's building (`collision_building`), so
/// the shell's own collision passes a piece of furniture's node in it; a piece of no building
/// (a map feature, foliage) is another object.
/// (assumption) Kenshi works +0x170 out as the node is made and kept; here as it is asked.
fn world_node_usable(game: &Game, owner: NodeOwner, obb: &kenshi_physics::obb::Obb, inside: bool) -> bool {
    if inside && game.statics.raycast_groups(obb.centre + Vec3::Y * USE_NODE_RAY_RISE, Vec3::NEG_Y, 1.0e7, USE_NODE_RAY_GROUPS).is_none() {
        return false;
    }
    let (lo, hi) = obb.bounds();
    let reach = (hi - lo).length() * 0.5;
    let taken = |group: u8| group < 32 && USE_NODE_GROUPS & (1u32 << group) != 0;
    let near = |frame: &bevy::math::Affine3A, solids: &kenshi_physics::world::Solids| {
        let s = frame.matrix3.x_axis.length().max(frame.matrix3.y_axis.length()).max(frame.matrix3.z_axis.length());
        let r = solids.items.iter().map(|(p, _, e)| Vec3::from(p.translation).length() + e.length()).fold(0.0f32, f32::max) * s;
        (Vec3::from(frame.translation) - obb.centre).length() < r + reach
    };
    for z in std::iter::once(&game.zone).chain(game.zones.values()) {
        for (k, (t, solids)) in z.collision.iter().enumerate() {
            let group = z.collision_group.get(k).copied().unwrap_or(9);
            if !taken(group) {
                continue;
            }
            let of = z.collision_building.get(k).copied().flatten();
            if matches!(owner, NodeOwner::Placed(p, _) if of == Some(p)) {
                continue;
            }
            let frame = t.compute_affine();
            if near(&frame, solids) && kenshi_physics::obb::obb_solids(obb, &frame, solids) {
                return false;
            }
        }
    }
    for (i, pb) in game.sim.buildings.iter().enumerate() {
        if owner == NodeOwner::Player(i) {
            continue;
        }
        let (_, coll) = record_shapes(game, &pb.record);
        let place = Transform::from_translation(Vec3::from(pb.at) - game.zone.origin).with_rotation(Quat::from_rotation_y(pb.yaw));
        for (local, solids, group) in coll.iter() {
            let group = if pb.done { *group } else { group + 14 };
            if !taken(group) {
                continue;
            }
            let frame = (place * *local).compute_affine();
            if near(&frame, solids) && kenshi_physics::obb::obb_solids(obb, &frame, solids) {
                return false;
            }
        }
    }
    true
}

/// @fn F031805
///
/// The usable use nodes (+0x170, `world_node_usable`) whose position is within 100 units of
/// scene point `at` (squared distance 10000), boxes by the building they belong to (F031805
/// over the UsageNode manager's list, 0x1421345c8 +0x90): those of the zones' placements
/// (`kenshi_world::nodes::placed_use_nodes`; a bought building's furniture was destroyed,
/// F037770, and with it its nodes) and of the player's confirmed buildings (F038256 as each is
/// made; one placed but not confirmed is still a preview, `other_previews`).
/// A node with no box (its record has no "parts") is taken with an empty box: it meets nothing.
fn near_use_nodes(game: &Game, at: Vec3) -> NearNodes {
    let w = at + game.zone.origin;
    let mut out = NearNodes::new();
    let mut take = |game: &Game, owner: NodeOwner, pos: [f32; 3], obb: kenshi_physics::obb::Obb, inside: bool, boxed: bool| {
        if Vec3::from(pos).distance_squared(w) > USE_NODE_REACH_SQ || !world_node_usable(game, owner, &obb, inside) {
            return;
        }
        let obb = if boxed { obb } else { kenshi_physics::obb::Obb { centre: Vec3::splat(f32::MAX), half: Vec3::ZERO, rot: Mat3::IDENTITY } };
        out.entry(owner).or_default().push(obb);
    };
    let placed = &game.sim.placed;
    // a placement's furniture stays within its building's reach (assumption: 5000 units)
    let keep = |p: usize| (placed[p].position[0] - w.x).hypot(placed[p].position[2] - w.z) < 5000.0;
    let gone = |p: usize| game.sim.bought(p) || placed[p].parent.is_some_and(|h| placed.iter().position(|q| q.handle == Some(h)).is_some_and(|q| game.sim.bought(q)) && placed[p].mounted.is_none());
    for n in kenshi_world::nodes::placed_use_nodes(&game.sim.data, layouts(game), placed, keep) {
        let (p, k) = n.owner;
        if (k > 0 && game.sim.bought(p)) || (k == 0 && placed[p].parent.is_some() && gone(p)) {
            continue;
        }
        take(game, NodeOwner::Placed(p, k), n.position, world_node_obb(game, &n), n.inside, n.boxed);
    }
    for (i, pb) in game.sim.buildings.iter().enumerate().filter(|(_, pb)| pb.confirmed) {
        let Some(r) = game.sim.data.get(&pb.record) else { continue };
        let turn = Quat::from_rotation_y(pb.yaw);
        let inside = interior_furniture(r) && host_any(game, Vec3::from(pb.at) - game.zone.origin).is_some();
        for (np, [qw, qx, qy, qz], boxed) in kenshi_world::nodes::use_nodes(&game.sim.data, r) {
            let pos = Vec3::from(pb.at) + turn * Vec3::from(np);
            let rot = turn * Quat::from_xyzw(qx, qy, qz, qw).normalize();
            let n = kenshi_world::nodes::UseNode { position: pos.to_array(), rotation: [rot.w, rot.x, rot.y, rot.z], owner: (i, 0), inside, boxed };
            take(game, NodeOwner::Player(i), n.position, world_node_obb(game, &n), inside, boxed);
        }
    }
    out
}

/// @fn F036218
/// @fn F036160
///
/// Building `b`'s FootprintNodes standing at scene point `at` turned `yaw` (F036234: one for
/// each of its use nodes, `kenshi_world::nodes::use_nodes`): boxes of half extents (5, 10, 5)
/// centred 5 over the node along its own up, turned as the node.
fn preview_use_nodes(game: &Game, b: &kenshi_data::GameData, at: Vec3, yaw: f32) -> Vec<(Vec3, kenshi_physics::obb::Obb)> {
    let turn = Quat::from_rotation_y(yaw);
    kenshi_world::nodes::use_nodes(&game.sim.data, b)
        .into_iter()
        .map(|(p, [w, x, y, z], _)| {
            let pos = at + turn * Vec3::from(p);
            let q = turn * Quat::from_xyzw(x, y, z, w).normalize();
            (pos, kenshi_physics::obb::Obb { centre: pos + q * Vec3::new(0.0, 5.0, 0.0), half: USE_NODE_HALF, rot: Mat3::from_quat(q) })
        })
        .collect()
}

/// @fn F029257
///
/// The other previews being placed (F029257's list): the player's buildings placed but not yet
/// confirmed, which Kenshi keeps as previews until the placing is confirmed; each one's
/// FootprintNodes and footprint boxes.
/// (assumption) The preview being moved is not on the list: F036191 does not pass over its own,
/// and a preview's footprint commonly overlaps its own use nodes (an Animal Feeder's nodes are
/// 10 units from its centre, its footprint 16 x 7 half), so with its own on the list nothing
/// with use nodes could be placed.
fn other_previews(game: &Game) -> Vec<(Vec<kenshi_physics::obb::Obb>, Vec<kenshi_physics::obb::Obb>)> {
    game.sim
        .buildings
        .iter()
        .filter(|pb| !pb.confirmed)
        .filter_map(|pb| {
            let r = game.sim.data.get(&pb.record)?;
            let at = Vec3::from(pb.at) - game.zone.origin;
            Some((preview_use_nodes(game, r, at, pb.yaw).into_iter().map(|(_, n)| n).collect(), footprint_obbs(game, r, at, pb.yaw)))
        })
        .collect()
}

/// @fn F036191
///
/// Whether a preview's footprint box `o` blocks another building's use nodes (PreviewBuilding
/// +0x8e): it overlaps every one of another preview's FootprintNodes (`previews`), or every near
/// use node of a building in the world (`near`, F031805's; any one met already stops it as too
/// close, F036190).
fn blocks_use_nodes(o: &kenshi_physics::obb::Obb, previews: &[(Vec<kenshi_physics::obb::Obb>, Vec<kenshi_physics::obb::Obb>)], near: &NearNodes) -> bool {
    let all = |v: &mut dyn Iterator<Item = &kenshi_physics::obb::Obb>| {
        let mut any = false;
        for n in v {
            if !kenshi_physics::obb::obb_obb(o, n) {
                return false;
            }
            any = true;
        }
        any
    };
    previews.iter().any(|(nodes, _)| all(&mut nodes.iter())) || near.values().any(|v| all(&mut v.iter()))
}

/// @fn F036189
///
/// Whether a preview's FootprintNode `n` (its node at scene point `pos`) may be used (its
/// vtable +0x10): clear of the buildings' collision (F036171, as a footprint box); with no
/// building round the preview (+0xd8) on the navmesh (F032171) with the ground within 40 of
/// its foot (F050525 under its box centre against the centre less half its height of 10);
/// meeting no near use node of the world (`near`); and meeting no footprint box of another
/// preview (`previews`; a building preview lets none, F036133).
fn preview_node_usable(game: &Game, n: &kenshi_physics::obb::Obb, at: Vec3, host: Option<usize>, wall: &WallCtx, near: &NearNodes, previews: &[(Vec<kenshi_physics::obb::Obb>, Vec<kenshi_physics::obb::Obb>)]) -> bool {
    if !boxes_clear(game, std::slice::from_ref(n), at, host, wall) {
        return false;
    }
    if host.is_none() {
        let c = n.centre;
        let m = kenshi_world::navmesh::METRES;
        let on = game.sim.nav.vertical_face(((c + game.zone.origin) * m).to_array(), 500.0).is_some();
        if !on || (game.ground(c.x, c.z) - (c.y - USE_NODE_HALF.y * 0.5)).abs() > USE_NODE_GROUND {
            return false;
        }
    }
    !near.values().flatten().any(|w| kenshi_physics::obb::obb_obb(n, w)) && !previews.iter().flat_map(|(_, parts)| parts).any(|p| kenshi_physics::obb::obb_obb(n, p))
}

/// @fn F036227
/// @fn F036211
///
/// Whether a preview with use nodes has none it can be used from (PreviewBuilding +0x8d
/// cleared, and +0x88 with it): each FootprintNode is marked 1 when the building round its node
/// (F036211; `host_any` for interior furniture, none otherwise) is not the preview's (+0xd8),
/// else 2 when `preview_node_usable` says no; none marked 0 is none valid. A preview with no use
/// nodes keeps +0x8d. F036227 marks them only once the preview is otherwise placeable.
fn no_usable_nodes(game: &Game, own: &[(Vec3, kenshi_physics::obb::Obb)], inner: bool, at: Vec3, host: Option<usize>, wall: &WallCtx, near: &NearNodes, previews: &[(Vec<kenshi_physics::obb::Obb>, Vec<kenshi_physics::obb::Obb>)]) -> bool {
    !own.is_empty()
        && !own.iter().any(|(pos, n)| {
            let building = if inner { host_any(game, *pos) } else { None };
            building == host && preview_node_usable(game, n, at, host, wall, near, previews)
        })
}

/// @fn F036227
/// @fn F050591
///
/// Whether a preview's parts are all on the floor shown (PreviewBuilding +0x8a), asked for a
/// preview in a building (+0xd8): with floor `floor` (the world's +0x1e4) above the ground
/// floor, a ray straight up from each footprint box's centre meeting the building floors up to
/// it (PhysX groups 9 and 10, then 11 and 12 for floors 2 and 3) is a part under the floor
/// shown.
fn on_floor_shown(game: &Game, obbs: &[kenshi_physics::obb::Obb], floor: i32) -> bool {
    if floor == 0 {
        return true;
    }
    let mut mask = if floor > 0 { 0x600 } else { 0x200 };
    if floor > 1 {
        mask |= 0x800;
    }
    if floor > 2 {
        mask |= 0x1000;
    }
    !obbs.iter().any(|o| game.statics.raycast_groups(o.centre, Vec3::Y, 1.0e7, mask).is_some())
}

/// (testing) KENSHI_FOOT_DEBUG: the building a footprint met written out.
fn foot_debug(game: &Game, o: &Owner, group: u8) {
    if std::env::var("KENSHI_FOOT_DEBUG").is_ok() {
        let name = game.sim.data.get(o.record).map_or("?", |r| r.name.as_str());
        eprintln!("footprint met {name} (group {group}) at {:?}", (o.at + game.zone.origin).to_array().map(|v| v as i32));
    }
}

/// @fn F033618
///
/// Whether a preview may overlap building `o` (its vtable +0xd8): a building preview never
/// (F036133: only its +0x50 building, none in build mode); a wall preview a wall or gate
/// (WallBuilding / GatewayBuilding, vtable +0x2c8 / +0x3d8: a building that "links together")
/// when the wall on its own was snapped to a wall end (+0x164 above 0), or in a run when that
/// wall is a CONNECTOR or LOWER_WEDGE ("link type" 1, 2) or its link points meet the run's
/// snapped ends as F033614 lets them (`run_meets`; its ends its position and its position + its
/// orientation x (0, 0, its length), F036126).
fn wall_meets(game: &Game, wall: &WallCtx, o: &Owner) -> bool {
    let Some(r) = game.sim.data.get(o.record) else { return false };
    if !links(r) {
        return false;
    }
    match wall {
        WallCtx::None => false,
        WallCtx::Single { snapped } => *snapped,
        WallCtx::Run(run) => {
            let (kind, len) = link_of(r);
            if kind == 1 || kind == 2 {
                return true;
            }
            run_meets(run, o.at, o.at + o.rot * Vec3::new(0.0, 0.0, len))
        }
    }
}

/// @fn F036251
/// @fn F036227
/// @fn F036236
///
/// Why building `b` with footprint `half` may not stand at scene point `at` turned `yaw`, in
/// the order the build mode's click (F036251) says it, from the preview's flags (F036227):
/// - too close to a town (+0x90, `town_too_close`; cleared for interior furniture or a node,
///   +0x109, in its building): "Can't build too close to another town.", or in a building
///   "Can't place in a building you don't own.";
/// - no resource there (+0x108, `has_resources`): "No resources at this location, mining
///   would be pointless.", a farm's "This crop will not grow in this environment.";
/// - inside or out (+0x8b): interior furniture or a node needs a building of the player's round
///   it (F036211), "Must be placed inside a building."; a built one, "Cannot build inside
///   incomplete buildings."; a rain collector (+0x7c, BF_RAIN_COLLECTOR) under a roof, "Must
///   be placed outside or on a roof.";
/// - too close to another building (+0x88, its footprint boxes against the buildings'
///   collision and the use nodes round it, `footprints_clear`; a wall run goes only where all
///   its sections may, F033610): "Too close to another building.";
/// - characters in the way (+0x89): "There are characters in the way.";
/// - blocking another building's use nodes (+0x8e, F036191 over its footprints,
///   `blocks_use_nodes`): "The building blocks another building use nodes.";
/// - parts on invalid ground (+0x8f): "The building has one or more parts on invalid ground.";
/// - parts under the floor shown (+0x8a, in a building, `on_floor_shown`): "Invalid placing
///   floor number. Change to the correct floor to place it in that position.";
/// - ground not level enough (vtable +0x88, +0x8c): "Ground needs to be more level.";
/// - once all of those pass, no use node it can be used from (+0x8d, `no_usable_nodes`; said
///   in +0x88's place, before "Too close to another building."): "No valid usage nodes.".
///
/// (assumption) The checks stand on the port's own measures: the building a piece of furniture
/// is in is within 60% of a shell's footprint radius; a rain collector inside one is under its
/// roof; a character is in the way within the
/// footprint; a part is on invalid ground under water; the slope is the footprint's rise over
/// its width against its "max slope" (degrees).
/// `floor` is the floor shown (the world's +0x1e4, `OpenBuildings::floor`).
/// (not ported) The blue-node places of node buildings (vtable +0x28) and the interior edit
/// mode (+0x298 of the game world, F036242 "Nope - You are in interior edit mode", F036202):
/// the port has no interior edit mode.
fn placement_problem(game: &Game, b: &kenshi_data::GameData, at: Vec3, yaw: f32, half: Vec2, wall: &WallCtx, floor: i32) -> Option<&'static str> {
    // its position (its footprint boxes are placed from it); a wall's middle along its link axis
    // from it, for the checks still taken over its footprint's rectangle
    let at_foot = at;
    let at = footprint_middle(b, at, yaw);
    let flag = |k: &str| b.bools.get(k).copied().unwrap_or(false);
    let w3 = at + game.zone.origin;
    let w = [w3.x, w3.y, w3.z];
    // +0x109: placed inside (interior furniture, a node); +0x7c: needs the sky
    let inner = flag("is interior furniture") || flag("is node");
    let rain = kenshi_game::production::function_of(&game.sim.data, b).is_some_and(|(_, f)| f == BF_RAIN_COLLECTOR);
    let host = host_any(game, at);
    let host_done = host.is_some_and(|k| game.sim.buildings[k].done);
    let inside_ok = if inner { host_done } else { !(rain && host.is_some()) };
    // +0x90
    if town_too_close(game, b, w).is_some() && !(inside_ok && inner) {
        return Some(if inner && host.is_some() { "Can't place in a building you don't own." } else { "Can't build too close to another town." });
    }
    // +0x108
    if !has_resources(game, b, w) {
        return Some(if b.refs("farm data").is_empty() { "No resources at this location, mining would be pointless." } else { "This crop will not grow in this environment." });
    }
    // +0x8b
    if !inside_ok {
        return Some(if inner && host.is_some() && !host_done {
            "Cannot build inside incomplete buildings."
        } else if rain {
            "Must be placed outside or on a roof."
        } else {
            "Must be placed inside a building."
        });
    }
    // +0x88: too close to another building (F036190 over its footprints, with the use nodes
    // round it, F031805)
    let host_in = if inner { host } else { None };
    let near = near_use_nodes(game, at_foot);
    if !footprints_clear(game, b, at_foot, yaw, host_in, wall, &near) {
        return Some("Too close to another building.");
    }
    // +0x89: characters in the way
    let rot = Quat::from_rotation_y(yaw);
    let in_way = game.sim.folk.iter().filter(|p| !p.dead && !p.away).any(|p| {
        let q = Vec3::from(p.mover.position_units()) - game.zone.origin - at;
        let l = rot.inverse() * q;
        l.x.abs() < half.x && l.z.abs() < half.y && l.y.abs() < 100.0
    });
    if in_way {
        return Some("There are characters in the way.");
    }
    // +0x8e: blocks another building's use nodes (F036191 over its footprints)
    let own = preview_use_nodes(game, b, at_foot, yaw);
    let foot = footprint_obbs(game, b, at_foot, yaw);
    let previews = other_previews(game);
    // (testing) KENSHI_NODE_DEBUG: the use nodes weighed written out
    if std::env::var("KENSHI_NODE_DEBUG").is_ok() {
        let usable = own.iter().filter(|(pos, n)| (if inner { host_any(game, *pos) } else { None }) == host_in && preview_node_usable(game, n, at_foot, host_in, wall, &near, &previews)).count();
        eprintln!("use nodes: {} {} of its own usable; near: {:?}; other previews {}", own.len(), usable, near.iter().map(|(o, v)| (*o, v.len())).collect::<Vec<_>>(), previews.len());
        for (_, n) in &own {
            let c = n.centre;
            let m = kenshi_world::navmesh::METRES;
            let on = game.sim.nav.vertical_face(((c + game.zone.origin) * m).to_array(), 500.0).is_some();
            eprintln!("  node {:?}: clear {} on mesh {on} ground {:.1} foot {:.1}", (c + game.zone.origin).to_array().map(|v| v as i32), boxes_clear(game, std::slice::from_ref(n), at_foot, host_in, wall), game.ground(c.x, c.z), c.y - 5.0);
        }
    }
    if foot.iter().any(|o| blocks_use_nodes(o, &previews, &near)) {
        return Some("The building blocks another building use nodes.");
    }
    // the use nodes, once the rest passes (F036227 marks them only then)
    let nodes = |why: Option<&'static str>| match why {
        None if no_usable_nodes(game, &own, inner, at_foot, host_in, wall, &near, &previews) => Some("No valid usage nodes."),
        why => why,
    };
    // +0x8a: under the floor shown, in a building (its +0xd8)
    let floor_ok = host_in.is_none() || on_floor_shown(game, &foot, floor);
    if inner {
        return nodes(if floor_ok { None } else { Some("Invalid placing floor number. Change to the correct floor to place it in that position.") });
    }
    // +0x8f and the slope (vtable +0x88, +0x8c)
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (0.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
        let p = at + rot * Vec3::new(x * half.x, 0.0, z * half.y);
        let y = game.ground(p.x, p.z);
        lo = lo.min(y);
        hi = hi.max(y);
    }
    if lo + game.zone.origin.y < kenshi_render::water_material::WATER_HEIGHT {
        return Some("The building has one or more parts on invalid ground.");
    }
    if !floor_ok {
        return Some("Invalid placing floor number. Change to the correct floor to place it in that position.");
    }
    let max_slope = b.floats.get("max slope").copied().or_else(|| b.ints.get("max slope").map(|&v| v as f32)).unwrap_or(10.0);
    let across = 2.0 * half.x.max(half.y);
    if ((hi - lo) / across).atan().to_degrees() > max_slope {
        return Some("Ground needs to be more level.");
    }
    nodes(None)
}

/// Whether building `b` with footprint `half` may stand at scene point `at` turned `yaw`.
fn may_place(game: &Game, b: &kenshi_data::GameData, at: Vec3, yaw: f32, half: Vec2, wall: &WallCtx, floor: i32) -> bool {
    placement_problem(game, b, at, yaw, half, wall, floor).is_none()
}

/// The window's lists, buttons and keys, and placing with the mouse.
#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    mut mode: ResMut<BuildMode>,
    mut game: ResMut<Game>,
    mut clicks: MessageReader<GuiClick>,
    rows: Query<(&Interaction, &ListRow), Changed<Interaction>>,
    ui: kenshi_gui::ui::OnGui,
    buttons: Res<ButtonInput<MouseButton>>,
    act: super::bindings::Actions,
    windows: Query<&Window>,
    cams: Query<(&Camera, &GlobalTransform), MainCam>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut transforms: Query<&mut Transform>,
    time: Res<Time>,
    mut sound: Option<ResMut<super::sound::Sound>>,
    shown: Option<Res<super::OpenBuildings>>,
) {
    // the floor shown (the world's +0x1e4)
    let floor = shown.as_ref().map_or(0, |o| o.floor);
    if mode.looks.is_none() {
        let mat = |c: Color| StandardMaterial { base_color: c, alpha_mode: AlphaMode::Blend, unlit: true, cull_mode: None, ..default() };
        mode.looks = Some(Looks { ok: materials.add(mat(Color::srgba(0.3, 0.9, 0.35, 0.45))), bad: materials.add(mat(Color::srgba(0.95, 0.2, 0.15, 0.45))) });
    }
    let BuildMode { open, meshes: cache, looks, .. } = &mut *mode;
    let Some(o) = open.as_mut() else {
        clicks.clear();
        return;
    };
    let looks = looks.as_ref().unwrap();
    // the lists
    let mut changed = false;
    for (i, row) in &rows {
        if *i != Interaction::Pressed {
            continue;
        }
        match row.0 {
            0 if o.cat != row.1 => {
                o.cat = row.1;
                o.chosen = None;
                changed = true;
            }
            1 => {
                o.chosen = Some(row.1);
                changed = true;
            }
            _ => {}
        }
    }
    // the buttons and keys
    let mut confirm = act.just("build_apply");
    let mut undo = act.just("build_undo");
    for c in clicks.read() {
        match c.name.as_str() {
            "ConfirmButton" => confirm = true,
            "UndoButton" => undo = true,
            "BuldingTypePrevButton" | "BuldingTypeNextButton" if !o.list.is_empty() => {
                let n = o.list.len();
                let k = o.chosen.unwrap_or(0);
                o.chosen = Some(if c.name.ends_with("PrevButton") { (k + n - 1) % n } else { (k + 1) % n });
                changed = true;
            }
            _ => {}
        }
    }
    if changed {
        refill(&mut commands, o, &game);
    }
    if confirm {
        for b in game.sim.buildings.iter_mut() {
            b.confirmed = true;
        }
    }
    if undo && game.sim.buildings.last().is_some_and(|b| !b.confirmed) {
        game.sim.buildings.pop();
    }
    if act.held("build_rotate_left") {
        o.yaw += std::f32::consts::FRAC_PI_2 * time.delta_secs();
    }
    if act.held("build_rotate_right") {
        o.yaw -= std::f32::consts::FRAC_PI_2 * time.delta_secs();
    }
    // the message's time
    if let Some((e, t)) = o.message.as_mut() {
        *t -= time.delta_secs();
        if *t <= 0.0 {
            commands.entity(*e).despawn();
            o.message = None;
        }
    }
    // the ghost
    let chosen = o.chosen.and_then(|k| o.list.get(k)).cloned();
    if o.ghost.as_ref().map(|g| Some(&g.1)) != Some(chosen.as_ref()) {
        if let Some((g, _, _)) = o.ghost.take() {
            commands.entity(g).despawn();
        }
        if let Some(rec) = &chosen {
            let parts = meshes_of(cache, &game, rec, &mut meshes).0.clone();
            let root = commands.spawn((Transform::default(), Visibility::Hidden)).id();
            for pm in parts.into_iter().filter(|p| !p.interior) {
                let e = commands.spawn((Mesh3d(pm.mesh), MeshMaterial3d(looks.ok.clone()), rest_of(&pm.moves), bevy::light::NotShadowCaster)).id();
                commands.entity(root).add_child(e);
            }
            o.ghost = Some((root, rec.clone(), true));
        }
    }
    let (Ok(win), Ok((cam, at))) = (windows.single(), cams.single()) else { return };
    let cursor = win.cursor_position();
    let over_ui = ui.over();
    let point = cursor.filter(|_| !over_ui).and_then(|c| ground_at(cam, at, &game, c));
    if let Some((g, rec, ok)) = o.ghost.as_mut() {
        let half = meshes_of(cache, &game, rec, &mut meshes).1;
        match (point, game.sim.data.get(rec)) {
            (Some(p), Some(b)) => {
                let mut p = placed_at(&game, b, p);
                // a wall or gate: its end on a wall end near the cursor, lined up with it (F033633:
                // the preview put on the link point the snap gives, its height too)
                let (kind, len) = link_of(b);
                let mut snapped = false;
                if links(b) && len > 0.0 {
                    if let Some((end, out, _)) = snap_end(&game, p, 60.0) {
                        snapped = true;
                        if o.wall_start.is_none() && kind == 3 {
                            // its first link point on the end, running on along the wall
                            p = end;
                            o.yaw = yaw_along(out);
                        } else {
                            p = end;
                        }
                    }
                    if let Some((s, _)) = o.wall_start
                        && (p - s).length() > 1.0
                    {
                        o.yaw = yaw_along(p - s);
                    }
                }
                // a wall laid in a line: the first click starts it, the second lays its sections
                let line = links(b) && kind != 3 && len > 0.0;
                // the run from the line's start to here, each section's reason if any (F033610:
                // the run may go only where every section may)
                let run: Option<Vec<(String, Vec3, f32, Vec2, Option<&'static str>)>> = o.wall_start.filter(|_| line).map(|(s, s_linked)| {
                    let pieces: Vec<(String, Vec3, f32, Vec2)> = wall_run(&game.sim.data, b, s, p)
                        .into_iter()
                        .map(|(rec, at, yaw)| {
                            let half = meshes_of(cache, &game, &rec, &mut meshes).1;
                            (rec, Vec3::new(at.x, game.ground(at.x, at.z), at.z), yaw, half)
                        })
                        .collect();
                    let lens: Vec<f32> = pieces.iter().map(|(rec, ..)| game.sim.data.get(rec).map_or(0.0, |r| link_of(r).1)).collect();
                    pieces
                        .iter()
                        .enumerate()
                        .map(|(i, (rec, at, yaw, half))| {
                            let why = game.sim.data.get(rec).and_then(|r| {
                                let ctx = WallCtx::Run(Run { start: s, start_linked: s_linked, end: p, end_linked: snapped, lens: &lens, index: i });
                                placement_problem(&game, r, *at, *yaw, *half, &ctx, floor)
                            });
                            (rec.clone(), *at, *yaw, *half, why)
                        })
                        .collect()
                });
                let ctx = if links(b) { WallCtx::Single { snapped } } else { WallCtx::None };
                let valid = match &run {
                    Some(r) => !r.is_empty() && r.iter().all(|x| x.4.is_none()),
                    None => may_place(&game, b, p, o.yaw, half, &ctx, floor),
                };
                if valid != *ok {
                    *ok = valid;
                    commands.queue(Recolour(*g, if valid { looks.ok.clone() } else { looks.bad.clone() }));
                }
                commands.entity(*g).insert(Visibility::Inherited);
                if let Ok(mut t) = transforms.get_mut(*g) {
                    *t = Transform::from_translation(p).with_rotation(Quat::from_rotation_y(o.yaw));
                }
                if line && buttons.just_pressed(MouseButton::Left) {
                    match run {
                        None => o.wall_start = Some((p, snapped)),
                        Some(run) => {
                            if valid {
                                for (rec, at, yaw, half, _) in run {
                                    let Some(r) = game.sim.data.get(&rec).cloned() else { continue };
                                    let w = at + game.zone.origin;
                                    let mut pb = PlayerBuilding::new(&r, [w.x, w.y, w.z], yaw);
                                    pb.radius = half.length();
                                    game.sim.buildings.push(pb);
                                }
                                // the next line goes on from this one's end (now a wall end)
                                o.wall_start = Some((p, true));
                            } else {
                                // F036251: the first section's reason, "Building_Cant_Build_There";
                                // the line stays started
                                let why = run.iter().find_map(|x| x.4);
                                message(&mut commands, o, why.unwrap_or("Too close to another building."));
                                if let Some(snd) = sound.as_mut() {
                                    snd.post("Building_Cant_Build_There", super::sound::Channel::Ui);
                                }
                            }
                        }
                    }
                } else if buttons.just_pressed(MouseButton::Left) {
                    if valid {
                        let w = p + game.zone.origin;
                        let mut pb = PlayerBuilding::new(b, [w.x, w.y, w.z], o.yaw);
                        pb.radius = half.length();
                        if std::env::var("KENSHI_BUILD_DEBUG").is_ok() {
                            eprintln!("placed {} at {w}", b.name);
                        }
                        game.sim.buildings.push(pb);
                    } else {
                        // F036251: why, and "Building_Cant_Build_There"
                        message(&mut commands, o, placement_problem(&game, b, p, o.yaw, half, &ctx, floor).unwrap_or("Too close to another building."));
                        if let Some(snd) = sound.as_mut() {
                            snd.post("Building_Cant_Build_There", super::sound::Channel::Ui);
                        }
                    }
                }
            }
            _ => {
                commands.entity(*g).insert(Visibility::Hidden);
            }
        }
    }
    // right click: a wall line given up, else clear the placed (unconfirmed) building there
    if buttons.just_pressed(MouseButton::Right) && o.wall_start.take().is_some() {
        return;
    }
    if buttons.just_pressed(MouseButton::Right)
        && let Some(p) = point
    {
        let w = p + game.zone.origin;
        if let Some(k) = game.sim.buildings.iter().rposition(|b| !b.confirmed && (b.at[0] - w.x).hypot(b.at[2] - w.z) < b.radius) {
            game.sim.buildings.remove(k);
        }
    }
}

/// Show `text` in the window's message panel for a few seconds.
fn message(commands: &mut Commands, o: &mut Open, text: &str) {
    let Some(panel) = o.ui.get("MessagePanel") else { return };
    if let Some((e, _)) = o.message.take() {
        commands.entity(e).despawn();
    }
    commands.queue(SetVisible(panel, true));
    let t = commands
        .spawn((
            Text::new(text),
            TextFont { font: bevy::text::FontSource::Handle(o.fonts.1.0.clone()), font_size: bevy::text::FontSize::Px(o.fonts.1.1 * 1.3), ..default() },
            TextColor(hud_ui::LIGHT),
            TextShadow::default(),
            Node { position_type: PositionType::Absolute, left: Val::Px(8.0), top: Val::Px(4.0), ..default() },
        ))
        .id();
    commands.entity(panel).add_child(t);
    o.message = Some((t, 3.0));
}

/// Give a ghost's meshes another material.
struct Recolour(Entity, Handle<StandardMaterial>);

impl Command for Recolour {
    type Out = ();
    fn apply(self, world: &mut World) {
        let kids: Vec<Entity> = world.get::<Children>(self.0).map(|c| c.iter().collect()).unwrap_or_default();
        for k in kids {
            world.entity_mut(k).insert(MeshMaterial3d(self.1.clone()));
        }
    }
}

/// Draw the player's buildings: sites see-through (filling in with their progress), built ones
/// with their parts' object materials; redrawn when one changes.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    mut mode: ResMut<BuildMode>,
    game: Res<Game>,
    assets: Res<AssetServer>,
    mut look: ResMut<TerrainLook>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut objects: ResMut<Assets<KenshiObjectMaterial>>,
) {
    let origin = game.zone.origin;
    let want: Vec<DrawnAs> = game
        .sim
        .buildings
        .iter()
        .enumerate()
        .map(|(k, b)| DrawnAs {
            record: b.record.clone(),
            at: b.at,
            yaw: b.yaw,
            done: b.done,
            doors: game.sim.door_states.iter().filter(|d| d.player_building == Some(k)).count(),
        })
        .collect();
    let BuildMode { meshes: cache, shown, .. } = &mut *mode;
    // the ones gone
    while shown.len() > want.len() {
        let (e, _, _) = shown.pop().unwrap();
        commands.entity(e).despawn();
    }
    for (k, w) in want.iter().enumerate() {
        // a site's construction state (F037798 "construction progress"), each frame
        let pb = &game.sim.buildings[k];
        let state = if pb.done { 1.0 } else { pb.progress / pb.total().max(1) as f32 };
        if let Some(s) = shown.get(k)
            && s.1 == *w
        {
            for h in &s.2 {
                if let Some(mut m) = objects.get_mut(h)
                    && m.params.construction.x != state
                {
                    m.params.construction.x = state;
                }
            }
            continue;
        }
        let (parts, _, top) = meshes_of(cache, &game, &w.record, &mut meshes).clone();
        let at = Vec3::from(w.at) - origin;
        let root = commands.spawn((Transform::from_translation(at).with_rotation(Quat::from_rotation_y(w.yaw)), Visibility::default())).id();
        let mut sites = Vec::new();
        let rot = Quat::from_rotation_y(w.yaw);
        for pm in parts {
            // a site shows no interior
            if pm.interior && !w.done {
                continue;
            }
            let (m, o, colours) = (pm.mesh.clone(), pm.look.clone(), pm.colours);
            let ground = look.ground_colour(w.at[0], w.at[2]);
            let mut mat = look.object(&assets, &o, origin, colours, ground);
            if !w.done {
                // construction.material: scaffoldTiling 10, upperPos the building's top
                mat.params.construction = Vec4::new(state, top, 10.0, at.y);
            }
            let h = objects.add(mat);
            if !w.done {
                sites.push(h.clone());
            }
            let e = commands.spawn((Mesh3d(m), MeshMaterial3d(h), Transform::default())).id();
            // a part that moves, posed in its building's frame (the root's child) once built
            if let Some((chain, spins, scale)) = pm.moves.clone() {
                let local = kenshi_render::zone::posed_chain(&chain, 0.0, 0.0, scale);
                commands.entity(e).insert(local);
                if w.done {
                    commands.entity(e).insert(kenshi_render::zone::Swivel::new(Transform::IDENTITY, Vec3::from(w.at), chain, spins, scale));
                }
            }
            // its floor and bounds, for the roofs hidden while someone is inside (hide_roofs)
            if w.done {
                let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                for c in 0..8 {
                    let p = Vec3::new(if c & 1 == 0 { pm.lo.x } else { pm.hi.x }, if c & 2 == 0 { pm.lo.y } else { pm.hi.y }, if c & 4 == 0 { pm.lo.z } else { pm.hi.z });
                    let q = rot * p + at;
                    lo = lo.min(q);
                    hi = hi.max(q);
                }
                let range = game.sim.data.get(&w.record).map_or(1.0, |r| kenshi_render::zone::draw_range(&game.sim.data, r));
                commands.entity(e).insert((
                    kenshi_render::zone::BuildingPiece { lo, hi, range, local_radius: ((pm.hi - pm.lo) * 0.5).length(), radius: ((pm.hi - pm.lo) * 0.5).length() },
                    kenshi_render::zone::BuildingFloor { zone: PLAYER_ZONE, building: k, floor: pm.floor, interior: pm.interior },
                ));
            }
            commands.entity(root).add_child(e);
        }
        // its lamps, torches and fires (kenshi_render::local_lights), once built
        if w.done
            && let Some(rec) = game.sim.data.get(&w.record)
        {
            for (light, lat, lrot) in kenshi_render::zone::placed_lights(&game.sim.data, rec, None) {
                if let Some(e) = kenshi_render::local_lights::spawn_light(&mut commands, &game.sim.data, &light, lat, lrot) {
                    commands.entity(root).add_child(e);
                }
            }
        }
        // a gate's doors, each moved with its door
        if w.done
            && let Some(rec) = game.sim.data.get(&w.record)
        {
            let doors: Vec<usize> = (0..game.sim.door_states.len()).filter(|&d| game.sim.door_states[d].player_building == Some(k)).collect();
            for (n, (sid, _)) in rec.refs("doors").iter().enumerate() {
                let (Some(d), Some(dr)) = (doors.get(n).copied(), game.sim.data.get(sid)) else { continue };
                // (scaled by the gate's "scale", its door's +0x1a0: F037846)
                for part in kenshi_render::zone::door_parts_placed(&game.sim.data, dr, kenshi_world::building_scale(rec)) {
                    let (mesh, mat) = (part.mesh, part.material);
                    let Some(path) = game.res.find(mesh) else { continue };
                    let Ok(om) = kenshi_io::ogre_mesh::read(&game.root.join(&path)) else { continue };
                    let o = ObjectLook::from_record(mat, |f| game.res.find(f)).for_building();
                    for (_, m) in kenshi_render::to_bevy(&om) {
                        let colours = m.attribute(Mesh::ATTRIBUTE_COLOR).is_some();
                        let ground = look.ground_colour(w.at[0], w.at[2]);
                        let h = objects.add(look.object(&assets, &o, origin, colours, ground));
                        let e = commands.spawn((Mesh3d(meshes.add(m)), MeshMaterial3d(h), part.local, PlayerDoorPiece(d))).id();
                        commands.entity(root).add_child(e);
                    }
                }
            }
        }
        if k < shown.len() {
            commands.entity(shown[k].0).despawn();
            shown[k] = (root, w.clone(), sites);
        } else {
            shown.push((root, w.clone(), sites));
        }
    }
}

/// "Constructing n%" over each confirmed site, the crop's state over each farm.
pub fn labels(
    mut commands: Commands,
    mut mode: ResMut<BuildMode>,
    game: Res<Game>,
    cams: Query<(&Camera, &GlobalTransform), MainCam>,
    mut nodes: Query<(&mut Node, &mut Text)>,
) {
    let Ok((cam, at)) = cams.single() else { return };
    let origin = game.zone.origin;
    // sites: their construction; farms: their crop
    let sites: Vec<(usize, Vec3, String)> = game
        .sim
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(k, b)| {
            let at = Vec3::from(b.at) - origin + Vec3::Y * 30.0;
            if b.confirmed && !b.done {
                return Some((k, at, format!("Constructing {}%", (b.progress / b.total().max(1) as f32 * 100.0) as u32)));
            }
            if b.done && !game.sim.has_power(k) {
                return Some((k, at, "No power".to_string()));
            }
            if let Some(o) = b.craft_queue.first().filter(|_| b.done) {
                return Some((k, at, format!("Crafting {}", game.sim.data.get(&o.item).map_or(o.item.clone(), |r| r.name.clone()))));
            }
            if b.full {
                return Some((k, at, "Full".to_string()));
            }
            let farm = b.done && game.sim.data.get(&b.record).is_some_and(base::is_farm);
            farm.then(|| {
                // (stand-in for the game's crop look) the crop's stage in words
                let state = if b.death >= 1.0 {
                    "Dead".to_string()
                } else if b.stage >= 2.0 {
                    "Rotting".to_string()
                } else if b.stage >= 1.0 {
                    "Ripe".to_string()
                } else {
                    format!("Growing {}%", (b.stage * 100.0) as u32)
                };
                let dry = if b.water <= 0.0 { ", dry" } else { "" };
                (k, at, format!("{state}{dry}"))
            })
        })
        .collect();
    mode.labels.retain(|k, e| {
        let keep = sites.iter().any(|s| s.0 == *k);
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    for (k, p, label) in sites {
        let e = *mode.labels.entry(k).or_insert_with(|| {
            commands
                .spawn((
                    Text::new(""),
                    TextFont { font_size: bevy::text::FontSize::Px(14.0), ..default() },
                    TextColor(hud_ui::LIGHT),
                    TextShadow::default(),
                    Node { position_type: PositionType::Absolute, ..default() },
                ))
                .id()
        });
        let Ok((mut n, mut t)) = nodes.get_mut(e) else { continue };
        match cam.world_to_viewport(at, p) {
            Ok(v) => {
                n.display = Display::Flex;
                n.left = Val::Px(v.x - 50.0);
                n.top = Val::Px(v.y);
                if t.0 != label {
                    t.0 = label;
                }
            }
            Err(_) => n.display = Display::None,
        }
    }
}

/// A right click on a building of the player's with characters selected: a site, they build
/// it; a production building, they operate it; one with storage, the first walks to it and
/// opens it.
pub fn order_at(game: &mut Game, inv: &mut super::inventory_ui::InventoryWindow, w: Vec3) -> bool {
    let Some(b) = game.sim.building_at([w.x, w.y, w.z]) else { return false };
    let sel = game.selected.clone();
    if !game.sim.buildings[b].done {
        game.sim.order_build(&sel, b);
    } else if game.sim.is_operated(b) {
        game.sim.order_operate(&sel, b);
    } else if game.sim.buildings[b].storage.is_some() {
        let Some(&me) = sel.first() else { return false };
        let pb = &game.sim.buildings[b];
        game.sim.order_move(&[me], pb.at);
        inv.pending_loot = Some(base::BUILDING_OWNER + b);
    } else {
        return false;
    }
    true
}

/// (testing) KENSHI_BUILD="frame@name[;name...]@dx,dz": at that frame, build mode opens with
/// the (first) building chosen; each named one is placed by the first selected character, the
/// first offset (dx, dz), the next ones further along x; 30 frames on they are confirmed and the
/// mode closed, then the squad is ordered to build the first. KENSHI_BUILD_DONE: they are built
/// at once and the squad operates the first it can work. KENSHI_STORAGE_AT=frame: the squad
/// opens the first built storage then; KENSHI_LABOUR=level sets the squad's labouring;
/// KENSHI_UNLOCK=all: all research done first (crafting benches then make their first item).
#[allow(clippy::too_many_arguments)]
pub fn script(
    mut frames: Local<u32>,
    mut mode: ResMut<BuildMode>,
    mut game: ResMut<Game>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut inv: ResMut<super::inventory_ui::InventoryWindow>,
    shown: Option<Res<super::OpenBuildings>>,
) {
    *frames += 1;
    let floor = shown.as_ref().map_or(0, |o| o.floor);
    if let Ok(v) = std::env::var("KENSHI_STORAGE_AT")
        && v.parse::<u32>().ok() == Some(*frames)
        && let Some(b) = game.sim.buildings.iter().position(|b| b.done && b.storage.is_some() && !game.sim.is_production_record(&b.record))
    {
        let at = Vec3::from(game.sim.buildings[b].at);
        order_at(&mut game, &mut inv, at);
    }
    // (testing) KENSHI_MACHINE_AT=frame: the first built production building's window
    if let Ok(v) = std::env::var("KENSHI_MACHINE_AT")
        && v.parse::<u32>().ok() == Some(*frames)
        && let Some(b) = (0..game.sim.buildings.len()).find(|&b| game.sim.buildings[b].done && game.sim.buildings[b].storage.is_some())
    {
        if let Some(&me) = game.selected.first() {
            let at = game.sim.buildings[b].at;
            game.sim.folk[me].mover.position = [at[0] / 10.0 + 3.0, at[1] / 10.0, at[2] / 10.0];
        }
        inv.pending_loot = Some(base::BUILDING_OWNER + b);
    }
    // (testing) KENSHI_BOX_AT=frame: the first selected is put by the nearest container with
    // something in it and opens it
    if std::env::var("KENSHI_BOX_AT").ok().and_then(|v| v.parse::<u32>().ok()) == Some(*frames)
        && let Some(&me) = game.selected.first()
    {
        let here = game.sim.folk[me].mover.position_units();
        let counters = std::env::var("KENSHI_BOX_COUNTER").is_ok();
        let best = (0..game.sim.boxes.len())
            .filter(|&k| if counters { game.sim.counter_trader(k).is_some() } else { game.sim.boxes[k].inventory.sections.iter().any(|s| !s.items.is_empty()) })
            .min_by(|&a, &b| {
                let d = |k: usize| {
                    let p = game.sim.boxes[k].at.position;
                    (p[0] - here[0]).hypot(p[2] - here[2])
                };
                d(a).total_cmp(&d(b))
            });
        if let Some(k) = best {
            let p = game.sim.boxes[k].at.position;
            game.sim.folk[me].mover.position = [p[0] / 10.0 + 1.0, p[1] / 10.0, p[2] / 10.0];
            inv.pending_loot = Some(kenshi_game::loot::BOX_OWNER + k);
            let shown = game.sim.inv(kenshi_game::loot::BOX_OWNER + k).map_or(0, |i| i.sections[0].items.len());
            eprintln!("box test: {} with {shown} items, faction {:?}", game.sim.boxes[k].at.name, game.sim.box_faction(k));
        }
    }
    // (testing) KENSHI_PLACE_PROBE="frame@name[|name...]@dx,dz[,yaw degrees[,snapped]][;...][@names@spots...]": at
    // that frame each building named is tried at each offset (units) from the first selected
    // character, what placing it there would say written out (`placement_problem`; a wall on its
    // own snapped to a wall end when the fourth figure is 1), with the old disc rule's answer (the
    // player's buildings' radii x 0.7) beside it; with build mode open, the last one's shown in
    // its message panel
    if let Ok(v) = std::env::var("KENSHI_PLACE_PROBE")
        && let Some((f, groups)) = v.split_once('@')
        && f.parse::<u32>().ok() == Some(*frames)
        && let Some(&me) = game.selected.first()
    {
        let here = Vec3::from(game.sim.folk[me].mover.position_units()) - game.zone.origin;
        let mut last = None;
        let groups: Vec<&str> = groups.split('@').collect();
        for (name, spots) in groups.chunks(2).filter(|g| g.len() == 2).flat_map(|g| g[0].split('|').map(move |n| (n, g[1]))) {
            let Some(b) = game.sim.data.of_type(kenshi_data::ItemType::Building).find(|b| b.name == name).cloned() else {
                eprintln!("place probe: no {name}");
                continue;
            };
            let half = meshes_of(&mut mode.meshes, &game, &b.string_id, &mut meshes).1;
            for spot in spots.split(';') {
                let d: Vec<f32> = spot.split(',').filter_map(|x| x.parse().ok()).collect();
                let mut p = here + Vec3::new(d.first().copied().unwrap_or(0.0), 0.0, d.get(1).copied().unwrap_or(0.0));
                p.y = game.ground(p.x, p.z);
                let p = placed_at(&game, &b, p);
                let yaw = d.get(2).copied().unwrap_or(0.0).to_radians();
                let snap = snap_end(&game, p, 60.0).filter(|_| d.get(3).copied().unwrap_or(0.0) == 1.0);
                let snapped = snap.is_some();
                let p = snap.map_or(p, |(end, _, _)| end);
                let why = placement_problem(&game, &b, p, yaw, half, &if links(&b) { WallCtx::Single { snapped } } else { WallCtx::None }, floor);
                let m = footprint_middle(&b, p, yaw) + game.zone.origin;
                let disc = game.sim.buildings.iter().any(|o| (o.at[0] - m.x).hypot(o.at[2] - m.z) < (o.radius + half.length()) * 0.7);
                eprintln!("place probe: {name} at {:?} yaw {:.0}: {} (disc rule: {})", (p + game.zone.origin).to_array().map(|v| v as i32), yaw.to_degrees(), why.unwrap_or("ok"), if disc { "too close" } else { "clear" });
                last = Some(why.unwrap_or("ok"));
            }
        }
        if let (Some(o), Some(m)) = (mode.open.as_mut(), last) {
            message(&mut commands, o, m);
        }
    }
    // (testing) KENSHI_RUN_PROBE="frame@name@dx,dz,snapped@dx,dz,snapped[#...]": at that frame a wall
    // run of the building named laid between the two offsets from the first selected character
    // (each end snapped to a wall end when its third figure is 1), each section's reason
    // written out (F033610: the run may go only where every one may)
    for v in std::env::var("KENSHI_RUN_PROBE").unwrap_or_default().split('#') {
        let [f, name, a, z] = v.split('@').collect::<Vec<_>>()[..] else { continue };
        if f.parse::<u32>().ok() != Some(*frames) {
            continue;
        }
        let Some(&me) = game.selected.first() else { continue };
        let Some(b) = game.sim.data.of_type(kenshi_data::ItemType::Building).find(|b| b.name == name).cloned() else { continue };
        let here = Vec3::from(game.sim.folk[me].mover.position_units()) - game.zone.origin;
        let end = |s: &str| {
            let d: Vec<f32> = s.split(',').filter_map(|x| x.parse().ok()).collect();
            let mut p = here + Vec3::new(d.first().copied().unwrap_or(0.0), 0.0, d.get(1).copied().unwrap_or(0.0));
            p.y = game.ground(p.x, p.z);
            // snapped: on the wall end within 60 units, as the cursor is (F033633)
            match snap_end(&game, p, 60.0).filter(|_| d.get(2).copied().unwrap_or(0.0) == 1.0) {
                Some((end, _, _)) => (end, true),
                None => (p, false),
            }
        };
        let ((s, s_linked), (e, e_linked)) = (end(a), end(z));
        let pieces = wall_run(&game.sim.data, &b, s, e);
        let lens: Vec<f32> = pieces.iter().map(|(rec, ..)| game.sim.data.get(rec).map_or(0.0, |r| link_of(r).1)).collect();
        let mut all = true;
        for (i, (rec, at, yaw)) in pieces.iter().enumerate() {
            let Some(r) = game.sim.data.get(rec).cloned() else { continue };
            let at = Vec3::new(at.x, game.ground(at.x, at.z), at.z);
            let half = meshes_of(&mut mode.meshes, &game, rec, &mut meshes).1;
            let ctx = WallCtx::Run(Run { start: s, start_linked: s_linked, end: e, end_linked: e_linked, lens: &lens, index: i });
            let why = placement_problem(&game, &r, at, *yaw, half, &ctx, floor);
            all &= why.is_none();
            eprintln!("run probe: {name} section {i} {} at {:?}: {}", r.name, (at + game.zone.origin).to_array().map(|v| v as i32), why.unwrap_or("ok"));
        }
        eprintln!("run probe: {name} run of {}: {}", pieces.len(), if all { "placed" } else { "refused" });
    }
    let Ok(v) = std::env::var("KENSHI_BUILD") else { return };
    let mut it = v.split('@');
    let at = it.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let names: Vec<String> = it.next().unwrap_or("Small Shack").split(';').map(str::to_string).collect();
    let off: Vec<f32> = it.next().unwrap_or("60,0").split(',').filter_map(|s| s.parse().ok()).collect();
    let done = std::env::var("KENSHI_BUILD_DONE").is_ok();
    let Some(&me) = game.selected.first() else { return };
    if *frames == at || *frames == at + 35 {
        keys.press(KeyCode::KeyB);
    }
    if *frames == at + 1 || *frames == at + 36 {
        keys.release(KeyCode::KeyB);
    }
    // KENSHI_UNLOCK=all: every research done first
    if *frames == at && std::env::var("KENSHI_UNLOCK").is_ok_and(|v| v == "all") {
        game.sim.research_done = game.sim.data.of_type(kenshi_data::ItemType::Research).map(|r| r.string_id.clone()).collect();
    }
    if *frames == at + 5
        && mode.open.is_some()
    {
        let BuildMode { open, meshes: cache, .. } = &mut *mode;
        let o = open.as_mut().unwrap();
        let unlocked: Vec<kenshi_data::GameData> = base::unlocked(&game.sim.data, &game.sim.research_done).into_iter().cloned().collect();
        let mut x = off.first().copied().unwrap_or(60.0);
        for (k, name) in names.iter().enumerate() {
            let Some(b) = unlocked.iter().find(|b| b.name == *name) else {
                eprintln!("build script: {name} not unlocked ({:?})", unlocked.iter().map(|b| &b.name).collect::<Vec<_>>());
                continue;
            };
            if k == 0 {
                let cat = b.strings.get("building category").cloned().unwrap_or_default();
                o.cat = o.categories.iter().position(|c| *c == cat).unwrap_or(0);
                refill(&mut commands, o, &game);
                o.chosen = o.list.iter().position(|s| *s == b.string_id);
                refill(&mut commands, o, &game);
            }
            let half = meshes_of(cache, &game, &b.string_id, &mut meshes).1;
            x += half.x;
            let here = Vec3::from(game.sim.folk[me].mover.position_units());
            let mut w = here + Vec3::new(x, 0.0, off.get(1).copied().unwrap_or(0.0));
            x += half.x + 20.0;
            w.y = game.ground(w.x - game.zone.origin.x, w.z - game.zone.origin.z) + game.zone.origin.y;
            let mut pb = PlayerBuilding::new(b, [w.x, w.y, w.z], 0.0);
            pb.radius = half.length();
            if done {
                pb.done = true;
                pb.used = pb.total();
                pb.progress = pb.total() as f32;
            }
            eprintln!("build script: placed {} at {w} ({} materials, est {:.1} h)", b.name, pb.total(), base::estimated_hours(b));
            game.sim.buildings.push(pb);
        }
    }
    if *frames == at + 35 {
        for b in game.sim.buildings.iter_mut() {
            b.confirmed = true;
        }
    }
    if *frames == at + 40 {
        let sel = game.selected.clone();
        if done {
            // KENSHI_SKILL=stat:level (StatsEnumerated's number): that skill of the squad's set first
            if let Some((st, l)) = std::env::var("KENSHI_SKILL").ok().and_then(|v| v.split_once(':').and_then(|(a, b)| Some((a.parse::<i32>().ok()?, b.parse::<f32>().ok()?))))
                && let Some(stat) = kenshi_char::StatsEnumerated::from_i32(st)
            {
                for &id in &sel {
                    game.sim.arena.f[id].skills.levels.insert(stat, l);
                }
            }
            // KENSHI_LABOUR=level: the squad's labouring set first
            if let Some(l) = std::env::var("KENSHI_LABOUR").ok().and_then(|v| v.parse::<f32>().ok()) {
                for &id in &sel {
                    game.sim.arena.f[id].skills.levels.insert(kenshi_char::StatsEnumerated::StatLabouring, l);
                }
            }
            // KENSHI_FILL=n: the first producer's storage given n of its product and marked full
            if let Some(n) = std::env::var("KENSHI_FILL").ok().and_then(|v| v.parse::<u32>().ok())
                && let Some(k) = (0..game.sim.buildings.len()).find(|&k| game.sim.is_production(k))
            {
                let rec = game.sim.data.get(&game.sim.buildings[k].record).cloned();
                let product = rec.as_ref().and_then(|r| kenshi_game::production::function_of(&game.sim.data, r)).and_then(|(f, _)| f.refs("produces").first().map(|(s, _)| s.clone()));
                if let Some(item) = product.and_then(|p| game.sim.data.get(&p).cloned()) {
                    let pb = &mut game.sim.buildings[k];
                    for _ in 0..n {
                        if let Some(st) = pb.storage.as_mut() {
                            st.add(kenshi_char::inventory::Item::from_record(&item, 1), false);
                        }
                    }
                    pb.full = true;
                }
            }
            // a crafting bench makes its first item
            for k in 0..game.sim.buildings.len() {
                if let Some((item, model)) = game.sim.craft_list(k).first().cloned() {
                    game.sim.buildings[k].craft_queue = vec![kenshi_game::base::CraftOrder::new(item, model)];
                    game.sim.buildings[k].craft_repeat = true;
                }
            }
            if let Some(k) = (0..game.sim.buildings.len()).find(|&k| game.sim.is_operated(k)) {
                game.sim.order_operate(&sel, k);
                eprintln!("build script: {} ordered to operate {}", sel.len(), game.sim.buildings[k].record);
                let at = game.sim.buildings[k].at;
                eprintln!(
                    "build script: resource {:.3}, stone {:.3}, farming {:.3}, water {:.3}",
                    game.sim.building_resource(k),
                    game.sim.resource_level(2, at),
                    game.sim.resource_level(6, at),
                    game.sim.resource_level(5, at)
                );
            }
        } else {
            let k = game.sim.buildings.len().saturating_sub(names.len());
            game.sim.order_build(&sel, k);
            eprintln!("build script: {} ordered to build", sel.len());
        }
    }
}

/// Draw the wilds' camps and dens (kenshi_game::nests): each built nest's buildings, with their
/// parts' object materials, while the nest stands.
#[allow(clippy::too_many_arguments)]
pub fn draw_nests(
    mut commands: Commands,
    mut mode: ResMut<BuildMode>,
    game: Res<Game>,
    assets: Res<AssetServer>,
    mut look: ResMut<TerrainLook>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut objects: ResMut<Assets<KenshiObjectMaterial>>,
    mut shown: Local<Vec<(usize, Entity)>>,
) {
    let origin = game.zone.origin;
    // a game loaded in the program: its nests drawn afresh
    if game.is_added() {
        shown.clear();
    }
    // the nests drawn that are gone (wiped out and left behind)
    shown.retain(|(k, e)| {
        let keep = game.sim.nests.get(*k).is_some_and(|n| n.built && !n.pieces.is_empty());
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    for (k, n) in game.sim.nests.iter().enumerate() {
        if !n.built || n.pieces.is_empty() || shown.iter().any(|(s, _)| *s == k) {
            continue;
        }
        let root = commands.spawn((Transform::default(), Visibility::default())).id();
        for (record, at, yaw) in &n.pieces {
            let (parts, _, _) = meshes_of(&mut mode.meshes, &game, record, &mut meshes).clone();
            let place = commands
                .spawn((Transform::from_translation(Vec3::from(*at) - origin).with_rotation(Quat::from_rotation_y(*yaw)), Visibility::default()))
                .id();
            for pm in parts.into_iter().filter(|p| !p.interior) {
                let ground = look.ground_colour(at[0], at[2]);
                let h = objects.add(look.object(&assets, &pm.look, origin, pm.colours, ground));
                let e = commands.spawn((Mesh3d(pm.mesh), MeshMaterial3d(h), rest_of(&pm.moves))).id();
                commands.entity(place).add_child(e);
            }
            commands.entity(root).add_child(place);
        }
        // its loose debris
        for (record, mesh, at, yaw, scale) in &n.loose {
            let parts = debris_meshes(&mut mode.meshes, &game, record, *mesh, &mut meshes).clone();
            if parts.is_empty() {
                continue;
            }
            let place = commands
                .spawn((Transform::from_translation(Vec3::from(*at) - origin).with_rotation(Quat::from_rotation_y(*yaw)).with_scale(Vec3::splat(scale.max(0.05))), Visibility::default()))
                .id();
            for pm in parts {
                let ground = look.ground_colour(at[0], at[2]);
                let h = objects.add(look.object(&assets, &pm.look, origin, pm.colours, ground));
                let e = commands.spawn((Mesh3d(pm.mesh), MeshMaterial3d(h), rest_of(&pm.moves))).id();
                commands.entity(place).add_child(e);
            }
            commands.entity(root).add_child(place);
        }
        shown.push((k, root));
    }
}
