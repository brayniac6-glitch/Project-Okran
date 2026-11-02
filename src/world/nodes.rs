//! AI nodes (port_map `ai`): the invisible "Node ..." BUILDING records ("is node", "node type")
//! that buildings place as instances in their "nodes" list. The AI's node manager picks among a
//! town's nodes by type (F031809); wandering townsfolk go to general nodes, guards to guard
//! posts, shopkeepers to theirs.

use crate::{Placement, ZONE_FOLDERS};
use kenshi_data::{GameData, GameDataContainer, ItemType};
use kenshi_io::fcs::{self, Instance};
use std::collections::HashMap;
use std::path::Path;

/// Furnishing layouts (`interiors.level`, kind-30 records) by their string id -> the furniture
/// and nodes placed in the building's frame. A building's state record names its "interior
/// layout name" and "exterior layout name"; the layout of each is the record whose string id
/// is "<building>-<name>" for the interior (LayoutInterior, F037748 with F038146) and
/// "EXT-<building>-<name>" for the exterior (LayoutExterior, F037749 with F038147), so a
/// building whose two layouts share a name (the Police station's "Police") has two different
/// layouts. Beside each layout, which of its instances are "outside" (`Layouts::outside`).
#[derive(Debug, Clone, Default)]
pub struct Layouts(pub HashMap<String, Vec<Instance>>, pub HashMap<String, Vec<bool>>);

/// @fn F038146
/// @fn F038147
///
/// The string id of a building's layout: "<building>-<name>", with "EXT-" before it for an
/// exterior layout.
pub fn layout_id(building: &str, layout: &str, exterior: bool) -> String {
    format!("{}{building}-{layout}", if exterior { "EXT-" } else { "" })
}

impl Layouts {
    /// Every interiors.level: the leveldata root first, then the zone folders (later ones win).
    pub fn load(install: &Path) -> Layouts {
        let dir = install.join("data/newland/leveldata");
        let files = std::iter::once(dir.join("interiors.level")).chain(
            ZONE_FOLDERS
                .iter()
                .map(|f| dir.join(f).join("interiors.level")),
        );
        let mut m = HashMap::new();
        let mut outside = HashMap::new();
        for f in files.filter(|f| f.is_file()) {
            let Ok(file) = fcs::read(&f) else { continue };
            // F037789: a building's "is outside" is its state record's "flags" bit 0, else its
            // "is outside"
            let out: HashMap<String, bool> = file
                .records
                .iter()
                .filter(|r| r.kind == 35)
                .map(|r| {
                    let flags = r.ints.iter().find(|(k, _)| k == "flags").map(|(_, v)| *v);
                    let is = r.bools.iter().find(|(k, _)| k == "is outside").is_some_and(|(_, v)| *v);
                    (r.string_id.clone(), flags.map_or(is, |f| f & 1 != 0))
                })
                .collect();
            for r in file.records.into_iter().filter(|r| r.kind == 30) {
                let flags = r.instances.iter().map(|i| i.states.iter().any(|s| out.get(s).copied().unwrap_or(false))).collect();
                outside.insert(r.string_id.clone(), flags);
                m.insert(r.string_id, r.instances);
            }
        }
        Layouts(m, outside)
    }

    /// The layout `layout` of `building`, interior or `exterior` (F001479a: the game data's
    /// record by its string id, `layout_id`).
    pub fn get(&self, building: &str, layout: &str, exterior: bool) -> &[Instance] {
        self.0.get(&layout_id(building, layout, exterior)).map_or(&[], |v| v)
    }

    /// A placed building's interior layout (`for_building_as` with the interior's).
    pub fn for_building(&self, data: &GameDataContainer, building: &str, layout: &str) -> &[Instance] {
        self.for_building_as(data, building, layout, false)
    }

    /// @fn F037748
    /// @fn F037749
    ///
    /// A placed building's interior or `exterior` layout: its own, else one of a building it
    /// shares interiors with ("shares interiors with", either way round; F037823 / F037824).
    pub fn for_building_as(&self, data: &GameDataContainer, building: &str, layout: &str, exterior: bool) -> &[Instance] {
        self.key_for(data, building, layout, exterior)
            .map_or(&[], |k| self.get(&k, layout, exterior))
    }

    /// Which of `for_building`'s instances are "outside" (their state record's "flags" bit 0,
    /// else its "is outside", F037789): shown while the building's interior is closed (F037736).
    pub fn outside(&self, data: &GameDataContainer, building: &str, layout: &str) -> &[bool] {
        self.outside_as(data, building, layout, false)
    }

    /// `outside` of the interior or `exterior` layout (`for_building_as`'s instances).
    pub fn outside_as(&self, data: &GameDataContainer, building: &str, layout: &str, exterior: bool) -> &[bool] {
        self.key_for(data, building, layout, exterior)
            .and_then(|k| self.1.get(&layout_id(&k, layout, exterior)))
            .map_or(&[], |v| v)
    }

    /// The building whose layout `for_building_as` takes.
    fn key_for(&self, data: &GameDataContainer, building: &str, layout: &str, exterior: bool) -> Option<String> {
        if !self.get(building, layout, exterior).is_empty() {
            return Some(building.to_string());
        }
        let b = data.get(building)?;
        for (sid, _) in b.refs("shares interiors with") {
            if !self.get(sid, layout, exterior).is_empty() {
                return Some(sid.clone());
            }
        }
        for o in data.of_type(ItemType::Building) {
            if o.refs("shares interiors with")
                .iter()
                .any(|(s, _)| s == building)
                && !self.get(&o.string_id, layout, exterior).is_empty()
            {
                return Some(o.string_id.clone());
            }
        }
        None
    }
}

/// NodeType: 0 shopkeeper, 1 general, 2 guard post, 3 defensive / turret, 4 use, 5 light mount.
pub const NODE_SHOPKEEPER: i32 = 0;
pub const NODE_GENERAL: i32 = 1;
pub const NODE_GUARDPOST: i32 = 2;
pub const NODE_DEFENSIVE: i32 = 3;
pub const NODE_USE: i32 = 4;

/// A node placed in the world.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: i32,
    /// World position (units) and facing (quaternion w, x, y, z).
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    /// The BUILDING record that placed it, and which placement (index into the placements).
    pub building: String,
    pub placement: usize,
}

/// Rotate `v` by the quaternion (w, x, y, z).
pub fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [w, x, y, z] = q;
    let u = [x, y, z];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = cross(u, v).map(|c| 2.0 * c);
    let c = cross(u, t);
    [
        v[0] + w * t[0] + c[0],
        v[1] + w * t[1] + c[1],
        v[2] + w * t[2] + c[2],
    ]
}

fn mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [aw, ax, ay, az] = a;
    let [bw, bx, by, bz] = b;
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

fn is_node(r: &GameData) -> bool {
    r.item_type() == Some(ItemType::Building) && r.bools.get("is node").copied().unwrap_or(false)
}

/// The node instances of a building record and its parts, in the record's frame: each at its
/// position times the building's `scale` (F037795 places a record's and its parts' BUILDING
/// instances so, in the building's frame, F038256).
fn local_nodes(
    data: &GameDataContainer,
    b: &GameData,
    scale: f32,
    depth: u32,
    out: &mut Vec<(i32, [f32; 3], [f32; 4])>,
) {
    for i in &b.instances {
        if let Some(t) = data.get(&i.target).filter(|t| is_node(t)) {
            let kind = *t.ints.get("node type").unwrap_or(&NODE_GENERAL);
            out.push((kind, i.position.map(|v| v * scale), i.rotation));
        }
    }
    if depth < 4 {
        for (sid, _) in b.refs("parts").iter().chain(b.refs("interior")) {
            if let Some(p) = data.get(sid) {
                local_nodes(data, p, scale, depth + 1, out);
            }
        }
    }
}

/// @fn F036234
/// @fn F038256
///
/// A building record's use nodes (its and its parts' instances of a node building whose "node
/// type" is NODE_USE), in the record's frame: each at its position times the record's "scale"
/// (the building's scene node is scaled so) and its turn. F036234 walks the record and its
/// "parts", the parts' parts after them, for the build preview's FootprintNodes; F038256 makes a
/// UsageNode of each as the building is made (F037795). Beside each, whether its node record
/// has "parts" (F031795 gives a UsageNode its box only then).
pub fn use_nodes(data: &GameDataContainer, b: &GameData) -> Vec<([f32; 3], [f32; 4], bool)> {
    let scale = crate::building_scale(b);
    let mut recs = vec![b];
    let mut out = vec![];
    let mut k = 0;
    while k < recs.len() {
        let r = recs[k];
        for i in &r.instances {
            if let Some(t) = data.get(&i.target).filter(|t| is_node(t))
                && *t.ints.get("node type").unwrap_or(&NODE_GENERAL) == NODE_USE
            {
                out.push((i.position.map(|v| v * scale), i.rotation, !t.refs("parts").is_empty()));
            }
        }
        for (sid, _) in r.refs("parts") {
            if let Some(p) = data.get(sid)
                && recs.len() < 64
            {
                recs.push(p);
            }
        }
        k += 1;
    }
    out
}

/// A use node of a building in the world (Kenshi's UsageNode, F031792), world placed: its
/// position and turn (w, x, y, z), the building it belongs to (UsageNode +0xd0) and whether
/// that building stands in another (a piece of furniture of a building's own instances or of
/// its layouts, or a placement with a parent: Building +0x88 set, F037768), and whether it has
/// a box (its node record's "parts", F031795).
#[derive(Debug, Clone, PartialEq)]
pub struct UseNode {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    /// The placement (index into the placements) and which of its buildings: 0 itself, 1.. the
    /// furniture in it, in the order they are placed.
    pub owner: (usize, usize),
    pub inside: bool,
    pub boxed: bool,
}

/// The use nodes of a zone's building placements (F038256 per building made): the building's
/// own (`use_nodes`), then those of each building it places, from its record's and its parts'
/// BUILDING instances (scaled by the building's "scale", F037795) and from its interior and
/// exterior layouts (as the layout has them, F037767), each with that building's own use nodes.
/// Only the placements `keep` takes are walked.
pub fn placed_use_nodes(data: &GameDataContainer, layouts: &Layouts, placements: &[Placement], keep: impl Fn(usize) -> bool) -> Vec<UseNode> {
    fn children<'a>(data: &'a GameDataContainer, b: &'a GameData, scale: f32, depth: u32, out: &mut Vec<(&'a GameData, [f32; 3], [f32; 4])>) {
        for i in &b.instances {
            if let Some(t) = data.get(&i.target).filter(|t| t.item_type() == Some(ItemType::Building) && !is_node(t)) {
                out.push((t, i.position.map(|v| v * scale), i.rotation));
            }
        }
        if depth < 4 {
            for (sid, _) in b.refs("parts").iter().chain(b.refs("interior")) {
                if let Some(p) = data.get(sid) {
                    children(data, p, scale, depth + 1, out);
                }
            }
        }
    }
    let mut out = vec![];
    for (pi, p) in placements.iter().enumerate().filter(|(pi, _)| keep(*pi)) {
        let Some(b) = data.get(&p.building) else { continue };
        let base = [p.position[0], p.world_y.unwrap_or(p.position[1]), p.position[2]];
        let mut items: Vec<(&GameData, [f32; 3], [f32; 4])> = vec![(b, [0.0; 3], [1.0, 0.0, 0.0, 0.0])];
        children(data, b, crate::building_scale(b), 0, &mut items);
        for (name, ext) in p.layouts() {
            for i in layouts.for_building_as(data, &p.building, name, ext) {
                if let Some(t) = data.get(&i.target).filter(|t| t.item_type() == Some(ItemType::Building) && !is_node(t)) {
                    items.push((t, i.position, i.rotation));
                }
            }
        }
        for (k, (t, pos, rot)) in items.into_iter().enumerate() {
            let o = rotate(p.rotation, pos);
            let at = [base[0] + o[0], base[1] + o[1], base[2] + o[2]];
            let turn = mul(p.rotation, rot);
            for (np, nr, boxed) in use_nodes(data, t) {
                let d = rotate(turn, np);
                out.push(UseNode { position: [at[0] + d[0], at[1] + d[1], at[2] + d[2]], rotation: mul(turn, nr), owner: (pi, k), inside: k > 0 || p.parent.is_some(), boxed });
            }
        }
    }
    out
}

/// The use nodes of one piece of furniture (Building +0x2f0 / +0x2f8, the UsageNodes F038256
/// makes as it is built, F037795) standing at `position` turned `rotation`: its record's
/// `use_nodes`, world placed (each node's +0x48, units).
pub fn furniture_use_nodes(data: &GameDataContainer, record: &str, position: [f32; 3], rotation: [f32; 4]) -> Vec<[f32; 3]> {
    let Some(b) = data.get(record) else { return vec![] };
    use_nodes(data, b)
        .into_iter()
        .map(|(np, _, _)| {
            let d = rotate(rotation, np);
            [position[0] + d[0], position[1] + d[1], position[2] + d[2]]
        })
        .collect()
}

/// @fn F037744
///
/// Building vtable 0x470 (every furniture class's): the point someone at `me` makes for to use
/// a building. With fewer than two use nodes its +0x26c (F037851 sets it to the building's
/// position, then to its first use node's when it has one); else the use node nearest `me`
/// that is not reserved (+0x300, `reserved`: node indices), or the first when all are.
pub fn use_point(nodes: &[[f32; 3]], reserved: &[(u32, f64)], position: [f32; 3], me: [f32; 3]) -> [f32; 3] {
    if nodes.len() < 2 {
        return nodes.first().copied().unwrap_or(position);
    }
    let mut best = (0, f32::MAX);
    for (i, n) in nodes.iter().enumerate() {
        if reserved.iter().any(|r| r.0 == i as u32) {
            continue;
        }
        let d = (n[0] - me[0]).powi(2) + (n[1] - me[1]).powi(2) + (n[2] - me[2]).powi(2);
        if d < best.1 {
            best = (i, d);
        }
    }
    nodes[best.0]
}

/// @fn F037753
///
/// A building with two or more use nodes of which one is not reserved (F044546 asks before
/// marking one).
pub fn has_free_use_node(nodes: &[[f32; 3]], reserved: &[(u32, f64)]) -> bool {
    nodes.len() >= 2 && (0..nodes.len()).any(|i| !reserved.iter().any(|r| r.0 == i as u32))
}

/// @fn F037758
///
/// A use node one could not get to (F044546 with the mover's destination): the node nearest
/// `at`, if within 20 units (squared distance under 400, 0x1416abf04), reserved from game hour
/// `now` (the clock at 0x142134110, F040783).
pub fn reserve_use_node(nodes: &[[f32; 3]], reserved: &mut Vec<(u32, f64)>, at: [f32; 3], now: f64) {
    let mut best: Option<(u32, f32)> = None;
    for (i, n) in nodes.iter().enumerate() {
        let d = (n[0] - at[0]).powi(2) + (n[1] - at[1]).powi(2) + (n[2] - at[2]).powi(2);
        if d < 400.0 && best.is_none_or(|b| d < b.1) {
            best = Some((i as u32, d));
        }
    }
    if let Some((i, _)) = best {
        match reserved.iter_mut().find(|r| r.0 == i) {
            Some(r) => r.1 = now,
            None => reserved.push((i, now)),
        }
    }
}

/// @fn F037743
///
/// A reservation lapses half a game hour after it was made (0x1416e8e10, F044455): F037744 /
/// F037753 drop the first lapsed one (in the hash map's order) each time they are asked.
/// (stand-in) Here every lapsed one is dropped at each sim tick.
pub fn lapse_use_nodes(reserved: &mut Vec<(u32, f64)>, now: f64) {
    reserved.retain(|r| now <= r.1 + 0.5000000819563866);
}

/// The nodes of a zone's building placements, world placed: the building's own node instances
/// (scaled by its "scale", `local_nodes`) and those of its interior and exterior layouts (as the
/// layout has them, F037767).
pub fn nodes(data: &GameDataContainer, layouts: &Layouts, placements: &[Placement]) -> Vec<Node> {
    let mut out = vec![];
    for (pi, p) in placements.iter().enumerate() {
        let Some(b) = data.get(&p.building) else {
            continue;
        };
        let mut local = vec![];
        local_nodes(data, b, crate::building_scale(b), 0, &mut local);
        for (name, ext) in p.layouts() {
            for i in layouts.for_building_as(data, &p.building, name, ext) {
                if let Some(t) = data.get(&i.target).filter(|t| is_node(t)) {
                    local.push((
                        *t.ints.get("node type").unwrap_or(&NODE_GENERAL),
                        i.position,
                        i.rotation,
                    ));
                }
            }
        }
        let base = [
            p.position[0],
            p.world_y.unwrap_or(p.position[1]),
            p.position[2],
        ];
        for (kind, pos, rot) in local {
            let o = rotate(p.rotation, pos);
            out.push(Node {
                kind,
                position: [base[0] + o[0], base[1] + o[1], base[2] + o[2]],
                rotation: mul(p.rotation, rot),
                building: b.name.clone(),
                placement: pi,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quaternion_turns_a_quarter() {
        // 90 degrees about y: x -> -z
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let v = rotate([s, 0.0, s, 0.0], [1.0, 0.0, 0.0]);
        assert!((v[0]).abs() < 1e-5 && (v[2] + 1.0).abs() < 1e-5, "{v:?}");
    }
}
