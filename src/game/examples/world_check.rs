//! The world's people in a zone over a while (headless): who spawns, whether they move, and
//! whether those who are enemies fight when they meet:
//! `cargo run --release -p kenshi-game --example world_check -- <install> X Y [seconds] [extras...]`
//! Every 60 s: people alive, squads, how many have moved, fighting; at the end each pair of
//! enemy factions that came within 300 units, how long they stood that near and how long they
//! fought, and the people who never moved.
//! WORLD_CHECK_WEDGE=1: for each person, the longest stretch with a path to walk and no progress
//! (staying within 1 m of where the stretch began; WORLD_CHECK_WEDGE=near: its distance to the
//! path's goal not reaching a new least by 0.1 m), the worst 15 listed.
use kenshi_game::sim::Sim;
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(900.0, |s| s.parse().unwrap());
    let mut extras: Vec<String> = a.iter().skip(4).cloned().collect();
    if !extras.iter().any(|e| e.starts_with("player:")) {
        extras.push("player:1".to_string());
    }
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &extras);
    let name = |sim: &Sim, f: &Option<String>| f.as_deref().and_then(|f| sim.data.get(f)).map_or("-".to_string(), |r| r.name.clone());
    let mut first_at: Vec<Option<[f32; 3]>> = Vec::new();
    let mut moved: Vec<f32> = Vec::new();
    // (faction a, faction b) -> (seconds near, seconds fighting each other)
    let mut meetings: BTreeMap<(String, String), (f32, f32)> = BTreeMap::new();
    let mut last_report = 0.0;
    let mut last_check = 0.0;
    let wedge = std::env::var("WORLD_CHECK_WEDGE").is_ok();
    // WORLD_CHECK_TRACE=id,id: those people's walk every 5 s
    let trace: Vec<usize> = std::env::var("WORLD_CHECK_TRACE").map_or(Vec::new(), |v| v.split(',').filter_map(|x| x.parse().ok()).collect());
    // per person: (goal, least distance, since), longest stretch (s, from, to, where, goal)
    let mut stretch: Vec<Option<([f32; 3], f32, f32, [f32; 3])>> = Vec::new();
    let near_only = std::env::var("WORLD_CHECK_WEDGE").is_ok_and(|v| v == "near");
    let mut worst: Vec<(f32, f32, f32, [f32; 3], [f32; 3])> = Vec::new();
    while sim.t < seconds {
        sim.step();
        if wedge {
            stretch.resize(sim.folk.len(), None);
            worst.resize(sim.folk.len(), (0.0, 0.0, 0.0, [0.0; 3], [0.0; 3]));
            for p in &sim.folk {
                let walking = p.pathing.follow.is_some() && !p.dead && !p.down && !p.away;
                let goal = p.pathing.goal.filter(|_| walking);
                let Some(g) = goal else {
                    stretch[p.id] = None;
                    continue;
                };
                let q = p.mover.position;
                let dist = (q[0] - g[0]).hypot(q[2] - g[2]);
                let e = stretch[p.id].get_or_insert((g, dist, sim.t, q));
                // progress: nearer the goal than ever by 0.1 m (WORLD_CHECK_WEDGE=near), or
                // (default) 1 m away from where the stretch began: a detour counts as moving
                let moved_on = if near_only { dist < e.1 - 0.1 } else { (q[0] - e.3[0]).hypot(q[2] - e.3[2]) > 1.0 };
                if e.0 != g || moved_on {
                    *e = (g, dist, sim.t, q);
                }
                if trace.contains(&p.id) && (sim.t * 10.0).round() as i64 % 50 == 0 {
                    println!("    trace {} t {:.1}: at [{:.1}, {:.1}] goal [{:.1}, {:.1}] dist {:.1} speed {:.1} task {:?}", p.id, sim.t, q[0], q[2], g[0], g[2], dist, p.mover.velocity[0].hypot(p.mover.velocity[2]), p.ai.current.as_ref().map(|c| c.task));
                }
                let len = sim.t - e.2;
                if len > worst[p.id].0 {
                    worst[p.id] = (len, e.2, sim.t, q, g);
                }
            }
        }
        // each one's farthest from where it was first seen
        first_at.resize(sim.folk.len(), None);
        moved.resize(sim.folk.len(), 0.0);
        for p in &sim.folk {
            let q = p.mover.position_units();
            let s = *first_at[p.id].get_or_insert(q);
            moved[p.id] = moved[p.id].max((q[0] - s[0]).hypot(q[2] - s[2]));
        }
        if sim.t - last_check >= 1.0 {
            last_check = sim.t;
            // enemy factions standing within 300 units of each other, and whether they fight
            let live: Vec<usize> = (0..sim.folk.len()).filter(|&i| !sim.folk[i].dead && !sim.folk[i].down && !sim.folk[i].away && sim.folk[i].prison.is_none()).collect();
            let mut near_pairs: BTreeMap<(String, String), bool> = BTreeMap::new();
            for &i in &live {
                for &j in &live {
                    if i >= j {
                        continue;
                    }
                    let (fi, fj) = (sim.folk[i].faction.clone(), sim.folk[j].faction.clone());
                    if fi == fj {
                        continue;
                    }
                    let enemy = fi.as_deref().and_then(|f| sim.relations.get(f)).is_some_and(|r| r.is_enemy(fj.as_deref()));
                    if !enemy {
                        continue;
                    }
                    let (p, q) = (sim.folk[i].mover.position_units(), sim.folk[j].mover.position_units());
                    if (p[0] - q[0]).hypot(p[2] - q[2]) > 300.0 {
                        continue;
                    }
                    let mut key = (name(&sim, &fi), name(&sim, &fj));
                    if key.0 > key.1 {
                        key = (key.1, key.0);
                    }
                    let fight = |x: usize, y: usize| {
                        let f = &sim.arena.f[x];
                        f.active && (f.focus == Some(y) || f.combat.target == Some(y))
                    };
                    let e = near_pairs.entry(key).or_insert(false);
                    *e |= fight(i, j) || fight(j, i);
                }
            }
            for (k, fought) in near_pairs {
                let e = meetings.entry(k).or_insert((0.0, 0.0));
                e.0 += 1.0;
                if fought {
                    e.1 += 1.0;
                }
            }
        }
        if sim.t - last_report >= 60.0 {
            last_report = sim.t;
            let alive = sim.folk.iter().filter(|p| !p.dead && !p.away).count();
            let squads = sim.population.as_ref().map_or(0, |p| p.squads.len());
            let moving = sim.folk.iter().filter(|p| !p.dead && moved[p.id] > 50.0).count();
            let fighting = (0..sim.folk.len()).filter(|&i| sim.arena.f[i].active).count();
            let down = sim.folk.iter().filter(|p| p.down && !p.dead).count();
            let dead = sim.folk.iter().filter(|p| p.dead).count();
            println!("t {:5.0}: {alive} alive ({} spawned), {squads} roaming squads, {moving} have moved 50+, {fighting} fighting, {down} down, {dead} dead", sim.t, sim.folk.len());
            // who fights whom now (attacker's faction -> target's)
            let mut pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
            for i in 0..sim.folk.len() {
                let f = &sim.arena.f[i];
                if !f.active {
                    continue;
                }
                if let Some(t) = f.focus.or(f.combat.target) {
                    if sim.folk[i].faction == sim.folk[t].faction && std::env::var("WORLD_CHECK_SAME").is_ok() {
                        println!("    same side: {i} (team {}, platoon {:?}, foes {:?}) -> {t} (team {}, platoon {:?}); focus {:?} target {:?}", f.team, sim.folk[i].platoon, f.foes, sim.arena.f[t].team, sim.folk[t].platoon, f.focus, f.combat.target);
                    }
                    *pairs.entry((name(&sim, &sim.folk[i].faction), name(&sim, &sim.folk[t].faction))).or_default() += 1;
                }
            }
            if !pairs.is_empty() {
                println!("    fights: {pairs:?}");
            }
            // WORLD_CHECK_FACTIONS: the people by faction
            if std::env::var("WORLD_CHECK_FACTIONS").is_ok() {
                let mut by: BTreeMap<String, usize> = BTreeMap::new();
                for p in sim.folk.iter().filter(|p| !p.dead && !p.away) {
                    *by.entry(name(&sim, &p.faction)).or_default() += 1;
                }
                println!("    {by:?}");
            }
        }
    }
    println!("enemies meeting within 300 units (seconds near / seconds fighting each other):");
    for ((a, b), (near, fought)) in &meetings {
        println!("  {a} vs {b}: {near:.0} / {fought:.0}");
    }
    let still: Vec<String> = sim
        .folk
        .iter()
        .filter(|p| !p.player && !p.dead && !p.down && p.prison.is_none() && moved[p.id] < 5.0)
        .map(|p| format!("{} ({}, goal {:?})", p.id, name(&sim, &p.faction), p.ai.current.as_ref().map(|c| c.task)))
        .collect();
    println!("{} never moved: {}", still.len(), still.iter().take(25).cloned().collect::<Vec<_>>().join(", "));
    if wedge {
        let mut order: Vec<usize> = (0..worst.len()).collect();
        order.sort_by(|&a, &b| worst[b].0.total_cmp(&worst[a].0).then(a.cmp(&b)));
        println!("longest stretch with a path and no progress, per person (worst 15 of {}):", worst.len());
        for &i in order.iter().take(15) {
            let (len, from, to, at, g) = worst[i];
            let p = &sim.folk[i];
            println!("  {i} ({}): {len:.1} s, t {from:.1}..{to:.1}, at [{:.1}, {:.1}] goal [{:.1}, {:.1}], moved {:.0}, on screen {}, now {:?}", name(&sim, &p.faction), at[0], at[2], g[0], g[2], moved[i], p.on_screen, p.ai.current.as_ref().map(|c| c.task));
        }
        let over = |s: f32| worst.iter().filter(|w| w.0 >= s).count();
        println!("  people with a stretch of 5 s or more: {}, 10 s: {}, 30 s: {}", over(5.0), over(10.0), over(30.0));
    }
    eprintln!("wall sweeps {} stuck {}", kenshi_world::navmesh::SWEEPS.load(std::sync::atomic::Ordering::Relaxed), kenshi_world::navmesh::STUCK.load(std::sync::atomic::Ordering::Relaxed));
}
