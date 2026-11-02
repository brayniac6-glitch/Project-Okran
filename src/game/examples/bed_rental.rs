//! Bed rental (headless, crate::bed_rental): the town's beds and their price for the player's
//! character (F030720); the character sent to the cheapest one paid for ("Sleep": Task_UseBed's
//! check F031338 -> F031337), sent again to it within the day (not charged again), and, with
//! no money, sent to another (can't afford: not lying down).
//! `cargo run --release -p kenshi-game --example bed_rental -- <install> X Y` (the Hub: 20 32).
use kenshi_game::sim::{BF_BED, Sim};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    for _ in 0..60 {
        sim.step();
    }
    let me = sim.folk.iter().find(|p| p.player).map(|p| p.id).unwrap();
    let beds: Vec<(usize, i32)> = (0..sim.furn.len()).filter(|&f| matches!(sim.furn[f].function, BF_BED | 25)).map(|f| (f, sim.bed_price(f, me))).collect();
    let mut by_price: std::collections::BTreeMap<i32, usize> = Default::default();
    for (_, p) in &beds {
        *by_price.entry(*p).or_default() += 1;
    }
    println!("{} town beds; their price for {} (count by price, -1 private): {by_price:?}", beds.len(), sim.folk[me].name);
    let mut paid: Vec<(usize, i32)> = beds.iter().copied().filter(|b| b.1 > 0 && sim.bed_free(b.0)).collect();
    paid.sort_by(|x, y| {
        let d = |f: usize| (sim.furn[f].position[0] - sim.folk[me].mover.position_units()[0]).hypot(sim.furn[f].position[2] - sim.folk[me].mover.position_units()[2]);
        d(x.0).total_cmp(&d(y.0))
    });
    let Some(&(bed, price)) = paid.first() else {
        println!("no bed for rent here");
        return;
    };
    let p = sim.furn[bed].placement;
    println!("bed {bed} ({}) in {} at {:?}: c.{price}", sim.furn[bed].name, sim.placed[p].building, sim.furn[bed].position);
    let sleep = |sim: &mut Sim, bed: usize, label: &str| {
        let before = sim.money;
        sim.messages.clear();
        sim.order_sleep(&[me], bed);
        for _ in 0..60 * 120 {
            sim.step();
            if sim.folk[me].bed == Some(bed) || sim.bed_errands.iter().all(|e| e.id != me) {
                break;
            }
        }
        let msgs: Vec<String> = sim.messages.iter().filter(|m| m.contains("bed")).cloned().collect();
        println!("{label}: money {before} -> {}, in the bed {}, messages {msgs:?}, said {:?}", sim.money, sim.folk[me].bed == Some(bed), sim.said.iter().filter(|s| s.0 == me).map(|s| s.1.clone()).collect::<Vec<_>>());
        // out of the bed again
        sim.order_move(&[me], sim.folk[me].mover.position_units());
        for _ in 0..120 {
            sim.step();
        }
    };
    sim.money = 1000;
    sleep(&mut sim, bed, "first night");
    sleep(&mut sim, bed, "again the same day");
    if let Some(&(other, _)) = paid.get(1) {
        sim.money = 0;
        sleep(&mut sim, other, "another bed, no money");
    }
    if let Some(&(private, _)) = beds.iter().find(|b| b.1 < 0) {
        sim.money = 1000;
        sleep(&mut sim, private, "a private bed");
    }
}
