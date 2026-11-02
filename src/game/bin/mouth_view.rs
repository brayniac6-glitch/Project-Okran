//! The item an animal holds in its mouth (kenshi_game::mouth), drawn there.
//!
//! The mouth is an attachment point of the animal's appearance (Character +0x448, its +0xe8 map
//! keyed "mouth", F039123): the actor named "mouth" of its race's "attachment points" file (the
//! Bonedogs' attachments-bonedog.phs: on "Bip01 Ponytail1"). What F039257 puts in it hangs from
//! that bone where the actor's first offset sits, as the hip and back weapons hang from theirs
//! (`ranged_view::AttachPoints`); a severed limb is drawn as SeveredLimbItem draws it (F022548:
//! its own material, its node scaled by its look's scale), any other item by its ground mesh
//! (F043900).
use super::Game;
use super::ground_items::{GroundItems, ground_mesh};
use super::ranged_view::{AttachBone, AttachPoints};
use bevy::prelude::*;
use kenshi_render::character_material::KenshiCharacterMaterial;
use kenshi_render::object_material::KenshiObjectMaterial;
use kenshi_render::terrain_material::TerrainLook;
use std::collections::HashMap;

/// Each race's mouth point (bone, where on it), read once; and what each animal's mouth shows
/// (the entity, the item's record).
#[derive(Resource, Default)]
pub struct Mouths {
    points: HashMap<String, Option<(String, Transform)>>,
    shown: HashMap<usize, (Entity, String)>,
}

/// The bone the mouth hangs from for race `race`, if it has one.
fn point(m: &mut Mouths, game: &Game, race: &str) -> Option<(String, Transform)> {
    m.points
        .entry(race.to_string())
        .or_insert_with(|| {
            let file = game.sim.data.get(race)?.files.get("attachment points").filter(|p| !p.is_empty()).and_then(|p| game.res.find(p))?;
            let phs = kenshi_io::phs::read(&game.root.join(file)).ok()?;
            AttachPoints::of(&phs).remove("mouth")
        })
        .clone()
}

/// @fn F039123
/// @fn F039257
///
/// Draw what each animal holds in its mouth on its mouth's bone; take it away once the mouth is
/// empty (eaten, F039258; dropped, F039122).
#[allow(clippy::too_many_arguments)]
pub fn mouths(
    mut commands: Commands,
    game: Res<Game>,
    mut m: ResMut<Mouths>,
    mut items: ResMut<GroundItems>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut look: ResMut<TerrainLook>,
    mut objects: ResMut<Assets<KenshiObjectMaterial>>,
    mut characters: ResMut<Assets<KenshiCharacterMaterial>>,
    mut images: ResMut<Assets<Image>>,
    bones: Query<(Entity, &AttachBone)>,
) {
    let game = &*game;
    // gone: the mouth emptied, or the body made anew (its children went with it)
    let held: Vec<(usize, String)> = m.shown.iter().map(|(id, (_, r))| (*id, r.clone())).collect();
    for (id, record) in held {
        let keep = game.sim.folk.get(id).and_then(|p| p.mouth.as_ref()).is_some_and(|i| i.record == record);
        let alive = m.shown.get(&id).is_some_and(|(e, _)| commands.get_entity(*e).is_ok());
        if !keep || !alive {
            if let Some((e, _)) = m.shown.remove(&id) {
                commands.entity(e).try_despawn();
            }
        }
    }
    let mut bone_of: HashMap<(usize, &str), Entity> = HashMap::new();
    for (e, b) in &bones {
        bone_of.insert((b.0, b.1.as_str()), e);
    }
    for p in &game.sim.folk {
        let (Some(item), Some(race)) = (p.mouth.as_ref(), p.race.as_deref()) else { continue };
        if m.shown.contains_key(&p.id) {
            continue;
        }
        let Some((bone, at)) = point(&mut m, game, race) else { continue };
        let Some(&joint) = bone_of.get(&(p.id, bone.as_str())) else { continue };
        let root = commands.spawn((at, Visibility::Inherited)).id();
        let parts = match item.limb {
            Some(limb) => {
                commands.entity(root).insert(at.with_scale(at.scale * Vec3::from(limb.scale)));
                items.limb_parts(game, &item.record, &limb, &mut commands, &assets, &mut meshes, &mut look, &mut characters, &mut images)
            }
            None => {
                let name = game.sim.data.get(&item.record).map_or_else(|| "steel1.mesh".to_string(), |r| ground_mesh(r, item.bare, 0.0));
                items
                    .item_look(game, &item.record, &name, &assets, &mut meshes, &mut look, &mut objects)
                    .map(|parts| super::ranged_view::spawn_parts(&mut commands, &parts))
                    .unwrap_or_default()
            }
        };
        for e in parts {
            commands.entity(root).add_child(e);
        }
        commands.entity(joint).add_child(root);
        eprintln!("mouth {}: {} on {bone}", p.id, item.name);
        m.shown.insert(p.id, (root, item.record.clone()));
    }
}

/// (testing) KENSHI_MOUTH_TEST=<frame>: at that frame the animal with a mouth nearest the first
/// selected character takes a severed limb (the first "item function" 17 record, with the
/// selected one's limb look) in its mouth (F039257), and the camera stays on it.
pub fn mouth_test(mut game: ResMut<Game>, mut frames: Local<u32>, mut who: Local<Option<usize>>) {
    *frames += 1;
    let Some(f) = std::env::var("KENSHI_MOUTH_TEST").ok().and_then(|v| v.parse::<u32>().ok()) else { return };
    if let Some(v) = *who {
        game.focus = Vec3::from(game.sim.folk[v].mover.position_units()) - game.zone.origin;
    }
    if *frames != f {
        return;
    }
    let Some(&me) = game.selected.first() else { return };
    let at = Vec3::from(game.sim.folk[me].mover.position_units());
    let dog = (0..game.sim.folk.len())
        .filter(|&i| !game.sim.folk[i].dead && !game.sim.folk[i].away && game.sim.has_mouth(i))
        .min_by(|&a, &b| Vec3::from(game.sim.folk[a].mover.position_units()).distance(at).total_cmp(&Vec3::from(game.sim.folk[b].mover.position_units()).distance(at)));
    let Some(dog) = dog else {
        eprintln!("mouth test: no animal with a mouth");
        return;
    };
    let Some(rec) = game.sim.data.records.values().filter(|r| r.ints.get("item function").copied() == Some(17)).min_by(|a, b| a.string_id.cmp(&b.string_id)).cloned() else { return };
    let mut item = kenshi_char::inventory::Item::from_record(&rec, 1);
    let race = game.sim.folk[me].race.clone();
    item.limb = Some(game.sim.limb_look(me, race.as_deref()));
    game.sim.next_ground += 1;
    let gid = game.sim.next_ground;
    // (beside the selected one, where the shots look)
    let mut by = game.sim.folk[me].mover.position;
    by[0] += 1.5;
    game.sim.folk[dog].mover.position = by;
    game.sim.arena.f[dog].mover.position = by;
    let spot = game.sim.folk[dog].mover.position_units();
    game.sim.ground.push(kenshi_game::loot::GroundItem { id: gid, item, at: spot, yaw: 0.0 });
    let g = game.sim.ground.len() - 1;
    let took = game.sim.put_in_mouth(dog, g);
    *who = Some(dog);
    eprintln!("mouth test: animal {dog} took {} in its mouth: {took}", rec.name);
}
