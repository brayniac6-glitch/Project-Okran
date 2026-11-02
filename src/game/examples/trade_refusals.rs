//! Trade and transfer refusals (headless, crate::refusal): the zone's first trader and the
//! first player character beside it, put through each refusal F042740 has a line for, with the
//! message log after each: `cargo run --release -p kenshi-game --example trade_refusals -- <install> X Y`
use kenshi_char::inventory::{Item, ANY};
use kenshi_game::sim::Sim;
use std::path::Path;

fn show(sim: &mut Sim, what: &str, r: Result<String, String>) {
    let said: Vec<String> = std::mem::take(&mut sim.messages);
    println!("{what}: {r:?}; messages {said:?}");
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    // a few seconds for everyone's current town (F038707)
    while sim.t < 3.0 {
        sim.step();
    }
    let Some(trader) = sim.folk.iter().find(|p| p.shop.is_some() && !p.dead).map(|p| p.id) else {
        println!("no trader here");
        return;
    };
    let me = sim.folk.iter().find(|p| p.player).map(|p| p.id).expect("a player character");
    let town = sim.folk[trader].town.map(|t| sim.towns[t].name.clone());
    println!("trader {trader} {:?} of {:?} in {town:?}; me {me}", sim.display_name(trader), sim.folk[trader].faction);
    let put = |sim: &mut Sim, at: [f32; 3]| {
        sim.folk[me].mover.position = at;
        sim.arena.f[me].mover.position = at;
    };
    let beside = sim.folk[trader].mover.position;
    let beside = [beside[0] + 1.0, beside[1], beside[2]];
    put(&mut sim, beside);
    let main = sim.folk[me].inventory.sections.iter().position(|s| s.slot == ANY).expect("a main section");
    sim.messages.clear();
    // the first of the stock that fits the main section
    let stock = &sim.folk[trader].shop.as_ref().unwrap().stock.sections[0].items;
    let Some(idx) = stock.iter().position(|p| sim.folk[me].inventory.sections[main].first_fit(&p.item).is_some()) else {
        println!("nothing in stock fits");
        return;
    };
    println!("stock item {idx}: {}", stock[idx].item.name);

    // can't afford (3)
    sim.money = 0;
    let r = sim.buy(trader, idx, me, main, None).map(|p| format!("bought for {p}"));
    show(&mut sim, "buy with no money", r);
    // out of trading range (1): 1000 units off
    sim.money = 1_000_000;
    put(&mut sim, [beside[0] + 120.0, beside[1], beside[2]]);
    let r = sim.buy(trader, idx, me, main, None).map(|p| format!("bought for {p}"));
    show(&mut sim, "buy from 120 m away", r);
    put(&mut sim, beside);
    // invalid container type (6): into a worn section that does not take it
    let worn = sim.folk[me].inventory.sections.iter().position(|s| s.slot != ANY && !sim.folk[trader].shop.as_ref().unwrap().stock.sections[0].items.get(idx).is_some_and(|p| s.takes(&p.item)));
    if let Some(w) = worn {
        let r = sim.buy(trader, idx, me, w, None).map(|p| format!("bought for {p}"));
        show(&mut sim, "buy into a worn section", r);
    }
    // no room (2): buying until the main section is full
    let mut n = 0;
    loop {
        if sim.folk[trader].shop.as_ref().unwrap().stock.sections[0].items.is_empty() || n > 400 {
            println!("(the stock ran out before the room)");
            break;
        }
        match sim.buy(trader, idx, me, main, None) {
            Ok(_) => n += 1,
            Err(e) => {
                let said = std::mem::take(&mut sim.messages);
                println!("buy until full: {n} bought, then {e:?}; messages {said:?}");
                break;
            }
        }
    }
    // caught stealing (8): no Thievery, the trader awake beside
    sim.arena.f[me].skills.levels.insert(kenshi_char::StatsEnumerated::StatThieving, 0.0);
    let mut spare = sim.folk[me].inventory.clone();
    for s in &mut spare.sections {
        s.items.clear();
    }
    sim.folk[me].inventory = spare;
    let idx = sim.folk[trader].shop.as_ref().unwrap().stock.sections[0].items.iter().position(|p| sim.folk[me].inventory.sections[main].first_fit(&p.item).is_some()).unwrap_or(0);
    let r = sim.steal(trader, idx, me, main, None).map(|_| "stolen".to_string());
    show(&mut sim, "steal with Thievery 0", r);
    // the shopkeeper can't afford it (4)
    let item = sim.folk[trader].shop.as_ref().unwrap().stock.sections[0].items.get(idx).or(sim.folk[trader].shop.as_ref().unwrap().stock.sections[0].items.first()).unwrap().item.clone();
    let _ = sim.folk[me].inventory.add(item.clone(), false);
    let money = sim.folk[trader].shop.as_ref().unwrap().money;
    sim.folk[trader].shop.as_mut().unwrap().money = 0;
    if let Some((s, i)) = find(&sim, me, &item.record) {
        let r = sim.sell(trader, me, s, i, None).map(|p| format!("sold for {p}"));
        show(&mut sim, "sell to a trader with no money", r);
    }
    sim.folk[trader].shop.as_mut().unwrap().money = money;
    // caught selling stolen goods (9): the town's faction's item, Thievery 0 (chance 0.4 or
    // less), sold until caught
    let owner = sim.folk[trader].town.and_then(|t| sim.towns[t].faction.clone());
    for s in &mut sim.folk[me].inventory.sections {
        s.items.clear();
    }
    for k in 0..20 {
        let mut stolen = item.clone();
        stolen.owner = owner.clone();
        stolen.buyback = 0;
        let _ = sim.folk[me].inventory.add(stolen, false);
        let Some((s, i)) = find_owned(&sim, me, &item.record, owner.as_deref()) else { break };
        let r = sim.sell(trader, me, s, i, None).map(|p| format!("sold for {p}"));
        let caught = r.is_err();
        show(&mut sim, &format!("sell stolen ({owner:?}) #{k}"), r);
        if caught {
            break;
        }
    }
    // attempted smuggling (15): an item illegal in the trader's town
    let culture = owner.as_deref().and_then(|f| sim.data.get(f)).and_then(|f| f.refs("trade culture").first().map(|(c, _)| c.clone()));
    let illegal = culture.as_deref().and_then(|c| sim.data.get(c)).and_then(|c| c.refs("illegal goods").first().map(|(x, _)| x.clone()));
    println!("trade culture {culture:?}, first illegal good {:?}; trader buys (stolen, illegal) {:?}", illegal.as_deref().and_then(|x| sim.data.get(x)).map(|r| r.name.clone()), sim.trader_buys(trader));
    if let Some(x) = illegal.as_deref().and_then(|x| sim.data.get(x)).cloned() {
        let contraband = Item::from_record(&x, 1);
        let _ = sim.folk[me].inventory.add(contraband, false);
        if let Some((s, i)) = find(&sim, me, &x.string_id) {
            let r = sim.sell(trader, me, s, i, None).map(|p| format!("sold for {p}"));
            show(&mut sim, "sell an illegal good", r);
        }
    }
    // a backpack with something in it over a storage container (17)
    let bag = sim.data.of_type(kenshi_data::ItemType::Container).next().cloned();
    let store = (0..sim.boxes.len()).find(|&k| sim.inv(kenshi_game::loot::BOX_OWNER + k).is_some());
    if let (Some(b), Some(k)) = (bag, store) {
        let mut pack = Item::from_record(&b, 1);
        if let Some(c) = pack.contents.as_mut() {
            let _ = c.add(item.clone(), false);
        }
        let r = sim.drop_refusal(kenshi_game::loot::BOX_OWNER + k, 0, &pack);
        println!("a full {} over storage {k}: {:?}", b.name, r.map(|r| r.text()));
    }
    println!("cats: {}", kenshi_game::refusal::cats_added(12500));
}

fn find(sim: &Sim, who: usize, record: &str) -> Option<(usize, usize)> {
    find_owned(sim, who, record, None).or_else(|| {
        let inv = &sim.folk[who].inventory;
        inv.sections.iter().enumerate().find_map(|(s, sec)| sec.items.iter().position(|p| p.item.record == record).map(|i| (s, i)))
    })
}

fn find_owned(sim: &Sim, who: usize, record: &str, owner: Option<&str>) -> Option<(usize, usize)> {
    let inv = &sim.folk[who].inventory;
    inv.sections.iter().enumerate().find_map(|(s, sec)| sec.items.iter().position(|p| p.item.record == record && p.item.owner.as_deref() == owner).map(|i| (s, i)))
}
