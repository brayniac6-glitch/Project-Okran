//! Confiscating goods (headless, crate::confiscation): those with the goal (212) among their
//! goals, the zone's caged, and a guard taking a prisoner's stolen goods (Collecting item 3 ->
//! Task_Loot_AI on it):
//! `cargo run --release -p kenshi-game --example confiscate_trip -- <install> X Y [seconds]`
//! (CONFISCATE_LIST=1: the AI packages with the goal and the towns, then exit; CONFISCATE_CAGE=1: someone not
//! of the guards' faction put in the town's first free cage of theirs, carrying a stolen item
//! (owned by the guards' faction) and one of its own; CONFISCATE_PACKAGE=<string id>: the first
//! of the town's faction put on that AI package as its squad's leader.
//! KENSHI_CONFISCATE_DEBUG=1 prints the finder's targets and the looting.)
use kenshi_ai::package::{Role, package_goals};
use kenshi_game::confiscation::*;
use kenshi_game::sim::{Sim, Target};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(120.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    if std::env::var("CONFISCATE_LIST").is_ok() {
        let data = sim.data.clone();
        for p in data.of_type(kenshi_data::ItemType::AiPackage) {
            for role in [Role::Leader, Role::Squad] {
                if package_goals(&data, p, role).iter().any(|g| g.task == CONFISCATING_GOODS) {
                    println!("package {} ({}) as {role:?}", p.name, p.string_id);
                }
            }
        }
        for t in &sim.towns {
            println!("town {} zone {:?} faction {:?}", t.name, kenshi_world::zone_of(t.position[0], t.position[2]), t.faction);
        }
        return;
    }
    // (testing) no roaming squads or new nests
    sim.no_spawns();
    let step = |sim: &mut Sim, secs: f32| {
        let end = sim.t + secs;
        while sim.t < end {
            sim.step();
            sim.arena.sh.hits.clear();
            for m in sim.messages.drain(..) {
                println!("t {:.0}: {m}", sim.t);
            }
            sim.said.clear();
            sim.npc_talks.clear();
        }
    };
    step(&mut sim, 2.0);
    let has = |sim: &Sim, i: usize| sim.folk[i].ai.jobs.iter().flatten().any(|j| j.task == CONFISCATING_GOODS);
    if let Ok(pkg) = std::env::var("CONFISCATE_PACKAGE") {
        let town_faction = sim.folk.iter().find(|p| p.town.is_some() && !p.player && p.faction.is_some()).and_then(|p| p.town).and_then(|t| sim.towns[t].faction.clone());
        let s = (0..sim.folk.len()).find(|&i| {
            let p = &sim.folk[i];
            !p.dead && !p.player && p.prison.is_none() && p.race.is_none() && p.faction == town_faction && p.town.is_some()
        });
        if let Some(s) = s {
            let role = sim.folk[s].role;
            sim.folk[s].role = 5;
            sim.set_package(s, &pkg);
            sim.folk[s].role = role;
            println!("{s} ({}) put on package {pkg}: jobs {:?}", sim.display_name(s), sim.folk[s].ai.jobs.iter().flatten().map(|j| j.task).collect::<Vec<_>>());
        }
    }
    let with: Vec<usize> = (0..sim.folk.len()).filter(|&i| !sim.folk[i].dead && has(&sim, i)).collect();
    for &i in &with {
        let p = &sim.folk[i];
        println!("{i} ({}, {:?}, squad {:?}) in {:?}: has Confiscating goods", sim.display_name(i), p.faction, p.platoon, p.town.map(|t| sim.towns[t].name.clone()));
    }
    if std::env::var("CONFISCATE_CAGE").is_ok()
        && let Some(&g) = with.first()
        && let Some(f) = sim.folk[g].faction.clone()
    {
        let at = sim.folk[g].mover.position_units();
        let cage = sim.free_cage(&f, at, false);
        let x = (0..sim.folk.len()).find(|&i| {
            let p = &sim.folk[i];
            !p.dead && !p.player && p.prison.is_none() && p.faction.as_deref() != Some(f.as_str()) && !sim.arena.f[i].body.animal && !sim.arena.f[i].body.robot
        });
        println!("cage {cage:?}, prisoner {x:?}");
        if let (Some(k), Some(x)) = (cage, x) {
            sim.imprison(x, k, &f, false);
            // a stolen item (owned by the guards' faction) and one of its own
            let data = sim.data.clone();
            if let Some(food) = data.of_type(kenshi_data::ItemType::Item).find(|r| r.name == "Dried Meat") {
                for owner in [Some(f.clone()), None] {
                    let mut item = kenshi_char::inventory::Item::from_record(food, 1);
                    item.owner = owner.clone();
                    let ok = sim.folk[x].inventory.add(item, false);
                    println!("{x} ({}) given Dried Meat owned by {owner:?}: {ok}", sim.display_name(x));
                }
            }
            println!("{x} ({}, {:?}) put in cage {k}", sim.display_name(x), sim.folk[x].faction);
        }
    }
    let inv = |sim: &Sim, i: usize| sim.folk[i].inventory.sections.iter().flat_map(|s| s.items.iter().map(|p| (p.item.name.clone(), p.item.owner.clone()))).collect::<Vec<_>>();
    let caged: Vec<usize> = (0..sim.folk.len()).filter(|&k| sim.folk[k].prison.as_ref().is_some_and(|p| !p.out)).collect();
    for &k in &caged {
        println!("caged {k} ({}, {:?}) in cage {}: carries {:?}", sim.display_name(k), sim.folk[k].faction, sim.folk[k].prison.as_ref().unwrap().cage, inv(&sim, k));
    }
    let start = sim.t;
    let mut last: Vec<Option<(Option<u16>, Vec<(u16, Target)>)>> = vec![None; sim.folk.len()];
    while sim.t < start + seconds {
        step(&mut sim, 1.0);
        for &i in &with {
            let p = &sim.folk[i];
            let now = (p.ai.current.as_ref().map(|c| c.task), p.ai.queue.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>());
            if last[i].as_ref() != Some(&now) {
                let at = p.mover.position_units();
                println!("t {:.0}: {i}: goal {:?} queue {:?} at ({:.0}, {:.0}) loot {:?}", sim.t, now.0, now.1, at[0], at[2], p.loot.map(|l| l.0));
                last[i] = Some(now);
            }
        }
    }
    for &k in &caged {
        println!("end: caged {k} carries {:?}", inv(&sim, k));
    }
    for &i in &with {
        println!("end: {i} carries {:?}", inv(&sim, i));
    }
    let mut v: Vec<_> = sim.dropped_steps.iter().collect();
    v.sort();
    println!("dropped steps: {v:?}");
}
