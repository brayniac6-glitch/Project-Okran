//! Town workers (headless): a town's residents whose package has the "Worker" goals ("Auto
//! worker mining machines", 189, and its pretend form, 190: F047546 / F047547) run for a while;
//! who operates which of the town's machines (BuildingFunction mine 1, research 3, refinery 4,
//! crafting 10: the finder's mask 0x41a), farms among them, and what each worker's plan is.
//! `cargo run --release -p kenshi-game --example town_workers -- <install> X Y [seconds]`
//! (Holy Farm: 28 19; Farming Village: 48 30.)
use kenshi_game::sim::Sim;
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(240.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    sim.no_spawns();
    let workers = |sim: &Sim| -> Vec<usize> {
        sim.folk
            .iter()
            .filter(|p| !p.dead && !p.away && p.ai.jobs.iter().flatten().any(|g| g.task == 189 || g.task == 190))
            .map(|p| p.id)
            .collect()
    };
    println!("hour {:.1}; {} with a Worker goal", sim.start_hour(), workers(&sim).len());
    let mut next = 30.0;
    while sim.t < seconds {
        sim.step();
        if sim.t >= next {
            next += 30.0;
            let mut ops: BTreeMap<String, usize> = BTreeMap::new();
            let mut doing: BTreeMap<String, usize> = BTreeMap::new();
            for id in workers(&sim) {
                let p = &sim.folk[id];
                if let Some(f) = p.operating {
                    *ops.entry(format!("{} (function {})", sim.furn[f].name, sim.furn[f].function)).or_default() += 1;
                }
                let step = p.ai.queue.first().map_or("-".to_string(), |s| format!("{}", s.task));
                let goal = p.ai.current.as_ref().map_or("-".to_string(), |g| format!("{}", g.task));
                *doing.entry(format!("goal {goal} step {step}")).or_default() += 1;
            }
            println!("t {:.0} s (hour {:.2}): operating {ops:?}", sim.t, sim.start_hour() + sim.hours_gone());
            println!("    workers' goal/step: {doing:?}");
            for id in workers(&sim).into_iter().take(3) {
                let p = &sim.folk[id];
                let at = p.mover.position_units();
                let step = p.ai.queue.first().map(|s| (s.task, s.target));
                let to = match step {
                    Some((_, kenshi_game::sim::Target::Furniture(f))) => Some((sim.furn[f].name.clone(), (sim.furn[f].position[0] - at[0]).hypot(sim.furn[f].position[2] - at[2]) as i32)),
                    _ => None,
                };
                println!("    {id} {}: steps {:?}, to {to:?}, moving {}", p.name, p.ai.queue.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>(), p.pathing.follow.is_some());
            }
        }
    }
    // each farm and who works it
    for (f, furn) in sim.furn.iter().enumerate() {
        if [1, 3, 4, 10].contains(&furn.function) {
            let op = sim.operators.get(f).copied().flatten();
            println!("{f} {} (function {}): operator {:?}", furn.name, furn.function, op.map(|o| (o, sim.folk[o].name.clone())));
        }
    }
}
