//! Buildings' sound emitters (F037835 / F028321 / F028315 / F028316): the BUILDING records with
//! "sounds" and their class, then, for a zone, each emitter as the sim keeps it at `HOUR`.
//! `cargo run --release -p kenshi-game --example sound_emitters -- <install> [X Y [seconds]]`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 3 {
        let sim = Sim::load(Path::new(&a[0]), 20, 32, 0, &[]);
        let mut rows = Vec::new();
        for r in sim.data.records.values().filter(|r| r.item_type() == Some(kenshi_data::ItemType::Building)) {
            let Some((sid, v)) = r.refs("sounds").first().cloned() else { continue };
            let Some(s) = sim.data.get(&sid) else { continue };
            let class = kenshi_game::base::BuildingClass::of(&sim.data, r);
            let f = |k: &str| s.floats.get(k).copied().unwrap_or(0.0);
            rows.push(format!(
                "{:<36} {:<14} sound {:<20} mult {} intensity {} needs power {} chance {} cutoff {} offset {:?}",
                r.name,
                format!("{class:?}"),
                s.name,
                f("efficiency multiplier"),
                f("intensity"),
                s.bools.get("needs power").copied().unwrap_or(false),
                f("chance"),
                f("cutoff"),
                v
            ));
        }
        rows.sort();
        for r in rows {
            println!("{r}");
        }
        return;
    }
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(5.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    sim.no_spawns();
    if let Some(h) = std::env::var("HOUR").ok().and_then(|h| h.parse::<f64>().ok()) {
        sim.start_hour = h;
    }
    while sim.t < seconds {
        sim.step();
    }
    println!("hour {:.2}", sim.hour());
    for e in sim.sound_emitters() {
        println!("{e:?}");
    }
}
