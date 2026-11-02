//! Orders refused aloud (F039262, kenshi_game::order_refusal), headless: a player squad given
//! orders it can't carry out says Kenshi's lines (or the log does), and the order isn't taken;
//! the lines are said at most once in 5 units (F039206's timer):
//! `cargo run --release -p kenshi-game --example order_refusals -- <install> 20 32`
use kenshi_game::order_refusal as r;
use kenshi_game::sim::{Sim, Target};
use std::path::Path;

/// Steps on until F039206's wait (5 units of game hours x 3600 / 33 x 0.5) is over.
fn wait(sim: &mut Sim) {
    let from = sim.hours_gone();
    while (sim.hours_gone() - from) * 3600.0 / 33.0 * 0.5 <= 5.5 {
        sim.step();
    }
}

fn said(sim: &mut Sim, what: &str) {
    let lines: Vec<(usize, String)> = sim.said.drain(..).collect();
    let log: Vec<String> = sim.messages.drain(..).collect();
    println!("{what}: said {lines:?} log {log:?}");
}

/// Both arms (`sides` 1, 2: Character +0x5be, +0x5bd) out of use.
fn break_arms(sim: &mut Sim, id: usize, sides: &[i32]) {
    for p in sim.arena.f[id].medical.parts.iter_mut() {
        if p.kind == 2 && sides.contains(&p.side) {
            p.flesh = -1000.0;
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:3".to_string()]);
    // (testing) no roaming squads or new nests: a random squad can't wander into the test
    sim.no_spawns();
    for _ in 0..60 {
        sim.step();
    }
    let squad: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    let (me, mate) = (squad[0], squad[1]);
    let other = sim.folk.iter().find(|p| !p.player && !p.dead && p.race.is_none()).map(|p| p.id).unwrap();
    said(&mut sim, "start");
    // the kits gone: no medkit, splint kit nor repair kit
    for &i in &squad {
        for s in sim.folk[i].inventory.sections.iter_mut() {
            s.items.clear();
        }
    }
    for (task, name) in [(r::FIRST_AID, "first aid"), (r::SPLINTING, "splint"), (r::ROBOTICS, "robotics"), (r::MEDIC, "medic")] {
        println!("{name} ({task:#x}): {:?}", sim.order_refusal(me, task, Target::Person(mate)));
    }
    sim.order_first_aid(&[me], mate);
    println!("first aid taken: {:?}", sim.folk[me].first_aid);
    said(&mut sim, "first aid with no medkit");
    // the timer: a second refusal at once is not said (but still refused)
    sim.order_splint(&[me], mate);
    said(&mut sim, "splint at once");
    wait(&mut sim);
    sim.order_splint(&[me], mate);
    said(&mut sim, "splint after the wait");
    // arms: the second arm (+0x166) out of use: no carrying, still fighting
    wait(&mut sim);
    break_arms(&mut sim, me, &[1]);
    println!("one arm: attack {:?}, lift {:?}", sim.order_refusal(me, r::ATTACKING, Target::Person(other)), sim.order_refusal(me, r::LIFTING, Target::Person(other)));
    sim.order_kidnap(&[me], other);
    println!("kidnap taken: {:?}", sim.folk[me].pickup);
    said(&mut sim, "kidnap with the arm broken");
    // both arms: no attack
    wait(&mut sim);
    break_arms(&mut sim, me, &[1, 2]);
    let ids = sim.refuse_orders(&[me, mate], r::ATTACKING_TARGET, Target::Person(other));
    println!("attack given to {ids:?} (of [{me}, {mate}])");
    said(&mut sim, "attack with both arms broken");
    for t in r::SHOOTING {
        println!("shooting {t:#x}: {:?}", sim.order_refusal(me, t, Target::Person(other)));
    }
    // staying close to oneself: refused, nothing said
    println!("stay close to self: {:?}; to another: {:?}", sim.order_refusal(mate, r::STAYING_CLOSE, Target::Person(mate)), sim.order_refusal(mate, r::STAYING_CLOSE, Target::Person(me)));
    // prospecting: outdoors on the ground, then (testing) as if inside a building
    println!("prospect outdoors: {:?} (on solid ground {})", sim.order_refusal(mate, r::PROSPECTING, Target::None), sim.on_solid_ground(mate));
    let inside = sim.folk[mate].inside;
    wait(&mut sim);
    sim.folk[mate].inside = Some(0);
    sim.order_prospect(&[mate]);
    println!("prospect taken inside: {:?}", sim.prospect_status(mate));
    said(&mut sim, "prospect inside");
    sim.folk[mate].inside = inside;
    // talking: the player's people talk; one of a "dumb" CHARACTER can't (the log says so)
    println!("talk: {:?}", sim.order_refusal(mate, r::TALKING, Target::Person(other)));
    let dumb = sim.data.of_type(kenshi_data::ItemType::Character).find(|g| g.bools.get("dumb").copied().unwrap_or(false)).map(|g| (g.string_id.clone(), g.name.clone()));
    println!("a dumb CHARACTER: {dumb:?}");
    if let Some((sid, _)) = dumb {
        let was = sim.folk[mate].character.replace(sid);
        let ids = sim.refuse_orders(&[mate], r::TALKING, Target::Person(other));
        println!("talk given to {ids:?}");
        said(&mut sim, "talk by a dumb one");
        sim.folk[mate].character = was;
    }
}
