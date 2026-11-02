//! A resident going home through a shut door (headless): the first resident whose home has a
//! door (not a gate) is put down outside it with the door shut (not locked) and the doorway
//! shut on the navmesh (F032197), then left to its AI at nightfall; each second the door's
//! state, the resident's task and whether it is in its home, and the door tasks it took up.
//! Before and after, a path from where it was put down to its home's inside point is asked of
//! the navmesh (refused while the doorway is shut, F032309). LOCKED=1 locks the door too (a lock of level 1 at least).
//! PLAYER=1 puts the player's character there instead and orders it to the home's inside point
//! (a move order: its destination building, F044462):
//! `TOWN_START_HOUR=20 cargo run --release -p kenshi-game --example door_home -- <install> X Y [seconds] [nth]`
use kenshi_game::sim::{DOOR_CLOSED, Sim};
use kenshi_world::navmesh::METRES;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(120.0, |s| s.parse().unwrap());
    let nth: usize = a.get(4).map_or(0, |s| s.parse().unwrap());
    let mut sim = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    sim.step();
    // residents with a home that has a door, nth of them
    let pick = sim
        .folk
        .iter()
        .filter(|p| !p.player && !p.dead && !p.down)
        .filter_map(|p| {
            let h = p.home?;
            let d = (0..sim.door_states.len()).find(|&d| sim.door_states[d].door.placement == h && !sim.door_states[d].gone && !sim.is_gate(d))?;
            Some((p.id, h, d))
        })
        .nth(nth);
    let Some((resident, home, d)) = pick else {
        println!("no resident with a home door");
        return;
    };
    let player = std::env::var("PLAYER").is_ok_and(|v| v == "1");
    let id = if player { sim.folk.iter().find(|p| p.player).map_or(resident, |p| p.id) } else { resident };
    let door = sim.door_states[d].door.clone();
    let inside = sim.inside_point[home].unwrap_or(sim.door_states[d].inside);
    {
        let s = &mut sim.door_states[d];
        let locked = std::env::var("LOCKED").is_ok_and(|v| v == "1");
        (s.phase, s.open, s.locked) = (DOOR_CLOSED, 0.0, locked);
        // a lock counts from level 1 (F038646)
        if locked {
            s.level = s.level.max(1);
        }
    }
    // `away` units out from the door's outside point (+0x3bc), away from its inside (+0x3c8)
    let away: f32 = std::env::var("AWAY").ok().and_then(|v| v.parse().ok()).unwrap_or(80.0);
    let (from, (dx, dz)) = match sim.door_points.get(d).copied().flatten() {
        Some((i, o)) => (o, (o[0] - i[0], o[2] - i[2])),
        None => (door.position, (door.position[0] - inside[0], door.position[2] - inside[2])),
    };
    let l = dx.hypot(dz).max(1.0);
    let out = [from[0] + dx / l * away, from[1], from[2] + dz / l * away];
    let ground = sim.nav.vertical_face(out.map(|v| v * METRES), 500.0).map_or(out[1], |(_, y)| y / METRES);
    let out = [out[0], ground, out[2]];
    {
        let p = &mut sim.folk[id];
        p.mover.position = out.map(|v| v * METRES);
        p.ai.queue.clear();
        p.ai.current = None;
        p.pathing = Default::default();
        p.inside = None;
        p.rethink = true;
    }
    // the code where it now stands, as the gate codes' pass gives everyone (F030361)
    let code = sim.nav.code_at(out.map(|v| v * METRES));
    sim.folk[id].area = code;
    sim.arena.f[id].mover.position = out.map(|v| v * METRES);
    sim.step();
    if player {
        sim.order_move_squad(&[id], inside);
        println!("player {id} ordered to {:?}: destination building {:?} (home {home})", inside.map(|v| v as i32), sim.folk[id].dest_building);
    }
    let shut = sim.doorway_open.get(d).copied().flatten();
    println!(
        "resident {id} ({}) home {} door {d} at {:?}, put down at {:?}; doorway on the navmesh: {:?}",
        sim.display_name(id),
        door.building,
        door.position.map(|v| v as i32),
        out.map(|v| v as i32),
        shut.map(|o| if o { "open" } else { "shut" })
    );
    println!("door points (inside, outside): {:?}", sim.door_points.get(d).copied().flatten().map(|(i, o)| (i.map(|v| v as i32), o.map(|v| v as i32))));
    let probe = |sim: &Sim, what: &str| {
        let r = sim.nav.find_path(out.map(|v| v * METRES), inside.map(|v| v * METRES), 0.4, 3.0);
        let s = &sim.door_states[d];
        let r = match r {
            kenshi_world::navmesh::PathResult::Found(f) => format!("found ({} points)", f.points.len()),
            other => format!("refused: {other:?}"),
        };
        println!("{what}: door phase {} open {:.2} locked {}, doorway {:?}; path from {:?} to the inside {:?}: {r}", s.phase, s.open, s.locked, sim.doorway_open.get(d).copied().flatten().map(|o| if o { "open" } else { "shut" }), out.map(|v| v as i32), inside.map(|v| v as i32));
    };
    probe(&sim, "start");
    // the path to the door's outside point, which Moving to door makes for (F038629)
    if let Some((_, o)) = sim.door_points.get(d).copied().flatten() {
        let r = sim.nav.find_path(out.map(|v| v * METRES), o.map(|v| v * METRES), 0.4, 3.0);
        let r = match r {
            kenshi_world::navmesh::PathResult::Found(f) => format!("found, ending at {:?}", f.points.last().map(|p| p.map(|v| (v / METRES) as i32))),
            other => format!("refused: {other:?}"),
        };
        println!("path to the outside point {:?}: {r}", o.map(|v| v as i32));
    }
    let mut next = 0.0;
    let mut tasks: Vec<u16> = vec![];
    let mut opened_at = None;
    let mut was_locked = sim.door_states[d].locked;
    let mut home_at = None;
    while sim.t < seconds {
        sim.step();
        let p = &sim.folk[id];
        if std::env::var("TRACE").is_ok() && sim.t < 1.3 { println!("trace t {:.2} started {} pending {} follow {} current {:?} queue {:?} at {:?}", sim.t, p.started, p.pathing.pending, p.pathing.follow.is_some(), p.ai.current.as_ref().map(|c| (c.task, c.target)), p.ai.queue.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>(), p.mover.position_units().map(|v| v as i32)); }
        for t in [p.ai.queue.first().map_or(0, |s| s.task), p.ai.current.as_ref().map_or(0, |c| c.task)] {
            if t != 0 && !tasks.contains(&t) {
                tasks.push(t);
            }
        }
        let s = &sim.door_states[d];
        if s.locked != was_locked {
            was_locked = s.locked;
            let at = p.mover.position_units();
            println!("t {:5.1} the door is {}; resident at {:?}, {:.0} from the door, task {:?}", sim.t, if s.locked { "locked" } else { "unlocked" }, at.map(|v| v as i32), (at[0] - door.position[0]).hypot(at[2] - door.position[2]), p.ai.current.as_ref().map(|c| c.task));
        }
        if opened_at.is_none() && s.phase != DOOR_CLOSED {
            opened_at = Some(sim.t);
            let at = p.mover.position_units();
            println!("t {:5.1} the door starts to open; resident at {:?}, {:.0} from the door ({:.0} from its outside point)", sim.t, at.map(|v| v as i32), (at[0] - door.position[0]).hypot(at[2] - door.position[2]), sim.door_points.get(d).copied().flatten().map_or(f32::NAN, |(_, o)| (at[0] - o[0]).hypot(at[2] - o[2])));
        }
        if home_at.is_none() && p.inside == Some(home) {
            home_at = Some(sim.t);
        }
        if sim.t >= next {
            next += 5.0;
            let at = p.mover.position_units();
            println!(
                "t {:5.1} door phase {} open {:.2} | resident at {:?} {:.0} from the door, task {:?} queue {:?}, inside {:?}",
                sim.t,
                s.phase,
                s.open,
                at.map(|v| v as i32),
                (at[0] - door.position[0]).hypot(at[2] - door.position[2]),
                p.ai.current.as_ref().map(|c| c.task),
                p.ai.queue.iter().map(|s| s.task).collect::<Vec<_>>(),
                p.inside
            );
        }
    }
    println!("tasks taken up (first time each): {tasks:?}");
    println!("door opened at {opened_at:?}, resident home at {home_at:?}");
    probe(&sim, "end");
}
