//! The factions' platoons loaded and unloaded (Kenshi's Platoon: its ActivePlatoon here, its
//! UnloadedPlatoon away; F036670, F041607, F045434, F045414), played out headless:
//!
//! 1. a free squad of the campaign's faction is put far off, unloaded (an UnloadedPlatoon with
//!    no campaign, no target, its faction's town nearest the player its home; persistent so it
//!    is kept);
//! 2. the campaign (KENSHI_CAMPAIGN=<name>, KENSHI_CAMPAIGN_AT_SQUAD) sets out: its forces
//!    (F050801) draw on that unloaded squad from its war manager's map;
//! 3. its squads walk unloaded at the campaign's "travel speed unloaded" and are loaded with their
//!    people as they come into the loaded zones round the player;
//! 4. the player's squad is then moved 4 zones away: the loaded zones go with it, the campaign's
//!    squads (kept: their campaign not over) are unloaded and walk on, away;
//! 5. the player's squad is moved back: they are loaded again, with the same people.
//!
//! `cargo run --release -p kenshi-game --example platoon_trip -- <install> X Y <seconds> player:4`
//! with KENSHI_CAMPAIGN=<campaign name>, KENSHI_CAMPAIGN_AT_SQUAD=1 (and optionally
//! PLATOON_AWAY_AT / PLATOON_BACK_AT, the seconds after the squads are loaded to move the player
//! away and back; defaults 30 and 330).
use kenshi_game::sim::Sim;
use kenshi_game::world::Goal;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a[3].parse().unwrap();
    let away_after: f32 = std::env::var("PLATOON_AWAY_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(30.0);
    let back_after: f32 = std::env::var("PLATOON_BACK_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(330.0);
    let extras: Vec<String> = a.iter().skip(4).cloned().collect();
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &extras);
    sim.no_spawns();
    let players: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    let home = sim.folk[players[0]].mover.position_units();
    // the world starts on the first tick
    sim.step();
    // 1. a free squad of the campaign's faction, unloaded far off
    let data = sim.data.clone();
    let cname = std::env::var("KENSHI_CAMPAIGN").expect("KENSHI_CAMPAIGN=<campaign name>");
    let c = data.records.values().find(|r| r.name == cname).expect("campaign").clone();
    let listed = kenshi_game::world::campaign_squads_to_use(&data, &c);
    let side = c.refs("faction override").first().map(|(f, _)| f.clone()).or_else(|| {
        listed.first().and_then(|t| data.get(t)).and_then(|t| t.refs("faction").first().map(|(f, _)| f.clone()))
    });
    let free = match (listed.first(), side.clone()) {
        (Some(t), Some(side)) => {
            let at = [home[0] + 3.0 * kenshi_world::ZONE_SIZE, home[1], home[2] + 2.0 * kenshi_world::ZONE_SIZE];
            let k = sim.add_world_squad(t, at, Goal::Campaign { campaign: String::new(), target: at, there: 0.0, hostile: false }, 0.0);
            let s = &mut sim.world.squads[k];
            s.route.clear();
            s.side = Some(side);
            s.nest_home = None;
            s.persistent = true;
            // its home: its faction's town nearest the player (so among the campaign's homes;
            // one with no home nor campaign would stop being persistent, F050353)
            let d = |t: &kenshi_world::town::Town| (t.position[0] - home[0]).hypot(t.position[2] - home[2]);
            let town = (0..sim.towns.len()).filter(|&t| sim.towns[t].faction.as_deref() == s.side.as_deref() && sim.towns[t].kind != 8).min_by(|&x, &y| d(&sim.towns[x]).total_cmp(&d(&sim.towns[y])));
            let s = &mut sim.world.squads[k];
            s.home = town;
            println!("free squad {k} ({t}) put unloaded at {:?}, no campaign, home {:?}", at.map(|v| v as i32), town.map(|t| sim.towns[t].name.clone()));
            Some(k)
        }
        _ => None,
    };
    let mut taken = false;
    let mut loaded_at: Option<f32> = None;
    let mut moved = 0;
    let mut first_people: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut last = String::new();
    while sim.t < seconds {
        sim.step();
        // 2. the unloaded free squad taken on
        if let Some(k) = free
            && !taken
            && sim.world.squads[k].campaign.is_some()
        {
            taken = true;
            println!("t {:.0}: free squad {k} taken on for {:?} while unloaded (active {})", sim.t, sim.world.squads[k].campaign, sim.world.squads[k].active);
        }
        let campaign: Vec<usize> = (0..sim.world.squads.len()).filter(|&k| sim.world.squads[k].alive && sim.world.squads[k].campaign.is_some()).collect();
        // 3. all of them loaded
        if loaded_at.is_none() && !campaign.is_empty() && campaign.iter().all(|&k| sim.world.squads[k].active) {
            loaded_at = Some(sim.t);
            first_people = campaign.iter().map(|&k| (k, sim.world.squads[k].members.clone())).collect();
            println!("t {:.0}: all {} campaign squads loaded: {:?}", sim.t, campaign.len(), first_people);
        }
        // 4. / 5. the player's squad moved 4 zones away, then back
        if let Some(t0) = loaded_at {
            let to = match moved {
                0 if sim.t >= t0 + away_after => Some([home[0] - 4.0 * kenshi_world::ZONE_SIZE, home[1], home[2]]),
                1 if sim.t >= t0 + back_after => Some(home),
                _ => None,
            };
            if let Some(to) = to {
                moved += 1;
                for (j, &i) in players.iter().enumerate() {
                    let spot = [to[0] + j as f32 * 20.0, to[1], to[2]];
                    sim.folk[i].mover.position = spot.map(|v| v * 0.1);
                    sim.arena.f[i].mover.position = sim.folk[i].mover.position;
                }
                println!("t {:.0}: the player's squad moved to {:?}", sim.t, to.map(|v| v as i32));
            }
        }
        if sim.tick.is_multiple_of(600) {
            let state: Vec<String> = campaign
                .iter()
                .map(|&k| {
                    let s = &sim.world.squads[k];
                    format!("{k}: {} job {} at {:?} route {} people {:?}", if s.active { "loaded" } else { "unloaded" }, s.job, s.pos.map(|v| v as i32), s.route.len(), s.members)
                })
                .collect();
            let s = state.join("; ");
            if s != last {
                println!("t {:.0}: {s}", sim.t);
                last = s;
            }
        }
    }
    // the same people back
    for (k, people) in &first_people {
        let s = &sim.world.squads[*k];
        println!("squad {k}: alive {} {} people {:?} (first loaded with {people:?}): {}", s.alive, if s.active { "loaded" } else { "unloaded" }, s.members, if s.members == *people { "the same" } else { "CHANGED" });
    }
}
