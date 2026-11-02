//! (testing) One path request on a loaded zone (headless):
//! `cargo run --release -p kenshi-game --example pair_probe -- <install> X Y sx sy sz gx gy gz [radius]`
//! (start and goal in metres, world units x 0.1). PROBE_AT=1: the start's tile, the faces under it,
//! the nearest point of the mesh and isStuck (F032186) there.
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let f: Vec<f32> = a[3..9].iter().map(|s| s.parse().unwrap()).collect();
    let radius: f32 = a.get(9).map_or(0.4, |s| s.parse().unwrap());
    let sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    if let Ok(v) = std::env::var("PROBE_FACE") {
        // each edge of a face: its ends, what lies across, the clearances of the stretch from
        // both sides, and every pair's clearance
        let q: Vec<i64> = v.split(',').map(|s| s.parse().unwrap()).collect();
        let fr = kenshi_world::navmesh::FaceRef { section: q[0], face: q[1] as u32 };
        let face = *sim.nav.face(fr);
        let es: Vec<u32> = (face.start_edge..face.start_edge + face.num_edges).collect();
        println!("face {fr:?} kind {}", face.kind);
        for &e in &es {
            for (g, (pa, pb)) in sim.nav.across(fr, e) {
                let c = sim.nav.clearance(fr, e, g, pa, pb, radius);
                println!("  edge {e} {:?}-{:?} into {:?} k{} clear {:.3} at {:.2}", pa.map(|v| (v * 100.0).round() / 100.0), pb.map(|v| (v * 100.0).round() / 100.0), (g.section, g.face), sim.nav.face(g).kind, c.most, c.interp);
            }
            if sim.nav.across(fr, e).is_empty() {
                println!("  edge {e} wall");
            }
        }
        for &i in &es {
            for &j in &es {
                if i < j {
                    println!("  pair {i}-{j} {:.3}", sim.nav.edge_pair_clearance(fr, i, j, radius));
                }
            }
        }
    }
    if std::env::var("PROBE_AT").is_ok() {
        // the start: its tile, the faces under it (x, z) in every section, and the closest
        // points round it
        let p = [f[0], f[1], f[2]];
        let t = kenshi_world::navmesh::tile_of(p);
        let mut tiles: Vec<_> = sim.nav.tiles.iter().copied().collect();
        tiles.sort();
        println!("start tile {t:?} loaded {} (tiles {tiles:?})", sim.nav.tiles.contains(&t));
        println!("vertical_face 500: {:?}", sim.nav.vertical_face(p, 500.0));
        for r in [1.0f32, 2.0, 5.0, 10.0, 30.0, 100.0] {
            if let Some((g, q)) = sim.nav.closest_point(p, r) {
                let face = sim.nav.face(g);
                println!("closest within {r}: {:?} kind {} cut {} at {:?} d {:.2}", (g.section, g.face), face.kind, sim.nav.face_cut(g), q, kenshi_world::navmesh::distance(p, q));
                break;
            }
        }
        let mut under = 0;
        let mut secs: Vec<i64> = sim.nav.sections.keys().copied().collect();
        secs.sort();
        for sec in secs {
            let s = &sim.nav.sections[&sec];
            for fi in 0..s.faces.len() as u32 {
                let g = kenshi_world::navmesh::FaceRef { section: sec, face: fi };
                if sim.nav.is_over(g, p) {
                    under += 1;
                    println!("  over face {:?} kind {} cut {} y {:.2}", (sec, fi), s.faces[fi as usize].kind, sim.nav.face_cut(g), sim.nav.height_on(g, p));
                }
            }
        }
        println!("faces over the start (x, z), all sections: {under}");
        println!("stuck(r, 10): {}", sim.nav.stuck(p, radius, 10.0));
    }
    let r = sim.nav.find_path([f[0], f[1], f[2]], [f[3], f[4], f[5]], radius, 1.0);
    match r {
        kenshi_world::navmesh::PathResult::Found(p) => {
            // each face crossed: the pair (edge in, edge out) and its clearance
            let es = &p.follow.edges;
            for k in 0..es.len().saturating_sub(1) {
                let (cur, nxt) = (&es[k], &es[k + 1]);
                let face = *sim.nav.face(cur.face);
                let fin = (face.start_edge..face.start_edge + face.num_edges).find(|&e| sim.nav.across(cur.face, e).iter().any(|(g, _)| *g == cur.from));
                if let Some(fin) = fin {
                    let c = sim.nav.edge_pair_clearance(cur.face, fin, nxt.edge, radius);
                    println!("  via {:?} {fin}->{} pair {c:.3}{}", (cur.face.section, cur.face.face), nxt.edge, if c < radius { "  <<<" } else { "" });
                }
            }
            println!("found {} points: {:?}", p.points.len(), p.points.iter().map(|q| q.map(|v| (v * 10.0).round() / 10.0)).collect::<Vec<_>>());
        }
        other => println!("{:?}", std::mem::discriminant(&other)),
    }
}
