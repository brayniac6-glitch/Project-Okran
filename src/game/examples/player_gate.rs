//! The player's walls with a gate (kenshi_game::player_cut, crate::doors), and who passes the
//! gate's line while its doorway is shut (open under 0.6, F029335):
//! `cargo run --release -p kenshi-game --example player_gate -- <install> X Y [seconds]`
//!
//! A square of "Makeshift Wall" round a point 60 m off the player's squad, its south side's
//! middle piece a "Makeshift Gate", built (kenshi_game::player_cut::test_square); the gate's doorway faces on the navmesh listed (their
//! data, 4 open / 5 shut). PG_MODE=squad (default): the squad put outside the gate and ordered
//! into the square, the gate shut for a third of the time, then opened, then shut again;
//! PG_LOCK=1 locks it while shut. PG_MODE=raid: the squad inside, four more people made
//! Dust Bandits hostile to the player outside (four of the squad made so), each sent in every 5 s. Every tick a crossing of
//! the gate's line within its ends while the doorway is shut is printed ("CROSS"), and with
//! PG_TRACE=1 each one's distance past the line (units, + inside) every 0.5 s within 10 m.
use kenshi_game::sim::{DOOR_NAV_OPEN, PLAYER_FACTION, Sim};
use kenshi_world::navmesh::METRES;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = Path::new(&a[0]);
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(120.0, |s| s.parse().unwrap());
    let raid = std::env::var("PG_MODE").is_ok_and(|v| v == "raid");
    let mut sim = Sim::load(root, zx, zy, 0, &[if raid { "player:8" } else { "player:4" }.to_string()]);
    sim.no_spawns();
    let res = kenshi_io::resources::Resources::index(root);
    let data = sim.data.clone();
    let mut players: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    // (a raid: the second four of the squad made raiders)
    let spare: Vec<usize> = if raid { players.split_off(4) } else { vec![] };
    let me = sim.folk[players[0]].mover.position_units();
    // the square: its middle 60 m east of the squad, its sides 3 pieces long
    let mid = [me[0] + 600.0, me[2]];
    let near = sim.placed_at.iter().filter(|q| (q[0] - mid[0]).hypot(q[2] - mid[1]) < 600.0).count();
    let side = kenshi_game::player_cut::test_square(&mut sim, mid);
    let placed: Vec<(String, [i32; 3], i32)> = sim.buildings.iter().map(|b| (data.get(&b.record).map_or(String::new(), |r| r.name.clone()), b.at.map(|v| v as i32), (b.yaw.to_degrees()) as i32)).collect();
    println!("placements within 60 m of the middle: {near}; square round {:?}, side {side:.0}: {placed:?}", mid.map(|v| v as i32));
    let mut cut = kenshi_game::player_cut::PlayerCut::default();
    kenshi_game::player_cut::cut_player_buildings(&mut sim, &res, root, &mut cut);
    sim.step();
    let g = (0..sim.door_states.len()).find(|&d| sim.door_states[d].player_building.is_some()).expect("the gate's door");
    let door = sim.door_states[g].door.clone();
    println!("gate door {g} at {:?}: ends {:?} heights {:?} centre {:?} size {:?} slide {:?} out {:?}; owner {:?}, is gate {}", door.position.map(|v| v as i32), door.ends, door.heights, door.centre, door.size, door.slide, door.out_dir, sim.door_owner(g), sim.is_gate(g));
    // its painters (F032531): each shape's points' bounds
    for (k, pts) in door.painters.iter().enumerate() {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in pts {
            for a in 0..3 {
                lo[a] = lo[a].min(v[a]);
                hi[a] = hi[a].max(v[a]);
            }
        }
        println!("painter {k}: {} points, {:?}..{:?}", pts.len(), lo.map(|v| v as i32), hi.map(|v| v as i32));
    }
    // the doorway's faces (the box F032194 flips)
    let (lo, hi) = kenshi_game::doors::doorway_box(&door);
    let faces = sim.nav.faces_in_box(lo, hi);
    let mut kinds = std::collections::BTreeMap::new();
    for f in &faces {
        *kinds.entry((sim.nav.face(*f).kind, sim.nav.face_cut(*f), f.section > 0xffff)).or_insert(0) += 1;
    }
    println!("doorway box {:?}..{:?} m: {} faces by (data, cut, piece) {kinds:?}", lo.map(|v| v as i32), hi.map(|v| v as i32), faces.len());
    let [e0, e1] = door.ends;
    let along = [e1[0] - e0[0], e1[1] - e0[1]];
    let width = along[0].hypot(along[1]);
    let mut n = [-along[1] / width, along[0] / width];
    let dm = [(e0[0] + e1[0]) * 0.5, (e0[1] + e1[1]) * 0.5];
    if (mid[0] - dm[0]) * n[0] + (mid[1] - dm[1]) * n[1] < 0.0 {
        n = [-n[0], -n[1]];
    }
    let side_of = |p: [f32; 3]| ((p[0] - dm[0]) * n[0] + (p[2] - dm[1]) * n[1], ((p[0] - e0[0]) * along[0] + (p[2] - e0[1]) * along[1]) / (width * width));
    let inside = [mid[0], door.position[1], mid[1]];
    let outside_at = |sim: &mut Sim, t: f32, back: f32| {
        let (x, z) = (e0[0] + along[0] * t - n[0] * back, e0[1] + along[1] * t - n[1] * back);
        [x, sim.terrain.height_at(x, z).unwrap_or(door.position[1]), z]
    };
    let put = |sim: &mut Sim, id: usize, p: [f32; 3]| {
        let at = p.map(|v| v * METRES);
        let q = &mut sim.folk[id];
        q.mover.position = at;
        q.pathing = Default::default();
        q.ai.queue.clear();
        q.home = None;
        sim.arena.f[id].mover.position = at;
    };
    let mut who = players.clone();
    let mut raiders = vec![];
    if raid {
        for (i, &id) in players.iter().enumerate() {
            put(&mut sim, id, [mid[0] + 30.0 * i as f32, inside[1], mid[1] + 50.0]);
        }
        let bandits = data.of_type(kenshi_data::ItemType::Faction).find(|f| f.name == "Dust Bandits").map(|f| f.string_id.clone()).unwrap();
        for (x, y) in [(bandits.clone(), PLAYER_FACTION.to_string()), (PLAYER_FACTION.to_string(), bandits.clone())] {
            let r = sim.relations.entry(x.clone()).or_insert_with(|| kenshi_ai::faction::FactionRelations { faction: x.clone(), ..Default::default() });
            r.relations.insert(y, kenshi_ai::faction::Relation { forced_ally: false, relation: -100.0 });
        }
        raiders = spare.clone();
        for (i, &id) in raiders.clone().iter().enumerate() {
            sim.folk[id].faction = Some(bandits.clone());
            sim.folk[id].player = false;
            let o = outside_at(&mut sim, 0.2 + 0.6 * i as f32 / 6.0, 60.0 + 15.0 * (i % 3) as f32);
            put(&mut sim, id, o);
        }
        who = raiders.clone();
    } else {
        for (i, &id) in players.iter().enumerate() {
            let o = outside_at(&mut sim, 0.3 + 0.4 * i as f32 / players.len() as f32, 40.0 + 15.0 * (i % 3) as f32);
            put(&mut sim, id, o);
        }
    }
    let lock = std::env::var("PG_LOCK").is_ok();
    {
        let s = &mut sim.door_states[g];
        println!("gate made: lock level {}, wants lock {}, locked {}", s.level, s.wants_lock, s.locked);
        (s.phase, s.open, s.locked) = (kenshi_game::sim::DOOR_CLOSED, 0.0, lock);
    }
    sim.step();
    if !raid {
        sim.order_move(&players, inside);
    }
    println!("{} {who:?} to {:?}", if raid { "raiders" } else { "squad" }, inside.map(|v| v as i32));
    let trace = std::env::var("PG_TRACE").is_ok();
    let mut last: Vec<f32> = who.iter().map(|&id| side_of(sim.folk[id].mover.position_units()).0).collect();
    let mut crossings = 0;
    let mut phase = 0;
    while sim.t < seconds {
        if raid && sim.tick % 50 == 0 {
            for &id in &raiders {
                let p = &mut sim.folk[id];
                if p.gate_in_way.is_none() && !p.pathing.pending && p.pathing.follow.is_none() {
                    let manager = &mut sim.manager;
                    p.pathing.go_to(id, &p.mover, inside, false, manager);
                }
            }
        }
        if !raid && phase == 0 && sim.t > seconds / 3.0 {
            phase = 1;
            sim.door_states[g].locked = false;
            sim.door_states[g].start_open();
            println!("t {:.1}: gate opens", sim.t);
        }
        if !raid && phase == 1 && sim.t > seconds * 2.0 / 3.0 {
            phase = 2;
            sim.door_states[g].start_close();
            println!("t {:.1}: gate shuts (open {:.2})", sim.t, sim.door_states[g].open);
        }
        let was = sim.door_states[g].phase;
        sim.step();
        if sim.door_states[g].phase != was {
            let s = &sim.door_states[g];
            println!("t {:.1}: gate phase {} -> {}, locked {} (wants lock {}, level {})", sim.t, was, s.phase, s.locked, s.wants_lock, s.level);
        }
        let open = sim.door_states[g].open;
        for (k, &id) in who.iter().enumerate() {
            let p = &sim.folk[id];
            let (d, t) = side_of(p.mover.position_units());
            let within = (-0.1..=1.1).contains(&t);
            if within && (last[k] < 0.0) != (d < 0.0) && open < DOOR_NAV_OPEN && !sim.door_states[g].broken {
                crossings += 1;
                println!(
                    "t {:.2}: CROSS {id} {:.1} -> {:.1} at {:.2} along, open {:.2} locked {}; path {} straight {} push {:?} face {:?}",
                    sim.t,
                    last[k],
                    d,
                    t,
                    open,
                    sim.door_states[g].locked,
                    p.pathing.follow.is_some(),
                    p.straight.is_some(),
                    p.mover.avoid,
                    p.pathing.face.map(|f| (f, sim.nav.face(f).kind))
                );
            }
            if (last[k] < 0.0) != (d < 0.0) && !within && (-12.0..=12.0).contains(&t) {
                println!("t {:.2}: {id} passes the line's run {:.1} -> {d:.1} at {t:.2} along (beside the gate)", sim.t, last[k]);
            }
            if trace && d.abs() < 100.0 && within && sim.tick % 5 == 0 {
                println!("t {:.1}: {id} {d:.1} past at {t:.2}, open {open:.2}, task {:?}", sim.t, p.ai.current.as_ref().map(|c| c.task));
            }
            last[k] = d;
        }
        if sim.tick % 100 == 0 {
            let inn = who.iter().filter(|&&id| side_of(sim.folk[id].mover.position_units()).0 > 0.0).count();
            let s = &sim.door_states[g];
            println!("  facts: dests {:?} areas {:?} pair(1,0) {}", who.iter().map(|&id| sim.door_facts.dests.get(id)).collect::<Vec<_>>(), who.iter().map(|&id| sim.door_facts.areas.get(id)).collect::<Vec<_>>(), sim.gate_codes.state(1, 0));
            println!("  codes: door {:?}, squad {:?}, plans {:?}, paths {:?}", sim.door_codes.get(g), who.iter().map(|&id| sim.folk[id].area).collect::<Vec<_>>(), who.iter().map(|&id| (sim.folk[id].ai.current.as_ref().map(|c| c.task), sim.folk[id].ai.queue.iter().map(|q| q.task).collect::<Vec<_>>())).collect::<Vec<_>>(), who.iter().map(|&id| (sim.folk[id].pathing.follow.is_some(), sim.folk[id].pathing.pending)).collect::<Vec<_>>());
            println!("t {:.0}: gate open {:.2} locked {} health {:.1} broken {}, {inn} of {} past the line; gate in way {:?}", sim.t, open, s.locked, s.health, s.broken, who.len(), who.iter().map(|&id| sim.folk[id].gate_in_way).collect::<Vec<_>>());
        }
    }
    println!("crossings while shut: {crossings}");
}
