//! (testing) Which local axis a zone's linked walls run along: each "links together" piece's
//! nearest piece of the same record, the offset between them in the first's own frame:
//! `cargo run --release -p kenshi-game --example wall_axes -- <install> X Y`
use bevy::math::{Quat, Vec3};
use kenshi_game::sim::Sim;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &[]);
    sim.no_spawns();
    let walls: Vec<usize> = (0..sim.placed.len())
        .filter(|&k| sim.data.get(&sim.placed[k].building).is_some_and(|r| r.bools.get("links together").copied().unwrap_or(false)))
        .collect();
    for &k in walls.iter() {
        let p = &sim.placed[k];
        let r = sim.data.get(&p.building).unwrap();
        let [w, x, y, z] = p.rotation;
        let q = Quat::from_xyzw(x, y, z, w);
        let me = Vec3::from(p.position);
        let near = walls.iter().filter(|&&j| j != k && sim.placed[j].building == p.building).map(|&j| Vec3::from(sim.placed[j].position)).min_by(|a, b| (*a - me).length().total_cmp(&(*b - me).length()));
        if r.bools.get("is wall gate").copied().unwrap_or(false) {
            let mut others: Vec<(f32, Vec3, Vec3, String)> = walls.iter().filter(|&&j| j != k).map(|&j| {
                let o = &sim.placed[j];
                let [w2, x2, y2, z2] = o.rotation;
                let q2 = Quat::from_xyzw(x2, y2, z2, w2);
                let at = Vec3::from(o.position);
                ((at - me).length(), q.inverse() * (at - me), q.inverse() * (q2 * Vec3::Z), sim.data.get(&o.building).map_or(String::new(), |r| r.name.clone()))
            }).collect();
            others.sort_by(|a, b| a.0.total_cmp(&b.0));
            for o in others.iter().take(3) {
                println!("GATE {} : {} at local {:?}, its z {:?}", r.name, o.3, o.1.to_array().map(|v| v as i32), o.2.to_array().map(|v| (v * 100.0) as i32));
            }
        }
        if let Some(o) = near {
            let local = q.inverse() * (o - me);
            println!("{} link {:?} x{:?}: nearest same at local {:?}", r.name, r.floats.get("link length"), r.floats.get("scale"), local.to_array().map(|v| v as i32));
        }
    }
}
