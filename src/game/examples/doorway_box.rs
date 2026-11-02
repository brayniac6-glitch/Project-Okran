//! Each door's doorway box (F032194: the door's centre +0x3b0, half its bounds' size either way,
//! 5 units more below) and the navmesh faces it meets (F032197's query): their data, section
//! (ground or building) and size, and how many of them a flip would turn:
//! `cargo run --release -p kenshi-game --example doorway_box -- <install> X Y [building name]`
use kenshi_game::sim::Sim;
use kenshi_world::navmesh::METRES;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let only = a.get(3).cloned();
    let mut sim = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    for _ in 0..2 {
        sim.step();
    }
    let (mut doors, mut flips, mut ground) = (0, 0, 0);
    for d in 0..sim.door_states.len() {
        let door = &sim.door_states[d].door;
        if only.as_ref().is_some_and(|o| !door.building.contains(o.as_str())) {
            continue;
        }
        let (lo, hi) = kenshi_game::doors::doorway_box(door);
        let faces = sim.nav.faces_in_box(lo, hi);
        doors += 1;
        let mut line = String::new();
        for f in &faces {
            let kind = sim.nav.face(*f).kind;
            if kind == 4 || kind == 5 {
                flips += 1;
                if f.section <= 0xffff {
                    ground += 1;
                }
            }
            let c: Vec<[f32; 3]> = sim.nav.sections[&f.section].corners(f.face).collect();
            let (mut flo, mut fhi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for v in &c {
                for k in 0..3 {
                    flo[k] = flo[k].min(v[k]);
                    fhi[k] = fhi[k].max(v[k]);
                }
            }
            line += &format!(
                " [{}{} d{} {:.1}x{:.1}m]",
                if f.section <= 0xffff { "g" } else { "b" },
                f.face,
                kind,
                fhi[0] - flo[0],
                fhi[2] - flo[2]
            );
        }
        println!(
            "door {d} {} centre {:?} size {:?} box {:?}-{:?}:{line}",
            door.building,
            door.centre.map(|v| v as i32),
            door.size.map(|v| v as i32),
            lo.map(|v| (v / METRES) as i32),
            hi.map(|v| (v / METRES) as i32)
        );
    }
    if let Ok(v) = std::env::var("AT") {
        let q: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
        for i in &sim.inner {
            if (i.lo[0]..i.hi[0]).contains(&q[0]) && (i.lo[2]..i.hi[2]).contains(&q[2]) {
                println!("interior {} {} lo {:?} hi {:?} meets {} ({} volumes)", i.placement, sim.placed[i.placement].building, i.lo.map(|v| v as i32), i.hi.map(|v| v as i32), i.meets([q[0], q[1], q[2]], kenshi_world::interior::TEST_HEIGHT), i.trigger.len());
            }
        }
    }
    println!("{doors} doors, {flips} doorway faces (data 4 or 5) met, {ground} of them on the ground");
}
