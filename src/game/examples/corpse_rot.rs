//! "Corpses rot" (headless): two townsmen killed, one left lying, one taken out of the loaded
//! zones, and one of the player's two people killed and lifted by the other (put down after 16
//! game hours); whether the first
//! gets flies after 4 game hours and is gone after 12 ("corpse decayed"), the carried one lasts
//! while carried and 6 hours more, and the one away goes at once ("corpse unloaded"); then a save
//! round trip keeps a body's death clock.
//! `TOWN_HOUR_SECONDS=2 cargo run --release -p kenshi-game --example corpse_rot -- <install> X Y`
use kenshi_game::sim::Sim;
use kenshi_world::navmesh::METRES;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    // two of the player's people (the zones round them are loaded)
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:2".to_string()]);
    sim.no_spawns();
    sim.step();
    println!("an hour is {} s; zones loaded {:?}", sim.hour_secs(), sim.live_zones.keys().collect::<Vec<_>>());
    let alive = |sim: &Sim, i: usize| {
        let p = &sim.folk[i];
        !p.player && !p.dead && !p.down && !p.away && p.race.is_none() && p.carried_by.is_none() && p.prison.is_none()
    };
    let mut pick = (0..sim.folk.len()).filter(|&i| alive(&sim, i));
    let (left, away) = (pick.next().unwrap(), pick.next().unwrap());
    let squad: Vec<usize> = sim.folk.iter().filter(|p| p.player && p.race.is_none()).map(|p| p.id).collect();
    let [carrier, carried] = squad[..2] else {
        println!("needs two of the player's people");
        return;
    };
    for k in [left, carried, away] {
        sim.knock_out(k);
        sim.folk[k].dead = true;
    }
    // the dead one lifted onto the carrier's shoulder
    sim.order_pickup(&[carrier], carried);
    // the one away: 3 zones off, out of the loaded ones
    let far = sim.folk[away].mover.position;
    let off = 3.0 * kenshi_world::ZONE_SIZE * METRES;
    sim.folk[away].mover.position = [far[0] + off, far[1], far[2]];
    sim.arena.f[away].mover.position = sim.folk[away].mover.position;
    println!("dead: left {left}, carried {carried} (by {carrier}), away {away}");
    let hour = |sim: &Sim| sim.start_hour() + sim.hours_gone();
    let died = hour(&sim);
    let mut last = String::new();
    let mut put_down = false;
    let mut saved = false;
    while hour(&sim) - died < 26.0 {
        sim.step();
        let h = hour(&sim) - died;
        if !put_down && h >= 16.0 {
            put_down = true;
            sim.order_put_down(&[carrier]);
            println!("hour +{h:.2}: {carried} put down (clock {:.2} = +{:.2})", sim.folk[carried].decay, sim.folk[carried].decay as f64 - died);
        }
        if !saved && h >= 2.0 {
            // a save round trip keeps the death clock
            saved = true;
            let save = sim.snapshot((zx, zy), |_| None);
            let text = ron::to_string(&save).unwrap();
            let back: kenshi_game::save::SaveGame = ron::from_str(&text).unwrap();
            let kept: Vec<f32> = back.people.iter().filter(|n| n.dead).map(|n| n.decay).collect();
            println!("hour +{h:.2}: saved; the dead's death clocks in the save {kept:?}");
        }
        let state = [left, carried, away].map(|k| format!("{k}: gone {} carried {} flies {} clock +{:.0}", sim.folk[k].away, sim.folk[k].carried_by.is_some(), sim.folk[k].flies, if sim.folk[k].decay == 0.0 { f64::NAN } else { sim.folk[k].decay as f64 - died })).join("; ");
        if state != last {
            println!("hour +{h:.2}: {state}");
            last = state;
        }
    }
}
