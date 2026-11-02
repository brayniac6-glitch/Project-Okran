//! A sweep of the whole map for things out of place (headless, re-runnable):
//! `cargo run --release -p kenshi-game --example map_audit -- <install> <out dir> [static|people|all|towns] [X.Y,X.Y,...]`
//! (run with KENSHI_NO_MODS=1 for Kenshi's base data).
//!
//! `static` goes through every zone with a zone file (each `zone.X.Y.zone` in Newwworld,
//! Dialogue or rebirth, merged as `kenshi_world::read_zone` merges them), as the rewrite places
//! it: the zone's buildings (`kenshi_world::placements`) and those its foliage makes (F041802,
//! `foliage::zone_buildings`), each building's parts where `kenshi_render::zone::part_meshes_placed`
//! puts them (F037846: offsets and meshes scaled by the BUILDING's "scale", F022800), the
//! furniture of `kenshi_world::furniture::furniture` (F037795 / F037767), the doors where
//! `door_parts_placed` puts them, and the zone's scattered foliage (`foliage::zone_objects`).
//! A building stands where its zone state's "world Y pos" puts it, else at its instance's y
//! (the rewrite's rule, `Placement::world_y`; no ground offset is added: Kenshi's own placement
//! puts the building's node there, F037846).
//!
//! `people` loads each town's zone (the world's town list, `kenshi_world::town::towns`, one
//! per zone) as a `Sim` with its residents and steps it 60 s, checking everyone at spawn (after
//! the first step) and at the end, and the zone's ground items and containers.
//!
//! Thresholds (units: 10 units = 1 m):
//! - floating: the building's lowest point more than 10 above the highest ground under its
//!   footprint (sampled at its footprint's corners inset 15 %, edge middles and centre), and
//!   nothing else placed under it (another building's or a map feature's bounds); `gap`: lowest point more than 30 above the lowest ground
//!   under it (a corner hanging over a slope);
//! - buried: the lowest ground under its footprint more than 70 % of the building's height (and
//!   more than 30) above its lowest point;
//! - duplicate: the same record placed twice within 1 unit (placements of a zone, across zones,
//!   and furniture of one building);
//! - furniture outside: an interior layout's piece (not one marked "outside") or a zone piece
//!   inside a building ("isInsideBuilding") whose origin is more than 10 outside its building's
//!   bounds (the shell's and interior parts' meshes);
//! - door off wall: a door whose meshes' centre is farther from the building's own meshes
//!   (shell and interior parts) than its own half width plus 10;
//! - foliage inside a building: a scattered object whose root stands inside a building's
//!   bounds inset 15 % (and between its lowest point and top); floating foliage: more than 20
//!   above the ground (sunk rocks are Kenshi's own) (not "floating" foliage);
//! - people: NaN; under the ground (feet more than 5 below the terrain, not inside a building);
//!   off the navmesh (no face within 1 m, 3 m up and down: the navmesh is cut round buildings'
//!   collision, so this also catches those stood inside walls); stuck (a path goal more than
//!   2 m away and moved less than 1 m in 30 s); a roaming squad's members more than 150 m from
//!   its leader;
//! - items: ground items more than 5 below the terrain (outside buildings) or off the navmesh
//!   by more than 2 m; containers holding items of no record, or a stack of 0 or less.
//!
//! Output: `<out>/zones.tsv` (one row per finding: zone, check, record, name, x, y, z, value,
//! detail), `<out>/people.tsv` and `<out>/summary.txt`.
use bevy::math::{Quat, Vec3};
use bevy::prelude::Transform;
use kenshi_data::{GameData, GameDataContainer};
use kenshi_io::resources::Resources;
use kenshi_world::Terrain;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

const FLOAT_T: f32 = 10.0;
const GAP_T: f32 = 30.0;
const BURY_MIN: f32 = 30.0;
const BURY_FRAC: f32 = 0.7;
const DUP_T: f32 = 1.0;
const FURN_MARGIN: f32 = 10.0;
const DOOR_MARGIN: f32 = 10.0;
const FOLIAGE_FLOAT_T: f32 = 20.0;

struct Finding {
    zone: (i32, i32),
    check: &'static str,
    record: String,
    name: String,
    at: [f32; 3],
    value: f32,
    detail: String,
}

/// A mesh's vertices and triangles (its own frame).
struct MeshInfo {
    lo: Vec3,
    hi: Vec3,
    verts: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
}

struct Meshes<'a> {
    root: &'a Path,
    res: &'a Resources,
    cache: HashMap<String, Option<MeshInfo>>,
}

impl Meshes<'_> {
    fn get(&mut self, stored: &str) -> Option<&MeshInfo> {
        if !self.cache.contains_key(stored) {
            let info = self.res.find(stored).and_then(|f| kenshi_io::ogre_mesh::read(&self.root.join(f)).ok()).map(|m| {
                let mut verts = Vec::new();
                let mut tris = Vec::new();
                let shared = m.shared.as_ref().and_then(|g| g.positions()).unwrap_or_default();
                let shared_base = verts.len() as u32;
                verts.extend(shared.iter().map(|v| Vec3::from(*v)));
                for s in &m.submeshes {
                    let base = if s.use_shared {
                        shared_base
                    } else {
                        let b = verts.len() as u32;
                        verts.extend(s.geometry.as_ref().and_then(|g| g.positions()).unwrap_or_default().iter().map(|v| Vec3::from(*v)));
                        b
                    };
                    if s.operation == 4 || s.operation == 0 {
                        for t in s.indices.chunks_exact(3) {
                            tris.push([base + t[0], base + t[1], base + t[2]]);
                        }
                    }
                }
                let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                for v in &verts {
                    lo = lo.min(*v);
                    hi = hi.max(*v);
                }
                MeshInfo { lo, hi, verts, tris }
            });
            self.cache.insert(stored.to_string(), info.filter(|i| !i.verts.is_empty()));
        }
        self.cache[stored].as_ref()
    }
}

/// Box corners.
fn corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|c| Vec3::new(if c & 1 == 0 { lo.x } else { hi.x }, if c & 2 == 0 { lo.y } else { hi.y }, if c & 4 == 0 { lo.z } else { hi.z }))
}

fn grow(b: &mut (Vec3, Vec3), p: Vec3) {
    b.0 = b.0.min(p);
    b.1 = b.1.max(p);
}

/// Closest distance from `p` to triangle `a b c`.
fn tri_dist(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f32 {
    // Ericson, Real-Time Collision Detection 5.1.5
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return p.distance(a);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return p.distance(a + ab * v);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return p.distance(a + ac * w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.distance(b + (c - b) * w);
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    p.distance(a + ab * v + ac * w)
}

/// A building's own shape in its frame: the bounds of its shell parts (and of its interior
/// parts), and the parts placed (mesh, local transform).
struct Shape {
    shell: Option<(Vec3, Vec3)>,
    all: Option<(Vec3, Vec3)>,
    parts: Vec<(String, Transform)>,
}

fn shape(data: &GameDataContainer, meshes: &mut Meshes, b: &GameData, destroyed: bool) -> Shape {
    let mut shell: Option<(Vec3, Vec3)> = None;
    let mut parts = Vec::new();
    for part in kenshi_render::zone::part_meshes_placed(data, b, destroyed) {
        if let Some(m) = meshes.get(part.mesh) {
            for c in corners(m.lo, m.hi) {
                let p = part.local.transform_point(c);
                match &mut shell {
                    Some(s) => grow(s, p),
                    None => shell = Some((p, p)),
                }
            }
            parts.push((part.mesh.to_string(), part.local));
        }
    }
    let mut all = shell;
    if !destroyed {
        for part in kenshi_render::zone::interior_parts_placed(data, b, false) {
            if let Some(m) = meshes.get(part.mesh) {
                for c in corners(m.lo, m.hi) {
                    let p = part.local.transform_point(c);
                    match &mut all {
                        Some(s) => grow(s, p),
                        None => all = Some((p, p)),
                    }
                }
                parts.push((part.mesh.to_string(), part.local));
            }
        }
    }
    Shape { shell, all, parts }
}

fn frame(p: &kenshi_world::Placement) -> Transform {
    let [w, x, y, z] = p.rotation;
    Transform::from_translation(Vec3::new(p.position[0], p.world_y.unwrap_or(p.position[1]), p.position[2])).with_rotation(Quat::from_xyzw(x, y, z, w).normalize())
}

fn zone_name(towns: &[kenshi_world::town::Town], zone: (i32, i32)) -> String {
    let c = |i: i32| (i as f32 + 0.5) * kenshi_world::ZONE_SIZE - kenshi_world::WORLD_SIZE / 2.0;
    let (cx, cz) = (c(zone.0), c(zone.1));
    towns
        .iter()
        .filter(|t| t.kind != 8)
        .filter(|t| kenshi_world::zone_of(t.position[0], t.position[2]) == zone)
        .map(|t| t.name.clone())
        .next()
        .or_else(|| {
            towns
                .iter()
                .filter(|t| t.kind != 8)
                .map(|t| ((t.position[0] - cx).hypot(t.position[2] - cz), t))
                .filter(|(d, _)| *d < kenshi_world::ZONE_SIZE)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, t)| format!("near {}", t.name))
        })
        .unwrap_or_default()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let install = PathBuf::from(&a[0]);
    let out = PathBuf::from(&a[1]);
    let mode = a.get(2).map_or("all", |s| s.as_str());
    let only: Option<BTreeSet<(i32, i32)>> = a.get(3).map(|s| {
        s.split(',')
            .filter_map(|z| z.split_once('.'))
            .map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()))
            .collect()
    });
    std::fs::create_dir_all(&out).unwrap();
    // `towns`: the town list (kind, zone, position) to <out>/towns.tsv, for the visual sweep
    if mode == "towns" {
        let order = kenshi_io::mods::Install::new(&install).game_order().unwrap();
        let data = GameDataContainer::load(&order).unwrap();
        let mut w = std::fs::File::create(out.join("towns.tsv")).unwrap();
        writeln!(w, "name	kind	zone	x	y	z	radius").unwrap();
        for t in kenshi_world::town::towns(&install, &data).iter().filter(|t| t.kind != 8) {
            let z = kenshi_world::zone_of(t.position[0], t.position[2]);
            writeln!(w, "{}	{}	{}.{}	{:.0}	{:.0}	{:.0}	{:.0}", t.name, t.kind, z.0, z.1, t.position[0], t.position[1], t.position[2], t.radius()).unwrap();
        }
        return;
    }
    if mode == "static" || mode == "all" {
        static_pass(&install, &out, only.as_ref());
    }
    if mode == "people" || mode == "all" {
        people_pass(&install, &out, only.as_ref());
    }
}

fn static_pass(install: &Path, out: &Path, only: Option<&BTreeSet<(i32, i32)>>) {
    let order = kenshi_io::mods::Install::new(install).game_order().unwrap();
    let data = GameDataContainer::load(&order).unwrap();
    let res = Resources::index(install);
    let layouts = kenshi_world::nodes::Layouts::load(install);
    let towns = kenshi_world::town::towns(install, &data);
    let mut terrain = Terrain::open(install).unwrap();
    let fd = kenshi_world::foliage::FoliageData::load(install, &data, kenshi_game::sim::WATER_LEVEL);
    let mut meshes = Meshes { root: install, res: &res, cache: HashMap::new() };
    // the zones with a zone file
    let mut zones: BTreeSet<(i32, i32)> = BTreeSet::new();
    for f in kenshi_world::ZONE_FOLDERS {
        let Ok(dir) = std::fs::read_dir(install.join("data/newland/leveldata").join(f)) else { continue };
        for e in dir.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let Some(rest) = n.strip_prefix("zone.").and_then(|r| r.strip_suffix(".zone")) else { continue };
            if let Some((x, y)) = rest.split_once('.')
                && let (Ok(x), Ok(y)) = (x.parse(), y.parse())
            {
                zones.insert((x, y));
            }
        }
    }
    if let Some(o) = only {
        zones.retain(|z| o.contains(z));
    }
    eprintln!("{} zones with a zone file", zones.len());
    let mut findings: Vec<Finding> = Vec::new();
    // every placement's record and world position, for duplicates across zones
    let mut everywhere: Vec<((i32, i32), String, [f32; 3])> = Vec::new();
    // per record checks done once: (doors off the wall)
    let mut door_checked: HashMap<String, Vec<(usize, String, Vec3, f32)>> = HashMap::new();
    let mut counts: BTreeMap<(i32, i32), (usize, usize, usize)> = BTreeMap::new();
    let mut shapes: HashMap<(String, bool), Shape> = HashMap::new();
    let started = std::time::Instant::now();
    for (zi, &zone) in zones.iter().enumerate() {
        let mut placed = kenshi_world::read_zone(install, zone.0, zone.1).map(|z| kenshi_world::placements(&z)).unwrap_or_default();
        let from_file = placed.len();
        if let Some(fd) = &fd {
            let mut t2 = Terrain::open(install).unwrap();
            placed.extend(kenshi_world::foliage::zone_buildings(fd, &data, install, zone, |x, z| t2.height_at(x, z).unwrap_or(0.0)));
        }
        let mut f = |check: &'static str, record: &str, at: [f32; 3], value: f32, detail: String| {
            let name = data.get(record).map_or(String::new(), |r| r.name.clone());
            findings.push(Finding { zone, check, record: record.to_string(), name, at, value, detail });
        };
        let mut seen_missing: BTreeSet<(String, String)> = BTreeSet::new();
        // each placement's world box (its shell's bounds placed) and frame
        let mut boxes: Vec<Option<(Transform, Vec3, Vec3, Vec3, Vec3)>> = Vec::new();
        for (i, p) in placed.iter().enumerate() {
            let at = [p.position[0], p.world_y.unwrap_or(p.position[1]), p.position[2]];
            everywhere.push((zone, p.building.clone(), at));
            let Some(b) = data.get(&p.building) else {
                f("missing_record", &p.building, at, 0.0, format!("placement {i} names no record"));
                boxes.push(None);
                continue;
            };
            // the data it draws with
            let parts = kenshi_render::zone::part_meshes_placed(&data, b, p.destroyed);
            for part in &parts {
                if res.find(part.mesh).is_none() && seen_missing.insert((p.building.clone(), part.mesh.to_string())) {
                    f("missing_mesh", &p.building, at, 0.0, format!("part {} mesh {}", part.record.name, part.mesh));
                }
                if let Some(m) = part.material {
                    for k in ["texture map", "normal map"] {
                        if let Some(t) = m.files.get(k).filter(|t| !t.is_empty())
                            && res.find(t).is_none()
                            && seen_missing.insert((p.building.clone(), t.clone()))
                        {
                            f("missing_texture", &p.building, at, 0.0, format!("material {} {k} {t}", m.name));
                        }
                    }
                }
                for (sid, _) in part.record.refs("material") {
                    if data.get(sid).is_none() && seen_missing.insert((p.building.clone(), sid.clone())) {
                        f("missing_ref", &p.building, at, 0.0, format!("part {} material {sid}", part.record.name));
                    }
                }
            }
            for k in ["parts", "doors", "interior", "functionality"] {
                for (sid, _) in b.refs(k) {
                    if data.get(sid).is_none() && seen_missing.insert((p.building.clone(), sid.clone())) {
                        f("missing_ref", &p.building, at, 0.0, format!("{k} {sid}"));
                    }
                }
            }
            let key = (p.building.clone(), p.destroyed);
            if !shapes.contains_key(&key) {
                let s = shape(&data, &mut meshes, b, p.destroyed);
                shapes.insert(key.clone(), s);
            }
            let s = &shapes[&key];
            let t = frame(p);
            boxes.push(s.shell.map(|(lo, hi)| {
                let mut w = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                for c in corners(lo, hi) {
                    grow(&mut w, t.transform_point(c));
                }
                (t, lo, hi, w.0, w.1)
            }));
        }
        // the zone's map features (rocks, cliffs: kenshi_world::map_features, drawn by
        // kenshi_render::zone), world boxes: what a building may stand on besides the terrain
        let mut feature_boxes: Vec<(Vec3, Vec3)> = Vec::new();
        for mf in kenshi_render::zone::map_features(install).get(&zone).into_iter().flatten() {
            let Some(r) = data.get(&mf.record) else { continue };
            let Some(m) = r.files.get("mesh").filter(|m| !m.is_empty()).and_then(|m| meshes.get(m)) else { continue };
            let [w, x, y, z] = mf.rotation;
            let t = Transform::from_translation(Vec3::from(mf.position)).with_rotation(Quat::from_xyzw(x, y, z, w).normalize()).with_scale(Vec3::from(mf.scale));
            let mut b = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for c in corners(m.lo, m.hi) {
                grow(&mut b, t.transform_point(c));
            }
            feature_boxes.push(b);
        }
        // ground: floating, hanging over, buried (pieces outside buildings, not mounted)
        for (i, p) in placed.iter().enumerate() {
            let Some((t, lo, hi, wlo, whi)) = boxes[i] else { continue };
            if p.inside || p.mounted.is_some() {
                continue;
            }
            let inset = |v: f32, a: f32, b: f32| a + (b - a) * v;
            let mut ground = Vec::new();
            for (u, v) in [(0.15, 0.15), (0.85, 0.15), (0.15, 0.85), (0.85, 0.85), (0.5, 0.5), (0.5, 0.15), (0.5, 0.85), (0.15, 0.5), (0.85, 0.5)] {
                let q = t.transform_point(Vec3::new(inset(u, lo.x, hi.x), lo.y, inset(v, lo.z, hi.z)));
                ground.push(terrain.height_at(q.x, q.z).unwrap_or(0.0));
            }
            let gmax = ground.iter().copied().fold(f32::MIN, f32::max);
            let gmin = ground.iter().copied().fold(f32::MAX, f32::min);
            let bottom = wlo.y;
            let height = whi.y - wlo.y;
            let at = [t.translation.x, t.translation.y, t.translation.z];
            // something else placed under it (a piece on a platform, a roof on walls)
            let c = (wlo + whi) * 0.5;
            let supported = (0..placed.len()).any(|j| {
                j != i
                    && boxes[j].is_some_and(|(_, _, _, l2, h2)| l2.x <= c.x && c.x <= h2.x && l2.z <= c.z && c.z <= h2.z && h2.y >= bottom - FLOAT_T && l2.y < bottom)
            }) || feature_boxes.iter().any(|(l2, h2)| l2.x <= c.x && c.x <= h2.x && l2.z <= c.z && c.z <= h2.z && h2.y >= bottom - FLOAT_T && l2.y < bottom);
            if bottom - gmax > FLOAT_T && !supported {
                f("floating", &p.building, at, bottom - gmax, format!("lowest point {bottom:.0}, ground under it {gmin:.0}..{gmax:.0}, height {height:.0}, world_y {:?} pos_y {:.0}", p.world_y, p.position[1]));
            } else if bottom - gmin > GAP_T && !supported {
                f("gap_under", &p.building, at, bottom - gmin, format!("lowest point {bottom:.0}, ground under it {gmin:.0}..{gmax:.0}, height {height:.0}"));
            }
            if gmin - bottom > (BURY_FRAC * height).max(BURY_MIN) {
                f("buried", &p.building, at, gmin - bottom, format!("lowest point {bottom:.0}, ground under it {gmin:.0}..{gmax:.0}, height {height:.0}, world_y {:?} pos_y {:.0}", p.world_y, p.position[1]));
            }
        }
        // duplicates among the zone's placements
        let mut by_record: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, p) in placed.iter().enumerate() {
            by_record.entry(p.building.as_str()).or_default().push(i);
        }
        for (r, v) in &by_record {
            for (k, &i) in v.iter().enumerate() {
                for &j in &v[k + 1..] {
                    let (p, q) = (&placed[i], &placed[j]);
                    let d = (Vec3::from(p.position) - Vec3::from(q.position)).length();
                    if d <= DUP_T {
                        f("duplicate_placement", r, p.position, d, format!("placements {i} and {j}{}", if j >= from_file { " (foliage building)" } else { "" }));
                    }
                }
            }
        }
        // furniture placed twice in one building (F037795 / F037767 as the rewrite places it)
        let furn = kenshi_world::furniture::furniture(&data, &layouts, &placed);
        let mut by_spot: BTreeMap<(usize, &str), Vec<[f32; 3]>> = BTreeMap::new();
        for fu in &furn {
            by_spot.entry((fu.placement, fu.record.as_str())).or_default().push(fu.position);
        }
        let mut dup_furn: BTreeMap<(usize, String), usize> = BTreeMap::new();
        for ((pl, r), v) in &by_spot {
            for (k, a) in v.iter().enumerate() {
                if v[k + 1..].iter().any(|b| (Vec3::from(*a) - Vec3::from(*b)).length() <= DUP_T) {
                    *dup_furn.entry((*pl, r.to_string())).or_default() += 1;
                }
            }
        }
        let mut dup_by_building: BTreeMap<usize, (usize, Vec<String>)> = BTreeMap::new();
        for ((pl, r), n) in dup_furn {
            let e = dup_by_building.entry(pl).or_default();
            e.0 += n;
            e.1.push(data.get(&r).map_or(r.clone(), |x| x.name.clone()));
        }
        for (pl, (n, names)) in dup_by_building {
            let p = &placed[pl];
            f("duplicate_furniture", &p.building, p.position, n as f32, format!("{n} pieces twice; layouts interior {:?} exterior {:?}; {}", p.interior, p.exterior, names.join(", ")));
        }
        // furniture outside its building: the interior layout's pieces not "outside", and zone
        // pieces inside a building
        for (i, p) in placed.iter().enumerate() {
            let Some(b) = data.get(&p.building) else { continue };
            if p.destroyed {
                continue;
            }
            let Some(name) = &p.interior else { continue };
            let Some((lo, hi)) = shapes.get(&(p.building.clone(), false)).and_then(|s| s.all) else { continue };
            let outside = layouts.outside_as(&data, &p.building, name, false);
            let t = frame(p);
            let mut bad = Vec::new();
            for (k, inst) in layouts.for_building_as(&data, &p.building, name, false).iter().enumerate() {
                if outside.get(k).copied().unwrap_or(false) {
                    continue;
                }
                let q = Vec3::from(inst.position);
                let out_by = (lo - q).max(q - hi).max(Vec3::ZERO).max_element();
                if out_by > FURN_MARGIN {
                    let tn = data.get(&inst.target).map_or(inst.target.clone(), |r| r.name.clone());
                    bad.push((out_by, tn, t.transform_point(q)));
                }
            }
            let _ = b;
            if !bad.is_empty() {
                bad.sort_by(|a, b| b.0.total_cmp(&a.0));
                let w = bad[0].2;
                let list: Vec<String> = bad.iter().take(6).map(|(d, n, _)| format!("{n} {d:.0}")).collect();
                f("furniture_outside", &p.building, [w.x, w.y, w.z], bad[0].0, format!("placement {i} interior layout {name:?}: {} pieces out (by units): {}", bad.len(), list.join(", ")));
            }
        }
        let by_handle: HashMap<[i32; 5], usize> = placed.iter().enumerate().filter_map(|(i, p)| Some((p.handle?, i))).collect();
        for (i, p) in placed.iter().enumerate() {
            let Some(h) = p.parent else { continue };
            let Some(&pi) = by_handle.get(&h) else {
                f("furniture_outside", &p.building, p.position, 0.0, format!("placement {i} inside a building the zone does not have ({h:?})"));
                continue;
            };
            let parent = &placed[pi];
            let Some((lo, hi)) = shapes.get(&(parent.building.clone(), parent.destroyed)).and_then(|s| s.all) else { continue };
            let q = frame(parent).compute_affine().inverse().transform_point3(Vec3::new(p.position[0], p.world_y.unwrap_or(p.position[1]), p.position[2]));
            let out_by = (lo - q).max(q - hi).max(Vec3::ZERO).max_element();
            if out_by > FURN_MARGIN {
                f("furniture_outside", &p.building, p.position, out_by, format!("placement {i} inside {} (placement {pi}) by its state, {out_by:.0} outside its bounds", data.get(&parent.building).map_or("?", |r| r.name.as_str())));
            }
        }
        // doors off the wall (per record, once)
        for p in placed.iter().filter(|p| !p.destroyed) {
            let Some(b) = data.get(&p.building) else { continue };
            if b.refs("doors").is_empty() {
                continue;
            }
            if !door_checked.contains_key(&p.building) {
                let scale = kenshi_world::building_scale(b);
                let walls = shapes.get(&(p.building.clone(), false)).map(|s| s.parts.clone()).unwrap_or_default();
                let mut bad = Vec::new();
                for (n, (sid, _)) in b.refs("doors").iter().enumerate() {
                    let Some(d) = data.get(sid) else { continue };
                    let mut bx: Option<(Vec3, Vec3)> = None;
                    for part in kenshi_render::zone::door_parts_placed(&data, d, scale) {
                        if let Some(m) = meshes.get(part.mesh) {
                            for c in corners(m.lo, m.hi) {
                                let q = part.local.transform_point(c);
                                match &mut bx {
                                    Some(s) => grow(s, q),
                                    None => bx = Some((q, q)),
                                }
                            }
                        }
                    }
                    let Some((dlo, dhi)) = bx else { continue };
                    let centre = (dlo + dhi) * 0.5;
                    let half = ((dhi.x - dlo.x).max(dhi.z - dlo.z)) * 0.5;
                    let mut best = f32::MAX;
                    for (mesh, local) in &walls {
                        let Some(m) = meshes.get(mesh) else { continue };
                        let inv = local.compute_affine().inverse();
                        let pc = inv.transform_point3(centre);
                        let s = local.scale.max_element();
                        for t in &m.tris {
                            let dd = tri_dist(pc, m.verts[t[0] as usize], m.verts[t[1] as usize], m.verts[t[2] as usize]) * s;
                            best = best.min(dd);
                        }
                    }
                    if best > half + DOOR_MARGIN {
                        bad.push((n, d.name.clone(), centre, best - half));
                    }
                }
                door_checked.insert(p.building.clone(), bad);
            }
            for (n, dn, c, by) in door_checked[&p.building].clone() {
                let w = frame(p).transform_point(c);
                f("door_off_wall", &p.building, [w.x, w.y, w.z], by, format!("door {n} {dn}: {by:.0} units past its half width from the nearest wall"));
            }
        }
        // the zone's foliage
        let mut n_foliage = 0;
        if let Some(fd) = &fd {
            let mut t2 = Terrain::open(install).unwrap();
            let mut ground = kenshi_world::foliage::ZoneGround::new(install, fd, zone, |x, z| t2.height_at(x, z).unwrap_or(0.0));
            let objects = kenshi_world::foliage::zone_objects(fd, &mut ground, zone);
            drop(ground);
            n_foliage = objects.len();
            let inv: Vec<Option<(bevy::math::Affine3A, Vec3, Vec3, f32, f32)>> = boxes
                .iter()
                .zip(&placed)
                .map(|(b, p)| {
                    let (t, lo, hi, wlo, whi) = (*b)?;
                    // only buildings people go in or round (not rocks the foliage made)
                    if data.get(&p.building).is_some_and(|r| r.refs("doors").is_empty() && r.refs("interior").is_empty()) {
                        return None;
                    }
                    Some((t.compute_affine().inverse(), lo, hi, wlo.y, whi.y))
                })
                .collect();
            let mut inside: BTreeMap<(usize, String), (usize, [f32; 3])> = BTreeMap::new();
            let mut floating: BTreeMap<String, (usize, [f32; 3], f32)> = BTreeMap::new();
            for o in &objects {
                let fm = &fd.foliage.meshes[o.mesh];
                if res.find(&fm.mesh).is_none() && seen_missing.insert((fm.record.clone(), fm.mesh.clone())) {
                    f("missing_mesh", &fm.record, o.position, 0.0, format!("foliage mesh {}", fm.mesh));
                }
                let g = terrain.height_at(o.position[0], o.position[2]).unwrap_or(0.0);
                if !fm.floating && o.position[1] - g > FOLIAGE_FLOAT_T {
                    let e = floating.entry(fm.record.clone()).or_insert((0, o.position, 0.0));
                    e.0 += 1;
                    e.2 = e.2.max(o.position[1] - g);
                }
                let q = Vec3::from(o.position);
                for (bi, b) in inv.iter().enumerate() {
                    let Some((inv, lo, hi, ylo, yhi)) = b else { continue };
                    if q.y < *ylo || q.y > *yhi {
                        continue;
                    }
                    let l = inv.transform_point3(q);
                    let (ilo, ihi) = (*lo + (*hi - *lo) * 0.15, *hi - (*hi - *lo) * 0.15);
                    if l.x > ilo.x && l.x < ihi.x && l.z > ilo.z && l.z < ihi.z {
                        let e = inside.entry((bi, fm.record.clone())).or_insert((0, o.position));
                        e.0 += 1;
                    }
                }
            }
            for ((bi, rec), (n, at)) in inside {
                let name = data.get(&rec).map_or(fd.foliage.meshes.iter().find(|m| m.record == rec).map_or(rec.clone(), |m| m.mesh.clone()), |r| r.name.clone());
                f("foliage_in_building", &placed[bi].building, at, n as f32, format!("{n} x {name} ({rec}) inside placement {bi}"));
            }
            for (rec, (n, at, by)) in floating {
                f("foliage_floating", &rec, at, by, format!("{n} objects up to {by:.0} off the ground"));
            }
        }
        counts.insert(zone, (from_file, placed.len() - from_file, n_foliage));
        if zi % 20 == 0 {
            eprintln!("zone {}/{} {:?} ({:.0} s, {} findings)", zi + 1, zones.len(), zone, started.elapsed().as_secs_f32(), findings.len());
        }
    }
    // duplicates across zones (a record placed by two zone files at one spot)
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (k, (_, _, at)) in everywhere.iter().enumerate() {
        grid.entry(at.map(|v| (v / 2.0).floor() as i64)).or_default().push(k);
    }
    let mut cross = BTreeSet::new();
    for (k, (z, r, at)) in everywhere.iter().enumerate() {
        let c = at.map(|v| (v / 2.0).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    for &j in grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]).into_iter().flatten() {
                        let (z2, r2, at2) = &everywhere[j];
                        if j > k && z2 != z && r2 == r && (Vec3::from(*at) - Vec3::from(*at2)).length() <= DUP_T {
                            cross.insert((k, j));
                        }
                    }
                }
            }
        }
    }
    for (k, j) in cross {
        let (z, r, at) = &everywhere[k];
        let name = data.get(r).map_or(String::new(), |x| x.name.clone());
        findings.push(Finding { zone: *z, check: "duplicate_across_zones", record: r.clone(), name, at: *at, value: 0.0, detail: format!("also placed by zone {:?}", everywhere[j].0) });
    }
    // out
    let mut w = std::io::BufWriter::new(std::fs::File::create(out.join("zones.tsv")).unwrap());
    writeln!(w, "zone\tplace\tcheck\trecord\tname\tx\ty\tz\tvalue\tdetail").unwrap();
    findings.sort_by(|a, b| (a.zone, a.check, &a.record).cmp(&(b.zone, b.check, &b.record)));
    let mut names: HashMap<(i32, i32), String> = HashMap::new();
    for fi in &findings {
        let place = names.entry(fi.zone).or_insert_with(|| zone_name(&towns, fi.zone)).clone();
        writeln!(w, "{}.{}\t{}\t{}\t{}\t{}\t{:.0}\t{:.0}\t{:.0}\t{:.1}\t{}", fi.zone.0, fi.zone.1, place, fi.check, fi.record, fi.name, fi.at[0], fi.at[1], fi.at[2], fi.value, fi.detail).unwrap();
    }
    drop(w);
    let mut s = std::io::BufWriter::new(std::fs::File::create(out.join("summary.txt")).unwrap());
    let total: (usize, usize, usize) = counts.values().fold((0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
    writeln!(s, "static pass: {} zones, {} placements from zone files, {} from foliage, {} foliage objects; {} findings ({:.0} s)", counts.len(), total.0, total.1, total.2, findings.len(), started.elapsed().as_secs_f32()).unwrap();
    let mut by_check: BTreeMap<&str, (usize, BTreeSet<(i32, i32)>, BTreeMap<String, usize>)> = BTreeMap::new();
    for fi in &findings {
        let e = by_check.entry(fi.check).or_default();
        e.0 += 1;
        e.1.insert(fi.zone);
        *e.2.entry(if fi.name.is_empty() { fi.record.clone() } else { fi.name.clone() }).or_default() += 1;
    }
    for (c, (n, z, recs)) in &by_check {
        let mut r: Vec<_> = recs.iter().collect();
        r.sort_by(|a, b| b.1.cmp(a.1));
        let top: Vec<String> = r.iter().take(12).map(|(k, n)| format!("{k} x{n}")).collect();
        writeln!(s, "  {c}: {n} in {} zones; top records: {}", z.len(), top.join(", ")).unwrap();
    }
    eprintln!("static pass done: {} findings", findings.len());
}

fn people_pass(install: &Path, out: &Path, only: Option<&BTreeSet<(i32, i32)>>) {
    let order = kenshi_io::mods::Install::new(install).game_order().unwrap();
    let data = GameDataContainer::load(&order).unwrap();
    let towns = kenshi_world::town::towns(install, &data);
    drop(data);
    // one zone per town (named places), in the town list's order
    let mut zones: Vec<((i32, i32), String)> = Vec::new();
    for t in towns.iter().filter(|t| t.kind != 8) {
        let z = kenshi_world::zone_of(t.position[0], t.position[2]);
        if only.is_some_and(|o| !o.contains(&z)) || zones.iter().any(|(y, _)| *y == z) {
            continue;
        }
        zones.push((z, t.name.clone()));
    }
    let seconds: f32 = std::env::var("AUDIT_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let mut w = std::io::BufWriter::new(std::fs::File::create(out.join("people.tsv")).unwrap());
    writeln!(w, "zone\tplace\twhen\tcheck\tid\tname\tfaction\tx\ty\tz\tvalue\tdetail").unwrap();
    let mut summary: Vec<String> = Vec::new();
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    let started = std::time::Instant::now();
    for (zi, (zone, place)) in zones.iter().enumerate() {
        let mut sim = kenshi_game::sim::Sim::load(install, zone.0, zone.1, 0, &[]);
        let mut terrain = Terrain::open(install).unwrap();
        sim.step();
        let mut rows: Vec<(String, &'static str, usize, [f32; 3], f32, String)> = Vec::new();
        let check = |sim: &kenshi_game::sim::Sim, when: &str, terrain: &mut Terrain, rows: &mut Vec<(String, &'static str, usize, [f32; 3], f32, String)>| {
            for p in sim.folk.iter().filter(|p| !p.dead && !p.away && p.carried_by.is_none()) {
                let q = p.mover.position_units();
                if q.iter().any(|v| !v.is_finite()) {
                    rows.push((when.into(), "nan", p.id, q, 0.0, String::new()));
                    continue;
                }
                let g = terrain.height_at(q[0], q[2]).unwrap_or(0.0);
                if q[1] < g - 5.0 && p.inside.is_none() {
                    rows.push((when.into(), "under_terrain", p.id, q, g - q[1], format!("feet {:.0} ground {g:.0}", q[1])));
                }
                let m = p.mover.position;
                match sim.nav.closest_point(m, 3.0) {
                    Some((_, c)) => {
                        let off = (c[0] - m[0]).hypot(c[2] - m[2]);
                        if off > 1.0 {
                            rows.push((when.into(), "off_navmesh", p.id, q, off * 10.0, format!("nearest face {:.1} m away", off)));
                        }
                    }
                    None => rows.push((when.into(), "off_navmesh", p.id, q, 30.0, "no face within 3 m".into())),
                }
            }
            // roaming squads' members far from their leader
            if let Some(pop) = &sim.population {
                for (members, _, template) in &pop.squads {
                    let live: Vec<usize> = members.iter().copied().filter(|&i| i < sim.folk.len() && !sim.folk[i].dead && !sim.folk[i].down && !sim.folk[i].away && sim.folk[i].prison.is_none()).collect();
                    let Some(&lead) = live.first() else { continue };
                    let l = sim.folk[lead].mover.position_units();
                    let far = live.iter().map(|&i| {
                        let q = sim.folk[i].mover.position_units();
                        (q[0] - l[0]).hypot(q[2] - l[2])
                    }).fold(0.0f32, f32::max);
                    if far > 1500.0 {
                        rows.push((when.into(), "squad_scattered", lead, l, far, format!("{template}: {} members, farthest {:.0} m from the first", live.len(), far / 10.0)));
                    }
                }
            }
        };
        check(&sim, "spawn", &mut terrain, &mut rows);
        // stuck: a path goal 2 m+ away, moved under 1 m over 30 s
        let mut hist: Vec<Vec<(f32, [f32; 3])>> = vec![Vec::new(); sim.folk.len()];
        let mut stuck: BTreeMap<usize, (f32, [f32; 3], String)> = BTreeMap::new();
        let mut last = sim.t;
        while sim.t < seconds {
            sim.step();
            if sim.t - last < 1.0 {
                continue;
            }
            last = sim.t;
            hist.resize(sim.folk.len(), Vec::new());
            for p in &sim.folk {
                let h = &mut hist[p.id];
                let q = p.mover.position;
                h.push((sim.t, q));
                h.retain(|(t, _)| sim.t - t <= 30.5);
                if p.dead || p.down || p.away || p.prison.is_some() || p.carried_by.is_some() || p.player {
                    continue;
                }
                let Some(goal) = p.pathing.goal else { continue };
                if (goal[0] - q[0]).hypot(goal[2] - q[2]) < 2.0 || h.first().is_none_or(|(t, _)| sim.t - t < 29.5) {
                    continue;
                }
                let moved = h.iter().map(|(_, a)| (a[0] - q[0]).hypot(a[2] - q[2])).fold(0.0f32, f32::max);
                if moved < 1.0 {
                    let e = stuck.entry(p.id).or_insert((0.0, p.mover.position_units(), String::new()));
                    e.0 += 1.0;
                    e.2 = format!("goal {:.0},{:.0} ({:.0} m away), task {:?}", goal[0] * 10.0, goal[2] * 10.0, (goal[0] - q[0]).hypot(goal[2] - q[2]), p.ai.current.as_ref().map(|c| c.task));
                }
            }
        }
        for (id, (secs, at, d)) in stuck {
            rows.push((format!("{seconds:.0}s"), "stuck", id, at, secs + 30.0, d));
        }
        check(&sim, &format!("{seconds:.0}s"), &mut terrain, &mut rows);
        // items: on the ground and in containers
        for g in &sim.ground {
            let gh = terrain.height_at(g.at[0], g.at[2]).unwrap_or(0.0);
            let inside = kenshi_world::interior::building_at(&sim.inner, g.at).is_some();
            if g.at[1] < gh - 5.0 && !inside {
                rows.push(("items".into(), "item_under_terrain", usize::MAX, g.at, gh - g.at[1], g.item.name.clone()));
            }
            let m = g.at.map(|v| v / 10.0);
            let off = sim.nav.closest_point(m, 5.0).map_or(50.0, |(_, c)| (c[0] - m[0]).hypot(c[2] - m[2]) * 10.0);
            if off > 20.0 {
                rows.push(("items".into(), "item_off_navmesh", usize::MAX, g.at, off, g.item.name.clone()));
            }
        }
        for b in sim.boxes.iter().filter(|b| !b.gone) {
            for sec in &b.inventory.sections {
                for it in sec.items.iter().map(|p| &p.item) {
                    let most = sec.stack_of(it).max(1);
                    let bad = if sim.data.get(&it.record).is_none() {
                        Some("no record".to_string())
                    } else if it.quantity == 0 {
                        Some("stack of 0".to_string())
                    } else if it.quantity > most {
                        Some(format!("stack of {} over the section's {most}", it.quantity))
                    } else {
                        None
                    };
                    if let Some(why) = bad {
                        rows.push(("items".into(), "container_contents", usize::MAX, b.at.position, it.quantity as f32, format!("{} in {}: {why}", it.name, b.at.name)));
                    }
                }
            }
        }
        let name = |sim: &kenshi_game::sim::Sim, id: usize| if id == usize::MAX { (String::new(), String::new()) } else {
            let p = &sim.folk[id];
            (p.name.clone(), p.faction.as_deref().and_then(|f| sim.data.get(f)).map_or(String::new(), |r| r.name.clone()))
        };
        let mut per: BTreeMap<&str, usize> = BTreeMap::new();
        for (when, c, id, at, v, d) in &rows {
            let (n, fac) = name(&sim, *id);
            *per.entry(c).or_default() += 1;
            *totals.entry(c).or_default() += 1;
            writeln!(w, "{}.{}\t{place}\t{when}\t{c}\t{}\t{n}\t{fac}\t{:.0}\t{:.0}\t{:.0}\t{v:.1}\t{d}", zone.0, zone.1, if *id == usize::MAX { "-".to_string() } else { id.to_string() }, at[0], at[1], at[2]).unwrap();
        }
        let alive = sim.folk.iter().filter(|p| !p.dead && !p.away).count();
        let line = format!("{}.{} {place}: {alive} people, {} ground items, {} containers; {per:?}", zone.0, zone.1, sim.ground.len(), sim.boxes.len());
        eprintln!("[{}/{} {:.0} s] {line}", zi + 1, zones.len(), started.elapsed().as_secs_f32());
        summary.push(line);
        w.flush().unwrap();
    }
    let mut s = std::fs::OpenOptions::new().create(true).append(true).open(out.join("summary.txt")).unwrap();
    writeln!(s, "people pass: {} town zones, {seconds:.0} s each; totals {totals:?}", zones.len()).unwrap();
    for l in summary {
        writeln!(s, "  {l}").unwrap();
    }
}
