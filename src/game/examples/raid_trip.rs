//! A campaign's raid played out headless (set KENSHI_CAMPAIGN=<name>, KENSHI_CAMPAIGN_NEAR):
//! what becomes of the player's people.
//! `cargo run --release -p kenshi-game --example raid_trip -- <install> X Y <seconds> [extras]`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a[3].parse().unwrap();
    let extras: Vec<String> = a.iter().skip(4).cloned().collect();
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &extras);
    let players: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    // (testing) RAID_FOOD_STORE: a storage of 10 dried meat beside the squad
    if std::env::var("RAID_FOOD_STORE").is_ok() {
        let data = sim.data.clone();
        let store = data.records.values().find(|r| r.name.starts_with("Storage Crate")).expect("storage");
        let meat = data.records.values().find(|r| r.name == "Dried Meat").expect("food");
        let at = sim.folk[players[0]].mover.position_units();
        let mut b = kenshi_game::base::PlayerBuilding::new(store, [at[0] + 100.0, at[1], at[2]], 0.0);
        b.done = true;
        b.confirmed = true;
        if b.storage.is_none() {
            b.storage = Some(kenshi_char::inventory::Inventory { sections: vec![kenshi_char::inventory::Section::new("main", 8, 8, kenshi_char::inventory::ANY)] });
        }
        b.storage.as_mut().unwrap().add(kenshi_char::inventory::Item::from_record(meat, 10), false);
        sim.buildings.push(b);
    }
    // (testing) RAID_OUTPOST: a building that "creates player town" beside the squad, built: the
    // player's outpost a territorial campaign's target finder looks for
    if std::env::var("RAID_OUTPOST").is_ok() {
        let data = sim.data.clone();
        let mut town: Vec<&kenshi_data::GameData> = data.records.values().filter(|r| r.bools.get("creates player town").copied().unwrap_or(false)).collect();
        town.sort_by(|a, b| a.string_id.cmp(&b.string_id));
        let rec = town.first().expect("a building that creates a player town");
        let at = sim.folk[players[0]].mover.position_units();
        let mut b = kenshi_game::base::PlayerBuilding::new(rec, [at[0] + 150.0, at[1], at[2]], 0.0);
        b.done = true;
        b.confirmed = true;
        sim.buildings.push(b);
        println!("outpost building {} at {:?}", rec.name, [at[0] + 150.0, at[1], at[2]]);
    }
    // (testing) RAID_HOUSE: a built Small Shack (a building with an interior, "creates player
    // town") 300 units off the squad: the outpost's building raiders run into (216)
    if std::env::var("RAID_HOUSE").is_ok() {
        let data = sim.data.clone();
        let rec = data.records.values().find(|r| r.name == "Small Shack" && r.item_type() == Some(kenshi_data::ItemType::Building)).expect("Small Shack");
        let at = sim.folk[players[0]].mover.position_units();
        let to = [at[0], at[1], at[2] + 300.0];
        let to = sim.nav.closest_point(to.map(|v| v * kenshi_world::navmesh::METRES), 50.0).map_or(to, |(_, q)| q.map(|v| v / kenshi_world::navmesh::METRES));
        let mut b = kenshi_game::base::PlayerBuilding::new(rec, to, 0.0);
        b.done = true;
        b.confirmed = true;
        sim.buildings.push(b);
        println!("house {} at {:?}", rec.name, to);
    }
    // (testing) RAID_CAPTIVE: one of the campaign's own people (its first "squads to use"
    // template, following "inherits from") caged in the cage nearest the player's people, held
    // by the town about it (its faction): the captive its assault's Liberating prisoners (276)
    // lets out; the rest of that squad sent away
    let mut captive: Option<usize> = None;
    if std::env::var("RAID_CAPTIVE").is_ok() {
        let data = sim.data.clone();
        let name = std::env::var("KENSHI_CAMPAIGN").expect("KENSHI_CAMPAIGN");
        let c = data.records.values().find(|r| r.name == name && r.item_type() == Some(kenshi_data::ItemType::FactionCampaign)).expect("campaign");
        let mut template = c.refs("squads to use").first().map(|t| t.0.clone());
        let mut parents: Vec<String> = c.refs("inherits from").iter().map(|p| p.0.clone()).collect();
        while template.is_none() && !parents.is_empty() {
            let p = parents.remove(0);
            if let Some(r) = data.get(&p) {
                template = r.refs("squads to use").first().map(|t| t.0.clone());
                parents.extend(r.refs("inherits from").iter().map(|p| p.0.clone()));
            }
        }
        let template = template.expect("a squad template");
        let at = sim.folk[players[0]].mover.position_units();
        let d = |q: [f32; 3]| (q[0] - at[0]).hypot(q[2] - at[2]);
        let cages: Vec<usize> = (0..sim.furn.len()).filter(|&k| sim.furn[k].function == kenshi_world::furniture::BF_CAGE).collect();
        for &k in &cages {
            let q = sim.furn[k].position;
            println!("cage {k} {} at {:?}, {:.0} off, ground {:?}", sim.furn[k].name, q.map(|v| v as i32), d(q), sim.terrain.height_at(q[0], q[2]).map(|v| v as i32));
        }
        // (testing) RAID_CAGE=<k>: that cage, else the nearest
        let cage = match std::env::var("RAID_CAGE").ok().and_then(|v| v.parse::<usize>().ok()) {
            Some(k) => k,
            None => cages.iter().copied().min_by(|&a, &b| d(sim.furn[a].position).total_cmp(&d(sim.furn[b].position))).expect("a cage"),
        };
        let q = sim.furn[cage].position;
        // (testing) RAID_PLAYERS_AT_CAGE: the player's people moved to the navmesh beside it, so
        // the raid comes to the cage
        if std::env::var("RAID_PLAYERS_AT_CAGE").is_ok() {
            for (n, &i) in players.iter().enumerate() {
                let to = [q[0] + 60.0 + 30.0 * n as f32, q[1], q[2]];
                if let Some((_, w)) = sim.nav.closest_point(to.map(|v| v * kenshi_world::navmesh::METRES), 50.0) {
                    sim.folk[i].mover.position = w;
                    sim.arena.f[i].mover.position = w;
                }
            }
        }
        let town = kenshi_world::town::current_town(&sim.towns, q, None).and_then(|t| sim.towns[t].faction.clone()).unwrap_or_default();
        let ids = sim.spawn_template(&template, q).expect("spawned");
        let x = ids[0];
        for &o in &ids[1..] {
            sim.folk[o].away = true;
        }
        // its people the campaign's side: its "faction override", else the faction listing it
        let side = c.refs("faction override").first().map(|f| f.0.clone()).or_else(|| {
            data.of_type(kenshi_data::ItemType::Faction).find(|f| f.refs("campaigns").iter().any(|r| r.0 == c.string_id)).map(|f| f.string_id.clone())
        });
        if sim.folk[x].faction.is_none() {
            sim.folk[x].faction = side;
        }
        sim.imprison(x, cage, &town, false);
        captive = Some(x);
        println!("captive {x} ({:?}) caged in cage {cage} at {:?}, held by {town}", sim.folk[x].faction, q);
    }
    let mut last = String::new();
    let mut was_down: Vec<bool> = Vec::new();
    let mut caged_was = true;
    let mut knocked = false;
    while sim.t < seconds {
        sim.step();
        // (testing) the player's people go down once raiders are near: the victory plays out
        // (RAID_NO_KO: they stay up, to see the raiders' announcement)
        // (RAID_KO_AFTER: only once a campaign is past its approach, its announcement made)
        let assault = std::env::var("RAID_KO_AFTER").is_err() || sim.world.phases.values().any(|p| p.phase >= 1);
        if !knocked && assault && std::env::var("RAID_NO_KO").is_err() && sim.tick.is_multiple_of(60) {
            let near = sim.folk.iter().any(|p| {
                p.world_squad.is_some() && !p.away && players.iter().any(|&i| {
                    let (a, b) = (p.mover.position_units(), sim.folk[i].mover.position_units());
                    (a[0] - b[0]).hypot(a[2] - b[2]) < 300.0
                })
            });
            if near {
                knocked = true;
                for &i in &players {
                    sim.knock_out(i);
                    sim.arena.f[i].medical.knockout_time = 600.0;
                }
                println!("t {:.0}: the player's people knocked out", sim.t);
            }
        }
        // RAID_CAPTIVE: the captive let out
        if let Some(x) = captive {
            let caged = sim.folk[x].prison.as_ref().is_some_and(|p| !p.out);
            if caged != caged_was {
                caged_was = caged;
                println!("t {:.1}: captive {x} caged {caged}", sim.t);
                // who stood by it then, and what they were doing
                let c = sim.folk[x].mover.position_units();
                for q in sim.folk.iter().filter(|q| q.id != x && !q.away && !q.dead && (q.mover.position_units()[0] - c[0]).hypot(q.mover.position_units()[2] - c[2]) < 200.0) {
                    println!("  by it: {} {:?} goal {:?} queue {:?}", q.id, q.faction, q.ai.current.as_ref().map(|t| (t.task, t.target)), q.ai.queue.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>());
                }
            }
        }
        // RAID_SQUADS: each campaign squad's place, route left and people every 30 s
        if std::env::var("RAID_SQUADS").is_ok() && sim.tick.is_multiple_of(1800) {
            for (k, q) in sim.world.squads.iter().enumerate().filter(|(_, q)| q.alive && matches!(q.goal, kenshi_game::world::Goal::Campaign { .. } | kenshi_game::world::Goal::Home { .. }) && !q.members.is_empty()) {
                let people: Vec<String> = q.members.iter().map(|&m| {
                    let p = &sim.folk[m];
                    format!("{m}@{:?} {:?} q{:?}{}", p.mover.position_units().map(|v| v as i32), p.ai.current.as_ref().map(|c| c.task), p.ai.queue.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>(), sim.player_interiors.building_at(p.mover.position_units()).map_or(String::new(), |b| format!(" in house {b}")))
                }).collect();
                let home = matches!(q.goal, kenshi_game::world::Goal::Home { .. });
                println!("squad {k} t {:.0}: {}at {:?} route {} won {:?} active {} people {}", sim.t, if home { "going home, " } else { "" }, q.pos.map(|v| v as i32), q.route.len(), q.won, q.active, people.join(", "));
            }
        }
        // RAID_DOWN: each one who goes down, and why it might be
        if std::env::var("RAID_DOWN").is_ok() {
            was_down.resize(sim.folk.len(), false);
            for i in 0..sim.folk.len() {
                if sim.folk[i].down && !was_down[i] {
                    let m = &sim.arena.f[i].medical;
                    let worst = m.parts.iter().map(|q| (q.health(), q.id.clone())).min_by(|a, b| a.0.total_cmp(&b.0));
                    println!("down {i} {} t {:.1}: hunger {:.0} blood {:.0}/{:.0} worst {:?} fighting {} at {:?}", sim.display_name(i), sim.t, m.hunger.level, m.blood, m.max_blood, worst, sim.arena.f[i].active, sim.folk[i].mover.position_units().map(|v| v as i32));
                }
                was_down[i] = sim.folk[i].down;
            }
        }
        // RAID_TRACE=<id>,<from>,<to>: that person's mover each tick between the times (s)
        if let Ok(v) = std::env::var("RAID_TRACE") {
            let q: Vec<f32> = v.split(',').map(|s| s.parse().unwrap()).collect();
            let w = q[0] as usize;
            if w < sim.folk.len() && sim.t >= q[1] && sim.t <= q[2] {
                let p = &sim.folk[w];
                println!(
                    "trace {w} t {:.3} at {:?} v {:?} face {:?} over {:?} follow {} next {:?} pending {}",
                    sim.t,
                    p.mover.position.map(|v| (v * 1000.0).round() / 1000.0),
                    p.mover.velocity.map(|v| (v * 100.0).round() / 100.0),
                    p.pathing.face.map(|f| (f.section, f.face)),
                    sim.nav.vertical_face(p.mover.position, 4.0).map(|(f, y)| (f.face, (y * 100.0).round() / 100.0)),
                    p.pathing.follow.is_some(),
                    p.pathing.follow.as_ref().map(|f| (f.path.next, f.path.edges.len())),
                    p.pathing.pending
                );
                let c = p.mover.position;
                let close: Vec<(usize, f32, bool)> = sim
                    .folk
                    .iter()
                    .filter(|o| o.id != p.id && !o.away && (o.mover.position[0] - c[0]).hypot(o.mover.position[2] - c[2]) < 2.0)
                    .map(|o| (o.id, ((o.mover.position[0] - c[0]).hypot(o.mover.position[2] - c[2]) * 100.0).round() / 100.0, o.straight.is_some()))
                    .collect();
                println!("  straight {:?} near {close:?}", p.straight.map(|(d, l)| (d.map(|v| (v * 100.0).round() / 100.0), l)));
                let w = &p.pathing.walls;
                let mut near: Vec<(f32, [f32; 3], [f32; 3], [f32; 3])> = w
                    .list
                    .iter()
                    .map(|&(a, b, n)| {
                        let e = [b[0] - a[0], b[2] - a[2]];
                        let l = e[0] * e[0] + e[1] * e[1];
                        let t = if l > 0.0 { (((c[0] - a[0]) * e[0] + (c[2] - a[2]) * e[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
                        ((c[0] - a[0] - e[0] * t).hypot(c[2] - a[2] - e[1] * t), a, b, n)
                    })
                    .collect();
                near.sort_by(|x, y| x.0.total_cmp(&y.0));
                println!(
                    "  walls {} centre {:?} reach {:.2} again {} nearest {:?}",
                    w.list.len(),
                    w.centre.map(|v| (v * 100.0).round() / 100.0),
                    w.reach,
                    w.again,
                    near.iter().take(3).map(|x| ((x.0 * 100.0).round() / 100.0, x.1.map(|v| (v * 100.0).round() / 100.0), x.2.map(|v| (v * 100.0).round() / 100.0), x.3.map(|v| (v * 100.0).round() / 100.0))).collect::<Vec<_>>()
                );
            }
        }
        // RAID_WATCH=<id>: that person's body every 5 s (why it goes down)
        if let Some(w) = std::env::var("RAID_WATCH").ok().and_then(|v| v.parse::<usize>().ok())
            && sim.tick.is_multiple_of(300)
            && w < sim.folk.len()
        {
            let f = &sim.arena.f[w];
            let m = &f.medical;
            let worst = m.parts.iter().map(|q| (q.health(), q.id.clone())).min_by(|a, b| a.0.total_cmp(&b.0));
            println!("watch {w} t {:.0}: enemies sensed {} down {} away {} hunger {:.0} stomach {:.0} blood {:.0}/{:.0} worst {:?} active {} at {:?} task {:?} queue {:?} orders {:?} pending {} follow {}", sim.t, sim.folk[w].sensor_enemies, sim.folk[w].down, sim.folk[w].away, m.hunger.level, m.hunger.stomach, m.blood, m.max_blood, worst, f.active, sim.folk[w].mover.position_units().map(|v| v as i32), sim.folk[w].ai.current.as_ref().map(|c| (c.task, c.target)), sim.folk[w].ai.queue.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>(), sim.folk[w].ai.orders.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>(), sim.folk[w].pathing.pending, sim.folk[w].pathing.follow.is_some());
        }
        if sim.tick.is_multiple_of(600) {
            let state: Vec<String> = players
                .iter()
                .map(|&i| {
                    let p = &sim.folk[i];
                    let q = p.mover.position_units();
                    format!(
                        "{i}: down {} away {} carried {:?} slave {:?} shackled {} at [{:.0}, {:.0}]",
                        p.down,
                        p.away,
                        p.carried_by,
                        p.slave.as_ref().map(|s| s.faction.clone()),
                        p.shackled,
                        q[0],
                        q[2]
                    )
                })
                .collect();
            let s = state.join("; ");
            if s != last {
                println!("t {:.0}: {s}", sim.t);
                last = s;
            }
        }
    }
    let food: u32 = sim.buildings.iter().filter_map(|b| b.storage.as_ref()).flat_map(|s| s.sections.iter()).flat_map(|s| s.items.iter()).filter(|i| i.item.food.is_some()).map(|i| i.item.quantity).sum();
    println!("food left in storage: {food}");
    for (conv, fx) in &sim.npc_talks {
        println!("conversation: {} says {:?}, replies {:?}, effects {fx:?}", sim.display_name(conv.npc), conv.npc_text, conv.choices.iter().map(|c| c.1.clone()).collect::<Vec<_>>());
    }
    for (who, text) in &sim.said {
        println!("said: {}: {text}", sim.display_name(*who));
    }
    for m in &sim.messages {
        println!("message: {m}");
    }
    if let Some(x) = captive {
        let p = &sim.folk[x];
        println!("captive {x} at the end: dead {} away {} prison {:?} at {:?} goal {:?}", p.dead, p.away, p.prison.as_ref().map(|pr| (pr.cage, pr.out)), p.mover.position_units().map(|v| v as i32), p.ai.current.as_ref().map(|c| c.task));
    }
}
