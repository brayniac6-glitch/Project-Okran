//! A sneaking character is seen from further off in a lamp's light than in the dark
//! (crate::light: Character +0xd8, F039237 / F051584 / F051551, read by F046498):
//! `cargo run --release -p kenshi-game --example light_stealth -- <install> X Y [hour]`
//! At night (hour 1 by default) the player's character sneaks, standing still, next to the
//! town's brightest outdoor lamp, then far from every light; a townsman looks at them from ever
//! further off, and the furthest he sees them from is printed for each, with the lights.
use kenshi_game::sim::Sim;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let hour: f64 = a.get(3).map_or(1.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    sim.step();
    sim.start_hour = (hour - sim.hours_gone()).rem_euclid(24.0);
    sim.gather_lights();
    let me = sim.folk.iter().find(|p| p.player && !p.dead).map(|p| p.id).unwrap();
    let seer = sim.folk.iter().find(|p| !p.player && !p.dead && !p.away && !p.down).map(|p| p.id).unwrap();
    let ls = &sim.light_state.lights;
    println!("hour {:.2}; {} lights placed ({} indoors); target {me}, seer {seer} ({})", sim.start_hour + sim.hours_gone(), ls.len(), ls.iter().filter(|l| l.inside.is_some()).count(), sim.folk[seer].name);
    // the brightest outdoor point light of the zone
    let zone = (zx, zy);
    let lamp = ls
        .iter()
        .filter(|l| l.inside.is_none() && l.spot.is_none() && l.zone == zone)
        .max_by(|a, b| (a.power * a.range).total_cmp(&(b.power * b.range)))
        .cloned()
        .expect("an outdoor lamp");
    println!("lamp at {:?}: range {}, power {:.2}", lamp.at.to_array().map(|v| v as i32), lamp.range, lamp.power);
    // a dark spot: the zone's point furthest from every light (on a coarse grid round the lamp)
    let mut dark = lamp.at;
    let mut best = 0.0;
    for i in -20..=20 {
        for j in -20..=20 {
            let p = lamp.at + bevy::math::Vec3::new(i as f32 * 100.0, 0.0, j as f32 * 100.0);
            let near = ls.iter().map(|l| l.at.distance(p) - l.range).fold(f32::MAX, f32::min);
            if near > best {
                best = near;
                dark = p;
            }
        }
    }
    let ground = |sim: &mut Sim, x: f32, z: f32| sim.terrain.height_at(x, z).unwrap_or(lamp.at.y);
    let spots = [("by the lamp", [lamp.at.x + 20.0, 0.0, lamp.at.z]), ("in the dark", [dark.x, 0.0, dark.z])];
    for (name, at) in spots {
        let at = [at[0], ground(&mut sim, at[0], at[2]), at[2]];
        let mut furthest = 0;
        let mut lit_me = 0.0;
        for d in (20..=1500).step_by(20) {
            let from = [at[0] - d as f32, ground(&mut sim, at[0] - d as f32, at[2]), at[2]];
            for (id, spot) in [(me, at), (seer, from)] {
                let p = &mut sim.folk[id];
                p.mover.position = spot.map(|v| v / 10.0);
                p.mover.velocity = [0.0; 3];
                p.inside = None;
                p.sneaking = id == me;
                p.down = false;
            }
            sim.folk[seer].facing = [1.0, 0.0, 0.0];
            // F046498 asks for both one's light; Character::update works it out (F039237)
            sim.visibility(seer, me);
            sim.light_tick();
            let v = sim.visibility(seer, me);
            if d == 20 {
                lit_me = sim.light_on(me);
                let lit_seer = sim.light_on(seer);
                println!("{name}: target at {:?}, its light {:.3} (+0xd8 {:.3}), the seer's {:.3}", at.map(|v| v as i32), lit_me, sim.light_state.of(me, 0.0), lit_seer);
            }
            if v > kenshi_ai::perception::SEEN_THRESHOLD {
                furthest = d;
            }
        }
        println!("{name}: seen sneaking from up to {furthest} units (light {lit_me:.3})");
    }
}
