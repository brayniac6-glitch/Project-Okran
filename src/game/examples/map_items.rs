//! Map items right-clicked in the inventory (F042772 -> F043895 / F043894, F044625's tooltip),
//! headless: each map given to a player character, its tooltip lines, the right click's message
//! and the towns it put on the map; then a second copy, nothing new left to learn:
//! `cargo run --release -p kenshi-game --example map_items -- <install> 20 32`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    // (testing) no roaming squads or new nests: a random squad can't wander into the test
    sim.no_spawns();
    for _ in 0..120 {
        sim.step();
    }
    sim.messages.clear();
    let me = sim.folk.iter().find(|p| p.player).map(|p| p.id).unwrap();
    let main = sim.folk[me].inventory.sections.iter().position(|s| s.name == "main").unwrap();
    let names = ["Map of the Border Zone", "Engineers Map", "Glorious Holy Map", "Map to Mongrel"];
    for name in names {
        let Some(rec) = sim.data.of_type(kenshi_data::ItemType::MapItem).find(|r| r.name == name).cloned() else {
            println!("{name}: no such record");
            continue;
        };
        for copy in 0..2 {
            let item = kenshi_char::inventory::Item::from_record(&rec, 1);
            let inv = &mut sim.folk[me].inventory;
            inv.sections[main].items.clear();
            let (x, y) = inv.sections[main].first_fit(&item).unwrap();
            inv.put(main, item, x, y).unwrap();
            let before = sim.world.discovered.len();
            println!("{name} #{copy}: tooltip {:?}", sim.map_item_tip(&rec.string_id));
            let used = sim.item_right_click(me, main, 0);
            let mut new: Vec<String> = sim.towns.iter().filter(|t| sim.world.discovered.contains(&t.id)).map(|t| t.id.clone()).collect();
            new.sort();
            println!(
                "  right click {used}: log {:?}, discovered {} -> {}, item kept {}",
                sim.messages.drain(..).collect::<Vec<_>>(),
                before,
                sim.world.discovered.len(),
                !sim.folk[me].inventory.sections[main].items.is_empty()
            );
        }
    }
    // not the player's: an NPC's inventory takes no right click
    let npc = sim.folk.iter().find(|p| !p.player && !p.dead).map(|p| p.id).unwrap();
    println!("an NPC's item: {}", sim.item_right_click(npc, 0, 0));
}
