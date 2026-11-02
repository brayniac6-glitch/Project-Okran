//! (testing) Robotic limbs end to end: a robotics shop's stock (its limbs' grades and prices from
//! the template's "robotics levels", F049396 / F049345 / F047094), then the player's first
//! person loses the left arm and left leg, takes a shop's Skeleton Arm and a Scout Leg on
//! (F040432 / F040416), and their levels as used (F040433 x the limbs, F040423), swimming and
//! running factors (F047058 / F047064) and the parts are printed before and after; the arm
//! is hurt, taken off (its damage kept on the item) and put on again. Env KSAVE=<dir> then
//! writes the squad as a Kenshi save there, reads it back and imports it into a fresh world:
//! `cargo run --release -p kenshi-game --example robot_limbs -- <install> X Y`
use kenshi_char::StatsEnumerated as S;
use kenshi_game::sim::Sim;
use std::path::Path;

fn show(sim: &Sim, id: usize, what: &str) {
    let f = &sim.arena.f[id];
    let lv = |s: S| format!("{:.1}/{:.1}", f.level(s), f.ranged_level(s));
    println!(
        "{what}: strength {} dexterity {} thievery {} lockpicking {} crossbows {} stealth {} athletics {} swimming {}",
        lv(S::StatStrength),
        lv(S::StatDexterity),
        lv(S::StatThieving),
        lv(S::StatLockpicking),
        lv(S::StatCrossbows),
        lv(S::StatStealth),
        lv(S::StatAthletics),
        lv(S::StatSwimming)
    );
    println!(
        "  robot factors: swim (4 limbs) {:.3} run (legs' athletics) {:.3}",
        f.medical.robot_limbs(&[1, 2], S::StatSwimming as i32),
        f.medical.robot_limbs(&[1], S::StatAthletics as i32)
    );
    for slot in 0..4 {
        let Some(i) = sim.limb_part(id, slot) else { continue };
        let p = &f.medical.parts[i];
        println!(
            "  {:<9} state {} max_a {:.1} wear {:.1} flesh {:.1} treatment {:.1} stun {:.1} most {:.1} limb {:?} mults {:?}",
            kenshi_game::limbs::SLOT_NAMES[slot],
            p.slot,
            p.max_a,
            p.max_loss,
            p.flesh,
            p.treatment,
            p.stun,
            p.max_health(),
            sim.folk[id].limbs[slot].as_ref().map(|l| (&l.name, l.quality, l.robot)),
            p.limb_mults
        );
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    // a robotics shop's stock: "Adventure shop adv w/repair" (robotics levels 2)
    let data = sim.data.clone();
    let template = data.get("50357-rebirth.mod").expect("shop template");
    let c = kenshi_game::trade::PriceConstants::load(&data);
    let prices = kenshi_game::trade::TradePrices::default();
    println!("robotics levels {:?}: chances {:?}", template.ints.get("robotics levels"), kenshi_game::trade::level_chances(template, true));
    let mut state = 12345u32;
    let mut rand = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / (1u32 << 24) as f32
    };
    let (stock, money) = kenshi_game::trade::restock(&data, template, &c, &prices, None, false, &mut rand);
    let mut limbs = Vec::new();
    let mut grades = std::collections::BTreeMap::new();
    for s in &stock.sections {
        for p in &s.items {
            if p.item.kind == Some(kenshi_data::ItemType::LimbReplacement) {
                *grades.entry(p.item.quality as i32).or_insert(0) += 1;
                println!("  stock: {} quality {} value {} price {}", p.item.name, p.item.quality, p.item.value, kenshi_game::trade::buy_price(&p.item, &data, &c, &prices, None));
                limbs.push(p.item.clone());
            }
        }
    }
    println!("limbs by quality {grades:?}, trader money {money}");
    let id = sim.folk.iter().find(|p| p.player).map(|p| p.id).expect("player");
    show(&sim, id, "whole");
    for slot in [0, 2] {
        let i = sim.limb_part(id, slot).unwrap();
        sim.arena.f[id].medical.parts[i].slot = 1;
    }
    show(&sim, id, "arm and leg lost");
    let rec = |n: &str| data.records.values().find(|r| r.name.trim() == n).unwrap();
    let arm = limbs.iter().find(|l| l.name == "Skeleton Arm (left)").cloned().unwrap_or_else(|| kenshi_char::inventory::Item::from_record(rec("Skeleton Arm (left)"), 1).with_quality(&data, 40.0));
    let leg = kenshi_char::inventory::Item::from_record(rec("Scout Leg (left)"), 1).with_quality(&data, 80.0);
    println!("attach arm: {:?}", sim.attach_limb(id, arm).map_err(|i| i.name));
    println!("attach leg: {:?}", sim.attach_limb(id, leg).map_err(|i| i.name));
    // a whole limb takes none
    let other = kenshi_char::inventory::Item::from_record(rec("Skeleton Arm (right)"), 1);
    println!("attach to the whole right arm: {:?}", sim.attach_limb(id, other).map(|_| ()).map_err(|i| i.name));
    show(&sim, id, "with robotic arm and leg");
    let i = sim.limb_part(id, 0).unwrap();
    sim.arena.f[id].medical.parts[i].flesh -= 30.0;
    sim.arena.f[id].medical.parts[i].max_loss += 4.0;
    sim.arena.f[id].medical.parts[i].stun = 6.0;
    let off = sim.detach_limb(id, 0);
    println!("taken off: {:?}", off.as_ref().map(|l| (&l.name, l.robot)));
    show(&sim, id, "arm taken off");
    println!("attach again: {:?}", sim.attach_limb(id, off.unwrap()).map_err(|i| i.name));
    show(&sim, id, "arm on again");
    // repair: self-treatment with a Skeleton Repair Kit (Task_FirstAid's robot mode)
    let kit = kenshi_char::inventory::Item::from_record(rec("Skeleton Repair Kit"), 1);
    let _ = sim.folk[id].inventory.add(kit, false);
    sim.arena.f[id].skills.levels.insert(S::StatRobotics, 40.0);
    sim.folk[id].first_aid = Some(id);
    let mut t = 0.0;
    while sim.folk[id].first_aid.is_some() && t < 120.0 {
        sim.first_aid_tick(0.1);
        t += 0.1;
        if (t * 10.0) as i32 % 50 == 0 {
            let i = sim.limb_part(id, 0).unwrap();
            let p = &sim.arena.f[id].medical.parts[i];
            println!("  t {t:.1}: robot mode {:?} arm flesh {:.1} treatment {:.1} of {:.1}", sim.folk[id].first_aid_robot, p.flesh, p.treatment, p.max_health());
        }
    }
    println!("repair done after {t:.1} s");
    show(&sim, id, "after repair");
    // (testing) KSAVE=<dir>: the squad written in Kenshi's own save layout (F022551's "limbs"
    // state and references, the parts' "wear", the limb items' "dam" / "wear" / "stun"), read
    // back and imported into a fresh world
    if let Ok(dir) = std::env::var("KSAVE") {
        let i = sim.limb_part(id, 0).unwrap();
        sim.arena.f[id].medical.parts[i].flesh -= 12.0;
        sim.arena.f[id].medical.parts[i].max_loss += 3.0;
        let leg = sim.limb_part(id, 2).unwrap();
        let rarm = sim.limb_part(id, 1).unwrap();
        sim.arena.f[id].medical.parts[rarm].max_loss = 7.5;
        let part = |sim: &Sim, pid: usize, k: usize| {
            let p = &sim.arena.f[pid].medical.parts[k];
            format!("slot {} robotic {} flesh {:.1} wear {:.1} stun {:.1} most {:.1}", p.slot, p.robotic, p.flesh, p.max_loss, p.stun, p.max_a)
        };
        println!("saved: left arm {} / right arm {} / left leg {}", part(&sim, id, i), part(&sim, id, rarm), part(&sim, id, leg));
        let k = sim.kenshi_snapshot(|_| None);
        kenshi_game::kenshi_save::write(Path::new(&dir), &k).expect("write");
        let back = kenshi_game::kenshi_save::read(Path::new(&dir)).expect("read");
        let c = back.squads.iter().flat_map(|q| &q.characters).next().unwrap();
        println!("read: limb states {:?}, limbs {:?}", c.limb_states, c.limbs.iter().map(|(s, it)| (*s, it.record.clone(), it.quality, it.robot)).collect::<Vec<_>>());
        let mut fresh = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
        fresh.no_spawns();
        fresh.apply_kenshi(&back, &kenshi_game::kenshi_save::ImportOptions::default());
        let nid = fresh.folk.iter().find(|p| p.player).map(|p| p.id).unwrap();
        let (fi, fr, fl) = (fresh.limb_part(nid, 0).unwrap(), fresh.limb_part(nid, 1).unwrap(), fresh.limb_part(nid, 2).unwrap());
        println!("imported: left arm {} / right arm {} / left leg {}", part(&fresh, nid, fi), part(&fresh, nid, fr), part(&fresh, nid, fl));
        println!("imported limbs: {:?}", fresh.folk[nid].limbs.iter().map(|l| l.as_ref().map(|l| (l.name.clone(), l.quality))).collect::<Vec<_>>());
        show(&fresh, nid, "imported");
    }
}
