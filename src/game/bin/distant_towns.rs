//! Distant towns (Kenshi's DistantTown): a town whose zones are not loaded is drawn from far
//! away as one simplified model.
//!
//! - F051585 (the zone manager, when the camera's zone changes): over the zones within
//!   "distant town range" (the option, zones; default 6) of the camera's zone, clamped to the
//!   map's 0 ..= 63, each town kept in such a zone that is not loaded (Zone +0xb0 / +0xb1,
//!   F051556) is shown (Town::setDistantVisible F048873 with 1) and remembered; a remembered
//!   town not met in range this time is hidden (F048873 with 0) and forgotten. A town met in a
//!   loaded zone keeps what it had.
//! - F051609 (a zone done loading): its towns' Town::onLoaded (F048879) hides their distant
//!   model (F048873 with 0).
//! - F048873: a town makes its DistantTown only when its TOWN record's "distant mesh" is set.
//! - F022748 DistantTown::setVisible: the first time shown, it loads "distant_<n>.mesh" (n its
//!   handle's container index, F022741) from ./data/meshes/distant/ with the DistantTown
//!   material (distant_town.material: distant_diffuse.dds, distant_town.hlsl), at the town's
//!   position, unturned; no such mesh, F022746 builds one only with "generate distant towns"
//!   on (F022745). distant_town.hlsl's look: kenshi_object.wgsl's world.z mode.
//!
//! The zone grid cells a town is kept in (TownManager's per-zone lists, +0xb8, which F051585
//! walks): registerInZones (F048830) puts it in each zone of its zone set (+0x1b0), else in the
//! zone at its position. The set comes from its level state (F031571, "zones_count",
//! "zone_x_<i>" / "zone_y_<i>"): each listed zone that exists (F051543) within 2 cells of the
//! town's own zone, at most 6; one farther clears the set and the town is not registered by the
//! load. (assumption) TownList::add (F048868) registers it first, its set still empty: the zone
//! at its position is always one (every base-game town lists its own zone, so this changes
//! none of the 304 towns). (harness) Kenshi loads the mesh on a background thread; here it is
//! read at once (they are small).
//! (not ported) "generate distant towns" (option, default off; F022746 / F022745 merge the
//! loaded buildings' "distant mesh" files into one mesh and save it to the install's
//! ./data/meshes/distant/, rebuilt when the town's count of such buildings changes, F022738 /
//! F022743): a town with no shipped mesh shows nothing, as with the option off.

use super::Game;
use bevy::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// One town's distant model: not tried yet, none (no mesh), or its entity.
enum Model {
    Missing,
    Shown(Entity),
}

/// A distant town's model (its root).
#[derive(Component)]
pub struct DistantModel;

#[derive(Resource, Default)]
pub struct DistantTowns {
    /// The camera's zone at the last pass (F051585's +0x1681c8).
    zone: Option<(i32, i32)>,
    /// The towns shown by the last passes (F051585's set, +0x1681a0).
    shown: BTreeSet<usize>,
    /// Per town: its DistantTown, once made.
    models: BTreeMap<usize, Model>,
    /// The zones loaded at the last frame (to find the ones just done loading).
    loaded: HashSet<(i32, i32)>,
}

/// @fn F031571
/// @fn F048830
///
/// The zone grid cells a town is kept in: the zone at its position (F048868), then its level
/// state's zones as F031571 loads them (within 2 cells of that zone, at most 6, none if one is
/// farther).
fn cells(t: &kenshi_world::town::Town) -> Vec<(i32, i32)> {
    let own = kenshi_world::zone_of(t.position[0], t.position[2]);
    let mut set: Vec<(i32, i32)> = Vec::new();
    for &z in &t.zones {
        // F051543: no zone outside the 64 x 64 grid
        if !(0..64).contains(&z.0) || !(0..64).contains(&z.1) {
            continue;
        }
        if (z.0 - own.0).abs() > 2 || (z.1 - own.1).abs() > 2 {
            set.clear();
            break;
        }
        if !set.contains(&z) {
            set.push(z);
        }
        if set.len() > 5 {
            break;
        }
    }
    if !set.contains(&own) {
        set.insert(0, own);
    }
    set
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    mut dt: ResMut<DistantTowns>,
    game: Res<Game>,
    settings: Option<Res<super::options_ui::Settings>>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    (mut materials, mut look): (ResMut<Assets<kenshi_render::object_material::KenshiObjectMaterial>>, ResMut<kenshi_render::terrain_material::TerrainLook>),
    cams: Query<&GlobalTransform, super::MainCam>,
    mut vis: Query<&mut Visibility>,
    mut placed: Query<&mut Transform, With<DistantModel>>,
) {
    let Ok(cam) = cams.single() else { return };
    let origin = game.zone.origin;
    let towns = &game.sim.towns;
    // the zones loaded: the streamed ones and the first while it is kept; F051556 counts a
    // zone loaded or loading (+0xb0 / +0xb1: ZoneManager::update F051615 asks a zone with
    // +0xb0 0 and +0xb1 1, F051572 / F051575 clear +0xb1, F051606 sets +0xb0): the zones asked
    let mut loaded: HashSet<(i32, i32)> = game.zones.keys().copied().collect();
    if game.asked.contains(&game.home) {
        loaded.insert(game.home);
    }
    let loading: HashSet<(i32, i32)> = game.asked.iter().copied().collect();
    let mut set = |dt: &mut DistantTowns, k: usize, on: bool| {
        let t = &towns[k];
        let model = match dt.models.get(&k) {
            Some(m) => m,
            None if !on => return,
            None => {
                // F022748: the shipped "distant_<n>.mesh"
                let path = t.hand.map(|n| game.root.join(format!("data/meshes/distant/distant_{n}.mesh")));
                let mesh = path.filter(|p| p.exists()).and_then(|p| kenshi_io::ogre_mesh::read(&p).ok());
                let m = match mesh {
                    Some(mesh) => {
                        let o = kenshi_render::object_material::ObjectLook {
                            texture: Some("data/buildings/distant/distant_diffuse.dds".into()),
                            normal: None,
                            metal: None,
                            texture2: None,
                            normal2: None,
                            metal2: None,
                            tiling: [1.0, 1.0],
                            gloss_mult: 1.0,
                            threshold: 0.5,
                            kind: 0,
                            grass: false,
                            foliage: false,
                        };
                        let mut mat = look.object(&assets, &o, origin, true, [0.0; 3]);
                        mat.params.modes = Vec4::ZERO;
                        mat.params.world.z = 1.0;
                        let material = materials.add(mat);
                        let at = Vec3::from(t.position) - origin;
                        let root = commands.spawn((Transform::from_translation(at), Visibility::Hidden, DistantModel)).id();
                        for (_, m) in kenshi_render::to_bevy(&mesh) {
                            let child = commands.spawn((Mesh3d(meshes.add(m)), MeshMaterial3d(material.clone()), Transform::IDENTITY)).id();
                            commands.entity(root).add_child(child);
                        }
                        if std::env::var("KENSHI_DISTANT_DEBUG").is_ok() {
                            eprintln!("distant town {} ({}) distant_{}.mesh at {at:.0}", t.name, k, t.hand.unwrap_or(-1));
                        }
                        Model::Shown(root)
                    }
                    None => Model::Missing,
                };
                dt.models.insert(k, m);
                &dt.models[&k]
            }
        };
        if std::env::var("KENSHI_DISTANT_DEBUG").is_ok() && matches!(model, Model::Shown(_)) {
            eprintln!("distant town {} ({k}) {}", t.name, if on { "shown" } else { "hidden" });
        }
        if let Model::Shown(e) = model
            && let Ok(mut v) = vis.get_mut(*e)
        {
            *v = if on { Visibility::Visible } else { Visibility::Hidden };
        }
    };
    // (testing) KENSHI_DISTANT_HERE=<town index>: that town's model shown 3000 units on -z
    // from the camera's focus, to look at
    if let Some(k) = std::env::var("KENSHI_DISTANT_HERE").ok().and_then(|v| v.parse::<usize>().ok()).filter(|&k| k < towns.len()) {
        set(&mut dt, k, true);
        if let Some(Model::Shown(e)) = dt.models.get(&k)
            && let Ok(mut tr) = placed.get_mut(*e)
        {
            tr.translation = game.focus + Vec3::new(0.0, -300.0, -3000.0);
        }
    }
    // F051609 / F048879: the towns of a zone just loaded hide theirs
    let fresh: Vec<(i32, i32)> = loaded.iter().filter(|z| !dt.loaded.contains(z)).copied().collect();
    if !fresh.is_empty() {
        for k in 0..towns.len() {
            if dt.models.contains_key(&k) && cells(&towns[k]).iter().any(|c| fresh.contains(c)) {
                set(&mut dt, k, false);
            }
        }
    }
    dt.loaded = loaded.clone();
    // F051585: on a change of the camera's zone
    let eye = cam.translation() + origin;
    let here = kenshi_world::zone_of(eye.x, eye.z);
    if dt.zone == Some(here) {
        return;
    }
    dt.zone = Some(here);
    let range = settings.as_ref().map_or(6.0, |s| s.f32("distant town range"));
    let span = |c: i32| ((c as f32 - range).max(0.0) as i32, (c as f32 + range).min(63.0) as i32);
    let (x0, x1) = span(here.0);
    let (y0, y1) = span(here.1);
    let mut left = dt.shown.clone();
    let data = &game.sim.data;
    for (k, t) in towns.iter().enumerate() {
        // F048873: only a town whose record has "distant mesh"
        if !data.get(&t.record).is_some_and(|r| r.bools.get("distant mesh").copied().unwrap_or(false)) {
            continue;
        }
        let mut met = false;
        for c in cells(t).into_iter().filter(|c| (x0..=x1).contains(&c.0) && (y0..=y1).contains(&c.1)) {
            met = true;
            if !loading.contains(&c) {
                set(&mut dt, k, true);
                dt.shown.insert(k);
            }
        }
        if met {
            left.remove(&k);
        }
    }
    for k in left {
        set(&mut dt, k, false);
        dt.shown.remove(&k);
    }
}
