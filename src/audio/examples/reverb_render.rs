//! (testing) A bank sound through Kenshi's reverb buses (kenshi_audio::roomverb), as Wwise mixes
//! a voice's user sends: `cargo run -p kenshi-audio --example reverb_render -- <install> <sound
//! node id (0: the first sending to both buses)> <out dir> [camera zoom]` writes <id>_dry.wav, <id>_indoor.wav (Enter_Building: Reverb_Indoor
//! slot 1, 310702859), <id>_indoor_big.wav (Enter_Building_Big: slot 0, 566610741),
//! <id>_outdoor.wav (Enter_<biome>: Reverb_Outdoor 1013619388 at the zoom's RTPC values, the
//! bus -9 dB) and <id>_bypassed.wav (both buses bypassed: the sends pass through them), 48 kHz
//! stereo; each the dry voice plus its 0 dB send through the bus. Prints each one's level and
//! the reverb's tail (when it falls 60 dB under its peak).
use kenshi_audio::roomverb::{er_patterns, RoomVerb, RoomVerbParams};
use kenshi_audio::{bnk::Bank, tree::{Kind, Library}, wem};
use std::io::Cursor;

fn wav(path: &std::path::Path, s: &[[f32; 2]]) {
    let mut b = Vec::with_capacity(44 + 4 * s.len());
    let data = (4 * s.len()) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&48000u32.to_le_bytes());
    b.extend_from_slice(&(48000u32 * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for f in s {
        for x in f {
            b.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    std::fs::write(path, b).unwrap();
}

fn rms_db(s: &[[f32; 2]]) -> f32 {
    let e: f64 = s.iter().map(|f| (f[0] * f[0] + f[1] * f[1]) as f64 / 2.0).sum::<f64>() / s.len().max(1) as f64;
    10.0 * e.max(1e-18).log10() as f32
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let install = std::path::Path::new(&a[0]);
    let dir = install.join("data/audio");
    let node: u32 = a[1].parse().unwrap();
    let out = std::path::Path::new(&a[2]);
    let zoom: f32 = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(30.0);
    // the sends as the banks set them (Library::aux_sends); id 0 = the first sound sending to both buses
    let mut all = Library::default();
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "bnk") && !p.ends_with("SFX_Bank.bnk")).collect();
    files.sort_by_key(|p| (!p.ends_with("Init.bnk"), p.clone()));
    let banks: Vec<Bank> = files.iter().map(|p| Bank::parse(std::fs::read(p).unwrap()).unwrap()).collect();
    for b in &banks {
        all.add(b);
    }
    let media = |n: u32| match all.nodes.get(&n).map(|x| &x.kind) {
        Some(Kind::Sound { source, silent: false }) if banks.iter().any(|b| b.sounds.contains_key(source)) => Some(*source),
        _ => None,
    };
    let node = if node == 0 { banks.iter().flat_map(|b| b.objects.iter().filter(|o| o.kind == 2).map(|o| o.id)).find(|&s| all.aux_sends(s).len() == 2 && media(s).is_some()).unwrap() } else { node };
    let id = media(node).expect("not a sound with its media in a bank");
    println!("sound node {node} (media {id}): user sends {:?}", all.aux_sends(node));
    let bank = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "bnk") && !p.ends_with("SFX_Bank.bnk")).find_map(|p| {
        let b = Bank::parse(std::fs::read(&p).unwrap())?;
        b.sounds.contains_key(&id).then_some(b)
    });
    let bank = bank.expect("no bank holds that sound");
    let ogg = wem::to_ogg(bank.sound(id).unwrap()).unwrap();
    let mut r = lewton::inside_ogg::OggStreamReader::new(Cursor::new(ogg)).unwrap();
    let (ch, rate) = (r.ident_hdr.audio_channels as usize, r.ident_hdr.audio_sample_rate);
    let mut pcm = Vec::new();
    while let Ok(Some(p)) = r.read_dec_packet_itl() {
        pcm.extend(p.into_iter().map(|x: i16| x as f32 / 32768.0));
    }
    // to 48 kHz stereo (linear), then 4 s of silence for the tail
    let frames = pcm.len() / ch;
    let n48 = (frames as f64 * 48000.0 / rate as f64) as usize;
    let at = |i: usize, c: usize| pcm.get(i.min(frames.saturating_sub(1)) * ch + c.min(ch - 1)).copied().unwrap_or(0.0);
    let mut dry: Vec<[f32; 2]> = (0..n48)
        .map(|j| {
            let x = j as f64 * rate as f64 / 48000.0;
            let (i, t) = (x as usize, (x.fract()) as f32);
            [at(i, 0) * (1.0 - t) + at(i + 1, 0) * t, at(i, 1) * (1.0 - t) + at(i + 1, 1) * t]
        })
        .collect();
    dry.extend(std::iter::repeat_n([0.0, 0.0], 48000 * 4));
    let mut lib = Library::default();
    lib.add(&Bank::parse(std::fs::read(dir.join("Init.bnk")).unwrap()).unwrap());
    let pats = er_patterns(&install.join("kenshi_x64.exe"));
    println!("early reflection patterns from the exe: {}", pats.as_ref().map_or(0, |p| p.len()));
    let fx = |fid: u32| RoomVerbParams::parse(&lib.effects[&fid].1).unwrap();
    let render = |fid: u32, bus_db: f32, rtpc: bool| -> Vec<[f32; 2]> {
        let mut rv = RoomVerb::new(fx(fid), 48000, true, pats.as_ref());
        if rtpc {
            for r in lib.effect_rtpcs.get(&fid).into_iter().flatten() {
                rv.set_param(r.prop as u16, r.value(zoom));
                println!("  {fid}: RTPC param {:#x} at zoom {zoom} = {:.2}", r.prop, r.value(zoom));
            }
        }
        let g = 10f32.powf(bus_db / 20.0);
        dry.iter()
            .map(|f| {
                let mut w = *f;
                rv.process(&mut w);
                [f[0] + w[0] * g, f[1] + w[1] * g]
            })
            .collect()
    };
    let tail = |s: &[[f32; 2]]| -> f32 {
        let e: Vec<f32> = s.chunks(480).map(|c| c.iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum::<f32>()).collect();
        let peak = e.iter().cloned().fold(0.0, f32::max);
        let last = e.iter().rposition(|&x| x > peak * 1e-6).unwrap_or(0);
        last as f32 * 0.01
    };
    std::fs::create_dir_all(out).unwrap();
    let mut outs = vec![("dry", dry.clone())];
    outs.push(("indoor", render(310702859, 0.0, false)));
    outs.push(("indoor_big", render(566610741, 0.0, false)));
    outs.push(("outdoor", render(1013619388, -9.0, true)));
    // bypassed: the indoor bus (0 dB) and the outdoor (-9 dB) pass the send as it is
    let g = 1.0 + 10f32.powf(-9.0 / 20.0);
    outs.push(("bypassed", dry.iter().map(|f| [f[0] * (1.0 + g), f[1] * (1.0 + g)]).collect()));
    for (name, s) in &outs {
        let p = out.join(format!("{id}_{name}.wav"));
        wav(&p, s);
        println!("{}: rms {:.2} dB, sound until {:.2} s (the dry ends at {:.2} s)", p.display(), rms_db(s), tail(s), n48 as f32 / 48000.0);
    }
}
