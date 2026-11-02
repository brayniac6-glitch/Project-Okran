//! (testing) The banks' mixing data: node property ids in use (low-pass 3, high-pass 4 ...),
//! buses (HIRC 8 / 20) and their bytes, effects (18 / 19), attenuation curves by use, RTPCs by
//! property. `cargo run -p kenshi-audio --example mix_survey -- <install> [hex]`
use kenshi_audio::bnk::Bank;
use kenshi_audio::tree::Library;
use std::collections::BTreeMap;

fn u32le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let hex = a.get(1).is_some_and(|x| x == "hex");
    let dir = std::path::Path::new(&a[0]).join("data/audio");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "bnk") && !p.ends_with("SFX_Bank.bnk")).collect();
    files.sort();
    let mut lib = Library::default();
    let mut banks = Vec::new();
    // Init first (its game parameters)
    files.sort_by_key(|p| !p.ends_with("Init.bnk"));
    for p in &files {
        let b = Bank::parse(std::fs::read(p).unwrap()).unwrap();
        lib.add(&b);
        banks.push((p.file_name().unwrap().to_string_lossy().to_string(), b));
    }
    let mut kinds: BTreeMap<u8, u32> = BTreeMap::new();
    for (name, b) in &banks {
        for o in &b.objects {
            *kinds.entry(o.kind).or_default() += 1;
            if matches!(o.kind, 8 | 18 | 19 | 20) {
                let body = b.body(o);
                print!("{name} kind {} id {} ({} bytes)", o.kind, o.id, body.len());
                if hex || o.kind != 8 {
                    print!(":");
                    for x in body.iter().take(400) {
                        print!(" {x:02x}");
                    }
                }
                println!();
                if o.kind == 8 || o.kind == 20 {
                    let parent = u32le(body, 0).unwrap_or(0);
                    let n = body[4] as usize;
                    let ids = &body[5..5 + n];
                    let vals: Vec<f32> = (0..n).map(|k| f32::from_bits(u32le(body, 5 + n + 4 * k).unwrap())).collect();
                    println!("   parent bus {parent} props {:?}", ids.iter().zip(vals).collect::<Vec<_>>());
                }
            }
        }
    }
    println!("object kinds: {kinds:?}");
    // node property ids (kinds 2/5/6/7/9 via the parsed header place)
    let mut lpf = Vec::new();
    for (name, b) in &banks {
        for o in &b.objects {
            if !matches!(o.kind, 2 | 5 | 6 | 7 | 9) {
                continue;
            }
            let body = b.body(o);
            let heads: Vec<usize> = if o.kind == 2 { vec![22, 26, 27, 30, 34] } else { vec![0] };
            for h in heads {
                let nfx = body.get(h + 1).copied().unwrap_or(0) as usize;
                let mut p = h + 2 + if nfx > 0 { 1 + 7 * nfx } else { 0 };
                p += 5;
                let Some(parent) = u32le(body, p) else { continue };
                if !(parent == 0 || lib.nodes.contains_key(&parent)) {
                    continue;
                }
                let bus = u32le(body, p - 4).unwrap_or(0);
                p += 5;
                let n = body.get(p).copied().unwrap_or(0) as usize;
                let Some(ids) = body.get(p + 1..p + 1 + n) else { continue };
                let vals: Vec<f32> = (0..n).map(|k| f32::from_bits(u32le(body, p + 1 + n + 4 * k).unwrap_or(0))).collect();
                for (id, v) in ids.iter().zip(&vals) {
                    if matches!(id, 3 | 4 | 0x19 | 0x1a) {
                        lpf.push(format!("{name} kind {} id {} prop {id:#x} = {v} (bus {bus}, fx {nfx})", o.kind, o.id));
                    }
                }
                if nfx > 0 || bus != 0 {
                    println!("{name} kind {} id {} bus {bus} fx {nfx} props {:?}", o.kind, o.id, ids.iter().zip(&vals).collect::<Vec<_>>());
                }
                break;
            }
        }
    }
    println!("--- filter props on nodes: {}", lpf.len());
    for l in &lpf {
        println!("{l}");
    }
    let mut by_prop: BTreeMap<u8, u32> = BTreeMap::new();
    for (id, rs) in &lib.rtpcs {
        for r in rs {
            *by_prop.entry(r.prop).or_default() += 1;
            if r.prop != 0 && r.prop != 2 {
                println!("rtpc on {id}: param {} prop {} curve {:?}", r.param, r.prop, r.curve);
            }
        }
    }
    println!("rtpcs by property: {by_prop:?}");
    for (id, rs) in &lib.rtpcs {
        if rs.iter().any(|r| r.prop == 3 || r.prop == 4) {
            let bank = banks.iter().find(|(_, b)| b.by_id.contains_key(id)).map(|(n, b)| (n.clone(), b.object(*id).unwrap().kind));
            println!("filter rtpc node {id} in {bank:?}");
        }
    }
    for (ev, acts) in &lib.events {
        for a in acts {
            if let kenshi_audio::tree::Action::SetProp { prop, .. } = a {
                println!("event {ev}: {a:?} ({prop:?})");
            }
        }
    }
    for id in [373721748u32, 795502913] {
        let mut chain = vec![id];
        let mut n = id;
        while let Some(x) = lib.nodes.get(&n) {
            if x.parent == 0 { break; }
            n = x.parent;
            chain.push(n);
        }
        let evs: Vec<u32> = lib.events.iter().filter(|(_, a)| a.iter().any(|a| matches!(a, kenshi_audio::tree::Action::Play(t) if chain.contains(t)))).map(|(e, _)| *e).collect();
        let kids = lib.nodes.get(&id).map(|n| n.children.clone()).unwrap_or_default();
        println!("chain of {id}: {chain:?}, played by events {evs:?}, children {kids:?}");
    }
    let mut bs: Vec<_> = lib.buses.iter().collect();
    bs.sort_by_key(|b| *b.0);
    let user = ["User_Volume_Music", "User_Volume_Ambient_SFX", "Footstep_Volume", "User_Volume_SFX", "User_Volume_VO", "User_Volume_UI"].map(kenshi_audio::bnk::name_id);
    for (id, b) in bs {
        let (g0, l, h) = lib.bus_mix(*id, &|_| None);
        let (g50, _, _) = lib.bus_mix(*id, &|p| user.contains(&p).then_some(50.0));
        let (g100, _, _) = lib.bus_mix(*id, &|p| user.contains(&p).then_some(100.0));
        println!("bus {id}: parent {} vol {} fx {:?} bypass {:#x} ducks {:?} rtpcs {:?}", b.parent, b.volume, b.fx, b.fx_bypass, b.ducks, b.rtpcs.iter().map(|r| (r.param, r.prop, r.curve.clone())).collect::<Vec<_>>());
        println!("   gain at defaults {:.3} ({:.1} dB), user volumes 50: {:.3} ({:.1} dB), 100: {:.3}; lpf {l} hpf {h}", g0, 20.0 * g0.max(1e-6).log10(), g50, 20.0 * g50.max(1e-6).log10(), g100);
    }
    let mut per_bus: BTreeMap<u32, u32> = BTreeMap::new();
    for id in lib.nodes.keys() {
        if matches!(lib.nodes[id].kind, kenshi_audio::tree::Kind::Sound { .. }) {
            *per_bus.entry(lib.bus_of(*id).unwrap_or(0)).or_default() += 1;
        }
    }
    println!("sounds per bus: {per_bus:?}");
    let mut ps: Vec<_> = lib.params.iter().collect();
    ps.sort_by_key(|p| *p.0);
    println!("game params: {ps:?}");
    // attenuations: which curves each uses
    for (name, b) in &banks {
        for o in b.objects.iter().filter(|o| o.kind == 14) {
            let body = b.body(o);
            let p = if body[0] != 0 { 21 } else { 1 };
            let uses: Vec<i8> = body[p..p + 7].iter().map(|&x| x as i8).collect();
            print!("{name} attenuation {} cone {} uses {uses:?}", o.id, body[0]);
            let mut q = p + 8;
            let n = body[p + 7] as usize;
            for c in 0..n {
                let scaling = body[q];
                let cnt = u16::from_le_bytes([body[q + 1], body[q + 2]]) as usize;
                q += 3;
                let pts: Vec<(f32, f32, u32)> = (0..cnt).map(|k| (f32::from_bits(u32le(body, q + 12 * k).unwrap()), f32::from_bits(u32le(body, q + 12 * k + 4).unwrap()), u32le(body, q + 12 * k + 8).unwrap())).collect();
                q += 12 * cnt;
                print!(" | curve {c} scaling {scaling} {pts:?}");
            }
            println!(" | rest {} bytes", body.len() - q);
        }
    }
    // the sounds each bus gets (Kind::Sound nodes by their bus) and the effects on them
    let mut per_bus: BTreeMap<u32, (u32, Vec<u32>)> = BTreeMap::new();
    for (&id, n) in &lib.nodes {
        if let kenshi_audio::tree::Kind::Sound { source, .. } = n.kind {
            let e = per_bus.entry(lib.bus_of(id).unwrap_or(0)).or_default();
            e.0 += 1;
            e.1.push(source);
        }
    }
    for (bus, (n, srcs)) in &mut per_bus {
        let fx = lib.buses.get(bus).map(|b| b.fx.clone()).unwrap_or_default();
        srcs.sort();
        println!("sounds on bus {bus}: {n}; its fx {fx:?}; sources {:?}", &srcs[..srcs.len().min(6)]);
    }
    // the events playing sounds on buses with effects
    for (&ev, acts) in &lib.events {
        let mut hit: BTreeMap<u32, u32> = BTreeMap::new();
        for act in acts {
            if let kenshi_audio::tree::Action::Play(t) = act {
                let mut stack = vec![*t];
                let mut seen = 0;
                while let Some(n) = stack.pop() {
                    seen += 1;
                    if seen > 5000 {
                        break;
                    }
                    let Some(node) = lib.nodes.get(&n) else { continue };
                    if matches!(node.kind, kenshi_audio::tree::Kind::Sound { .. })
                        && let Some(bus) = lib.bus_of(n)
                        && lib.buses.get(&bus).is_some_and(|b| !b.fx.is_empty())
                    {
                        *hit.entry(bus).or_default() += 1;
                    }
                    stack.extend(node.children.iter().copied());
                }
            }
        }
        if !hit.is_empty() {
            println!("fx event {ev}: {hit:?}");
        }
    }
    for (id, (plugin, p)) in &lib.effects {
        println!("effect {id}: plugin {plugin:#010x}, {} bytes", p.len());
    }
}
