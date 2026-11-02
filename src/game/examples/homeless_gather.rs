//! A campaign's forces drawing on its faction's loaded homeless squads (headless): the world
//! spawns its wandering squads round the player (F048137); the campaign named by
//! KENSHI_CAMPAIGN (with KENSHI_CAMPAIGN_AT_SQUAD=1, on the player's squad) sets out at the
//! first check and gathers its forces (F050801): its faction's loaded platoons with no home and
//! no target (Faction +0x210) include the wandering ones, taken on where they stand:
//! `KENSHI_CAMPAIGN=<name> KENSHI_CAMPAIGN_AT_SQUAD=1 cargo run --release -p kenshi-game --example homeless_gather -- <install> X Y [seconds]`
//! (KENSHI_WORLD_DEBUG=1 prints the spawns' platoons taken on.) E.g. "Merchant Animals nomad"
//! at 12 40 takes on the Merchant Nomads spawned in zone 12.39 (no Nomads town within 50000
//! units, so no home), where the squads with a home are passed over.
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(60.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    let mut seen = 0;
    while sim.t < seconds {
        sim.step();
        sim.messages.clear();
        let campaign: Vec<usize> = (0..sim.world.squads.len()).filter(|&k| sim.world.squads[k].alive && sim.world.squads[k].campaign.is_some()).collect();
        if campaign.len() != seen {
            seen = campaign.len();
            // the wandering squads about as it gathers: faction, template, home as made
            if let Some(pop) = sim.population.as_ref() {
                for (ms, z, t) in &pop.squads {
                    let Some(&m) = ms.first() else { continue };
                    println!("  wandering squad {t} in zone {z:?}: {} people of {:?}, home {:?}, platoon {:?}, world squad {:?}", ms.len(), sim.folk[m].faction, pop.home_town.get(&m), sim.folk[m].platoon, sim.folk[m].world_squad);
                }
            }
            for &k in &campaign {
                let s = &sim.world.squads[k];
                let homeless = s.members.iter().any(|m| sim.population.as_ref().is_some_and(|pop| pop.squads.iter().any(|(ms, _, _)| ms.contains(m))));
                println!(
                    "t {:.0}: campaign squad {k} ({}) of {:?}: {} people, {}, {}",
                    sim.t,
                    s.template,
                    s.faction,
                    s.members.len(),
                    if s.active { "loaded" } else { "unloaded" },
                    if homeless { "a wandering squad of the population" } else { "made or kept" }
                );
            }
        }
    }
}
