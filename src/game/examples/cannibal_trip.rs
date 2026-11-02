//! The cannibals' routines (headless, crate::cannibal_ai): those with Eat body (233), Eat corpse
//! (230), Dinner time (282), Eat random prisoner (139), Kill random prisoner (135) or Fogman
//! worship victims (237: its finder's target shown; the goal is achieved at once, as in Kenshi,
//! so Worshiping 236 is never planned) among their
//! goals, the zone's caged, and what they do: a cannibal kills a caged prisoner (Kill prisoner
//! 134) and eats it (Eat prisoner 220), or eats a body lying about:
//! `cargo run --release -p kenshi-game --example cannibal_trip -- <install> X Y [seconds]`
//! (CANNIBAL_LIST=1: the AI packages with these goals and the towns whose names say cannibal or fog,
//! then exit; CANNIBAL_BODY=1: a dead body of another race put down by the first of them;
//! CANNIBAL_CAGE=1: someone of another race put in the town's first empty cage; CANNIBAL_HOUR=h:
//! the hour it starts at; CANNIBAL_SPAWN=name: a squad template's people spawned to fill the
//! cages with; CANNIBAL_PACKAGE=<string id>: those with Kill random prisoner put on that AI
//! package's leader goals; CANNIBAL_DEAD=1: the occupant of the cage the first goes for
//! dead in it; WORSHIP_PACKAGE=<string id>: every other one with Kill random prisoner put on
//! that package. KENSHI_CANNIBAL_DEBUG=1 prints their finders, blows and meals.)
use kenshi_ai::package::{Role, package_goals};
use kenshi_game::cannibal_ai::*;
use kenshi_game::sim::{Sim, Target};
use std::path::Path;

const GOALS: [u16; 6] = [EAT_BODY, EAT_CORPSE, DINNER_TIME, EAT_RANDOM_PRISONER, KILL_RANDOM_PRISONER, WORSHIP_VICTIMS];

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(300.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    if std::env::var("CANNIBAL_LIST").is_ok() {
        let data = sim.data.clone();
        for p in data.of_type(kenshi_data::ItemType::AiPackage) {
            let g: Vec<u16> = package_goals(&data, p, Role::Leader).iter().map(|g| g.task).filter(|t| GOALS.contains(t)).collect();
            if !g.is_empty() {
                println!("package {} ({}): {g:?}", p.name, p.string_id);
            }
        }
        for t in sim.towns.iter().filter(|t| ["cannibal", "fog"].iter().any(|w| t.name.to_lowercase().contains(w))) {
            println!("town {} zone {:?} faction {:?}", t.name, kenshi_world::zone_of(t.position[0], t.position[2]), t.faction);
        }
        let cages: Vec<_> = (0..sim.furn.len()).filter(|&k| sim.furn[k].function == kenshi_world::furniture::BF_CAGE).map(|k| kenshi_world::town::current_town(&sim.towns, sim.furn[k].position, None).map(|t| sim.towns[t].name.clone())).collect();
        println!("cages loaded: {cages:?}");
        return;
    }
    // (testing) no roaming squads or new nests: a random squad can't wander into the test
    sim.no_spawns();
    if let Some(h) = std::env::var("CANNIBAL_HOUR").ok().and_then(|v| v.parse::<f64>().ok()) {
        sim.start_hour = h;
    }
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
    // CANNIBAL_PACKAGE=<string id>: those of the zone's town faction with Kill random prisoner
    // put on that AI package (as they are, leader or squad)
    if let Ok(pkg) = std::env::var("CANNIBAL_PACKAGE") {
        let on: Vec<usize> = (0..sim.folk.len()).filter(|&i| !sim.folk[i].dead && sim.folk[i].ai.jobs.iter().flatten().any(|j| j.task == KILL_RANDOM_PRISONER)).collect();
        // (testing) each takes the package's leader goals (the squad's may hold none of these)
        for &i in &on {
            let role = sim.folk[i].role;
            sim.folk[i].role = 5;
            sim.set_package(i, &pkg);
            sim.folk[i].role = role;
        }
        println!("{} put on package {pkg}", on.len());
    }
    // WORSHIP_PACKAGE=<string id>: every other one with Kill random prisoner put on that AI
    // package (a fog package with Fogman worship victims), the rest left eating
    if let Ok(pkg) = std::env::var("WORSHIP_PACKAGE") {
        let on: Vec<usize> = (0..sim.folk.len()).filter(|&i| !sim.folk[i].dead && sim.folk[i].ai.jobs.iter().flatten().any(|j| j.task == KILL_RANDOM_PRISONER)).skip(1).step_by(2).collect();
        for &i in &on {
            let role = sim.folk[i].role;
            sim.folk[i].role = 5;
            sim.set_package(i, &pkg);
            sim.folk[i].role = role;
        }
        println!("{} put on package {pkg}", on.len());
    }
    let goals = |sim: &Sim, i: usize| sim.folk[i].ai.jobs.iter().flatten().filter(|j| GOALS.contains(&j.task)).map(|j| (j.task, j.priority, j.hours)).collect::<Vec<_>>();
    let with: Vec<usize> = (0..sim.folk.len()).filter(|&i| !sim.folk[i].dead && !goals(&sim, i).is_empty()).collect();
    for &i in &with {
        let p = &sim.folk[i];
        println!("{i} ({}, {:?}, race {:?}, squad {:?}) in {:?}: goals {:?}", sim.display_name(i), p.faction, sim.race_of(i), p.platoon, p.town.map(|t| sim.towns[t].name.clone()), goals(&sim, i));
    }
    let race = with.first().and_then(|&c| sim.race_of(c));
    let other = (0..sim.folk.len()).find(|&i| {
        let p = &sim.folk[i];
        !p.dead && !p.player && !with.contains(&i) && p.prison.is_none() && sim.race_of(i) != race && !sim.arena.f[i].body.animal
    });
    if std::env::var("CANNIBAL_BODY").is_ok()
        && let (Some(&c), Some(x)) = (with.first(), other)
    {
        let at = sim.folk[c].mover.position_units();
        let metres = kenshi_world::navmesh::METRES;
        let spot = [[80.0f32, 0.0], [-80.0, 0.0], [0.0, 80.0], [0.0, -80.0], [0.0, 0.0]]
            .iter()
            .find_map(|o| sim.nav.closest_point([at[0] + o[0], at[1], at[2] + o[1]].map(|v| v * metres), 2.0).map(|(_, q)| q.map(|v| v / metres)))
            .unwrap_or(at);
        sim.folk[x].mover.position = spot.map(|v| v * metres);
        sim.arena.f[x].mover.position = sim.folk[x].mover.position;
        sim.knock_out(x);
        sim.folk[x].dead = true;
        println!("body {x} ({}, race {:?}) put down by {c}", sim.display_name(x), sim.race_of(x));
    }
    // CANNIBAL_CAGE=1: the town's first empty cage filled; =all: every one (CAGES_ARE_ALL_FULL
    // then holds, so Kill random prisoner scores 1 before the dinner timer runs out)
    if let Ok(how) = std::env::var("CANNIBAL_CAGE")
        && let Some(&c) = with.first()
    {
        let town = sim.folk[c].town;
        let f = sim.folk[c].faction.clone().unwrap_or_default();
        // CANNIBAL_SPAWN=name: squads of that SQUAD_TEMPLATE put down by the first of them, as
        // many as there are cages, for outsiders (not the cannibals' allies) to fill them with;
        // those left over gone (dead and off the map)
        let mut spawned: Vec<usize> = vec![];
        if let Ok(name) = std::env::var("CANNIBAL_SPAWN") {
            let data = sim.data.clone();
            let cages = (0..sim.furn.len()).filter(|&k| sim.furn[k].function == kenshi_world::furniture::BF_CAGE && kenshi_world::town::current_town(&sim.towns, sim.furn[k].position, None) == town).count();
            if let Some(t) = data.of_type(kenshi_data::ItemType::SquadTemplate).find(|t| t.name.to_lowercase().contains(&name.to_lowercase())) {
                let at = sim.folk[c].mover.position_units();
                let mut n = 0;
                while n < cages {
                    let Some(v) = sim.spawn_template(&t.string_id, at) else { break };
                    if v.is_empty() {
                        break;
                    }
                    n += v.len();
                    spawned.extend(v);
                }
                println!("spawned {n} of {} for {cages} cages", t.name);
            }
        }
        let outsider = |sim: &Sim, i: usize| sim.folk[i].faction.as_deref() != Some(f.as_str());
        let mut used: Vec<usize> = with.clone();
        loop {
            let held: Vec<usize> = sim.folk.iter().filter_map(|q| q.prison.as_ref().map(|r| r.cage)).collect();
            let cage = (0..sim.furn.len()).find(|&k| sim.furn[k].function == kenshi_world::furniture::BF_CAGE && !held.contains(&k) && kenshi_world::town::current_town(&sim.towns, sim.furn[k].position, None) == town);
            let free = |i: usize| {
                let p = &sim.folk[i];
                !p.dead && !p.player && !used.contains(&i) && p.prison.is_none() && !sim.arena.f[i].body.animal && !sim.arena.f[i].body.robot
            };
            let x = (0..sim.folk.len()).find(|&i| free(i) && outsider(&sim, i)).or_else(|| (0..sim.folk.len()).find(|&i| free(i) && sim.race_of(i) != race));
            // (filling them all: any of the zone's not among those with the goals)
            let x = x.or_else(|| (0..sim.folk.len()).find(|&i| how == "all" && !sim.folk[i].dead && !sim.folk[i].player && !used.contains(&i) && sim.folk[i].prison.is_none() && !sim.arena.f[i].body.animal));
            let (Some(k), Some(x)) = (cage, x) else { break };
            sim.imprison(x, k, &f, false);
            used.push(x);
            println!("{x} ({}, race {:?}) put in cage {k}", sim.display_name(x), sim.race_of(x));
            if how != "all" {
                break;
            }
        }
        for &i in spawned.iter().filter(|i| !used.contains(i)) {
            let p = &mut sim.folk[i];
            (p.away, p.dead, p.down) = (true, true, true);
            p.ai.queue.clear();
            sim.arena.f[i].down = true;
        }
    }
    // CANNIBAL_DEAD=1: the occupant of the cage the first of them goes for (Eat random
    // prisoner's target) dead in it, as a Kill prisoner would leave it
    if std::env::var("CANNIBAL_DEAD").is_ok() {
        step(&mut sim, 1.0);
        let k = with.first().and_then(|&c| sim.camp_state.view.cannibal.targets.get(&(c, EAT_RANDOM_PRISONER)).copied());
        if let Some(Target::Furniture(k)) = k
            && let Some(x) = (0..sim.folk.len()).find(|&i| sim.folk[i].prison.as_ref().is_some_and(|p| p.cage == k && !p.out))
        {
            sim.knock_out(x);
            sim.folk[x].dead = true;
            println!("{x} ({}) dead in cage {k}", sim.display_name(x));
        }
    }
    for k in 0..sim.folk.len() {
        if let Some(pr) = sim.folk[k].prison.as_ref().filter(|p| !p.out) {
            println!("caged {k} ({}, race {:?}) in cage {} of {:?}, dead {}", sim.display_name(k), sim.race_of(k), pr.cage, pr.faction, sim.folk[k].dead);
        }
    }
    step(&mut sim, 1.0);
    for &i in with.iter().take(3) {
        let v = &sim.camp_state.view;
        println!(
            "{i}: dinner score {:?}, cages all full {:?}, melee weapon {:?}, targets {:?}",
            v.cannibal.dinner.get(i),
            v.cages_full.get(i),
            v.cannibal.melee.get(i),
            GOALS.iter().map(|&g| (g, v.cannibal.targets.get(&(i, g)))).collect::<Vec<_>>()
        );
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
                println!("t {:.0}: {i}: goal {:?} queue {:?} at ({:.0}, {:.0}) clip {:?}", sim.t, now.0, now.1, at[0], at[2], sim.cannibal_task_clip(i));
                last[i] = Some(now);
            }
        }
    }
    for k in 0..sim.folk.len() {
        if let Some(pr) = sim.folk[k].prison.as_ref() {
            println!("end: prisoner {k} ({}, {:?}) cage {} out {}, dead {}, knocked out {}", sim.display_name(k), sim.folk[k].faction, pr.cage, pr.out, sim.folk[k].dead, sim.arena.f[k].medical.knocked_out);
        }
    }
    let mut v: Vec<_> = sim.dropped_steps.iter().collect();
    v.sort();
    println!("dropped steps: {v:?}");
}
