//! (testing) Bonedogs and a severed limb (crate::mouth): the residents nearest the player's
//! people become the animal given (at `growth`), their own jobs dropped, and a severed limb is
//! laid by the first. Prints each dog's plan as it changes and the mouth's events
//! (KENSHI_MOUTH_DEBUG):
//! `cargo run --release -p kenshi-game --example limb_play -- <install> X Y "<animal>" [growth] [seconds] [dogs] [lx lz]`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let growth: f32 = a.get(4).map_or(0.5, |s| s.parse().unwrap());
    let seconds: f32 = a.get(5).map_or(120.0, |s| s.parse().unwrap());
    let n: usize = a.get(6).map_or(3, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    let animal = sim
        .data
        .records
        .values()
        .find(|r| r.name == a[3] && r.item_type() == Some(kenshi_data::ItemType::AnimalCharacter))
        .map(|r| r.string_id.clone())
        .expect("animal");
    let player = sim.folk.iter().find(|p| p.player).map(|p| p.id).expect("player");
    let at = sim.folk[player].mover.position_units();
    let mut near: Vec<usize> = (0..sim.folk.len()).filter(|&i| !sim.folk[i].player && !sim.folk[i].down && sim.folk[i].race.is_none() && sim.folk[i].inside.is_none()).collect();
    let d = |s: &Sim, i: usize| {
        let q = s.folk[i].mover.position_units();
        (q[0] - at[0]).hypot(q[2] - at[2])
    };
    near.sort_by(|&x, &y| d(&sim, x).total_cmp(&d(&sim, y)));
    // the one nearest the player's, then those nearest it
    let first = near[0];
    let f0 = sim.folk[first].mover.position_units();
    let d0 = |s: &Sim, i: usize| {
        let q = s.folk[i].mover.position_units();
        (q[0] - f0[0]).hypot(q[2] - f0[2])
    };
    near.sort_by(|&x, &y| d0(&sim, x).total_cmp(&d0(&sim, y)));
    let dogs: Vec<usize> = near.into_iter().take(n).collect();
    for &id in &dogs {
        sim.folk[id].age = growth;
        sim.make_animal(id, &animal);
        sim.folk[id].ai.jobs = Default::default();
        sim.folk[id].ai.queue.clear();
        sim.folk[id].ai.current = None;
        sim.folk[id].home = None;
    }
    // a severed limb by the first dog
    let limb = sim
        .data
        .records
        .values()
        .filter(|r| r.ints.get("item function").copied() == Some(17))
        .map(|r| r.string_id.clone())
        .min()
        .expect("a severed limb");
    let rec = sim.data.get(&limb).expect("limb").clone();
    // (by the first dog, or at units `lx lz`)
    let mut at0 = sim.folk[dogs[0]].mover.position_units();
    match (a.get(7).and_then(|v| v.parse::<f32>().ok()), a.get(8).and_then(|v| v.parse::<f32>().ok())) {
        (Some(x), Some(z)) => at0 = [x, at0[1], z],
        _ => at0[0] += 20.0,
    }
    sim.next_ground += 1;
    let gid = sim.next_ground;
    sim.ground.push(kenshi_game::loot::GroundItem { id: gid, item: kenshi_char::inventory::Item::from_record(&rec, 1), at: at0, yaw: 0.0 });
    // (testing) each dog faces the limb, so they see one another about it
    for &id in &dogs {
        let q = sim.folk[id].mover.position_units();
        let (dx, dz) = (at0[0] - q[0], at0[2] - q[2]);
        let l = dx.hypot(dz).max(1e-3);
        sim.folk[id].facing = [dx / l, 0.0, dz / l];
    }
    println!("dogs {dogs:?} ({}, maturity {:.2}); limb {} ({}) as ground item {gid} at {:?}", a[3], sim.arena.f[dogs[0]].body.maturity, rec.name, limb, at0.map(|v| v.round()));
    if let Some(r) = sim.folk[dogs[0]].race.clone().and_then(|r| sim.data.get(&r).cloned()) {
        let g: Vec<(u16, u8, f32, i32)> = kenshi_ai::package::record_goals(&sim.data, &r).iter().map(|g| (g.task, g.classification, g.priority, g.targeting)).collect();
        println!("race {} goals (task, classification, priority, targeting): {g:?}", r.name);
    }
    let mut last: Vec<String> = vec![String::new(); dogs.len()];
    let mut chosen = std::collections::BTreeSet::new();
    while sim.t < seconds {
        sim.step();
        for (k, &id) in dogs.iter().enumerate() {
            let p = &sim.folk[id];
            let goal = p.ai.current.as_ref().map(|g| (g.task, g.target));
            if let Some((t, _)) = goal {
                chosen.insert(t);
            }
            let s = format!("goal {goal:?} steps {:?} mouth {:?}", p.ai.queue.iter().map(|q| (q.task, q.target)).collect::<Vec<_>>(), p.mouth.as_ref().map(|i| i.name.clone()));
            if s != last[k] {
                let q = p.mover.position_units();
                println!("t {:.1} dog {id} at {:?}: {s}", sim.t, q.map(|v| v.round()));
                last[k] = s;
            }
        }
    }
    println!("goals chosen: {chosen:?}");
}
