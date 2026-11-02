//! Town power (headless): each town's power manager (F048864) after the town has run a while:
//! its generators, batteries and consumers (town machines and turrets drawing power), each
//! consumer's need and the power factor it works at (F029260).
//! Its lamps (LightBuildings) too: switched on, active (F029294), need and the factor their
//! lights are lit by (F037859). Env HOUR sets the starting hour.
//! `cargo run --release -p kenshi-game --example town_power -- <install> X Y [seconds]`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(60.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    sim.no_spawns();
    if let Some(h) = std::env::var("HOUR").ok().and_then(|h| h.parse::<f64>().ok()) {
        sim.start_hour = h;
    }
    let num = |r: &kenshi_data::GameData, k: &str| r.floats.get(k).copied().or_else(|| r.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
    // (testing) GENERATORS_OFF=<seconds>: the generators (output over 0, no capacity) switched
    // off from then on, so the towns run on their batteries
    let off_at = std::env::var("GENERATORS_OFF").ok().and_then(|v| v.parse::<f32>().ok());
    let mut every = 0.0;
    while sim.t < seconds {
        sim.step();
        if off_at.is_some_and(|t| sim.t >= t) {
            let data = sim.data.clone();
            for pb in sim.town_machines.values_mut() {
                if data.get(&pb.record).is_some_and(|r| num(r, "power output") > 0.0 && num(r, "power capacity") <= 0.0) {
                    pb.switched_on = false;
                }
            }
        }
        if std::env::var("EVERY").is_ok() && sim.t >= every {
            every += 10.0;
            let mut b: Vec<_> = sim.battery_charge.iter().map(|(&f, &c)| (f, (c * 100.0).round() / 100.0)).collect();
            b.sort_unstable_by_key(|x| x.0);
            println!("t {:6.1} {:?} charges {b:?}", sim.t, sim.town_power.iter().map(|(&t, p)| (t, p.supply, p.on_batteries, p.battery_used, p.spare_used)).collect::<Vec<_>>());
        }
    }
    let mut towns: Vec<usize> = sim.town_power.keys().copied().collect();
    towns.sort_unstable();
    for town in towns {
        let p = sim.town_power[&town];
        let name = sim.towns.get(town).map_or("(no town)".to_string(), |t| t.name.clone());
        println!("town {town} {name}: {p:?}");
        let mut fs: Vec<usize> = sim.town_machines.keys().copied().filter(|&f| sim.power_manager(f) == town).collect();
        fs.sort_unstable();
        for f in fs {
            let pb = &sim.town_machines[&f];
            let Some(r) = sim.data.get(&pb.record) else { continue };
            let (out, cap) = (num(r, "power output"), num(r, "power capacity"));
            if out == 0.0 && cap == 0.0 {
                continue;
            }
            println!(
                "  {f:5} {:<32} output {out:6.1} capacity {cap:6.1}{} on {} battery-fed {} ops {} power factor {:.3}",
                r.name,
                if cap > 0.0 { format!(" charge {:.2}", sim.town_battery_charge(f)) } else { String::new() },
                pb.switched_on,
                pb.on_battery,
                sim.town_machine_ops(f),
                sim.town_power_efficiency(f)
            );
        }
        for tu in &sim.arena.turrets {
            let Some(f) = tu.furniture else { continue };
            if sim.power_manager(f) != town {
                continue;
            }
            let Some(r) = sim.furn.get(f).and_then(|k| sim.data.get(&k.record)) else { continue };
            if num(r, "power output") == 0.0 {
                continue;
            }
            println!("  {f:5} turret {:<25} output {:6.1} manned {} power factor {:.3}", r.name, num(r, "power output"), tu.operator.is_some(), sim.town_power_factor(f));
        }
        for &(f, _) in &sim.town_lights {
            if sim.power_manager(f) != town {
                continue;
            }
            let Some(r) = sim.furn.get(f).and_then(|k| sim.data.get(&k.record)) else { continue };
            let given = sim.town_power_given.get(&f).copied();
            println!(
                "  {f:5} lamp {:<27} output {:6.1} on {} active {} need/given {given:?} lit at {:.3}",
                r.name,
                num(r, "power output"),
                sim.furniture_switch(f).0,
                sim.town_light_active(f),
                sim.furniture_light_power(f)
            );
        }
    }
}
