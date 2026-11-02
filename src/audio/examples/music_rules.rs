//! (testing) The interactive music's transition rules, stingers and meters in every bank:
//! `cargo run -p kenshi-audio --example music_rules -- <install>` prints each switch's and
//! playlist's rules (all their fields, their transition segment), each node's stingers, the
//! meters, the trigger actions (AkActionType 0x1d) and a histogram of the fields' values.
use kenshi_audio::bnk::Bank;
use kenshi_audio::music::{Music, MusicKind, Rule};
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::Path::new(&a[0]).join("data/audio");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "bnk") && !p.ends_with("SFX_Bank.bnk")).collect();
    files.sort();
    let mut m = Music::default();
    let mut hist: BTreeMap<String, u32> = BTreeMap::new();
    for p in &files {
        let b = Bank::parse(std::fs::read(p).unwrap()).unwrap();
        m.add(&b);
        for o in b.objects.iter().filter(|o| o.kind == 3) {
            let body = b.body(o);
            let t = u16::from_le_bytes([body[0], body[1]]);
            if t >> 8 == 0x1d {
                println!("{}: trigger action {} type {t:#06x}: {:02x?}", p.file_name().unwrap().to_string_lossy(), o.id, body);
            }
        }
    }
    println!("unread: {:?}", m.unread);
    let mut ids: Vec<u32> = m.nodes.keys().copied().collect();
    ids.sort();
    let show = |r: &Rule| {
        format!(
            "src {:?} dst {:?} out ({} ms curve {} offset {}) sync {} cue {} post_exit {} in ({} ms curve {} offset {}) dst_cue {} jump {} entry {} pre_entry {} match_cue {} seg {:?}",
            r.src, r.dst, r.fade_out, r.fade_out_curve, r.fade_out_offset, r.sync, r.cue_filter, r.play_post_exit, r.fade_in, r.fade_in_curve, r.fade_in_offset, r.dst_cue_filter, r.jump_to, r.entry_type, r.play_pre_entry, r.match_cue_name, r.segment
        )
    };
    for id in ids {
        let n = &m.nodes[&id];
        let rules = match &n.kind {
            MusicKind::Switch { rules, .. } => Some(("switch", rules)),
            MusicKind::Playlist { rules, .. } => Some(("playlist", rules)),
            _ => None,
        };
        if let Some((k, rules)) = rules {
            println!("{k} {id} parent {} meter {:?}", n.parent, n.meter);
            for r in rules {
                println!("  rule {}", show(r));
                for (f, v) in [
                    ("fade_out", r.fade_out.to_string()),
                    ("fade_out_curve", r.fade_out_curve.to_string()),
                    ("fade_out_offset", r.fade_out_offset.to_string()),
                    ("sync", r.sync.to_string()),
                    ("post_exit", r.play_post_exit.to_string()),
                    ("fade_in", r.fade_in.to_string()),
                    ("fade_in_curve", r.fade_in_curve.to_string()),
                    ("fade_in_offset", r.fade_in_offset.to_string()),
                    ("entry", r.entry_type.to_string()),
                    ("pre_entry", r.play_pre_entry.to_string()),
                    ("jump", r.jump_to.to_string()),
                    ("segment", r.segment.is_some().to_string()),
                ] {
                    *hist.entry(format!("{f}={v}")).or_default() += 1;
                }
            }
        }
        if !n.stingers.is_empty() {
            println!("node {id} stingers {:?}", n.stingers);
        }
        if let MusicKind::Segment { duration, entry, exit, .. } = &n.kind {
            *hist.entry(format!("segment meter {:?} ", (n.meter.tempo, n.meter.beats, n.meter.beat_value, n.meter.grid, n.meter.grid_offset))).or_default() += 1;
            *hist.entry(format!("segment pre-entry {}", if *entry > 0.0 { "yes" } else { "no" })).or_default() += 1;
            *hist.entry(format!("segment post-exit {}", if duration > exit { "yes" } else { "no" })).or_default() += 1;
            // a clip sounding past the exit cue (the post-exit tail)
            let tail = n.children.iter().filter_map(|t| m.nodes.get(t)).any(|t| match &t.kind {
                MusicKind::Track { clips, .. } => clips.iter().any(|c| c.play_at + c.duration + c.end_trim > *exit + 1.0),
                _ => false,
            });
            *hist.entry(format!("segment clip past exit {tail}")).or_default() += 1;
            for t in n.children.iter().filter_map(|t| m.nodes.get(t)) {
                if let MusicKind::Track { clips, .. } = &t.kind {
                    for c in clips {
                        let k = if c.end_trim > 0.0 { "longer than its source" } else if c.end_trim < 0.0 { "cut" } else { "whole" };
                        *hist.entry(format!("clip end trim {k}")).or_default() += 1;
                    }
                }
            }
        }
    }
    for (k, v) in hist {
        println!("hist {k}: {v}");
    }
}
