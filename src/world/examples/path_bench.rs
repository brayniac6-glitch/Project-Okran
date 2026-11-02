//! (testing) How long path requests take, and a fingerprint of their answers to show a change
//! to the search leaves them the same (headless):
//! `cargo run --release -p kenshi-world --example path_bench -- <install> X Y [reach] [requests] [radius]`
//! loads the navmesh tiles within `reach` (default 2) of tile X.Y, then answers `requests`
//! (default 300) requests between points spread over them by a fixed sequence, first with the
//! clearance caches empty (cold), then all again (warm), then from starts moved 0.3 m (moved,
//! the caches kept). Prints the time of each pass, the
//! slowest request, and a hash of every answer (its kind, points and gates).
use kenshi_world::navmesh::{METRES, NavWorld, PathResult};
use kenshi_world::{WORLD_SIZE, ZONE_SIZE};
use std::path::Path;
use std::time::Instant;

struct Fnv(u64);
impl Fnv {
    fn eat(&mut self, b: &[u8]) {
        for &x in b {
            self.0 ^= x as u64;
            self.0 = self.0.wrapping_mul(0x100000001b3);
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let install = Path::new(&a[0]);
    let (tx, ty): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let reach: i32 = a.get(3).map_or(2, |s| s.parse().unwrap());
    let count: usize = a.get(4).map_or(300, |s| s.parse().unwrap());
    let radius: f32 = a.get(5).map_or(1.6, |s| s.parse().unwrap());
    let t = Instant::now();
    let world = NavWorld::load_around(install, tx, ty, reach).unwrap();
    println!("{} sections loaded in {:.1} s", world.sections.len(), t.elapsed().as_secs_f64());
    // the requests: points over the middle tiles (within reach - 1 of X.Y), dropped onto the mesh,
    // each to another within 200 m
    let size = ZONE_SIZE * METRES;
    let span = (2 * (reach - 1) + 1).max(1) as f32 * size;
    let x0 = (tx - (reach - 1).max(0)) as f32 * size - WORLD_SIZE * METRES / 2.0;
    let z0 = (ty - (reach - 1).max(0)) as f32 * size - WORLD_SIZE * METRES / 2.0;
    let mut seed = 0x2545f4914f6cdd1du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut requests = Vec::new();
    while requests.len() < count {
        let (fx, fz) = (next(), next());
        let (ang, len) = (next() * std::f32::consts::TAU, 20.0 + next() * 180.0);
        let s = [x0 + fx * span, 0.0, z0 + fz * span];
        let g = [s[0] + ang.cos() * len, 0.0, s[2] + ang.sin() * len];
        let (Some((_, s)), Some((_, g))) = (world.closest_point(s, 2000.0), world.closest_point(g, 2000.0)) else { continue };
        requests.push((s, g));
    }
    // the third pass: each start moved 0.3 m along x and dropped onto the mesh again (the caches
    // kept from the first two)
    let moved: Vec<([f32; 3], [f32; 3])> = requests
        .iter()
        .map(|&(s, g)| (world.closest_point([s[0] + 0.3, s[1], s[2]], 2000.0).map_or(s, |(_, q)| q), g))
        .collect();
    for (pass, list) in [("cold", &requests), ("warm", &requests), ("moved", &moved)] {
        let mut h = Fnv(0xcbf29ce484222325);
        let (mut worst, mut kinds) = (0.0f64, [0usize; 4]);
        let t = Instant::now();
        for &(s, g) in list {
            let one = Instant::now();
            let r = world.find_path(s, g, radius, 3.0);
            worst = worst.max(one.elapsed().as_secs_f64());
            match &r {
                PathResult::Found(f) => {
                    kinds[0] += 1;
                    h.eat(&[0]);
                    for p in &f.points {
                        for v in p {
                            h.eat(&v.to_bits().to_le_bytes());
                        }
                    }
                    h.eat(format!("{:?}", f.follow).as_bytes());
                }
                PathResult::NoStart => kinds[1] += 1,
                PathResult::NoGoal => kinds[2] += 1,
                _ => kinds[3] += 1,
            }
            h.eat(format!("{:?}", std::mem::discriminant(&r)).as_bytes());
        }
        println!(
            "{pass}: {} requests in {:.1} ms (worst {:.1} ms); found {} no start {} no goal {} unreachable {}; hash {:016x}",
            list.len(),
            t.elapsed().as_secs_f64() * 1e3,
            worst * 1e3,
            kinds[0],
            kinds[1],
            kinds[2],
            kinds[3],
            h.0
        );
    }
}
