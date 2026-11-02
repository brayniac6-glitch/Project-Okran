//! Buying a town's building that is for sale (G35): the panel's "FOR SALE:" button
//! (F030573) asks "Do you want to buy this building for c.n?" (F044618, the building's name
//! as the box's title); Yes buys it (F044619).
//!
//! The player's bought buildings are kept by their record and spot (`BuildingKey`), so a zone
//! loaded again (or a game loaded, whatever the order its zones come in) knows them.
use crate::sim::{GOING_HOME, PATROLLING, PLAYER_FACTION, Sim, Target};
use std::collections::BTreeMap;

/// A town building as kept across loads: its BUILDING record and its spot (whole units).
pub type BuildingKey = (String, [i32; 3]);

/// The key of a placement (its spot as `Sim::placed_at` has it).
pub fn key_of(pl: &kenshi_world::Placement) -> BuildingKey {
    let at = [pl.position[0], pl.world_y.unwrap_or(pl.position[1]), pl.position[2]];
    (pl.building.clone(), at.map(|v| v.round() as i32))
}

/// What buying came to (F044619).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bought {
    /// "Building purchased!"
    Done,
    /// "Can't afford to buy this building. It costs c.n": the price.
    CantAfford(i32),
    /// Not for sale (any more): nothing done.
    NotForSale,
}

impl Sim {
    /// Whether town building (placement) `p` is one the player bought.
    pub fn bought(&self, p: usize) -> bool {
        !self.bought.is_empty() && self.placed.get(p).is_some_and(|pl| self.bought.contains(&key_of(pl)))
    }

    /// A zone's placements as it loads: those the player bought keep no residents (F044619
    /// empties the interior's residents template, +0x30's name set to "", which the zone's
    /// state keeps), so the town hands them none and spawns none in them.
    pub(crate) fn apply_bought(&self, placed: &mut [kenshi_world::Placement]) {
        if self.bought.is_empty() {
            return;
        }
        for pl in placed.iter_mut() {
            if self.bought.contains(&key_of(pl)) {
                pl.squad = None;
                pl.residents = Some(String::new());
            }
        }
    }

    /// The faction owning town building `p` (Building +0x10): the player's once bought
    /// (setOwner, vtable +0xa0, in F044619); else its town's (F038257: a fresh zone's building
    /// takes its town's), else its squad's or residents'.
    pub fn placement_owner(&self, p: usize) -> Option<String> {
        if self.bought(p) {
            return Some(PLAYER_FACTION.to_string());
        }
        if let Some(t) = self.placed_town.get(p).copied().flatten()
            && let Some(f) = self.towns[t].faction.clone()
        {
            return Some(f);
        }
        let pl = self.placed.get(p)?;
        [&pl.squad, &pl.residents].into_iter().flatten().find_map(|t| self.data.get(t)?.refs("faction").first().map(|(f, _)| f.clone()))
    }

    /// @fn F029379
    ///
    /// Building::isForSale (vtable slot 88): a building of no parent (+0x88 null, +0x238 none,
    /// vtable +0x1d8 null: not placed inside another) with an interior (+0x1f0), of no owner or
    /// one not the player's (+0x250) that is not the player's enemy (F042efb), in a town
    /// (F037e48) of type 2, 3 or 1, with no residents template (+0xf0) or one whose "sell home"
    /// is set.
    /// (stand-in) The interior's own +0x2c flag is not kept (taken as clear).
    pub fn building_for_sale(&self, p: usize) -> bool {
        let Some(pl) = self.placed.get(p) else { return false };
        if pl.inside || self.data.get(&pl.building).is_none_or(|r| r.refs("interior").is_empty()) {
            return false;
        }
        if let Some(owner) = self.placement_owner(p) {
            if owner == PLAYER_FACTION || self.relations.get(&owner).is_some_and(|r| r.is_enemy(Some(PLAYER_FACTION))) {
                return false;
            }
        }
        if !self.placed_town.get(p).copied().flatten().is_some_and(|t| matches!(self.towns[t].kind, 1..=3)) {
            return false;
        }
        match pl.residents.as_ref() {
            None => true,
            Some(r) => self.data.get(r).is_some_and(|t| t.bools.get("sell home").copied().unwrap_or(false)),
        }
    }

    /// @fn F044617
    ///
    /// A building's price: its construction's whole (its materials' worth) x its owner's
    /// faction's "building cost mult" x 400, x 0.375 for a ruin (+0x1a1).
    pub fn building_price(&self, p: usize) -> i32 {
        let (Some(pl), Some(&at)) = (self.placed.get(p), self.placed_at.get(p)) else { return 0 };
        let Some(rec) = self.data.get(&pl.building) else { return 0 };
        let total = crate::base::PlayerBuilding::new(rec, at, 0.0).total() as f32;
        let mult = self
            .placement_owner(p)
            .and_then(|f| self.data.get(&f))
            .map_or(0.0, |f| f.floats.get("building cost mult").copied().or_else(|| f.ints.get("building cost mult").map(|&v| v as f32)).unwrap_or(0.0));
        let k = if pl.destroyed { 0.375 } else { 1.0 };
        (k * total * mult * 400.0) as i32
    }

    /// @fn F044619
    ///
    /// The player buys town building `p` (the message box's Yes; its click plays
    /// "General_Click"): its price (F044617) paid if the player has it (the faction's money,
    /// +0x80 slot 0, takes it), else "Can't afford to buy this building. It costs c.n". Bought:
    /// - the squads living there (F041603: those whose home, +0x98 +0x38, is it) lose it
    ///   (F045418) and look for another home (F050296), its doors open (F029271 on each part:
    ///   a shut one starts opening, "Door_Open"), and its owner is the player's (setOwner,
    ///   vtable +0xa0; F045418 / F045428 move it between the factions' lists);
    /// - whoever uses its furniture (bed, cage) gets off it (F030710, F030719);
    /// - its residents template is emptied (the interior's +0x30 name ""), so it is no one's
    ///   home and the town hands it no residents;
    /// - each squad that lived there: a new home found (F050296), its members going home (task
    ///   19, "Going home"); with none, patrolling (task 22) (F039263, an order);
    /// - "Building purchased!".
    /// - its interior's contents destroyed (F037770 with 1, "_destroyAllInternalBuildings",
    ///   [`Sim::destroy_interior`]); those left (mounted lamps and turrets) are the player's
    ///   (the interior's +0x88 list, setOwner).
    /// (not ported) The building's removal from two lists not identified (F031801 at
    /// 0x1421345c8, F036169), its +0xd8 handle cleared, and the town's +0x500 list (F048815,
    /// the town's +0x3d0 set).
    pub fn buy_building(&mut self, p: usize) -> Bought {
        if !self.building_for_sale(p) {
            return Bought::NotForSale;
        }
        let price = self.building_price(p);
        if self.money < price {
            self.messages.push(format!("Can't afford to buy this building. It costs c.{}", crate::dialogue::num_text(price)));
            return Bought::CantAfford(price);
        }
        self.money -= price;
        let town = self.placed_town.get(p).copied().flatten();
        // F041603: the squads whose home it is, by squad (BTreeMap: in order)
        let mut squads: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
        for q in self.folk.iter().filter(|q| q.home == Some(p) && !q.player) {
            squads.entry(q.platoon).or_default().push(q.id);
        }
        for ids in squads.values() {
            for &id in ids {
                self.folk[id].home = None;
            }
        }
        // F029271: its doors start opening
        for d in self.door_states.iter_mut().filter(|d| d.door.placement == p && !d.gone) {
            if d.phase == crate::sim::DOOR_CLOSED {
                d.phase = crate::sim::DOOR_OPENING;
            }
        }
        // the player's now
        if let Some(pl) = self.placed.get(p) {
            self.bought.insert(key_of(pl));
        }
        // F030710 / F030719: off its beds, out of its cages
        // (assumption) the users a piece of furniture names (vtable +0x300) are those in its
        // bed or held in its cage
        let mine = |f: usize, furn: &[kenshi_world::furniture::Furniture]| furn.get(f).is_some_and(|x| x.placement == p);
        for id in 0..self.folk.len() {
            if self.folk[id].bed.is_some_and(|b| mine(b, &self.furn)) {
                self.get_out_of_bed(id);
            }
            if let Some(cage) = self.folk[id].prison.as_ref().filter(|pr| !pr.out).map(|pr| pr.cage)
                && mine(cage, &self.furn)
            {
                self.folk[id].prison = None;
                self.leave_cage(id, cage);
            }
        }
        // F037770: the interior emptied (its furniture's lamps gathered again without them)
        self.destroy_interior(p);
        self.light_state.reset_lights();
        // the residents template emptied
        if let Some(pl) = self.placed.get_mut(p) {
            pl.squad = None;
            pl.residents = Some(String::new());
        }
        // F050296: each squad a new home; F039263: home (19), or patrolling (22) with none
        for ids in squads.values() {
            let faction = ids.first().and_then(|&id| self.folk[id].faction.clone());
            let home = self.new_home(town, faction.as_deref());
            for &id in ids {
                self.folk[id].home = home;
            }
            let task = if home.is_some() { GOING_HOME } else { PATROLLING };
            self.order_task(ids, task, Target::None, [0.0; 3]);
        }
        self.messages.push("Building purchased!".to_string());
        Bought::Done
    }

    /// @fn F037770
    ///
    /// Interior::_destroyAllInternalBuildings(1), as buying building `p` calls it. The
    /// interior's buildings (its +0xe8 map: what Building::create, F038257, registered with
    /// F037768: the furniture and containers the building places, F037795 / F037767, and
    /// the zone's buildings whose "isInsideBuilding" is it) are destroyed, but for a BUILDING
    /// (vtable 0x20 type 0) whose vtable 0x438 handle is set: only LightBuilding (+0x440) and
    /// TurretBuilding (+0x478) answer one, their "mounted" handle (F029402 / F029404; null,
    /// type 11, from the constructors), so a lamp or turret mounted on something stays. Its
    /// +0x128 list (the item spots, BuildingItemGroup, F037792 -> F037769) is all destroyed,
    /// each with its item still lying there (the destructor F037726: one of type 2, 3, 4, 46,
    /// 86, 102, 107 or 111). Here a destroyed one is kept, marked gone (`Furniture::gone`,
    /// `WorldBox::gone`, a spot never filled again); whoever used it is let go, its machine,
    /// lamp, turret and navmesh cut dropped. Repeated as a zone with it loads (the bought
    /// buildings are kept, `Sim::bought`), so a reloaded zone or game has it empty again.
    /// (assumption) The furniture of a building's exterior layout is registered in its
    /// interior too (F038257's second F037768 call takes any building made with a parent that
    /// has an interior). (assumption) A spot's item is of its record's kind: a blueprint (made
    /// from a RESEARCH record, a BLUEPRINT object, type 90) is left lying.
    pub fn destroy_interior(&mut self, p: usize) {
        let Some(handle) = self.placed.get(p).map(|pl| pl.handle) else { return };
        // the zone's buildings inside it (not those mounted)
        let inside: Vec<usize> = match handle {
            Some(h) => (0..self.placed.len()).filter(|&q| self.placed[q].parent == Some(h) && self.placed[q].mounted.is_none()).collect(),
            None => Vec::new(),
        };
        // furniture: what p places (not p itself), and what is inside it
        let furn: Vec<usize> = (0..self.furn.len())
            .filter(|&f| !self.furn[f].gone)
            .filter(|&f| {
                let k = &self.furn[f];
                (k.placement == p && !self.furniture_is_placement(f)) || inside.contains(&k.placement)
            })
            .collect();
        if !furn.is_empty() {
            self.destroy_furniture(&furn);
        }
        let base = self.placed[p].position;
        let base = [base[0], self.placed[p].world_y.unwrap_or(base[1]), base[2]];
        let building = self.placed[p].building.clone();
        for b in self.boxes.iter_mut().filter(|b| !b.gone) {
            let own = b.at.placement == p && !(b.at.record == building && b.at.position == base);
            if own || inside.contains(&b.at.placement) {
                b.gone = true;
                b.inventory.sections.iter_mut().for_each(|s| s.items.clear());
            }
        }
        // F037726: the item lying on a spot goes with it
        const ITEM_KINDS: [i32; 8] = [2, 3, 4, 46, 86, 102, 107, 111];
        let mut drop = Vec::new();
        for s in self.spots.iter_mut().filter(|s| s.placement == p || inside.contains(&s.placement)) {
            if let Some(id) = s.item.take() {
                drop.push(id);
            }
            s.due = f64::INFINITY;
        }
        if !drop.is_empty() {
            let data = &self.data;
            self.ground.retain(|g| !(drop.contains(&g.id) && data.get(&g.item.record).is_some_and(|r| ITEM_KINDS.contains(&r.kind))));
        }
    }

    /// Furniture `furn` destroyed (F037770): marked gone, its users let go (out of its bed or
    /// cage, off its machine), its machine, lamp, turret and navmesh cut dropped.
    fn destroy_furniture(&mut self, furn: &[usize]) {
        let mut cut = Vec::new();
        for &f in furn {
            let k = &mut self.furn[f];
            k.gone = true;
            k.function = kenshi_world::furniture::GONE;
            k.max_operators = 0;
            self.operators[f] = None;
            self.town_machines.remove(&f);
            self.machine_stock.remove(&f);
            self.cage_reach.remove(&f);
            cut.push(crate::furniture_cut::furniture_key(f));
        }
        self.town_lights.retain(|l| !furn.contains(&l.0));
        self.arena.turrets.retain(|t| t.furniture.is_none_or(|f| !furn.contains(&f)));
        self.trainees.retain(|t| !furn.contains(&t.1));
        for id in 0..self.folk.len() {
            if self.folk[id].bed.is_some_and(|b| furn.contains(&b)) {
                self.get_out_of_bed(id);
            }
            if let Some(cage) = self.folk[id].prison.as_ref().filter(|pr| !pr.out).map(|pr| pr.cage)
                && furn.contains(&cage)
            {
                self.folk[id].prison = None;
                self.leave_cage(id, cage);
            }
            let q = &mut self.folk[id];
            if q.operating.is_some_and(|f| furn.contains(&f)) {
                q.operating = None;
            }
            if q.reserved_bed.is_some_and(|f| furn.contains(&f)) {
                q.reserved_bed = None;
            }
            if let Some(s) = q.slave.as_mut()
                && s.machine.is_some_and(|f| furn.contains(&f))
            {
                s.machine = None;
            }
        }
        for &f in furn {
            self.bed_taken[f] = None;
        }
        self.nav.remove_cutters_many(&cut);
    }

    /// Every bought building's interior destroyed again (`destroy_interior`): as a zone loads,
    /// and once a saved game's world is put back.
    pub(crate) fn destroy_bought_interiors(&mut self) {
        if self.bought.is_empty() {
            return;
        }
        let bought: Vec<usize> = (0..self.placed.len()).filter(|&p| self.bought(p)).collect();
        for p in bought {
            self.destroy_interior(p);
        }
    }

    /// @fn F050296
    /// @fn F051405
    /// @fn F051399
    ///
    /// A squad's new home (Platoon, F050296): of its home town's buildings (+0x30, vtable
    /// +0x268) with an interior (function 0x13, BF_SHELL_WITH_INTERIOR) for sale (vtable slot
    /// 88, F029379) that its faction may use (F03bd0e: its own or an ally's), one at random
    /// (F051405: randInt over those found).
    /// (assumption) The squad's home town is the town of the building it lost; the buildings
    /// are taken in placement order (Kenshi walks its world cells).
    fn new_home(&mut self, town: Option<usize>, faction: Option<&str>) -> Option<usize> {
        let town = town?;
        let shells: std::collections::BTreeSet<usize> = self.inner.iter().map(|v| v.placement).collect();
        let found: Vec<usize> = shells
            .into_iter()
            .filter(|&b| self.placed_town.get(b).copied().flatten() == Some(town))
            .filter(|&b| self.building_for_sale(b))
            .filter(|&b| {
                let owner = self.placement_owner(b);
                owner.as_deref() == faction || faction.is_some_and(|f| self.relations.get(f).is_some_and(|r| r.is_ally(owner.as_deref())))
            })
            .collect();
        match found.len() {
            0 => None,
            1 => Some(found[0]),
            n => Some(found[self.rand_int(0, n as i32 - 1) as usize]),
        }
    }
}
