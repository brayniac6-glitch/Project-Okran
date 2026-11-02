//! The navmesh cut round the towns' furniture: Kenshi gives each furniture BUILDING a "path
//! mode" (0 NAVMESH_IGNORE, 1 NAVMESH_PROJECTED, 2 NAVMESH_OBSTACLE, 3 NAVMESH_WALKABLE); those of
//! 1 and 2 (beds, tables, counters, storage, machines) are left out of the navmesh, so characters
//! walk round them: the shipped tiles were made without them ([`in_tiles`]); the others are cut
//! out, inside buildings too ([`kenshi_world::navcut`]).
//! (stand-in) Cut by their parts' collision as [`kenshi_render::zone::building_footprints`]
//! gives it (the meshes' bounds for a part without one), not Havok's projection.

use crate::sim::Sim;
use bevy::math::{Quat, Vec3};
use kenshi_io::resources::Resources;
use kenshi_world::furniture::BF_CAGE;
use kenshi_world::navcut::{Cutter, PAD};
use kenshi_world::navmesh::METRES;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The cutters of the sim's furniture (each piece a group of its own, numbered on from `next`);
/// a cage's half size is kept for its door (`Sim::cage_reach`). `only_cages`: (testing) the
/// cages alone.
pub fn furniture_cutters(sim: &mut Sim, res: &Resources, root: &Path, next: &mut u32, only_cages: bool) -> Vec<Cutter> {
    furniture_cutters_each(sim, res, root, next, only_cages).into_iter().flat_map(|(_, c)| c).collect()
}

/// The key a piece of furniture's cutters are given (`NavWorld::add_cutters`).
pub fn furniture_key(k: usize) -> (i64, i64) {
    (-3, k as i64)
}

/// How many faces a spot must reach to count as open (not shut in): the debug report's test.
const OPEN_FACES: usize = 300;

/// Whether the shipped navmesh tiles already leave a piece out: no face straight under its
/// middle (a ray from 0.5 m above it, 1 m each way; `NavWorld::vertical_face`). Kenshi made the
/// tiles with the towns' furniture in them: its NavMeshGenerator takes every object of "path
/// mode" 1 / 2 as an obstacle (F032552 / F032553, 3 NAVMESH_WALKABLE as ground), and at a
/// zone's load it only streams the tiles in (F032233 / F032234): the furniture of the towns'
/// buildings matched in the tile is never cut again. (Checked: in the Hub 33 of its 34 pieces
/// of path mode 1 / 2 stand over no face of the tiles, the furn_baked example.)
pub fn in_tiles(nav: &kenshi_world::navmesh::NavWorld, position: [f32; 3]) -> bool {
    let p = position.map(|v| v * METRES);
    nav.vertical_face([p[0], p[1] + 0.5, p[2]], 1.0).is_none()
}

/// Cut the navmesh round the sim's furniture the tiles do not hold already ([`in_tiles`]),
/// each piece under its own key ([`furniture_key`]). (stand-in) A piece standing on a face of
/// the tiles (a building the tile lacks or holds otherwise, whose navmesh Kenshi makes as it
/// loads, F032233 -> NavMeshGenerator F032563 with F032552's obstacles) is cut by its parts'
/// collision; (stand-in for that generation round the Havok character) a spot people go to
/// (a node, a piece of furniture's place to use it) that this cut shuts in has the cut
/// furniture round it left uncut. Returns (pieces cut, pieces the tiles hold).
pub fn cut_furniture(sim: &mut Sim, res: &Resources, root: &Path, next: &mut u32, only_cages: bool) -> (usize, usize) {
    let t0 = std::time::Instant::now();
    let mut each = furniture_cutters_each(sim, res, root, next, only_cages);
    let all = each.len();
    each.retain(|(k, _)| !in_tiles(&sim.nav, sim.furn[*k].position));
    let held = all - each.len();
    // the spots, and whether each was open before (reached by a person: no gap narrower than
    // one, 0.4 m of radius, the path search's rule)
    let spots: Vec<[f32; 3]> = sim.approach.iter().chain(sim.furniture_approach.iter()).map(|p| p.map(|v| v * METRES)).collect();
    let open = |nav: &kenshi_world::navmesh::NavWorld, p: [f32; 3]| nav.closest_point(p, 1.0).is_none_or(|(f, _)| nav.flood_wide(f, OPEN_FACES, 0.4) >= OPEN_FACES);
    let before: Vec<bool> = if each.is_empty() { vec![] } else { spots.iter().map(|p| open(&sim.nav, *p)).collect() };
    // each piece's box (x, z metres) for finding those round a spot
    let boxes: Vec<(usize, [f32; 4])> = each
        .iter()
        .map(|(k, cs)| {
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for c in cs {
                for p in &c.outline {
                    b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
                }
            }
            (*k, b)
        })
        .collect();
    let n = each.len();
    sim.nav.add_cutters_many(each.into_iter().map(|(k, c)| (furniture_key(k), c)).collect());
    let mut freed: HashSet<usize> = HashSet::new();
    let gap = |b: &[f32; 4], p: &[f32; 3]| {
        let dx = (b[0] - p[0]).max(p[0] - b[2]).max(0.0);
        let dz = (b[1] - p[2]).max(p[2] - b[3]).max(0.0);
        dx.hypot(dz)
    };
    // a few rounds freeing the piece nearest each spot still shut in, then (the last) every
    // piece within 2 m of one
    for round in 0..5 {
        if before.is_empty() {
            break;
        }
        let mut free = Vec::new();
        for (i, p) in spots.iter().enumerate() {
            if !before[i] || open(&sim.nav, *p) {
                continue;
            }
            let mut near: Vec<(f32, usize)> = boxes.iter().filter(|(k, _)| !freed.contains(k)).map(|(k, b)| (gap(b, p), *k)).filter(|(d, _)| *d < 2.0).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            let take = if round < 4 { 1 } else { near.len() };
            for (_, k) in near.into_iter().take(take) {
                if freed.insert(k) {
                    free.push(furniture_key(k));
                }
            }
        }
        if free.is_empty() {
            break;
        }
        sim.nav.remove_cutters_many(&free);
    }
    if std::env::var("KENSHI_NAV_DEBUG").is_ok() {
        let shut = spots.iter().filter(|p| !open(&sim.nav, **p)).count();
        eprintln!(
            "furniture cut: {} pieces ({n} cut, {} of them left uncut to keep spots open), {held} held by the tiles; {} spots, {shut} shut in; {:.1} s",
            all,
            freed.len(),
            spots.len(),
            t0.elapsed().as_secs_f64()
        );
    }
    (n - freed.len(), held)
}

/// Each piece of furniture's cutters (`furniture_cutters`), by its index.
fn furniture_cutters_each(sim: &mut Sim, res: &Resources, root: &Path, next: &mut u32, only_cages: bool) -> Vec<(usize, Vec<Cutter>)> {
    let mut out = Vec::new();
    let mut shapes: HashMap<String, Vec<Vec<Vec3>>> = HashMap::new();
    for k in 0..sim.furn.len() {
        let f = sim.furn[k].clone();
        // (destroyed with a bought building's interior, F037770: nothing to cut)
        if f.gone || (only_cages && f.function != BF_CAGE) {
            continue;
        }
        let Some(b) = sim.data.get(&f.record) else { continue };
        let mode = b.ints.get("path mode").copied().unwrap_or(0);
        if !(mode == 1 || mode == 2) {
            continue;
        }
        let feet = shapes.entry(f.record.clone()).or_insert_with(|| kenshi_render::zone::building_footprints(&sim.data, res, root, b));
        if feet.is_empty() {
            continue;
        }
        let rot = Quat::from_xyzw(f.rotation[1], f.rotation[2], f.rotation[3], f.rotation[0]);
        let pos = Vec3::from(f.position);
        if f.function == BF_CAGE {
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for p in feet.iter().flatten() {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
            sim.cage_reach.insert(k, (hi.x - lo.x).max(hi.z - lo.z) * 0.5);
        }
        *next += 1;
        if std::env::var("KENSHI_FURNITURE_CUT_DEBUG").is_ok() {
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for p in feet.iter().flatten() {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
            eprintln!("furniture cut {k} {} ({} shapes): size {:.0} x {:.0} x {:.0} at {:?}", f.name, feet.len(), hi.x - lo.x, hi.y - lo.y, hi.z - lo.z, f.position.map(|v| v as i32));
        }
        // (one outline round all its shapes: cut once, not once a shape, a face is cut into far
        // fewer pieces)
        let m: Vec<[f32; 3]> = feet.iter().flatten().map(|p| ((rot * *p + pos) * METRES).to_array()).collect();
        let cutters: Vec<Cutter> = Cutter::from_points(&m, PAD)
            .map(|mut c| {
                c.group = *next;
                c.furniture = true;
                c
            })
            .into_iter()
            .collect();
        out.push((k, cutters));
    }
    out
}
