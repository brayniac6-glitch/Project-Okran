//! The interior triggers of every building (F037793: its first "interior mask" part's "xml
//! collision" made a trigger whole): how many buildings have one, and the shapes they are made of:
//! `cargo run --release -p kenshi-world --example mask_shapes -- <install>`
use kenshi_data::{GameDataContainer, ItemType};
use kenshi_io::nxu::ShapeKind;
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let install = std::path::Path::new(&a[0]);
    let order = kenshi_io::mods::Install::new(install).game_order().unwrap();
    let data = GameDataContainer::load(&order).unwrap();
    let res = kenshi_io::resources::Resources::index(install);
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let (mut masked, mut no_xml, mut several) = (0, 0, 0);
    for b in data.of_type(ItemType::Building) {
        let masks = b.refs("interior mask");
        let Some((sid, _)) = masks.first() else { continue };
        masked += 1;
        if masks.len() > 1 {
            several += 1;
        }
        let file = data.get(sid).and_then(|p| p.files.get("xml collision")).filter(|f| !f.is_empty());
        let Some(path) = file.and_then(|f| res.path(f)) else {
            no_xml += 1;
            println!("no xml collision: {} '{}'", b.string_id, b.name);
            continue;
        };
        let shapes = kenshi_io::nxu::read_triggers(&path).unwrap_or_default();
        let mut line = String::new();
        for s in &shapes {
            let k = match &s.kind {
                ShapeKind::Box(_) => "box",
                ShapeKind::Sphere(_) => "sphere",
                ShapeKind::Capsule { .. } => "capsule",
                ShapeKind::Convex(_) => "convex",
                ShapeKind::Mesh(..) => "mesh",
            };
            *kinds.entry(k.to_string()).or_default() += 1;
            line += k;
            line += " ";
        }
        if shapes.iter().any(|s| !matches!(s.kind, ShapeKind::Box(_))) {
            println!("{} '{}': {line}", b.string_id, b.name);
        }
    }
    println!("{masked} buildings with an interior mask ({several} with more than one), {no_xml} without a trigger file; shapes {kinds:?}");
}
