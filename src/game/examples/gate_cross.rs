//! Whether anyone passes a gate's line while its doorway is shut (open under 0.6, F029335):
//! `cargo run --release -p kenshi-game --example gate_cross -- <install> X Y [seconds]`
//!
//! The town's gates shut and locked; the player's squad and some of the town's people put just
//! outside the first gate, all ordered to a point inside (the player's stop at the locked gate,
//! the town's open it); then the gate opened and shut again while they come through. Every
//! tick each one's side of the gate's line is checked: a crossing within the line's ends while
//! the doorway is shut is printed ("CROSS"), with how it moved (its path, a straight move, the
//! crowd's push).
//! GATE_K=<n>: the n-th gate (default 0). GATE_TOWN=<n>: that many of the town's (default 6). GATE_TRACE=<id>: that one's every tick near the line.
use kenshi_game::sim::{DOOR_CLOSED, DOOR_NAV_OPEN, Sim};
use kenshi_world::navmesh::METRES;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(120.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &["player:8".to_string()]);
    sim.no_spawns();
    sim.step();
    let gates: Vec<usize> = (0..sim.door_states.len()).filter(|&d| sim.is_gate(d) && !sim.door_states[d].gone).collect();
    for &d in &gates {
        let s = &mut sim.door_states[d];
        (s.phase, s.open, s.locked, s.level) = (DOOR_CLOSED, 0.0, true, 1);
    }
    sim.step();
    let k: usize = std::env::var("GATE_K").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let Some(&g) = gates.get(k) else {
        println!("{} gates", gates.len());
        return;
    };
    let door = sim.door_states[g].door.clone();
    println!("{} gates; gate {g} at {:?}, ends {:?}, heights {:?}, owner {:?}", gates.len(), door.position.map(|v| v as i32), door.ends, door.heights, sim.door_owner(g));
    let [e0, e1] = door.ends;
    let along = [e1[0] - e0[0], e1[1] - e0[1]];
    let width = along[0].hypot(along[1]);
    let n = [-along[1] / width, along[0] / width];
    // the town's middle tells the inside
    let town = kenshi_world::town::current_town(&sim.towns, door.position, None).map(|t| sim.towns[t].position).unwrap_or(door.position);
    let mid = [(e0[0] + e1[0]) * 0.5, (e0[1] + e1[1]) * 0.5];
    let into = if (town[0] - mid[0]) * n[0] + (town[2] - mid[1]) * n[1] > 0.0 { 1.0 } else { -1.0 };
    let n = [n[0] * into, n[1] * into];
    // signed distance (units) past the line toward the inside, and the place along it (0..1)
    let side = |p: [f32; 3]| ((p[0] - mid[0]) * n[0] + (p[2] - mid[1]) * n[1], ((p[0] - e0[0]) * along[0] + (p[2] - e0[1]) * along[1]) / (width * width));
    let player: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    let owner = sim.door_owner(g);
    let townsfolk: Vec<usize> = sim.folk.iter().filter(|p| !p.player && !p.dead && p.faction == owner).map(|p| p.id).take(std::env::var("GATE_TOWN").ok().and_then(|v| v.parse().ok()).unwrap_or(6)).collect();
    let mut who = player.clone();
    who.extend(&townsfolk);
    // all put 30 - 60 units outside, spread along the gate
    for (i, &id) in who.iter().enumerate() {
        let t = 0.2 + 0.6 * (i as f32 / who.len().max(1) as f32);
        let back = -30.0 - 10.0 * (i % 3) as f32;
        let p = [e0[0] + along[0] * t + n[0] * back, door.position[1], e0[1] + along[1] * t + n[1] * back];
        let y = sim.terrain.height_at(p[0], p[1]).unwrap_or(door.position[1]);
        let at = [p[0] * METRES, y * METRES, p[1] * METRES];
        let q = &mut sim.folk[id];
        q.mover.position = at;
        q.pathing = Default::default();
        q.ai.queue.clear();
        q.home = None;
        sim.arena.f[id].mover.position = at;
    }
    sim.step();
    let goal = [mid[0] + n[0] * 400.0, door.position[1], mid[1] + n[1] * 400.0];
    println!("squad {player:?}, townsfolk {townsfolk:?}; goal {:?}", goal.map(|v| v as i32));
    sim.order_move(&player, goal);
    let trace: Option<usize> = std::env::var("GATE_TRACE").ok().and_then(|v| v.parse().ok());
    let mut last: Vec<(f32, f32)> = who.iter().map(|&id| side(sim.folk[id].mover.position_units())).collect();
    let mut crossings = 0;
    let mut phase = 0;
    while sim.t < seconds {
        // the town's walk in on their own orders each 5 s (as the player's would)
        if sim.tick % 50 == 0 {
            for &id in &townsfolk {
                let p = &mut sim.folk[id];
                if !p.pathing.pending && p.pathing.follow.is_none() {
                    let manager = &mut sim.manager;
                    p.pathing.go_to(id, &p.mover, goal, false, manager);
                }
            }
        }
        // at a third of the time the gate opens (unlocked), at two thirds it shuts
        if phase == 0 && sim.t > seconds / 3.0 {
            phase = 1;
            sim.door_states[g].locked = false;
            sim.door_states[g].start_open();
            println!("t {:.1}: gate opens", sim.t);
        }
        if phase == 1 && sim.t > seconds * 2.0 / 3.0 {
            phase = 2;
            sim.door_states[g].start_close();
            println!("t {:.1}: gate shuts (open {:.2})", sim.t, sim.door_states[g].open);
        }
        sim.step();
        let open = sim.door_states[g].open;
        for (k, &id) in who.iter().enumerate() {
            let p = &sim.folk[id];
            let (d, t) = side(p.mover.position_units());
            let (d0, _) = last[k];
            let within = (-0.1..=1.1).contains(&t);
            if within && (d0 < 0.0) != (d < 0.0) && open < DOOR_NAV_OPEN {
                crossings += 1;
                println!(
                    "t {:.2}: CROSS {id} ({}) {:.1} -> {:.1} at {:.2} along, open {:.2}; path {} straight {} push {:?} face {:?}",
                    sim.t,
                    if p.player { "player" } else { "town" },
                    d0,
                    d,
                    t,
                    open,
                    p.pathing.follow.is_some(),
                    p.straight.is_some(),
                    p.mover.avoid,
                    p.pathing.face.map(|f| sim.nav.face(f).kind)
                );
            }
            if trace == Some(id) && d.abs() < 40.0 {
                println!("t {:.2}: {id} at {:.1} past, {:.2} along, open {open:.2}, v {:?}", sim.t, d, t, p.mover.velocity);
            }
            last[k] = (d, t);
        }
        if sim.tick % 100 == 0 {
            let inside = who.iter().filter(|&&id| side(sim.folk[id].mover.position_units()).0 > 0.0).count();
            println!("t {:.0}: gate open {:.2} locked {}, {inside} of {} inside", sim.t, open, sim.door_states[g].locked, who.len());
        }
    }
    println!("crossings while shut: {crossings}");
}
