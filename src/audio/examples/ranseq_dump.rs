//! The random / sequence containers under an event, with their bank settings:
//! `cargo run -p kenshi-audio --example ranseq_dump -- <install> <event> [<event> ...]`
use kenshi_audio::bnk::{name_id, Bank};
use kenshi_audio::tree::{Action, Kind, Library};

fn walk(lib: &Library, id: u32, depth: usize) {
    let Some(n) = lib.nodes.get(&id) else { return };
    let pad = "  ".repeat(depth);
    match &n.kind {
        Kind::Sound { source, silent } => println!("{pad}sound {id} src {source}{} loops {:?} delay {}", if *silent { " silent" } else { "" }, n.props.loops, n.props.delay),
        Kind::RanSeq { random, continuous, loops, avoid_repeat, playlist, transition, shuffle, flags } => {
            println!(
                "{pad}ranseq {id} {} {} {} loops {loops} avoid {avoid_repeat} flags {flags:#04x} transition {transition:?} delay {} playlist {:?}",
                if *random { "random" } else { "sequence" },
                if *shuffle { "shuffle" } else { "standard" },
                if *continuous { "continuous" } else { "step" },
                n.props.delay,
                playlist
            );
            for &(c, _) in playlist {
                walk(lib, c, depth + 1);
            }
        }
        Kind::Switch { group, map, .. } => {
            println!("{pad}switch {id} group {group}");
            for (v, items) in map {
                println!("{pad} = {v}");
                for &c in items {
                    walk(lib, c, depth + 2);
                }
            }
        }
        Kind::Layer => {
            println!("{pad}layer {id}");
            for &c in &n.children {
                walk(lib, c, depth + 1);
            }
        }
        Kind::Mixer => println!("{pad}mixer {id}"),
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::Path::new(&a[0]).join("data/audio");
    let mut lib = Library::default();
    for f in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = f.path();
        if p.extension().is_some_and(|e| e == "bnk") && !p.ends_with("SFX_Bank.bnk") {
            lib.add(&Bank::parse(std::fs::read(&p).unwrap()).unwrap());
        }
    }
    for ev in &a[1..] {
        if let Ok(id) = ev.parse::<u32>() {
            let mut n = id;
            print!("{id}: chain");
            for _ in 0..10 {
                let Some(x) = lib.nodes.get(&n) else { break };
                print!(" {n}");
                n = x.parent;
            }
            println!();
            walk(&lib, id, 1);
            continue;
        }
        let acts = lib.events.get(&name_id(ev)).cloned().unwrap_or_default();
        println!("{ev}:");
        for act in acts {
            match act {
                Action::Play(t) => {
                    println!(" play {t}");
                    walk(&lib, t, 2);
                }
                other => println!(" {other:?}"),
            }
        }
    }
}
