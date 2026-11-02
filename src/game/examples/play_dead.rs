//! Playing dead (headless): the body state 1 (F039255): one of the player's coming round while
//! sneaking stays down until aggressed (+0x2b0), ordered to move or to stop sneaking (F039205)
//! or to stand (F039262); one not sneaking gets up:
//! `cargo run --release -p kenshi-game --example play_dead -- <install> 24 27`
use kenshi_game::sim::Sim;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &["player:2".to_string()]);
    // (testing) no roaming squads or new nests: a random squad can't wander into the test
    sim.no_spawns();
    let mine: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    if mine.len() < 2 {
        println!("need two player characters, have {}", mine.len());
        return;
    }
    let (me, mate) = (mine[0], mine[1]);
    let run = |sim: &mut Sim, secs: f32| {
        let end = sim.t + secs;
        while sim.t < end {
            sim.step();
            sim.arena.sh.hits.clear();
            sim.messages.clear();
            sim.said.clear();
        }
    };
    let state = |sim: &Sim, what: &str| {
        let p = &sim.folk[me];
        println!("t {:.0} {what}: down {} playing dead {} sneaking {} aggressed {}", sim.t, p.down, p.playing_dead, p.sneaking, p.aggressed);
    };
    let ko = |sim: &mut Sim| {
        sim.knock_out(me);
        sim.arena.f[me].medical.knockout_time = 3.0;
    };
    run(&mut sim, 1.0);
    // 1: not sneaking: comes round and gets up
    ko(&mut sim);
    run(&mut sim, 10.0);
    state(&sim, "1 not sneaking, 10 s after the knockout");
    // 2: sneaking: comes round and stays down, with no enemy near, 30 s on
    sim.set_sneak(&[me], true);
    run(&mut sim, 3.0);
    ko(&mut sim);
    run(&mut sim, 10.0);
    state(&sim, "2 sneaking, 10 s after the knockout");
    run(&mut sim, 30.0);
    state(&sim, "2 sneaking, 40 s after");
    // 3: a move order gets it up
    let at = sim.folk[me].mover.position_units();
    sim.order_move(&[me], [at[0] + 100.0, at[1], at[2]]);
    run(&mut sim, 2.0);
    state(&sim, "3 ordered to move");
    run(&mut sim, 8.0);
    let now = sim.folk[me].mover.position_units();
    println!("3 moved {:.0} units toward the spot 100 off", (now[0] - at[0]).hypot(now[2] - at[2]));
    // 4: stopping sneaking (order 4) gets it up (the move order walked out first)
    run(&mut sim, 20.0);
    let now = sim.folk[me].mover.position_units();
    println!("3 after 30 s: {:.0} units from the start, {:.0} from the spot, orders {:?}, running {:?}", (now[0] - at[0]).hypot(now[2] - at[2]), (now[0] - at[0] - 100.0).hypot(now[2] - at[2]), sim.folk[me].ai.orders.iter().map(|o| o.task).collect::<Vec<_>>(), sim.folk[me].ai.running);
    sim.set_sneak(&[me], true);
    ko(&mut sim);
    run(&mut sim, 10.0);
    state(&sim, "4 sneaking, 10 s after the knockout");
    sim.set_sneak(&[me], false);
    run(&mut sim, 2.0);
    state(&sim, "4 sneaking turned off");
    // 5: "Stand Up" gets it up
    run(&mut sim, 5.0);
    sim.set_sneak(&[me], true);
    ko(&mut sim);
    run(&mut sim, 10.0);
    state(&sim, "5 sneaking, 10 s after the knockout");
    sim.order_stand_up(me);
    run(&mut sim, 2.0);
    state(&sim, "5 told to stand up");
    // 6: an aggressor within 40 units (the squad mate set on it) gets it up
    run(&mut sim, 5.0);
    sim.set_sneak(&[me], true);
    ko(&mut sim);
    run(&mut sim, 10.0);
    state(&sim, "6 sneaking, 10 s after the knockout");
    let mut spot = sim.folk[me].mover.position;
    spot[0] += 2.0;
    sim.folk[mate].mover.position = spot;
    sim.arena.f[mate].mover.position = spot;
    // (testing) the mate's fight held on it, as an aggressor's (F033851 reads the AI's +0x78
    // list: one fighting it within 40 units); a downed one is not fought otherwise
    let end = sim.t + 5.0;
    while sim.t < end && sim.folk[me].playing_dead {
        sim.arena.f[mate].active = true;
        sim.arena.f[mate].focus = Some(me);
        sim.step();
        sim.arena.sh.hits.clear();
        sim.messages.clear();
        sim.said.clear();
    }
    state(&sim, "6 the mate's fight on it");
}
