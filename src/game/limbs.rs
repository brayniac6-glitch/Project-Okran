//! Limbs (port_map `medical`): limbs lost to hits and robotic limbs put in their place.
//!
//! Specs: F040472 (a hit taking a limb below minus its most health loses it, `kenshi_char::
//! medical`), F040471 (a limb lost: its slot state 1; the character's toughness trained; a leg
//! lost knocks them down with chance 1 - toughness / 100; blood lost, 5 to 30), the options'
//! limb loss "Rare" (the default: only by a hit).
//! Robotic limbs (RobotLimbItem, a LIMB_REPLACEMENT made at an item level 0 .. 100, its quality
//! the level / 100, F022649): F022544 makes its most health (+0x268, lerp(quality, "HP",
//! "HP 1")), its unarmed damage bonus (+0x278) and its stat factors (+0x228, F022540 by the
//! level between "<skill> mult" and "<skill> mult 1"): every limb swimming; a leg ("slot" 52 /
//! 53) athletics and stealth; an arm strength, dexterity, thievery, lockpicking (by the
//! "thievery mult"s) and crossbows (the "ranged mult"s). The body takes them by its activities
//! (F040423, `kenshi_char::fitness`), swimming (F047058) and running (F047064).
//! The limbs window (Kenshi_LimbReplacementWindow, F022552) holds a section per limb, slot type
//! 50 .. 53, open only while the limb is lost (state 1) or robotic (state 2; the section's
//! +0xd0, F043598 -> F043576: a closed one takes nothing, F043603 / F043604; its other
//! readers are InventorySection's F043593 / F043606 .. F043608, no drawing found); a robotic
//! limb put in it goes on at once (F022723 -> F040432), taken out comes off (F022724 ->
//! F040432): no doctor, bed or task.

use crate::sim::Sim;
use kenshi_char::StatsEnumerated;
use kenshi_char::inventory::Item;
use kenshi_data::GameData;

/// The limb slots: left arm, right arm, left leg, right leg (Kenshi_LimbReplacementWindow's
/// left_arm_replace, right_arm_replace, left_leg_replace, right_leg_replace).
pub const SLOT_NAMES: [&str; 4] = ["left arm", "right arm", "left leg", "right leg"];

/// The limb slot (0 .. 3) a LIMB_REPLACEMENT goes in: its "slot" (50 left arm, 51 right arm,
/// 52 left leg, 53 right leg; the limbs window's sections' slot types, F022552).
pub fn item_slot(item: &Item) -> Option<usize> {
    (50..=53).contains(&item.slot).then(|| (item.slot - 50) as usize)
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + (b - a) * t
}

/// @fn F022540
///
/// A robotic limb's factor at item level `level` from its worst `a` to its best `b`: a straight
/// lerp by level / 100, unless the worst is below 1 and the best at least 1: then from the worst
/// to 1 over levels 5 .. 40 and from 1 to the best over levels 40 .. 95 (each clamped).
pub fn limb_factor(level: i32, a: f32, b: f32) -> f32 {
    if b < 1.0 || a >= 1.0 {
        return lerp(level as f32 * 0.01, a, b);
    }
    if level < 40 {
        lerp(((level as f32 - 5.0) / (40.0 - 5.0)).clamp(0.0, 1.0), a, 1.0)
    } else {
        lerp(((level as f32 - 40.0) / (95.0 - 40.0)).clamp(0.0, 1.0), 1.0, b)
    }
}

/// The stat factors (RobotLimbItem +0x228, F022544) LIMB_REPLACEMENT `r` gives at item level
/// `level`, by stat id.
pub fn limb_mults(r: &GameData, level: i32) -> Vec<(i32, f32)> {
    use StatsEnumerated::*;
    let f = |k: &str| r.floats.get(k).copied().or_else(|| r.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
    let m = |k: &str| limb_factor(level, f(&format!("{k} mult")), f(&format!("{k} mult 1")));
    let mut v = vec![(StatSwimming as i32, m("swimming"))];
    if matches!(r.ints.get("slot"), Some(52 | 53)) {
        v.push((StatAthletics as i32, m("athletics")));
        v.push((StatStealth as i32, m("stealth")));
    } else {
        v.push((StatStrength as i32, m("strength")));
        v.push((StatDexterity as i32, m("dexterity")));
        v.push((StatThieving as i32, m("thievery")));
        v.push((StatLockpicking as i32, m("thievery")));
        v.push((StatCrossbows as i32, m("ranged")));
    }
    v
}

/// A robotic limb's most health (+0x268, F022544): lerp(quality, "HP", "HP 1").
pub fn limb_hp(r: &GameData, quality: f32) -> f32 {
    let i = |k: &str| r.ints.get(k).copied().unwrap_or(0) as f32;
    lerp(quality * 0.01, i("HP"), i("HP 1"))
}

/// A robotic limb's unarmed damage bonus (+0x278, F022544): int(lerp(quality, "unarmed damage
/// bonus", "unarmed damage bonus 1")).
pub fn limb_unarmed(r: &GameData, quality: f32) -> i32 {
    let f = |k: &str| r.floats.get(k).copied().or_else(|| r.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
    lerp(quality * 0.01, f("unarmed damage bonus"), f("unarmed damage bonus 1")) as i32
}

impl Sim {
    /// @fn F022545
    ///
    /// A limb's look as it is cut from person `id` of race `race`: its skin one minus their
    /// appearance's "Skin Tone", its blood their race's "blood colour" (0xRRGGBB; none: black),
    /// its scale for the game to set from their bone (`LimbLook::scale`).
    /// The sim keeps no appearance (the game's looks hold the "Skin Tone"): the skin here is
    /// Kenshi's default, white, so 0 (no tint), and the game sets it from the look as it takes
    /// the drop (`limb_drops`).
    pub fn limb_look(&self, id: usize, race: Option<&str>) -> kenshi_char::inventory::LimbLook {
        let _ = id;
        let tone = [1.0f32; 3];
        let c = race.and_then(|r| self.data.get(r)).and_then(|r| r.ints.get("blood colour").copied()).unwrap_or(0) as u32;
        kenshi_char::inventory::LimbLook {
            skin: tone.map(|t| 1.0 - t),
            blood: [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0],
            scale: [1.0; 3],
            timeout: 0.0,
        }
    }

    /// The body part (index) of person `id` in limb slot `slot`, by its LOCATIONAL_DAMAGE name.
    pub fn limb_part(&self, id: usize, slot: usize) -> Option<usize> {
        let (arm, left) = (slot < 2, slot % 2 == 0);
        self.arena.f[id].medical.parts.iter().position(|p| {
            let name = self.data.get(&p.id).map_or(String::new(), |r| r.name.to_lowercase());
            (if arm { p.kind == 2 } else { p.kind == 1 }) && name.contains(if left { "left" } else { "right" })
        })
    }

    /// Whether person `id` has lost the limb in `slot` (and has nothing in its place).
    pub fn limb_lost(&self, id: usize, slot: usize) -> bool {
        self.limb_part(id, slot).is_some_and(|i| self.arena.f[id].medical.parts[i].slot == 1)
    }

    /// Put robotic limb `item` in its slot of person `id`: where the limb is lost (its section in
    /// the limbs window open, state 1, and empty).
    pub fn attach_limb(&mut self, id: usize, item: Item) -> Result<(), Item> {
        let Some(slot) = item_slot(&item) else { return Err(item) };
        if !self.limb_lost(id, slot) || self.folk[id].limbs[slot].is_some() {
            return Err(item);
        }
        self.set_robot_limb(id, slot, Some(item));
        Ok(())
    }

    /// Take the robotic limb out of `slot` of person `id`: the limb is lost again.
    pub fn detach_limb(&mut self, id: usize, slot: usize) -> Option<Item> {
        self.folk[id].limbs[slot].as_ref()?;
        self.set_robot_limb(id, slot, None)
    }

    /// @fn F040432
    ///
    /// MedicalSystem::setRobotLimb (keep 0, as the limbs window calls it, F022723 / F022724):
    /// with a limb, the slot robotic (state 2) and the part takes it on (F040416: its most health
    /// (+0x54) the limb's HP, its wear and stun the limb's, its flesh its most health less the
    /// wear less the limb's damage, at most its most health less the wear); with none, the slot
    /// lost (state 1, the race's stump drawn) and the part gives its limb back (F040416: the
    /// limb's damage its most health less wear less flesh, its wear and stun the part's; the
    /// part's most health and flesh 5, wear and stun 0), and taking off the left arm (slot 0)
    /// puts down anyone carried (F039243). Returns the limb taken off.
    pub fn set_robot_limb(&mut self, id: usize, slot: usize, item: Option<Item>) -> Option<Item> {
        let i = self.limb_part(id, slot)?;
        let old = self.folk[id].limbs[slot].take();
        let p = &mut self.arena.f[id].medical.parts[i];
        let old = old.map(|mut it| {
            it.robot = Some(kenshi_char::inventory::RobotWear { dam: (p.max_a - p.max_loss) - p.flesh, wear: p.max_loss, stun: p.stun });
            it
        });
        match item {
            Some(it) => {
                let r = self.data.get(&it.record);
                let w = it.robot.unwrap_or_default();
                p.slot = 2;
                p.robotic = true;
                p.max_a = r.map_or(p.max_a, |r| limb_hp(r, it.quality));
                p.max_loss = w.wear;
                p.stun = w.stun;
                let most = p.max_a - p.max_loss;
                p.flesh = (most - w.dam).min(most);
                p.limb_mults = r.map_or(Vec::new(), |r| limb_mults(r, it.quality as i32));
                p.update_frac();
                self.folk[id].limbs[slot] = Some(it);
            }
            None => {
                p.slot = 1;
                p.robotic = false;
                p.limb_mults.clear();
                p.max_a = 5.0;
                p.flesh = 5.0;
                p.max_loss = 0.0;
                p.stun = 0.0;
                p.update_frac();
                if slot == 0 && self.folk[id].carrying.is_some() {
                    self.order_drop(&[id]);
                }
            }
        }
        old
    }

    /// Person `id`'s robotic limbs' stat factors on their parts again (a load: the parts as saved,
    /// the factors from the limbs).
    pub(crate) fn limb_mults(&mut self, id: usize) {
        for slot in 0..4 {
            let Some(i) = self.limb_part(id, slot) else { continue };
            let m = self.folk[id].limbs[slot].as_ref().and_then(|it| self.data.get(&it.record).map(|r| limb_mults(r, it.quality as i32)));
            self.arena.f[id].medical.parts[i].limb_mults = m.unwrap_or_default();
        }
    }

    /// @fn F040471
    ///
    /// The limbs hits severed this tick: blood lost, toughness trained, a leg's loss knocking
    /// them down by chance, a message, and the limb dropped: the race's "severed limbs" item for
    /// the slot (its first value the slot: left arm 0, right arm 1, left leg 2, right leg 3)
    /// dropped with physics on (Item vtable 0x228, F043877 setting +0x1da) at the part's "bone
    /// name 2" bone (`limb_drops`, the game's to place). Not for one being carried (Character
    /// vtable 0x248).
    pub fn limb_tick(&mut self) {
        for id in 0..self.folk.len() {
            let severed = std::mem::take(&mut self.arena.f[id].medical.severed);
            if self.folk[id].carried_by.is_some() {
                continue;
            }
            for i in severed {
                // bloodSpray (F044504) with a damage of cut 100: the largest splash
                // ((assumption) its side argument, left unset by the call, none of 2 / 4 / 8)
                if self.arena.sh.sprays.len() < 256 {
                    self.arena.sh.sprays.push((None, id, 100.0));
                }
                // the limb as an item, lying where they stand until the game puts it at the bone
                let slot = (0..4).find(|&s| self.limb_part(id, s) == Some(i));
                // (one with no character record, as the harness's squad: Greenlander, `race_of`'s
                // own fallback race)
                let race = self.race_of(id).or_else(|| self.data.of_type(kenshi_data::ItemType::Race).find(|r| r.name == "Greenlander").map(|r| r.string_id.clone()));
                let record = slot.and_then(|s| {
                    let r = self.data.get(race.as_ref()?)?;
                    r.refs("severed limbs").iter().find(|(_, v)| v.first() == Some(&(s as i32))).map(|(sid, _)| sid.clone())
                });
                if std::env::var("KENSHI_RAGDOLL_DEBUG").is_ok() {
                    eprintln!("limb lost by {id}: part {i} slot {slot:?} race {race:?} item {record:?}");
                }
                if let Some(rec) = record.and_then(|sid| self.data.get(&sid)) {
                    let mut item = kenshi_char::inventory::Item::from_record(rec, 1);
                    item.limb = Some(self.limb_look(id, race.as_deref()));
                    self.next_ground += 1;
                    let at = self.folk[id].mover.position_units();
                    self.ground.push(crate::loot::GroundItem { id: self.next_ground, item, at, yaw: 0.0 });
                    self.limb_drops.push((self.next_ground, id, i));
                    // (with no game to take them, the queue keeps only the newest)
                    if self.limb_drops.len() > 32 {
                        self.limb_drops.remove(0);
                    }
                }
                let kind = self.arena.f[id].medical.parts[i].kind;
                let loss = 5.0 + self.rng.uniform() * 25.0;
                self.arena.f[id].medical.blood -= loss;
                self.arena.f[id].skills.train(StatsEnumerated::StatToughness, 3.0, 1.0);
                if kind == 1 {
                    let tough = self.arena.f[id].level(StatsEnumerated::StatToughness);
                    if self.rng.uniform() < (1.0 - tough * 0.01).clamp(0.0, 1.0) {
                        self.knock_out(id);
                    }
                }
                // the character's own bark; Kenshi puts up no notice of its own for a lost limb
                // (no such text in kenshi_x64.exe or the data; the "Missing a limb" tutorial
                // aside)
                self.bark(id, id, if kind == 1 { crate::speech::EV_LOST_LEG } else { crate::speech::EV_LOST_ARM });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factors_by_level() {
        // Skeleton Arm's dexterity 0.75 .. 1.25: 1 from level 40, the worst at 5 and below,
        // the best from 95
        assert_eq!(limb_factor(5, 0.75, 1.25), 0.75);
        assert_eq!(limb_factor(40, 0.75, 1.25), 1.0);
        assert_eq!(limb_factor(95, 0.75, 1.25), 1.25);
        assert!((limb_factor(20, 0.75, 1.25) - (0.75 + 0.25 * 15.0 / 35.0)).abs() < 1e-6);
        // both sides of 1: a straight lerp by level / 100 (Skeleton Arm's thievery 0.75 .. 0.9)
        assert!((limb_factor(60, 0.75, 0.9) - 0.84).abs() < 1e-6);
        assert!((limb_factor(50, 1.0, 1.2) - 1.1).abs() < 1e-6);
    }

    #[test]
    fn stats_by_slot() {
        let mut r = GameData::default();
        r.ints.insert("slot".into(), 52);
        r.floats.insert("athletics mult".into(), 0.4);
        r.floats.insert("athletics mult 1".into(), 1.1);
        let leg: Vec<i32> = limb_mults(&r, 40).iter().map(|m| m.0).collect();
        assert_eq!(leg, vec![23, 17, 16]);
        r.ints.insert("slot".into(), 50);
        let arm: Vec<i32> = limb_mults(&r, 40).iter().map(|m| m.0).collect();
        assert_eq!(arm, vec![23, 1, 18, 10, 37, 35]);
    }
}
