//! A building's interior mask mesh against its parts (local frame): the mask's height range and
//! signed volume (negative: its faces point inwards), each part mesh's height range:
//! `cargo run --release -p kenshi-world --example mask_vs_parts -- <install> <building name or id>`
fn range(path: &std::path::Path) -> Option<([f32; 3], [f32; 3], f32)> {
    let mesh = kenshi_io::ogre_mesh::read(path).ok()?;
    let (mut lo, mut hi, mut vol) = ([f32::MAX; 3], [f32::MIN; 3], 0.0f32);
    for s in &mesh.submeshes {
        let geo = if s.use_shared { mesh.shared.as_ref() } else { s.geometry.as_ref() }?;
        let pos = geo.positions()?;
        for v in &pos {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        for t in s.indices.as_chunks::<3>().0 {
            let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
            vol += (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0;
        }
    }
    Some((lo, hi, vol))
}

/// The heights where a vertical line at (x, z) meets the mesh's triangles, with each face's
/// facing (+ up, - down).
fn hits(path: &std::path::Path, x: f32, z: f32) -> Vec<(f32, char)> {
    let Ok(mesh) = kenshi_io::ogre_mesh::read(path) else { return vec![] };
    let mut out = vec![];
    for s in &mesh.submeshes {
        let Some(geo) = (if s.use_shared { mesh.shared.as_ref() } else { s.geometry.as_ref() }) else { continue };
        let Some(pos) = geo.positions() else { continue };
        for t in s.indices.as_chunks::<3>().0 {
            let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
            let d = (b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0]);
            if d.abs() < 1e-6 {
                continue;
            }
            let u = ((x - a[0]) * (c[2] - a[2]) - (z - a[2]) * (c[0] - a[0])) / d;
            let v = ((b[0] - a[0]) * (z - a[2]) - (b[2] - a[2]) * (x - a[0])) / d;
            if u < 0.0 || v < 0.0 || u + v > 1.0 {
                continue;
            }
            let y = a[1] + u * (b[1] - a[1]) + v * (c[1] - a[1]);
            // the normal's y: (b - a) x (c - a)
            let ny = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
            out.push((y, if ny > 0.0 { '+' } else { '-' }));
        }
    }
    out.sort_by(|p, q| p.0.total_cmp(&q.0));
    out
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let install = std::path::Path::new(&a[0]);
    let order = kenshi_io::mods::Install::new(install).game_order().unwrap();
    let data = kenshi_data::GameDataContainer::load(&order).unwrap();
    let res = kenshi_io::resources::Resources::index(install);
    let mut all: Vec<_> = data.records.values().filter(|r| r.name.contains(a[1].as_str()) && !r.refs("interior mask").is_empty()).collect();
    all.sort_by(|x, y| x.name.cmp(&y.name));
    for r in &all {
        println!("candidate {} {}", r.string_id, r.name);
    }
    let b = data.get(&a[1]).or(all.first().copied()).expect("building");
    println!("== {}", b.name);
    for key in ["interior mask", "parts", "interior"] {
        for (sid, _) in b.refs(key) {
            let Some(c) = data.get(sid) else { continue };
            let f = c.files.get("phs or mesh").cloned().unwrap_or_default();
            if let Some(p) = res.path(&f)
                && let Some((lo, hi, vol)) = range(&p)
            {
                println!("{key}: {} {} y {:.1}..{:.1} x {:.1}..{:.1} z {:.1}..{:.1} vol {:.0}", c.name, f.rsplit(['/', '\\']).next().unwrap_or(""), lo[1], hi[1], lo[0], hi[0], lo[2], hi[2], vol);
                for xz in a.get(2).map(|s| s.split(';').collect::<Vec<_>>()).unwrap_or_default() {
                    let v: Vec<f32> = xz.split(',').filter_map(|k| k.parse().ok()).collect();
                    if v.len() == 2 {
                        let h: Vec<String> = hits(&p, v[0], v[1]).iter().map(|(y, f)| format!("{y:.1}{f}")).collect();
                        println!("    at {xz}: {}", h.join(" "));
                    }
                }
            }
        }
    }
}
