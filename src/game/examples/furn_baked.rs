//! Whether the shipped navmesh tiles already leave out the towns' furniture (before the
//! rewrite's own cut, kenshi_game::furniture_cut): for each piece of "path mode" 1 / 2 in the
//! zone, whether a navmesh face lies straight under its middle (within 1 m) and how many of four
//! points 3 m off it have one; the pieces with a face under them (and the first three) printed.
//! `cargo run --release -p kenshi-game --example furn_baked -- <install> X Y`
use kenshi_game::sim::Sim;
use kenshi_world::navmesh::METRES;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let sim = Sim::load(Path::new(&a[0]), zx, zy, 0, &[]);
    let (mut n, mut under, mut around, mut pristine) = (0, 0, 0, 0);
    for f in &sim.furn {
        let Some(b) = sim.data.get(&f.record) else { continue };
        let mode = b.ints.get("path mode").copied().unwrap_or(0);
        if !(mode == 1 || mode == 2) {
            continue;
        }
        n += 1;
        let p = f.position.map(|v| v * METRES);
        let hit = sim.nav.vertical_face([p[0], p[1] + 0.5, p[2]], 1.0).is_some();
        if hit {
            under += 1;
        }
        // control: 3 m off each way
        let near = [(3.0, 0.0), (-3.0, 0.0), (0.0, 3.0), (0.0, -3.0)].iter().filter(|(dx, dz)| sim.nav.vertical_face([p[0] + dx, p[1] + 0.5, p[2] + dz], 1.0).is_some()).count();
        around += near;
        // in the pristine tiles (before any cutter)
        let raw = sim.nav.cutters_at(p[0], p[2]).is_empty();
        if raw {
            pristine += 1;
        }
        if hit || n <= 3 {
            println!("{:30} mode {mode} at {:?}: face under it {hit} no cutter {raw} around {near}/4", f.name, f.position.map(|v| v as i32));
        }
    }
    println!("{n} pieces of path mode 1/2; {under} with a navmesh face straight under them, {pristine} with no cutter there; faces 3 m round them: {around} of {}", n * 4);
}
