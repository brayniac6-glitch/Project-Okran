//! "Getting a weapon" (headless): an unarmed townsman with the goal "Don't be unarmed" (task 42)
//! and a weapon lying 30 units off (or, with `body`, a dead man with a weapon there instead):
//! whether Finding weapon (F050278) sends him for it, Collecting item picks it up (Task_Pickup)
//! or loots it off the body (Task_Loot_AI), and the fighter takes it up; then the weapon put in
//! his main grid and Equipping weapon (task 6, Task_EquipBestWeapon F031213) ordered: whether it
//! goes back to a weapon slot and is drawn.
//! `cargo run --release -p kenshi-game --example weapon_find -- <install> X Y [ground|body] [seconds]`
use kenshi_ai::task_system::Task;
use kenshi_game::sim::{Sim, Target};
use kenshi_game::weapons::{EQUIPPING_WEAPON, GETTING_A_WEAPON};
use kenshi_world::navmesh::METRES;
use std::path::Path;

fn weapons(sim: &Sim, i: usize) -> Vec<(String, String)> {
    let inv = &sim.folk[i].inventory;
    inv.sections.iter().flat_map(|s| s.items.iter().filter(|i| i.item.kind == Some(kenshi_data::ItemType::Weapon)).map(move |i| (s.name.to_string(), i.item.name.clone()))).collect()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let body_case = a.get(3).is_some_and(|s| s == "body");
    let seconds: f32 = a.get(4).map_or(120.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    // (testing) no roaming squads or new nests
    sim.no_spawns();
    sim.step();
    let human = |sim: &Sim, i: usize| {
        let p = &sim.folk[i];
        !p.player && !p.dead && !p.down && !p.away && p.race.is_none() && p.carried_by.is_none()
    };
    // the townsman: the first one carrying a weapon, one outdoors first (it is taken off him)
    let armed = |sim: &Sim, i: usize| human(sim, i) && !weapons(sim, i).is_empty();
    let Some(me) = (0..sim.folk.len()).find(|&i| armed(&sim, i) && sim.folk[i].inside.is_none()).or_else(|| (0..sim.folk.len()).find(|&i| armed(&sim, i))) else {
        println!("nobody armed here: {:?}", (0..sim.folk.len()).map(|i| (i, sim.folk[i].race.is_some(), sim.folk[i].inside, weapons(&sim, i).len())).collect::<Vec<_>>());
        return;
    };
    let mut taken = vec![];
    for s in 0..sim.folk[me].inventory.sections.len() {
        while let Some(k) = sim.folk[me].inventory.sections[s].items.iter().position(|i| i.item.kind == Some(kenshi_data::ItemType::Weapon)) {
            taken.push(sim.folk[me].inventory.take(s, k).unwrap());
        }
    }
    sim.equip(me);
    let weapon = taken[0].clone();
    // stood in the open: on the walking mesh by the nearest town's centre
    let here = sim.folk[me].mover.position_units();
    let centre = sim.towns.iter().map(|t| t.position).min_by(|a, b| (a[0] - here[0]).hypot(a[2] - here[2]).total_cmp(&(b[0] - here[0]).hypot(b[2] - here[2]))).unwrap_or(here);
    if let Some((_, q)) = sim.nav.closest_point(centre.map(|v| v * METRES), 50.0) {
        sim.folk[me].mover.position = q;
        sim.arena.f[me].mover.position = q;
    }
    let at = sim.folk[me].mover.position_units();
    let spot = [[30.0f32, 0.0], [-30.0, 0.0], [0.0, 30.0], [0.0, -30.0]]
        .iter()
        .find_map(|o| sim.nav.closest_point([at[0] + o[0], at[1], at[2] + o[1]].map(|v| v * METRES), 2.0).map(|(_, q)| q.map(|v| v / METRES)))
        .unwrap_or(at);
    let mut body = None;
    if body_case {
        // a dead man (one of another faction, else anyone) with the weapon in his hip slot
        let b = (0..sim.folk.len()).find(|&i| i != me && human(&sim, i) && sim.folk[i].faction != sim.folk[me].faction).or_else(|| (0..sim.folk.len()).find(|&i| i != me && human(&sim, i))).expect("a body");
        sim.folk[b].mover.position = spot.map(|v| v * METRES);
        sim.arena.f[b].mover.position = sim.folk[b].mover.position;
        sim.knock_out(b);
        sim.folk[b].dead = true;
        let inv = &mut sim.folk[b].inventory;
        for s in 0..inv.sections.len() {
            inv.sections[s].items.retain(|i| i.item.kind != Some(kenshi_data::ItemType::Weapon));
        }
        inv.add(weapon.clone(), true);
        println!("body {b} ({}) dead at {spot:.0?} with {:?}", sim.folk[b].name, weapons(&sim, b));
        body = Some(b);
    } else {
        sim.next_ground += 1;
        let id = sim.next_ground;
        sim.ground.push(kenshi_game::loot::GroundItem { id, item: weapon.clone(), at: spot, yaw: 0.0 });
        println!("{} lies at {spot:.0?} (ground item {id})", weapon.name);
    }
    // the goal "Don't be unarmed" (an urgent job, as the bodyguards' packages give it)
    sim.folk[me].ai.jobs[3].push(Task { task: GETTING_A_WEAPON, classification: 3, target: Target::None, target2: Target::None, priority: 10.0, pos: [0.0; 3], hours: (0, 100) });
    println!(
        "townsman {me} ({}) at {at:.0?}, {:.0} units off; weapons {:?}, fighter wields {:?}",
        sim.folk[me].name,
        (spot[0] - at[0]).hypot(spot[2] - at[2]),
        weapons(&sim, me),
        sim.arena.f[me].wielded.category
    );
    let end = sim.t + seconds;
    let mut last = String::new();
    let mut armed_at = None;
    while sim.t < end {
        sim.step();
        let p = &sim.folk[me];
        let state = format!(
            "goal {:?} steps {:?} orders {:?}; weapons {:?}; wields {:?}; looting {:?}, looted {}",
            p.ai.current.as_ref().map(|g| (g.task, g.target)),
            p.ai.queue.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>(),
            p.ai.orders.iter().map(|s| s.task).collect::<Vec<_>>(),
            weapons(&sim, me),
            sim.arena.f[me].wielded.category,
            p.loot.map(|l| l.0),
            body.is_some_and(|b| sim.looted_by.contains(&(me, b)))
        );
        if state != last {
            println!("t {:.1}: at {:.0?}: {state}", sim.t, p.mover.position_units());
            last = state;
        }
        if armed_at.is_none() && sim.has_weapon(me) && !sim.folk[me].ai.queue.iter().any(|s| s.task == 3) {
            armed_at = Some(sim.t);
            break;
        }
    }
    println!("armed: {:?} (ground items left at the spot: {})", armed_at, sim.ground.iter().filter(|g| g.at == spot).count());
    if armed_at.is_none() {
        return;
    }
    // Equipping weapon ordered with the weapon in the main grid
    let inv = &mut sim.folk[me].inventory;
    let (s, k) = (0..inv.sections.len()).find_map(|s| inv.sections[s].items.iter().position(|i| i.item.name == weapon.name).map(|k| (s, k))).unwrap();
    let w = inv.take(s, k).unwrap();
    let main = inv.section("main").unwrap();
    assert!(inv.add_to(main, w).is_ok());
    sim.folk[me].weapon_out = false;
    sim.step();
    println!("weapon put in the main grid: weapons {:?}, wields {:?}, out {}", weapons(&sim, me), sim.arena.f[me].wielded.category, sim.folk[me].weapon_out);
    sim.folk[me].ai.orders.push(Task { task: EQUIPPING_WEAPON, classification: 3, target: Target::None, target2: Target::None, priority: 10.0, pos: [0.0; 3], hours: (0, 100) });
    for _ in 0..240 {
        sim.step();
        let p = &sim.folk[me];
        if p.drawn.is_some() {
            println!("t {:.1}: drawn {:?}, out {}; weapons {:?}; wields {:?}", sim.t, p.drawn, p.weapon_out, weapons(&sim, me), sim.arena.f[me].wielded.category);
            break;
        }
    }
    for _ in 0..180 {
        sim.step();
    }
    let p = &sim.folk[me];
    println!("3 s later: drawn {:?}, out {}; wields {:?}", p.drawn, p.weapon_out, sim.arena.f[me].wielded.category);
}
