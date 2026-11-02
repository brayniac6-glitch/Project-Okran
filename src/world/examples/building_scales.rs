//! Buildings whose record has a "scale" other than 1 (F022800; F037846 scales each part's offsets
//! and mesh by it): each type with what it holds (nested parts, doors, interior, instances) and
//! how many are placed, then (with `near`) the placed ones within 30 units of a wall:
//! `cargo run --release -p kenshi-world --example building_scales -- <install> [near]`
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let install = std::path::Path::new(&a[0]);
    let order = kenshi_io::mods::Install::new(install).game_order().unwrap();
    let data = kenshi_data::GameDataContainer::load(&order).unwrap();
    if a.get(1).is_some_and(|s| s == "offsets") {
        offsets(&data);
        return;
    }
    // (zone X Y) the zone's scaled placements and what their scale moves: furniture, nodes,
    // doors, interior masks
    if a.get(1).is_some_and(|s| s == "zone") {
        let (x, y): (i32, i32) = (a[2].parse().unwrap(), a[3].parse().unwrap());
        let z = kenshi_world::read_zone(install, x, y).unwrap();
        let ps = kenshi_world::placements(&z);
        let mut n: BTreeMap<String, usize> = BTreeMap::new();
        for p in &ps {
            if let Some(b) = data.get(&p.building) && (kenshi_world::building_scale(b) - 1.0).abs() > 1e-4 {
                *n.entry(format!("{} (scale {})", b.name, kenshi_world::building_scale(b))).or_default() += 1;
            }
        }
        println!("scaled placements {n:?}");
        let res = kenshi_io::resources::Resources::index(install);
        let layouts = kenshi_world::nodes::Layouts::load(install);
        let scaled = |pi: usize| data.get(&ps[pi].building).is_some_and(|b| (kenshi_world::building_scale(b) - 1.0).abs() > 1e-4);
        for f in kenshi_world::furniture::furniture(&data, &layouts, &ps).iter().filter(|f| scaled(f.placement)) {
            println!("furniture {} in {} at {:?}", f.name, ps[f.placement].building, f.position.map(|v| v.round()));
        }
        for f in kenshi_world::nodes::nodes(&data, &layouts, &ps).iter().filter(|f| scaled(f.placement)) {
            println!("node {} of {} at {:?}", f.kind, f.building, f.position.map(|v| v.round()));
        }
        for d in kenshi_world::interior::doors(&data, &res, &ps).iter().filter(|d| scaled(d.placement)) {
            println!("door {} #{} of {} centre {:?}", d.placement, d.index, d.building, d.centre.map(|v| v.round()));
        }
        for i in kenshi_world::interior::interiors(&data, &res, &ps).iter().filter(|i| scaled(i.placement)) {
            println!("interior of {} lo {:?} hi {:?}", ps[i.placement].building, i.lo.map(|v| v.round()), i.hi.map(|v| v.round()));
        }
        return;
    }
    let scale = |b: &kenshi_data::GameData| b.floats.get("scale").copied().unwrap_or(1.0);
    let mut placed: BTreeMap<String, usize> = BTreeMap::new();
    let mut near = vec![];
    for x in 0..64 {
        for y in 0..64 {
            let Some(z) = kenshi_world::read_zone(install, x, y) else { continue };
            let ps = kenshi_world::placements(&z);
            for p in &ps {
                let Some(b) = data.get(&p.building) else { continue };
                if (scale(b) - 1.0).abs() < 1e-4 {
                    continue;
                }
                *placed.entry(p.building.clone()).or_default() += 1;
                if a.get(1).is_some_and(|s| s == "near") {
                    for q in &ps {
                        let Some(w) = data.get(&q.building) else { continue };
                        let d = ((p.position[0] - q.position[0]).powi(2) + (p.position[2] - q.position[2]).powi(2)).sqrt();
                        if d < 30.0 && w.name.to_lowercase().contains("wall") {
                            near.push(format!("zone {x} {y}: {} (scale {}) at {:?} is {d:.1} from {}", b.name, scale(b), p.position, w.name));
                        }
                    }
                }
            }
        }
    }
    for b in data.of_type(kenshi_data::ItemType::Building) {
        let s = scale(b);
        if (s - 1.0).abs() < 1e-4 {
            continue;
        }
        let nested = b.refs("parts").iter().filter_map(|(sid, _)| data.get(sid)).any(|p| !p.refs("parts").is_empty());
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for i in &b.instances {
            *kinds.entry(data.get(&i.target).and_then(|t| t.item_type()).map_or("?".into(), |t| format!("{t:?}"))).or_default() += 1;
        }
        for (sid, _) in b.refs("parts") {
            if let Some(p) = data.get(sid) {
                for i in &p.instances {
                    *kinds.entry(format!("part:{}", data.get(&i.target).and_then(|t| t.item_type()).map_or("?".into(), |t| format!("{t:?}")))).or_default() += 1;
                }
            }
        }
        println!(
            "{:<28} {:<34} scale {s:<6} placed {:>3} parts {} nested {nested} doors {} interior {} instances {kinds:?}",
            b.string_id,
            b.name,
            placed.get(&b.string_id).copied().unwrap_or(0),
            b.refs("parts").len(),
            b.refs("doors").len(),
            b.refs("interior").len()
        );
    }
    for n in near {
        println!("{n}");
    }
}

/// (offsets) door, interior and nested parts with offsets, and part records with "is for
/// position marker"
#[allow(dead_code)]
pub fn offsets(data: &kenshi_data::GameDataContainer) {
    let off = |p: &kenshi_data::GameData| ["offset X", "offset Y", "offset Z"].map(|k| p.floats.get(k).copied().unwrap_or(0.0));
    let mut n = [0usize; 4];
    for b in data.of_type(kenshi_data::ItemType::Building) {
        for (sid, _) in b.refs("interior") {
            if let Some(r) = data.get(sid) {
                if off(r) != [0.0; 3] { n[0] += 1; if n[0] < 4 { println!("interior offset {} {} {:?}", b.name, r.name, off(r)); } }
                for (s2, _) in r.refs("parts") { if let Some(q) = data.get(s2) { n[3] += 1; if (b.floats.get("scale").copied().unwrap_or(1.0) - 1.0).abs() > 1e-4 { println!("scaled interior sub-part {} {} {:?}", b.name, q.name, off(q)); } } }
            }
        }
        for (sid, _) in b.refs("doors") {
            if let Some(d) = data.get(sid) {
                if (d.floats.get("scale").copied().unwrap_or(1.0) - 1.0).abs() > 1e-4 { println!("door record scaled {} {}", b.name, d.name); }
                for (s2, _) in d.refs("parts") { if let Some(q) = data.get(s2) && off(q) != [0.0; 3] { n[1] += 1; if n[1] < 4 { println!("door part offset {} {} {:?}", b.name, q.name, off(q)); } } }
            }
        }
        for (sid, _) in b.refs("parts") {
            if let Some(q) = data.get(sid) && q.bools.get("is for position marker").copied().unwrap_or(false) { n[2] += 1; if n[2] < 80 { println!("position marker {} {} {:?} mesh {:?} parts {}", b.name, q.name, off(q), q.files.get("phs or mesh"), q.refs("parts").len()); } }
        }
    }
    println!("interior offsets {}, door part offsets {}, position markers {}, interior sub-parts {}", n[0], n[1], n[2], n[3]);
    // parts with parts of their own whose own file is no mesh (no entity: F037850 hangs their
    // parts on the building's node)
    let mut bare = 0;
    for r in data.of_type(kenshi_data::ItemType::BuildingPart) {
        let has_mesh = r.files.get("phs or mesh").is_some_and(|m| m.to_lowercase().ends_with(".mesh"));
        if !has_mesh && !r.refs("parts").is_empty() {
            bare += 1;
            if bare < 10 {
                println!("bare parent part {} {:?} children {}", r.name, r.files.get("phs or mesh"), r.refs("parts").len());
            }
        }
    }
    println!("bare parent parts {bare}");
    // what the scaled buildings' parts place (their instances)
    for b in data.of_type(kenshi_data::ItemType::Building) {
        if (b.floats.get("scale").copied().unwrap_or(1.0) - 1.0).abs() < 1e-4 {
            continue;
        }
        for (sid, _) in b.refs("parts") {
            if let Some(q) = data.get(sid) {
                for i in &q.instances {
                    if let Some(t) = data.get(&i.target) {
                        println!("scaled part instance {} / {}: {} {:?} at {:?} mesh-part {}", b.name, q.name, t.name, t.item_type(), i.position, q.files.get("phs or mesh").is_some_and(|m| m.to_lowercase().ends_with(".mesh")));
                    }
                }
            }
        }
    }
}
