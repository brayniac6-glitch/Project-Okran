//! The gate codes in the simulation (kenshi_world::gates): the doors gathered as gates
//! (F030340), the codes worked out whenever the navmesh changes (F030360, Kenshi's navmesh
//! thread) and handed out (F030361: each door its two sides', each building and character the
//! code where it stands), each door's opening, shutting and locking passed on to the pairs
//! (F030352), and the code a character stands in (F044467) and finds another in (F044464), which
//! the aggression flag's nav-area test reads (F038557).

use crate::sim::{DOOR_OPEN, Sim};
use kenshi_world::gates::{Gate, PAIR_LOCKED, PAIR_OPEN, PAIR_SHUT};
use kenshi_world::navmesh::METRES;

/// How far each door point is set from the door's centre along its navmesh axis (units,
/// F029383's 15.0 at 0x14168a258), and the least the inside and outside lie behind and in front
/// of it once dropped (10 units, when nearer than -5 and 5).
const DOOR_SIDE: f32 = 15.0;
const DOOR_SIDE_MIN: f32 = 10.0;

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|v| v * k)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Sim {
    /// @fn F030363
    ///
    /// Door `d`'s gate state: 1 when broken (+0x3ec) or open (+0x380 1), 3 when its lock is on
    /// and of some level (+0x370: its +0x20 set, F029312 not broken, its level above 0), else 2.
    pub fn door_gate_state(&self, d: usize) -> u8 {
        let s = &self.door_states[d];
        if s.broken || s.phase == DOOR_OPEN {
            PAIR_OPEN
        } else if s.locked && s.level >= 1 {
            PAIR_LOCKED
        } else {
            PAIR_SHUT
        }
    }

    /// @fn F029383
    ///
    /// Door `d`'s inside (+0x3c8) and outside (+0x3bc) points (units): 15 units back and forth
    /// from its centre along its navmesh axis x up, each dropped to the floor under it (masks
    /// 0x200 / 0x204), then the inside set at least 10 units behind the centre and the outside 10
    /// in front of it along the axis x the building's up. (stand-in for Kenshi's raycast
    /// against the ground's and buildings' collision, which the headless simulation lacks: the
    /// navmesh's floors met by a ray straight down within 500 m, else the terrain.)
    fn door_sides(&mut self, d: usize) -> ([f32; 3], [f32; 3]) {
        let (c, axis, placement) = {
            let door = &self.door_states[d].door;
            (door.centre, door.navmesh_axis, door.placement)
        };
        let n = cross(axis, [0.0, 1.0, 0.0]);
        let inside = self.drop_to_floor(sub(c, scale(n, DOOR_SIDE)));
        let outside = self.drop_to_floor(add(c, scale(n, DOOR_SIDE)));
        let (mut inside, mut outside) = (inside, outside);
        // the axis x the building's up (its quaternion's y axis)
        let [w, x, y, z] = self.placed.get(placement).map_or([1.0, 0.0, 0.0, 0.0], |p| p.rotation);
        let up = [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)];
        let side = cross(axis, up);
        let (a, b) = (dot(sub(inside, c), side), dot(sub(outside, c), side));
        if -5.0 < a {
            inside = sub(inside, scale(side, a + DOOR_SIDE_MIN));
        }
        if b < 5.0 {
            outside = add(outside, scale(side, DOOR_SIDE_MIN - b));
        }
        (inside, outside)
    }

    /// A point (units) dropped straight down to the floor under it: the navmesh's within 500 m,
    /// else the terrain (part of `door_sides`' stand-in).
    fn drop_to_floor(&mut self, p: [f32; 3]) -> [f32; 3] {
        let at = p.map(|v| v * METRES);
        if let Some((q, _)) = self.nav.raycast(at, [0.0, -1.0, 0.0], 500.0, &|_| true) {
            return q.map(|v| v / METRES);
        }
        match self.terrain.height_at(p[0], p[2]) {
            Ok(g) if g < p[1] => [p[0], g, p[2]],
            _ => p,
        }
    }

    /// @fn F030340
    ///
    /// The gates: every door (not gone) with points half a door-depth past each side (metres),
    /// its two codes as they stand and its state.
    fn gather_gates(&mut self) -> Vec<Gate> {
        (0..self.door_states.len())
            .filter(|&d| !self.door_states[d].gone)
            .collect::<Vec<_>>()
            .into_iter()
            .map(|d| {
                let (i, o) = self.door_sides(d);
                if self.door_points.len() < self.door_states.len() {
                    self.door_points.resize(self.door_states.len(), None);
                }
                if self.doorways_on_navmesh {
                    self.door_points[d] = Some((i, o));
                }
                let inner = add(i, scale(sub(i, o), 0.5)).map(|v| v * METRES);
                let outer = add(o, scale(sub(o, i), 0.5)).map(|v| v * METRES);
                let (outside, inside) = self.door_codes.get(d).copied().unwrap_or((-1, 0xffff));
                Gate { door: d, inner, outer, inside, outside, state: self.door_gate_state(d) }
            })
            .collect()
    }

    /// The gate codes kept up: worked out afresh when the navmesh has changed since they last
    /// were (F032235 runs the gates' pass after its sections change, F030360, and the main thread
    /// hands the codes out, F030361), else each door whose state changed passed on (F030352).
    pub fn gate_codes_tick(&mut self) {
        // a new door (a player's building built, F037815 with its navmesh made) is gathered
        // with the pass that follows its navmesh
        let new_doors = self.door_codes.len() < self.door_states.len();
        if new_doors {
            self.door_codes.resize(self.door_states.len(), (-1, 0xffff));
            self.gate_states.resize(self.door_states.len(), 0);
        }
        if self.nav.generation() != self.gate_generation || new_doors {
            self.update_gate_codes();
            return;
        }
        for d in 0..self.door_states.len() {
            let now = self.door_gate_state(d);
            if self.gate_states[d] == now {
                continue;
            }
            self.gate_states[d] = now;
            let (outside, inside) = self.door_codes[d];
            let codes = &self.door_codes;
            let states = &self.gate_states;
            self.gate_codes.door_changed(outside, inside, now, &|g| codes.get(g).map(|&(o, i)| (o, i, states[g])));
        }
    }

    /// @fn F030361
    ///
    /// The gates' pass run (F030360, the agent width the race "17-gamedata.quack"'s "pathfind
    /// footprint radius" x 0.2 the first time) and its codes handed out: each door its inside's
    /// (+0x378) and its building's outside's; every building the code where it stands (F032176,
    /// none kept as it was); every character likewise (F030357).
    pub fn update_gate_codes(&mut self) {
        if self.gate_codes.width == 0.0 {
            let r = self.data.get("17-gamedata.quack").and_then(|r| r.floats.get("pathfind footprint radius").copied()).unwrap_or(0.0);
            self.gate_codes.width = r * 0.2;
        }
        let started = std::time::Instant::now();
        let mut gates = self.gather_gates();
        let debug = std::env::var("KENSHI_GATE_DEBUG").is_ok();
        let mut log = |s: String| {
            if debug {
                eprintln!("{s}");
            }
        };
        let mut codes = std::mem::take(&mut self.gate_codes);
        codes.update(&mut self.nav, &mut gates, &mut log);
        self.gate_codes = codes;
        for g in &gates {
            self.door_codes[g.door] = (g.outside, g.inside);
            self.gate_states[g.door] = g.state;
        }
        if self.building_codes.len() < self.placed_at.len() {
            self.building_codes.resize(self.placed_at.len(), -1);
        }
        for b in 0..self.placed_at.len() {
            let c = self.nav.code_at(self.placed_at[b].map(|v| v * METRES));
            if c != -1 {
                self.building_codes[b] = c;
            }
        }
        self.turret_codes();
        for i in 0..self.folk.len() {
            let c = self.nav.code_at(self.folk[i].mover.position);
            self.folk[i].area = c;
        }
        self.object_codes();
        self.gate_generation = self.nav.generation();
        if debug {
            for g in &gates {
                let d = &self.door_states[g.door];
                eprintln!(
                    "gate door {} inside {} outside {} state {} ({} #{} player {:?}) centre {:?} inner {:?} {:?} outer {:?} {:?}",
                    g.door,
                    g.inside,
                    g.outside,
                    g.state,
                    d.door.building,
                    d.door.index,
                    d.player_building,
                    (d.door.centre.map(|v| v as i32), d.door.position.map(|v| v as i32), self.placed_at.get(d.door.placement).map(|q| q.map(|v| v as i32))),
                    g.inner.map(|v| (v * 10.0) as i32),
                    self.nav.vertical_face(g.inner, 500.0).map(|(f, y)| (f, (y * 10.0) as i32)),
                    g.outer.map(|v| (v * 10.0) as i32),
                    self.nav.vertical_face(g.outer, 500.0).map(|(f, y)| (f, (y * 10.0) as i32))
                );
            }
            eprintln!("Gates - {} gates, {:.0} ms", gates.len(), started.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// @fn F029316
    ///
    /// TurretBuilding's gate code (vtable 0x118): a turret mounted (+0x478, its zone state's
    /// "mounted" handle, F029404) on a building (the hand's type 0) that is no wall (vtable
    /// 0x2c8: WallBuilding's own, "links together" here) takes that building's code (its vtable
    /// 0x118) and keeps it as its own (+0xa0); else its parent's (+0x80) or its own. Here every
    /// code F030361 hands out is set, so the mounted building's is taken as the codes are.
    fn turret_codes(&mut self) {
        for b in 0..self.placed.len().min(self.building_codes.len()) {
            let Some(h) = self.placed[b].mounted else { continue };
            let Some(m) = self.placed.iter().position(|q| q.handle == Some(h)) else { continue };
            let wall = self.data.get(&self.placed[m].building).is_some_and(|r| r.bools.get("links together").copied().unwrap_or(false));
            if !wall {
                self.building_codes[b] = self.building_codes[m];
            }
        }
    }

    /// The codes F030361 hands every other building (F032176: where it stands), as the door
    /// chains read them (crate::door_chains): each placement's gateway and wall kind and code,
    /// the player's buildings', each piece of furniture's and container's (with the interior
    /// holding it, F037671), and each town's (Town vtable 0x118).
    fn object_codes(&mut self) {
        let flag = |data: &kenshi_data::GameDataContainer, rec: &str, k: &str| data.get(rec).is_some_and(|r| r.bools.get(k).copied().unwrap_or(false));
        let n = self.placed.len();
        let mut f = std::mem::take(&mut self.door_facts);
        f.gateway = (0..n).map(|k| flag(&self.data, &self.placed[k].building, "is wall gate")).collect();
        f.wall = (0..n).map(|k| flag(&self.data, &self.placed[k].building, "links together")).collect();
        f.building_codes = self.building_codes.clone();
        let m = self.buildings.len();
        f.player_gateway = (0..m).map(|b| flag(&self.data, &self.buildings[b].record, "is wall gate")).collect();
        f.player_wall = (0..m).map(|b| flag(&self.data, &self.buildings[b].record, "links together")).collect();
        f.player_codes = (0..m).map(|b| self.nav.code_at(self.buildings[b].at.map(|v| v * METRES))).collect();
        f.player_town = (0..m).map(|b| kenshi_world::town::current_town(&self.towns, self.buildings[b].at, None)).collect();
        // (assumption) a building of the player's is down (+0x1a1) only once it is taken away
        f.player_down = vec![false; m];
        f.player_at = self.buildings.iter().map(|b| b.at).collect();
        let interior_of = |inner: &[kenshi_world::interior::Interior], p: [f32; 3]| inner.iter().find(|v| v.contains(p)).map(|v| v.placement);
        // F038479: a building with a parent (+0x80: the building whose layout holds it) has its
        // parent's code; F030361 codes only the buildings at the top of that chain, by where
        // they stand. A piece of furniture or a container is its placement's part (or the
        // placement itself, when placed on its own); (stand-in) a placement's code where it
        // stands, none (-1) as it was
        let code = |placement: usize, p: [f32; 3]| match self.building_codes.get(placement).copied() {
            Some(c) if c != -1 => c,
            _ => self.nav.code_at(p.map(|v| v * METRES)),
        };
        f.furn_bld = self.furn.iter().map(|q| interior_of(&self.inner, q.position)).collect();
        f.furn_codes = self.furn.iter().map(|q| code(q.placement, q.position)).collect();
        // a town node's parent (+0x80) is the placement whose layout holds it
        f.node_bld = self.general.iter().map(|n| n.placement).collect();
        f.node_codes = self.general.iter().map(|n| code(n.placement, n.position)).collect();
        f.stores = self
            .boxes
            .iter()
            .enumerate()
            .map(|(k, b)| {
                let inside = interior_of(&self.inner, b.at.position);
                (crate::loot::BOX_OWNER + k, (inside, code(b.at.placement, b.at.position)))
            })
            .collect();
        f.town_codes = self.towns.iter().map(|t| self.nav.code_at(t.position.map(|v| v * METRES))).collect();
        f.town_player = self.towns.iter().map(|t| t.faction.as_deref() == Some(crate::sim::PLAYER_FACTION)).collect();
        self.door_facts = f;
    }

    /// The door chains' facts that change each step: where everyone is and stands (F039242,
    /// F044467), each building's doors (+0x1c8) and each door's codes.
    pub fn refresh_door_facts(&mut self) {
        // the building each one is in (Character +0x80), which the interior triggers keep as
        // bodies come and go (F037793): (stand-in) looked at each step for everyone not away,
        // where the AI looked only as each one thought
        for p in self.folk.iter_mut().filter(|p| !p.away) {
            p.inside = kenshi_world::interior::building_at(&self.inner, p.mover.position_units());
        }
        let mut f = std::mem::take(&mut self.door_facts);
        f.insides = self.folk.iter().map(|p| p.inside).collect();
        f.dests = self.folk.iter().map(|p| (p.dest_building, p.dest_code)).collect();
        // (as `keep_areas` has just kept them)
        f.areas = self.folk.iter().map(|p| p.area).collect();
        f.door_bld = self
            .door_states
            .iter()
            .map(|d| match d.player_building {
                Some(b) => crate::door_chains::Bld::Player(b),
                None => crate::door_chains::Bld::Placed(d.door.placement),
            })
            .collect();
        f.doors_of.clear();
        for (d, b) in f.door_bld.iter().enumerate() {
            if !self.door_states[d].gone {
                f.doors_of.entry(*b).or_default().push(d);
            }
        }
        for v in f.doors_of.values_mut() {
            v.sort_by_key(|&d| (self.door_states[d].door.index, d));
        }
        f.door_codes = self.door_codes.clone();
        if f.building_codes.len() != self.building_codes.len() {
            f.building_codes = self.building_codes.clone();
        }
        self.door_facts = f;
    }

    /// The building whose own navmesh face `id` stands on (its section's placement).
    /// (stand-in for CharMovement's ground probe, F040642: the building its raycast down meets,
    /// +0x338; the headless simulation has no collision to cast against, so the floor under
    /// the mover's face stands for it.)
    fn ground_building(&self, id: usize) -> Option<usize> {
        let f = self.folk[id].pathing.face?;
        if !self.nav.on_building(f) {
            return None;
        }
        let uid = if self.nav.sections.contains_key(&f.section) { f.section } else { f.section.wrapping_sub(kenshi_world::navcut::CUT_UID) };
        let info = self.nav.sections.get(&uid)?.info.as_ref()?;
        let at: Vec<f32> = info.split(';').skip(1).filter_map(|v| v.parse().ok()).collect();
        if at.len() != 3 {
            return None;
        }
        (0..self.placed_at.len()).find(|&b| {
            let p = self.placed_at[b];
            (p[0] - at[0]).abs() < 1.0 && (p[1] - at[1]).abs() < 1.0 && (p[2] - at[2]).abs() < 1.0
        })
    }

    /// @fn F044467
    ///
    /// The gate code character `id` stands in (Character vtable 0x118): the building it is inside
    /// (F039242), else the one it walks on, gives its code (Building F038479: its +0xa0) and
    /// that is kept (+0xa0); else the code it was last given.
    pub fn area(&self, id: usize) -> i32 {
        let p = &self.folk[id];
        match p.inside.or_else(|| self.ground_building(id)) {
            Some(b) => self.building_codes.get(b).copied().unwrap_or(p.area),
            None => p.area,
        }
    }

    /// The codes characters stand in kept (+0xa0), as F044467 keeps them when asked.
    pub fn keep_areas(&mut self) {
        for i in 0..self.folk.len() {
            let a = self.area(i);
            self.folk[i].area = a;
        }
    }

    /// @fn F044464
    ///
    /// The gate code character `me` finds character `other` in (another character's own,
    /// F044467).
    pub fn area_toward(&self, _me: usize, other: usize) -> i32 {
        self.area(other)
    }

    /// @fn F038529
    ///
    /// The use test for character `other` as `me`'s target: passed when their gate codes are
    /// the same or either is missing, or the pair is openly joined (F030342 answering 1).
    /// (Building targets, which also pass through a door of theirs openly joined to mine or a
    /// parent building in my code, are the AI's finders' to ask.)
    pub fn can_use(&self, me: usize, other: usize) -> bool {
        let (a, b) = (self.area(me), self.area_toward(me, other));
        a == b || a == -1 || b == -1 || self.gate_codes.state(a, b) == PAIR_OPEN as i32
    }

    /// @fn F038557
    ///
    /// Whether `other` stands in a region cut off from `me`'s: both codes valid and different,
    /// and the pair not openly joined (F030342 not 1).
    pub fn cut_off(&self, me: usize, other: usize) -> bool {
        let (a, b) = (self.area(me), self.area_toward(me, other));
        a != b && a != -1 && b != -1 && self.gate_codes.state(a, b) != PAIR_OPEN as i32
    }
}
