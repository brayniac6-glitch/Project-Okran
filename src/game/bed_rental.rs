//! Bed rental (port_map `econ`): the player's people pay for a town's beds.
//!
//! Specs:
//! - F030720 (UseableStuff vtable 0x4c0, the bed's price for a character): none for no
//!   character; the bed's building (its parent's, +0x238 -> +0x90); its owner (+0x10, the
//!   building's faction, vtable 0x58) none, "not real" (Faction +0x1d0) or allied with the
//!   character's (F041495): free; the owner of "fundamental type" 8 (+0x34), in no town
//!   (F023168) or a town of type 0 (nest), 4 (ruins) or 9 (poi): free. The character may not
//!   use it (F040005, with its squad, F044526): -1. A building without an interior (+0x1f0) or
//!   a residents template (+0xf0), or whose beds are not public (its designation +0xc4 a bar,
//!   3, or the template's "public beds"): -1. No one living there (the residents' handle +0xd0
//!   resolved, F044482): free. Else the template's "bed usage cost", four times for a
//!   BF_SKELETON_BED (25), none under 0.
//! - F031337 (charge for a bed): price -1 for one of the player's: "This isn't mine" said
//!   aloud (F040910), no; under 0 for another, no. Price 0, or one not the player's: yes. The
//!   player's paid for this bed within 24 game hours (a map by bed, F031180 / F044454): yes.
//!   Else the player's money pays it: "Paid c.{1} for bed rental.", the time kept, yes; can't:
//!   "Can't afford c.{1} for bed rental.", no.
//! - F031338 (Task_UseBed's check, from its start F031339; +0xa0 set by its constructor
//!   F031219, cleared only by F031232's): a bed without power (F029341): "This bed needs power
//!   to operate." to the character (vtable 0x1c0), no; else the charge (F031337) at its price,
//!   but a price under 0 for a bed whose 0x1d8 record is of type 0xb passes. No: the task ends
//!   (F01953d), the character does not lie down.
//! - F031341 (Task_PutInSomething, a bed: +0x78 100): for the player's carrier the price is the
//!   bed's for the carrier, lowered to the one carried's when that is 0 or more and less
//!   (the carried one's by its handle +0x388); charged to the carrier; no: the task ends.
//!
//! (assumption) Faction +0x1d0 is the FACTION "not real" (as crate::law reads it); the
//! character's squad's faction (+0x70) is its own faction; a building's residents (+0xd0) are
//! alive while someone living has it for home; the 0x1d8 record of type 0xb is a building of
//! the player's (`Sim::buildings`: none of them is town furniture). (stand-in) The money is the
//! player's (`Sim::money`): the player's people share it.
//! F029341 for a town bed drawing power: its town's power supply (crate::town_production) or
//! battery; a bed in no town: yes.

use crate::sim::{PLAYER_FACTION, Sim};
use std::collections::HashMap;

/// F031337: a bed paid for is not charged again for 24 game hours (0x141686480).
pub const RENT_HOURS: f64 = 24.0;
/// BF_SKELETON_BED: four times the price.
const BF_SKELETON_BED: i32 = 25;
/// A building's designation: a bar (its beds public).
const BD_BAR: i32 = 3;

/// The beds paid for (furniture) and when (game hours): F031337's map (0x14212eb28), not saved
/// (a static of Kenshi's).
#[derive(Debug, Clone, Default)]
pub struct BedRents {
    pub paid: HashMap<usize, f64>,
}

impl Sim {
    /// @fn F040005
    ///
    /// Whether person `who` (its squad) may use town furniture `bed` (see the module notes): its
    /// squad's faction none: yes; the bed's town its home town, or the building's owner its
    /// faction: yes; the owner its enemy: no; a public building (F037699) of an owner not the
    /// player's, for a faction not "not real": yes; else the owner its ally (F041495).
    /// (assumption) The squad's home town is its people's home's town; the building's vtable
    /// 0x160 (taken as none).
    pub fn may_use_furniture(&self, who: usize, bed: usize) -> bool {
        let Some(mine) = self.faction_id(who) else { return true };
        let Some(p) = self.furn.get(bed).map(|k| k.placement) else { return false };
        let town = self.placed_town.get(p).copied().flatten();
        let home_town = self.folk[who].home.and_then(|h| self.placed_town.get(h).copied().flatten());
        let owner = self.placement_owner(p);
        if (town.is_some() && town == home_town) || owner.as_deref() == Some(mine.as_str()) {
            return true;
        }
        let rel = owner.as_deref().and_then(|o| self.relations.get(o));
        if rel.is_some_and(|r| r.is_enemy(Some(&mine))) {
            return false;
        }
        if self.building_public(p) && !self.faction_not_real(&mine) && owner.as_deref() != Some(PLAYER_FACTION) {
            return true;
        }
        rel.is_some_and(|r| r.is_ally(Some(&mine)))
    }

    /// @fn F030720
    ///
    /// Town bed `bed`'s price for person `who` (see the module notes): 0 free, -1 not to be
    /// used.
    pub fn bed_price(&self, bed: usize, who: usize) -> i32 {
        let Some(k) = self.furn.get(bed) else { return 0 };
        let p = k.placement;
        let Some(owner) = self.placement_owner(p) else { return 0 };
        if self.faction_not_real(&owner) {
            return 0;
        }
        let mine = self.faction_id(who);
        if self.relations.get(&owner).is_some_and(|r| r.is_ally(mine.as_deref())) {
            return 0;
        }
        if self.fundamental_type(&owner) == 8 {
            return 0;
        }
        let Some(t) = self.placed_town.get(p).copied().flatten() else { return 0 };
        if matches!(self.towns[t].kind, 0 | 4 | 9) {
            return 0;
        }
        if !self.may_use_furniture(who, bed) {
            return -1;
        }
        let interior = self.inner.iter().any(|v| v.placement == p);
        let Some(res) = self.placed.get(p).and_then(|pl| pl.residents.as_ref()).and_then(|r| self.data.get(r)) else { return -1 };
        if !interior {
            return -1;
        }
        let bar = res.ints.get("building designation").copied() == Some(BD_BAR);
        if !bar && !res.bools.get("public beds").copied().unwrap_or(false) {
            return -1;
        }
        if !self.folk.iter().any(|q| !q.dead && q.home == Some(p)) {
            return 0;
        }
        let mut cost = res.ints.get("bed usage cost").copied().unwrap_or(0);
        if k.function == BF_SKELETON_BED {
            cost *= 4;
        }
        cost.max(0)
    }

    /// @fn F031337
    ///
    /// Person `who` charged `price` for town bed `bed` (see the module notes): whether it may
    /// have it.
    pub fn charge_bed(&mut self, who: usize, price: i32, bed: usize) -> bool {
        let player = self.folk.get(who).is_some_and(|p| p.player);
        if price < 0 {
            if player {
                self.say(who, "This isn't mine".to_string());
            }
            return false;
        }
        if price == 0 || !player {
            return true;
        }
        let now = self.hours_gone();
        if self.bed_rents.paid.get(&bed).is_some_and(|&t| now - t < RENT_HOURS) {
            return true;
        }
        if self.money < price {
            self.messages.push(format!("Can't afford c.{price} for bed rental."));
            return false;
        }
        self.money -= price;
        self.bed_rents.paid.insert(bed, now);
        self.messages.push(format!("Paid c.{price} for bed rental."));
        true
    }

    /// @fn F029341
    ///
    /// Whether town bed `bed` has its power: one drawing none, yes; else its town's supply, or
    /// its batteries (see the module notes).
    pub fn bed_powered(&self, bed: usize) -> bool {
        let Some(rec) = self.furn.get(bed).and_then(|k| self.data.get(&k.record)) else { return true };
        let out = rec.floats.get("power output").copied().or_else(|| rec.ints.get("power output").map(|&v| v as f32)).unwrap_or(0.0);
        if out == 0.0 {
            return true;
        }
        self.reaches_power(crate::sound_emitters::EmitterOf::Town(bed))
    }

    /// @fn F031338
    ///
    /// Task_UseBed's check as `who` takes town bed `bed` (see the module notes).
    pub fn use_bed_check(&mut self, who: usize, bed: usize) -> bool {
        if !self.bed_powered(bed) {
            self.say(who, "This bed needs power to operate.".to_string());
            return false;
        }
        let price = self.bed_price(bed, who);
        self.charge_bed(who, price, bed)
    }

    /// @fn F031341
    ///
    /// Task_PutInSomething's charge as `carrier` puts `carried` in town bed `bed` (see the
    /// module notes): whether it may.
    pub fn put_in_bed_check(&mut self, carrier: usize, carried: usize, bed: usize) -> bool {
        if !self.folk.get(carrier).is_some_and(|p| p.player) {
            return true;
        }
        let mut price = self.bed_price(bed, carrier);
        if price != 0 {
            let theirs = self.bed_price(bed, carried);
            if (0..price).contains(&theirs) {
                price = theirs;
            }
        }
        self.charge_bed(carrier, price, bed)
    }

    /// Task_UseBed's start (F031339) for the player's people the planner sends to a town bed
    /// (Sleeping, 98, not yet started): its check (F031338); failed, the step ends.
    pub fn use_bed_tick(&mut self) {
        for id in 0..self.folk.len() {
            let p = &self.folk[id];
            if !p.player || p.started || p.dead || p.down {
                continue;
            }
            let Some(step) = p.ai.queue.first() else { continue };
            let (crate::sim::SLEEPING, crate::sim::Target::Furniture(b)) = (step.task, step.target) else { continue };
            if !self.use_bed_check(id, b) {
                self.folk[id].ai.pop_front_task();
            }
        }
    }
}
