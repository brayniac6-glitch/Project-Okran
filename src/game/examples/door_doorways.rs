//! Each door of a zone against its navmesh doorway: the door's centre (its collision box,
//! F029383) and the nearest doorway face (data 4 or 5) of the navmesh, how far apart on the
//! ground and in height, and the door's gate codes:
//! `cargo run --release -p kenshi-game --example door_doorways -- <install> X Y [building name]`
use kenshi_game::sim::Sim;
use kenshi_world::navmesh::METRES;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let only = a.get(3).cloned();
    let mut sim = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    for _ in 0..2 {
        sim.step();
    }
    // the doorway faces' centres (units)
    let mut ways: Vec<[f32; 3]> = Vec::new();
    let mut uids: Vec<i64> = sim.nav.sections.keys().copied().collect();
    uids.sort();
    for uid in uids {
        let s = &sim.nav.sections[&uid];
        for (k, f) in s.faces.iter().enumerate() {
            let low = if f.kind < 0 { -1 } else { f.kind & 0xf };
            if low != 4 && low != 5 {
                continue;
            }
            let c: Vec<[f32; 3]> = s.corners(k as u32).collect();
            let n = c.len() as f32;
            let m = c.iter().fold([0.0; 3], |m, v| [m[0] + v[0] / n, m[1] + v[1] / n, m[2] + v[2] / n]);
            ways.push(m.map(|v| v / METRES));
        }
    }
    let mut worst: f32 = 0.0;
    let mut n = 0;
    for (d, s) in sim.door_states.iter().enumerate() {
        let name = sim.data.get(&s.door.building).map_or(s.door.building.clone(), |r| r.name.clone());
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str()) && !s.door.building.contains(o.as_str())) {
            continue;
        }
        let c = s.door.centre;
        let near = ways
            .iter()
            .map(|w| ((w[0] - c[0]).hypot(w[2] - c[2]), w[1] - c[1]))
            .filter(|(_, dy)| dy.abs() < 60.0)
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let codes = sim.door_codes.get(d).copied();
        println!(
            "door {d}: {} #{} placement {} centre {:?} nearest doorway {:?} codes {:?}",
            name,
            s.door.index,
            s.door.placement,
            c.map(|v| v.round()),
            near.map(|(l, dy)| (format!("{l:.1}"), format!("{dy:.1}"))),
            codes
        );
        if let Some((l, _)) = near {
            worst = worst.max(l);
        }
        n += 1;
    }
    println!("{n} doors, farthest from a doorway {worst:.1}");
}
