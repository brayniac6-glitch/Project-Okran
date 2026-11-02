//! Two people meeting on a path (headless): each tick between `from` and `to` seconds, where
//! they stand, their velocity and path heading, and the gap between them:
//! `cargo run --release -p kenshi-game --example stair_pass -- <install> X Y <a> <b> <from> <to>`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let (ia, ib): (usize, usize) = (a[3].parse().unwrap(), a[4].parse().unwrap());
    let (from, to): (f32, f32) = (a[5].parse().unwrap(), a[6].parse().unwrap());
    let every: u64 = a.get(7).map_or(1, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    while sim.t < to {
        sim.step();
        if let Ok(v) = std::env::var("PASS_FACES") {
            // each change of the faces the two paths lead through near the given ones
            let want: Vec<u32> = v.split(',').map(|s| s.parse().unwrap()).collect();
            for p in [&sim.folk[ia], &sim.folk[ib]] {
                if let Some(f) = &p.pathing.follow {
                    let seq: Vec<String> = f.path.edges.iter().enumerate().filter(|(_, e)| want.contains(&e.face.face)).map(|(k, e)| format!("{k}:{}{}", e.face.face, if k < f.path.next { "x" } else { "" })).collect();
                    if !seq.is_empty() {
                        println!("faces t {:.2} {} next {} [{}]", sim.t, p.id, f.path.next, seq.join(" "));
                    }
                }
            }
        }
        if sim.t < from || !sim.tick.is_multiple_of(every) {
            continue;
        }
        let (pa, pb) = (&sim.folk[ia], &sim.folk[ib]);
        let gap = (pa.mover.position[0] - pb.mover.position[0]).hypot(pa.mover.position[2] - pb.mover.position[2]);
        let mut line = format!("t {:.2} gap {gap:.3}", sim.t);
        for p in [pa, pb] {
            let h = p.pathing.follow.as_ref().map(|f| {
                let mut path = f.path.clone();
                let h = path.heading(p.mover.position, p.mover.velocity, p.mover.radius, false, None);
                (h.dir, f.path.next, f.off_corridor)
            });
            line += &format!(
                " | {} at {:?} v {:?} face {:?} head {:?}",
                p.id,
                p.mover.position.map(|v| (v * 100.0).round() / 100.0),
                p.mover.velocity.map(|v| (v * 100.0).round() / 100.0),
                p.pathing.face.map(|f| (f.section, f.face)),
                h.map(|(d, n, o)| (d.map(|v| (v * 100.0).round() / 100.0), n, o))
            );
        }
        println!("{line}");
        if let Ok(out) = std::env::var("PASS_SVG") {
            // the faces within 4 m of the first one (ground plane, 3 m up or down), its walls
            // (red), both paths' edges ahead (blue / green), the two (circles)
            let c = pa.mover.position;
            let (sc, half) = (100.0f32, 4.0f32);
            let xy = |v: [f32; 3]| ((v[0] - c[0] + half) * sc, (v[2] - c[2] + half) * sc);
            let mut svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='800' height='800' style='background:white'>");
            for sec in sim.nav.sections.values() {
                for f in 0..sec.faces.len() as u32 {
                    let cs: Vec<[f32; 3]> = sec.corners(f).collect();
                    if !cs.iter().any(|q| (q[0] - c[0]).abs() < half && (q[2] - c[2]).abs() < half && (q[1] - c[1]).abs() < 3.0) {
                        continue;
                    }
                    let pts: Vec<String> = cs.iter().map(|q| { let (x, y) = xy(*q); format!("{x:.1},{y:.1}") }).collect();
                    let shade = (((cs.iter().map(|q| q[1]).sum::<f32>() / cs.len() as f32) - c[1] + 1.5) / 3.0 * 200.0).clamp(0.0, 230.0) as u8;
                    svg += &format!("<polygon points='{}' fill='rgb({shade},{shade},{shade})' fill-opacity='0.35' stroke='gray' stroke-width='0.5'/>", pts.join(" "));
                }
            }
            for (p, col) in [(pa, "blue"), (pb, "green")] {
                for &(a, b, _) in &p.pathing.walls.list {
                    let ((x1, y1), (x2, y2)) = (xy(a), xy(b));
                    svg += &format!("<line x1='{x1:.1}' y1='{y1:.1}' x2='{x2:.1}' y2='{y2:.1}' stroke='red' stroke-width='2'/>");
                }
                if let Some(f) = &p.pathing.follow {
                    for e in f.path.edges.iter().skip(f.path.next.saturating_sub(3)).take(12) {
                        let ((x1, y1), (x2, y2)) = (xy(e.a), xy(e.b));
                        svg += &format!("<line x1='{x1:.1}' y1='{y1:.1}' x2='{x2:.1}' y2='{y2:.1}' stroke='{col}' stroke-width='3' stroke-opacity='0.6'/>");
                    }
                }
                let (x, y) = xy(p.mover.position);
                svg += &format!("<circle cx='{x:.1}' cy='{y:.1}' r='{:.1}' fill='none' stroke='{col}' stroke-width='2'/>", p.mover.radius * sc);
            }
            svg += "</svg>";
            std::fs::write(&out, svg).unwrap();
        }
        if std::env::var("PASS_EDGES").is_ok() {
            for p in [pa, pb] {
                if let Some(f) = &p.pathing.follow {
                    for (k, e) in f.path.edges.iter().enumerate().skip(f.path.next.saturating_sub(2)).take(8) {
                        println!("   {} edge {k}{} a {:?} b {:?} clear {:.2}/{:.2} interp {:.2} into {:?}", p.id, if k == f.path.next { "*" } else { "" }, e.a.map(|v| (v * 100.0).round() / 100.0), e.b.map(|v| (v * 100.0).round() / 100.0), e.clear_a, e.clear_b, e.interp, (e.face.section, e.face.face));
                    }
                    println!("   {} goal {:?}", p.id, f.path.goal);
                }
            }
        }
        if let Ok(v) = std::env::var("PASS_FAN") {
            // the faces with a corner within 3 cm of x,z: corners and, per edge, what lies across
            let q: Vec<f32> = v.split(',').map(|s| s.parse().unwrap()).collect();
            let mut keys: Vec<&i64> = sim.nav.sections.keys().collect();
            keys.sort();
            for &k in keys {
                let sec = &sim.nav.sections[&k];
                for f in 0..sec.faces.len() as u32 {
                    let cs: Vec<[f32; 3]> = sec.corners(f).collect();
                    if !cs.iter().any(|c| (c[0] - q[0]).hypot(c[2] - q[1]) < 0.03) {
                        continue;
                    }
                    let fr = kenshi_world::navmesh::FaceRef { section: k, face: f };
                    let face = sec.faces[f as usize];
                    let mut line = format!("   face {k}/{f} kind {}:", face.kind);
                    for (i, e) in (face.start_edge..face.start_edge + face.num_edges).enumerate() {
                        let across: Vec<String> = sim.nav.across(fr, e).iter().map(|(g, _)| format!("{}/{}k{}", g.section, g.face, sim.nav.face(*g).kind)).collect();
                        line += &format!(" {:?}->[{}]", cs[i].map(|v| (v * 100.0).round() / 100.0), across.join(","));
                    }
                    println!("{line}");
                }
            }
        }
        if std::env::var("PASS_WALLS").is_ok() {
            for p in [pa, pb] {
                let pos = p.mover.position;
                for &(a, b, n) in &p.pathing.walls.list {
                    let ab = [b[0] - a[0], b[2] - a[2]];
                    let t = (((pos[0] - a[0]) * ab[0] + (pos[2] - a[2]) * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9)).clamp(0.0, 1.0);
                    let q = [a[0] + ab[0] * t, a[2] + ab[1] * t];
                    let d = (pos[0] - q[0]).hypot(pos[2] - q[1]);
                    if d < 1.6 {
                        println!("   {} wall {:?}-{:?} dist {d:.3} n {:?} dy {:.2}/{:.2}", p.id, [a[0], a[1], a[2]].map(|v| (v * 100.0).round() / 100.0), [b[0], b[1], b[2]].map(|v| (v * 100.0).round() / 100.0), [n[0], n[2]].map(|v| (v * 100.0).round() / 100.0), a[1] - pos[1], b[1] - pos[1]);
                    }
                }
            }
        }
    }
}
