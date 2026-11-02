//! Who may wear what (the wear rules, F043919 / F038460 / F038449): items made from their
//! records, each asked for a few races, then a character's sections given a Hive Soldier Drone as
//! wearer and the items put on (F043601's takes), and the player dragging a Chain Shirt onto
//! a hiver's shirt slot (F042775: "Invalid container type.").
//! `cargo run --release -p kenshi-game --example wear_rules -- <install> X Y`
use kenshi_char::inventory::{can_wear, Inventory, Item, Wearer};
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    sim.population = None;
    for _ in 0..3 {
        sim.step();
    }
    let data = sim.data.clone();
    let race = |n: &str| data.of_type(kenshi_data::ItemType::Race).find(|r| r.name == n).map(|r| r.string_id.clone()).unwrap();
    let item = |n: &str| {
        let r = data.order.iter().filter_map(|s| data.get(s)).find(|r| r.name == n && r.item_type().is_some()).unwrap();
        Item::from_record(r, 1)
    };
    let races = ["Greenlander", "Shek", "Hive Soldier Drone", "Hive Worker Drone", "Garru"];
    let items = ["Chain Shirt", "Wool Hat", "Spiked Helmet", "Leather Turtleneck", "Garru Backpack", "Small Backpack", "Ninja Rags"];
    let made: Vec<Item> = items.iter().map(|n| item(n)).collect();
    print!("{:20}", "");
    for r in races {
        print!("{r:>20}");
    }
    println!();
    for it in &made {
        print!("{:20}", it.name);
        for r in races {
            let animal = r == "Garru";
            print!("{:>20}", if can_wear(&it.record, &race(r), animal) { "yes" } else { "no" });
        }
        println!();
    }
    let mut inv = Inventory::character();
    inv.set_wearer(Some(Wearer { race: race("Hive Soldier Drone"), animal: false }));
    for it in &made {
        let s = inv.sections.iter().position(|s| s.is_equipment() && s.slot == it.slot);
        let took = s.map(|s| inv.sections[s].takes(it));
        println!("hive soldier's {} section takes {}: {:?}", s.map_or("-", |s| inv.sections[s].name), it.name, took);
    }
    let me = sim.folk.iter().find(|p| p.player).unwrap().id;
    println!("player {me} race {:?} wearer {:?}", sim.race_of(me), sim.folk[me].inventory.sections[0].wearer);
    sim.folk[me].inventory.set_wearer(Some(Wearer { race: race("Hive Soldier Drone"), animal: false }));
    let shirt = sim.folk[me].inventory.section("shirt").unwrap();
    let chain = made[0].clone();
    println!("drag Chain Shirt onto the hiver's shirt slot: {:?}", sim.drop_refusal(me, shirt, &chain).map(|r| r.text()));
    sim.folk[me].inventory.set_wearer(Some(Wearer { race: race("Greenlander"), animal: false }));
    println!("drag Chain Shirt onto a greenlander's shirt slot: {:?}", sim.drop_refusal(me, shirt, &chain).map(|r| r.text()));
}
