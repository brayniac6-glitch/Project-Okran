//! The AI state flags of the held (headless): one of the zone's people put in a cage and one on
//! a prisoner post (F030719: 4 in a cage, 0x10 on furniture whose functionality "restrains
//! movement"), their flags and repertoire (F039861) as the sim plans with them, then let out:
//! `cargo run --release -p kenshi-game --example caged_flags -- <install> X Y`
use kenshi_ai::planner::Repertoire;
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    // (testing) no roaming squads or new nests: a random squad can't wander into the test
    sim.no_spawns();
    sim.step();
    let taken: Vec<usize> = sim.folk.iter().filter_map(|p| p.prison.as_ref().map(|q| q.cage)).collect();
    let holders: Vec<usize> = (0..sim.furn.len()).filter(|&k| sim.furn[k].function == kenshi_world::furniture::BF_CAGE && !taken.contains(&k)).collect();
    let kind = |sim: &Sim, k: usize| kenshi_game::state_flags::restrains_movement(&sim.data, &sim.furn[k].record);
    let cage = holders.iter().copied().find(|&k| !kind(&sim, k));
    let post = holders.iter().copied().find(|&k| kind(&sim, k));
    println!("{} free holders: cage {:?}, prisoner post {:?}", holders.len(), cage.map(|k| sim.data.get(&sim.furn[k].record).map(|r| r.name.clone())), post.map(|k| sim.data.get(&sim.furn[k].record).map(|r| r.name.clone())));
    let people: Vec<usize> = (0..sim.folk.len())
        .filter(|&i| {
            let p = &sim.folk[i];
            !p.player && !p.dead && !p.down && p.race.is_none() && p.prison.is_none() && p.carried_by.is_none()
        })
        .collect();
    let mut people = people.into_iter();
    let mut held = Vec::new();
    for (what, k) in [("cage", cage), ("prisoner post", post)] {
        let (Some(k), Some(who)) = (k, people.next()) else {
            println!("no {what} here");
            continue;
        };
        println!("{who} {:?}: flags before {:#x}", sim.folk[who].name, sim.state_flags(who));
        sim.imprison(who, k, "", true);
        held.push((what, who));
    }
    let end = sim.t + 10.0;
    while sim.t < end {
        sim.step();
        sim.arena.sh.hits.clear();
        sim.messages.clear();
        sim.said.clear();
    }
    for &(what, who) in &held {
        let f = sim.state_flags(who);
        let p = &sim.folk[who];
        println!(
            "{who} in a {what}: flags {f:#x}, repertoire {:?}, planning {:?}",
            Repertoire::for_flags(f),
            p.ai.queue.iter().map(|s| s.task).collect::<Vec<_>>()
        );
    }
    // let out (F030719 out: 0x10 and 4 cleared, the own flag set)
    for &(what, who) in &held {
        if let Some(c) = sim.folk[who].prison.as_mut() {
            c.out = true;
        }
        let f = sim.state_flags(who);
        println!("{who} let out of the {what}: flags {f:#x}, repertoire {:?}", Repertoire::for_flags(f));
    }
}
