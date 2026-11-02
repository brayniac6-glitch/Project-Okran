//! The slaver camps' routines (headless, crate::camp_ai): those with Gathering slaves (173),
//! Gathering slaves for shipping (217), Gathering unholy slaves (245), Watching for new slaves
//! (260), Locking up cages (195) or Carrying slaves (168) among their goals, the zone's caged,
//! and what they do: a slaver walks to a caged slave and gets it out (Ordering slaves 174), a
//! warden locks a cage (Locking door 77), a slaver lifts a slave lying down (Lifting and healing
//! 170):
//! `cargo run --release -p kenshi-game --example camp_trip -- <install> X Y [seconds]`
//! (CAMP_PACKAGE=<string id>: the first townsperson of the zone's town faction put on that AI
//! package as its squad's leader; CAMP_UNLOCK=<n>: caged person n's lock taken off (1: the first caged);
//! CAMP_KNOCK=1: the first slave not caged knocked down; CAMP_HOUR=<h>: the hour it starts at.)
use kenshi_game::camp_ai::*;
use kenshi_game::sim::{Sim, Target};
use std::path::Path;

const GOALS: [u16; 6] = [GATHERING_SLAVES, GATHERING_SLAVES_SHIPPING, GATHERING_UNHOLY_SLAVES, WATCHING_FOR_NEW_SLAVES, LOCKING_UP_CAGES, CARRYING_SLAVES];

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(120.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    // (testing) no roaming squads or new nests: a random squad can't wander into the test
    sim.no_spawns();
    // CAMP_HOUR=<h>: the hour the run starts at
    if let Some(h) = std::env::var("CAMP_HOUR").ok().and_then(|v| v.parse::<f64>().ok()) {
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
    let goals = |sim: &Sim, i: usize| sim.folk[i].ai.jobs.iter().flatten().filter(|j| GOALS.contains(&j.task)).map(|j| (j.task, j.priority, j.hours)).collect::<Vec<_>>();
    if let Ok(pkg) = std::env::var("CAMP_PACKAGE") {
        let caged: Vec<usize> = (0..sim.folk.len()).filter(|&i| sim.folk[i].prison.as_ref().is_some_and(|p| !p.out)).collect();
        let town_faction = caged.first().and_then(|&c| sim.folk[c].prison.as_ref().map(|p| p.faction.clone()));
        let s = (0..sim.folk.len()).find(|&i| {
            let p = &sim.folk[i];
            !p.dead && !p.player && p.slave.is_none() && p.prison.is_none() && p.race.is_none() && p.faction == town_faction && p.town.is_some()
        });
        if let Some(s) = s {
            sim.folk[s].role = 5;
            sim.set_package(s, &pkg);
            println!("{s} ({}) put on package {pkg}: jobs {:?}", sim.display_name(s), sim.folk[s].ai.jobs.iter().flatten().map(|j| j.task).collect::<Vec<_>>());
        }
    }
    if let Ok(v) = std::env::var("CAMP_UNLOCK")
        && let Some(c) = (0..sim.folk.len()).find(|&i| sim.folk[i].prison.as_ref().is_some_and(|p| !p.out) && v.parse::<usize>().is_ok_and(|n| n == i) || v == "1")
    {
        sim.folk[c].prison.as_mut().unwrap().lock.level = 0.0;
        println!("cage {} of {c} unlocked", sim.folk[c].prison.as_ref().unwrap().cage);
    }
    if std::env::var("CAMP_KNOCK").is_ok()
        && let Some(c) = (0..sim.folk.len()).find(|&i| sim.folk[i].slave.is_some() && sim.folk[i].prison.is_none() && !sim.folk[i].dead)
    {
        sim.knock_out(c);
        println!("slave {c} ({}) knocked down", sim.display_name(c));
    }
    let with: Vec<usize> = (0..sim.folk.len()).filter(|&i| !sim.folk[i].dead && !goals(&sim, i).is_empty()).collect();
    for &i in &with {
        let p = &sim.folk[i];
        println!("{i} ({}, {:?}, squad {:?}) in {:?}, inside {:?}: goals {:?}", sim.display_name(i), p.faction, p.platoon, p.town.map(|t| sim.towns[t].name.clone()), p.inside, goals(&sim, i));
    }
    for k in 0..sim.folk.len() {
        if let Some(pr) = sim.folk[k].prison.as_ref().filter(|p| !p.out) {
            println!("caged {k} ({}) in cage {} (building {}) of {:?}, lock {:.0}, slave state {}", sim.display_name(k), pr.cage, sim.furn[pr.cage].placement, pr.faction, pr.lock.level, sim.slave_state(k));
        }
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
                println!("t {:.0}: {i}: goal {:?} queue {:?} at ({:.0}, {:.0}) carrying {:?}", sim.t, now.0, now.1, at[0], at[2], p.carrying);
                last[i] = Some(now);
            }
        }
    }
    for &i in &with {
        let p = &sim.folk[i];
        let owned: Vec<usize> = (0..sim.folk.len()).filter(|&k| p.platoon.is_some() && sim.folk[k].slave.as_ref().is_some_and(|s| s.owner == p.platoon)).collect();
        println!("end: {i}: goal {:?}, its squad's slaves {owned:?}", p.ai.current.as_ref().map(|c| c.task));
    }
    for k in 0..sim.folk.len() {
        if let Some(pr) = sim.folk[k].prison.as_ref().filter(|p| !p.out) {
            println!("end: caged {k} in cage {}, lock {:.0}", pr.cage, pr.lock.level);
        }
    }
    let mut v: Vec<_> = sim.dropped_steps.iter().collect();
    v.sort();
    println!("dropped steps: {v:?}");
}
