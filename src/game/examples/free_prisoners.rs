//! NPCs letting prisoners out (headless, crate::freeing): a town's lawmen with Freeing prisoner
//! (211) among their goals, someone caged in one of the town's cages whose sentence is then
//! served, and the lawman walking over and letting it out (Release from prison, 110); then,
//! with FREE_LIBERATE=1, one of the zone's people put on the "Patrol map (short range)
//! antislave" package (Liberating prisoners, 276), with someone caged by the town anew, lets it
//! out unserved:
//! `KENSHI_CAMP_DEBUG=1 cargo run --release -p kenshi-game --example free_prisoners -- <install> X Y`
//! (Heng: 42 22).
use kenshi_game::freeing::{FREEING_PRISONER, LIBERATING_PRISONERS};
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    // (testing) no roaming squads or new nests
    sim.no_spawns();
    let step = |sim: &mut Sim, secs: f32, x: usize| -> Option<f32> {
        let end = sim.t + secs;
        while sim.t < end {
            sim.step();
            sim.arena.sh.hits.clear();
            sim.said.clear();
            sim.npc_talks.clear();
            sim.messages.clear();
            if sim.folk[x].prison.is_none() {
                return Some(sim.t);
            }
        }
        None
    };
    step(&mut sim, 2.0, 0);
    let with = |sim: &Sim, t: u16| (0..sim.folk.len()).filter(|&i| !sim.folk[i].dead && sim.folk[i].ai.jobs.iter().flatten().any(|j| j.task == t)).collect::<Vec<_>>();
    let lawmen = with(&sim, FREEING_PRISONER);
    println!("{} with Freeing prisoner: {:?}", lawmen.len(), lawmen.iter().map(|&i| (i, sim.display_name(i), sim.folk[i].town.map(|t| sim.towns[t].name.clone()))).collect::<Vec<_>>());
    let Some(&g) = lawmen.first() else {
        println!("no lawman here");
        return;
    };
    let f = sim.folk[g].faction.clone().unwrap();
    let at = sim.folk[g].mover.position_units();
    let Some(cage) = sim.free_cage(&f, at, false) else {
        println!("no free cage of {f}");
        return;
    };
    // a prisoner: one not of the lawmen's faction nor their enemy, no animal or robot
    let pick = |sim: &Sim, not: Option<usize>| {
        (0..sim.folk.len()).find(|&i| {
            let p = &sim.folk[i];
            Some(i) != not
                && !p.dead && !p.player && p.prison.is_none() && p.faction.as_deref() != Some(f.as_str()) && !sim.arena.f[i].body.animal && !sim.arena.f[i].body.robot && !sim.takes_for_enemy(g, i, true)
        })
    };
    let Some(x) = pick(&sim, None) else {
        println!("no one to cage");
        return;
    };
    sim.imprison(x, cage, &f, false);
    println!("{x} ({}, {:?}) caged in {cage} by {f}, sentence to hour {:.1} (now {:.1})", sim.display_name(x), sim.folk[x].faction, sim.folk[x].prison.as_ref().unwrap().until, sim.hours_gone());
    let out = step(&mut sim, 30.0, x);
    println!("serving: out after 30 s {}", out.is_some());
    // the sentence served
    sim.folk[x].prison.as_mut().unwrap().until = sim.hours_gone() - 0.01;
    let t0 = sim.t;
    let out = step(&mut sim, 300.0, x);
    let freer = sim.folk.iter().find(|p| p.ai.current.as_ref().is_some_and(|c| c.task == FREEING_PRISONER)).map(|p| p.id);
    println!(
        "served: out {} after {:.0} s; freed (+0xea) {}; released within the hour {}; a freer's goal still on {freer:?}",
        out.is_some(),
        out.map_or(0.0, |t| t - t0),
        sim.law_state.freed.contains(&x),
        sim.lately_released(x)
    );
    if std::env::var("FREE_LIBERATE").is_err() {
        return;
    }
    // Liberating prisoners: one of the zone's not of the town's faction on the antislave
    // patrol's package
    let pkg = sim.data.records.values().find(|r| r.name == "Patrol map (short range) antislave").map(|r| r.string_id.clone()).unwrap();
    let Some(cage) = sim.free_cage(&f, at, false) else {
        println!("no free cage");
        return;
    };
    let Some(y) = pick(&sim, Some(x)) else {
        println!("no one to cage");
        return;
    };
    sim.imprison(y, cage, &f, false);
    let l = (0..sim.folk.len()).find(|&i| {
        let p = &sim.folk[i];
        i != x && i != y && !p.dead && !p.player && p.prison.is_none() && p.faction.as_deref() != Some(f.as_str()) && !sim.arena.f[i].body.animal && !sim.arena.f[i].body.robot
    });
    let Some(l) = l else {
        println!("no liberator");
        return;
    };
    let role = sim.folk[l].role;
    sim.folk[l].role = 5;
    sim.set_package(l, &pkg);
    sim.folk[l].role = role;
    println!("{y} ({}) caged in {cage}; {l} ({}, {:?}) on the antislave package: jobs {:?}", sim.display_name(y), sim.display_name(l), sim.folk[l].faction, sim.folk[l].ai.jobs.iter().flatten().map(|j| j.task).collect::<Vec<_>>());
    let t0 = sim.t;
    let out = step(&mut sim, 300.0, y);
    println!("liberating: {y} out {} after {:.0} s, by {:?}, its sentence unserved", out.is_some(), out.map_or(0.0, |t| t - t0), sim.folk.iter().find(|p| p.ai.current.as_ref().is_some_and(|c| c.task == LIBERATING_PRISONERS)).map(|p| p.id));
}
