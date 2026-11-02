//! A squad picking up its downed leader, and a slave fighting for its master (headless,
//! crate::rescue). First a squad of the zone is put on "Retreat and refresh" (Find and rescue
//! leader, 142) and its leader knocked out: one of the squad lifts it (Lifting 68). Then another
//! squad is put on "Patrol map reavers" (its slaves' Fighting for master, 41), someone made its
//! slave, and one of the zone set on one of the squad: the slave goes for the attacker:
//! `KENSHI_SLAVE_DEBUG=1 cargo run --release -p kenshi-game --example rescue_leader -- <install> X Y`
//! (the Hub: 20 32).
use kenshi_game::rescue::FIND_AND_RESCUE_LEADER;
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    // (testing) no roaming squads or new nests
    sim.no_spawns();
    let run = |sim: &mut Sim, secs: f32, done: &dyn Fn(&Sim) -> bool| -> Option<f32> {
        let end = sim.t + secs;
        let t0 = sim.t;
        while sim.t < end {
            sim.step();
            sim.arena.sh.hits.clear();
            sim.said.clear();
            sim.npc_talks.clear();
            sim.messages.clear();
            if done(sim) {
                return Some(sim.t - t0);
            }
        }
        None
    };
    run(&mut sim, 2.0, &|_| false);
    let pkg = |sim: &Sim, name: &str| sim.data.records.values().find(|r| r.name == name).map(|r| r.string_id.clone()).unwrap();
    // squads of people (no animals, no slaves, none caged) of three or more standing
    let squads = |sim: &Sim| {
        let mut by: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
        for p in &sim.folk {
            if let Some(pl) = p.platoon
                && !p.dead
                && !p.player
                && !p.down
                && p.slave.is_none()
                && p.prison.is_none()
                && !sim.arena.f[p.id].body.animal
                && !sim.arena.f[p.id].body.robot
            {
                by.entry(pl).or_default().push(p.id);
            }
        }
        by.into_iter().filter(|(_, m)| m.len() >= 2 && m.iter().any(|&i| sim.folk[i].role == 5)).collect::<Vec<_>>()
    };
    let list = squads(&sim);
    println!("{} squads of 2 or more with a leader", list.len());
    // 1: the downed leader
    let Some((pl, members)) = list.first().cloned() else { return };
    let retreat = pkg(&sim, "Retreat and refresh");
    for &m in &members {
        sim.set_package(m, &retreat);
    }
    let leader = members.iter().copied().find(|&m| sim.folk[m].role == 5).unwrap();
    println!(
        "squad {pl}: {:?} on Retreat and refresh, leader {leader} ({}); with Find and rescue leader: {:?}",
        members,
        sim.display_name(leader),
        members.iter().copied().filter(|&m| sim.folk[m].ai.jobs.iter().flatten().any(|j| j.task == FIND_AND_RESCUE_LEADER)).collect::<Vec<_>>()
    );
    sim.knock_out(leader);
    sim.arena.f[leader].medical.knockout_time = 300.0;
    let took = run(&mut sim, 120.0, &|s| s.folk[leader].carried_by.is_some());
    let carrier = sim.folk[leader].carried_by;
    println!(
        "leader down: carried after {took:?} s by {carrier:?} (its goal {:?}, plan {:?})",
        carrier.and_then(|c| sim.folk[c].ai.current.as_ref().map(|t| t.task)),
        carrier.map(|c| sim.folk[c].ai.queue.iter().map(|s| s.task).collect::<Vec<_>>())
    );
    // 2: a slave fighting for its master
    let list = squads(&sim);
    let Some((pl2, members2)) = list.iter().find(|(p, _)| *p != pl).cloned() else { return };
    let reavers = pkg(&sim, "Patrol map reavers");
    for &m in &members2 {
        sim.set_package(m, &reavers);
    }
    let faction = sim.folk[members2[0]].faction.clone().unwrap_or_default();
    let not_these = |sim: &Sim, i: usize| {
        let p = &sim.folk[i];
        !p.dead && !p.player && !p.down && p.slave.is_none() && p.prison.is_none() && p.platoon != Some(pl) && p.platoon != Some(pl2) && !sim.arena.f[i].body.animal && !sim.arena.f[i].body.robot
    };
    let Some(slave) = (0..sim.folk.len()).find(|&i| not_these(&sim, i)) else { return };
    sim.enslave(slave, Some(pl2), &faction);
    if let Some(s) = sim.folk[slave].slave.as_mut() {
        s.obedient = true;
    }
    let master = members2[0];
    // bring the slave beside its master
    let at = sim.folk[master].mover.position;
    sim.folk[slave].mover.position = [at[0] + 2.0, at[1], at[2]];
    sim.arena.f[slave].mover.position = sim.folk[slave].mover.position;
    run(&mut sim, 3.0, &|_| false);
    println!("squad {pl2}: {members2:?} on Patrol map reavers; {slave} ({}) its slave, state {}, doing {:?}", sim.display_name(slave), sim.slave_state(slave), sim.folk[slave].slave.as_ref().map(|s| s.doing));
    let Some(attacker) = (0..sim.folk.len()).find(|&i| i != slave && not_these(&sim, i)) else { return };
    let q = sim.folk[master].mover.position;
    sim.folk[attacker].mover.position = [q[0] - 3.0, q[1], q[2]];
    sim.arena.f[attacker].mover.position = sim.folk[attacker].mover.position;
    sim.folk[slave].mover.position = [q[0] + 2.0, q[1], q[2]];
    sim.arena.f[slave].mover.position = sim.folk[slave].mover.position;
    sim.order_attack(&[attacker], master);
    let on = move |s: &Sim| s.arena.f[slave].focus == Some(attacker) || s.folk[slave].ai.orders.iter().any(|o| o.target == kenshi_game::sim::Target::Person(attacker));
    let took = run(&mut sim, 60.0, &on);
    println!(
        "{attacker} ({}) attacks master {master}: the slave set on it after {took:?} s, doing {:?}, its order {:?}",
        sim.display_name(attacker),
        sim.folk[slave].slave.as_ref().map(|s| s.doing),
        sim.folk[slave].ai.orders.first().map(|o| (o.task, o.target))
    );
    let a0 = sim.folk[slave].mover.position_units();
    let d0 = {
        let q = sim.folk[attacker].mover.position_units();
        (q[0] - a0[0]).hypot(q[2] - a0[2])
    };
    let hit = run(&mut sim, 30.0, &|s| s.arena.f[slave].focus.is_some());
    println!("then: {d0:.0} units from it; in a fight after {hit:?} s (focus {:?})", sim.arena.f[slave].focus);
    // 3: a slave of a short-range patrol ("Follow slavemaster", "Protect squad" (143), "attack
    // enemies of my slavemasters"): Protect squad scores none for an obedient slave (F038601),
    // so with no fight about it follows its master (171), never its cage (172)
    let list = squads(&sim);
    let Some((pl3, members3)) = list.iter().find(|(p, _)| *p != pl && *p != pl2).cloned() else { return };
    let patrol = pkg(&sim, "Patrol map (short range)");
    for &m in &members3 {
        sim.set_package(m, &patrol);
    }
    let faction3 = sim.folk[members3[0]].faction.clone().unwrap_or_default();
    let Some(slave3) = (0..sim.folk.len()).find(|&i| not_these(&sim, i) && !members3.contains(&i) && i != slave && i != attacker && sim.folk[i].platoon != Some(pl3)) else { return };
    sim.enslave(slave3, Some(pl3), &faction3);
    let at = sim.folk[members3[0]].mover.position;
    sim.folk[slave3].mover.position = [at[0] + 2.0, at[1], at[2]];
    sim.arena.f[slave3].mover.position = sim.folk[slave3].mover.position;
    let mut doing = std::collections::BTreeMap::new();
    for _ in 0..30 {
        run(&mut sim, 1.0, &|_| false);
        if let Some(s) = sim.folk[slave3].slave.as_ref() {
            *doing.entry(s.doing).or_insert(0) += 1;
        }
    }
    println!(
        "squad {pl3}: {members3:?} on Patrol map (short range); {slave3} ({}) its slave, state {}, obedient {:?}: seconds by slave goal {doing:?}, caged {}, following {:?}",
        sim.display_name(slave3),
        sim.slave_state(slave3),
        sim.folk[slave3].slave.as_ref().map(|s| s.obedient),
        sim.folk[slave3].prison.as_ref().is_some_and(|p| !p.out),
        sim.folk[slave3].escort
    );
}
