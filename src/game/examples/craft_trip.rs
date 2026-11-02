//! A smith at a crafting bench (`kenshi_game::production`: the craft list F029663, the craft
//! time F029637, the critical success roll F029635 / F029634, the finished item's grade or
//! model F029664): every research done, the bench built by the first character, a wind
//! generator for its power (the wind kept up), its ingredients in storages built for them, the
//! character's skill set, `item` (by name; its first craft-list entry) queued on repeat and the
//! bench the character's job; each finished item printed with its quality and model:
//! `KENSHI_CRAFT_DEBUG=1 cargo run --release -p kenshi-game --example craft_trip -- <install> X Y "<bench>" "<item>" <skill> [seconds]`
use kenshi_game::base::{CraftOrder, PlayerBuilding};
use kenshi_game::sim::Sim;
use std::path::Path;

fn power(r: &kenshi_data::GameData) -> f32 {
    r.floats.get("power output").copied().or_else(|| r.ints.get("power output").map(|&v| v as f32)).unwrap_or(0.0)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let skill: f32 = a[5].parse().unwrap();
    let seconds: f32 = a.get(6).map_or(3000.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.population = None;
    for p in sim.folk.iter_mut().filter(|p| !p.player) {
        p.away = true;
    }
    let data = sim.data.clone();
    sim.research_done = data.of_type(kenshi_data::ItemType::Research).map(|r| r.string_id.clone()).collect();
    let me = sim.folk.iter().find(|p| p.player).map(|p| p.id).unwrap();
    let at = sim.folk[me].mover.position_units();
    let rec = data.of_type(kenshi_data::ItemType::Building).find(|r| r.name == a[3]).expect("bench");
    let mut pb = PlayerBuilding::new(rec, [at[0] + 40.0, at[1], at[2]], 0.0);
    pb.done = true;
    pb.confirmed = true;
    pb.used = pb.total();
    pb.progress = pb.total() as f32;
    pb.radius = 30.0;
    sim.buildings.push(pb);
    let b = sim.buildings.len() - 1;
    // its power (the bench draws "power output" < 0): the biggest wind generator by it, the
    // wind kept up (testing)
    if let Some(g) = data
        .of_type(kenshi_data::ItemType::Building)
        .filter(|r| kenshi_game::production::function_of(&data, r).is_some_and(|(_, k)| k == 5) && power(r) > 0.0)
        .max_by(|x, y| power(x).total_cmp(&power(y)))
    {
        let mut gb = PlayerBuilding::new(g, [at[0] - 400.0, at[1], at[2]], 0.0);
        gb.done = true;
        gb.confirmed = true;
        gb.used = gb.total();
        gb.progress = gb.total() as f32;
        sim.buildings.push(gb);
        println!("power from {}", g.name);
    }
    sim.setup_inventories();
    // the ingredients, plenty of them: each in a storage built for it by the bench (one that
    // takes it), else carried
    if let Some((f, _)) = kenshi_game::production::function_of(&data, rec) {
        for (n, (it, _)) in f.refs("consumes").iter().enumerate() {
            let Some(r) = data.get(it) else { continue };
            let one = kenshi_char::inventory::Item::from_record(r, 1);
            let store = data.of_type(kenshi_data::ItemType::Building).find_map(|s| {
                let mut inv = kenshi_game::base::building_inventory(&data, s).flatten()?;
                inv.add(one.clone(), false).then_some((s, inv))
            });
            let mut put = 0;
            if let Some((s, mut inv)) = store {
                for _ in 1..400 {
                    put += inv.add(one.clone(), false) as u32;
                }
                let mut sb = PlayerBuilding::new(s, [at[0], at[1], at[2] + 150.0 + 150.0 * n as f32], 0.0);
                sb.done = true;
                sb.confirmed = true;
                sb.used = sb.total();
                sb.progress = sb.total() as f32;
                sb.containers_made = true;
                sb.storage = Some(inv);
                sim.buildings.push(sb);
                println!("ingredient {} ({} in a {})", r.name, put + 1, s.name);
            } else {
                for _ in 0..400 {
                    put += sim.folk[me].inventory.add(one.clone(), false) as u32;
                }
                println!("ingredient {} ({put} carried)", r.name);
            }
        }
    }
    let list = sim.craft_list(b);
    println!("craft list of {} ({} entries):", rec.name, list.len());
    for (i, m) in list.iter().take(12) {
        println!("  {} {:?}", data.get(i).map_or(i.clone(), |r| r.name.clone()), m.as_ref().and_then(|m| data.get(m)).map(|m| m.name.clone()));
    }
    let (item, model) = list.iter().find(|(i, _)| data.get(i).is_some_and(|r| r.name == a[4])).cloned().expect("item in the craft list");
    let stat = sim.bench_stat(b).expect("bench skill");
    sim.arena.f[me].skills.levels.insert(stat, skill);
    sim.buildings[b].craft_queue = vec![CraftOrder::new(item.clone(), model)];
    sim.buildings[b].craft_repeat = true;
    // the bench as the smith's job (as a shift order gives it)
    let target = kenshi_game::base::BUILDING_OWNER + b;
    let (task, _) = sim.order_task_of(target).and_then(kenshi_game::orders::job_form).expect("a job");
    let label = sim.job_label(task, target);
    sim.folk[me].jobs = vec![kenshi_game::orders::Job { task, target, label }];
    sim.folk[me].jobs_on = true;
    sim.ai_options.sit_idle = false;
    sim.ai_options.sleep_injured = false;
    sim.ai_options.ditch_items = false;
    let first = sim.craft_item(&sim.buildings[b].craft_queue[0]).unwrap();
    println!(
        "queued {} (quality {}, model {:?}); smith level {:.0} in {:?}; craft hours {:.2}; critical chance {:.3}",
        first.name,
        first.quality,
        first.model.as_ref().and_then(|m| data.get(m)).map(|m| m.name.clone()),
        sim.smith_level(me, stat),
        stat,
        kenshi_game::production::craft_hours(&data, &first),
        sim.crit_chance(b, me)
    );
    let mut seen = 0;
    while sim.t < seconds {
        // (testing) the smith kept at the bench: the job's own planning is crate::jobs's
        sim.folk[me].operate = Some(b);
        sim.wind = 1.0;
        sim.step();
        if sim.tick.is_multiple_of(1200) {
            println!(
                "t {:.0}: progress {:.3}, operators {}, (critical state, full, storage, containers, made) {:?}; (operating, power supply, demand, efficiency, at the bench) {:?}, (plan, task, down, jobs) {:?}",
                sim.t,
                sim.buildings[b].made.first().copied().unwrap_or(0.0),
                sim.operators_on(b),
                (sim.buildings[b].craft_queue.first().map(|o| o.crit), sim.buildings[b].full, sim.buildings[b].storage.is_some(), sim.buildings[b].containers_made, sim.buildings[b].made.clone()),
                {
                    let p = sim.town_power.get(&sim.player_power_manager(b)).copied().unwrap_or_default();
                    (sim.folk[me].operate, p.supply, p.demand, sim.power_efficiency(b))
                },
                (sim.folk[me].ai.queue.iter().map(|s| s.task).collect::<Vec<_>>(), sim.folk[me].ai.current.as_ref().map(|c| c.task), sim.folk[me].down, sim.folk[me].jobs.len())
            );
        }
        let items: Vec<kenshi_char::inventory::Item> =
            sim.buildings[b].storage.as_ref().map(|s| s.sections.iter().flat_map(|x| x.items.iter()).map(|p| p.item.clone()).filter(|i| i.record == item).collect()).unwrap_or_default();
        if items.len() > seen {
            for it in &items[seen..] {
                println!(
                    "t {:.0}: made {} quality {} ({}) model {:?} by {:?}",
                    sim.t,
                    it.name,
                    it.quality,
                    kenshi_char::quality::grade_name(it.quality),
                    it.model.as_ref().and_then(|m| data.get(m)).map(|m| m.name.clone()),
                    it.crafter
                );
            }
            seen = items.len();
        }
    }
    println!("made {seen} in {:.0} s", sim.t);
}
