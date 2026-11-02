//! The message log's death and research lines: three of the player's squad killed, one starved
//! (hunger under 0), one bled out (blood under minus its most), one killed outright (a vital part
//! gone, F044601's "{1} is dead."); then a research finished at a bench ("Research complete: {1}",
//! F046264). Prints the lines the sim gave.
//! `cargo run --release -p kenshi-game --example message_lines -- <install> X Y`
use kenshi_game::base::PlayerBuilding;
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:4".to_string()]);
    sim.no_spawns();
    sim.population = None;
    for _ in 0..10 {
        sim.step();
    }
    sim.messages.clear();
    let squad: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    let (starve, bleed, slain, worker) = (squad[0], squad[1], squad[2], squad[3]);
    sim.arena.f[starve].medical.hunger.level = -0.01;
    let m = &mut sim.arena.f[bleed].medical;
    m.blood = -m.max_blood - 1.0;
    sim.arena.f[slain].medical.dead = true;
    for _ in 0..3 {
        sim.step();
    }
    for &id in &[starve, bleed, slain] {
        println!("{} ({id}) dead {}", sim.display_name(id), sim.folk[id].dead);
    }
    // a research at a bench the fourth works
    let data = sim.data.clone();
    let at = sim.folk[worker].mover.position_units();
    let rec = data.records.values().find(|r| r.name == "Small Research Bench").expect("a bench");
    let mut pb = PlayerBuilding::new(rec, at, 0.0);
    let t = pb.total();
    (pb.confirmed, pb.done, pb.progress, pb.used) = (true, true, t as f32, t);
    sim.buildings.push(pb);
    sim.setup_inventories();
    let b = sim.buildings.len() - 1;
    sim.folk[worker].operate = Some(b);
    let research = data
        .of_type(kenshi_data::ItemType::Research)
        .filter(|r| r.ints.get("level").copied().unwrap_or(1) <= 1 && !r.name.starts_with('_'))
        .min_by_key(|r| r.string_id.clone())
        .expect("a research");
    sim.research_queue = vec![research.string_id.clone()];
    sim.research_paid = true;
    sim.research_progress = kenshi_game::production::research_time(research) + 1.0;
    println!("operators on the bench {}", sim.operators_on(b));
    sim.research_tick(0.01);
    println!("researched {:?}", sim.research_done.last().and_then(|s| data.get(s)).map(|r| r.name.clone()));
    for m in sim.messages.drain(..) {
        println!("message: {m}");
    }
}
