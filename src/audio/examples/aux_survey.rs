//! (testing) The banks' reverb routing: the nodes naming an auxiliary bus (Reverb_Indoor
//! 603224157, Reverb_Outdoor 1578973140) in their bytes, and the effect-bypass actions (AkActionType
//! 0x1a / 0x1b) with the events holding them.
//! `cargo run -p kenshi-audio --example aux_survey -- <install> [names file]`
use kenshi_audio::bnk::{name_id, Bank};
use std::collections::HashMap;

fn u32le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::Path::new(&a[0]).join("data/audio");
    let mut names: HashMap<u32, String> = HashMap::new();
    if let Some(f) = a.get(1) {
        for n in std::fs::read_to_string(f).unwrap().lines() {
            let n = n.trim();
            if !n.is_empty() {
                names.entry(name_id(n)).or_insert(n.to_string());
            }
        }
    }
    let aux = [603224157u32, 1578973140];
    {
        let mut lib = kenshi_audio::tree::Library::default();
        lib.add(&Bank::parse(std::fs::read(dir.join("Init.bnk")).unwrap()).unwrap());
        let mut ids: Vec<_> = lib.buses.keys().copied().collect();
        ids.sort();
        for id in ids {
            let b = &lib.buses[&id];
            println!("bus {id} parent {} volume {} rtpcs {:?}", b.parent, b.volume, b.rtpcs.iter().map(|r| (r.param, r.prop)).collect::<Vec<_>>());
        }
    }
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "bnk") && !p.ends_with("SFX_Bank.bnk")).collect();
    files.sort();
    for p in &files {
        let bank = Bank::parse(std::fs::read(p).unwrap()).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let mut action_event: HashMap<u32, u32> = HashMap::new();
        for o in bank.objects.iter().filter(|o| o.kind == 4) {
            let b = bank.body(o);
            let n = u32le(b, 0).unwrap_or(0) as usize;
            for k in 0..n.min(256) {
                if let Some(x) = u32le(b, 4 + 4 * k) {
                    action_event.insert(x, o.id);
                }
            }
        }
        // the property ids each node kind uses (the header as kenshi_audio::tree reads it)
        let mut ids: std::collections::BTreeMap<u8, u32> = std::collections::BTreeMap::new();
        for o in bank.objects.iter().filter(|o| matches!(o.kind, 5 | 6 | 7 | 9)) {
            let b = bank.body(o);
            let nfx = b[1] as usize;
            let p = 2 + if nfx > 0 { 1 + 7 * nfx } else { 0 } + 1 + 4 + 4 + 1;
            let n = b[p] as usize;
            for &id in &b[p + 1..p + 1 + n] {
                *ids.entry(id).or_default() += 1;
                if (0x12..=0x17).contains(&id) {
                    println!("{name} node {} kind {} has aux-send prop {id:#x}", o.id, o.kind);
                }
            }
        }
        println!("{name} container prop ids {ids:?}");
        // the attenuations' curve uses (dry, game wet, user wet, low-pass, spread, focus, high-pass)
        for o in bank.objects.iter().filter(|o| o.kind == 14) {
            let b = bank.body(o);
            let p = if b[0] != 0 { 21 } else { 1 };
            println!("{name} attenuation {} uses {:?}", o.id, b[p..p + 7].iter().map(|&x| x as i8).collect::<Vec<_>>());
        }
        for o in &bank.objects {
            let b = bank.body(o);
            if matches!(o.kind, 2 | 5 | 6 | 7 | 9 | 10 | 11 | 12 | 13) {
                for i in 0..b.len().saturating_sub(3) {
                    if let Some(v) = u32le(b, i)
                        && aux.contains(&v)
                    {
                        println!("{name} node kind {} id {} ({}) names aux {v} at {i}: {}", o.kind, o.id, names.get(&o.id).map_or("", |s| s), hex(&b[..b.len().min(160)]));
                    }
                }
            }
            if o.kind == 3 {
                let t = u16::from_le_bytes([b[0], b[1]]);
                if matches!(t >> 8, 0x1a | 0x1b) {
                    let ev = action_event.get(&o.id).copied().unwrap_or(0);
                    println!("{name} action {} type {t:#06x} target {} event {ev} ({}): {}", o.id, u32le(b, 2).unwrap_or(0), names.get(&ev).map_or("?", |s| s), hex(b));
                }
            }
        }
    }
    // each bank's sounds by the user sends they play with (Library::aux_sends)
    let mut lib = kenshi_audio::tree::Library::default();
    let mut order = files.clone();
    order.sort_by_key(|p| !p.ends_with("Init.bnk"));
    let banks: Vec<(String, Bank)> = order.iter().map(|p| (p.file_name().unwrap().to_string_lossy().to_string(), Bank::parse(std::fs::read(p).unwrap()).unwrap())).collect();
    for (_, b) in &banks {
        lib.add(b);
    }
    for (name, b) in &banks {
        let mut by: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
        for o in b.objects.iter().filter(|o| o.kind == 2) {
            let s = lib.aux_sends(o.id);
            *by.entry(format!("{s:?}")).or_default() += 1;
        }
        if !by.is_empty() {
            println!("{name} sounds by sends: {by:?}");
        }
    }
    for id in [7932003u32, 990639368, 346005340, 12666088, 417600430, 940097496, 506236901] {
        println!("node {id}: own {:?} send props {:?} -> {:?}", lib.nodes.get(&id).map(|n| n.props.aux), lib.nodes.get(&id).map(|n| n.props.aux_send), lib.aux_sends(id));
    }
}
