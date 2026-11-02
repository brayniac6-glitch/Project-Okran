//! People split off a leaving platoon (headless): one of a town's resident squads (kept,
//! F038260) of two or more has one of its people put in a cage of the town; the player's squad
//! then goes 4 zones away so the town unloads. As the squad's zone check runs out, F044571 ->
//! F044570 (`split_special`) gives the caged one a platoon of its own ("captured NPC", or
//! "Slave only squad" for a slave), kept as the old one is; the old platoon and the new one
//! are unloaded apart (two world squads):
//! `cargo run --release -p kenshi-game --example split_trip -- <install> X Y [seconds]`
//! (KENSHI_WORLD_DEBUG=1 prints the split and the unloading.)
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(120.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    // (testing) no roaming squads or new nests
    sim.no_spawns();
    for _ in 0..60 {
        sim.step();
    }
    let players: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    let home = sim.folk[players[0]].mover.position_units();
    let cages: Vec<usize> = (0..sim.furn.len()).filter(|&f| sim.furn[f].function == kenshi_world::furniture::BF_CAGE).collect();
    let Some(&cage) = cages.first() else {
        println!("no cage here");
        return;
    };
    // a resident squad (not a wandering or a nest's) of two or more, none of it held or a slave
    let wanderer = |id: usize| sim.population.as_ref().is_some_and(|pop| pop.squads.iter().any(|(m, _, _)| m.contains(&id))) || sim.nests.iter().any(|n| n.members.contains(&id));
    let mut by_platoon: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for p in sim.folk.iter().filter(|p| !p.dead && !p.player && !p.away && p.world_squad.is_none() && p.race.is_none()) {
        if let Some(pl) = p.platoon {
            by_platoon.entry(pl).or_default().push(p.id);
        }
    }
    let Some((pid, members)) = by_platoon.into_iter().find(|(_, m)| m.len() >= 2 && m.iter().all(|&i| !wanderer(i) && sim.folk[i].prison.is_none() && sim.folk[i].slave.is_none())) else {
        println!("no resident squad of two or more");
        return;
    };
    let caged = *members.last().unwrap();
    let faction = sim.folk[members[0]].faction.clone().unwrap_or_default();
    println!("t {:.0}: platoon {pid} {members:?} ({}); {} ({caged}) caged in cage {cage}", sim.t, faction, sim.display_name(caged));
    sim.imprison(caged, cage, &faction, false);
    // the player's squad 4 zones away
    let to = [home[0] + 4.0 * kenshi_world::ZONE_SIZE, home[1], home[2]];
    for (j, &i) in players.iter().enumerate() {
        let spot = [to[0] + j as f32 * 20.0, to[1], to[2]];
        sim.folk[i].mover.position = spot.map(|v| v * 0.1);
        sim.arena.f[i].mover.position = sim.folk[i].mover.position;
    }
    println!("t {:.0}: the player's squad moved to {:?}", sim.t, to.map(|v| v as i32));
    let start = sim.t;
    let show = |sim: &Sim, i: usize| format!("{i}: platoon {:?} squad {:?} away {} package {:?}", sim.folk[i].platoon, sim.folk[i].world_squad, sim.folk[i].away, sim.folk[i].package);
    let mut last = String::new();
    while sim.t < start + seconds {
        sim.step();
        sim.messages.clear();
        let line = members.iter().map(|&i| show(&sim, i)).collect::<Vec<_>>().join("; ");
        if line != last {
            println!("t {:.0}: {line}", sim.t);
            last = line;
        }
    }
    let squads: Vec<Option<usize>> = members.iter().map(|&i| sim.folk[i].world_squad).collect();
    let caged_squad = sim.folk[caged].world_squad;
    let apart = caged_squad.is_some() && squads.iter().filter(|s| **s == caged_squad).count() == 1;
    println!("caged one's squad {caged_squad:?}, the others' {:?}: {}", &squads[..squads.len() - 1], if apart { "split off" } else { "NOT split" });
}
