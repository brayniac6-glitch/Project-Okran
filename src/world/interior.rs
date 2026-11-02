//! Building interiors and doors (port_map `ai`): which building a character stands inside, and
//! where a building's doors are.
//!
//! Spec: F037793 Building::setupInteriorMask (the "interior mask" BUILDING_PART's mesh, placed with
//! the building's position and orientation, becomes a trigger volume, type 0xd), Character vtable
//! +0x1d8 F039242 (the building the character is inside: RootObject +0x80, set by that volume).
//! Doors: a building's "doors" references are BUILDING records whose parts ("is door") are meshes
//! modelled in the building's own frame.
//!
//! The original tests the character's physics body against the volume; here the character's
//! position, a little above the ground, is tested against the mask mesh by ray parity.

use crate::Placement;
use crate::nodes::rotate;
use kenshi_data::{GameDataContainer, ItemType};
use kenshi_io::nxu::ShapeKind;
use kenshi_io::{ogre_mesh, resources::Resources};
use std::path::Path;

/// Height above the character's feet the inside test uses (units).
pub const TEST_HEIGHT: f32 = 10.0;

/// One building's interior volume, world placed (units).
#[derive(Debug, Clone)]
pub struct Interior {
    pub placement: usize,
    /// The mask's mesh, world placed (what the camera's cut-away draws).
    pub triangles: Vec<[[f32; 3]; 3]>,
    /// The bounds of the mesh and the trigger together.
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    /// The trigger (F037793): the mask part's "xml collision" shapes, world placed.
    pub trigger: Vec<Volume>,
}

/// A trigger shape, world placed (units).
#[derive(Debug, Clone)]
pub enum Volume {
    /// A box or a convex hull: the points with n . x <= d for each plane (n, d).
    Planes(Vec<([f32; 3], f32)>),
    /// The points within `r` of the segment `a` - `b` (a sphere when they are the same).
    Capsule { a: [f32; 3], b: [f32; 3], r: f32 },
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The least distance between segments `p0` - `p1` and `q0` - `q1`.
fn segment_distance(p0: [f32; 3], p1: [f32; 3], q0: [f32; 3], q1: [f32; 3]) -> f32 {
    let (d1, d2, r) = (sub3(p1, p0), sub3(q1, q0), sub3(p0, q0));
    let (a, e, f) = (dot3(d1, d1), dot3(d2, d2), dot3(d2, r));
    let (s, t) = if a <= 1e-9 && e <= 1e-9 {
        (0.0, 0.0)
    } else if a <= 1e-9 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot3(d1, r);
        if e <= 1e-9 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot3(d1, d2);
            let denom = a * e - b * b;
            let mut s = if denom > 1e-9 { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    let cp = [p0[0] + d1[0] * s, p0[1] + d1[1] * s, p0[2] + d1[2] * s];
    let cq = [q0[0] + d2[0] * t, q0[1] + d2[1] * t, q0[2] + d2[2] * t];
    dot3(sub3(cp, cq), sub3(cp, cq)).sqrt()
}

/// The faces' planes of the convex hull of `pts` (n . x <= d inside): each plane through three
/// of them with all the others on its inner side.
fn hull_planes(pts: &[[f32; 3]]) -> Vec<([f32; 3], f32)> {
    let n = pts.len();
    let mut out: Vec<([f32; 3], f32)> = Vec::new();
    let size = pts.iter().flat_map(|p| p.iter()).fold(1.0f32, |m, v| m.max(v.abs()));
    let eps = size * 1e-5;
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let nrm = cross3(sub3(pts[j], pts[i]), sub3(pts[k], pts[i]));
                let l = dot3(nrm, nrm).sqrt();
                if l < 1e-6 {
                    continue;
                }
                let nrm = nrm.map(|v| v / l);
                let d = dot3(nrm, pts[i]);
                let (mut above, mut below) = (false, false);
                for p in pts {
                    let s = dot3(nrm, *p) - d;
                    above |= s > eps;
                    below |= s < -eps;
                }
                let plane = match (above, below) {
                    (false, _) => (nrm, d),
                    (true, false) => (nrm.map(|v| -v), -d),
                    _ => continue,
                };
                if !out.iter().any(|(m, e)| dot3(*m, plane.0) > 0.9999 && (e - plane.1).abs() < eps * 10.0) {
                    out.push(plane);
                }
            }
        }
    }
    out
}

impl Volume {
    /// Whether the segment `a` - `b` meets it.
    pub fn meets(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        match self {
            Volume::Planes(planes) => {
                // the segment clipped by each plane
                let (mut t0, mut t1) = (0.0f32, 1.0f32);
                let d = sub3(b, a);
                for (n, e) in planes {
                    let (num, den) = (e - dot3(*n, a), dot3(*n, d));
                    if den.abs() < 1e-9 {
                        if num < 0.0 {
                            return false;
                        }
                    } else if den > 0.0 {
                        t1 = t1.min(num / den);
                    } else {
                        t0 = t0.max(num / den);
                    }
                    if t0 > t1 {
                        return false;
                    }
                }
                !planes.is_empty()
            }
            Volume::Capsule { a: p, b: q, r } => segment_distance(a, b, *p, *q) <= *r,
        }
    }

    /// Its bounds.
    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let mut grow = |c: [f32; 3], r: f32| {
            for k in 0..3 {
                lo[k] = lo[k].min(c[k] - r);
                hi[k] = hi[k].max(c[k] + r);
            }
        };
        match self {
            Volume::Capsule { a, b, r } => {
                grow(*a, *r);
                grow(*b, *r);
            }
            Volume::Planes(planes) => {
                // the hull's corners: each three planes' meeting point within all of them
                for x in 0..planes.len() {
                    for y in x + 1..planes.len() {
                        for z in y + 1..planes.len() {
                            let (n1, n2, n3) = (planes[x].0, planes[y].0, planes[z].0);
                            let det = dot3(n1, cross3(n2, n3));
                            if det.abs() < 1e-6 {
                                continue;
                            }
                            let (a, b, c) = (cross3(n2, n3), cross3(n3, n1), cross3(n1, n2));
                            let q: [f32; 3] = std::array::from_fn(|k| (planes[x].1 * a[k] + planes[y].1 * b[k] + planes[z].1 * c[k]) / det);
                            if planes.iter().all(|(n, e)| dot3(*n, q) <= e + 0.01) {
                                grow(q, 0.0);
                            }
                        }
                    }
                }
            }
        }
        (lo, hi)
    }
}

impl Interior {
    /// Whether a point lies inside the volume: a ray straight up crosses its surface an odd
    /// number of times.
    pub fn contains(&self, p: [f32; 3]) -> bool {
        if (0..3).any(|k| p[k] < self.lo[k] || p[k] > self.hi[k]) {
            return false;
        }
        let mut n = 0;
        for t in &self.triangles {
            if let Some(y) = up_hit(p, t)
                && y > p[1]
            {
                n += 1;
            }
        }
        n % 2 == 1
    }
}

impl Interior {
    /// Whether the trigger meets the upright stretch from `feet` to `height` above them.
    /// (stand-in) Without a trigger (none in the base game: every interior mask part has its
    /// "xml collision") the mask's mesh: its foot inside, or the mesh crossed within it.
    pub fn meets(&self, feet: [f32; 3], height: f32) -> bool {
        if feet[0] < self.lo[0] || feet[0] > self.hi[0] || feet[2] < self.lo[2] || feet[2] > self.hi[2] || feet[1] > self.hi[1] || feet[1] + height < self.lo[1] {
            return false;
        }
        if !self.trigger.is_empty() {
            let top = [feet[0], feet[1] + height, feet[2]];
            return self.trigger.iter().any(|v| v.meets(feet, top));
        }
        self.contains(feet) || self.triangles.iter().any(|t| up_hit(feet, t).is_some_and(|y| y >= feet[1] && y <= feet[1] + height))
    }
}

/// @fn F037793
///
/// A building's interior trigger: its first "interior mask" part's "xml collision", every
/// shape of it (a box or a convex hull as its planes, a capsule along its local Y, a sphere),
/// placed with the building's position, orientation and scale (the trigger's +0x28, +0x34,
/// +0x74). Shapes are in the file's frame turned Y-up (`kenshi_io::nxu`).
fn trigger(data: &GameDataContainer, res: &Resources, b: &kenshi_data::GameData, p: &Placement, scale: f32) -> Vec<Volume> {
    let Some((sid, _)) = b.refs("interior mask").first().cloned() else { return vec![] };
    let Some(path) = data.get(&sid).and_then(|r| r.files.get("xml collision")).filter(|f| !f.is_empty()).and_then(|f| res.path(f)) else {
        return vec![];
    };
    let base = base(p);
    let place = |v: [f32; 3]| {
        let r = rotate(p.rotation, v.map(|x| x * scale));
        [base[0] + r[0], base[1] + r[1], base[2] + r[2]]
    };
    let mut out = vec![];
    for sh in kenshi_io::nxu::read_triggers(&path).unwrap_or_default() {
        let at = |v: [f32; 3]| place(sh.pose.apply(v));
        match &sh.kind {
            ShapeKind::Box(h) => {
                let corners: Vec<[f32; 3]> = (0..8).map(|c| at([if c & 1 == 0 { -h[0] } else { h[0] }, if c & 2 == 0 { -h[1] } else { h[1] }, if c & 4 == 0 { -h[2] } else { h[2] }])).collect();
                out.push(Volume::Planes(hull_planes(&corners)));
            }
            ShapeKind::Convex(v) => {
                let pts: Vec<[f32; 3]> = v.iter().map(|q| at(*q)).collect();
                out.push(Volume::Planes(hull_planes(&pts)));
            }
            ShapeKind::Capsule { radius, height } => out.push(Volume::Capsule { a: at([0.0, -height * 0.5, 0.0]), b: at([0.0, height * 0.5, 0.0]), r: radius * scale }),
            ShapeKind::Sphere(r) => out.push(Volume::Capsule { a: at([0.0; 3]), b: at([0.0; 3]), r: r * scale }),
            ShapeKind::Mesh(..) => {}
        }
    }
    out
}

/// Where a vertical line through (p.x, p.z) meets the triangle (its height), if it does.
fn up_hit(p: [f32; 3], t: &[[f32; 3]; 3]) -> Option<f32> {
    let [a, b, c] = *t;
    let d = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
    if d.abs() < 1e-9 {
        return None;
    }
    let l1 = ((b[2] - c[2]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[2] - c[2])) / d;
    let l2 = ((c[2] - a[2]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[2] - c[2])) / d;
    let l3 = 1.0 - l1 - l2;
    // half-open on one side so a ray through a shared edge counts once
    if l1 < 0.0 || l2 < 0.0 || l3 <= 0.0 {
        return None;
    }
    Some(l1 * a[1] + l2 * b[1] + l3 * c[1])
}

fn base(p: &Placement) -> [f32; 3] {
    [
        p.position[0],
        p.world_y.unwrap_or(p.position[1]),
        p.position[2],
    ]
}

/// A part mesh's triangles world placed: each vertex times `scale` (its scene node's, F037846),
/// moved by `offset` (the part's offsets, already scaled), turned and moved with the placement.
fn triangles(path: &Path, p: &Placement, scale: f32, offset: [f32; 3]) -> Option<Vec<[[f32; 3]; 3]>> {
    let mesh = ogre_mesh::read(path).ok()?;
    let b = base(p);
    let mut out = vec![];
    for s in &mesh.submeshes {
        let geo = if s.use_shared {
            mesh.shared.as_ref()
        } else {
            s.geometry.as_ref()
        }?;
        let pos = geo.positions()?;
        let world: Vec<[f32; 3]> = pos
            .iter()
            .map(|v| {
                let r = rotate(p.rotation, [offset[0] + v[0] * scale, offset[1] + v[1] * scale, offset[2] + v[2] * scale]);
                [b[0] + r[0], b[1] + r[1], b[2] + r[2]]
            })
            .collect();
        for t in s.indices.as_chunks::<3>().0 {
            out.push([
                world[t[0] as usize],
                world[t[1] as usize],
                world[t[2] as usize],
            ]);
        }
    }
    Some(out)
}

fn part_file<'a>(data: &'a GameDataContainer, sid: &str) -> Option<&'a str> {
    let part = data.get(sid)?;
    part.files
        .get("phs or mesh")
        .map(|s| s.as_str())
        .filter(|s| s.to_lowercase().ends_with(".mesh"))
}

/// The interior volumes of a zone's placements (buildings with an "interior mask"): the mask's
/// mesh scaled by the building's "scale" (F037793 gives its trigger the building's scale).
pub fn interiors(
    data: &GameDataContainer,
    res: &Resources,
    placements: &[Placement],
) -> Vec<Interior> {
    let mut out = vec![];
    for (i, p) in placements.iter().enumerate() {
        let Some(b) = data.get(&p.building) else {
            continue;
        };
        let mut tris = vec![];
        let scale = crate::building_scale(b);
        for (sid, _) in b.refs("interior mask") {
            if let Some(path) = part_file(data, sid).and_then(|f| res.path(f))
                && let Some(t) = triangles(&path, p, scale, [0.0; 3])
            {
                tris.extend(t);
            }
        }
        let trigger = trigger(data, res, b, p, scale);
        if tris.is_empty() && trigger.is_empty() {
            continue;
        }
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let mut grow = |a: [f32; 3], b: [f32; 3]| {
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(b[k]);
            }
        };
        for t in &tris {
            for v in t {
                grow(*v, *v);
            }
        }
        for v in &trigger {
            let (a, b) = v.bounds();
            grow(a, b);
        }
        out.push(Interior {
            placement: i,
            triangles: tris,
            lo,
            hi,
            trigger,
        });
    }
    out
}

/// The building (placement index) a character standing at `feet` is inside (F039242's default:
/// RootObject +0x80, kept by the interior volumes, which Kenshi's physics sets when the
/// character's body meets one). (stand-in) The body is the upright stretch from the feet to
/// `TEST_HEIGHT` above them, so one standing on an upper floor level with the volume's top (a
/// TwoStorey's mask ends at its upper floor) is inside too.
pub fn building_at(interiors: &[Interior], feet: [f32; 3]) -> Option<usize> {
    interiors
        .iter()
        .find(|i| i.meets(feet, TEST_HEIGHT))
        .map(|i| i.placement)
}

/// A door of a placed building.
#[derive(Debug, Clone, PartialEq)]
pub struct Door {
    pub placement: usize,
    /// The BUILDING record whose door this is.
    pub building: String,
    /// That building is a wall gate ("is wall gate": a GatewayBuilding, type 7 at +0x198 from
    /// its constructor F037864).
    pub gateway: bool,
    /// Which of the building's doors (the state record's "locked{n}" index).
    pub index: usize,
    /// The door BUILDING record.
    pub record: String,
    /// The centre of the door's part meshes, world placed (units).
    pub position: [f32; 3],
    /// The door record's sliding (DoorStuff, F029394): "door move speed" (of its opening a
    /// second), "door move dist" (units), "door axis" (0, 1, 2: its collision box's x, y, z),
    /// "door comes out" (units it first moves out of its frame), "always locks".
    pub speed: f32,
    pub dist: f32,
    pub axis: i32,
    pub out: f32,
    pub always_locks: bool,
    /// Where it slides and comes out (unit vectors in the building's frame; F029383): its
    /// collision box's "door axis" column, and its thinnest other axis turned away from the
    /// building's origin toward the box.
    pub slide: [f32; 3],
    pub out_dir: [f32; 3],
    /// The door's opening as a line (units): its ends across the doorway (along the slide axis,
    /// as far as its meshes reach), and the heights it spans.
    pub ends: [[f32; 2]; 2],
    pub heights: [f32; 2],
    /// DoorStuff's frame (F029383): the centre of its collision box (+0x3b0), and the box's
    /// "door navmesh axis" column (world: the doorway's line; the door's outside point +0x3bc
    /// lies 15 units along it x up, the inside +0x3c8 15 back). Without a collision box Kenshi
    /// sets none (all 0).
    pub centre: [f32; 3],
    pub navmesh_axis: [f32; 3],
    /// The size of the door's bounds (DoorStuff vtable 0xf0, its Aabb at +0x27c), units:
    /// (assumption) its part meshes' world bounds, as placed shut.
    pub size: [f32; 3],
    /// Its navmesh painters' points (`door_painters`, F032531), world placed (units), one set
    /// a collision shape.
    pub painters: Vec<Vec<[f32; 3]>>,
}

/// @fn F032531
/// @fn F032515
///
/// A door's navmesh painters (NavMesh::getDoorPainters, as Kenshi makes a building's navmesh):
/// one a collision shape of the door's (a shape whose actor's owner is a door, +0x1a0), its
/// points (F032515) a box's 8 corners, a capsule's two rings of 16 (radius out, half its height
/// plus its radius up and down its Y), a convex or mesh shape's vertices (a sphere gives none, so
/// no painter). They are placed in the shape's global turn at its actor's place as set up
/// (DoorStuff +0x3a4, F029383: shut), after the shape's local pose again with its z lowered 5
/// units (0x141685340; the collision's z is up).
///
/// Here the actor's global pose is the building's place and turn after its file pose turned Y-up
/// (kenshi_io::nxu), the actor, its shapes and their places scaled by the building's scale
/// (F037846). (assumption) Every part's "xml collision" is the door's actor's, a part's offsets
/// left out as `door_frame`'s centre leaves them; (assumption) a capsule's rings at 16 even steps
/// round (the angle F032515 passes its cos / sin is not readable in the decomp).
fn door_painters(data: &GameDataContainer, res: &Resources, d: &kenshi_data::GameData, p: &Placement, scale: f32) -> Vec<Vec<[f32; 3]>> {
    use kenshi_io::nxu::Pose;
    let y_up = Pose { rows: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]], pos: [0.0; 3] };
    let turn = |q: &Pose| Pose { rows: q.rows, pos: [0.0; 3] };
    let b = base(p);
    let mut out = vec![];
    for (psid, _) in d.refs("parts") {
        let Some(path) = data
            .get(psid)
            .and_then(|part| part.files.get("xml collision").filter(|f| !f.is_empty()))
            .and_then(|f| res.path(f))
        else {
            continue;
        };
        let Ok(shapes) = kenshi_io::nxu::read_all_parts(&path) else { continue };
        for sh in shapes {
            let pts: Vec<[f32; 3]> = match &sh.kind {
                ShapeKind::Box(h) => (0..8)
                    .map(|i| {
                        let s = |bit: usize| if i & bit != 0 { 1.0 } else { -1.0 };
                        [s(1) * h[0], s(2) * h[1], s(4) * h[2]]
                    })
                    .collect(),
                ShapeKind::Capsule { radius, height } => {
                    let y = height * 0.5 + radius;
                    (0..16)
                        .flat_map(|i| {
                            let a = i as f32 * std::f32::consts::TAU / 16.0;
                            let (x, z) = (a.cos() * radius, a.sin() * radius);
                            [[x, -y, z], [x, y, z]]
                        })
                        .collect()
                }
                ShapeKind::Convex(v) | ShapeKind::Mesh(v, _) => v.clone(),
                ShapeKind::Sphere(_) => continue,
            };
            // the shape's global turn (the actor's, Y-up, then its own) at its actor's place
            let global = y_up.then(&turn(&sh.actor)).then(&turn(&sh.local));
            let at = y_up.apply(sh.actor.pos.map(|v| v * scale));
            let mut local = Pose { rows: sh.local.rows, pos: sh.local.pos.map(|v| v * scale) };
            local.pos[2] -= 5.0;
            let frame = Pose { rows: global.rows, pos: at }.then(&local);
            out.push(
                pts.iter()
                    .map(|v| {
                        let r = rotate(p.rotation, frame.apply(v.map(|x| x * scale)));
                        [b[0] + r[0], b[1] + r[1], b[2] + r[2]]
                    })
                    .collect(),
            );
        }
    }
    out
}

/// A door collision box's axis `k` in the building's frame: the collision is made Z-up, its
/// actors turned Y-up ((x, y, z) -> (x, z, -y), kenshi_io::nxu), so x stays x, y is -z and z up.
pub fn box_axis(k: i32) -> [f32; 3] {
    match k {
        1 => [0.0, 0.0, -1.0],
        2 => [0.0, 1.0, 0.0],
        _ => [1.0, 0.0, 0.0],
    }
}

/// @fn F029383
///
/// A door's slide and come-out directions and the axis its doorway spans (building frame), from
/// its first collision box (the door part's "xml collision"): the slide its "door axis" column
/// (the box's global orientation's), the way out the box's thinnest other axis, turned toward the
/// box from the door's actor (at the building's origin), the doorway its "door navmesh axis"
/// column. Without a box, the box axes as made (`box_axis`) and the thinner of the meshes'
/// other extents.
fn door_frame(data: &GameDataContainer, res: &Resources, d: &kenshi_data::GameData, extents: [f32; 3]) -> ([f32; 3], [f32; 3], [f32; 3], Option<([f32; 3], [f32; 3])>) {
    let axis = d.ints.get("door axis").copied().unwrap_or(0).clamp(0, 2);
    let nav = d.ints.get("door navmesh axis").copied().unwrap_or(0).clamp(0, 2);
    let collision = |all: bool| {
        d.refs("parts")
            .iter()
            .find_map(|(psid, _)| {
                let part = data.get(psid)?;
                let file = part.files.get("xml collision").filter(|f| !f.is_empty())?;
                let path = res.path(file)?;
                let read = if all { kenshi_io::nxu::read_all(&path) } else { kenshi_io::nxu::read(&path) };
                read.ok().filter(|v| !v.is_empty())
            })
            .unwrap_or_default()
    };
    let shapes: Vec<kenshi_io::nxu::Shape> = collision(false);
    // the door's first collision shape (its actor's first, whatever its kind, a moving actor's
    // too) gives its centre and its navmesh axis (F029383: vtable 0x88 / 0x90 of the actor's
    // first shape)
    let first = collision(true).first().map(|sh| sh.pose);
    let boxed = shapes.iter().find_map(|sh| match sh.kind {
        kenshi_io::nxu::ShapeKind::Box(dims) => Some((sh.pose, dims)),
        _ => None,
    });
    let frame = first.map(|p| ([p.rows[0][nav as usize], p.rows[1][nav as usize], p.rows[2][nav as usize]], p.pos));
    match boxed {
        Some((pose, dims)) => {
            let col = |k: usize| [pose.rows[0][k], pose.rows[1][k], pose.rows[2][k]];
            let a = axis as usize;
            let thin = (0..3).filter(|&k| k != a).min_by(|&x, &y| dims[x].total_cmp(&dims[y])).unwrap_or(0);
            let mut out = col(thin);
            if out[0] * pose.pos[0] + out[1] * pose.pos[1] + out[2] * pose.pos[2] < 0.0 {
                out = out.map(|v| -v);
            }
            (col(a), out, col(nav as usize), frame)
        }
        None => {
            let slide = box_axis(axis);
            let k = slide.iter().position(|v| v.abs() > 0.5).unwrap_or(0);
            let thin = (0..3).filter(|&j| j != k).min_by(|&x, &y| extents[x].total_cmp(&extents[y])).unwrap_or(2);
            let mut out = [0.0; 3];
            out[thin] = 1.0;
            (slide, out, box_axis(nav), frame)
        }
    }
}

/// The doors of a zone's placements. A ruin has none (F037851 makes a building's "doors" only
/// when it is not destroyed, +0x1a1). A door (DoorStuff, made at its building's place, F037851)
/// has its parts' offsets scaled by its own record's "scale" and its meshes and physics actor
/// by its building's (its +0x1a0 set: F037846 / F037849 take the scale of its vtable 0x3d0, the
/// building).
pub fn doors(data: &GameDataContainer, res: &Resources, placements: &[Placement]) -> Vec<Door> {
    let mut out = vec![];
    for (i, p) in placements.iter().enumerate() {
        if p.destroyed {
            continue;
        }
        let Some(b) = data.get(&p.building) else {
            continue;
        };
        let scale = crate::building_scale(b);
        for (n, (sid, _)) in b.refs("doors").iter().enumerate() {
            let Some(d) = data.get(sid) else { continue };
            let own = crate::building_scale(d);
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for (psid, _) in d.refs("parts") {
                if data
                    .get(psid)
                    .is_none_or(|r| r.item_type() != Some(ItemType::BuildingPart))
                {
                    continue;
                }
                let offset = data.get(psid).map_or([0.0; 3], |r| ["offset X", "offset Y", "offset Z"].map(|k| r.floats.get(k).copied().unwrap_or(0.0) * own));
                if let Some(path) = part_file(data, psid).and_then(|f| res.path(f))
                    && let Some(t) = triangles(&path, p, scale, offset)
                {
                    for v in t.iter().flatten() {
                        for k in 0..3 {
                            lo[k] = lo[k].min(v[k]);
                            hi[k] = hi[k].max(v[k]);
                        }
                    }
                }
            }
            if lo[0] > hi[0] {
                continue;
            }
            let [w, x, y, z] = p.rotation;
            // the door's extents along the building's axes (its meshes' world bounds turned back)
            let unrot = |v: [f32; 3]| {
                let (qx, qy, qz) = (-x, -y, -z);
                let t = [2.0 * (qy * v[2] - qz * v[1]), 2.0 * (qz * v[0] - qx * v[2]), 2.0 * (qx * v[1] - qy * v[0])];
                [v[0] + w * t[0] + (qy * t[2] - qz * t[1]), v[1] + w * t[1] + (qz * t[0] - qx * t[2]), v[2] + w * t[2] + (qx * t[1] - qy * t[0])]
            };
            let (mut llo, mut lhi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for c in 0..8 {
                let v = unrot([if c & 1 == 0 { lo[0] } else { hi[0] }, if c & 2 == 0 { lo[1] } else { hi[1] }, if c & 4 == 0 { lo[2] } else { hi[2] }]);
                for k in 0..3 {
                    llo[k] = llo[k].min(v[k]);
                    lhi[k] = lhi[k].max(v[k]);
                }
            }
            let (slide, out_dir, doorway, boxed) = door_frame(data, res, d, [lhi[0] - llo[0], lhi[1] - llo[1], lhi[2] - llo[2]]);
            // the doorway's line ("door navmesh axis") turned with the building, and how far the
            // door reaches along it
            let local = if doorway[1].abs() > 0.5 { [1.0, 0.0, 0.0] } else { doorway };
            let rot = |v: [f32; 3]| {
                // q v q*, q = (w, x, y, z)
                let (qx, qy, qz) = (x, y, z);
                let t = [2.0 * (qy * v[2] - qz * v[1]), 2.0 * (qz * v[0] - qx * v[2]), 2.0 * (qx * v[1] - qy * v[0])];
                [v[0] + w * t[0] + (qy * t[2] - qz * t[1]), v[1] + w * t[1] + (qz * t[0] - qx * t[2]), v[2] + w * t[2] + (qx * t[1] - qy * t[0])]
            };
            let dir = rot(local);
            let l = dir[0].hypot(dir[2]).max(1e-4);
            let dir = [dir[0] / l, dir[2] / l];
            let mid = [(lo[0] + hi[0]) * 0.5, (lo[2] + hi[2]) * 0.5];
            let reach = [[lo[0], lo[2]], [hi[0], lo[2]], [lo[0], hi[2]], [hi[0], hi[2]]]
                .iter()
                .map(|c| ((c[0] - mid[0]) * dir[0] + (c[1] - mid[1]) * dir[1]).abs())
                .fold(0.0f32, f32::max);
            out.push(Door {
                placement: i,
                building: p.building.clone(),
                gateway: data.get(&p.building).is_some_and(|b| b.bools.get("is wall gate").copied().unwrap_or(false)),
                index: n,
                record: sid.clone(),
                ends: [[mid[0] - dir[0] * reach, mid[1] - dir[1] * reach], [mid[0] + dir[0] * reach, mid[1] + dir[1] * reach]],
                heights: [lo[1], hi[1]],
                position: [(lo[0] + hi[0]) * 0.5, lo[1], (lo[2] + hi[2]) * 0.5],
                speed: d.floats.get("door move speed").copied().unwrap_or(0.5),
                dist: d.floats.get("door move dist").copied().unwrap_or(30.0),
                axis: d.ints.get("door axis").copied().unwrap_or(0),
                out: d.floats.get("door comes out").copied().unwrap_or(0.0),
                always_locks: d.bools.get("always locks").copied().unwrap_or(false),
                slide,
                out_dir,
                centre: boxed.map_or([0.0; 3], |(_, c)| {
                    let (r, b) = (rot(c.map(|v| v * scale)), base(p));
                    [r[0] + b[0], r[1] + b[1], r[2] + b[2]]
                }),
                navmesh_axis: boxed.map_or([0.0; 3], |(axis, _)| rot(axis)),
                size: [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]],
                painters: door_painters(data, res, d, p, scale),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_a_box() {
        // a closed unit box from (0,0,0) to (10,10,10), two triangles per face
        let v = |x: f32, y: f32, z: f32| [x, y, z];
        let quad = |a, b, c, d| [[a, b, c], [a, c, d]];
        let mut tris = vec![];
        for q in [
            quad(
                v(0., 0., 0.),
                v(10., 0., 0.),
                v(10., 0., 10.),
                v(0., 0., 10.),
            ),
            quad(
                v(0., 10., 0.),
                v(10., 10., 0.),
                v(10., 10., 10.),
                v(0., 10., 10.),
            ),
            quad(
                v(0., 0., 0.),
                v(0., 10., 0.),
                v(0., 10., 10.),
                v(0., 0., 10.),
            ),
            quad(
                v(10., 0., 0.),
                v(10., 10., 0.),
                v(10., 10., 10.),
                v(10., 0., 10.),
            ),
            quad(
                v(0., 0., 0.),
                v(10., 0., 0.),
                v(10., 10., 0.),
                v(0., 10., 0.),
            ),
            quad(
                v(0., 0., 10.),
                v(10., 0., 10.),
                v(10., 10., 10.),
                v(0., 10., 10.),
            ),
        ] {
            tris.extend(q);
        }
        let i = Interior {
            placement: 0,
            triangles: tris,
            lo: [0.0; 3],
            hi: [10.0; 3],
            trigger: vec![],
        };
        assert!(i.contains([5.0, 5.0, 5.0]));
        assert!(i.contains([2.5, 1.0, 7.5]));
        assert!(!i.contains([5.0, 11.0, 5.0]));
        assert!(!i.contains([12.0, 5.0, 5.0]));
    }
}
