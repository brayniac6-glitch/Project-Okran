//! (testing) Everyone's gate code and where they stand after a few seconds:
//! `cargo run --release -p kenshi-game --example area_diag -- <install> X Y [seconds] [code]`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let secs: f32 = a.get(3).map_or(5.0, |s| s.parse().unwrap());
    let only: Option<i32> = a.get(4).map(|s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string(), "player:1".to_string()]);
    sim.no_spawns();
    while sim.t < secs {
        sim.step();
    }
    if let Ok(v) = std::env::var("PROBE") {
        let v: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
        let q = [v[0] * 0.1, v[1] * 0.1, v[2] * 0.1];
        println!("probe {q:?}: vertical {:?}", sim.nav.vertical_face(q, 500.0));
        for r in [1.0f32, 2.0, 4.0, 8.0] {
            let c = sim.nav.closest_point(q, r);
            println!("  closest within {r} m: {:?} kind {:?}", c, c.map(|(f, _)| sim.nav.face(f).kind));
        }
        println!("  terrain {:?}", sim.terrain.height_at(v[0], v[2]).ok());
        let ray = sim.nav.raycast([q[0], q[1] + 3.0, q[2]], [0.0, -1.0, 0.0], 500.0, &|_| true);
        println!("  raycast down from 3 m up: {ray:?}");
        // the faces with a vertex within 5 m (xz) of the probe
        let mut uids: Vec<i64> = sim.nav.sections.keys().copied().collect();
        uids.sort();
        for uid in uids {
            let sec = &sim.nav.sections[&uid];
            for (k, f) in sec.faces.iter().enumerate() {
                let vs: Vec<[f32; 3]> = (f.start_edge..f.start_edge + f.num_edges).map(|e| sec.vertices[sec.edges[e as usize].a as usize]).collect();
                if vs.iter().any(|v| (v[0] - q[0]).hypot(v[2] - q[2]) < 4.0) {
                    let opp: Vec<i32> = (f.start_edge..f.start_edge + f.num_edges).map(|e| sec.edges[e as usize].opposite_face).collect();
                    let linked: Vec<bool> = (f.start_edge..f.start_edge + f.num_edges).map(|e| sec.links.contains_key(&e)).collect();
                    println!("  face {uid}:{k} kind {} verts {:?} opp {opp:?} linked {linked:?}", f.kind, vs.iter().map(|v| [(v[0] * 10.0) as i32, (v[1] * 10.0) as i32, (v[2] * 10.0) as i32]).collect::<Vec<_>>());
                }
            }
        }
    }
    for p in &sim.folk {
        if only.is_some_and(|c| c != p.area) {
            continue;
        }
        let at = p.mover.position;
        let v = sim.nav.vertical_face(at, 500.0);
        println!(
            "{} at {:?} area {} inside {:?} code_at {} vertical {:?} player {}",
            p.id,
            p.mover.position_units().map(|v| v as i32),
            p.area,
            p.inside,
            sim.nav.code_at(at),
            v.map(|(f, y)| (f, (y * 10.0) as i32, sim.nav.face(f).kind)),
            p.player
        );
    }
}
