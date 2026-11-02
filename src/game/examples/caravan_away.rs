//! A caravan off-screen (headless): the zone's wandering traders (Package_WanderingTrader) are
//! found, the player's squad is moved 4 zones away so their platoons are unloaded, and an away
//! caravan's squad walks to the town its package heads for (UnloadedPlatoon::update F045434, job
//! 5 from the package's "unloaded func", its target the AI's mission town F028571 -> the
//! wandering trader's town, F028938) and stands there (the package is not run off-screen):
//! `cargo run --release -p kenshi-game --example caravan_away -- <install> X Y [seconds]`
//! (KENSHI_WORLD_DEBUG=1 prints the unloading and the arrival.)
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(3000.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    let players: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    let home = sim.folk[players[0]].mover.position_units();
    // the caravans: with a town to head for
    let mut caravan = None;
    // (the caravans are the population's roaming squads: spawns on till one heads out)
    while sim.t < 900.0 && caravan.is_none() {
        sim.step();
        // a kept one (a town's residents or bar squads, F045424): a wandering squad that is not
        // kept is destroyed 60 s off-screen
        let wanderer = |id: usize| sim.population.as_ref().is_some_and(|pop| pop.squads.iter().any(|(m, _, _)| m.contains(&id))) || sim.nests.iter().any(|n| n.members.contains(&id));
        caravan = sim.folk.iter().find(|p| !p.dead && !p.away && !wanderer(p.id) && p.caravan.as_ref().is_some_and(|c| c.target.is_some() && c.target != p.town)).map(|p| p.id);
    }
    let Some(c) = caravan else {
        println!("no caravan heading out by t {:.0}", sim.t);
        return;
    };
    // (testing) then no more roaming squads or new nests
    sim.no_spawns();
    let target = sim.folk[c].caravan.as_ref().and_then(|cv| cv.target).unwrap();
    let tp = sim.towns[target].position;
    let me = sim.folk[c].mover.position_units();
    println!(
        "t {:.0}: caravan {c} ({}, platoon {:?}) in {:?} at {:?} heads for {} at {:?} ({:.0} away)",
        sim.t,
        sim.display_name(c),
        sim.folk[c].platoon,
        sim.folk[c].town.map(|t| sim.towns[t].name.clone()),
        me.map(|v| v as i32),
        sim.towns[target].name,
        tp.map(|v| v as i32),
        (tp[0] - me[0]).hypot(tp[2] - me[2])
    );
    // the player's squad 4 zones away (the other way from the caravan's town)
    let side = if tp[0] > home[0] { -1.0 } else { 1.0 };
    let to = [home[0] + side * 4.0 * kenshi_world::ZONE_SIZE, home[1], home[2]];
    for (j, &i) in players.iter().enumerate() {
        let spot = [to[0] + j as f32 * 20.0, to[1], to[2]];
        sim.folk[i].mover.position = spot.map(|v| v * 0.1);
        sim.arena.f[i].mover.position = sim.folk[i].mover.position;
    }
    println!("t {:.0}: the player's squad moved to {:?}", sim.t, to.map(|v| v as i32));
    let start = sim.t;
    let mut last = String::new();
    let mut reached = None;
    while sim.t < start + seconds {
        sim.step();
        sim.messages.clear();
        sim.said.clear();
        sim.npc_talks.clear();
        sim.arena.sh.hits.clear();
        let Some(k) = sim.folk[c].world_squad.filter(|_| sim.folk[c].away) else { continue };
        let s = &sim.world.squads[k];
        let d = (tp[0] - s.pos[0]).hypot(tp[2] - s.pos[2]);
        if sim.tick.is_multiple_of(60 * 60) || (reached.is_none() && d < 1.0) {
            let line = format!("squad {k} {} job {} at {:?} route {} {:.0} from {}", if s.active { "loaded" } else { "unloaded" }, s.job, s.pos.map(|v| v as i32), s.route.len(), d, sim.towns[target].name);
            if line != last {
                println!("t {:.0}: {line}", sim.t);
                last = line;
            }
        }
        if reached.is_none() && d < 1.0 {
            reached = Some(sim.t);
            println!("t {:.0}: caravan squad {k} reached {} off-screen ({:.0} s after leaving the loaded zones' reach)", sim.t, sim.towns[target].name, sim.t - start);
        }
        // standing there a while: still there, still unloaded
        if reached.is_some_and(|r| sim.t > r + 120.0) {
            println!("t {:.0}: squad {k} {} at {:?}, {:.0} from {}", sim.t, if s.active { "loaded" } else { "unloaded" }, s.pos.map(|v| v as i32), d, sim.towns[target].name);
            break;
        }
    }
    if reached.is_none() {
        println!("not there by t {:.0}", sim.t);
    }
}
