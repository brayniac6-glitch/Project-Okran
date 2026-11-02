//! The player's buildings cut out of the navmesh (as the zones' are, the game's
//! `rebuild_statics`): each built wall, gate and obstacle (a building that "links together", or
//! "path mode" 1 / 2) by its physics silhouette, its parts' collision ("xml collision")
//! footprints turned with it (`kenshi_render::zone::building_footprints`; a part without one by
//! its mesh's bounds); a gate's door is not among its parts: its doorway is painted with a
//! shut door's data (`door_painter`), which the door flips as it opens and shuts (F032194), so
//! a shut gate shuts the way as a town's does. Cut again whenever the buildings change. A
//! building with a navmesh of its own ("path mode" 3, a house) is not cut: its inside is not
//! walkable without its interior navmesh, which the game makes and this does not.
use crate::sim::Sim;
use bevy::math::{Quat, Vec3};
use kenshi_io::resources::Resources;
use std::collections::HashMap;
use std::path::Path;

/// What the last cut was made from: each building's record, place, turn and whether built;
/// how many keys it gave the navmesh; the records' footprints read so far.
#[derive(Default)]
pub struct PlayerCut {
    was: Vec<(String, [i32; 3], i32, bool)>,
    keys: usize,
    prints: HashMap<String, Vec<Vec<Vec3>>>,
}

/// The player's buildings cut again when they changed since `st`'s cut.
pub fn cut_player_buildings(sim: &mut Sim, res: &Resources, root: &Path, st: &mut PlayerCut) {
    let now: Vec<(String, [i32; 3], i32, bool)> = sim.buildings.iter().map(|b| (b.record.clone(), b.at.map(|v| v as i32), (b.yaw * 1000.0) as i32, b.done)).collect();
    if now == st.was && !sim.buildings_changed {
        return;
    }
    sim.buildings_changed = false;
    for k in 0..st.keys {
        sim.nav.remove_cutters((-2, k as i64));
    }
    st.was = now;
    let m = kenshi_world::navmesh::METRES;
    let mut n = 0;
    for b in 0..sim.buildings.len() {
        let pb = sim.buildings[b].clone();
        let Some(rec) = sim.data.get(&pb.record).cloned() else { continue };
        let links = rec.bools.get("links together").copied().unwrap_or(false);
        let mode = rec.ints.get("path mode").copied().unwrap_or(2);
        if !pb.done || !(links || mode == 1 || mode == 2) {
            continue;
        }
        let footprints = st.prints.entry(pb.record.clone()).or_insert_with(|| kenshi_render::zone::building_footprints(&sim.data, res, root, &rec)).clone();
        let rot = Quat::from_rotation_y(pb.yaw);
        let at = Vec3::from(pb.at);
        let mut cutters: Vec<kenshi_world::navcut::Cutter> = footprints
            .iter()
            .filter_map(|pts| {
                let w: Vec<[f32; 3]> = pts.iter().map(|p| ((rot * *p + at) * m).to_array()).collect();
                kenshi_world::navcut::Cutter::from_points(&w, kenshi_world::navcut::PAD)
            })
            .collect();
        // its doors' painters (a gate's)
        if !rec.refs("doors").is_empty() {
            let place = pb.placement();
            for door in kenshi_world::interior::doors(&sim.data, &sim.res, std::slice::from_ref(&place)) {
                cutters.extend(door_painter(&door));
            }
        }
        for c in cutters.iter_mut() {
            c.group = 0;
        }
        sim.nav.add_cutters((-2, n as i64), cutters);
        n += 1;
    }
    st.keys = n;
}

/// @fn F032531
///
/// A door's painters (NavMesh::getDoorPainters, run as Kenshi makes a building's navmesh, the
/// NavMeshGenerator, F032563): each of the door's collision shapes, placed shut and lowered 5
/// units (kenshi_world::interior::door_painters), paints the faces under it with a doorway's
/// data, shut (5, kenshi_world::gates). (stand-in) Kenshi's painter is an hkai convex painter of
/// the shape's points; here the points' hull splits the ground's faces under it
/// (kenshi_world::navcut), Kenshi generating the building's navmesh round its collision with
/// the painters in it, and the building's other parts are cut out of them.
pub fn door_painter(door: &kenshi_world::interior::Door) -> Vec<kenshi_world::navcut::Cutter> {
    let m = kenshi_world::navmesh::METRES;
    door.painters
        .iter()
        .filter_map(|pts| {
            let w: Vec<[f32; 3]> = pts.iter().map(|p| p.map(|v| v * m)).collect();
            let mut c = kenshi_world::navcut::Cutter::from_points(&w, 0.0)?;
            c.paint = Some(kenshi_world::gates::DATA_DOOR_SHUT);
            Some(c)
        })
        .collect()
}

/// (testing) A square of "Makeshift Wall" round `mid` (x, z units), its sides three pieces
/// long, the south side's middle piece a "Makeshift Gate", all built and confirmed, each turned
/// as the build menu lines up a wall (F033634: each from its position along its z by its
/// length, the next one starting where it ends); returns its north - south length.
pub fn test_square(sim: &mut Sim, mid: [f32; 2]) -> f32 {
    let data = sim.data.clone();
    let wall = data.records.values().find(|r| r.name == "Makeshift Wall").expect("wall");
    let gate = data.records.values().find(|r| r.name == "Makeshift Gate").expect("gate");
    let piece = wall.floats.get("link length").copied().unwrap_or(0.0) * wall.floats.get("scale").copied().unwrap_or(1.0);
    let gate_len = gate.floats.get("link length").copied().unwrap_or(0.0) * gate.floats.get("scale").copied().unwrap_or(1.0);
    // east to west as long as the south side's pieces (the north side's last wall overlapping
    // its corner), north to south three walls
    let (hx, hz) = ((piece * 2.0 + gate_len) * 0.5, piece * 1.5);
    let side = hz * 2.0;
    let corners = [[mid[0] - hx, mid[1] + hz], [mid[0] + hx, mid[1] + hz], [mid[0] + hx, mid[1] - hz], [mid[0] - hx, mid[1] - hz]];
    for s in 0..4 {
        let (c0, c1) = (corners[s], corners[(s + 1) % 4]);
        let l = (c1[0] - c0[0]).hypot(c1[1] - c0[1]);
        let d = [(c1[0] - c0[0]) / l, (c1[1] - c0[1]) / l];
        let yaw = d[0].atan2(d[1]);
        let mut done = 0.0;
        for i in 0..3 {
            let rec = if s == 2 && i == 1 { gate } else { wall };
            // each piece from the last one's end (as the build menu snaps them)
            let x = c0[0] + d[0] * done;
            let z = c0[1] + d[1] * done;
            done += rec.floats.get("link length").copied().unwrap_or(0.0) * rec.floats.get("scale").copied().unwrap_or(1.0);
            let y = sim.terrain.height_at(x, z).unwrap_or(0.0);
            let mut b = crate::base::PlayerBuilding::new(rec, [x, y, z], yaw);
            b.done = true;
            b.confirmed = true;
            sim.buildings.push(b);
        }
    }
    side
}
