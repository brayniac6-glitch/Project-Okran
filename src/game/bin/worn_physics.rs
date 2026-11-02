//! Worn physics attachments (kenshi_physics::attachment): an equipped item's "physics
//! attachment" (CHARACTER_PHYSICS_ATTACHMENT: the belt lantern's "lantern hip" on Bip01 Pelvis,
//! the Garru backpack's "Packbeast lantern" pole on Bip01) swinging from its wearer's bone, its
//! meshes drawn with the attachment's "material" and its lights lit with its "light data".
//!
//! Kenshi makes one for each worn item that has one as it dresses the character (F037446 calls
//! F037441): the `.phs` of the wearer's sex ("file male" / "file female"), the "bone name" its
//! root hangs from (F044974 each frame), the "material" on its meshes (F045252), the "light
//! data" LIGHT record lighting each of its lights (F044975, F045912).
//! (assumption) Kenshi leaves the physics off (F045315) while the appearance's +0xf8 is clear,
//! which F037438 / F037427 / F037454 clear and its constructor (F037417) sets: here a body that
//! is drawn always has it on.
//! The bodies collide with the ground and the buildings as the ragdolls do (collision group 3,
//! F045342; the kinematic root's group 7 meets nothing it could move).
use super::ranged_view::{AttachBone, RangedMeshes};
use super::Game;
use bevy::prelude::*;
use kenshi_physics::attachment::Attachment;
use kenshi_render::object_material::KenshiObjectMaterial;
use kenshi_render::terrain_material::TerrainLook;
use std::collections::HashMap;
use std::sync::Arc;

/// One worn attachment: what made it, its physics, the bone it hangs from (its bind turn) and
/// its drawn meshes and lights.
struct Worn {
    att: Attachment,
    bone: String,
    bind_turn: Quat,
    placed: bool,
    meshes: Vec<(usize, Entity)>,
    lights: Vec<(usize, Entity)>,
}

/// The worn attachments of each body (person id): the key of what they were made from (the
/// body, its items' attachments) and the attachments.
#[derive(Resource, Default)]
pub struct WornPhysics {
    by: HashMap<usize, (String, Vec<Worn>)>,
    files: HashMap<String, Option<Arc<kenshi_io::phs::Phs>>>,
}

/// The CHARACTER_PHYSICS_ATTACHMENT records of the items person `id` has on.
fn attachments_of(game: &Game, id: usize) -> Vec<String> {
    let Some(p) = game.sim.folk.get(id) else { return vec![] };
    p.inventory
        .equipped()
        .filter_map(|i| game.sim.data.get(&i.record))
        .filter_map(|r| r.refs("physics attachment").first().map(|(sid, _)| sid.clone()))
        .filter(|sid| game.sim.data.get(sid).is_some())
        .collect()
}

/// @fn F037441
///
/// Make, drive and draw the worn physics attachments.
#[allow(clippy::too_many_arguments)]
pub fn worn_physics(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    mut wp: ResMut<WornPhysics>,
    mut rm: ResMut<RangedMeshes>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut look: ResMut<TerrainLook>,
    mut objects: ResMut<Assets<KenshiObjectMaterial>>,
    bones: Query<(&AttachBone, &GlobalTransform)>,
    mut places: Query<&mut Transform>,
) {
    let wp = &mut *wp;
    let dt = if game.paused { 0.0 } else { time.delta_secs() * game.speed };
    let mut bone_of: HashMap<(usize, &str), &GlobalTransform> = HashMap::new();
    for (b, g) in &bones {
        bone_of.insert((b.0, b.1.as_str()), g);
    }
    let debug = std::env::var("KENSHI_WORN_DEBUG").is_ok();
    for id in 0..game.bodies.len().min(game.sim.folk.len()) {
        let list = attachments_of(&game, id);
        let key = if list.is_empty() { String::new() } else { format!("{:?}|{}", game.bodies[id], list.join(",")) };
        if wp.by.get(&id).is_none_or(|(k, _)| *k != key) {
            if let Some((_, old)) = wp.by.remove(&id) {
                for w in old {
                    for (_, e) in w.meshes.iter().chain(w.lights.iter()) {
                        commands.entity(*e).try_despawn();
                    }
                }
            }
            if list.is_empty() {
                continue;
            }
            let female = game.sim.is_female(id);
            let rig = &game.outfits[game.body_outfit[id]].rig;
            let binds = rig.model_space(&rig.bind);
            let mut made = Vec::new();
            for sid in &list {
                let Some(r) = game.sim.data.get(sid) else { continue };
                let file = r.files.get(if female { "file female" } else { "file male" }).filter(|p| !p.is_empty()).or_else(|| r.files.get("file male")).cloned().unwrap_or_default();
                let phs = wp
                    .files
                    .entry(file.clone())
                    .or_insert_with(|| game.res.path(&file).and_then(|p| kenshi_io::phs::read(&p).map_err(|e| eprintln!("physics attachment {file}: {e}")).ok()).map(Arc::new))
                    .clone();
                let Some(phs) = phs else { continue };
                let bone = r.strings.get("bone name").cloned().unwrap_or_default();
                let Some(j) = rig.names.iter().position(|n| *n == bone) else {
                    eprintln!("physics attachment {}: no bone {bone:?}", r.name);
                    continue;
                };
                let (_, bind_turn, bind_at) = binds[j].to_scale_rotation_translation();
                let att = Attachment::new(&phs, bind_at);
                let mut ms = Vec::new();
                for (k, (_, _, _, mesh, scale)) in att.meshes.iter().enumerate() {
                    let Some(parts) = rm.get(&game, mesh, Some(sid), &assets, &mut meshes, &mut look, &mut objects) else { continue };
                    let root = commands.spawn((Transform::from_scale(*scale), Visibility::Visible)).id();
                    for e in super::ranged_view::spawn_parts(&mut commands, &parts) {
                        commands.entity(root).add_child(e);
                    }
                    ms.push((k, root));
                }
                let light = r.refs("light data").first().map(|(l, _)| l.clone());
                let mut ls = Vec::new();
                for k in 0..att.lights.len() {
                    if let Some(e) = light.as_deref().and_then(|l| kenshi_render::local_lights::spawn_light(&mut commands, &game.sim.data, l, Vec3::ZERO, Quat::IDENTITY)) {
                        ls.push((k, e));
                    }
                }
                if debug {
                    eprintln!("worn physics {id}: {} ({file}) on {bone}: {} bodies, root {:?}, {} meshes, {} lights", r.name, att.template.bodies.len(), att.root, ms.len(), ls.len());
                }
                made.push(Worn { att, bone, bind_turn, placed: false, meshes: ms, lights: ls });
            }
            wp.by.insert(id, (key, made));
        }
        let Some((_, worn)) = wp.by.get_mut(&id) else { continue };
        let inside = game.sim.folk[id].inside.is_some();
        let g = &*game;
        let world = kenshi_physics::world::Scene { ground: move |x: f32, z: f32| if inside { f32::MIN } else { g.ground(x, z) }, statics: &g.statics, ignored: kenshi_physics::world::ragdoll_ignores(inside) };
        for w in worn.iter_mut() {
            let Some(bone) = bone_of.get(&(id, w.bone.as_str())) else { continue };
            let (_, turn, at) = bone.to_scale_rotation_translation();
            if !w.placed {
                w.att.place(at, turn, w.bind_turn);
                w.placed = true;
            }
            if dt > 0.0 {
                w.att.step(dt, at, turn, w.bind_turn, &world);
            }
            let poses = w.att.mesh_poses();
            for (k, e) in &w.meshes {
                if let Some(&(_, x, q)) = poses.iter().find(|p| p.0 == *k)
                    && let Ok(mut t) = places.get_mut(*e)
                {
                    t.translation = x;
                    t.rotation = q;
                }
            }
            let lit = w.att.light_poses();
            for (k, e) in &w.lights {
                if let Some(&(_, x, q)) = lit.iter().find(|p| p.0 == *k)
                    && let Ok(mut t) = places.get_mut(*e)
                {
                    t.translation = x;
                    t.rotation = q;
                }
            }
            if debug && game.sim.tick.is_multiple_of(60) {
                let root = w.att.root.and_then(|r| w.att.actor_pose(r)).map(|p| p.0);
                eprintln!("worn physics {id} on {}: bone at {at:.1}, root {root:.1?}, meshes {:?}", w.bone, poses.iter().map(|p| p.1).collect::<Vec<_>>());
            }
        }
    }
    // people gone
    let n = game.bodies.len().min(game.sim.folk.len());
    let gone: Vec<usize> = wp.by.keys().copied().filter(|&id| id >= n).collect();
    for id in gone {
        if let Some((_, old)) = wp.by.remove(&id) {
            for w in old {
                for (_, e) in w.meshes.iter().chain(w.lights.iter()) {
                    commands.entity(*e).try_despawn();
                }
            }
        }
    }
}
