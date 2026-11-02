//! Kenshi's terrain (Plugin_Terrain_x64.dll): one quadtree over the whole map, each node a patch
//! of 17 x 17 vertices, split where its error on screen is over the detail threshold and
//! geomorphed between levels; as the game sets it up (F046700): terrain scale 294912 x 9800,
//! the detail threshold from the options (F045916, [`Detail`]), patch size 16 (levels 4 to 10: the finest patch has the
//! heightmap's own spacing).
//!
//! Spec (the plugin): the node update (0x180003660), the error (0x180003b30: the viewport height
//! in pixels x the node's error / the distance from the camera, the camera's height taken 40% of
//! the way to the node's centre), the patch build (0x1800047a0: heights of the heightmap's samples,
//! Terrain::getHeight 0x180014430; each vertex's normal from its six neighbours; the morph targets
//! of the odd vertices the mean of their neighbours across; the node's error the larger of a tenth
//! of the vertex spacing and the largest morph), the split (0x180003e00) and the merge
//! (0x1800045b0); children unused for 500 updates are dropped.
//!
//! Neighbours (the plugin's node +0x30..+0x48, sides 0 west, 1 east, 2 north, 3 south: x low, x
//! high, z low, z high; the opposite side is side ^ 1): a node's children are linked to each
//! other and to the split neighbours' children when they are made (0x180003da0, the children on
//! a side 0x180003d40). Each node keeps the deepest level along each of its sides (+0xb9..+0xbc,
//! 0x1800043b0, kept up the parents on a split or merge). A split splits every neighbour (the
//! node's own, else its nearest parent's on that side) more than 2 levels coarser than the node
//! (0x1800042c0: level - 3 + 1, the tree's +0xf0 = log2(patch size) - 1); a node merges only
//! when no neighbour's facing side reaches 3 levels deeper than itself, and does not merge its
//! children (they keep their state for the next split).
//!
//! Materials (the plugin's updateMaterial 0x180013070, each update): a patch whose bounds are
//! within the material distance of the camera (setMaterialDistance stores it squared,
//! 0x180013c80; F046700 sets 30000) takes the game's material for it (the callback), the rest the
//! default material, "DistantTerrain" (F046700: setDefaultMaterialName).
//!
//! The geomorph runs on the GPU as in the plugin: a patch's meshes hold the morph targets and
//! the change to its own heights and normals, and the node's morph is the mesh tag (x 65535)
//! kenshi_terrain_vertex.wgsl and kenshi_terrain_prepass.wgsl apply; a morph change touches no
//! mesh.
//!
//! Patches are built on the plugin's worker thread (started by 0x180002360, its loop
//! 0x180002460): the game's thread asks for a patch or takes the asking back (0x1800032b0: a
//! queue under a lock); the worker moves the asks to its own list (a taken-back ask removed from
//! it, last moved into the gap), builds the newest (0x1800047a0 then 0x180005aa0, here the
//! patch's meshes too) and hands it back, else sleeps 10 ms. Each frame the game's thread takes
//! the built patches if the lock is free (0x180001920: else next frame), then updates the tree.
//! A node's state (+0x80): 0 drawn itself, 1 split (its children drawn), 2 split with children
//! still building (drawn itself until all four are ready, 0x1800035f0), 3 merged with its own
//! patch still building (its children drawn until it is). A split makes the children and asks
//! for theirs, taking back its own (0x180003e00); a merge without its patch asks for it
//! (0x1800045b0), the children waiting in states 2 or 3 taken back (0x180004700). A built patch
//! (0x180003350) puts a state 3 node to 0, and a parent in state 2 whose four children are ready
//! to 1. The root is built on the game's thread before the first update.
//!
//! (stand-in) Its patches are plain grids (one strip, 0x180005aa0: no stitching nor skirts, the
//! cracks between levels are left); here skirts hide them. Patch materials are the blend
//! cells' (one mesh per cell a patch covers), not a material per patch box (F051639).

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use kenshi_world::{Terrain, WORLD_SIZE};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Vertices per patch side (setPatchSize(16) + 1).
const VERTS: usize = 17;
/// setPatchSize: levels 4 .. 15 - log2(32) = 10.
const MIN_LEVEL: u8 = 4;
const MAX_LEVEL: u8 = 10;
/// The detail threshold the game gives the plugin (F045916 setDetailThreshold from the options,
/// settings.cfg): a = (1 - "terrain detail") x 30 + 5 the threshold (+0xf4), b = (1 - "terrain
/// distant") x 30 + 5, c = "terrain threshold" x 10 (+0xfc); the plugin keeps a / b (+0xf8).
/// The options' defaults: detail 1, distant 0, threshold 750.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    pub threshold: f32,
    pub ratio: f32,
    pub falloff: f32,
}

impl Detail {
    /// @fn F045916
    pub fn from_options(detail: f32, distant: f32, threshold: f32) -> Detail {
        let a = (1.0 - detail) * 30.0 + 5.0;
        let b = (1.0 - distant) * 30.0 + 5.0;
        Detail { threshold: a, ratio: a / b, falloff: threshold * 10.0 }
    }
}

impl Default for Detail {
    fn default() -> Self {
        Detail::from_options(1.0, 0.0, 750.0)
    }
}
/// F046700: setMaterialDistance(30000).
const MATERIAL_DISTANCE: f32 = 30000.0;
/// Children unused this many updates are dropped.
const KEEP_FRAMES: u32 = 500;
/// The tree's +0xf0 (setPatchSize: log2(16) - 1): the level gap its neighbours are kept within.
const MAX_GAP: u8 = 3;
/// The children on each side (0x180035ec0: side + k x 4).
const SIDE_CHILDREN: [usize; 8] = [0, 1, 0, 2, 2, 3, 1, 3];
/// Heightmap samples per blend cell and per colour tile.
const CELL_PX: u32 = 512;
const TILE_PX: u32 = kenshi_world::COLOUR_TILE_PX;

/// The node states (+0x80).
const DRAWN: u8 = 0;
const SPLIT: u8 = 1;
const SPLITTING: u8 = 2;
const MERGING: u8 = 3;

/// (testing) On each terrain patch mesh entity (the patches drawn counted for KENSHI_PROFILE).
#[derive(Component)]
pub struct TerrainPatch;

/// (colour tile, blend cell): what a terrain piece's material is chosen by.
type Piece = ((u32, u32), (u32, u32));

/// A built patch: per vertex (row-major, x fastest) the height, normal, morph height and normal.
struct PatchData {
    h: Vec<f32>,
    n: Vec<Vec3>,
    mh: Vec<f32>,
    mn: Vec<Vec3>,
}

/// An ask for a node's patch (the node's slot and its own id: a slot let go and made again is
/// another node), with what the build needs.
#[derive(Clone, Copy)]
struct Ask {
    slot: usize,
    uid: u64,
    x0: f32,
    z0: f32,
    size: f32,
    origin: Vec3,
}

/// A patch the worker built: its data, bounds, error and meshes.
struct Built {
    slot: usize,
    uid: u64,
    patch: PatchData,
    lo: f32,
    hi: f32,
    error: f32,
    meshes: Vec<(Piece, Mesh, Aabb)>,
}

/// The lists the game's thread and the worker share (the tree's +400 asks under +0x1f0, the built
/// patches +0x1c0 under +0x218, the worker running +0x188).
struct Queues {
    asks: Mutex<Vec<(Ask, bool)>>,
    done: Mutex<VecDeque<Built>>,
    running: AtomicBool,
}

/// @fn 0x180002460 (Plugin_Terrain)
///
/// The worker: the asks moved to its own list (an ask taken back removed from it, the last moved
/// into its place), the newest built and handed back, else a 10 ms sleep.
fn worker(mut terrain: Terrain, q: Arc<Queues>) {
    let samples = terrain.samples();
    let mut pending: Vec<Ask> = Vec::new();
    while q.running.load(Ordering::Relaxed) {
        for (ask, take_back) in q.asks.lock().expect("terrain asks").drain(..) {
            if !take_back {
                pending.push(ask);
            } else if let Some(k) = pending.iter().position(|p| p.uid == ask.uid) {
                pending.swap_remove(k);
            }
        }
        match pending.pop() {
            Some(a) => {
                let (patch, lo, hi, error) = build(&mut terrain, a.x0, a.z0, a.size);
                let meshes = meshes(a.x0, a.z0, a.size, &patch, samples, a.origin);
                q.done.lock().expect("terrain done").push_back(Built { slot: a.slot, uid: a.uid, patch, lo, hi, error, meshes });
            }
            None => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
}

struct Node {
    /// Its own id (slots are reused).
    uid: u64,
    level: u8,
    /// World x, z of its first corner, and its side.
    x0: f32,
    z0: f32,
    size: f32,
    parent: Option<usize>,
    children: Option<[usize; 4]>,
    /// +0x80: [`DRAWN`], [`SPLIT`], [`SPLITTING`], [`MERGING`].
    state: u8,
    patch: Option<PatchData>,
    /// +0x84: the node's error (world units).
    error: f32,
    /// Its bounds (world; +0x08, an Ogre box: none until built or grown by a child's).
    lo: Vec3,
    hi: Vec3,
    boxed: bool,
    /// +0x7c: how far toward its own heights (1) from its morph targets (0).
    morph: f32,
    /// The update it was last visited in (+0xc0).
    visited: u32,
    /// +0x30..+0x48: the neighbours west, east, north, south (same level or the nearest made).
    neighbours: [Option<usize>; 4],
    /// +0xb9..+0xbc: the deepest level along each side.
    edges: [u8; 4],
    /// Its built meshes and their bounds, waiting to be added to the assets the first time it
    /// is drawn, then their handles (kept while the node is).
    built: Vec<(Piece, Mesh, Aabb)>,
    handles: Vec<(Piece, Handle<Mesh>, Aabb)>,
    /// Its meshes in the scene (entity, piece) and the morph they were drawn with.
    drawn: Vec<(Entity, Piece)>,
    drawn_morph: f32,
    /// Drawn with the distant material.
    far: bool,
}

impl Node {
    /// Drawing its children (states 1 and 3), else itself.
    fn split(&self) -> bool {
        self.state & 1 != 0
    }
}

/// The terrain quadtree and what it has in the scene.
#[derive(Resource)]
pub struct LodTerrain {
    nodes: Vec<Option<Node>>,
    free: Vec<usize>,
    root: usize,
    /// The update count (+0x168).
    frame: u32,
    next_uid: u64,
    samples: u32,
    queues: Arc<Queues>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// The root's patch, built before the first update (its meshes need the origin).
    root_patch: Option<(PatchData, f32, f32, f32)>,
    /// Materials by (tile, cell).
    materials: std::collections::HashMap<Piece, Handle<crate::terrain_material::KenshiTerrainMaterial>>,
    /// Entities to despawn.
    dead: Vec<Entity>,
    /// "DistantTerrain".
    distant: Option<Handle<crate::terrain_material::KenshiTerrainMaterial>>,
    /// The detail threshold (setDetailThreshold).
    pub detail: Detail,
}

impl Drop for LodTerrain {
    fn drop(&mut self) {
        self.queues.running.store(false, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

impl LodTerrain {
    pub fn new(mut terrain: Terrain) -> LodTerrain {
        let samples = terrain.samples();
        let root_patch = Some(build(&mut terrain, -WORLD_SIZE / 2.0, -WORLD_SIZE / 2.0, WORLD_SIZE));
        let queues = Arc::new(Queues { asks: Mutex::new(Vec::new()), done: Mutex::new(VecDeque::new()), running: AtomicBool::new(true) });
        let q = queues.clone();
        let worker = std::thread::Builder::new()
            .name("terrain patches".into())
            .spawn(move || worker(terrain, q))
            .expect("terrain worker thread");
        let mut t = LodTerrain {
            nodes: Vec::new(),
            free: Vec::new(),
            root: 0,
            frame: 0,
            next_uid: 0,
            samples,
            queues,
            worker: Some(worker),
            root_patch,
            materials: Default::default(),
            dead: Vec::new(),
            distant: None,
            detail: Detail::default(),
        };
        t.root = t.add(0, -WORLD_SIZE / 2.0, -WORLD_SIZE / 2.0, WORLD_SIZE, None);
        t
    }

    /// @fn 0x180002930 (Plugin_Terrain)
    ///
    /// A node made: nothing built, its error 0 (it splits only once built).
    fn add(&mut self, level: u8, x0: f32, z0: f32, size: f32, parent: Option<usize>) -> usize {
        self.next_uid += 1;
        let n = Node {
            uid: self.next_uid,
            level,
            x0,
            z0,
            size,
            parent,
            children: None,
            state: DRAWN,
            patch: None,
            error: 0.0,
            lo: Vec3::new(x0, 0.0, z0),
            hi: Vec3::new(x0 + size, 0.0, z0 + size),
            boxed: false,
            morph: 1.0,
            visited: 0,
            neighbours: [None; 4],
            edges: [level; 4],
            built: Vec::new(),
            handles: Vec::new(),
            drawn: Vec::new(),
            drawn_morph: f32::NAN,
            far: false,
        };
        match self.free.pop() {
            Some(i) => {
                self.nodes[i] = Some(n);
                i
            }
            None => {
                self.nodes.push(Some(n));
                self.nodes.len() - 1
            }
        }
    }

    fn node(&self, i: usize) -> &Node {
        self.nodes[i].as_ref().expect("node")
    }

    fn node_mut(&mut self, i: usize) -> &mut Node {
        self.nodes[i].as_mut().expect("node")
    }

    /// @fn 0x1800032b0 (Plugin_Terrain)
    ///
    /// The node's patch asked for, or (`take_back`) the ask taken back.
    fn ask(&mut self, i: usize, take_back: bool, origin: Vec3) {
        let n = self.node(i);
        let a = Ask { slot: i, uid: n.uid, x0: n.x0, z0: n.z0, size: n.size, origin };
        self.queues.asks.lock().expect("terrain asks").push((a, take_back));
    }

    /// @fn 0x180002db0 (Plugin_Terrain)
    ///
    /// A node and its subtree let go (its neighbours' links to it cleared, its ask taken back; a
    /// patch the worker is building for it is dropped when it comes back).
    fn remove(&mut self, i: usize, origin: Vec3) {
        if self.nodes[i].is_none() {
            return;
        }
        self.ask(i, true, origin);
        let n = self.nodes[i].take().expect("node");
        for (side, nb) in n.neighbours.iter().enumerate() {
            if let Some(Some(m)) = nb.map(|j| self.nodes[j].as_mut())
                && m.neighbours[side ^ 1] == Some(i)
            {
                m.neighbours[side ^ 1] = None;
            }
        }
        self.dead.extend(n.drawn.iter().map(|(e, _)| *e));
        if let Some(c) = n.children {
            for k in c {
                self.remove(k, origin);
            }
        }
        self.free.push(i);
    }

    /// AxisAlignedBox::merge: node `a`'s bounds grown to take in node `b`'s (taken whole when `a`
    /// has none; nothing when `b` has none).
    fn grow(&mut self, a: usize, b: usize) {
        let n = self.node(b);
        if !n.boxed {
            return;
        }
        let (lo, hi) = (n.lo, n.hi);
        let m = self.node_mut(a);
        if m.boxed {
            m.lo = m.lo.min(lo);
            m.hi = m.hi.max(hi);
        } else {
            (m.lo, m.hi, m.boxed) = (lo, hi, true);
        }
    }

    /// @fn 0x180003b30 (Plugin_Terrain)
    ///
    /// A node's error on screen from `cam`, `k` the viewport's height in pixels.
    fn error(&self, i: usize, cam: Vec3, k: f32) -> f32 {
        let n = self.node(i);
        let centre_y = (n.lo.y + n.hi.y) * 0.5;
        let c = Vec3::new(cam.x, cam.y + (centre_y - cam.y) * 0.4, cam.z);
        let d = (c - c.clamp(n.lo, n.hi)).length().max(1.0);
        let mut e = k / d;
        // farther than the falloff distance the error falls toward a / b of itself, all the way
        // at twice it
        let det = self.detail;
        if det.ratio < 1.0 && det.falloff > 0.0 {
            let t = ((d - det.falloff) / det.falloff).clamp(0.0, 1.0);
            e *= t * det.ratio + (1.0 - t);
        }
        e * n.error
    }

    /// @fn 0x180003660 (Plugin_Terrain)
    fn update_node(&mut self, i: usize, cam: Vec3, k: f32, origin: Vec3) {
        let threshold = self.detail.threshold;
        let e = self.error(i, cam, k);
        let frame = self.frame;
        self.node_mut(i).visited = frame;
        let n = self.node(i);
        if !n.split() {
            let ep_raw = match n.parent {
                Some(p) => self.error(p, cam, k),
                None => e,
            };
            let ep = if ep_raw <= e { e * 1.001 } else { ep_raw };
            let mut morph = if e == ep { 1.0 } else { (threshold - ep) / (e - ep) };
            let level = n.level;
            if level < MIN_LEVEL {
                morph = 1.0;
            }
            if (level >= MIN_LEVEL && e <= threshold) || level >= MAX_LEVEL {
                // children unused for a while are let go (not while they build)
                if n.state != SPLITTING
                    && let Some(c) = n.children
                    && c.iter().all(|&j| self.node(j).visited + KEEP_FRAMES < frame)
                {
                    for j in c {
                        self.remove(j, origin);
                    }
                    self.node_mut(i).children = None;
                }
            } else {
                self.split(i, origin);
            }
            self.node_mut(i).morph = morph;
        } else {
            let children = n.children.expect("split node has children");
            for c in children {
                self.update_node(c, cam, k, origin);
            }
            let n = self.node_mut(i);
            n.morph = 1.0;
            if e < threshold && n.level > MIN_LEVEL {
                self.merge(i, origin);
            }
        }
    }

    /// @fn 0x180003da0 (Plugin_Terrain)
    ///
    /// `a`'s neighbour on `side` is `b`, and `b`'s on the opposite side `a`.
    fn link(&mut self, a: usize, b: usize, side: usize) {
        self.node_mut(a).neighbours[side] = Some(b);
        self.node_mut(b).neighbours[side ^ 1] = Some(a);
    }

    /// @fn 0x180003d40 (Plugin_Terrain)
    fn child_on(&self, i: usize, side: usize, k: usize) -> usize {
        self.node(i).children.expect("children")[SIDE_CHILDREN[side + k * 4]]
    }

    /// @fn 0x1800043b0 (Plugin_Terrain)
    ///
    /// The deepest level along each side: a split node's from its children on that side, a
    /// leaf its own level.
    fn update_edges(&mut self, i: usize) {
        let n = self.node(i);
        let edges = match n.children.filter(|_| n.split()) {
            Some(c) => {
                let e = |k: usize, side: usize| self.node(c[k]).edges[side];
                [e(0, 0).max(e(2, 0)), e(1, 1).max(e(3, 1)), e(0, 2).max(e(1, 2)), e(2, 3).max(e(3, 3))]
            }
            None => [n.level; 4],
        };
        self.node_mut(i).edges = edges;
    }

    /// The edges kept up from node `i` to the root.
    fn update_edges_up(&mut self, i: usize) {
        let mut at = Some(i);
        while let Some(j) = at {
            self.update_edges(j);
            at = self.node(j).parent;
        }
    }

    /// The edges kept up from node `i` to the root, and each one's bounds grown by `i`'s
    /// (0x180003e00).
    fn update_edges_and_bounds_up(&mut self, i: usize) {
        let mut at = Some(i);
        while let Some(j) = at {
            self.update_edges(j);
            self.grow(j, i);
            at = self.node(j).parent;
        }
    }

    /// @fn 0x180003e00 (Plugin_Terrain)
    ///
    /// A node with no children makes its four (linked to each other and to the split
    /// neighbours' children) and waits for them (state 2: its own ask taken back, theirs made, a
    /// parent waiting too drawn split now); with children it draws them (state 1). Then the
    /// neighbours too coarse are split; how many nodes split (0: it already was, or waits).
    fn split(&mut self, i: usize, origin: Vec3) -> u32 {
        let state = self.node(i).state;
        if state == SPLIT || state == SPLITTING {
            return 0;
        }
        let n = self.node(i);
        let (level, x0, z0, half) = (n.level + 1, n.x0, n.z0, n.size * 0.5);
        if n.children.is_none() {
            let mut c = [0; 4];
            for (q, slot) in c.iter_mut().enumerate() {
                let x = x0 + if q & 1 != 0 { half } else { 0.0 };
                let z = z0 + if q & 2 != 0 { half } else { 0.0 };
                *slot = self.add(level, x, z, half, Some(i));
            }
            self.node_mut(i).children = Some(c);
            self.link(c[0], c[1], 1);
            self.link(c[0], c[2], 3);
            self.link(c[3], c[1], 2);
            self.link(c[3], c[2], 0);
            for side in 0..4 {
                let Some(nb) = self.node(i).neighbours[side] else { continue };
                if self.node(nb).children.is_none() {
                    continue;
                }
                let opp = side ^ 1;
                for k in 0..2 {
                    let (a, b) = (self.child_on(i, side, k), self.child_on(nb, opp, k));
                    self.link(a, b, side);
                }
            }
            self.node_mut(i).state = SPLITTING;
        } else {
            self.node_mut(i).state = SPLIT;
        }
        self.update_edges_and_bounds_up(i);
        let count = self.enforce(i, origin);
        if self.node(i).state == SPLITTING {
            if let Some(p) = self.node(i).parent
                && self.node(p).state == SPLITTING
            {
                self.node_mut(p).state = SPLIT;
            }
            self.ask(i, true, origin);
            for c in self.node(i).children.expect("children") {
                self.ask(c, false, origin);
            }
        }
        count + 1
    }

    /// @fn 0x1800042c0 (Plugin_Terrain)
    ///
    /// Each neighbour (the node's own on a side, else its nearest parent's) coarser than
    /// level - 3 + 1 is split, the side tried again while that splits something.
    fn enforce(&mut self, i: usize, origin: Vec3) -> u32 {
        let need = self.node(i).level as i32 - MAX_GAP as i32 + 1;
        let mut count = 0;
        let mut side = 0;
        while side < 4 {
            let mut nb = None;
            let mut at = Some(i);
            while let Some(j) = at {
                if nb.is_some() {
                    break;
                }
                nb = self.node(j).neighbours[side];
                at = self.node(j).parent;
            }
            let mut did = 0;
            if let Some(nb) = nb
                && (self.node(nb).level as i32) < need
            {
                did = self.split(nb, origin);
                count += did;
            }
            if did == 0 {
                side += 1;
            }
        }
        count
    }

    /// @fn 0x1800045b0 (Plugin_Terrain)
    ///
    /// The node draws itself again (state 0; without its patch it asks for it and waits, state
    /// 3), unless a neighbour's facing side reaches 3 levels deeper; the children waiting are
    /// taken back (0x180004700), the rest keep their state. (The edges are kept up before it
    /// stops being split, as the plugin does.)
    fn merge(&mut self, i: usize, origin: Vec3) -> bool {
        let n = self.node(i);
        if n.state == DRAWN || n.state == MERGING {
            return false;
        }
        let limit = n.level as u32 + MAX_GAP as u32;
        for side in 0..4 {
            if let Some(nb) = n.neighbours[side]
                && self.node(nb).edges[side ^ 1] as u32 >= limit
            {
                return false;
            }
        }
        self.update_edges_up(i);
        if self.node(i).patch.is_none() {
            self.node_mut(i).state = MERGING;
            self.ask(i, false, origin);
        } else {
            self.node_mut(i).state = DRAWN;
        }
        self.take_back_waiting(i, origin);
        self.node_mut(i).morph = 1.0;
        true
    }

    /// @fn 0x180004700 (Plugin_Terrain)
    ///
    /// Down a merged node's subtree: a node waiting for its children (state 2) draws itself
    /// again, and each child waiting (state 2 or 3) has its ask taken back.
    fn take_back_waiting(&mut self, i: usize, origin: Vec3) {
        let Some(c) = self.node(i).children else { return };
        for k in c {
            if self.node(i).state == SPLITTING {
                self.node_mut(i).state = DRAWN;
            }
            self.take_back_waiting(k, origin);
            if self.node(k).state & 2 != 0 {
                self.ask(k, true, origin);
            }
        }
    }

    /// @fn 0x1800035f0 (Plugin_Terrain)
    ///
    /// Built, or all four children ready.
    fn ready(&self, i: usize) -> bool {
        let n = self.node(i);
        if n.patch.is_some() {
            return true;
        }
        match n.children {
            Some(c) => c.iter().all(|&k| self.ready(k)),
            None => false,
        }
    }

    /// @fn 0x180003350 (Plugin_Terrain)
    ///
    /// A patch back from the worker: the node's data, bounds and error (0x1800047a0 sets them);
    /// a node waiting for it (state 3) draws itself, its error raised to its children's; a
    /// parent waiting for its children (state 2) draws them once all four are ready; each
    /// parent up to the root has its error raised to the node's and its bounds grown by its.
    fn built(&mut self, b: Built) {
        if !self.nodes.get(b.slot).is_some_and(|n| n.as_ref().is_some_and(|n| n.uid == b.uid)) {
            return;
        }
        let i = b.slot;
        let n = self.node_mut(i);
        n.lo = Vec3::new(n.x0, b.lo, n.z0);
        n.hi = Vec3::new(n.x0 + n.size, b.hi, n.z0 + n.size);
        n.boxed = true;
        n.error = b.error;
        n.patch = Some(b.patch);
        n.built = b.meshes;
        n.handles.clear();
        n.drawn_morph = f32::NAN;
        if n.state == MERGING {
            n.state = DRAWN;
            if let Some(c) = self.node(i).children {
                for k in c {
                    let e = self.node(k).error;
                    let n = self.node_mut(i);
                    if n.error < e {
                        n.error = e;
                    }
                }
            }
        }
        if let Some(p) = self.node(i).parent
            && self.node(p).state == SPLITTING
            && self.node(p).children.expect("children").iter().all(|&k| self.ready(k))
        {
            self.node_mut(p).state = SPLIT;
        }
        let e = self.node(i).error;
        let mut at = self.node(i).parent;
        while let Some(a) = at {
            let m = self.node_mut(a);
            if m.error < e {
                m.error = e;
            }
            self.grow(a, i);
            at = self.node(a).parent;
        }
    }

    /// The frame (0x180001920): the patches the worker built taken (if its lock is free), the
    /// tree updated from the camera (`cam` a world position, `k` the viewport's height in
    /// pixels), then the drawn patches' meshes made or remade.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        cam: Vec3,
        k: f32,
        origin: Vec3,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<crate::terrain_material::KenshiTerrainMaterial>,
        look: &mut crate::terrain_material::TerrainLook,
        assets: &AssetServer,
    ) {
        let root = self.root;
        let mut prof = crate::prof::Marks::start();
        if let Some((patch, lo, hi, error)) = self.root_patch.take() {
            let n = self.node(root);
            let m = self::meshes(n.x0, n.z0, n.size, &patch, self.samples, origin);
            let uid = n.uid;
            self.built(Built { slot: root, uid, patch, lo, hi, error, meshes: m });
        }
        let done: Vec<Built> = match self.queues.done.try_lock() {
            Ok(mut d) => d.drain(..).collect(),
            Err(_) => Vec::new(),
        };
        crate::prof::add("terrain: patches built (count x 1s)", done.len() as f64);
        for b in done {
            self.built(b);
        }
        prof.mark("terrain: patches taken");
        self.update_node(root, cam, k, origin);
        prof.mark("terrain: node update");
        // the leaves drawn, the rest not
        let mut leaves = Vec::new();
        let mut stack = vec![root];
        let mut hidden = Vec::new();
        while let Some(i) = stack.pop() {
            let n = self.node(i);
            if n.split() {
                stack.extend(n.children.expect("children"));
                if !n.drawn.is_empty() {
                    hidden.push(i);
                }
            } else {
                leaves.push(i);
            }
            if let Some(c) = n.children
                && !n.split()
            {
                // children kept but not drawn
                let mut s = c.to_vec();
                while let Some(j) = s.pop() {
                    if !self.node(j).drawn.is_empty() {
                        hidden.push(j);
                    }
                    if let Some(cc) = self.node(j).children {
                        s.extend(cc);
                    }
                }
            }
        }
        for i in hidden {
            let n = self.nodes[i].as_mut().expect("node");
            self.dead.extend(n.drawn.drain(..).map(|(e, _)| e));
            n.drawn_morph = f32::NAN;
        }
        if self.distant.is_none() {
            self.distant = Some(materials.add(look.distant_material(assets, origin)));
        }
        for i in leaves {
            // not built yet: nothing drawn there
            if self.node(i).patch.is_none() {
                continue;
            }
            // updateMaterial: the squared distance from the camera to the patch's bounds against
            // the material distance squared
            let n = self.node(i);
            let far = (cam - cam.clamp(n.lo, n.hi)).length_squared() > MATERIAL_DISTANCE * MATERIAL_DISTANCE;
            if !n.drawn.is_empty() && n.far != far {
                for k in 0..self.node(i).drawn.len() {
                    let (e, (tile, cell)) = self.node(i).drawn[k];
                    let mat = if far {
                        self.distant.clone().expect("distant")
                    } else {
                        self.material(tile, cell, origin, materials, look, assets)
                    };
                    commands.entity(e).insert(MeshMaterial3d(mat));
                }
                self.node_mut(i).far = far;
            }
            // the plugin sets each drawn node's morph every update (0x180003660); a tag already
            // holding it is left as it is (the same draw)
            let morph = self.node(i).morph.clamp(0.0, 1.0);
            let n = self.node(i);
            if !n.drawn.is_empty() && n.drawn_morph == morph {
                continue;
            }
            prof.mark("terrain: leaves");
            let tag = (morph * 65535.0).round() as u32;
            let fresh = self.node(i).drawn.is_empty();
            if fresh {
                if self.node(i).handles.is_empty() {
                    let built = std::mem::take(&mut self.node_mut(i).built);
                    crate::prof::add("terrain: meshes built (count x 1s)", 1.0);
                    let handles = built.into_iter().map(|(p, m, b)| (p, meshes.add(m), b)).collect();
                    self.node_mut(i).handles = handles;
                }
                let mut drawn = Vec::new();
                for k in 0..self.node(i).handles.len() {
                    let ((tile, cell), h, aabb) = self.node(i).handles[k].clone();
                    let mat = if far {
                        self.distant.clone().expect("distant")
                    } else {
                        self.material(tile, cell, origin, materials, look, assets)
                    };
                    // render queue 25: in the water reflection; culled (the view's frustum, the
                    // shadow cascades', the reflection's) by bounds taking in both ends of the
                    // geomorph, as Ogre culls the plugin's patch by its node's box (0x1800047a0:
                    // its own heights; the morph targets lie between them). Every patch casts
                    // shadows: they are the renderables of one MovableObject, the plugin's
                    // Terrain (??_7Terrain@@6BMovableObject@Ogre@@@), with one shadow flag for
                    // them all: no rule by patch size. The flag is on: Ogre's ObjectData gives a
                    // new MovableObject msDefaultVisibilityFlags (OgreMain 0x1803d5fb0:
                    // 0xbfffffff, bit 31 LAYER_SHADOW_CASTER); initTerrain (F046700) sets the
                    // Terrain's visibility flags to 0x40, which keeps the reserved top three
                    // bits (setVisibilityFlags 0x18012fae0: & 0x1fffffff); the plugin imports no
                    // setCastShadows nor writes the flags itself, and none of the exe's 23
                    // setCastShadows calls is in the terrain's setup
                    let e = commands.spawn((Mesh3d(h), MeshMaterial3d(mat), bevy::mesh::MeshTag(tag), crate::reflection::reflected(), TerrainPatch, aabb, NoAutoAabb));
                    drawn.push((e.id(), (tile, cell)));
                }
                self.node_mut(i).drawn = drawn;
                self.node_mut(i).far = far;
            } else {
                for (e, _) in &self.node(i).drawn {
                    commands.entity(*e).insert(bevy::mesh::MeshTag(tag));
                }
            }
            self.node_mut(i).drawn_morph = morph;
            prof.mark("terrain: mesh rebuilds");
        }
        for e in self.dead.drain(..) {
            commands.entity(e).despawn();
        }
        if crate::prof::on() {
            let shown = self.nodes.iter().flatten().filter(|n| !n.drawn.is_empty()).count();
            crate::prof::add("terrain: patches shown (count x 1s)", shown as f64);
        }
        self.frame += 1;
    }

    fn material(
        &mut self,
        tile: (u32, u32),
        cell: (u32, u32),
        origin: Vec3,
        materials: &mut Assets<crate::terrain_material::KenshiTerrainMaterial>,
        look: &mut crate::terrain_material::TerrainLook,
        assets: &AssetServer,
    ) -> Handle<crate::terrain_material::KenshiTerrainMaterial> {
        self.materials
            .entry((tile, cell))
            .or_insert_with(|| materials.add(look.material(assets, tile, cell, origin)))
            .clone()
    }

    /// Terrain::getApproximateHeight (the plugin's 0x1800133f0, the walk 0x180007d50): within
    /// the map's square, down the split nodes to the one drawn there (child 1 at or past the
    /// first child's far x, 2 at or past its far z), then that node's patch vertex nearest the
    /// point (floor(f + 0.5) of 16 steps a side): its own height and normal (not the morph
    /// target's). None outside the map, or where that node has no patch yet (the plugin's -99).
    pub fn approximate_height(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let root = self.node(self.root);
        if x < root.x0 || x > root.x0 + root.size || z < root.z0 || z > root.z0 + root.size {
            return None;
        }
        let mut i = self.root;
        loop {
            let n = self.node(i);
            if n.split()
                && let Some(c) = n.children
            {
                let first = self.node(c[0]);
                let q = (x >= first.x0 + first.size) as usize | ((z >= first.z0 + first.size) as usize) << 1;
                i = c[q];
                continue;
            }
            let p = n.patch.as_ref()?;
            let steps = (VERTS - 1) as f32;
            // (the point is within the node: the index is 0 ..= 16 either way)
            let ix = ((x - n.x0) / n.size * steps + 0.5).floor() as usize;
            let iz = ((z - n.z0) / n.size * steps + 0.5).floor() as usize;
            let k = iz.min(VERTS - 1) * VERTS + ix.min(VERTS - 1);
            return Some((p.h[k], p.n[k]));
        }
    }

    /// Nodes held and drawn (for the log).
    pub fn stats(&self) -> (usize, usize) {
        let held = self.nodes.iter().filter(|n| n.is_some()).count();
        let drawn = self.nodes.iter().flatten().filter(|n| !n.drawn.is_empty()).count();
        (held, drawn)
    }
}

/// @fn 0x1800047a0 (Plugin_Terrain)
///
/// A node's patch: heights at the heightmap's samples, normals, morph targets, and its bounds'
/// low and high y and its error.
fn build(terrain: &mut Terrain, x0: f32, z0: f32, size: f32) -> (PatchData, f32, f32, f32) {
    let samples = terrain.samples();
    let step = ((samples - 1) as f32 / WORLD_SIZE * size / 16.0).round().max(1.0) as i64;
    let sx = ((x0 + WORLD_SIZE / 2.0) / WORLD_SIZE * (samples - 1) as f32).round() as i64;
    let sz = ((z0 + WORLD_SIZE / 2.0) / WORLD_SIZE * (samples - 1) as f32).round() as i64;
    let spacing = size / 16.0;
    // the patch with a ring round it (the normals' neighbours), clamped to the map
    let side = VERTS as i64 + 2;
    // (the root's grid is wider than the map: its first sample 0)
    let first = |s: i64| (s - step).min(samples as i64 - 1 - (side - 1) * step).max(0);
    let (fx, fz) = (first(sx), first(sz));
    let grid = terrain.patch(fx as u32, fz as u32, side as u32, side as u32, step as u32).ok();
    let height = |gx: i64, gz: i64| -> f32 {
        // sample (gx, gz) of the patch's own grid (-1 ..= 17)
        let Some(g) = &grid else { return 0.0 };
        let ax = (sx + gx * step - fx) / step;
        let az = (sz + gz * step - fz) / step;
        g.at(ax.clamp(0, side - 1) as u32, az.clamp(0, side - 1) as u32)
    };
    let v = VERTS;
    let mut h = vec![0.0f32; v * v];
    for z in 0..v {
        for x in 0..v {
            h[z * v + x] = height(x as i64, z as i64);
        }
    }
    // normals: the six neighbours (0,-1) (1,-1) (1,0) (0,1) (-1,1) (-1,0)
    const ROUND: [(i64, i64); 6] = [(0, -1), (1, -1), (1, 0), (0, 1), (-1, 1), (-1, 0)];
    let mut nrm = vec![Vec3::Y; v * v];
    for z in 0..v as i64 {
        for x in 0..v as i64 {
            let h0 = h[z as usize * v + x as usize];
            let r: Vec<Vec3> = ROUND
                .iter()
                .map(|&(dx, dz)| Vec3::new(dx as f32 * spacing, height(x + dx, z + dz) - h0, dz as f32 * spacing))
                .collect();
            let mut s = Vec3::ZERO;
            for k in 0..6 {
                s += r[k].cross(r[(k + 1) % 6]);
            }
            nrm[z as usize * v + x as usize] = -s.normalize_or(Vec3::NEG_Y);
        }
    }
    // morph targets: odd vertices the mean of their neighbours across
    let mut mh = h.clone();
    let mut mn = nrm.clone();
    let mut error = spacing * 0.1;
    for z in 0..v {
        for x in 0..v {
            let (a, b) = match (x & 1, z & 1) {
                (1, 1) => ((x - 1, z - 1), (x + 1, z + 1)),
                (1, 0) => ((x - 1, z), (x + 1, z)),
                (0, 1) => ((x, z - 1), (x, z + 1)),
                _ => continue,
            };
            let (ia, ib) = (a.1 * v + a.0, b.1 * v + b.0);
            let k = z * v + x;
            mn[k] = (nrm[ia] + nrm[ib]).normalize_or(Vec3::Y);
            mh[k] = (h[ia] + h[ib]) * 0.5;
            error = error.max((mh[k] - h[k]).abs());
        }
    }
    let (lo, hi) = h.iter().fold((f32::MAX, f32::MIN), |(l, u), &y| (l.min(y), u.max(y)));
    (PatchData { h, n: nrm, mh, mn }, lo, hi, error)
}

/// A node's meshes, one per colour tile and blend cell it covers: positions relative to
/// `origin` at the morph targets' heights and normals, the change to its own in UV_1.x and the
/// colour (the geomorph the vertex shaders apply), UVs into the colour tile, a skirt round the
/// rim; and each mesh's bounds, its vertices at both ends of the geomorph (the morph targets and
/// its own heights).
fn meshes(x0: f32, z0: f32, size: f32, p: &PatchData, samples: u32, origin: Vec3) -> Vec<(Piece, Mesh, Aabb)> {
    let v = VERTS;
    let spacing = size / 16.0;
    let samples = samples as f32 - 1.0;
    let skirt = spacing * 4.0;
    let sample_of = |w: f32| (w + WORLD_SIZE / 2.0) / WORLD_SIZE * samples;
    let pos = |x: usize, z: usize| -> (Vec3, Vec3, f32, Vec3) {
        let k = z * v + x;
        (Vec3::new(x0 + x as f32 * spacing, p.mh[k], z0 + z as f32 * spacing), p.mn[k], p.h[k] - p.mh[k], p.n[k] - p.mn[k])
    };
    let mut by: std::collections::BTreeMap<Piece, Vec<(usize, usize)>> = Default::default();
    for z in 0..v - 1 {
        for x in 0..v - 1 {
            let c = sample_of(x0 + x as f32 * spacing).max(0.0) as u32;
            let r = sample_of(z0 + z as f32 * spacing).max(0.0) as u32;
            let tile = ((c / TILE_PX).min(7), (r / TILE_PX).min(7));
            let cell = (c / CELL_PX, r / CELL_PX);
            by.entry((tile, cell)).or_default().push((x, z));
        }
    }
    let mut out = Vec::new();
    for ((tile, cell), quads) in by {
        let (mut tp, mut tn, mut tuv, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut tdy, mut tdn): (Vec<[f32; 2]>, Vec<[f32; 4]>) = (Vec::new(), Vec::new());
        let mut remap: std::collections::HashMap<usize, u32> = Default::default();
        let uv = |w: Vec3| {
            [
                (sample_of(w.x) - (tile.0 * TILE_PX) as f32) / TILE_PX as f32,
                (sample_of(w.z) - (tile.1 * TILE_PX) as f32) / TILE_PX as f32,
            ]
        };
        let mut vert = |x: usize, z: usize, tp: &mut Vec<[f32; 3]>, tn: &mut Vec<[f32; 3]>, tuv: &mut Vec<[f32; 2]>, tdy: &mut Vec<[f32; 2]>, tdn: &mut Vec<[f32; 4]>| {
            *remap.entry(z * v + x).or_insert_with(|| {
                let (w, nn, dy, dn) = pos(x, z);
                tp.push((w - origin).to_array());
                tn.push(nn.to_array());
                tuv.push(uv(w));
                tdy.push([dy, 0.0]);
                tdn.push([dn.x, dn.y, dn.z, 0.0]);
                (tp.len() - 1) as u32
            })
        };
        for &(x, z) in &quads {
            let a = vert(x, z, &mut tp, &mut tn, &mut tuv, &mut tdy, &mut tdn);
            let b = vert(x + 1, z, &mut tp, &mut tn, &mut tuv, &mut tdy, &mut tdn);
            let c = vert(x, z + 1, &mut tp, &mut tn, &mut tuv, &mut tdy, &mut tdn);
            let d = vert(x + 1, z + 1, &mut tp, &mut tn, &mut tuv, &mut tdy, &mut tdn);
            idx.extend([a, c, b, b, c, d]);
            // the skirt's own vertices, their UVs flagged (-1 - uv: kenshi_terrain.wgsl leaves
            // the skirts out of the water reflection, Kenshi has none)
            let mut hang = |u: u32, w: u32| {
                let base = tp.len() as u32;
                for drop in [0.0, skirt] {
                    for k in [u, w] {
                        let q = tp[k as usize];
                        let t = tuv[k as usize];
                        tp.push([q[0], q[1] - drop, q[2]]);
                        tn.push(tn[k as usize]);
                        tuv.push([-1.0 - t[0], -1.0 - t[1]]);
                        tdy.push(tdy[k as usize]);
                        tdn.push(tdn[k as usize]);
                    }
                }
                let (t0, t1, b0, b1) = (base, base + 1, base + 2, base + 3);
                idx.extend([t0, t1, b0, b0, t1, b1, t0, b0, t1, t1, b0, b1]);
            };
            if z == 0 {
                hang(a, b);
            }
            if z == v - 2 {
                hang(c, d);
            }
            if x == 0 {
                hang(a, c);
            }
            if x == v - 2 {
                hang(b, d);
            }
        }
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for (q, dy) in tp.iter().zip(&tdy) {
            let q = Vec3::from(*q);
            let own = q + Vec3::Y * dy[0];
            lo = lo.min(q).min(own);
            hi = hi.max(q).max(own);
        }
        let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        m.insert_attribute(Mesh::ATTRIBUTE_POSITION, tp);
        m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, tn);
        m.insert_attribute(Mesh::ATTRIBUTE_UV_0, tuv);
        m.insert_attribute(Mesh::ATTRIBUTE_UV_1, tdy);
        m.insert_attribute(Mesh::ATTRIBUTE_COLOR, tdn);
        m.insert_indices(Indices::U32(idx));
        out.push(((tile, cell), m, Aabb::from_min_max(lo, hi)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::primitives::MeshAabb;

    /// A patch flat at its morph targets with one odd vertex 50 up at its own height: the mesh's
    /// own bounds (its positions are the morph targets) miss the peak drawn at morph 1, the
    /// patch's bounds take it in.
    #[test]
    fn bounds_cover_both_ends_of_the_geomorph() {
        let v = VERTS;
        let mut h = vec![0.0; v * v];
        h[v + 1] = 50.0;
        let p = PatchData { h, n: vec![Vec3::Y; v * v], mh: vec![0.0; v * v], mn: vec![Vec3::Y; v * v] };
        let pieces = meshes(0.0, 0.0, 64.0, &p, 4097, Vec3::ZERO);
        let (mesh_top, bounds_top) = pieces.iter().fold((f32::MIN, f32::MIN), |(a, b), (_, m, bb)| {
            (a.max(m.compute_aabb().expect("aabb").max().y), b.max(bb.max().y))
        });
        assert_eq!(mesh_top, 0.0);
        assert_eq!(bounds_top, 50.0);
        // the skirts hang below either end
        let bottom = pieces.iter().map(|(_, _, bb)| bb.min().y).fold(f32::MAX, f32::min);
        assert_eq!(bottom, -64.0 / 16.0 * 4.0);
    }
}
