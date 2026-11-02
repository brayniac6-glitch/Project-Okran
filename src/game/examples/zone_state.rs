//! (testing) The zone state records of placements near a point:
//! `cargo run --release -p kenshi-game --example zone_state -- <install> X Y px pz radius`
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let (px, pz, r): (f32, f32, f32) = (a[3].parse().unwrap(), a[4].parse().unwrap(), a[5].parse().unwrap());
    let zone = kenshi_world::read_zone(Path::new(&a[0]), zx, zy).unwrap();
    for rec in &zone.records {
        for i in &rec.instances {
            if (i.position[0] - px).hypot(i.position[2] - pz) > r {
                continue;
            }
            println!("instance {} at {:?} states {:?}", i.target, i.position.map(|v| v as i32), i.states);
            for s in &i.states {
                if let Some(st) = zone.records.iter().find(|q| q.string_id == *s) {
                    println!("  ints {:?}", st.ints);
                    println!("  strings {:?}", st.strings);
                    println!("  bools {:?}", st.bools);
                }
            }
        }
    }
}
