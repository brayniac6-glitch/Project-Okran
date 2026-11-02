//! Buying a town's building for sale (F044619): the buildings for sale in the zone and their
//! prices; one bought with too little money ("Can't afford"), then with enough: the money
//! paid, the player its owner (its doors too), its residents re-homed, not for sale any more,
//! its interior emptied (F037770: its furniture, containers and item spots gone, the building
//! itself kept); and a save's world put back, and the zone loaded again into another game
//! with that save, keep it emptied.
//! `cargo run --release -p kenshi-game --example buy_test -- <install> X Y`
use kenshi_game::buy_building::Bought;
use kenshi_game::sim::{PLAYER_FACTION, Sim};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    for _ in 0..30 {
        sim.step();
    }
    // (BUY_TEST_MOUNTED=1) F037770 on each building with zone buildings inside it (the data's
    // are all mounted turrets and searchlights, e.g. 45 9's Y-House with four Mounted
    // Crossbows): those mounted kept, with their turrets and lamps
    if std::env::var("BUY_TEST_MOUNTED").is_ok() {
        let hosts: Vec<usize> = (0..sim.placed.len()).filter(|&h| sim.placed[h].handle.is_some() && sim.placed.iter().any(|q| q.parent == sim.placed[h].handle)).collect();
        assert!(!hosts.is_empty(), "no building with zone buildings inside");
        for h in hosts {
            let inside: Vec<usize> = (0..sim.placed.len()).filter(|&q| sim.placed[q].parent == sim.placed[h].handle).collect();
            let state = |sim: &Sim| -> Vec<(usize, bool, usize)> {
                inside
                    .iter()
                    .map(|&q| {
                        let f: Vec<usize> = (0..sim.furn.len()).filter(|&f| sim.furn[f].placement == q).collect();
                        let turrets = sim.arena.turrets.iter().filter(|t| t.furniture.is_some_and(|k| f.contains(&k))).count();
                        (q, f.iter().all(|&k| !sim.furn[k].gone) && !f.is_empty(), turrets)
                    })
                    .collect()
            };
            let before = state(&sim);
            let gone_before = sim.furn.iter().filter(|k| k.placement == h && k.gone).count();
            sim.destroy_interior(h);
            let after = state(&sim);
            let gone = sim.furn.iter().filter(|k| k.placement == h && k.gone).count();
            for &q in &inside {
                let name = sim.data.get(&sim.placed[q].building).map_or("?", |r| r.name.as_str());
                println!("host {h}: inside {q} {name} mounted {}", sim.placed[q].mounted.is_some());
            }
            println!("host {h}: its furniture gone {gone_before} -> {gone}; inside (placement, its furniture there, turrets) before {before:?} after {after:?}");
            assert_eq!(before, after);
            assert!(after.iter().all(|a| a.1));
        }
        println!("PASS: mounted kept");
        return;
    }
    let sale: Vec<usize> = (0..sim.placed.len()).filter(|&p| sim.building_for_sale(p)).collect();
    for &p in &sale {
        let name = sim.data.get(&sim.placed[p].building).map_or("?", |r| r.name.as_str());
        let living = sim.folk.iter().filter(|q| q.home == Some(p)).count();
        println!("for sale: {p} {name} c.{} owner {:?} residents {:?} living {living}", sim.building_price(p), sim.placement_owner(p), sim.placed[p].residents);
    }
    // the one with the most living there (else the first), of those with furniture
    let furnished = |sim: &Sim, p: usize| sim.furn.iter().any(|f| f.placement == p);
    let pick: Vec<usize> = if sale.iter().any(|&p| furnished(&sim, p)) { sale.iter().copied().filter(|&p| furnished(&sim, p)).collect() } else { sale.clone() };
    let Some(&p) = pick.iter().max_by_key(|&&p| (sim.folk.iter().filter(|q| q.home == Some(p)).count(), usize::MAX - p)) else {
        println!("FAIL: nothing for sale");
        std::process::exit(1);
    };
    let price = sim.building_price(p);
    let living: Vec<usize> = sim.folk.iter().filter(|q| q.home == Some(p)).map(|q| q.id).collect();
    sim.money = price - 1;
    let r = sim.buy_building(p);
    println!("with c.{}: {r:?} {:?}", price - 1, sim.messages.last());
    assert_eq!(r, Bought::CantAfford(price));
    assert!(sim.building_for_sale(p));
    // what its interior holds (F037770's +0xe8 map and +0x128 list)
    let report = |sim: &Sim, what: &str| {
        let furn: Vec<&str> = sim.furn.iter().filter(|f| f.placement == p && !f.gone).map(|f| f.name.as_str()).collect();
        let gone = sim.furn.iter().filter(|f| f.placement == p && f.gone).count();
        let boxes = sim.boxes.iter().filter(|b| b.at.placement == p && !b.gone).count();
        let boxes_gone = sim.boxes.iter().filter(|b| b.at.placement == p && b.gone && b.inventory.sections.iter().all(|s| s.items.is_empty())).count();
        let spots = sim.spots.iter().filter(|s| s.placement == p).count();
        let spots_live = sim.spots.iter().filter(|s| s.placement == p && (s.item.is_some() || s.due.is_finite())).count();
        let lights = sim.town_lights.iter().filter(|l| sim.furn[l.0].placement == p).count();
        let machines = sim.town_machines.keys().filter(|&&f| sim.furn[f].placement == p).count();
        println!("{what}: furniture {} {furn:?}, gone {gone}; containers {boxes}, gone {boxes_gone}; item spots {spots}, live {spots_live}; lamps {lights}, machines {machines}", furn.len());
        (furn.len(), gone, boxes, spots_live)
    };
    for _ in 0..30 {
        sim.step();
    }
    let before = report(&sim, "before");
    sim.money = price + 5;
    let r = sim.buy_building(p);
    println!("with c.{}: {r:?} {:?}, money left {}", price + 5, sim.messages.last(), sim.money);
    assert_eq!(r, Bought::Done);
    assert_eq!(sim.money, 5);
    assert_eq!(sim.placement_owner(p).as_deref(), Some(PLAYER_FACTION));
    assert!(!sim.building_for_sale(p));
    for d in (0..sim.door_states.len()).filter(|&d| sim.door_states[d].door.placement == p) {
        println!("door {d}: owner {:?} phase {}", sim.door_owner(d), sim.door_states[d].phase);
        assert_eq!(sim.door_owner(d).as_deref(), Some(PLAYER_FACTION));
    }
    for &id in &living {
        let q = &sim.folk[id];
        println!("resident {id}: home {:?} orders {:?}", q.home, q.ai.orders.iter().map(|t| t.task).collect::<Vec<_>>());
        assert_ne!(q.home, Some(p));
    }
    // F037770: emptied but for the building itself (a machine, lamp or storage it is)
    let after = report(&sim, "after");
    let own = |sim: &Sim| sim.furn.iter().filter(|f| f.placement == p && !f.gone).all(|f| f.record == sim.placed[p].building);
    assert!(own(&sim) && after.2 <= 1 && after.3 == 0 && after.1 == before.0 - after.0);
    // bought again: not for sale
    assert_eq!(sim.buy_building(p), Bought::NotForSale);
    // the zone's buildings inside it (its "isInsideBuilding"), and those of them mounted (kept)
    let inside: Vec<usize> = (0..sim.placed.len()).filter(|&q| sim.placed[p].handle.is_some() && sim.placed[q].parent == sim.placed[p].handle).collect();
    let mounted = inside.iter().filter(|&&q| sim.placed[q].mounted.is_some()).count();
    println!("zone buildings inside: {} (mounted {mounted})", inside.len());
    // nobody uses, goes to or plans for a destroyed piece (its users let go, F037770)
    let users = |sim: &Sim| -> Vec<String> {
        let gone = |f: usize| sim.furn.get(f).is_some_and(|k| k.gone);
        let on = |t: &kenshi_game::sim::Target| matches!(t, kenshi_game::sim::Target::Furniture(f) if gone(*f));
        let mut out = Vec::new();
        for q in &sim.folk {
            let tasks = q.ai.queue.iter().chain(q.ai.current.iter()).chain(q.ai.orders.iter()).chain(q.ai.goals.iter()).chain(q.ai.jobs.iter().flatten());
            let on_tasks: Vec<u16> = tasks.filter(|t| on(&t.target) || on(&t.target2)).map(|t| t.task).collect();
            let used = [q.operating.is_some_and(gone), q.bed.is_some_and(gone), q.reserved_bed.is_some_and(gone), q.prison.as_ref().is_some_and(|pr| !pr.out && gone(pr.cage)), q.ai.running.as_ref().is_some_and(|r| on(&r.1))];
            if !on_tasks.is_empty() || used.iter().any(|&u| u) {
                out.push(format!("{} {}: tasks {on_tasks:?} (operating, bed, reserved, cage, running) {used:?}", q.id, q.name));
            }
        }
        out
    };
    // (the step running when its plan was let go stops at the AI's next update, F036917)
    println!("at the buy: {:?}", users(&sim));
    for n in 1..=300 {
        sim.step();
        if n % 10 == 0 || n < 10 {
            let u = users(&sim);
            assert!(u.is_empty(), "step {n}: using destroyed furniture: {u:?}");
        }
    }
    println!("300 steps on: nobody uses, goes to or plans for the destroyed furniture");
    assert!(sim.folk.iter().all(|q| q.home != Some(p)));
    let stepped = report(&sim, "300 steps on");
    assert_eq!(stepped, after);
    // a save put back into a new game of the zone: still the player's, still emptied
    let save = sim.snapshot((zx, zy), |_| None);
    let key = kenshi_game::buy_building::key_of(&sim.placed[p]);
    let mut again = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    again.no_spawns();
    again.restore(&save);
    for _ in 0..30 {
        again.step();
    }
    let q = (0..again.placed.len()).find(|&q| kenshi_game::buy_building::key_of(&again.placed[q]) == key).expect("the building again");
    assert_eq!(q, p);
    assert!(again.bought(p));
    let loaded = report(&again, "after the save");
    assert!(own(&again) && loaded == after);
    // the zone loaded again into a game loaded elsewhere (a neighbour zone) with the save
    let mut far = Sim::load(std::path::Path::new(&a[0]), zx + 2, zy, 0, &["player:1".to_string()]);
    far.no_spawns();
    far.restore(&save);
    let res = kenshi_io::resources::Resources::index(std::path::Path::new(&a[0]));
    let off = far.add_zone(zx, zy, &res);
    let q = (0..far.placed.len()).find(|&q| kenshi_game::buy_building::key_of(&far.placed[q]) == key).expect("the building in the zone loaded");
    println!("zone loaded at {off}: the building is {q}, bought {}", far.bought(q));
    let gone = far.furn.iter().filter(|f| f.placement == q).all(|f| f.gone || f.record == far.placed[q].building);
    let boxes = far.boxes.iter().filter(|b| b.at.placement == q && !b.gone).count();
    let spots = far.spots.iter().filter(|s| s.placement == q && (s.item.is_some() || s.due.is_finite())).count();
    println!("zone loaded: furniture all gone {gone}, containers {boxes}, live spots {spots}");
    assert!(far.bought(q) && gone && boxes <= 1 && spots == 0);
    println!("PASS: bought {p} for c.{price}");
}
