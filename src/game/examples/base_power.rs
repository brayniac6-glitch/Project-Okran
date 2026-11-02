//! The player's base power (headless): an outpost of the player's (a building that "creates
//! player town", F036212) with the biggest wind generator, two batteries and consumers, all on
//! the outpost's power manager as a town's are (F048864, F029252). Prints the manager every
//! 10 s, each battery's charge (F029342) and each consumer's power factor (F029260). The wind
//! is kept up (testing); env WIND_OFF=<seconds> drops it to 0 then, so the base runs on its
//! batteries (F029295).
//! `cargo run --release -p kenshi-game --example base_power -- <install> X Y [seconds]`
use kenshi_game::base::PlayerBuilding;
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(120.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    let data = sim.data.clone();
    let num = |r: &kenshi_data::GameData, k: &str| r.floats.get(k).copied().or_else(|| r.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
    let me = sim.folk.iter().find(|p| p.player).map(|p| p.id).unwrap();
    let at = sim.folk[me].mover.position_units();
    let buildings: Vec<&kenshi_data::GameData> = data.of_type(kenshi_data::ItemType::Building).collect();
    let by_name = |n: &str| buildings.iter().copied().find(|r| r.name == n);
    let place = |sim: &mut Sim, r: &kenshi_data::GameData, dx: f32, dz: f32| {
        let mut pb = PlayerBuilding::new(r, [at[0] + dx, at[1], at[2] + dz], 0.0);
        (pb.done, pb.confirmed) = (true, true);
        pb.used = pb.total();
        pb.progress = pb.total() as f32;
        sim.buildings.push(pb);
        println!("placed {} {} (output {}, capacity {})", sim.buildings.len() - 1, r.name, num(r, "power output"), num(r, "power capacity"));
        sim.buildings.len() - 1
    };
    let town = buildings.iter().copied().filter(|r| r.bools.get("creates player town").copied().unwrap_or(false)).min_by_key(|r| r.string_id.clone()).expect("a building that creates a player town");
    place(&mut sim, town, 0.0, 300.0);
    let wind = buildings
        .iter()
        .copied()
        .filter(|r| kenshi_game::production::function_of(&data, r).is_some_and(|(_, k)| k == 5) && num(r, "power output") > 0.0 && num(r, "power capacity") <= 0.0)
        .max_by(|x, y| num(x, "power output").total_cmp(&num(y, "power output")))
        .expect("a wind generator");
    place(&mut sim, wind, -300.0, 0.0);
    let battery = by_name("Battery Bank").expect("Battery Bank");
    place(&mut sim, battery, 300.0, 0.0);
    place(&mut sim, battery, 300.0, 100.0);
    // consumers: env CONSUMERS (names, comma separated), else the three biggest drawers that
    // need no operator
    let names: Vec<String> = std::env::var("CONSUMERS").map(|v| v.split(',').map(str::to_string).collect()).unwrap_or_default();
    let mut consumers: Vec<&kenshi_data::GameData> = names.iter().filter_map(|n| by_name(n)).collect();
    if consumers.is_empty() {
        let mut c: Vec<&kenshi_data::GameData> = buildings.iter().copied().filter(|r| num(r, "power output") < 0.0 && r.ints.get("max operators").copied().unwrap_or(-1) == 0).collect();
        c.sort_by(|x, y| num(x, "power output").total_cmp(&num(y, "power output")).then(x.string_id.cmp(&y.string_id)));
        consumers = c.into_iter().take(3).collect();
    }
    let mut cs = Vec::new();
    for (i, r) in consumers.iter().enumerate() {
        cs.push(place(&mut sim, r, -100.0 * i as f32, -300.0));
    }
    sim.setup_inventories();
    let wind_off = std::env::var("WIND_OFF").ok().and_then(|v| v.parse::<f32>().ok());
    let mut every = 0.0;
    while sim.t < seconds {
        sim.wind = if wind_off.is_some_and(|t| sim.t >= t) { 0.0 } else { 1.0 };
        sim.step();
        if sim.t >= every {
            every += 10.0;
            let m = sim.player_power_manager(cs[0]);
            let p = sim.town_power.get(&m).copied().unwrap_or_default();
            let charges: Vec<(usize, f32)> = sim.buildings.iter().enumerate().filter(|(_, b)| data.get(&b.record).is_some_and(|r| num(r, "power capacity") > 0.0)).map(|(k, b)| (k, (b.charge * 100.0).round() / 100.0)).collect();
            let factors: Vec<(usize, f32, f32)> = cs.iter().map(|&b| (b, (sim.power_efficiency(b) * 1000.0).round() / 1000.0, (sim.power_factor(b) * 1000.0).round() / 1000.0)).collect();
            // the night light level beside each consumer (its own lamps lit by its factor, F037859)
            let lights: Vec<f32> = cs.iter().map(|&b| { let a = sim.buildings[b].at; (sim.light_level([a[0] + 30.0, a[1] + 20.0, a[2]], None, 0.0) * 1000.0).round() / 1000.0 }).collect();
            println!("lights at night beside the consumers {lights:?}");
            println!(
                "t {:6.1} manager {} outpost {:?}: supply {:.1} demand {:.1} capacity {:.0} charge {:.2} out {:.0} on batteries {} used {:.1} spare used {:.1}; charges {charges:?} factors {factors:?}",
                sim.t,
                if m >= kenshi_game::town_production::OUTPOST_MANAGER { format!("outpost {}", m - kenshi_game::town_production::OUTPOST_MANAGER) } else { format!("town {m}") },
                sim.buildings[cs[0]].outpost,
                p.supply,
                p.demand,
                p.capacity,
                p.charge,
                p.battery_out,
                p.on_batteries,
                p.battery_used,
                p.spare_used
            );
        }
    }
}
