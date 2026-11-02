//! Town production (headless): the town's machines and farms (furniture of a ProductionBuilding
//! or FarmBuilding class, `crate::town_production`) run for a while: each one's crop stage,
//! output and operator, printed every `step` seconds.
//! `cargo run --release -p kenshi-game --example town_production -- <install> X Y [seconds] [step]`
//! (Holy Farm: 28 19; Farming Village: 48 30; the Hub: 20 32.) The weather is the game
//! binary's (its region's rain and wind): `TP_RAIN` / `TP_WIND` set them here.
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(600.0, |s| s.parse().unwrap());
    let step: f32 = a.get(4).map_or(120.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    sim.no_spawns();
    let show = |sim: &Sim| {
        println!("  rain {:.2}, wind {:.2}, town power {:?}", sim.rain, sim.wind, sim.town_power);
        for (f, m) in sim.town_machines.iter() {
            let furn = &sim.furn[*f];
            let out: Vec<String> = m.storage.iter().flat_map(|i| i.sections.iter()).map(|s| format!("{}: {}", s.name, s.items.iter().map(|p| p.item.quantity).sum::<u32>())).collect();
            let op = sim.operators.get(*f).copied().flatten();
            let farm = if m.plants.is_empty() { String::new() } else { format!(" stage {:.2} death {:.2} harvested {}/{}", m.stage, m.death, m.harvested, m.plants.len()) };
            println!("  {f} {} (function {}){farm} [{}] full {} fuel {:.2} operator {:?}", furn.name, furn.function, out.join(", "), m.full, m.fuel, op.map(|o| sim.folk[o].name.clone()));
        }
        for t in sim.arena.turrets.iter() {
            let Some(f) = t.furniture else { continue };
            let town = sim.furniture_town(f);
            let name = sim.towns.get(town).map_or("no town", |w| w.name.as_str());
            println!("  turret {f} {} in {name}: power {:.2}, gunner {:?}", sim.furn[f].name, t.power, t.operator);
        }
    };
    println!("hour {:.1}; {} town machines", sim.start_hour(), sim.town_machines.len());
    let mut next = 0.0;
    let rain: f32 = std::env::var("TP_RAIN").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let wind: f32 = std::env::var("TP_WIND").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    while sim.t < seconds {
        (sim.rain, sim.wind) = (rain, wind);
        sim.step();
        if sim.t >= next {
            next += step;
            println!("t {:.0} s (hour {:.2}, game hours gone {:.2}):", sim.t, sim.start_hour() + sim.hours_gone(), sim.hours_gone());
            show(&sim);
        }
    }
    println!("end t {:.0} s:", sim.t);
    show(&sim);
}
