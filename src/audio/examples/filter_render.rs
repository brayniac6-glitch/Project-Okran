//! (testing) A bank sound rendered as Wwise's voice filters would play it (kenshi_audio::dsp):
//! `cargo run -p kenshi-audio --example filter_render -- <install> <sound id> <out dir> [lpf] [hpf] [bus]`
//! writes <id>_dry.wav and <id>_lpf<lpf>_hpf<hpf>[_bus<bus>].wav (16-bit PCM), the filtered one
//! also through the effects of bus `bus` and its parents (Init.bnk; the compressor at the
//! voice's level 1), and prints each one's level and its share of energy above 2 kHz and below
//! 500 Hz (2nd order Butterworth high / low-pass as the measures).
use kenshi_audio::dsp::{butter_hpf, butter_lpf, Biquad, Effect, VoiceFilter};
use kenshi_audio::{bnk::Bank, tree::Library, wem};
use std::io::Cursor;

fn wav(path: &std::path::Path, ch: u16, rate: u32, s: &[f32]) {
    let mut b = Vec::with_capacity(44 + 2 * s.len());
    let data = (2 * s.len()) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * ch as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(ch * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for x in s {
        b.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

/// (rms dB, share of the energy above 2 kHz, below 500 Hz)
fn measure(s: &[f32], ch: usize, rate: f32) -> (f32, f32, f32) {
    let mut hp = Biquad::new(butter_hpf(2000.0, rate));
    let mut lp = Biquad::new(butter_lpf(500.0, rate));
    let (mut e, mut eh, mut el) = (0.0f64, 0.0f64, 0.0f64);
    for (i, &x) in s.iter().enumerate() {
        let h = hp.process(i % ch, x);
        let l = lp.process(i % ch, x);
        e += (x * x) as f64;
        eh += (h * h) as f64;
        el += (l * l) as f64;
    }
    let rms = (e / s.len().max(1) as f64).sqrt();
    (20.0 * (rms.max(1e-9)).log10() as f32, (eh / e.max(1e-12)) as f32, (el / e.max(1e-12)) as f32)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::Path::new(&a[0]).join("data/audio");
    let id: u32 = a[1].parse().unwrap();
    let out = std::path::Path::new(&a[2]);
    let lpf: f32 = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(50.0);
    let hpf: f32 = a.get(4).and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let bus: Option<u32> = a.get(5).and_then(|v| v.parse().ok());
    let bank = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "bnk") && !p.ends_with("SFX_Bank.bnk")).find_map(|p| {
        let b = Bank::parse(std::fs::read(&p).unwrap())?;
        b.sounds.contains_key(&id).then_some(b)
    });
    let bank = bank.expect("no bank holds that sound");
    let ogg = wem::to_ogg(bank.sound(id).unwrap()).unwrap();
    let mut r = lewton::inside_ogg::OggStreamReader::new(Cursor::new(ogg)).unwrap();
    let (ch, rate) = (r.ident_hdr.audio_channels as usize, r.ident_hdr.audio_sample_rate);
    let mut dry = Vec::new();
    while let Ok(Some(p)) = r.read_dec_packet_itl() {
        dry.extend(p.into_iter().map(|x: i16| x as f32 / 32768.0));
    }
    let mut f = VoiceFilter::default();
    f.set(lpf, hpf, rate as f32);
    let mut wet: Vec<f32> = dry.iter().enumerate().map(|(i, &x)| f.process(i % ch, x)).collect();
    if let Some(bus) = bus {
        let mut lib = Library::default();
        lib.add(&Bank::parse(std::fs::read(dir.join("Init.bnk")).unwrap()).unwrap());
        let mut chain: Vec<Effect> = Vec::new();
        let mut id = bus;
        while let Some(b) = lib.buses.get(&id) {
            let mut fx = b.fx.clone();
            fx.sort_by_key(|x| x.0);
            for (slot, fid, _) in fx {
                let (plugin, p) = &lib.effects[&fid];
                let on = b.fx_bypass & (1 << slot) == 0 && b.fx_bypass & 0x10 == 0;
                println!("bus {id} slot {slot}: effect {fid} plugin {plugin:#010x} {}", if on { "on" } else { "bypassed (bank)" });
                if let Some(mut e) = Effect::new(*plugin, p).filter(|_| on) {
                    println!("  {e:?}");
                    e.set_rate(rate as f32);
                    chain.push(e);
                }
            }
            if b.parent == 0 {
                break;
            }
            id = b.parent;
        }
        for fr in wet.chunks_mut(ch) {
            for e in chain.iter_mut() {
                e.process_frame(fr, 1.0);
            }
        }
    }
    std::fs::create_dir_all(out).unwrap();
    let pd = out.join(format!("{id}_dry.wav"));
    let pw = out.join(format!("{id}_lpf{lpf}_hpf{hpf}{}.wav", bus.map_or(String::new(), |b| format!("_bus{b}"))));
    wav(&pd, ch as u16, rate, &dry);
    wav(&pw, ch as u16, rate, &wet);
    let (d, dh, dl) = measure(&dry, ch, rate as f32);
    let (w, wh, wl) = measure(&wet, ch, rate as f32);
    println!(
        "sound {id}: {ch} ch {rate} Hz {:.2} s; lpf {lpf} ({:?} Hz) hpf {hpf} ({:?} Hz)",
        dry.len() as f32 / ch as f32 / rate as f32,
        kenshi_audio::dsp::lpf_cutoff(lpf).map(|c| c.round()),
        kenshi_audio::dsp::hpf_cutoff(hpf).map(|c| c.round())
    );
    println!("  dry: {d:.1} dB rms, {:.1}% of energy above 2 kHz, {:.1}% below 500 Hz -> {}", 100.0 * dh, 100.0 * dl, pd.display());
    println!("  filtered: {w:.1} dB rms, {:.1}% of energy above 2 kHz, {:.1}% below 500 Hz -> {}", 100.0 * wh, 100.0 * wl, pw.display());
}
