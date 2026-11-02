//! (testing) A piece of furniture's gate code and the face under it:
//! `cargo run --release -p kenshi-game --example furn_code -- <install> X Y furniture...`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    if std::env::var("FURN_CUT").is_ok() {
        let root = Path::new(&a[0]);
        let res = kenshi_io::resources::Resources::index(root);
        let mut next = 1_000_000;
        let (n, freed) = kenshi_game::furniture_cut::cut_furniture(&mut sim, &res, root, &mut next, false);
        println!("furniture cut: {n} pieces, {freed} held by the tiles");
    }
    for _ in 0..3 {
        sim.step();
    }
    let m = kenshi_world::navmesh::METRES;
    for k in a[3..].iter().map(|s| s.parse::<usize>().unwrap()) {
        let f = &sim.furn[k];
        let p = f.position.map(|v| v * m);
        let v = sim.nav.vertical_face(p, 500.0);
        let kind = v.map(|(g, _)| sim.nav.face(g).kind);
        let near = sim.nav.closest_point(p, 4.0);
        let nk = near.map(|(g, _)| sim.nav.face(g).kind);
        let inner = sim.nav.closest_in_box(p, 4.0, &|g| g.section <= 0xffff && sim.nav.face(g).kind != 5);
        if let Some((g, q)) = inner {
            let w = sim.gate_codes.width;
            for who in [10i32, 11].iter().filter_map(|&c| sim.folk.iter().position(|p| p.area == c)) {
                let me = sim.folk[who].mover.position;
                println!("  from {who} (code {}): reach width {w}: {}, width 0: {}, face code {}", sim.folk[who].area, sim.nav.gate_reach(me, q, w * 0.5), sim.nav.gate_reach(me, q, 0.0), sim.nav.code_at(q));
            }
            let _ = g;
            if let Some(who) = sim.folk.iter().position(|p| p.area == 10) {
                if let kenshi_world::navmesh::PathResult::Found(fp) = sim.nav.find_path(sim.folk[who].mover.position, q, 0.0, 1.0) {
                    for e in &fp.follow.edges {
                        let c = sim.nav.clearance(e.from, e.edge, e.face, e.a, e.b, 0.4);
                        if c.most < 0.4 {
                            println!("  narrow edge {:?} -> {:?}: {:?} {:?} most {:.2} kinds {} {}", e.from, e.face, e.a, e.b, c.most, sim.nav.face(e.from).kind, sim.nav.face(e.face).kind);
                        }
                    }
                }
            }
        }
        let pl = f.placement;
        println!("  placement {pl}: {} at {:?}, building code {:?}, code there {}", sim.placed[pl].building, sim.placed_at.get(pl), sim.building_codes.get(pl), sim.placed_at.get(pl).map_or(-9, |q| sim.nav.code_at(q.map(|v| v * m))));
        println!("  ground in the 4 m box: {inner:?} kind {:?}", inner.map(|(g, _)| sim.nav.face(g).kind));
        println!(
            "furniture {k} {} ({}) at {:?} placement {:?}: code {} ; vertical {v:?} kind {kind:?}; closest {near:?} kind {nk:?}; facts {:?} {:?}",
            f.name,
            f.record,
            f.position.map(|v| v as i32),
            f.placement,
            sim.nav.code_at(p),
            sim.door_facts.furn_bld.get(k),
            sim.door_facts.furn_codes.get(k)
        );
    }
}
