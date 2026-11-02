//! The planner's door chains at work in a zone (crate::door_chains): how many times people take
//! up each door task, and the doors' states before and after:
//! `cargo run --release -p kenshi-game --example door_chains -- <install> X Y [seconds]`
use kenshi_game::sim::Sim;
use std::collections::BTreeMap;

/// The door chains' tasks and goals.
const TASKS: [(u16, &str); 12] = [
    (82, "Moving to door"),
    (83, "Moving to current door"),
    (72, "Opening door"),
    (74, "Opening door here"),
    (78, "Unlocking door"),
    (80, "Unlocking door here"),
    (84, "Open current door"),
    (85, "Open destination door"),
    (122, "Open gate"),
    (270, "Assaulting town"),
    (81, "Bashing door"),
    (123, "Bashing gate"),
];

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let seconds: f32 = a.get(3).map_or(300.0, |s| s.parse().unwrap());
    let mut sim = Sim::load(std::path::Path::new(&a[0]), zx, zy, 0, &["player:1".to_string()]);
    sim.no_spawns();
    let states = |sim: &Sim| {
        let mut c = [0usize; 4];
        for d in sim.door_states.iter().filter(|d| !d.gone) {
            c[d.phase as usize] += 1;
        }
        format!("closed {} open {} opening {} closing {}", c[0], c[1], c[2], c[3])
    };
    println!("{} doors at the start: {}", sim.door_states.len(), states(&sim));
    // each (person, task) taken up: the step at the head of the queue, or the goal held
    let mut last: Vec<(u16, u16)> = vec![(0, 0); sim.folk.len()];
    let mut taken: BTreeMap<u16, usize> = BTreeMap::new();
    let mut opened: BTreeMap<usize, usize> = BTreeMap::new();
    let mut was_open: Vec<bool> = sim.door_states.iter().map(|d| d.phase != 0).collect();
    while sim.t < seconds {
        sim.step();
        if last.len() < sim.folk.len() {
            last.resize(sim.folk.len(), (0, 0));
        }
        for (i, p) in sim.folk.iter().enumerate() {
            let now = (p.ai.queue.first().map_or(0, |s| s.task), p.ai.current.as_ref().map_or(0, |c| c.task));
            if now != last[i] {
                for (k, t) in [now.0, now.1].into_iter().enumerate() {
                    let before = if k == 0 { last[i].0 } else { last[i].1 };
                    if t != before && TASKS.iter().any(|x| x.0 == t) {
                        *taken.entry(t).or_default() += 1;
                    }
                }
                last[i] = now;
            }
        }
        was_open.resize(sim.door_states.len(), false);
        for (d, s) in sim.door_states.iter().enumerate() {
            let open = s.phase != 0;
            if open && !was_open[d] {
                *opened.entry(d).or_default() += 1;
            }
            was_open[d] = open;
        }
    }
    println!("after {seconds} s: {}", states(&sim));
    for (t, name) in TASKS {
        println!("  {name} ({t}): taken up {}", taken.get(&t).copied().unwrap_or(0));
    }
    println!("  doors opened {} times, {} doors", opened.values().sum::<usize>(), opened.len());
}
