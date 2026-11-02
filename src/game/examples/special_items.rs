//! Buildings whose squad template has special items (F049381), by zone, with what F049408
//! makes of them: `cargo run --release -p kenshi-game --example special_items -- <install> [name]`
use kenshi_data::GameDataContainer;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let install = std::path::Path::new(&a[0]);
    let mut order = kenshi_io::mods::Install::new(&a[0]).load_order().unwrap();
    order.files.retain(|f| f.core);
    let data = GameDataContainer::load(&order).unwrap();
    let want = a.get(1).map(|s| s.to_lowercase());
    for x in 0..64 {
        for y in 0..64 {
            let Some(f) = kenshi_world::read_zone(install, x, y) else { continue };
            for p in kenshi_world::placements(&f) {
                let Some(t) = p.squad.as_deref().and_then(|s| data.get(s)) else { continue };
                if !kenshi_game::trade::has_special_items(t) {
                    continue;
                }
                if want.as_ref().is_some_and(|w| !t.name.to_lowercase().contains(w)) {
                    continue;
                }
                let items: Vec<String> = kenshi_game::trade::special_items(&data, t).iter().map(|i| format!("{} x{}", i.name, i.quantity)).collect();
                println!(
                    "zone {x}.{y} {} ({}) at {:?}: vendors {}, people {}, {:?}",
                    t.name,
                    data.get(&p.building).map_or("?", |b| b.name.as_str()),
                    p.position.map(|v| v as i32),
                    t.refs("vendors").len(),
                    !t.refs("leader").is_empty() || !t.refs("squad").is_empty(),
                    items
                );
            }
        }
    }
}
