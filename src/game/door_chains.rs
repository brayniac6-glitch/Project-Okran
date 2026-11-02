//! The planner's door chains (port_map `ai`): what the AI asks of doors, buildings and gate
//! codes before it moves, and the targets its door goals find.
//!
//! Moving and the other moving tasks hold three preconditions:
//! - "I can't get out of here." (60, F038670): standing in a building whose doors are all shut,
//!   the goal "Open current door" (84) is planned first: its finder (F038530) takes the building
//!   I am in, its target condition DOOR_IS_OPEN_HERE (53, F038693), whose solvers are "Opening
//!   door here" (74, Task_OpenDoor) after "Moving to current door" (83,
//!   Task_MoveToDoor_CurrentLocation, F031318), and "Unlocking door here" (80) when it is locked
//!   (55, F038694);
//! - "I can't get there." (59, F038671): the target in a building of its own (F044495) that is
//!   shut (F037712), "Open destination door" (85, finder F038675) with DOOR_IS_OPEN (52,
//!   F038692), solved by "Opening door" (72) after "Moving to door" (82);
//! - DESTINATION_NOT_BLOCKED_BY_FORTIFICATIONS (90, F038673): the target in a gate code not
//!   openly joined to mine (F030342), "Open gate" (122, finder F038674: the gate on the way,
//!   F030347) and "Assaulting town" (270, finder F038698, score F038541).
//!
//! The targets are buildings in Kenshi; here a door stands for its building (`Target::Door`), a
//! world building is `Target::Placed`, and a building is asked of its first door (Building
//! vtable 0x3e0, F023193: its door list's first).

use crate::sim::{DOOR_OPEN, DOOR_OPENING, DoorState, Target};
use kenshi_world::gates::{GateCodes, PAIR_OPEN};
use std::collections::BTreeMap;

/// DOOR_IS_OPEN (F038692): an opening door counts as open past this much (0x141693ea8).
pub const OPEN_ENOUGH: f32 = 0.8;

/// A building: a zone placement, or one of the player's (`Sim::buildings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bld {
    Placed(usize),
    Player(usize),
}

/// What the door chains read of the world: kept with the gate codes (each building, piece of
/// furniture, container and town its code where it stands, F030361 / F032176) and each step
/// (where everyone is, the doors' buildings).
#[derive(Debug, Clone, Default)]
pub struct DoorFacts {
    /// Each one's building (Character vtable 0x1d8, F039242) and gate code (vtable 0x118,
    /// F044467).
    pub insides: Vec<Option<usize>>,
    pub areas: Vec<i32>,
    /// Each building's doors (+0x1c0 / +0x1c8, not gone) in their order, and each door's
    /// building (DoorStuff vtable 0x3d0, +0x368).
    pub doors_of: BTreeMap<Bld, Vec<usize>>,
    pub door_bld: Vec<Bld>,
    /// Each door's codes: its building's (outside) and its own (+0x378, inside).
    pub door_codes: Vec<(i32, i32)>,
    /// Each placement: a GatewayBuilding ("is wall gate", vtable 0x3d8), a WallBuilding
    /// ("links together", vtable 0x2c8), and its code (Building vtable 0x118, F038479).
    pub gateway: Vec<bool>,
    pub wall: Vec<bool>,
    pub building_codes: Vec<i32>,
    /// The same of the player's buildings, with the town each stands in (Building::getTown,
    /// F023168) and whether it is down (Building vtable 0x330, +0x1a1).
    pub player_gateway: Vec<bool>,
    pub player_wall: Vec<bool>,
    pub player_codes: Vec<i32>,
    pub player_town: Vec<Option<usize>>,
    pub player_down: Vec<bool>,
    pub player_at: Vec<[f32; 3]>,
    /// Each piece of furniture's building (the interior holding it, F037671) and code.
    pub furn_bld: Vec<Option<usize>>,
    pub furn_codes: Vec<i32>,
    /// Each town node's building (a LocationNode, handle type 0x36: its vtable 0x1d8 is its
    /// parent, +0x80, the building whose layout placed it) and code (its vtable 0x118,
    /// F038479: its parent's).
    pub node_bld: Vec<usize>,
    pub node_codes: Vec<i32>,
    /// Each one's destination an order set (F044462): the building (Character +0x420) and,
    /// ordered to a place with no building, the code there (+0x440, F030336).
    pub dests: Vec<(Option<Bld>, i32)>,
    /// Each container's (by owner id) building and code.
    pub stores: BTreeMap<usize, (Option<usize>, i32)>,
    /// Each town's code (Town vtable 0x118: where it stands) and whether it is a Town (vtable
    /// 0x268) of the player's faction.
    pub town_codes: Vec<i32>,
    pub town_player: Vec<bool>,
}

/// The door chains' view for one AI pass.
pub struct DoorChains<'a> {
    pub facts: &'a DoorFacts,
    pub gates: &'a GateCodes,
}

impl DoorChains<'_> {
    /// @fn F023193
    ///
    /// A building's door (Building vtable 0x3e0): the first of its doors, none without.
    pub fn first_door(&self, b: Bld) -> Option<usize> {
        self.facts.doors_of.get(&b).and_then(|v| v.first().copied())
    }

    /// @fn F037712
    ///
    /// Whether building `b` is open: no doors, or one broken (vtable 0x308), open (DoorStuff
    /// +0x380 1) or opening (2).
    pub fn building_open(&self, b: Bld, doors: &[DoorState]) -> bool {
        let v = self.facts.doors_of.get(&b).map_or(&[][..], |v| v.as_slice());
        v.is_empty() || v.iter().any(|&d| doors[d].broken || doors[d].phase == DOOR_OPEN || doors[d].phase == DOOR_OPENING)
    }

    /// @fn F038692
    ///
    /// DOOR_IS_OPEN of a door: open (+0x380 1), or opening (2) and more than 0.8 open (+0x37c).
    pub fn door_open(d: usize, doors: &[DoorState]) -> bool {
        let s = &doors[d];
        s.phase == DOOR_OPEN || (s.phase == DOOR_OPENING && s.open > OPEN_ENOUGH)
    }

    /// The building a door target stands for, and the door a building target is asked of: a
    /// door itself (a part, +0x1a0), a player's building its first door (vtable 0x3e0).
    pub fn door_of(&self, t: &Target) -> Option<usize> {
        match *t {
            Target::Door(d) => Some(d),
            Target::Building(b) => self.first_door(Bld::Player(b)),
            Target::Placed(p) => self.first_door(Bld::Placed(p)),
            _ => None,
        }
    }

    /// @fn F044495
    ///
    /// The building of target `t`: a building with an interior (+0x1f0) itself, else the
    /// building it is in (vtable 0x1d8: a character's, F039242; a piece of furniture's or a
    /// container's the interior holding it, F037671). A door is a part (+0x1a0): none. With no
    /// target, the destination building an order set (Character +0x420, F044462).
    pub fn target_building(&self, me: usize, t: &Target) -> Option<Bld> {
        match *t {
            Target::None => self.facts.dests.get(me).and_then(|d| d.0),
            Target::Person(x) => self.facts.insides.get(x).copied().flatten().map(Bld::Placed),
            Target::Furniture(f) => self.facts.furn_bld.get(f).copied().flatten().map(Bld::Placed),
            Target::Store(o) => self.facts.stores.get(&o).and_then(|s| s.0).map(Bld::Placed),
            // a town node (type 0x36): its vtable 0x1d8, its parent building (+0x80)
            Target::Node(n) => self.facts.node_bld.get(n).copied().map(Bld::Placed),
            Target::Building(b) => self.facts.doors_of.contains_key(&Bld::Player(b)).then_some(Bld::Player(b)),
            // a world building target: only those with an interior are taken (F047537)
            Target::Placed(p) => Some(Bld::Placed(p)),
            _ => None,
        }
    }

    /// An object target's gate code (its vtable 0x118: a character's F044467; a building's
    /// F038479: its parent's (+0x80) when it has one, so a door its building's, else its own
    /// (+0xa0, F030361 / F032176: where it stands); a piece of furniture or a container in an
    /// interior that building's); none (-1) for no object.
    fn object_code(&self, t: &Target) -> i32 {
        let f = self.facts;
        match *t {
            Target::Person(x) => f.areas.get(x).copied().unwrap_or(-1),
            Target::Door(d) => match f.door_bld.get(d) {
                Some(Bld::Placed(p)) => f.building_codes.get(*p).copied().unwrap_or(-1),
                Some(Bld::Player(b)) => f.player_codes.get(*b).copied().unwrap_or(-1),
                None => -1,
            },
            Target::Furniture(k) => f.furn_codes.get(k).copied().unwrap_or(-1),
            Target::Store(o) => f.stores.get(&o).map_or(-1, |s| s.1),
            Target::Node(n) => f.node_codes.get(n).copied().unwrap_or(-1),
            Target::Building(b) => f.player_codes.get(b).copied().unwrap_or(-1),
            Target::Placed(p) => f.building_codes.get(p).copied().unwrap_or(-1),
            _ => -1,
        }
    }

    /// A building target's GatewayBuilding (vtable 0x3d8): its own, a door's its building's
    /// (DoorStuff F029509).
    fn gateway_of(&self, t: &Target) -> bool {
        let f = self.facts;
        match *t {
            Target::Door(d) => match f.door_bld.get(d) {
                Some(Bld::Placed(p)) => f.gateway.get(*p).copied().unwrap_or(false),
                Some(Bld::Player(b)) => f.player_gateway.get(*b).copied().unwrap_or(false),
                None => false,
            },
            Target::Building(b) => f.player_gateway.get(b).copied().unwrap_or(false),
            Target::Placed(p) => f.gateway.get(p).copied().unwrap_or(false),
            _ => false,
        }
    }

    /// Whether a target is a building (vtable 0x20 BUILDING): doors, furniture, containers and
    /// buildings are; characters are not.
    fn is_building(t: &Target) -> bool {
        matches!(t, Target::Door(_) | Target::Furniture(_) | Target::Store(_) | Target::Building(_) | Target::Placed(_))
    }

    /// @fn F044464
    ///
    /// The gate code character `me` finds target `t` in: a building whose door's building is a
    /// gateway, and that door's own code (+0x378) mine: that; else its own (vtable 0x118). With
    /// no target, the destination building's code (+0x420, a building), else the code an order
    /// to a place kept (+0x440).
    pub fn code_toward(&self, me: usize, t: &Target) -> i32 {
        if *t == Target::None {
            let (b, code) = self.facts.dests.get(me).copied().unwrap_or((None, -1));
            return match b {
                Some(Bld::Placed(p)) => self.facts.building_codes.get(p).copied().unwrap_or(-1),
                Some(Bld::Player(b)) => self.facts.player_codes.get(b).copied().unwrap_or(-1),
                None => code,
            };
        }
        if Self::is_building(t)
            && self.gateway_of(t)
            && let Some(d) = self.door_of(t)
            && let Some(&(_, inside)) = self.facts.door_codes.get(d)
            && inside == self.my_code(me)
        {
            return inside;
        }
        self.object_code(t)
    }

    /// @fn F038629
    ///
    /// The point character `me` makes for to reach door `d` (CharMovement's target position
    /// of a building that is a door, +0x1a0): of a door whose building is no gateway (vtable
    /// 0x3d8), its inside point (+0x3c8) when I am in its building (Character vtable 0x1d8),
    /// else its outside point (+0x3bc); of a gateway's, by the gate codes from mine (F030342)
    /// to its building's (`a`) and to its own (+0x378, `b`): the inside when `b` is joined
    /// openly or not at all (below 2) and `a` is shut or locked; the outside when `a` is so
    /// joined and `b` shut or locked; else the side fewer doors away (F030343): the inside
    /// when `b` is nearer than `a`. `points` are the door's (inside, outside).
    pub fn door_approach(&self, me: usize, d: usize, points: ([f32; 3], [f32; 3])) -> [f32; 3] {
        let (inside, outside) = points;
        let f = self.facts;
        let bld = f.door_bld.get(d).copied();
        let gateway = match bld {
            Some(Bld::Placed(p)) => f.gateway.get(p).copied().unwrap_or(false),
            Some(Bld::Player(b)) => f.player_gateway.get(b).copied().unwrap_or(false),
            None => false,
        };
        if !gateway {
            let mine = f.insides.get(me).copied().flatten().map(Bld::Placed);
            return if mine.is_some() && mine == bld { inside } else { outside };
        }
        let (bcode, dcode) = f.door_codes.get(d).copied().unwrap_or((-1, -1));
        let my = self.my_code(me);
        let a = self.gates.state(my, bcode);
        let b = self.gates.state(my, dcode);
        if b < 2 && a > 1 {
            return inside;
        }
        if a < 2 && b > 1 {
            return outside;
        }
        if (self.gates.steps(my, dcode) as i32) < self.gates.steps(my, bcode) as i32 { inside } else { outside }
    }

    fn my_code(&self, me: usize) -> i32 {
        self.facts.areas.get(me).copied().unwrap_or(-1)
    }

    /// @fn F038671
    ///
    /// "I can't get there." (59): the target's building (F044495) none, the one I am in, or a
    /// gateway: yes; else for a human (Character vtable 0x328 answers yes) whether it is open
    /// (F037712). An animal (F039121: its race's +0x9c and its own test) only into one with an
    /// interior (+0x1f0, F037670 its +0xe0): (stand-in) an animal asks the same as a human.
    pub fn can_get_there(&self, me: usize, t: &Target, doors: &[DoorState]) -> bool {
        let Some(h) = self.target_building(me, t) else { return true };
        let mine = self.facts.insides.get(me).copied().flatten().map(Bld::Placed);
        if mine == Some(h) {
            return true;
        }
        let gateway = match h {
            Bld::Placed(p) => self.facts.gateway.get(p).copied().unwrap_or(false),
            Bld::Player(b) => self.facts.player_gateway.get(b).copied().unwrap_or(false),
        };
        if gateway {
            return true;
        }
        self.building_open(h, doors)
    }

    /// @fn F038670
    ///
    /// "I can't get out of here." (60): in no building, or the target's building (F044495) the
    /// one I am in, or the target a door of it: yes; else the building's doors: none, or one
    /// broken, open or opening: yes; all shut: no.
    pub fn can_get_out(&self, me: usize, t: &Target, doors: &[DoorState]) -> bool {
        let Some(b) = self.facts.insides.get(me).copied().flatten() else { return true };
        let b = Bld::Placed(b);
        if self.target_building(me, t) == Some(b) {
            return true;
        }
        if let Target::Door(d) = *t
            && self.facts.door_bld.get(d) == Some(&b)
        {
            return true;
        }
        self.building_open(b, doors)
    }

    /// @fn F038673
    /// @fn F038529
    ///
    /// DESTINATION_NOT_BLOCKED_BY_FORTIFICATIONS (90; F038529 the same test of a building): no
    /// target object, or its code (F044464) the same as mine or either missing: yes; a
    /// building target whose door's building is a gateway: yes when that door's own code is
    /// openly joined to mine (F030342 answering 1); a wall (vtable 0x2c8): yes when it stands in
    /// my code (F029273); else whether the two codes are openly joined.
    pub fn not_blocked(&self, me: usize, t: &Target) -> bool {
        if matches!(t, Target::None | Target::Item(_)) {
            return true;
        }
        let a = self.my_code(me);
        let b = self.code_toward(me, t);
        if a == b || a == -1 || b == -1 {
            return true;
        }
        if Self::is_building(t) {
            match (self.gateway_of(t), self.door_of(t)) {
                (true, Some(d)) => {
                    let inside = self.facts.door_codes.get(d).map_or(-1, |c| c.1);
                    if self.gates.state(a, inside) == PAIR_OPEN as i32 {
                        return true;
                    }
                }
                _ => {
                    if let Target::Building(w) = *t
                        && self.facts.player_wall.get(w).copied().unwrap_or(false)
                        && self.facts.player_codes.get(w) == Some(&a)
                    {
                        return true;
                    }
                }
            }
        }
        let open = self.gates.state(a, b) == PAIR_OPEN as i32;
        if !open && std::env::var("KENSHI_DOOR_DEBUG").is_ok() {
            eprintln!("door chains: {me} (code {a}, in {:?}) blocked from {t:?} (code {b}, state {})", self.facts.insides.get(me), self.gates.state(a, b));
        }
        open
    }

    /// The door of the building I am in (F031318, F038530: Character vtable 0x1d8, its
    /// vtable 0x3e0).
    pub fn door_here(&self, me: usize) -> Option<usize> {
        self.first_door(Bld::Placed(self.facts.insides.get(me).copied().flatten()?))
    }

    /// @fn F038693
    ///
    /// DOOR_IS_OPEN_HERE (53): the door of the building I am in open (F038692's test).
    pub fn open_here(&self, me: usize, doors: &[DoorState]) -> bool {
        self.door_here(me).is_some_and(|d| Self::door_open(d, doors))
    }

    /// @fn F038694
    ///
    /// "It's locked." here (55): the lock of the door of the building I am in (vtable 0x400:
    /// its +0x20 set, F029312 not broken, its level above 0).
    pub fn locked_here(&self, me: usize, doors: &[DoorState]) -> bool {
        self.door_here(me).is_some_and(|d| doors[d].locked && doors[d].level >= 1 && !doors[d].broken)
    }

    /// @fn F038675
    ///
    /// "Open destination door"'s finder: the target's building (F044495), as its door.
    pub fn destination_door(&self, me: usize, t: &Target) -> Option<usize> {
        self.first_door(self.target_building(me, t)?)
    }

    /// @fn F038674
    ///
    /// "Open gate"'s finder: the target (else the town my squad is in, Character vtable 0x78:
    /// ActivePlatoon +0x88), and the gate to make for from where I stand (AI vtable 0x38) to go
    /// from my code to its (F044464) (F030347), as its door; none, none (score 0).
    pub fn gate_on_the_way(&self, me: usize, t: &Target, town: Option<usize>, at: [f32; 3], doors: &[DoorState]) -> Option<usize> {
        let a = self.my_code(me);
        let b = match t {
            Target::None | Target::Item(_) => match town {
                Some(k) => self.facts.town_codes.get(k).copied().unwrap_or(-1),
                // no town: F044464 with no target, the order's destination
                None => self.code_toward(me, &Target::None),
            },
            _ => self.code_toward(me, t),
        };
        let codes = &self.facts.door_codes;
        let g = self.gates.route(at, a, b, &|g| {
            let s = doors.get(g)?;
            let &(outside, inside) = codes.get(g)?;
            Some((s.door.position, outside, inside, s.broken || s.phase == DOOR_OPEN))
        })?;
        // the gate's building (GateData's, F030340: the door's own) its door (vtable 0x3e0,
        // DoorStuff F029513: itself)
        Some(g)
    }

    /// @fn F038541
    ///
    /// "Assaulting town"'s score: the town my squad is in a Town (vtable 0x268) of the player's
    /// faction (+0x250) that my faction is not allied to (F015f82): 1, else 0.
    pub fn assault_score(&self, town: Option<usize>, allied: bool) -> f32 {
        match town {
            Some(t) if self.facts.town_player.get(t).copied().unwrap_or(false) && !allied => 1.0,
            _ => 0.0,
        }
    }

    /// @fn F038698
    ///
    /// "Assaulting town"'s finder, in a town only: "Open gate"'s (F038674) when it finds one;
    /// else a wall target (vtable 0x2c8) not down (vtable 0x330), not one my AI ignores
    /// (F038789: its ignore map holds characters only here), of my town (F023168) itself; else
    /// the walls of my town (BuildingFinder with function mask 0x100000, BF_WALL, F051407)
    /// sorted (F038808; (assumption) by their distance from me, the finder's key) and the
    /// first standing in my code (F029273).
    /// (not ported) A town of the player's is an outpost here, which is never the town a
    /// squad is in (`Person::town` holds the world's towns only), so the wall part has no
    /// town to look in until the outposts are towns (F038707 likewise).
    pub fn assault_target(&self, me: usize, t: &Target, town: Option<usize>, at: [f32; 3], doors: &[DoorState]) -> Option<Target> {
        let town = town?;
        if let Some(d) = self.gate_on_the_way(me, t, Some(town), at, doors) {
            return Some(Target::Door(d));
        }
        let f = self.facts;
        let wall_ok = |w: usize| f.player_wall.get(w).copied().unwrap_or(false) && !f.player_down.get(w).copied().unwrap_or(true) && f.player_town.get(w).copied().flatten() == Some(town);
        if let Target::Building(w) = *t
            && wall_ok(w)
        {
            return Some(*t);
        }
        let a = self.my_code(me);
        (0..f.player_wall.len())
            .filter(|&w| wall_ok(w) && f.player_codes.get(w) == Some(&a))
            .min_by(|&x, &y| {
                let d = |w: usize| (f.player_at[w][0] - at[0]).powi(2) + (f.player_at[w][2] - at[2]).powi(2);
                d(x).total_cmp(&d(y))
            })
            .map(Target::Building)
    }
}
