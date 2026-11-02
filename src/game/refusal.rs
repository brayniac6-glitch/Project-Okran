//! Trade and transfer refusals (port_map `econ`): why an item will not go where it is put, and
//! the money items' "cats added".
//!
//! Spec: F042740 (the refusal's text by its code, shown on the message log, F043038 on
//! 0x142134110), raised by the InventoryGUI's item moves: F042775 (placeItemFromMouse, a drop),
//! F042770 (an item sent to another inventory), F042769 (an item picked up), F042762 / F042761
//! (moves between characters). Their checks: F042701 (in trading range), F044499 / F044501
//! (fencing: the chance and the catch), F044509 / F044510 (stealing: the chance and the catch),
//! F044516 (smuggling), F044480 (a squad that buys stolen goods). F043897 (a money item, item
//! function 14, turned into cats: "{1,num} cats added.").
//!
//! Codes 0xd ("Target is conscious."), 0xe ("Smugglers only buy illegal goods.") and 0x10 (the
//! uniform line) are in F042740's table but nothing in this build raises them: F044516 answers 2
//! for a smuggler offered legal goods, and its callers take any answer but 0 as a yes.
use crate::sim::Sim;
use kenshi_char::inventory::Item;
use kenshi_char::StatsEnumerated;

/// @fn F042740
///
/// A refusal, by the code F042740 switches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    OutOfRange = 1,
    NoRoom = 2,
    CantAfford = 3,
    ShopkeeperCantAfford = 4,
    CantWear = 5,
    InvalidContainer = 6,
    LockedInPlace = 7,
    CaughtStealing = 8,
    CaughtSellingStolen = 9,
    NotForSale = 0xc,
    TargetConscious = 0xd,
    SmugglersOnlyIllegal = 0xe,
    AttemptedSmuggling = 0xf,
    Uniform = 0x10,
    ContainerNotEmpty = 0x11,
}

impl Refusal {
    /// F042740's text for the code (Kenshi's own strings, 0x1417072d0..0x1417074e0).
    pub fn text(self) -> &'static str {
        match self {
            Refusal::OutOfRange => "Out of trading range.",
            Refusal::NoRoom => "No room for that item.",
            Refusal::CantAfford => "You can't afford that.",
            Refusal::ShopkeeperCantAfford => "The shopkeeper can't afford that.",
            Refusal::CantWear => "Can't wear that item.",
            Refusal::InvalidContainer => "Invalid container type.",
            Refusal::LockedInPlace => "Item is locked in place.",
            Refusal::CaughtStealing => "Got caught stealing.",
            Refusal::CaughtSellingStolen => "Got caught selling stolen item.",
            Refusal::NotForSale => "That's not for sale.",
            Refusal::TargetConscious => "Target is conscious.",
            Refusal::SmugglersOnlyIllegal => "Smugglers only buy illegal goods.",
            Refusal::AttemptedSmuggling => "Attempted smuggling!",
            Refusal::Uniform => "What is that a uniform? I don't want that!",
            Refusal::ContainerNotEmpty => "Container cannot be placed here unless it is empty.",
        }
    }
}

/// F043897's line, "{1,num} cats added." ("{1,num}": thousands separated by commas).
pub fn cats_added(n: i32) -> String {
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (k, ch) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{}{out} cats added.", if n < 0 { "-" } else { "" })
}

/// F042701: the squared reach on the ground plane between the two sides of a trade or a loot
/// (`_UNK_1416888b4`, 1000 units). (not ported) Its narrower case, 60 units (squared 3600, or the
/// building's radius + 40 squared) on the same floor, for a side caged or in a cage's storage: no
/// one trades through cage bars here.
pub const TRADE_RANGE_SQ: f32 = 1.0e6;

/// @fn F042701
///
/// Whether two sides are in trading range (the default case).
pub fn in_trading_range(a: [f32; 3], b: [f32; 3]) -> bool {
    (a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2) < TRADE_RANGE_SQ
}

/// What the fencing chance (F044499) reads.
#[derive(Debug, Clone, Default)]
pub struct Fence {
    /// The trader's faction is the player's (Faction +0x250).
    pub trader_player: bool,
    /// The item's owners (Item +0x140; none: no owner handle, 0xb).
    pub owner: Option<String>,
    /// The seller's faction (the owner handle being the seller's own: never stolen).
    pub seller_faction: Option<String>,
    pub trader_faction: Option<String>,
    /// F044480: the trader's squad (its SQUAD_TEMPLATE, else its faction's default) "buys
    /// stolen" (+0xec).
    pub buys_stolen: bool,
    /// The owners' faction's "fundamental type" (Faction +0x34).
    pub owner_kind: i32,
    /// The trader's faction is allied with the owners' (F041495).
    pub allied: bool,
    /// The owners' town (the owner's platoon's, vtable +0x98 +0x30) is the trader's (vtable
    /// +0x78). (stand-in) The owner handle is a faction here: the trader's town is taken for the
    /// owners' when its faction is theirs.
    pub owners_town_here: bool,
    /// The seller's Thievery (stat 10, F047040).
    pub thievery: f32,
}

/// @fn F044499
///
/// The chance of selling a stolen item unnoticed: 1 to a player's trader, for an item with no
/// owners or the seller's own; past that, of owners not the trader's faction: 1 to a squad that
/// buys stolen goods or for owners of "fundamental type" 8 or 9, 1.1 for owners not allied to the
/// trader and from another town; else the seller's Thievery x 0.01 held to 0.4 .. 1.25, halved
/// when the owners are the trader's own faction. (not ported) The second halving, for an item
/// the trader himself owned (the owner handle is a faction here).
pub fn fencing_chance(f: &Fence) -> f32 {
    let Some(owner) = f.owner.as_deref() else { return 1.0 };
    if f.trader_player || f.seller_faction.as_deref() == Some(owner) {
        return 1.0;
    }
    let own = f.trader_faction.as_deref() == Some(owner);
    if !own {
        if f.buys_stolen || f.owner_kind == 8 || f.owner_kind == 9 {
            return 1.0;
        }
        if !f.allied && !f.owners_town_here {
            return 1.1;
        }
    }
    let mut c = (f.thievery * 0.01).clamp(0.4, 1.25);
    if own {
        c *= 0.5;
    }
    c
}

/// @fn F044509
///
/// The chance of taking an item from a trader unseen: 1 when the thief is down, dead or in
/// stance 3; else its Thievery x 0.01 held to 0 .. 1.1, three quarters of it for an item the
/// trader wears (+0x129) and three quarters again for one with vtable +0x2e0; 1 when the trader
/// is down, dead, carried or caged. (not ported) A container's branch (the owners' nearest
/// member as the watcher, by distance and floor): the rewrite's shop stock is a trader's own.
pub fn stealing_chance(thief_out: bool, thievery: f32, watcher_out: bool, worn: bool) -> f32 {
    if thief_out {
        return 1.0;
    }
    let c = (thievery * 0.01).clamp(0.0, 1.1);
    if watcher_out {
        return 1.0;
    }
    if worn { c * 0.75 } else { c }
}

impl Sim {
    /// F043038: a refusal's line on the message log.
    pub fn refuse(&mut self, r: Refusal) {
        self.messages.push(r.text().to_string());
    }

    /// F042701 between two characters (or anything with a place: the default case).
    pub fn trading_range(&self, a: usize, b: usize) -> bool {
        match (self.folk.get(a), self.folk.get(b)) {
            (Some(x), Some(y)) => in_trading_range(x.mover.position_units(), y.mover.position_units()),
            _ => true,
        }
    }

    /// F044480 / F044516's flags of `trader`'s squad: its SQUAD_TEMPLATE's "buys stolen" (+0xec)
    /// and "buys illegal" (+0xed); with none (Character +0x658 unset) its faction's (F048414).
    /// (assumption) A faction's own is its "squad default" template.
    pub fn trader_buys(&self, trader: usize) -> (bool, bool) {
        let p = &self.folk[trader];
        let rec = p
            .platoon
            .and_then(|pl| self.squad_template.get(&pl))
            .and_then(|t| self.data.get(t))
            .or_else(|| p.faction.as_deref().and_then(|f| self.data.get(f)).and_then(|f| f.refs("squad default").first().map(|(t, _)| t.clone())).and_then(|t| self.data.get(&t)));
        let b = |k: &str| rec.is_some_and(|r| r.bools.get(k).copied().unwrap_or(false));
        (b("buys stolen"), b("buys illegal"))
    }

    /// The Fence that F044499 reads of `trader` buying `item` from `seller`.
    fn fence(&self, trader: usize, seller: usize, item: &Item) -> Fence {
        let tf = self.folk[trader].faction.clone();
        let owner = item.owner.clone();
        let owner_rec = owner.as_deref().and_then(|o| self.data.get(o));
        let town = self.folk[trader].town;
        Fence {
            trader_player: tf.as_deref() == Some(crate::sim::PLAYER_FACTION),
            seller_faction: self.faction_id(seller),
            buys_stolen: self.trader_buys(trader).0,
            owner_kind: owner_rec.and_then(|r| r.ints.get("fundamental type").copied()).unwrap_or(0),
            allied: tf.as_deref().and_then(|f| self.relations.get(f)).is_some_and(|r| r.is_ally(owner.as_deref())),
            owners_town_here: town.is_some_and(|t| self.towns[t].faction.is_some() && self.towns[t].faction == owner),
            thievery: self.arena.f[seller].skills.level(StatsEnumerated::StatThieving),
            trader_faction: tf,
            owner,
        }
    }

    /// @fn F044501
    ///
    /// Whether `seller` is caught selling stolen `item` to `trader`: for an item owned by
    /// others than the seller, of a character or squad owner, to a squad that does not buy stolen
    /// goods, when the fencing chance (F044499) falls short of a roll (F050500). Caught: the
    /// trader's EV_THIEF_CAUGHT_STEALING_FROM_ME (8, F040925) and a fencing crime against its
    /// faction (F046496, crime 13). Below a chance of 0.98, and while the seller is not caged,
    /// Thievery XP: 5 x 2, or 20 x 2 when caught (F047469).
    pub fn fencing_caught(&mut self, trader: usize, seller: usize, item: &Item) -> bool {
        let f = self.fence(trader, seller, item);
        let Some(owner) = f.owner.as_deref() else { return false };
        if f.seller_faction.as_deref() == Some(owner) || f.buys_stolen {
            return false;
        }
        let chance = fencing_chance(&f);
        let caught = chance < self.rng.uniform();
        let mut xp = 5.0;
        if caught {
            self.bark(trader, seller, kenshi_ai::EventTrigger::EvThiefCaughtStealingFromMe as i32);
            let faction = f.trader_faction.clone();
            self.commit_crime_on(seller, kenshi_ai::CrimeEnum::CrimeFencing, faction.as_deref(), Some(trader));
            xp = 20.0;
        }
        if chance < 0.98 && !self.folk[seller].prison.as_ref().is_some_and(|p| !p.out) {
            // F047469 (stats, 10, xp) is Skills::train with mult 1.0: its 16 bytes are
            // `movss xmm1, 1.0; mov r9d, edx; jmp F047460` (0x1408c7310)
            self.arena.f[seller].skills.train(StatsEnumerated::StatThieving, xp * 2.0, 1.0);
        }
        caught
    }

    /// @fn F044516
    ///
    /// Whether `trader` takes `item` from `seller` past the law: a player's trader, or one in
    /// no town, always; else of goods illegal in its town (the town's faction's trade culture's
    /// "illegal goods", Faction +0x90) only a squad that "buys illegal" (+0xed); one that does
    /// not, offered them, raises EV_THIEF_CAUGHT_STEALING_FROM_ME (8) on the seller unless its
    /// squad "buys stolen" and the item is no stranger's (F044480). (A smuggler offered legal
    /// goods answers 2, which the callers take as a yes.)
    pub fn smuggling_ok(&mut self, trader: usize, seller: usize, item: &Item) -> bool {
        if self.folk[trader].faction.as_deref() == Some(crate::sim::PLAYER_FACTION) {
            return true;
        }
        let Some(town) = self.folk[trader].town else { return true };
        let culture = self.towns[town]
            .faction
            .as_deref()
            .and_then(|f| self.data.get(f))
            .and_then(|f| f.refs("trade culture").first().map(|(c, _)| c.clone()))
            .and_then(|c| self.data.get(&c));
        let illegal = culture.is_some_and(|c| c.refs("illegal goods").iter().any(|(x, _)| *x == item.record));
        let (buys_stolen, buys_illegal) = self.trader_buys(trader);
        if buys_illegal || !illegal {
            return true;
        }
        // F044480: a squad that buys stolen goods, for an item of its own faction's
        let own = item.owner.is_some() && item.owner == self.folk[trader].faction;
        if !(buys_stolen && !own) {
            self.bark(trader, seller, kenshi_ai::EventTrigger::EvThiefCaughtStealingFromMe as i32);
        }
        false
    }

    /// @fn F044510
    ///
    /// Whether `thief` is caught taking `item` from `trader` (the stealing chance, F044509,
    /// short of a roll, F050500). Caught: a trader in bed (+0x2f8 1) on a coin flip
    /// (F050501) only nearly wakes (EV_ALMOST_WOKE_UP, 47); else it stands up from stance 3 or 1,
    /// raises EV_THIEF_CAUGHT_STEALING_FROM_ME (8) and its squad tags the thief a temporary
    /// enemy (F040854 / F040853, tag 4). Below a chance of 0.98, the thief not caged:
    /// Thievery XP 20 x 2, or 80 x 2 when caught (F047469), only while the crime the thief is
    /// committing has under 10 left: Character +0x180 (0x140794967) is CharacterCrimes +0x90
    /// (the crimes at Character +0xf0, F046519 committing on +0xf0 and setting +0x180 to 20),
    /// the "Committing Crime!" time (F039272 0x1405d87af); none committed counts as under.
    pub fn stealing_caught(&mut self, thief: usize, trader: usize, item: &Item) -> bool {
        let out = |s: &Self, i: usize| s.folk[i].dead || s.folk[i].down;
        let watcher_out = out(self, trader) || self.folk[trader].carried_by.is_some() || self.folk[trader].prison.as_ref().is_some_and(|p| !p.out);
        let thievery = self.arena.f[thief].skills.level(StatsEnumerated::StatThieving);
        // (the rewrite's shop stock is never worn: +0x129 unset)
        let _ = item;
        let chance = stealing_chance(out(self, thief), thievery, watcher_out, false);
        let caught = self.rng.uniform() > chance;
        let mut xp = 80.0;
        if !caught {
            xp = 20.0;
        } else if self.folk[trader].bed.is_some() && self.rng.uniform() > 0.5 {
            self.bark(trader, thief, kenshi_ai::EventTrigger::EvAlmostWokeUp as i32);
        } else {
            self.bark(trader, thief, kenshi_ai::EventTrigger::EvThiefCaughtStealingFromMe as i32);
            self.tag_short(trader, thief, kenshi_ai::PerceptionShortTerm::StTemporaryEnemy);
        }
        if chance < 0.98 && !self.folk[thief].prison.as_ref().is_some_and(|p| !p.out) && self.folk[thief].crime.as_ref().map_or(true, |c| c.left < 10.0) {
            self.arena.f[thief].skills.train(StatsEnumerated::StatThieving, xp * 2.0, 1.0);
        }
        caught
    }

    /// @fn F043897
    ///
    /// A money item (item function 14) turned into the player's cats: its value (vtable +0x290
    /// with 1: (assumption) the stack's value), at least 1 ("Item quantity error" logged below
    /// that), added to the player's money with "{1,num} cats added.". Whether it was taken
    /// (not one in a container the player does not own).
    pub fn money_item(&mut self, item: &Item) -> bool {
        let mut n = item.value.saturating_mul(item.quantity as i32);
        if n < 1 {
            eprintln!("Item quantity error {}:{n}", item.name);
            n = 1;
        }
        self.money = self.money.saturating_add(n);
        self.messages.push(cats_added(n));
        true
    }

    /// Whether `item` is a money item (Item +0x124, "item function" 14, ITEM_MONEY).
    pub fn is_money(&self, item: &Item) -> bool {
        crate::shopping::item_function(&self.data, &item.record) == 14
    }

    /// Each one's equipment sections given their wearer (InventorySection +0xc0, the owner
    /// F040052 makes them with, F043598): its race and whether it is an animal, which the wear
    /// rules ask (kenshi_char::inventory::can_wear, F043867). (stand-in) Set once, the first
    /// step a character is about; a race changed later is not followed.
    ///
    /// The rewrite's kits are put on before the race is known, so what a newly given wearer may
    /// not wear comes off then: F040052 never gives a character the kit armour or backpack its
    /// race may not wear (the wear rules asked, 0x14062d1c8 / 0x14062d6a5), so it goes; (assumption)
    /// a player character's (a save from before the rules) goes to its main grid, else to nothing.
    pub fn sync_wearers(&mut self) {
        for id in 0..self.folk.len() {
            let inv = &self.folk[id].inventory;
            if !inv.sections.iter().any(|s| s.is_equipment() && s.wearer.is_none()) {
                continue;
            }
            let Some(race) = self.race_of(id) else { continue };
            let p = &mut self.folk[id];
            let wearer = kenshi_char::inventory::Wearer { race, animal: p.race.is_some() };
            let mut off = Vec::new();
            for s in p.inventory.sections.iter_mut().filter(|s| s.is_equipment()) {
                let mut i = 0;
                while i < s.items.len() {
                    if kenshi_char::inventory::can_wear(&s.items[i].item.record, &wearer.race, wearer.animal) {
                        i += 1;
                    } else {
                        off.push(s.items.remove(i).item);
                    }
                }
            }
            p.inventory.set_wearer(Some(wearer));
            if p.player {
                for item in off {
                    p.inventory.add(item, false);
                }
            }
        }
    }

    /// F042775's checks on an item let go over a section (`taker`'s section `to`): a backpack
    /// with things in it over a storage container (CONTAINER 0x2e) "Container cannot be placed
    /// here unless it is empty."; a section that does not take it (F043601 / F0391b2) "Invalid
    /// container type."; a worn section a character cannot wear it in "Can't wear that item."
    /// (the wear test of F01177f: (stand-in) the boots section disabled, F040014).
    pub fn drop_refusal(&self, taker: usize, to: usize, item: &Item) -> Option<Refusal> {
        let sec = self.inv(taker)?.sections.get(to)?;
        if item.contents.as_ref().is_some_and(|c| c.sections.iter().any(|s| !s.items.is_empty())) && (crate::loot::BOX_OWNER..crate::loot::BAG_OWNER).contains(&taker) {
            return Some(Refusal::ContainerNotEmpty);
        }
        if !sec.takes(item) {
            return Some(Refusal::InvalidContainer);
        }
        if sec.is_equipment() && taker < self.folk.len() && sec.slot == 9 && !self.boots_enabled(taker) {
            return Some(Refusal::CantWear);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_and_cats() {
        assert_eq!(Refusal::CantAfford.text(), "You can't afford that.");
        assert_eq!(Refusal::ContainerNotEmpty as u8, 0x11);
        assert_eq!(cats_added(1500), "1,500 cats added.");
        assert_eq!(cats_added(7), "7 cats added.");
    }

    #[test]
    fn range() {
        assert!(in_trading_range([0.0; 3], [999.0, 50.0, 0.0]));
        assert!(!in_trading_range([0.0; 3], [700.0, 0.0, 720.0]));
    }

    #[test]
    fn fencing() {
        let mut f = Fence { owner: Some("a".into()), trader_faction: Some("t".into()), thievery: 20.0, ..Default::default() };
        // not allied, from elsewhere: safe
        assert_eq!(fencing_chance(&f), 1.1);
        f.owners_town_here = true;
        assert_eq!(fencing_chance(&f), 0.4);
        f.thievery = 90.0;
        assert!((fencing_chance(&f) - 0.9).abs() < 1e-6);
        f.trader_faction = Some("a".into());
        assert!((fencing_chance(&f) - 0.45).abs() < 1e-6);
        f.seller_faction = Some("a".into());
        assert_eq!(fencing_chance(&f), 1.0);
        assert_eq!(fencing_chance(&Fence::default()), 1.0);
    }

    #[test]
    fn stealing() {
        assert_eq!(stealing_chance(false, 50.0, false, false), 0.5);
        assert_eq!(stealing_chance(false, 50.0, false, true), 0.375);
        assert_eq!(stealing_chance(false, 50.0, true, false), 1.0);
        assert_eq!(stealing_chance(true, 0.0, false, false), 1.0);
    }
}
