//! (testing) The ruins of a zone: each destroyed placement's building, its layouts, and what
//! it draws (parts, interior parts, furniture of its instances and layouts, lights).
//! `ruin_dump <install> X Y [all]` (all: the standing buildings too).
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let all = a.get(3).is_some_and(|s| s == "all");
    let sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    let layouts = kenshi_world::nodes::Layouts::load(Path::new(&a[0]));
    let data = &sim.data;
    if a.get(3).is_some_and(|s| s == "scan") {
        // the parts with parts of their own that draw nothing (F037850 hangs those children on
        // the building's node, not theirs), intact and in ruins, with an offset that matters
        let mut recs: Vec<&kenshi_data::GameData> = data.of_type(kenshi_data::ItemType::Building).collect();
        recs.sort_by(|x, y| x.string_id.cmp(&y.string_id));
        for b in recs {
            for destroyed in [false, true] {
                let mut stack: Vec<(&kenshi_data::GameData, u32)> = b.refs("parts").iter().chain(b.refs("interior")).filter_map(|(s, _)| data.get(s)).map(|p| (p, 0)).collect();
                while let Some((p, depth)) = stack.pop() {
                    let kids: Vec<&kenshi_data::GameData> = p.refs("parts").iter().filter_map(|(s, _)| data.get(s)).collect();
                    let f = |k: &str| p.floats.get(k).copied().unwrap_or(0.0);
                    let off = (f("offset X"), f("offset Y"), f("offset Z"));
                    let swivel = p.ints.get("rotation function").copied().unwrap_or(0);
                    if !kids.is_empty() && kenshi_render::zone::part_mesh(p, destroyed).is_none() {
                        println!("{} ({}) destroyed {destroyed}: part {:?} depth {depth} offset {off:?} rotation fn {swivel} kids {:?}", b.name, b.string_id, p.name, kids.iter().map(|k| k.name.as_str()).collect::<Vec<_>>());
                    }
                    if depth < 8 {
                        stack.extend(kids.into_iter().map(|k| (k, depth + 1)));
                    }
                }
            }
        }
        return;
    }
    for (k, p) in sim.placed.iter().enumerate().filter(|(_, p)| all || p.destroyed) {
        let Some(b) = data.get(&p.building) else { continue };
        let parts = kenshi_render::zone::part_meshes_placed(data, b, p.destroyed);
        let inner = kenshi_render::zone::interior_meshes(data, b, &layouts, p);
        let lights = kenshi_render::zone::placed_lights_inside(data, b, Some((&layouts, p)));
        println!(
            "{k} {:?} ({}) destroyed {} inside {} at {:?}: interior {:?} exterior {:?}; {} parts, {} interior/furniture meshes, {} lights, {} instances",
            b.name, b.string_id, p.destroyed, p.inside, p.position.map(|v| v as i32), p.interior, p.exterior, parts.len(), inner.len(), lights.len(), b.instances.len()
        );
        for pp in &parts {
            let r = pp.record;
            println!(
                "   part {:?} floor {:?} stairs {:?} mesh {} (phs {:?} destroyed {:?}) at {:?}",
                r.name, r.ints.get("building floor"), r.bools.get("is stairs"), pp.mesh, r.files.get("phs or mesh"), r.files.get("destroyed mesh"), pp.local.translation
            );
        }
        for m in &inner {
            println!("   inner {} interior {} content {} at {:?}", m.0, m.3, m.6, m.2.translation);
        }
        let walk_all = |r: &kenshi_data::GameData, key: &str| -> Vec<String> {
            r.refs(key).iter().filter_map(|(s, _)| data.get(s)).map(|c| format!("{:?} f{:?} st{:?} phs {:?} dm {:?} parts {}", c.name, c.ints.get("building floor"), c.bools.get("is stairs"), c.files.get("phs or mesh"), c.files.get("destroyed mesh"), c.refs("parts").len())).collect()
        };
        for s in walk_all(b, "parts") {
            println!("   rec part {s}");
        }
        for s in walk_all(b, "interior") {
            println!("   rec interior {s}");
        }
        for i in &b.instances {
            let t = data.get(&i.target);
            println!("   instance {:?} {:?}", t.map(|t| t.name.as_str()), t.and_then(|t| t.item_type()));
        }
        for name in p.interior.iter().chain(&p.exterior) {
            for i in layouts.for_building(data, &p.building, name) {
                println!("   layout {name}: {:?}", data.get(&i.target).map(|t| t.name.as_str()));
            }
        }
    }
}
