//! Picking up a ground item (headless): the player's first person ordered to pick up item N
//! (or the nearest one to them), traced each second until it is in their inventory:
//! `cargo run --release -p kenshi-game --example pick_trip -- <install> X Y [item id] [seconds] [order at s]`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let want: Option<u64> = a.get(3).and_then(|s| s.parse().ok()).filter(|&v| v != 0);
    let secs: f32 = a.get(4).map_or(30.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:3".to_string()]);
    sim.no_spawns();
    // the zone's furniture cut out of the navmesh, as the game does (kenshi_game::furniture_cut)
    {
        let root = Path::new(&a[0]);
        let res = kenshi_io::resources::Resources::index(root);
        let mut next = 1_000_000;
        let (n, freed) = kenshi_game::furniture_cut::cut_furniture(&mut sim, &res, root, &mut next, false);
        println!("furniture cut: {n} pieces, {freed} held by the tiles");
    }
    // the item spots fill each second
    let at: f32 = a.get(5).map_or(3.0, |s| s.parse().unwrap());
    while sim.t < at {
        sim.step();
    }
    // (testing) PICK_FROM=x,y,z: the first of the squad put there (units) before the order
    if let Ok(v) = std::env::var("PICK_FROM") {
        let v: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
        let i = sim.folk.iter().position(|p| p.player && p.race.is_none()).unwrap();
        sim.folk[i].mover.position = [v[0] * 0.1, v[1] * 0.1, v[2] * 0.1];
        sim.step();
    }
    let squad: Vec<usize> = sim.folk.iter().filter(|p| p.player && p.race.is_none()).map(|p| p.id).collect();
    let who = squad[0];
    let me = sim.folk[who].mover.position_units();
    println!("squad {squad:?}; {who} at {:?}", me.map(|v| v as i32));
    for g in &sim.ground {
        let d = (g.at[0] - me[0]).hypot(g.at[2] - me[2]);
        if d < 1500.0 {
            println!("  item {} {} at {:?} ({d:.0} away)", g.id, g.item.name, g.at.map(|v| v as i32));
        }
    }
    let id = want.or_else(|| {
        sim.ground
            .iter()
            .min_by(|x, y| {
                let dx = (x.at[0] - me[0]).hypot(x.at[2] - me[2]);
                let dy = (y.at[0] - me[0]).hypot(y.at[2] - me[2]);
                dx.total_cmp(&dy)
            })
            .map(|g| g.id)
    });
    let Some(id) = id else {
        println!("no item");
        return;
    };
    let g = sim.ground.iter().find(|g| g.id == id).unwrap();
    println!("order {squad:?} to pick up {} {} at {:?}", id, g.item.name, g.at.map(|v| v as i32));
    sim.order_pick_item(&squad, id);
    let start = sim.t;
    let mut next = start;
    while sim.t < start + secs {
        sim.step();
        let gone = !sim.ground.iter().any(|g| g.id == id);
        if sim.t >= next || gone {
            next += 1.0;
            for &i in &squad {
                let p = &sim.folk[i];
                if p.fetch.is_some() || i == who {
                    let me = p.mover.position_units();
                    for o in sim.folk.iter().filter(|o| o.id != i && (o.mover.position_units()[0] - me[0]).hypot(o.mover.position_units()[2] - me[2]) < 40.0) {
                        println!("    near: {} at {:?}", o.id, o.mover.position_units().map(|v| v as i32));
                    }
                    if let Some(f) = &p.pathing.follow {
                        let e = f.path.edges.get(f.path.next);
                        println!("    edge {} of {}: {:?} off {:.2}", f.path.next, f.path.edges.len(), e.map(|e| (e.a.map(|v| (v * 10.0) as i32), e.b.map(|v| (v * 10.0) as i32), e.face, e.from)), f.off_corridor);
                    }
                    println!("t {:5.1} {i} at {:?} fetch {:?}; goal {:?} following {} failed {} arrived {} face {:?}", sim.t - start, p.mover.position_units().map(|v| v as i32), p.fetch, p.pathing.goal.map(|g| g.map(|v| (v * 10.0) as i32)), p.pathing.follow.is_some(), p.pathing.failed, p.mover.arrived, p.pathing.face);
                }
            }
        }
        if gone {
            println!("gone from the ground after {:.1} s", sim.t - start);
            for m in &sim.messages {
                println!("  message: {m}");
            }
            return;
        }
    }
    println!("never picked up in {secs} s");
    for m in &sim.messages {
        println!("  message: {m}");
    }
}
