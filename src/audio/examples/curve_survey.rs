//! (testing) The banks' curve shapes: each attenuation, RTPC and blend-track curve's point
//! interpolations (AkCurveInterpolation: 0 Log3, 1 Sine, 2 Log1, 3 InvSCurve, 4 Linear,
//! 5 SCurve, 6 Exp1, 7 SineRecip, 8 Exp3, 9 Constant), counted by where they are used.
//! `cargo run -p kenshi-audio --example curve_survey -- <install> [v]` (v: each non-linear curve)
use kenshi_audio::bnk::Bank;
use kenshi_audio::tree::Library;
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let verbose = a.get(1).is_some_and(|x| x == "v");
    let dir = std::path::Path::new(&a[0]).join("data/audio");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "bnk") && !p.ends_with("SFX_Bank.bnk")).collect();
    files.sort();
    files.sort_by_key(|p| !p.ends_with("Init.bnk"));
    let mut lib = Library::default();
    for p in &files {
        lib.add(&Bank::parse(std::fs::read(p).unwrap()).unwrap());
    }
    let mut count: BTreeMap<(&str, u32), u32> = BTreeMap::new();
    let mut note = |what: &'static str, id: u32, c: &[(f32, f32, u32)]| {
        // the last point's interpolation is unused
        for p in &c[..c.len().saturating_sub(1)] {
            *count.entry((what, p.2)).or_default() += 1;
        }
        if verbose && c[..c.len().saturating_sub(1)].iter().any(|p| p.2 != 4) {
            println!("{what} {id}: {c:?}");
        }
    };
    let mut ids: Vec<_> = lib.attenuations.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let at = &lib.attenuations[&id];
        note("attenuation volume", id, &at.volume);
        note("attenuation lpf", id, &at.lpf);
        note("attenuation hpf", id, &at.hpf);
    }
    let mut ids: Vec<_> = lib.rtpcs.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        for r in &lib.rtpcs[&id] {
            note("node rtpc", id, &r.curve);
        }
    }
    let mut ids: Vec<_> = lib.buses.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        for r in &lib.buses[&id].rtpcs {
            note("bus rtpc", id, &r.curve);
        }
    }
    let mut ids: Vec<_> = lib.effect_rtpcs.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        for r in &lib.effect_rtpcs[&id] {
            note("effect rtpc", id, &r.curve);
        }
    }
    let mut ids: Vec<_> = lib.layers.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        for l in &lib.layers[&id] {
            for r in &l.rtpcs {
                note("layer rtpc", id, &r.curve);
            }
            if let Some((_, c)) = &l.cross {
                note("layer crossfade", id, c);
            }
        }
    }
    for ((what, interp), n) in count {
        println!("{what}: interpolation {interp} x{n}");
    }
}
