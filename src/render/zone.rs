//! One world zone as a Bevy scene (port_map `zones`, `terrain`): the terrain around it, coloured
//! from the painted tiles, and every building its zone file places, assembled from BUILDING_PART
//! meshes. Positions are relative to `ZoneScene::origin` (the buildings' centre on the ground).

use std::sync::Arc;
use crate::object_material::{KenshiObjectMaterial, ObjectLook};
use crate::terrain_material::{KenshiTerrainMaterial, TerrainLook};
use crate::{terrain_pieces_where, to_bevy};
use bevy::camera::primitives::MeshAabb;
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use kenshi_data::{GameData, GameDataContainer};
use kenshi_io::{ogre_mesh, resources::Resources};
use kenshi_world::{Patch, Terrain, WORLD_SIZE, ZONE_SIZE, colour_tile, placements};
use std::collections::HashMap;
use std::path::Path;

/// Zone folders under data/newland/leveldata, later wins (assumption: port_map `zones`).
pub use kenshi_world::ZONE_FOLDERS;

/// A building piece's world bounds (scene units), for hiding roofs over the view.
#[derive(Component, Debug, Clone, Copy)]
pub struct BuildingPiece {
    pub lo: Vec3,
    pub hi: Vec3,
    /// Its building's rendering distance as a share of the objects view range
    /// ([`draw_range`]): 0 none.
    pub range: f32,
    /// Its Ogre entity's local Aabb radius (the half size's length, setLocalAabb: the bounds of
    /// all its mesh's submeshes), as F037815 reads it, and that times the node's largest scale,
    /// the world radius Ogre's culling (MovableObject::cullFrustum) adds to the rendering
    /// distance.
    pub local_radius: f32,
    pub radius: f32,
}

/// @fn F037849
///
/// The rendering distance a building's parts are given as they are made, as a share of the
/// "objects view range" (0x1421334cc): the range for one with no interior object (+0x1f0,
/// made by registerWithTown F037785 for a record with "interior" refs), not a WallBuilding
/// (vtable 0x2c8: "links together", not a wall gate) and not a generator (BuildingFunction 5,
/// vtable 0x2f0); a turret's (function 12) then half of it (0x14167e8d8); the others none
/// (0 here). (F037815 then lifts a part at the full range whose box radius is over 100.)
pub fn draw_range(data: &GameDataContainer, b: &GameData) -> f32 {
    let function = kenshi_world::furniture::functionality(data, b).map_or(0, |f| f.0);
    if function == 12 {
        return 0.5;
    }
    let flag = |k: &str| b.bools.get(k).copied().unwrap_or(false);
    let wall = flag("links together") && !flag("is wall gate");
    if !b.refs("interior").is_empty() || wall || function == 5 { 0.0 } else { 1.0 }
}

/// The zone an entity was spawned for (unloaded with it).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ZoneTag(pub (i32, i32));

/// A building part's building (zone, placement index) and its "building floor" (BUILDING_PART,
/// F037849: kept on the part, at most 3); furniture takes the floor its height stands on.
#[derive(Component, Clone, Copy, Debug)]
pub struct BuildingFloor {
    pub zone: (i32, i32),
    pub building: usize,
    pub floor: i32,
    /// One of the building's "interior" parts.
    pub interior: bool,
}

/// A placed building with an interior: its "interior mask" volume (world units, F037793), the
/// world-to-building transform (world units) and where each floor's parts start (floor, lowest
/// local height).
#[derive(Component, Clone, Debug)]
pub struct BuildingView {
    pub zone: (i32, i32),
    pub building: usize,
    /// Its BUILDING record (string id).
    pub record: String,
    pub interior: kenshi_world::interior::Interior,
    pub to_local: Mat4,
    pub levels: Vec<(i32, f32)>,
    /// A ruin: its interior never opens (F045556 skips a building whose +0x1a1 is set).
    pub destroyed: bool,
}

impl BuildingView {
    /// The floor a building-frame height stands on: the highest floor whose parts start at or
    /// below it (5 units of slack). (assumption: Kenshi's floor comes from the physics floor
    /// group under the character, F037849's collision groups 9 - 12)
    pub fn floor_of(&self, local_y: f32) -> i32 {
        floor_of(&self.levels, local_y)
    }
}

fn floor_of(levels: &[(i32, f32)], local_y: f32) -> i32 {
    levels
        .iter()
        .filter(|(_, y)| *y <= local_y + 5.0)
        .map(|(f, _)| *f)
        .max()
        .unwrap_or(0)
}

/// An uploaded mesh, its local bounds and whether it has vertex colours.
type UploadedMesh = (Handle<Mesh>, Option<(Vec3, Vec3)>, bool);

pub struct Piece {
    pub mesh: String,
    pub look: ObjectLook,
    pub transform: Transform,
    /// Foliage: drawn while its page is within this range (no roof hiding, no keep-out disc).
    pub foliage_range: Option<FoliageRange>,
    /// The building it belongs to (placement index) and its floor (None: by its height,
    /// `local_y` in the building's frame).
    pub building: Option<usize>,
    pub floor: Option<i32>,
    pub local_y: f32,
    /// Its place in its building's frame (scaled with the building; IDENTITY for no building).
    pub local: Transform,
    /// One of the building's "interior" parts (they mark where its floors start).
    pub interior: bool,
    /// A turret's swivelling part.
    pub swivel: Option<Swivel>,
    /// One of the building's doors (its place in the "doors" list), moved as it opens.
    pub door: Option<usize>,
    /// Shown only while its building's interior is open ([`InteriorContent`]).
    pub content: bool,
    /// Its building's rendering distance ([`draw_range`]; 1 for what is not a building's).
    pub range: f32,
    /// Of the furniture its building places ([`InteriorFurniture`]).
    pub furniture: bool,
}

pub struct ZoneScene {
    /// World position of the scene origin (on the ground).
    pub origin: Vec3,
    /// The building parts' collision ("xml collision"), each where its part is placed.
    pub collision: Vec<(Transform, Arc<kenshi_physics::world::Solids>)>,
    /// Which of them are doors (left out of the navmesh cutting), and the building (placement
    /// index) each is of.
    pub collision_door: Vec<bool>,
    pub collision_building: Vec<Option<usize>>,
    /// Each one's PhysX collision group (`collision_group`, F037849 / F032039).
    pub collision_group: Vec<u8>,
    /// The foliage objects' collision (F041802), each where its object stands, and its group:
    /// the physics only (the navmesh is not cut round them, as PhysX actors are not Havok's).
    pub foliage_collision: Vec<(Transform, Arc<kenshi_physics::world::Solids>, u8)>,
    pub patch: Patch,
    /// Terrain pieces: (colour tile, blend cell, mesh).
    pub terrain: Vec<crate::TerrainPiece>,
    pub pieces: Vec<Piece>,
    pub meshes: HashMap<String, Vec<Mesh>>,
    /// The EFFECT records placed on its buildings and their parts (F037795): effect, scene
    /// position and orientation; and each one's building (placement index).
    pub effects: Vec<(String, Vec3, Quat)>,
    pub effects_of: Vec<usize>,
    /// The LIGHT records placed on its buildings, their parts and their furniture
    /// (`placed_lights`): light, scene position and orientation.
    pub lights: Vec<(String, Vec3, Quat)>,
    /// Per light: the building (placement index) it is inside of, for a light of its interior's
    /// furniture (`placed_lights_inside`); None for one out of doors.
    pub lights_inside: Vec<Option<usize>>,
    /// Per light: the building (placement index) it belongs to and, for a light of the
    /// furniture it places, that furniture's place in the building's frame (None: its own, on
    /// it or its parts): lit by that building's or furniture's power (F037859).
    pub lights_of: Vec<(usize, Option<Vec3>)>,
    /// Grass pages: (mesh, sprite, range, centre in scene coordinates).
    pub grass: Vec<(Mesh, String, FoliageRange, Vec3)>,
    /// Keep-out discs (centre, radius) of placed parts, in scene coordinates.
    pub occupied: Vec<(Vec3, f32)>,
    /// The zone and its buildings with interiors.
    pub zone: (i32, i32),
    pub buildings: Vec<BuildingView>,
}

/// The meshes of a building with the material each is drawn with: its `parts` (BUILDING_PART
/// `phs or mesh`, `.mesh` only), recursively. A part uses its own `material`, else its parent's,
/// else the building's.
pub fn part_meshes<'a>(
    data: &'a GameDataContainer,
    b: &'a GameData,
) -> Vec<(&'a str, Option<&'a GameData>)> {
    part_meshes_of(data, b, false)
}

/// F032039: a map feature's "collision" is in PhysX collision group 14.
pub const FEATURE_GROUP: u8 = 0xe;
/// F041802: a foliage object's collision, unless "walkable" (then 14), is in group 6.
pub const FOLIAGE_GROUP: u8 = 6;
/// F037849: a door's parts (a Building whose +0x1a0 is set, made a door entity) are in group 5.
pub const DOOR_GROUP: u8 = 5;

/// @fn F037849
///
/// A building part's PhysX collision group: by its floor (its "building floor"; for furniture,
/// "is exterior / interior furniture", the floor the furniture stands on, `floor`) 9 - 12 (a floor
/// past 3 as 0); an "is unwalkable roof" part 27; "is stairs" 15 - 18; a "passable" part or any
/// part of a building of "path mode" 0 (not cut from the navmesh) 23 - 26 by the building's
/// floor, else furniture 19 - 22; 14 more while the building is unfinished (the zones' buildings
/// are built). The groups say what collides with what (F045103: ragdolls pass through 23 - 26).
pub fn part_group(part: Option<&GameData>, building: Option<&GameData>, floor: i32) -> u8 {
    let flag = |r: Option<&GameData>, k: &str| r.is_some_and(|r| r.bools.get(k).copied().unwrap_or(false));
    let furniture = flag(building, "is exterior furniture") || flag(building, "is interior furniture");
    let part_floor = if furniture { floor } else { part.and_then(|r| r.ints.get("building floor").copied()).unwrap_or(0) };
    let by = |base: u8, f: i32| if (1..=3).contains(&f) { base + f as u8 } else { base };
    let mut group = by(9, part_floor);
    if flag(part, "is unwalkable roof") {
        group = 0x1b;
    }
    if flag(part, "is stairs") {
        group = by(0xf, part_floor);
    }
    let path_mode = building.and_then(|b| b.ints.get("path mode").copied());
    if flag(part, "passable") || path_mode == Some(0) {
        group = by(0x17, floor);
    } else if furniture {
        group = by(0x13, floor);
    }
    group
}

/// @fn F037849
///
/// The mesh a BUILDING_PART draws: its "phs or mesh"; in a destroyed building its "destroyed
/// mesh" when it has one, else on the ground floor ("building floor" 0) its own, and above it
/// nothing (the part made without its entity: the ruin's roof and upper walls); stairs ("is
/// stairs") with no destroyed mesh are not made at all. (assumption: such a part's collision,
/// which the game keeps, is left out with it)
pub fn part_mesh(part: &GameData, destroyed: bool) -> Option<&String> {
    let mesh = |k: &str| part.files.get(k).filter(|s| s.to_lowercase().ends_with(".mesh"));
    if !destroyed {
        return mesh("phs or mesh");
    }
    if let Some(m) = mesh("destroyed mesh") {
        return Some(m);
    }
    let floor = part.ints.get("building floor").copied().unwrap_or(0);
    let stairs = part.bools.get("is stairs").copied().unwrap_or(false);
    if floor != 0 || stairs {
        return None;
    }
    mesh("phs or mesh")
}

/// `part_meshes` of a building in ruins or not ([`part_mesh`]: F037846, F037849).
pub fn part_meshes_of<'a>(
    data: &'a GameDataContainer,
    b: &'a GameData,
    destroyed: bool,
) -> Vec<(&'a str, Option<&'a GameData>)> {
    fn material<'a>(data: &'a GameDataContainer, r: &'a GameData) -> Option<&'a GameData> {
        r.refs("material")
            .first()
            .and_then(|(sid, _)| data.get(sid))
    }
    fn walk<'a>(
        data: &'a GameDataContainer,
        node: &'a GameData,
        inherited: Option<&'a GameData>,
        depth: u32,
        destroyed: bool,
        out: &mut Vec<(&'a str, Option<&'a GameData>)>,
    ) {
        if depth > 8 {
            return; // guard against reference cycles
        }
        for part in node
            .refs("parts")
            .iter()
            .filter_map(|(sid, _)| data.get(sid))
        {
            let mat = material(data, part).or(inherited);
            if let Some(m) = part_mesh(part, destroyed) {
                out.push((m.as_str(), mat));
            }
            walk(data, part, mat, depth + 1, destroyed, out);
        }
    }
    let mut out = Vec::new();
    walk(data, b, material(data, b), 0, destroyed, &mut out);
    out
}

/// A building part's mesh where it sits: its material, its place in the building (each part's
/// "offset X/Y/Z" from its parent part times the building's "scale", Ogre child nodes each scaled
/// by it, F037846), and the chain of nodes from the building down to it with each node's
/// (scaled) offset and swivel axis (a part of "rotation function" 5 turns: "rotation axis" 1
/// about y, a turret's yaw; 0 about x, its pitch).
#[derive(Debug, Clone)]
pub struct PlacedPart<'a> {
    pub mesh: &'a str,
    /// Its BUILDING_PART record.
    pub record: &'a GameData,
    pub material: Option<&'a GameData>,
    pub local: Transform,
    pub chain: Vec<(Vec3, Option<i32>)>,
    /// The nodes of its chain that spin or turn by themselves (`SpinDef`).
    pub spins: Vec<SpinDef>,
    /// The scale each node of its chain has (F037846's setScale; nodes inherit it, so a part
    /// `n` nodes down is drawn at this to the `n`).
    pub scale: f32,
}

/// @fn F037803
///
/// A building part that moves by itself ("rotation function" 1 to 4; 5 is a turret's swivel),
/// as F037803 reads it: its node in the chain, its "rotation axis" (0 x, 1 y, 2 z), "rotation
/// speed min / max" (degrees a second, kept in radians) and "wind speed rotation min / max".
/// Function 1 spins at its top speed, made 0.95 to 1.05 of itself (a random factor, here by
/// the part's place), as do 2 and 4; for 3 the top speed is at least the bottom one and the top
/// wind at least the bottom.
#[derive(Debug, Clone, PartialEq)]
pub struct SpinDef {
    pub node: usize,
    pub function: i32,
    pub axis: Vec3,
    pub min: f32,
    pub max: f32,
    pub wind_min: f32,
    pub wind_max: f32,
}

impl SpinDef {
    fn of(part: &GameData, node: usize) -> Option<SpinDef> {
        let function = part.ints.get("rotation function").copied().unwrap_or(0);
        if !(1..=4).contains(&function) {
            return None;
        }
        let f = |k: &str| part.floats.get(k).copied().or_else(|| part.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
        let axis = match part.ints.get("rotation axis").copied().unwrap_or(1) {
            0 => Vec3::X,
            1 => Vec3::Y,
            2 => Vec3::Z,
            _ => Vec3::ZERO,
        };
        let (mut min, mut max) = (f("rotation speed min").to_radians(), f("rotation speed max").to_radians());
        let (wind_min, mut wind_max) = (f("wind speed rotation min"), f("wind speed rotation max"));
        if function == 3 {
            max = max.max(min);
            wind_max = wind_max.max(wind_min);
        }
        min = min.min(max.max(min));
        Some(SpinDef { node, function, axis, min, max, wind_min, wind_max })
    }

    /// F037682 / F029... (the wind listener, 0x140549c60): the part's spin speed (radians a
    /// second) for wind speed `wind` and machine work rate `rate` (0 .. 1): function 1 its top
    /// speed (times `jitter`, 0.95 .. 1.05); 2 its speed range times the work rate; 3 none under
    /// its bottom wind, its top speed from its top wind, in between in proportion; 4 (a vane)
    /// its turning speed.
    pub fn speed(&self, wind: f32, rate: f32, jitter: f32) -> f32 {
        match self.function {
            1 => self.max * jitter,
            2 => (self.max - self.min) * jitter * rate,
            3 => {
                if wind < self.wind_min {
                    0.0
                } else if wind >= self.wind_max {
                    self.max
                } else {
                    self.min + (self.max - self.min) * (wind - self.wind_min) / (self.wind_max - self.wind_min).max(1e-3)
                }
            }
            _ => self.max * jitter,
        }
    }
}

impl PlacedPart<'_> {
    /// Whether a node above it (or it) turns: a turret's swivel, or a part that spins.
    pub fn swivels(&self) -> bool {
        self.chain.iter().any(|(_, a)| a.is_some()) || !self.spins.is_empty()
    }

    /// Its place with the swivelling nodes turned: `yaw` about y, `pitch` about x (radians).
    pub fn posed(&self, yaw: f32, pitch: f32) -> Transform {
        posed_chain(&self.chain, yaw, pitch, self.scale)
    }
}

/// A part's node chain's place with its swivelling nodes turned (`PlacedPart::posed`): each node
/// at its offset in its parent's frame, turned, then scaled by `scale` (an Ogre node: position,
/// orientation, scale; F037846).
pub fn posed_chain(chain: &[(Vec3, Option<i32>)], yaw: f32, pitch: f32, scale: f32) -> Transform {
    let mut t = Transform::IDENTITY;
    for (offset, axis) in chain {
        t = t * Transform::from_translation(*offset);
        match axis {
            Some(1) => t = t * Transform::from_rotation(Quat::from_rotation_y(yaw)),
            Some(0) => t = t * Transform::from_rotation(Quat::from_rotation_x(pitch)),
            _ => {}
        }
        if scale != 1.0 {
            t = t * Transform::from_scale(Vec3::splat(scale));
        }
    }
    t
}

/// `part_meshes_of` with each part placed ([`PlacedPart`]), scaled by the building's "scale"
/// (F037846, `kenshi_world::building_scale`).
pub fn part_meshes_placed<'a>(data: &'a GameDataContainer, b: &'a GameData, destroyed: bool) -> Vec<PlacedPart<'a>> {
    let scale = kenshi_world::building_scale(b);
    let mat = b.refs("material").first().and_then(|(sid, _)| data.get(sid));
    parts_placed(data, b.refs("parts").iter().filter_map(|(sid, _)| data.get(sid)), mat, destroyed, scale, scale)
}

/// A building's "interior" parts placed (F037851 makes each as it does a part, F037849 /
/// F037846, on the building's node): each with its offsets and its own parts, scaled by the
/// building's "scale"; in ruins by F037849's rule ([`part_mesh`]).
pub fn interior_parts_placed<'a>(data: &'a GameDataContainer, b: &'a GameData, destroyed: bool) -> Vec<PlacedPart<'a>> {
    let scale = kenshi_world::building_scale(b);
    parts_placed(data, b.refs("interior").iter().filter_map(|(sid, _)| data.get(sid)), None, destroyed, scale, scale)
}

/// A door's meshes placed in its building's frame (a DoorStuff is made at its building's place,
/// F037851): its record's own mesh and its parts, their offsets scaled by the door record's
/// "scale" and their meshes by the building's, `scale` (the door's +0x1a0 is set, so F037846
/// takes the scale of its building, its vtable 0x3d0).
pub fn door_parts_placed<'a>(data: &'a GameDataContainer, door: &'a GameData, scale: f32) -> Vec<PlacedPart<'a>> {
    let mat = door.refs("material").first().and_then(|(sid, _)| data.get(sid));
    let mut out: Vec<PlacedPart<'a>> = part_mesh(door, false)
        .map(|m| PlacedPart { mesh: m.as_str(), record: door, material: mat, local: posed_chain(&[(Vec3::ZERO, None)], 0.0, 0.0, scale), chain: vec![(Vec3::ZERO, None)], spins: Vec::new(), scale })
        .into_iter()
        .collect();
    out.extend(parts_placed(data, door.refs("parts").iter().filter_map(|(sid, _)| data.get(sid)), mat, false, kenshi_world::building_scale(door), scale));
    out
}

/// @fn F037846
///
/// Parts placed as F037846 places each (F037847 / F037850 make a part's own parts children of
/// its node): its node at its "offset X/Y/Z" times `offsets` (none for a part "is for position
/// marker": F037849 keeps that offset as the building's marker, the mesh stays at its parent's
/// place), scaled by `scale`; its parts below it. F037850 hangs a part's parts on its node only
/// when the part has an entity (+8 of the part F037849 returns), else on the building's own node
/// (+0x200): the parts of a part that draws nothing are placed from the building's frame.
fn parts_placed<'a>(
    data: &'a GameDataContainer,
    parts: impl Iterator<Item = &'a GameData>,
    inherited: Option<&'a GameData>,
    destroyed: bool,
    offsets: f32,
    scale: f32,
) -> Vec<PlacedPart<'a>> {
    #[allow(clippy::too_many_arguments)]
    fn place<'a>(
        data: &'a GameDataContainer,
        part: &'a GameData,
        inherited: Option<&'a GameData>,
        chain: &[(Vec3, Option<i32>)],
        spins: &[SpinDef],
        depth: u32,
        destroyed: bool,
        (offsets, scale): (f32, f32),
        out: &mut Vec<PlacedPart<'a>>,
    ) {
        let mat = part.refs("material").first().and_then(|(sid, _)| data.get(sid)).or(inherited);
        let f = |k: &str| part.floats.get(k).copied().unwrap_or(0.0);
        let marker = part.bools.get("is for position marker").copied().unwrap_or(false);
        let offset = if marker { Vec3::ZERO } else { Vec3::new(f("offset X"), f("offset Y"), f("offset Z")) * offsets };
        let swivel = (part.ints.get("rotation function") == Some(&5)).then(|| part.ints.get("rotation axis").copied().unwrap_or(1));
        let mut here = chain.to_vec();
        here.push((offset, swivel));
        let mut spinning = spins.to_vec();
        spinning.extend(SpinDef::of(part, here.len() - 1));
        let drawn = part_mesh(part, destroyed);
        if let Some(m) = drawn {
            let local = posed_chain(&here, 0.0, 0.0, scale);
            out.push(PlacedPart { mesh: m.as_str(), record: part, material: mat, local, chain: here.clone(), spins: spinning.clone(), scale });
        }
        if depth < 8 {
            let (chain, spins): (&[(Vec3, Option<i32>)], &[SpinDef]) = if drawn.is_some() { (&here, &spinning) } else { (&[], &[]) };
            for child in part.refs("parts").iter().filter_map(|(sid, _)| data.get(sid)) {
                place(data, child, mat, chain, spins, depth + 1, destroyed, (offsets, scale), out);
            }
        }
    }
    let mut out = Vec::new();
    for part in parts {
        place(data, part, inherited, &[], &[], 0, destroyed, (offsets, scale), &mut out);
    }
    out
}

/// A door's mesh: its zone, building (placement), door (its place in the building's "doors")
/// and its place shut; moved by the game as the door opens.
#[derive(Component, Clone, Copy, Debug)]
pub struct DoorPiece {
    pub zone: (i32, i32),
    pub building: usize,
    pub index: usize,
    pub rest: Transform,
}

/// What a building's interior holds while it is open (F037852 / F037853 / F037736): its
/// "interior" parts (floors, inner walls, stairs; F037852 makes them as the interior opens, F037736
/// removes them as it closes) and the furniture of its interior layout that is not "outside" (its
/// state record's flags, F037789; F038257 makes it hidden, F037728 / F037736 hide it while the
/// interior is closed). The game shows them while the building is open and for 10 s after
/// (`hide_roofs`). (assumption: furniture of the exterior layout and the building record's own
/// instances are outside) A ruin's interior never opens: every caller of F037853 passes it
/// "not destroyed" (F045556 skips a building whose vtable 0x330, F023159, reads +0x1a1 set, and
/// shows the others' with +0x1a1 == 0; F044071, F044109, F044132, F051381 likewise), so its
/// interior parts, made without entities (F037851, param_6 2), never get them (F037852); and it
/// has no interior layout (`Placement::layout_names`).
#[derive(Component, Clone, Copy, Debug)]
pub struct InteriorContent;

/// A piece of the furniture a building places (its record's instances, F037795, and its
/// layouts', F037767: each a building made with it as parent, F038257, so in its interior's
/// +0xe8 map), which buying the building destroys (F037770, `Sim::destroy_interior`).
#[derive(Component, Clone, Copy, Debug)]
pub struct InteriorFurniture;

/// A building part that moves: a turret's head (swivelling nodes, posed by [`TurretAims`]) or
/// a part that spins by itself (`spins`: fans, machines, wind generators); its building's place
/// (world units) and its node chain, posed each frame (`pose_swivels`).
#[derive(Component, Clone, Debug)]
pub struct Swivel {
    pub building: Transform,
    /// The building's world position (units), the key into [`TurretAims`] and [`PartMotion`].
    pub at: Vec3,
    pub chain: Vec<(Vec3, Option<i32>)>,
    pub spins: Vec<SpinDef>,
    /// Each spinning node's angle (radians; F037803 starts it at random: by the place here).
    pub angles: Vec<f32>,
    /// Each node's scale (`PlacedPart::scale`).
    pub scale: f32,
}

impl Swivel {
    pub fn new(building: Transform, at: Vec3, chain: Vec<(Vec3, Option<i32>)>, spins: Vec<SpinDef>, scale: f32) -> Swivel {
        let angles = spins.iter().enumerate().map(|(k, _)| jitter_of(at, k) * std::f32::consts::TAU).collect();
        Swivel { building, at, chain, spins, angles, scale }
    }
}

/// A stable 0 .. 1 for a part at `at` (its spin's random start and speed factor).
fn jitter_of(at: Vec3, k: usize) -> f32 {
    let h = (at.x * 12.9898 + at.z * 78.233 + k as f32 * 37.719).sin() * 43758.547;
    h - h.floor()
}

/// What moves the spinning parts: the wind where the camera is (the weather's speed and the
/// way it blows on the ground plane), each machine's work rate by its building's place
/// ([`TurretAims::key`]), and the game's frame time.
#[derive(Resource, Default)]
pub struct PartMotion {
    pub wind_speed: f32,
    pub wind_dir: Vec2,
    pub rates: HashMap<(i32, i32, i32), f32>,
    pub dt: f32,
}

/// Turret heads' aim by their building's world position (rounded units): yaw and pitch
/// (radians) relative to the building.
#[derive(Resource, Default)]
pub struct TurretAims(pub HashMap<(i32, i32, i32), (f32, f32)>);

impl TurretAims {
    /// The key: the ground-plane position in whole units (the height left out: a placement's
    /// height may come from its state record).
    pub fn key(at: Vec3) -> (i32, i32, i32) {
        (at.x.round() as i32, 0, at.z.round() as i32)
    }
}

/// Swivelling parts posed by their turret's aim.
pub fn pose_swivels(aims: Res<TurretAims>, motion: Option<Res<PartMotion>>, mut q: Query<(&mut Swivel, &mut Transform)>, mut once: Local<u32>) {
    *once += 1;
    if *once == 900 && std::env::var("KENSHI_RANGED_DEBUG").is_ok() {
        let mut keys: Vec<_> = q.iter().map(|(s, _)| TurretAims::key(s.at)).collect();
        keys.sort();
        keys.dedup();
        let hit = keys.iter().filter(|k| aims.0.contains_key(k)).count();
        eprintln!("swivels at {keys:?}; {hit} of {} aimed ({} aims)", keys.len(), aims.0.len());
    }
    let still = PartMotion::default();
    let m = motion.as_deref().unwrap_or(&still);
    // (testing) KENSHI_SPIN_DEBUG: the wind and the first spinning parts every 60 frames
    if *once % 60 == 0 && std::env::var("KENSHI_SPIN_DEBUG").is_ok() {
        let spinning: Vec<String> = q.iter().filter(|(s, _)| !s.spins.is_empty()).take(4).map(|(s, _)| format!("{:?} f{:?} {:?}", s.at.round(), s.spins.iter().map(|d| d.function).collect::<Vec<_>>(), s.angles)).collect();
        eprintln!("spin: wind {:.1} {:?}, {} rates; {spinning:?}", m.wind_speed, m.wind_dir, m.rates.len());
    }
    for (mut s, mut t) in &mut q {
        let (yaw, pitch) = aims.0.get(&TurretAims::key(s.at)).copied().unwrap_or((0.0, 0.0));
        if s.spins.is_empty() {
            *t = s.building * posed_chain(&s.chain, yaw, pitch, s.scale);
            continue;
        }
        // the spinning nodes (F037682): each turned by its speed, a vane toward the wind
        let rate = m.rates.get(&TurretAims::key(s.at)).copied().unwrap_or(0.0);
        let at = s.at;
        let building_rot = s.building.rotation;
        for k in 0..s.spins.len() {
            let d = s.spins[k].clone();
            let jitter = 0.95 + 0.1 * jitter_of(at, k + 7);
            if d.function == 4 {
                // the head turns its local x across the wind ((-z, 0, x) of the way it blows in
                // its frame) at its turning speed; no wind, it stays
                if m.wind_speed > 0.0 && m.wind_dir != Vec2::ZERO {
                    let w = building_rot.inverse() * Vec3::new(m.wind_dir.x, 0.0, m.wind_dir.y);
                    let target = (-w.x).atan2(-w.z);
                    let mut diff = (target - s.angles[k]).rem_euclid(std::f32::consts::TAU);
                    if diff > std::f32::consts::PI {
                        diff -= std::f32::consts::TAU;
                    }
                    let step = d.speed(m.wind_speed, rate, jitter) * m.dt;
                    s.angles[k] += diff.clamp(-step, step);
                }
            } else {
                s.angles[k] = (s.angles[k] + d.speed(m.wind_speed, rate, jitter) * m.dt).rem_euclid(std::f32::consts::TAU);
            }
        }
        let mut pose = Transform::IDENTITY;
        for (n, (offset, axis)) in s.chain.iter().enumerate() {
            pose = pose * Transform::from_translation(*offset);
            match axis {
                Some(1) => pose = pose * Transform::from_rotation(Quat::from_rotation_y(yaw)),
                Some(0) => pose = pose * Transform::from_rotation(Quat::from_rotation_x(pitch)),
                _ => {}
            }
            for (k, d) in s.spins.iter().enumerate() {
                if d.node == n && d.axis != Vec3::ZERO {
                    pose = pose * Transform::from_rotation(Quat::from_axis_angle(d.axis, s.angles[k]));
                }
            }
            if s.scale != 1.0 {
                pose = pose * Transform::from_scale(Vec3::splat(s.scale));
            }
        }
        *t = s.building * pose;
    }
}

/// A record's own mesh (a BUILDING_PART's "phs or mesh") and its parts' meshes.
pub fn record_meshes<'a>(data: &'a GameDataContainer, r: &'a GameData) -> Vec<(&'a str, Option<&'a GameData>)> {
    record_meshes_of(data, r, false)
}

/// `record_meshes` in a building in ruins or not ([`part_mesh`]).
pub fn record_meshes_of<'a>(data: &'a GameDataContainer, r: &'a GameData, destroyed: bool) -> Vec<(&'a str, Option<&'a GameData>)> {
    let mat = r.refs("material").first().and_then(|(sid, _)| data.get(sid));
    let mut out: Vec<(&str, Option<&GameData>)> = part_mesh(r, destroyed).map(|m| (m.as_str(), mat)).into_iter().collect();
    for (m, pm) in part_meshes_of(data, r, destroyed) {
        out.push((m, pm.or(mat)));
    }
    out
}

/// The "building floor" of each mesh a building's parts, interior parts and doors draw (a part
/// without one takes its parent's).
pub fn mesh_floors<'a>(data: &'a GameDataContainer, b: &'a GameData) -> HashMap<&'a str, i32> {
    fn walk<'a>(data: &'a GameDataContainer, r: &'a GameData, inherited: i32, depth: u32, out: &mut HashMap<&'a str, i32>) {
        if depth > 8 {
            return;
        }
        let f = r.ints.get("building floor").copied().unwrap_or(inherited).min(3);
        if let Some(m) = r.files.get("phs or mesh").filter(|s| s.to_lowercase().ends_with(".mesh")) {
            out.entry(m.as_str()).or_insert(f);
        }
        for (sid, _) in r.refs("parts").iter().chain(r.refs("interior")).chain(r.refs("doors")) {
            if let Some(c) = data.get(sid) {
                walk(data, c, f, depth + 1, out);
            }
        }
    }
    let mut out = HashMap::new();
    walk(data, b, 0, 0, &mut out);
    out
}

/// What a building draws besides its shell, in its own frame: its "interior" parts (floors,
/// inner walls, stairs), its "doors", the furniture its record places as instances, and the
/// furniture of its interior and exterior layouts (interiors.level, chosen by the placement's
/// state record, `kenshi_world::nodes::Layouts`). Nodes (invisible) are left out.
/// A mesh of a building's interior parts, doors and furniture: mesh, material, place in the
/// building, whether an interior part, for a turret's swivelling part its instance's place,
/// node chain, spins and node scale, its door, and whether it is interior content
/// ([`InteriorContent`]).
/// An interior mesh: mesh, material, place, interior part, swivel, door, interior content, and
/// the rendering distance of the building it is of (the building's, a door's or furniture's own,
/// [`draw_range`]).
pub type InteriorMesh<'a> = (&'a str, Option<&'a GameData>, Transform, bool, Option<(Transform, Vec<(Vec3, Option<i32>)>, Vec<SpinDef>, f32)>, Option<usize>, bool, f32);

pub fn interior_meshes<'a>(
    data: &'a GameDataContainer,
    b: &'a GameData,
    layouts: &'a kenshi_world::nodes::Layouts,
    p: &kenshi_world::Placement,
) -> Vec<InteriorMesh<'a>> {
    let mut out = Vec::new();
    let scale = kenshi_world::building_scale(b);
    // a ruin's interior parts are never shown ([`InteriorContent`]: its interior never opens;
    // F037859 makes them only for a building not built, +0x160, which F037799 loads from the state's "is complete": true in every zone state,
    // `building_states`);
    // it has no doors (F037851)
    for part in interior_parts_placed(data, b, false).into_iter().filter(|_| !p.destroyed) {
        out.push((part.mesh, part.material, part.local, true, None, None, true, draw_range(data, b)));
    }
    for (n, (sid, _)) in b.refs("doors").iter().enumerate().filter(|_| !p.destroyed) {
        if let Some(r) = data.get(sid) {
            for part in door_parts_placed(data, r, scale) {
                out.push((part.mesh, part.material, part.local, false, None, Some(n), false, draw_range(data, r)));
            }
        }
    }
    // a piece of furniture (a child BUILDING, F038256 -> F031786: placed in the building's frame,
    // its parts scaled by its own "scale"): one of the record's instances at its position times
    // the building's scale (F037795), a layout's as the layout has it (F037767)
    let place = |i: &'a kenshi_io::fcs::Instance, at: f32, content: bool, out: &mut Vec<InteriorMesh<'a>>| {
        let Some(t) = data.get(&i.target) else { return };
        if t.bools.get("is node").copied().unwrap_or(false) {
            return;
        }
        let [w, x, y, z] = i.rotation;
        let local = Transform::from_translation(Vec3::from(i.position) * at)
            .with_rotation(Quat::from_xyzw(x, y, z, w).normalize());
        let range = draw_range(data, t);
        for part in part_meshes_placed(data, t, false) {
            let chain = part.swivels().then(|| (part.chain.clone(), part.spins.clone(), part.scale));
            out.push((part.mesh, part.material, local * part.local, false, chain.map(|(c, sp, sc)| (local, c, sp, sc)), None, content, range));
        }
        for part in interior_parts_placed(data, t, false) {
            out.push((part.mesh, part.material, local * part.local, false, None, None, content, range));
        }
    };
    for i in &b.instances {
        place(i, scale, false, &mut out);
    }
    // the interior layout's furniture not "outside" (its state record's flags, F037789) is the
    // interior's; (assumption) the exterior layout's is outside (F038257 marks one outside by its
    // layout entry), and a layout named as both is taken as the exterior one
    for name in p.layout_names().filter(|n| p.interior.as_ref() == Some(*n) && p.exterior.as_ref() != Some(*n)) {
        let outside = layouts.outside(data, &p.building, name);
        for (k, i) in layouts.for_building(data, &p.building, name).iter().enumerate() {
            place(i, 1.0, !outside.get(k).copied().unwrap_or(false), &mut out);
        }
    }
    if let Some(name) = &p.exterior {
        for i in layouts.for_building(data, &p.building, name) {
            place(i, 1.0, false, &mut out);
        }
    }
    out
}

/// The furnishing layouts (read once).
pub fn layouts(root: &Path) -> &'static kenshi_world::nodes::Layouts {
    static L: std::sync::OnceLock<kenshi_world::nodes::Layouts> = std::sync::OnceLock::new();
    L.get_or_init(|| kenshi_world::nodes::Layouts::load(root))
}

/// @fn F037795
///
/// The EFFECT instances placed on a building and on its parts (recursively): effect record,
/// local position and orientation. F037795 hangs each on the scene node of what holds it at its
/// position (F023238): the building's own at their place in its frame, a part's on the part's
/// node (F037850), so at its offsets and scaled with it ([`node_frame`]).
pub fn placed_effects(data: &GameDataContainer, b: &GameData) -> Vec<(String, Vec3, Quat)> {
    fn walk(data: &GameDataContainer, node: &GameData, at: Transform, scale: f32, depth: u32, out: &mut Vec<(String, Vec3, Quat)>) {
        if depth > 8 {
            return;
        }
        for i in &node.instances {
            if data.get(&i.target).and_then(|t| t.item_type()) == Some(kenshi_data::ItemType::Effect) {
                let [w, x, y, z] = i.rotation;
                out.push((i.target.clone(), at.transform_point(Vec3::from(i.position)), at.rotation * Quat::from_xyzw(x, y, z, w).normalize()));
            }
        }
        for part in node.refs("parts").iter().filter_map(|(sid, _)| data.get(sid)) {
            walk(data, part, node_frame(at, part, scale), scale, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(data, b, Transform::IDENTITY, kenshi_world::building_scale(b), 0, &mut out);
    out
}

/// A part's scene node in its building's frame (F037846): its parent's node, moved by its offsets
/// times the building's `scale` (none for a part "is for position marker"), scaled by it.
fn node_frame(parent: Transform, part: &GameData, scale: f32) -> Transform {
    let f = |k: &str| part.floats.get(k).copied().unwrap_or(0.0);
    let marker = part.bools.get("is for position marker").copied().unwrap_or(false);
    let offset = if marker { Vec3::ZERO } else { Vec3::new(f("offset X"), f("offset Y"), f("offset Z")) * scale };
    let t = parent * Transform::from_translation(offset);
    if scale != 1.0 { t * Transform::from_scale(Vec3::splat(scale)) } else { t }
}

/// The LIGHT instances a building places (F037794 / F045912 make an Ogre light of each, on the
/// scene node of what holds it): those on it and on its parts (each part at its offsets), and
/// those of the furniture it places (its own instances and its interior and exterior layouts'):
/// light record, position and orientation in the building's frame. F037795 puts each at its
/// position times the building's "scale": the building's own in its frame, a part's on the
/// part's node, itself scaled ([`node_frame`]); a piece of furniture's by its own scale.
pub fn placed_lights(
    data: &GameDataContainer,
    b: &GameData,
    layouts: Option<(&kenshi_world::nodes::Layouts, &kenshi_world::Placement)>,
) -> Vec<(String, Vec3, Quat)> {
    lights_of(data, b, layouts, true).into_iter().map(|(l, at, rot, ..)| (l, at, rot)).collect()
}

/// @fn F037795
///
/// `placed_lights`, each with whether it is indoors: a light of furniture inside the building
/// (its interior layout's, not "outside", `Layouts::outside`; F037795 passes a building inside
/// another and not outside to F037794 -> F045912, whose custom parameter x it clears: lit day
/// and night, shown with the interior). The building's own lights and the rest are out of doors
/// (dark by day, F030155).
pub fn placed_lights_inside(
    data: &GameDataContainer,
    b: &GameData,
    layouts: Option<(&kenshi_world::nodes::Layouts, &kenshi_world::Placement)>,
) -> Vec<(String, Vec3, Quat, bool)> {
    lights_of(data, b, layouts, true).into_iter().map(|(l, at, rot, inside, _)| (l, at, rot, inside)).collect()
}

/// `placed_lights_inside`, each with the place (in the building's frame) of the furniture
/// whose light it is; None for the building's own (on it or its parts).
#[allow(clippy::type_complexity)]
pub fn placed_lights_held(
    data: &GameDataContainer,
    b: &GameData,
    layouts: Option<(&kenshi_world::nodes::Layouts, &kenshi_world::Placement)>,
) -> Vec<(String, Vec3, Quat, bool, Option<Vec3>)> {
    lights_of(data, b, layouts, true)
}

/// `placed_lights`, with or without the furniture's, each with the place of the furniture
/// holding it.
#[allow(clippy::type_complexity)]
fn lights_of(
    data: &GameDataContainer,
    b: &GameData,
    layouts: Option<(&kenshi_world::nodes::Layouts, &kenshi_world::Placement)>,
    furniture: bool,
) -> Vec<(String, Vec3, Quat, bool, Option<Vec3>)> {
    // `at`: the frame of what holds them (the building's, or a part's node with its scale);
    // `scale`: the building's (or the furniture's) "scale"; `held`: the furniture's place
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn walk(data: &GameDataContainer, node: &GameData, at: Transform, scale: f32, depth: u32, furniture: bool, held: Option<Vec3>, out: &mut Vec<(String, Vec3, Quat, Option<Vec3>)>) {
        if depth > 8 {
            return;
        }
        for i in &node.instances {
            let Some(t) = data.get(&i.target) else { continue };
            let [w, x, y, z] = i.rotation;
            let rot = Quat::from_xyzw(x, y, z, w).normalize();
            match t.item_type() {
                Some(kenshi_data::ItemType::Light) => out.push((i.target.clone(), at.transform_point(Vec3::from(i.position) * scale), at.rotation * rot, held)),
                // furniture it places, with its own lights (a child building in the building's
                // frame, F038256)
                Some(kenshi_data::ItemType::Building) if depth == 0 && furniture => {
                    let local = at * Transform::from_translation(Vec3::from(i.position) * scale).with_rotation(rot);
                    walk(data, t, local, kenshi_world::building_scale(t), depth + 1, furniture, Some(local.translation), out)
                }
                _ => {}
            }
        }
        for part in node.refs("parts").iter().filter_map(|(sid, _)| data.get(sid)) {
            walk(data, part, node_frame(at, part, scale), scale, depth + 1, furniture, held, out);
        }
    }
    let mut own = Vec::new();
    walk(data, b, Transform::IDENTITY, kenshi_world::building_scale(b), 0, furniture, None, &mut own);
    let mut out: Vec<(String, Vec3, Quat, bool, Option<Vec3>)> = own.into_iter().map(|(l, at, rot, held)| (l, at, rot, false, held)).collect();
    if let Some((layouts, p)) = layouts {
        for name in p.layout_names() {
            // the interior layout's furniture not outside is indoors (a layout named as both is
            // the exterior one)
            let interior = p.interior.as_ref() == Some(name) && p.exterior.as_ref() != Some(name);
            let outside = layouts.outside(data, &p.building, name);
            for (k, i) in layouts.for_building(data, &p.building, name).iter().enumerate() {
                let Some(t) = data.get(&i.target) else { continue };
                let [w, x, y, z] = i.rotation;
                let local = Transform::from_translation(Vec3::from(i.position)).with_rotation(Quat::from_xyzw(x, y, z, w).normalize());
                let mut found = Vec::new();
                walk(data, t, local, kenshi_world::building_scale(t), 1, furniture, Some(local.translation), &mut found);
                let inside = interior && !outside.get(k).copied().unwrap_or(false);
                out.extend(found.into_iter().map(|(l, at, rot, held)| (l, at, rot, inside, held)));
            }
        }
    }
    out
}

/// The LIGHT instances of a building itself and its parts (not of the furniture it places), as
/// `placed_lights` gives them: what its setLightsOn switches (F029364).
pub fn own_lights(data: &GameDataContainer, b: &GameData) -> Vec<(String, Vec3, Quat)> {
    lights_of(data, b, None, false).into_iter().map(|(l, at, rot, ..)| (l, at, rot)).collect()
}

/// Load zone (X, Y) with `margin` units of terrain around it.
/// The map's features by zone (read once).
pub fn map_features(root: &Path) -> &'static HashMap<(i32, i32), Vec<kenshi_world::map_features::MapFeature>> {
    static FEATURES: std::sync::OnceLock<HashMap<(i32, i32), Vec<kenshi_world::map_features::MapFeature>>> = std::sync::OnceLock::new();
    FEATURES.get_or_init(|| kenshi_world::map_features::load(root))
}

pub fn load_zone(
    root: &Path,
    data: &GameDataContainer,
    res: &Resources,
    terrain: &mut Terrain,
    zone: (i32, i32),
    margin: f32,
) -> Result<ZoneScene, String> {
    // a zone without a zone file: its terrain only
    let placed = kenshi_world::read_zone(root, zone.0, zone.1).map(|z| placements(&z)).unwrap_or_default();
    load_zone_at(root, data, res, terrain, zone, margin, None, placed)
}

/// Load zone (X, Y) placed relative to `origin` (else its own: its buildings' centre on the
/// ground); a zone without a zone file has its terrain only.
pub fn load_zone_shared(
    root: &Path,
    data: &GameDataContainer,
    res: &Resources,
    terrain: &mut Terrain,
    zone: (i32, i32),
    margin: f32,
    origin: Vec3,
) -> Result<ZoneScene, String> {
    let placed = kenshi_world::read_zone(root, zone.0, zone.1).map(|z| placements(&z)).unwrap_or_default();
    load_zone_at(root, data, res, terrain, zone, margin, Some(origin), placed)
}

#[allow(clippy::too_many_arguments)]
fn load_zone_at(
    root: &Path,
    data: &GameDataContainer,
    res: &Resources,
    terrain: &mut Terrain,
    zone: (i32, i32),
    margin: f32,
    shared: Option<Vec3>,
    placed: Vec<kenshi_world::Placement>,
) -> Result<ZoneScene, String> {
    // centre on the buildings, or the zone centre when empty
    let (cx, cz) = if placed.is_empty() {
        let c = |i: i32| i as f32 * ZONE_SIZE - WORLD_SIZE / 2.0 + ZONE_SIZE / 2.0;
        (c(zone.0), c(zone.1))
    } else {
        let k = placed.len() as f32;
        (
            placed.iter().map(|p| p.position[0]).sum::<f32>() / k,
            placed.iter().map(|p| p.position[2]).sum::<f32>() / k,
        )
    };
    let origin = match shared {
        Some(o) => o,
        None => Vec3::new(
            cx,
            terrain.height_at(cx, cz).map_err(|e| e.to_string())?,
            cz,
        ),
    };
    // the terrain round the zone's own square when placed on a shared origin
    let (cx, cz) = if shared.is_some() {
        let c = |i: i32| i as f32 * ZONE_SIZE - WORLD_SIZE / 2.0 + ZONE_SIZE / 2.0;
        (c(zone.0), c(zone.1))
    } else {
        (cx, cz)
    };

    let half = ZONE_SIZE / 2.0 + margin;
    let (c0, r0) = terrain.sample_of(cx - half, cz - half);
    let n = ((2.0 * half) / terrain.spacing()) as u32 + 1;
    let patch = terrain
        .patch(c0.max(0.0) as u32, r0.max(0.0) as u32, n, n, 1)
        .map_err(|e| e.to_string())?;

    // the interiors (world units), before the placements are consumed
    let interiors = kenshi_world::interior::interiors(data, res, &placed);
    let mut to_local: HashMap<usize, Mat4> = HashMap::new();
    let mut records: HashMap<usize, String> = HashMap::new();
    let mut ruins: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut pieces = Vec::new();
    let mut effects = Vec::new();
    let mut lights = Vec::new();
    let mut lights_inside = Vec::new();
    let mut lights_of = Vec::new();
    let mut effects_of = Vec::new();
    // each placement's BUILDING (its collision groups, `part_group`)
    let placed_records: Vec<String> = placed.iter().map(|p| p.building.clone()).collect();
    let placed_names: Vec<String> = placed.iter().map(|p| data.get(&p.building).map_or(p.building.clone(), |r| r.name.clone())).collect();
    for (bi, p) in placed.into_iter().enumerate() {
        let Some(b) = data.get(&p.building) else {
            continue;
        };
        records.insert(bi, p.building.clone());
        if p.destroyed {
            ruins.insert(bi);
        }
        // (testing) KENSHI_HIDE_BUILDINGS=a|b: buildings whose name holds any of those not drawn
        if let Ok(h) = std::env::var("KENSHI_HIDE_BUILDINGS")
            && h.split('|').any(|w| !w.is_empty() && b.name.contains(w))
        {
            continue;
        }
        let [x, y, z] = p.position;
        let [w, qx, qy, qz] = p.rotation;
        let transform =
            Transform::from_translation(Vec3::new(x, p.world_y.unwrap_or(y), z) - origin)
                .with_rotation(Quat::from_xyzw(qx, qy, qz, w).normalize());
        to_local.insert(bi, (Transform::from_translation(origin) * transform).to_matrix().inverse());
        let floors = mesh_floors(data, b);
        if std::env::var("KENSHI_BUILDING_DEBUG").is_ok() {
            let parts: Vec<String> = b
                .refs("parts")
                .iter()
                .filter_map(|(sid, _)| data.get(sid))
                .map(|r| format!("{} f{:?} roof {:?}", r.name, r.ints.get("building floor"), r.bools.get("is unwalkable roof")))
                .collect();
            eprintln!("building {bi}: {} ({}) parts {parts:?}", b.name, b.string_id);
        }
        // F029401 -> UseableStuff::setOn (F029284): one switched off has its lights and effects
        // off (slots 140 / 141; the effects otherwise run while it is complete and in view,
        // F037702 / F037859); its furniture's lights are their own
        let off = p.power_on == Some(false);
        if !off {
            for (effect, at, rot) in placed_effects(data, b) {
                effects.push((effect, transform.transform_point(at), transform.rotation * rot));
                effects_of.push(bi);
            }
        }
        for (light, at, rot, inside, held) in placed_lights_held(data, b, Some((layouts(root), &p))) {
            if off && held.is_none() {
                continue;
            }
            lights.push((light, transform.transform_point(at), transform.rotation * rot));
            lights_inside.push(inside.then_some(bi));
            lights_of.push((bi, held));
        }
        // each part where its offsets put it; a turret's swivelling parts also keep their chain
        for part in part_meshes_placed(data, b, p.destroyed) {
            if let Some(mesh) = res.find(part.mesh) {
                let swivel = part.swivels().then(|| Swivel::new(transform, Vec3::new(x, p.world_y.unwrap_or(y), z), part.chain.clone(), part.spins.clone(), part.scale));
                pieces.push(Piece {
                    mesh,
                    look: ObjectLook::from_record(part.material, |f| res.find(f)).for_building(),
                    transform: transform * part.local,
                    foliage_range: None,
                    building: Some(bi),
                    floor: Some(floors.get(part.mesh).copied().unwrap_or(0)),
                    local_y: 0.0,
                    local: part.local,
                    interior: false,
                    swivel,
                    door: None,
                    content: false,
                    range: draw_range(data, b),
                    furniture: false,
                });
            }
        }
        for (m, mat, local, interior, swivel, door, content, range) in interior_meshes(data, b, layouts(root), &p) {
            if let Some(mesh) = res.find(m) {
                let swivel = swivel.map(|(inst, chain, spins, scale)| {
                    let base = transform * inst;
                    Swivel::new(base, base.translation + origin, chain, spins, scale)
                });
                // interior parts and doors have their floor; furniture goes by its height
                let floor = (interior || door.is_some()).then(|| floors.get(m).copied().unwrap_or(0));
                pieces.push(Piece {
                    mesh,
                    look: ObjectLook::from_record(mat, |f| res.find(f)).for_building(),
                    transform: transform * local,
                    foliage_range: None,
                    building: Some(bi),
                    floor,
                    local_y: local.translation.y,
                    local,
                    interior,
                    swivel,
                    door,
                    content,
                    range,
                    furniture: !interior && door.is_none(),
                });
            }
        }
    }
    // the zone's map features (kenshi_world::map_features; F032048 builds each: its mesh, the
    // object material getObjectMaterial gives its "texture mode", F046403, so mode 2 is drawn
    // with the terrain's material; its "collision"); a "hidden" one is not drawn. Its
    // "local coordinates" and "distance" the game never reads (no code names the first; the
    // second's readers, F023263, F027673, F027711 and F028452, are other records')
    let mut feature_collision: HashMap<String, String> = HashMap::new();
    if std::env::var("KENSHI_NO_MAP_FEATURES").is_err() {
        for f in map_features(root).get(&zone).into_iter().flatten() {
            let Some(r) = data.get(&f.record) else { continue };
            if r.bools.get("hidden").copied().unwrap_or(false) {
                continue;
            }
            let Some(mesh) = r.files.get("mesh").filter(|m| !m.is_empty()).and_then(|m| res.find(m)) else { continue };
            if let Some(c) = r.files.get("collision").filter(|c| !c.is_empty()).and_then(|c| res.find(c)) {
                feature_collision.insert(mesh.clone(), c);
            }
            let mut look = ObjectLook::from_record(Some(r), |f| res.find(f));
            look.kind = r.ints.get("texture mode").copied().unwrap_or(0);
            let [w, qx, qy, qz] = f.rotation;
            let transform = Transform::from_translation(Vec3::from(f.position) - origin)
                .with_rotation(Quat::from_xyzw(qx, qy, qz, w).normalize())
                .with_scale(Vec3::from(f.scale));
            pieces.push(Piece {
                mesh,
                look,
                transform,
                foliage_range: None,
                building: None,
                floor: None,
                local_y: 0.0,
                local: Transform::IDENTITY,
                interior: false,
                swivel: None,
                door: None,
                content: false,
                range: 1.0,
                furniture: false,
            });
        }
    }
    // a mesh reached twice for the same place (a part both among a building's parts and its
    // interior's, a layout named as both its interior and exterior one) is drawn once: two
    // copies of a surface in one place fight for the depth and flicker
    {
        let mut seen = std::collections::HashSet::new();
        pieces.retain(|p| {
            let t = p.transform.translation;
            let q = p.transform.rotation;
            seen.insert((
                p.mesh.clone(),
                [(t.x * 10.0).round() as i32, (t.y * 10.0).round() as i32, (t.z * 10.0).round() as i32],
                [(q.x * 1000.0).round() as i32, (q.y * 1000.0).round() as i32, (q.z * 1000.0).round() as i32, (q.w * 1000.0).round() as i32],
            ))
        });
    }
    // (testing) KENSHI_DUP_DEBUG: pieces drawn twice in the same place (they flicker)
    if std::env::var("KENSHI_DUP_DEBUG").is_ok() {
        let mut seen: HashMap<(String, [i32; 3], [i32; 4]), usize> = HashMap::new();
        let mut owners: HashMap<(String, [i32; 3], [i32; 4]), Vec<(Option<usize>, bool)>> = HashMap::new();
        for p in &pieces {
            let t = p.transform.translation;
            let q = p.transform.rotation;
            let k = (p.mesh.clone(), [(t.x * 10.0) as i32, (t.y * 10.0) as i32, (t.z * 10.0) as i32], [(q.x * 1000.0) as i32, (q.y * 1000.0) as i32, (q.z * 1000.0) as i32, (q.w * 1000.0) as i32]);
            owners.entry(k.clone()).or_default().push((p.building, p.interior));
            *seen.entry(k).or_default() += 1;
        }
        for (k, o) in owners.iter().filter(|(_, o)| o.len() > 1).take(8) {
            let names: Vec<String> = o.iter().map(|(b, i)| format!("{}#{:?} {}", b.and_then(|b| placed_names.get(b)).cloned().unwrap_or_default(), b, i)).collect();
            eprintln!("  dup {} from {names:?}", k.0);
        }
        let mut dups: Vec<_> = seen.iter().filter(|(_, n)| **n > 1).map(|(k, n)| (k.0.clone(), *n)).collect();
        dups.sort();
        eprintln!("zone {:?}: {} pieces, {} drawn more than once: {:?}", zone, pieces.len(), dups.len(), dups.iter().take(30).collect::<Vec<_>>());
    }
    // each part mesh's collision: its BUILDING_PART's "xml collision"
    let mut collision_of: HashMap<String, String> = data
        .of_type(kenshi_data::ItemType::BuildingPart)
        .filter_map(|r| {
            let m = r.files.get("phs or mesh").and_then(|m| res.find(m))?;
            let x = r.files.get("xml collision").filter(|x| !x.is_empty()).and_then(|x| res.find(x))?;
            Some((m, x))
        })
        .collect();
    collision_of.extend(feature_collision.clone());
    // the doors' meshes (their collision is placed shut; people open doors, so they do not cut
    // the navmesh)
    let door_meshes: std::collections::HashSet<String> = data
        .of_type(kenshi_data::ItemType::Building)
        .flat_map(|b| b.refs("doors").iter().filter_map(|(sid, _)| data.get(sid)).collect::<Vec<_>>())
        .flat_map(|d| record_meshes(data, d).into_iter().filter_map(|(m, _)| res.find(m)))
        .collect();
    // each part mesh's BUILDING_PART (its flags for the collision group)
    let part_of: HashMap<String, &GameData> = data
        .of_type(kenshi_data::ItemType::BuildingPart)
        .filter_map(|r| Some((r.files.get("phs or mesh").and_then(|m| res.find(m))?, r)))
        .collect();
    let group_of = |p: &Piece| -> u8 {
        if feature_collision.contains_key(&p.mesh) {
            return FEATURE_GROUP;
        }
        if door_meshes.contains(&p.mesh) {
            return DOOR_GROUP;
        }
        let building = p.building.and_then(|b| placed_records.get(b)).and_then(|id| data.get(id));
        part_group(part_of.get(&p.mesh).copied(), building, p.floor.unwrap_or(0))
    };
    let (collision, marks): (Vec<_>, Vec<(bool, Option<usize>, u8)>) = pieces
        .iter()
        .filter(|p| p.foliage_range.is_none())
        .filter_map(|p| Some(((p.transform, solids(root, collision_of.get(&p.mesh)?)?), (door_meshes.contains(&p.mesh), p.building, group_of(p)))))
        .unzip();
    let collision_door: Vec<bool> = marks.iter().map(|m| m.0).collect();
    let collision_building: Vec<Option<usize>> = marks.iter().map(|m| m.1).collect();
    let collision_group: Vec<u8> = marks.iter().map(|m| m.2).collect();
    if std::env::var("KENSHI_COLLISION_DEBUG").is_ok() {
        let missing: std::collections::BTreeSet<&str> =
            pieces.iter().filter(|p| !collision_of.contains_key(&p.mesh)).map(|p| p.mesh.as_str()).collect();
        eprintln!("zone {zone:?}: {} pieces, {} with collision; without: {:?}", pieces.len(), collision.len(), missing);
    }
    let mut meshes: HashMap<String, Vec<Mesh>> = HashMap::new();
    for piece in &pieces {
        if !meshes.contains_key(&piece.mesh) {
            let m = ogre_mesh::read(&root.join(&piece.mesh))
                .map(|m| to_bevy(&m).into_iter().map(|(_, m)| m).collect())
                .unwrap_or_default();
            meshes.insert(piece.mesh.clone(), m);
        }
    }
    // each building's floors: where its interior parts of each floor start (building frame; the
    // shell spans every floor from the ground, so it can't tell)
    let mut levels: HashMap<usize, Vec<(i32, f32)>> = HashMap::new();
    // and the top of its interior: furniture at or above it stands on the roof
    let mut tops: HashMap<usize, (f32, i32)> = HashMap::new();
    for piece in pieces.iter().filter(|p| p.interior) {
        let (Some(b), Some(f)) = (piece.building, piece.floor) else { continue };
        // its bounds in the building's frame (placed, scaled with the building)
        let frame = piece.local;
        let boxes: Vec<_> = meshes.get(&piece.mesh).into_iter().flatten().filter_map(|m| m.compute_aabb()).collect();
        let ys: Vec<f32> = boxes
            .iter()
            .flat_map(|a| {
                let (mn, mx) = (Vec3::from(a.min()), Vec3::from(a.max()));
                (0..8).map(move |c| frame.transform_point(Vec3::new(if c & 1 == 0 { mn.x } else { mx.x }, if c & 2 == 0 { mn.y } else { mx.y }, if c & 4 == 0 { mn.z } else { mx.z })).y)
            })
            .collect();
        let lo = ys.iter().copied().fold(f32::MAX, f32::min);
        let hi = ys.iter().copied().fold(f32::MIN, f32::max);
        if lo == f32::MAX {
            continue;
        }
        let t = tops.entry(b).or_insert((f32::MIN, 0));
        *t = (t.0.max(hi), t.1.max(f));
        let l = levels.entry(b).or_default();
        match l.iter_mut().find(|(lf, _)| *lf == f) {
            Some(e) => e.1 = e.1.min(lo),
            None => l.push((f, lo)),
        }
    }
    for piece in pieces.iter_mut() {
        if let (Some(b), None) = (piece.building, piece.floor) {
            piece.floor = Some(match tops.get(&b) {
                // (assumption) on the roof: the floor above the interior's highest
                Some(&(top, f)) if piece.local_y >= top - 5.0 => f + 1,
                _ => floor_of(levels.get(&b).map_or(&[][..], |v| v), piece.local_y),
            });
        }
    }
    let buildings = interiors
        .into_iter()
        .map(|i| BuildingView {
            zone,
            building: i.placement,
            record: records.get(&i.placement).cloned().unwrap_or_default(),
            to_local: to_local.get(&i.placement).copied().unwrap_or(Mat4::IDENTITY),
            levels: levels.get(&i.placement).cloned().unwrap_or_default(),
            destroyed: ruins.contains(&i.placement),
            interior: i,
        })
        .collect();
    let radius_of = |path: &str| {
        meshes.get(path).map_or(0.0, |ms| {
            ms.iter()
                .filter_map(|m| match m.attribute(Mesh::ATTRIBUTE_POSITION) {
                    Some(VertexAttributeValues::Float32x3(p)) => Some(p),
                    _ => None,
                })
                .flatten()
                .map(|v| v[0].hypot(v[2]))
                .fold(0.0f32, f32::max)
        })
    };
    let occupied = pieces
        .iter()
        .filter(|p| p.foliage_range.is_none())
        .map(|p| (p.transform.translation, radius_of(&p.mesh) * p.transform.scale.max_element()))
        .collect();
    Ok(ZoneScene {
        origin,
        collision,
        collision_door,
        collision_building,
        collision_group,
        foliage_collision: Vec::new(),
        terrain: terrain_pieces_where(&patch, Some(origin), 512, 300.0, |_, _| true),
        patch,
        pieces,
        meshes,
        occupied,
        effects,
        effects_of,
        lights,
        lights_inside,
        lights_of,
        grass: Vec::new(),
        zone,
        buildings,
    })
}

/// What a BUILDING (a piece of furniture) stands on the ground with, in its own frame: each
/// placed part's collision ("xml collision") as point sets (`Solids::footprints`), else (a part
/// without one) the corners of its mesh's bounds.
pub fn building_footprints(data: &GameDataContainer, res: &Resources, root: &Path, b: &GameData) -> Vec<Vec<Vec3>> {
    let mut out = Vec::new();
    for part in part_meshes_placed(data, b, false) {
        let coll = part.record.files.get("xml collision").filter(|x| !x.is_empty()).and_then(|x| res.find(x)).and_then(|x| solids(root, &x));
        match coll {
            Some(sol) => {
                for (pts, _) in sol.footprints() {
                    out.push(pts.iter().map(|p| part.local.transform_point(*p)).collect());
                }
            }
            None => {
                let Some(path) = res.path(part.mesh) else { continue };
                let Ok(mesh) = ogre_mesh::read(&path) else { continue };
                let Some((mn, mx, _)) = mesh.bounds else { continue };
                out.push(
                    (0..8)
                        .map(|c| {
                            part.local.transform_point(Vec3::new(
                                if c & 1 == 0 { mn[0] } else { mx[0] },
                                if c & 2 == 0 { mn[1] } else { mx[1] },
                                if c & 4 == 0 { mn[2] } else { mx[2] },
                            ))
                        })
                        .collect(),
                );
            }
        }
    }
    out
}

/// A building's parts' collision ("xml collision", as F037849 gives each part its PhysX actor):
/// each with the part's frame in the building's, and its collision group (`part_group`, the
/// building built; F037849 puts an unfinished one's 14 groups on).
pub fn building_collision(data: &GameDataContainer, res: &Resources, root: &Path, b: &GameData) -> Vec<(Transform, Arc<kenshi_physics::world::Solids>, u8)> {
    part_meshes_placed(data, b, false)
        .into_iter()
        .filter_map(|part| {
            let x = part.record.files.get("xml collision").filter(|x| !x.is_empty()).and_then(|x| res.find(x))?;
            Some((part.local, solids(root, &x)?, part_group(Some(part.record), Some(b), 0)))
        })
        .collect()
}

/// @fn F045339
/// @fn F036217
/// @fn F036156
///
/// A building's footprint boxes (PreviewBuilding::Footprint), in the building's frame: one for
/// each part whose BUILDING_PART "affects footprint" (F045339), its entity's bounds (its mesh's,
/// F036490 getLocalAabb) times the building's "scale" (F033624, Footprint +0x14), turned by the
/// part's node and about its middle there (F036156: the centre the bounds' middle turned plus
/// the node's place, the half extents half the scaled size, the axes the node's orientation).
/// Each box: centre, half extents, orientation.
pub fn footprint_boxes(data: &GameDataContainer, res: &Resources, b: &GameData) -> Vec<(Vec3, Vec3, Quat)> {
    let scale = kenshi_world::building_scale(b);
    part_meshes_placed(data, b, false)
        .into_iter()
        .filter(|p| p.record.bools.get("affects footprint").copied().unwrap_or(false))
        .filter_map(|p| {
            let mesh = ogre_mesh::read(&res.path(p.mesh)?).ok()?;
            let (mn, mx, _) = mesh.bounds?;
            let (mn, mx) = (Vec3::from(mn) * scale, Vec3::from(mx) * scale);
            let rot = p.local.rotation;
            Some((rot * ((mn + mx) * 0.5) + p.local.translation, (mx - mn) * 0.5, rot))
        })
        .collect()
}

/// A collision file's solids, read once.
fn solids(root: &Path, path: &str) -> Option<Arc<kenshi_physics::world::Solids>> {
    use std::sync::{Mutex, OnceLock};
    type Cache = Mutex<HashMap<String, Option<Arc<kenshi_physics::world::Solids>>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(s) = cache.lock().ok()?.get(path) {
        return s.clone();
    }
    let s = kenshi_io::nxu::read(&root.join(path))
        .ok()
        .map(|shapes| Arc::new(kenshi_physics::world::Solids::new(&shapes)));
    cache.lock().ok()?.insert(path.to_string(), s.clone());
    s
}

/// A foliage object's PagedGeometry page and detail level: drawn while the camera's ground-plane
/// distance to the page's square is under `range` (F052104: per axis max(|camera - centre| -
/// half the page, 0); one detail level from 0 to its far range). F041804: a foliage layer's pages
/// are half a zone (2304 units) on the zone's bounds, a grass's a quarter (1152).
#[derive(Component, Clone, Copy, Debug)]
pub struct FoliageRange {
    pub range: f32,
    /// The page's centre (scene x, z) and half its side.
    pub centre: Vec2,
    pub half: f32,
}

impl FoliageRange {
    /// The page of side `side` on the zone at `zone_min` (scene x, z) holding `at`.
    pub fn page(range: f32, zone_min: Vec2, side: f32, at: Vec2) -> FoliageRange {
        let cell = ((at - zone_min) / side).floor().clamp(Vec2::ZERO, Vec2::splat(ZONE_SIZE / side - 1.0));
        FoliageRange {
            range,
            centre: zone_min + (cell + 0.5) * side,
            half: side * 0.5,
        }
    }

    /// Is the page in range of a camera at scene (x, z)?
    pub fn visible(&self, cam: Vec2) -> bool {
        let d = ((cam - self.centre).abs() - self.half).max(Vec2::ZERO);
        d.length_squared() < self.range * self.range
    }
}

/// The point the foliage measures its range from (scene units): the camera's focus, the node
/// Kenshi hands every PagedGeometry as its camera (F041804: camera manager +0x30 -> +0x58, the
/// node F045490 reads). Without it, the camera.
#[derive(Resource, Clone, Copy, Default)]
pub struct FoliageCentre(pub Option<Vec3>);

/// Shows the foliage whose page is in range of the focus, hides the rest.
pub fn foliage_ranges(
    cams: Query<
        &GlobalTransform,
        (
            With<Camera3d>,
            Without<crate::reflection::ReflectionCamera>,
            Without<crate::reflection::PortraitCamera>,
            Without<crate::interior_mask::MaskCamera>,
        ),
    >,
    centre: Option<Res<FoliageCentre>>,
    mut objects: Query<(&GlobalTransform, &FoliageRange, &mut Visibility)>,
) {
    let Some(cam) = cams.iter().next() else { return };
    let c = centre.and_then(|c| c.0).unwrap_or(cam.translation()).xz();
    if std::env::var("KENSHI_FOLIAGE_DEBUG").is_ok() {
        let shown = objects.iter().filter(|(_, r, _)| r.visible(c)).count();
        eprintln!("foliage cam {c:.0} {shown} of {} shown", objects.iter().count());
    }
    for (_, r, mut v) in &mut objects {
        let want = if r.visible(c) { Visibility::Inherited } else { Visibility::Hidden };
        if *v != want {
            *v = want;
        }
    }
}

/// What the zones' foliage reads (made once, shared with the loader threads).
pub struct FoliageWorld {
    /// The records, towns and biome blend each zone's scatter reads (`kenshi_world::foliage`).
    pub base: kenshi_world::foliage::FoliageData,
    /// Per FOLIAGE_MESH: its mesh file (found) and look.
    pub looks: Vec<(Option<String>, ObjectLook)>,
    /// Per FOLIAGE_MESH: its "leaves mesh" (found) and their look (F041798: the "leaves
    /// texture", "leaves normal" and "leaves alpha threshold" as an object material of type 4,
    /// cut out and double-sided).
    pub leaves: Vec<Option<(String, ObjectLook)>>,
    /// settings.cfg "foliage range", "grass range", "grass density".
    pub foliage_range: f32,
    pub grass_range: f32,
    pub grass_density: f32,
    /// Per GRASS: its sprite (found).
    pub sprites: Vec<Option<String>>,
    /// Per FOLIAGE_MESH: its "collision" file (found) and whether its actors are in group 14 (it is
    /// "walkable", or its objects make a building: F041802) rather than 6 (F041792 keeps the file;
    /// F041802 makes it a static actor of each object).
    pub collision: Vec<Option<(String, bool)>>,
}

impl FoliageWorld {
    pub fn new(
        install: &Path,
        data: &GameDataContainer,
        res: &Resources,
        water_level: f32,
        settings: (f32, f32, f32),
    ) -> Option<FoliageWorld> {
        let base = kenshi_world::foliage::FoliageData::load(install, data, water_level)?;
        let foliage = &base.foliage;
        let sprites: Vec<Option<String>> = foliage.grass.iter().map(|g| res.find(&g.sprite)).collect();
        let looks = foliage
            .meshes
            .iter()
            .map(|m| {
                let r = data.get(&m.record);
                (res.find(&m.mesh), ObjectLook::from_record(r, |f| res.find(f)))
            })
            .collect();
        let leaves = foliage
            .meshes
            .iter()
            .map(|m| {
                let r = data.get(&m.record)?;
                let file = |k: &str| r.files.get(k).filter(|s| !s.is_empty()).and_then(|f| res.find(f));
                let mesh = file("leaves mesh")?;
                let threshold = r
                    .ints
                    .get("leaves alpha threshold")
                    .map(|&v| v as f32)
                    .or_else(|| r.floats.get("leaves alpha threshold").copied())
                    .unwrap_or(128.0)
                    / 255.0;
                Some((
                    mesh,
                    ObjectLook {
                        texture: file("leaves texture"),
                        normal: file("leaves normal"),
                        metal: None,
                        texture2: None,
                        normal2: None,
                        metal2: None,
                        tiling: [1.0, 1.0],
                        gloss_mult: 1.0,
                        threshold,
                        kind: 4,
                        grass: false,
                        foliage: true,
                    },
                ))
            })
            .collect();
        let collision = foliage
            .meshes
            .iter()
            .map(|m| {
                let r = data.get(&m.record)?;
                let file = r.files.get("collision").filter(|f| !f.is_empty()).and_then(|f| res.find(f))?;
// walkable, or the object makes a building (its "building type" found): group 14
                let building = r.refs("building type").first().is_some_and(|(b, _)| data.get(b).is_some());
                Some((file, r.bools.get("walkable").copied().unwrap_or(false) || building))
            })
            .collect();
        Some(FoliageWorld {
            collision,
            base,
            sprites,
            looks,
            leaves,
            foliage_range: settings.0,
            grass_range: settings.1,
            grass_density: settings.2,
        })
    }

}

impl std::ops::Deref for FoliageWorld {
    type Target = kenshi_world::foliage::FoliageData;
    fn deref(&self) -> &kenshi_world::foliage::FoliageData {
        &self.base
    }
}

impl ZoneScene {
    /// @fn F041804
    ///
    /// The zone's foliage meshes (kenshi_world::foliage): each biome of its blend cell, each of the
    /// biome's foliage layers scattered over the zone, the objects added as pieces drawn out to the
    /// layer's range (50, 100, 800 or 4000 by its "visibility range", x 10 x "foliage range").
    /// (assumption) The zone's biomes are its blend cell's slots, in slot order; the overlay tile
    /// is read afresh for each zone (Kenshi's grass spots written by neighbouring zones are not
    /// seen).
    pub fn add_foliage(&mut self, root: &Path, world: &FoliageWorld, zone: (i32, i32)) {
        let x0 = zone.0 as f32 * ZONE_SIZE - WORLD_SIZE / 2.0;
        let z0 = zone.1 as f32 * ZONE_SIZE - WORLD_SIZE / 2.0;
        // the grass and foliage inside buildings' interiors are cut where they are drawn
        // (CLIP_INTERIOR, kenshi_render::interior_mask)
        let patch = &self.patch;
        let mut ground = kenshi_world::foliage::ZoneGround::new(root, &world.base, zone, |x: f32, z: f32| ground_on(patch, Vec3::ZERO, x, z));
        let slots = world.zone_slots(zone);
        let placed = kenshi_world::foliage::zone_objects(&world.base, &mut ground, zone);
        if std::env::var("KENSHI_FOLIAGE_DEBUG").is_ok() {
            let mut by: std::collections::BTreeMap<&str, usize> = Default::default();
            for p in &placed {
                *by.entry(world.foliage.meshes[p.mesh].record.as_str()).or_default() += 1;
            }
            let found = placed.iter().filter(|p| world.looks[p.mesh].0.is_some()).count();
            let first = world.foliage.meshes.first().map(|m| (m.mesh.clone(), world.looks[0].0.clone()));
            eprintln!("zone {zone:?} biomes {slots:?} foliage {} found {found} e.g. {first:?}", placed.len());
            let r: Vec<u32> = kenshi_world::foliage::REJECTS.iter().map(|a| a.load(std::sync::atomic::Ordering::Relaxed)).collect();
            eprintln!("  rejects slope/alt/town/blocked/grasslimit/biome/placed {r:?}");
            let mut byl: std::collections::BTreeMap<(i32, &str), usize> = Default::default();
            for p in &placed {
                *byl.entry((world.foliage.layers[p.layer].visibility_range, world.foliage.meshes[p.mesh].mesh.as_str())).or_default() += 1;
            }
            for ((v, m), n) in &byl {
                eprintln!("  vis {v} {n:5} {m}");
            }
            for &index in &slots {
                if let Some(rec) = world.biomes.get(&index) {
                    let layers = world.foliage.biome_layers.get(rec).map_or(0, |l| l.len());
                    eprintln!("  biome {index:06x} {rec} layers {layers}");
                }
            }
        }
        const RANGES: [f32; 4] = [50.0, 100.0, 800.0, 4000.0];
        // the grass (F041797, F052214..F052216): blades over the zone, a quad each
        let mut rng = kenshi_world::foliage::Mt::new((zone.0 * 64 + zone.1) as u32);
        for &index in &slots {
            let Some(record) = world.biomes.get(&index) else { continue };
            // (testing) KENSHI_NO_GRASS: none
            if std::env::var("KENSHI_NO_GRASS").is_ok() {
                continue;
            }
            let several = slots.len() > 1;
            for u in world.foliage.biome_grass.get(record).into_iter().flatten() {
                let g = &world.foliage.grass[u.grass];
                let Some(sprite) = world.sprites[u.grass].clone() else { continue };
                let range = RANGES[u.visibility_range.clamp(0, 2) as usize] * 10.0 * world.grass_range;
                if std::env::var("KENSHI_FOLIAGE_DEBUG").is_ok() {
                    eprintln!("zone {zone:?} grass {} sprite {sprite} density {}", g.record, g.density);
                }
                // F041804: the grass's pages, a quarter of the zone
                let step = ZONE_SIZE / 4.0;
                for pz in 0..4 {
                    for px in 0..4 {
                        let page = [x0 + px as f32 * step, z0 + pz as f32 * step, x0 + (px + 1) as f32 * step, z0 + (pz + 1) as f32 * step];
                        let mut blades = kenshi_world::foliage::grass_blades(g, u, world.grass_density, page, &mut rng, &mut ground);
                        if several {
                            blades.retain(|b| world.biome_index(b.x, b.z) == index);
                        }
                        if blades.is_empty() {
                            continue;
                        }
                        let centre = Vec3::new((page[0] + page[2]) * 0.5, 0.0, (page[1] + page[3]) * 0.5);
                        let centre = centre.with_y(ground_on(&self.patch, Vec3::ZERO, centre.x, centre.z));
                        let mesh = grass_mesh(g, &blades, &self.patch, centre);
                        let page = FoliageRange {
                            range,
                            centre: Vec2::new(centre.x - self.origin.x, centre.z - self.origin.z),
                            half: step * 0.5,
                        };
                        self.grass.push((mesh, sprite.clone(), page, centre - self.origin));
                    }
                }
            }
        }
        for p in placed {
            // the leaves, on the same transform as the trunk
            if let Some((lmesh, llook)) = world.leaves[p.mesh].clone() {
                let layer = &world.foliage.layers[p.layer];
                let range = RANGES[layer.visibility_range.clamp(0, 3) as usize] * 10.0 * world.foliage_range;
                let transform = Transform::from_translation(Vec3::from(p.position) - self.origin)
                    .with_rotation(Quat::from_rotation_y(p.yaw.to_radians()))
                    .with_scale(Vec3::splat(p.scale));
                if !self.meshes.contains_key(&lmesh) {
                    let m = ogre_mesh::read(&root.join(&lmesh))
                        .map(|m| to_bevy(&m).into_iter().map(|(_, m)| m).collect())
                        .unwrap_or_default();
                    self.meshes.insert(lmesh.clone(), m);
                }
                let zone_min = Vec2::new(x0 - self.origin.x, z0 - self.origin.z);
                let page = FoliageRange::page(range, zone_min, ZONE_SIZE / 2.0, transform.translation.xz());
                self.pieces.push(Piece {
                    mesh: lmesh,
                    look: llook,
                    transform,
                    foliage_range: Some(page),
                    building: None,
                    floor: None,
                    local_y: 0.0,
                    local: Transform::IDENTITY,
                    interior: false,
                    swivel: None,
                    door: None,
                    content: false,
                    range: 1.0,
                    furniture: false,
                });
            }
            // @fn F041802
            //
            // an object of a FOLIAGE_MESH with a "collision" file: a static actor of it where the
            // object stands (its place, turn and scale), in collision group 14 when "walkable",
            // else 6 (ragdolls collide with 14 outdoors, never with 6: F045103); 14 too, linked to
            // it, for one of a "building type", whose building F041802 makes first (the
            // simulation's: `kenshi_game::sim::add_zone`)
            if let Some(Some((file, walkable))) = world.collision.get(p.mesh)
                && let Some(s) = solids(root, file)
            {
                let transform = Transform::from_translation(Vec3::from(p.position) - self.origin)
                    .with_rotation(Quat::from_rotation_y(p.yaw.to_radians()))
                    .with_scale(Vec3::splat(p.scale));
                self.foliage_collision.push((transform, s, if *walkable { FEATURE_GROUP } else { FOLIAGE_GROUP }));
            }
            let (Some(mesh), mut look) = world.looks[p.mesh].clone() else { continue };
            look.foliage = true;
            let layer = &world.foliage.layers[p.layer];
            let range = RANGES[layer.visibility_range.clamp(0, 3) as usize] * 10.0 * world.foliage_range;
            let transform = Transform::from_translation(Vec3::from(p.position) - self.origin)
                .with_rotation(Quat::from_rotation_y(p.yaw.to_radians()))
                .with_scale(Vec3::splat(p.scale));
            if !self.meshes.contains_key(&mesh) {
                let m = ogre_mesh::read(&root.join(&mesh))
                    .map(|m| to_bevy(&m).into_iter().map(|(_, m)| m).collect())
                    .unwrap_or_default();
                self.meshes.insert(mesh.clone(), m);
            }
            // F041804: the layer's pages, half the zone
            let zone_min = Vec2::new(x0 - self.origin.x, z0 - self.origin.z);
            let page = FoliageRange::page(range, zone_min, ZONE_SIZE / 2.0, transform.translation.xz());
            self.pieces.push(Piece {
                mesh,
                look,
                transform,
                foliage_range: Some(page),
                building: None,
                floor: None,
                local_y: 0.0,
                local: Transform::IDENTITY,
                interior: false,
                swivel: None,
                door: None,
                content: false,
                range: 1.0,
                furniture: false,
            });
        }
    }

    /// Is (x, z) (scene coordinates) at least `margin` outside every placed part's disc?
    pub fn is_clear(&self, x: f32, z: f32, margin: f32) -> bool {
        self.occupied
            .iter()
            .all(|(o, r)| (o.x - x).hypot(o.z - z) > r + margin)
    }

    /// Terrain height at scene (x, z), relative to the origin; bilinear on the loaded patch.
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        ground_on(&self.patch, self.origin, x, z)
    }

    /// Spawn the terrain with Kenshi's terrain material (each piece the biomes of its blend
    /// cell) and the buildings with Kenshi's object material.
    pub fn spawn_kenshi(
        &mut self,
        commands: &mut Commands,
        assets: &AssetServer,
        meshes: &mut Assets<Mesh>,
        object_materials: &mut Assets<KenshiObjectMaterial>,
        terrain_materials: &mut Assets<KenshiTerrainMaterial>,
        look: &mut TerrainLook,
    ) {
        let origin = self.origin;
        let tag = ZoneTag(self.zone);
        for (tile, cell, ground) in std::mem::take(&mut self.terrain) {
            let m = look.material(assets, tile, cell, origin);
            commands.spawn((
                tag,
                Mesh3d(meshes.add(ground)),
                MeshMaterial3d(terrain_materials.add(m)),
                crate::reflection::reflected(),
            ));
        }
        // the object shader's normal maps want tangents
        for ms in self.meshes.values_mut() {
            for m in ms.iter_mut() {
                if m.attribute(Mesh::ATTRIBUTE_TANGENT).is_none() {
                    let _ = m.generate_tangents();
                }
            }
        }
        let mut mats: HashMap<String, Handle<KenshiObjectMaterial>> = HashMap::new();
        for (mesh, sprite, range, centre) in std::mem::take(&mut self.grass) {
            // the sprite stands in as the normal map too: the cutout (here and in the prepass)
            // reads its alpha
            let gl = ObjectLook {
                texture: Some(sprite.clone()),
                normal: Some(sprite),
                metal: None,
                texture2: None,
                normal2: None,
                metal2: None,
                tiling: [1.0, 1.0],
                gloss_mult: 0.0,
                // Grass_FP's threshold (foliage.material)
                threshold: 0.6,
                kind: 4,
                grass: true,
                foliage: true,
            };
            let m = mats
                .entry(format!("{gl:?}"))
                .or_insert_with(|| object_materials.add(look.object(assets, &gl, origin, false, [1.0; 3])))
                .clone();
            commands.spawn((
                tag,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(m),
                Transform::from_translation(centre),
                range,
                bevy::light::NotShadowCaster,
            ));
        }
        self.spawn_features(commands, meshes, terrain_materials, look, assets);
        self.spawn_parts(commands, meshes, |o, colours, at| {
            let ground = look.ground_colour(at.x + origin.x, at.z + origin.z);
            mats.entry(format!("{o:?}{colours}{ground:?}"))
                .or_insert_with(|| {
                    object_materials.add(look.object(assets, o, origin, colours, ground))
                })
                .clone()
        });
    }

    /// Spawn the buildings with Bevy's standard material (consumes their meshes).
    pub fn spawn_buildings(
        &mut self,
        commands: &mut Commands,
        assets: &AssetServer,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) {
        let mut mats: HashMap<(Option<String>, Option<String>), Handle<StandardMaterial>> =
            HashMap::new();
        self.spawn_parts(commands, meshes, |o, _, _| {
            let (texture, normal) = (o.texture.clone(), o.normal.clone());
            mats.entry((texture.clone(), normal.clone()))
                .or_insert_with(|| {
                    materials.add(StandardMaterial {
                        base_color: if texture.is_some() {
                            Color::WHITE
                        } else {
                            Color::srgb(0.6, 0.57, 0.52)
                        },
                        base_color_texture: texture.map(|p| assets.load(p)),
                        normal_map_texture: normal.map(|p| assets.load(p)),
                        perceptual_roughness: 0.85,
                        ..default()
                    })
                })
                .clone()
        });
    }

    /// Material type 2 (F046403: "Feature_Terrain_DX11", mapfeature.material): the piece is
    /// drawn with the terrain's own material where it stands (terrainfp4.hlsl mapfeature_fs,
    /// Feature_VP: the overlay coordinates from the world position), so rocks take the ground's
    /// textures; their MATERIAL_SPEC texture fields are not read. Here: the terrain material of
    /// the colour tile and blend cell at the piece's centre, the mesh flagged for it (UV_1.y: 1 +
    /// the colour tile, see kenshi_terrain.wgsl), no geomorph.
    fn spawn_features(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        terrain_materials: &mut Assets<KenshiTerrainMaterial>,
        look: &mut TerrainLook,
        assets: &AssetServer,
    ) {
        let origin = self.origin;
        let (features, rest): (Vec<Piece>, Vec<Piece>) =
            std::mem::take(&mut self.pieces).into_iter().partition(|p| p.look.kind == 2);
        self.pieces = rest;
        let samples = 16384.0;
        let tile_px = kenshi_world::COLOUR_TILE_PX as f32;
        let ws = kenshi_world::WORLD_SIZE;
        let mut mats = HashMap::new();
        let mut copies: HashMap<(String, u32), Vec<Handle<Mesh>>> = HashMap::new();
        for piece in features {
            let w = piece.transform.translation + origin;
            let px = |v: f32| ((v + ws / 2.0) / ws * samples).clamp(0.0, samples - 1.0);
            let tile = (((px(w.x) / tile_px) as u32).min(7), ((px(w.z) / tile_px) as u32).min(7));
            let cell = ((px(w.x) / 512.0) as u32, (px(w.z) / 512.0) as u32);
            let mat = mats
                .entry((tile, cell))
                .or_insert_with(|| terrain_materials.add(look.material(assets, tile, cell, origin)))
                .clone();
            let code = tile.0 + 8 * tile.1;
            let hs = copies.entry((piece.mesh.clone(), code)).or_insert_with(|| {
                self.meshes
                    .get(&piece.mesh)
                    .into_iter()
                    .flatten()
                    .map(|m| {
                        let mut m = m.clone();
                        let n = m.count_vertices();
                        if m.attribute(Mesh::ATTRIBUTE_UV_0).is_none() {
                            m.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; n]);
                        }
                        m.insert_attribute(Mesh::ATTRIBUTE_UV_1, vec![[0.0f32, 1.0 + code as f32]; n]);
                        m.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32; 4]; n]);
                        m.remove_attribute(Mesh::ATTRIBUTE_TANGENT);
                        meshes.add(m)
                    })
                    .collect()
            });
            for h in hs.iter() {
                let mut e = commands.spawn((ZoneTag(self.zone), Mesh3d(h.clone()), MeshMaterial3d(mat.clone()), piece.transform));
                if let Some(page) = piece.foliage_range {
                    e.insert(page);
                }
            }
        }
    }

    /// Spawn the building parts, each with the material `material` gives its look.
    fn spawn_parts<M: Material>(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        mut material: impl FnMut(&ObjectLook, bool, Vec3) -> Handle<M>,
    ) {
        for v in std::mem::take(&mut self.buildings) {
            commands.spawn((v, ZoneTag(self.zone)));
        }
        let mut handles: HashMap<String, Vec<UploadedMesh>> = HashMap::new();
        for (path, ms) in std::mem::take(&mut self.meshes) {
            let hs = ms
                .into_iter()
                .map(|m| {
                    let b = m
                        .compute_aabb()
                        .map(|a| (Vec3::from(a.min()), Vec3::from(a.max())));
                    let colours = m.attribute(Mesh::ATTRIBUTE_COLOR).is_some();
                    (meshes.add(m), b, colours)
                })
                .collect();
            handles.insert(path, hs);
        }
        for piece in std::mem::take(&mut self.pieces) {
            // the entity's local Aabb: its submeshes' together
            let whole = handles.get(&piece.mesh).into_iter().flatten().filter_map(|x| x.1).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            let local_radius = whole.map_or(0.0, |(lo, hi)| ((hi - lo) * 0.5).length());
            let radius = local_radius * piece.transform.scale.abs().max_element();
            for (h, b, colours) in handles.get(&piece.mesh).into_iter().flatten() {
                let mat = material(&piece.look, *colours, piece.transform.translation);
                let mut e = commands.spawn((
                    ZoneTag(self.zone),
                    Mesh3d(h.clone()),
                    MeshMaterial3d(mat.clone()),
                    piece.transform,
                ));
                if let Some(page) = piece.foliage_range {
                    e.insert(page);
                    continue;
                }
                if let Some((lo, hi)) = *b {
                    // the box's corners placed, then bounded again
                    let (mut wlo, mut whi) = (Vec3::MAX, Vec3::MIN);
                    for k in 0..8 {
                        let c = Vec3::new(
                            if k & 1 == 0 { lo.x } else { hi.x },
                            if k & 2 == 0 { lo.y } else { hi.y },
                            if k & 4 == 0 { lo.z } else { hi.z },
                        );
                        let w = piece.transform.transform_point(c);
                        wlo = wlo.min(w);
                        whi = whi.max(w);
                    }
                    e.insert(BuildingPiece { lo: wlo, hi: whi, range: piece.range, local_radius, radius });
                }
                if let (Some(building), Some(floor)) = (piece.building, piece.floor) {
                    e.insert(BuildingFloor { zone: self.zone, building, floor, interior: piece.interior });
                }
                if let Some(s) = &piece.swivel {
                    e.insert(s.clone());
                }
                if let (Some(building), Some(index)) = (piece.building, piece.door) {
                    e.insert(DoorPiece { zone: self.zone, building, index, rest: piece.transform });
                }
                if piece.content && piece.building.is_some() {
                    e.insert(InteriorContent);
                }
                if piece.furniture && piece.building.is_some() {
                    e.insert(InteriorFurniture);
                }
            }
        }
    }

    /// Spawn the terrain and buildings (consumes the meshes).
    pub fn spawn(
        &mut self,
        commands: &mut Commands,
        assets: &AssetServer,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) {
        for ((tx, ty), _, ground) in std::mem::take(&mut self.terrain) {
            commands.spawn((
                Mesh3d(meshes.add(ground)),
                MeshMaterial3d(materials.add(StandardMaterial {
                    base_color_texture: Some(assets.load(colour_tile(tx, ty))),
                    perceptual_roughness: 0.95,
                    ..default()
                })),
            ));
        }
        self.spawn_buildings(commands, assets, meshes, materials);
    }
}

/// Terrain height of a patch at scene (x, z) for a scene `origin`, relative to the origin.
pub fn ground_on(p: &Patch, origin: Vec3, x: f32, z: f32) -> f32 {
    let fx = ((x + origin.x - p.x0) / p.spacing).clamp(0.0, (p.w - 2) as f32);
    let fz = ((z + origin.z - p.z0) / p.spacing).clamp(0.0, (p.h - 2) as f32);
    let (i, j) = (fx as u32, fz as u32);
    let (tx, tz) = (fx.fract(), fz.fract());
    let top = p.at(i, j) * (1.0 - tx) + p.at(i + 1, j) * tx;
    let bottom = p.at(i, j + 1) * (1.0 - tx) + p.at(i + 1, j + 1) * tx;
    top * (1.0 - tz) + bottom * tz - origin.y
}

/// A grass's quads (F052216, GRASSTECH_QUAD): per blade a quad of its size (between the grass's
/// minimum and maximum) turned by its yaw, its foot on the ground at both ends; drawn from both
/// sides (two faces). Positions relative to `origin`.
pub fn grass_mesh(g: &kenshi_world::foliage::Grass, blades: &[kenshi_world::foliage::Blade], patch: &Patch, origin: Vec3) -> Mesh {
    let (mut pos, mut nrm, mut uv, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for b in blades {
        let half = (g.min_size.0 + (g.max_size.0 - g.min_size.0) * b.size) * 0.5;
        let height = g.min_size.1 + (g.max_size.1 - g.min_size.1) * b.size;
        let (dx, dz) = (b.yaw.cos() * half, b.yaw.sin() * half);
        let (x1, z1, x2, z2) = (b.x - dx, b.z - dz, b.x + dx, b.z + dz);
        let h1 = ground_on(patch, Vec3::ZERO, x1, z1);
        let h2 = ground_on(patch, Vec3::ZERO, x2, z2);
        let k = pos.len() as u32;
        for (p, t) in [
            (Vec3::new(x1, h1 + height, z1), [0.0, 0.0]),
            (Vec3::new(x2, h2 + height, z2), [1.0, 0.0]),
            (Vec3::new(x1, h1, z1), [0.0, 1.0]),
            (Vec3::new(x2, h2, z2), [1.0, 1.0]),
        ] {
            pos.push((p - origin).to_array());
            nrm.push([0.0, 1.0, 0.0]);
            uv.push(t);
        }
        idx.extend([k, k + 2, k + 1, k + 1, k + 2, k + 3]);
        idx.extend([k, k + 1, k + 2, k + 1, k + 3, k + 2]);
    }
    let mut m = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::default());
    m.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
    m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, nrm);
    m.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    m.insert_indices(bevy::mesh::Indices::U32(idx));
    m
}
