//! The stats' texts and breakdowns: the stats table (F047300: each stat's name and
//! description, the window's groups), the stats window's description panels (F047302: what a
//! stat affects and how it is trained, F047294: the race's XP bonus, F047303: the way to the
//! next level, the muscle note and the description) and the stat breakdowns the main panel's
//! tooltips show (F047091: a skill's penalties and total, F047090: the stealth level's).
//!
//! Lines are the tooltip lines `tooltip_ui` lays out ("label\tvalue\tcolour", a line without a
//! tab a paragraph; MyGUI colour tags in either side).
use bevy::prelude::*;
use kenshi_char::StatsEnumerated::{self, *};
use kenshi_game::sim::Sim;

use super::hud_ui;

/// A stat as F047300 registers it (F047297: its id, its key, its name, its description; the
/// fourth argument, StatInfo +0x80, 1 for every stat the window lists).
pub struct StatInfo {
    pub stat: StatsEnumerated,
    pub name: &'static str,
    pub description: &'static str,
}

const fn s(stat: StatsEnumerated, name: &'static str, description: &'static str) -> StatInfo {
    StatInfo { stat, name, description }
}

/// @fn F047300
///
/// The stats' names and descriptions (the stat info map 0x142134e40). Survival (0x21) is
/// registered with no description and is in no group, so the window never lists it.
/// Toughness's description has its "{1}" and "{2}" filled with the colour strings #afa68b and
/// #140806 (0x141f49248, 0x141f49270).
pub const STATS: &[StatInfo] = &[
    s(StatStrength, "Strength", "Your physical strength determines your ability to use heavy weapons and armour without tiring, and to carry heavy loads, including your wounded comrades. Strength affects the blunt damage you do with heavy weapons, hacking-type blades, and while unarmed. It is trained faster by using heavier weapons in battle, or by travelling around with a very heavy inventory or encumbrance."),
    s(StatToughness, "Toughness", "Toughness is both physical and mental. It's how you survive out in the desert. Physically it's your ability to take a beating and survive. You will also take less damage, and will be less likely to stumble when hit by a weaker attack. Mentally it's an attitude forged from harsh experience. Do you pass out from your wounds like a sissy, or do you force yourself to struggle to your feet again? Do you panic and bleed out or can you stay calm enough to lower your heart rate and let the blood clot?\n -Bonuses if you are fighting while critically wounded\n -Once your health drops below your #afa68b KO point #140806your health becomes critical and you won't be able to get back up again. You will go into a coma and need healing."),
    s(StatDexterity, "Dexterity", "Dexterity affects the speed and quality of your sword work. Your sword cuts will do more damage, your attacks and blocks will be faster.  It also helps with handling and reloading ranged weapons."),
    s(StatPerception, "Perception", "Your perception affects your general accuracy with all ranged weapons, including your ability to hit moving targets at long range."),
    s(StatKatanas, "Katanas", "Affects damage. Katanas are a common weapon, and their quality varies greatly. Most are scavenged goods but some are newly manufactured. They are light and fast, with an emphasis on cutting damage, but are less effective against armoured opponents."),
    s(StatSabres, "Sabres", "Affects damage. A sabre is a heavy blade designed for heavy slashing damage. The heavier blade makes them a little slower than katanas, but they are still fast and are effective against armoured opponents."),
    s(StatHackers, "Hackers", "Affects damage. The Holy Nation prefer them for their advantage when fighting against mechanical enemies. A blunt, thick blade designed to chop through armour, a hacker is heavier than a regular sword and more effective against armoured opponents."),
    s(StatHeavyweapons, "Heavy weapons", "Affects damage. Most normal people struggle to even lift a full-weight heavy blade, and they require great strength to use effectively. A heavy weapon can cut a man in half though, and they are very effective against groups of weaker enemies."),
    s(StatBlunt, "Blunt", "Affects damage. Blunt weapon damage breaks bones, disables limbs, and temporarily stuns organs. They are especially effective against robots and armoured opponents."),
    s(StatPolearms, "Polearms", "Affects damage. An unconventional weapon, polearms have incredible reach and give an advantage when fighting groups of enemies, as they hit multiple targets in one swing. They can be very effective in the right hands, and are especially good against animals."),
    s(StatTurrets, "Turrets", "Skill at shooting with defensive weapon turrets. Affects accuracy, reload speed, and target acquisition."),
    s(StatCrossbows, "Crossbows", "Skill at shooting with crossbows. Affects accuracy, reload speed, and target acquisition."),
    s(StatMeleeAttack, "Melee attack", "This is your general skill in melee combat. It governs your chance to successfully land a hit on your opponent, and the speed of your attacks. It is trained by attacking opponents, and trains faster when fighting stronger opponents."),
    s(StatMeleeDefence, "Melee defence", "This is your ability to perceive and defend against attacks from opponents. By increasing this skill, you will be able to block more efficiently. It is trained by blocking attacks from opponents, and trains faster when fighting stronger opponents."),
    s(StatMartialarts, "Martial arts", "A rare skill in this day and age, warriors only consider it a last resort. At normal skill levels, an unarmed fighter will be outclassed by an armed one, but there are rumours of masters of the art who can match an armed opponent, and even disarm them. It is trained by fighting unarmed."),
    s(StatDodge, "Dodge", "The ability to evade attacks without blocking.  You need to stay light and fast.  If you are encumbered or wearing heavy armour your dodge skill will suffer."),
    s(StatFriendlyFire, "Precision shooting", "When using ranged weapons, this is your ability to avoid accidentally shooting your allies. Nothing will get you killed faster than a trigger-happy friend with a crossbow."),
    s(StatStealth, "Stealth", "The ability to move around undetected. Enables you to sneak around, steal things and pick locks without anybody noticing. Also invaluable for escaping hostile imprisonment. Breaking out of a cage is all well and good, but you won't get much further without stealth. Much more effective in the darkness. Injuries will hinder your effective stealthiness, although your toughness level can counteract this."),
    s(StatLockpicking, "Lockpicking", "The ability to pick locks, open doors and safes. More importantly however, it's also used to break OUT of cages and shackles, so even honest folk would do well to train it up."),
    s(StatThieving, "Thievery", "The ability to steal things from containers, safes, storage boxes and people."),
    s(StatAssassination, "Assassination", "If you are in stealth mode you can sneak up behind people and knock them out. This skill determines how successful you are at this, and also your chance of resisting someone else's attempt."),
    s(StatAthletics, "Athletics", "This is your ability to run faster. Very useful for thieves, scouts and assassins. It is improved by running around with a light inventory."),
    s(StatSwimming, "Swimming", "This is your ability to swim faster and further without drowning."),
    s(StatSurvival, "Survival", ""),
    s(StatMedic, "Field medic", "This skill saves lives and allows you to stop bleeding wounds and jury-rig critical injuries, allowing your wounded comrades to get back up and walk to a doctor. Also used for crafting medical supplies."),
    s(StatEngineering, "Engineer", "The skill at building and repairing structures."),
    s(StatSmithingWeapon, "Weapon smith", "The ability to craft higher quality weapons, in a shorter space of time."),
    s(StatSmithingArmour, "Armour smith", "The ability to craft higher quality gear and armour, in a shorter space of time."),
    s(StatSmithingBow, "Crossbow smith", "The ability to craft higher quality crossbows and bolts, in a shorter space of time."),
    s(StatRobotics, "Robotics", "The equivalent of a medical skill for anything or anyone robotic. Used for repairs."),
    s(StatScience, "Science", "Affects skill at prospecting, and researching new technologies."),
    s(StatLabouring, "Labouring", "Skill at general manual labour work such as mining and using simple machinery."),
    s(StatFarming, "Farming", "Knowledge of farming crops.  This not only affects the speed that you can gather your crops, it also affects the amount that you get."),
    s(StatCooking, "Cooking", "Skill at cooking food and brewing drinks."),
];

/// A stat's info, if F047300 registers it.
pub fn info(stat: StatsEnumerated) -> Option<&'static StatInfo> {
    STATS.iter().find(|i| i.stat == stat)
}

/// @fn F047300
///
/// The attributes list (0x14201fe28): the AttributesPanel's rows.
pub const ATTRIBUTES: [StatsEnumerated; 4] = [StatStrength, StatToughness, StatDexterity, StatPerception];

/// @fn F047300
///
/// The skill groups (0x14201fe48, 0x50 a group): the group's type, its name and its stats, in
/// order. F047304 puts type 1 in Skills1Panel, 2 and 7 in Skills2Panel, 3 and 4 in
/// Skills3Panel, 5 and 6 in Skills4Panel.
pub const GROUPS: [(i32, &str, &[StatsEnumerated]); 7] = [
    (1, "Weapons", &[StatKatanas, StatSabres, StatHackers, StatHeavyweapons, StatBlunt, StatPolearms]),
    (2, "Combat", &[StatMeleeAttack, StatMeleeDefence, StatDodge, StatMartialarts]),
    (7, "Ranged", &[StatTurrets, StatCrossbows, StatFriendlyFire]),
    (3, "Thievery", &[StatStealth, StatLockpicking, StatThieving, StatAssassination]),
    (4, "Athletics", &[StatAthletics, StatSwimming]),
    (5, "Sciences", &[StatMedic, StatEngineering, StatRobotics, StatScience]),
    (6, "Trades", &[StatSmithingWeapon, StatSmithingArmour, StatSmithingBow, StatLabouring, StatFarming, StatCooking]),
];

/// @fn F047304
///
/// The skills panel (1 .. 4) a group's type goes to; none for any other type.
pub fn column(kind: i32) -> Option<usize> {
    match kind {
        1 => Some(1),
        2 | 7 => Some(2),
        3 | 4 => Some(3),
        5 | 6 => Some(4),
        _ => None,
    }
}

/// "{1,num}" of a float: (assumption) the formatter rounds it to a whole number.
fn n(v: f32) -> String {
    hud_ui::num(v.round() as i64)
}

/// A whole number as "{1,num}" (thousands separated).
fn i(v: i32) -> String {
    hud_ui::num(v as i64)
}

/// The fitness flags a stat's buffed level asks with (F047040's default case, all of them).
fn fit(sim: &Sim, id: usize, stat: i32, with: kenshi_char::fitness::Considering) -> f32 {
    let f = &sim.arena.f[id];
    let mods = kenshi_char::fitness::Mods { dexterity: f.gear.dexterity, damage_output: f.gear.damage_output, ranged: f.gear.ranged, ..Default::default() };
    f.medical.fitness(stat, f.body.animal, f.ko_point(), with, &mods)
}

/// F040433's flags as the strength and dexterity levels ask: hunger, the parts, the limbs and
/// the armour's mods (1, 1, 0, 1, 0, 1).
const STRENGTH_FLAGS: kenshi_char::fitness::Considering = kenshi_char::fitness::FOR_DAMAGE;

/// F040433 with one flag alone (F047091's lines).
fn only(hunger: bool, parts: bool, weariness: bool, limbs: bool, effort: bool, mods: bool) -> kenshi_char::fitness::Considering {
    kenshi_char::fitness::Considering { hunger, parts, weariness, limbs, effort, mods }
}

/// @fn F047035
///
/// The stealth level (0 .. 1): stealth (+0xa4); buffed, x 0.75 carrying someone (+0x348), x 2
/// crawling (vtable 0x368), x the load factor (+0x190), the medical +0xb4, the armour's stealth
/// mult (+0x3c) and the legs' limbs factor (F040423, activity 0x10); x 0.01, within 0 .. 1.
/// (not ported) MedicalSystem +0xb4: taken as 1.
pub fn stealth_level(sim: &Sim, id: usize, buffed: bool) -> f32 {
    let f = &sim.arena.f[id];
    let p = &sim.folk[id];
    let mut v = f.level(StatStealth);
    if buffed {
        if p.carrying.is_some() {
            v *= 0.75;
        }
        if f.prone() {
            v *= 2.0;
        }
        v *= load(sim, id) * f.gear.stealth * f.medical.limbs_factor(0x10, f.body.animal, f.ko_point());
    }
    (v * 0.01).clamp(0.0, 1.0)
}

/// The load factor (CharStats +0x190, F047034) as the rewrite keeps it for the person.
fn load(sim: &Sim, id: usize) -> f32 {
    let p = &sim.folk[id];
    let f = &sim.arena.f[id];
    let ec = kenshi_char::encumbrance::EncumbranceConstants::default();
    let strength = kenshi_char::encumbrance::strength_level(f.level(StatStrength), 1.0);
    kenshi_char::encumbrance::load(kenshi_char::encumbrance::carried_weight(p.inventory.weight(), p.carrying.is_some(), &ec), 1.0, strength, &ec)
}

/// @fn F047040
///
/// A stat's level: `base` the field (strength and dexterity times the maturity, +0x34;
/// stealth its field), else buffed: the field times the body's fitness for the stat
/// (F040433, everything considered; strength and dexterity without the weariness and the
/// effort), perception with the armour's bonus (+0x30) added first, stealth the stealth level
/// (F047035) x 100.
pub fn level(sim: &Sim, id: usize, stat: StatsEnumerated, base: bool) -> f32 {
    let f = &sim.arena.f[id];
    match stat {
        StatStrength if base => f.strength_level(),
        StatStrength => fit(sim, id, 1, STRENGTH_FLAGS) * f.strength_level(),
        StatDexterity if base => f.level(stat) * f.body.maturity,
        StatDexterity => fit(sim, id, 0x12, STRENGTH_FLAGS) * f.level(stat) * f.body.maturity,
        StatStealth if !base => stealth_level(sim, id, true) * 100.0,
        _ if base => f.level(stat),
        StatPerception => (f.gear.perception as f32 + f.level(stat)) * fit(sim, id, stat as i32, kenshi_char::fitness::FOR_LEVEL),
        _ => f.level(stat) * fit(sim, id, stat as i32, kenshi_char::fitness::FOR_LEVEL),
    }
}

/// @fn F047081
///
/// A bonus as a tooltip value: "+n" over 0, else "n", in its colour (F043426: #a8b774 a
/// bonus, #59231a a penalty, none at 0).
fn bonus(v: i32, suffix: &str) -> String {
    let c = match v {
        v if v > 0 => "g",
        v if v < 0 => "r",
        _ => "",
    };
    if v < 1 { format!("{}{suffix}\t{c}", i(v)) } else { format!("+{}{suffix}\t{c}", i(v)) }
}

/// @fn F047091
///
/// A skill's breakdown (the main panel's stat tips, the state panel's job skill): "{name}
/// skill:" its level (F047040 unbuffed); then each of what lowers it, as a percentage in
/// #59231a when above 0: "Injuries:" (F040433 by the parts alone), "Hunger:" (by the hunger),
/// "Weather:" (the effort flag), "Working in darkness:" (the weariness flag), "Robotics:" (the
/// limbs' factor); strength: "Missing arm penalty:" 34% unless both arms are in use
/// (MedicalSystem +0x165 / +0x166); perception: "Armour/equipment:" the armour's perception
/// bonus (+0x30) when any; any other: "Armour/equipment:" the armour's mod as a bonus (F047081
/// with "%"); then "Total:" the buffed level.
/// (not ported) The weather's and the darkness' shares (fitness's effort and weariness flags)
/// are 1 in the rewrite, so those lines never show; a robotic limb's bonus (the "Robotics:" /
/// "Limbs disabled:" line in #a8b774) needs the robotic limbs' factors, 1 here.
pub fn breakdown(sim: &Sim, id: usize, stat: StatsEnumerated, name: &str) -> Vec<String> {
    let mut lines = vec![format!("{name} skill:\t{}\t", i(level(sim, id, stat, true) as i32))];
    let s = stat as i32;
    let pct = |c: kenshi_char::fitness::Considering| ((1.0 - fit(sim, id, s, c)) * 100.0) as i32;
    for (label, c) in [
        ("Injuries:", only(false, true, false, false, false, false)),
        ("Hunger:", only(true, false, false, false, false, false)),
        ("Weather:", only(false, false, false, false, true, false)),
        ("Working in darkness:", only(false, false, true, false, false, false)),
        ("Robotics:", only(false, false, false, true, false, false)),
    ] {
        let v = pct(c);
        if 0 < v {
            lines.push(format!("{label}\t-{}%\tr", i(v)));
        }
    }
    let f = &sim.arena.f[id];
    match stat {
        StatStrength => {
            let (a, b) = f.medical.arms_usable(f.body.animal, f.ko_point());
            if !(a && b) {
                lines.push(format!("Missing arm penalty:\t-{}%\tr", ((1.0f32 - 0.66) * 100.0) as i32));
            }
        }
        StatPerception => {
            if f.gear.perception != 0 {
                lines.push(format!("Armour/equipment:\t{}", bonus(f.gear.perception, "")));
            }
        }
        _ => {
            let v = pct(only(false, false, false, false, false, true));
            if v != 0 {
                lines.push(format!("Armour/equipment:\t{}", bonus(-v, "%")));
            }
        }
    }
    lines.push(format!("Total:\t{}\t", i(level(sim, id, stat, false) as i32)));
    lines
}

/// @fn F047090
///
/// The stealth line's breakdown (the state panel's "Stealth:" while sneaking): "Stealth
/// skill:", "Max speed:" (lerp(the stealth level's share of 0.1 .. 0.9, 12, the run speed
/// +0x17c) in mph), "XP rate:" (F047471: CharStats +0x170 x 100); crawling "Crawling: +100%"
/// in #a8b774 and nothing more; else "Carrying something: -25%", "Encumbrance:" (1 - the load
/// factor, its label #afa68b), "Injuries:" (MedicalSystem +0xb4), "Armour/equipment:" (the
/// armour's stealth mult), "Robotics:" (the robotic legs' stealth); then "Total:" the stealth
/// level x 100.
/// (not ported) The stealth XP rate (+0x170, set by the stealth training F047462, which the
/// rewrite has not) shows 0%; MedicalSystem +0xb4 and the robotic legs' factors are 1.
pub fn stealth_breakdown(sim: &Sim, id: usize) -> Vec<String> {
    let f = &sim.arena.f[id];
    let p = &sim.folk[id];
    let mut lines = vec![format!("Stealth skill:\t{}\t", i(f.level(StatStealth) as i32))];
    let share = kenshi_char::medical::invlerp(stealth_level(sim, id, true), 0.1, 0.9).max(0.0);
    let speed = kenshi_char::medical::lerp(share, 12.0, p.own_speed);
    lines.push(format!("Max speed:\t{} mph\t", i((speed * 0.223694) as i32)));
    lines.push(format!("XP rate:\t{}%\t", i(0)));
    if p.carrying.is_some() {
        lines.push("Carrying something:\t-25%\tr".into());
    }
    if f.prone() {
        lines.push("Crawling:\t+100%\tg".into());
    } else {
        let l = load(sim, id);
        if l < 1.0 {
            lines.push(format!("#afa68bEncumbrance:\t#59231a-{}%\t", i(((1.0 - l) * 100.0) as i32)));
        }
        let g = f.gear.stealth;
        if 1.0 < g {
            lines.push(format!("Armour/equipment:\t+{}%\tg", i(((g - 1.0) * 100.0) as i32)));
        } else if g < 1.0 {
            lines.push(format!("Armour/equipment:\t{}%\tr", i(((g - 1.0) * 100.0) as i32)));
        }
    }
    lines.push(format!("Total:\t{}\t", i((stealth_level(sim, id, true) * 100.0) as i32)));
    lines
}

/// The XP rate the race gives a stat (RaceData +0xa0, F033689), 1 for most.
fn race_mult(sim: &Sim, id: usize, stat: StatsEnumerated) -> f32 {
    sim.arena.f[id].skills.race_xp.get(&stat).copied().unwrap_or(1.0)
}

/// @fn F047294
///
/// The race's XP bonus line, when its multiplier for the stat is not 1: "-Racial XP Bonus:"
/// and "x" the multiplier to three places, both in #a8b774 over 1, #59231a under.
fn racial(sim: &Sim, id: usize, stat: StatsEnumerated) -> Option<String> {
    let m = race_mult(sim, id, stat);
    (m != 1.0).then(|| {
        let c = if m <= 1.0 { "#59231a" } else { "#a8b774" };
        format!("-Racial XP Bonus:\tx{m:.3}\t{c}")
    })
}

/// A heading line ("Stats Affected:", "Ways To Train:", ...) in #afa68b.
fn heading(s: &str) -> String {
    format!("{s}\t\tk")
}

/// A "-" line with no value.
fn dash(s: &str) -> String {
    format!("-{s}\t\t")
}

/// A "-" line with a value.
fn dash_v(s: &str, v: String) -> String {
    format!("-{s}\t{v}\t")
}

/// @fn F047084
///
/// A work skill's rate as F047084 writes it: medic lerp(medic / 100, 1, 15) x "medic speed
/// mult" "{:.2}x"; turrets F033798 x 100 "%"; thievery and lockpicking the buffed level (in a
/// cage, Character +0x2f8 2: the level - 10 and " (-10)" in #492620); any other the operator's
/// multiplier (F047049: 0.5 + 0.9 x the buffed level / 100) "{:.2}x".
fn work_rate(sim: &Sim, id: usize, stat: StatsEnumerated) -> String {
    match stat {
        StatThieving | StatLockpicking => {
            let v = level(sim, id, stat, false) as i32;
            if sim.folk[id].prison.as_ref().is_some_and(|pr| !pr.out) { format!("{}#492620 ({})", i(v - 10), i(-10)) } else { i(v) }
        }
        StatMedic => {
            let v = kenshi_char::medical::lerp(sim.arena.f[id].level(StatMedic) * 0.01, 1.0, 15.0) * kenshi_char::medical::FirstAidConstants::default().speed;
            format!("{v:.2}x")
        }
        StatTurrets => format!("{}%", i((turret_accuracy(sim, id, stat) * 100.0) as i32)),
        _ => format!("{:.2}x", kenshi_game::production::skill_mult(Some(level(sim, id, stat, false)))),
    }
}

/// @fn F033798
///
/// A ranged shooter's accuracy: (the stat's buffed level + perception's) x 0.005.
fn turret_accuracy(sim: &Sim, id: usize, stat: StatsEnumerated) -> f32 {
    level(sim, id, stat, false) * 0.005 + level(sim, id, StatPerception, false) * 0.005
}

/// The swing's damage (F047066 attackDamage against no target: cut + blunt + pierce), the
/// cut damage (F047014) and the blunt damage (F047016).
pub fn damages(sim: &Sim, id: usize) -> (f32, f32, f32) {
    let f = &sim.arena.f[id];
    let sh = &sim.arena.sh;
    let att = f.wielded.attacker(
        f.weapon_skill(),
        (f.level(StatDexterity), f.fitness(kenshi_char::fitness::DEXTERITY)),
        (f.strength_level(), f.fitness(kenshi_char::fitness::STRENGTH)),
        f.body.maturity,
    );
    let un = kenshi_combat::attack::Unarmed {
        level: f.martial(),
        toughness: f.level(StatToughness),
        toughness_scale: f.body.maturity,
        unarmed_damage_mult: sh.unarmed_mult,
        limbs: f.fitness(kenshi_char::fitness::STRENGTH),
        char_factor: f.strength_level(),
    };
    let h = kenshi_combat::attack::attack_damage(&f.wielded, &att, &sh.cc, &un, None, f.gear.damage_output);
    (h.cut + h.blunt + h.pierce, kenshi_combat::cut_damage(&att, &sh.cc), kenshi_combat::blunt_damage(&att, &sh.cc))
}

/// Toughness x the maturity x 0.01, the share the toughness curves read.
fn toughness_share(sim: &Sim, id: usize) -> f32 {
    let f = &sim.arena.f[id];
    f.stats.toughness * f.stats.toughness_scale * 0.01
}

/// @fn F040405
///
/// The wound degeneration speed: lerp(toughness share, "degeneration mult 1", "... 99").
pub fn wound_speed(sim: &Sim, id: usize) -> f32 {
    let mc = &sim.arena.sh.mc;
    kenshi_char::medical::lerp(toughness_share(sim, id), mc.degeneration_mult_1, mc.degeneration_mult_99)
}

/// @fn F040418
///
/// The damage resistance: lerp(toughness share within 0 .. 1, "damage resistance min",
/// "... max").
pub fn damage_resistance(sim: &Sim, id: usize) -> f32 {
    let hc = &sim.arena.sh.hc;
    kenshi_char::medical::lerp(toughness_share(sim, id).clamp(0.0, 1.0), hc.damage_resistance_min, hc.damage_resistance_max)
}

/// @fn F030932
///
/// The carry weight's strength: the strength level (vtable 0x10) x its fitness (F040433
/// activity 1); with "encumbrance base" (GLOBAL CONSTANTS +0x128) the max carry weight.
pub fn max_carry(sim: &Sim, id: usize) -> f32 {
    level(sim, id, StatStrength, false) + kenshi_char::encumbrance::EncumbranceConstants::default().encumbrance_base
}

/// @fn F047452
///
/// The athletics XP rate at speed `speed`: the load factor (at least 0) x 1.5 when faster than
/// 0.8 x the run speed (F047018).
fn athletics_xp(sim: &Sim, id: usize, speed: f32) -> f32 {
    let run = run_speed(sim, id);
    load(sim, id).max(0.0) * if run * 0.8 < speed { 1.5 } else { 1.0 }
}

/// The race record of a person.
fn race<'a>(sim: &'a Sim, id: usize) -> Option<&'a kenshi_data::GameData> {
    sim.folk[id].race.as_ref().and_then(|r| sim.data.get(r))
}

/// @fn F047018
///
/// The run speed athletics give: lerp(athletics / 100, the race's "speed min skill", "speed
/// max skill") x (maturity x 0.5 + 0.5).
fn run_speed(sim: &Sim, id: usize) -> f32 {
    let f = &sim.arena.f[id];
    let r = race(sim, id);
    let get = |k: &str, d: f32| r.and_then(|r| r.ints.get(k).map(|&v| v as f32).or_else(|| r.floats.get(k).copied())).unwrap_or(d);
    kenshi_char::encumbrance::run_speed(f.level(StatAthletics), get("speed min skill", 70.0), get("speed max skill", 120.0), f.body.maturity)
}

/// @fn F047019
///
/// The most swim speed: the race's swim mult (RaceData +0x60, (assumption) "swim speed mult")
/// x swimming x 0.02 x 19 + 6.
fn max_swim(sim: &Sim, id: usize) -> f32 {
    let mult = race(sim, id).and_then(|r| r.floats.get("swim speed mult").copied()).unwrap_or(1.0);
    mult * sim.arena.f[id].level(StatSwimming) * 0.02 * 19.0 + 6.0
}

/// @fn F047058
///
/// The swim speed now (the legs' fitness, the hunger, the load). (stand-in) The limb slots'
/// swim modifiers taken as 1.
fn swim_now(sim: &Sim, id: usize) -> f32 {
    let f = &sim.arena.f[id];
    let mult = race(sim, id).and_then(|r| r.floats.get("swim speed mult").copied()).unwrap_or(1.0);
    let leg = |side: i32| f.medical.parts.iter().filter(|q| q.kind == 1 && q.side == side).all(|q| q.slot != 1);
    let hunger = kenshi_char::encumbrance::hunger_speed(f.medical.hunger.level);
    kenshi_char::encumbrance::swim_speed(mult, f.level(StatSwimming), f.legs, leg(1), leg(2), f.medical.robot_limbs(&[1, 2], StatSwimming as i32), load(sim, id), hunger)
}

/// @fn F047301
///
/// The weapon model a weapon smith makes: the PLAYER_WEAPONS "weapon models" entry of the
/// highest level (its first value) at most the buffed weapon smithing, above 0; else the
/// record 913-gamedata.base's name.
fn weapon_model(sim: &Sim, id: usize) -> String {
    let skill = level(sim, id, StatSmithingWeapon, false);
    let mut best: Option<String> = None;
    let mut top = 0;
    for (m, v) in sim.data.get(kenshi_game::production::PLAYER_WEAPONS).map(|r| r.refs("weapon models").to_vec()).unwrap_or_default() {
        let l = v[0];
        if l as f32 <= skill && top < l {
            top = l;
            best = Some(m);
        }
    }
    let rec = best.unwrap_or_else(|| "913-gamedata.base".to_string());
    sim.data.get(&rec).map_or(rec.clone(), |r| r.name.clone())
}

/// @fn F047292
///
/// A quality's grade name: under 11 Prototype, to 20 Shoddy, to 40 Standard, to 60 High, to
/// 80 Specialist, else Masterwork.
fn grade_name(q: i32) -> &'static str {
    match q {
        q if q < 11 => "Prototype",
        q if q < 21 => "Shoddy",
        q if q < 41 => "Standard",
        q if q < 61 => "High",
        q if q < 81 => "Specialist",
        _ => "Masterwork",
    }
}

/// @fn F047302
///
/// The first description panel for a stat: its name (in #492620), the race's XP bonus
/// (F047294), then "Stats Affected:" with what the stat does (the values the character has
/// now), "Ways To Train:" and how it trains. Robotics has neither; survival is never shown.
/// (assumption) The weapon a strength combat XP rate reads (vtable 0x248 of the wielded
/// weapon, else the one on the back or hip) is its weight.
pub fn affected(sim: &Sim, id: usize, stat: StatsEnumerated) -> Vec<String> {
    let f = &sim.arena.f[id];
    let p = &sim.folk[id];
    let name = info(stat).map_or("", |s| s.name);
    let mut l = vec![format!("#492620{name}")];
    l.extend(racial(sim, id, stat));
    let train = |l: &mut Vec<String>, ways: &[&str]| {
        l.push(heading("Ways To Train:"));
        l.extend(ways.iter().map(|w| dash(w)));
    };
    let fighting = ["Bonus when fighting opponents stronger than you", "Penalty when fighting opponents weaker than you"];
    match stat {
        StatStrength => {
            let ec = kenshi_char::encumbrance::EncumbranceConstants::default();
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Max carry weight:", format!("{} kg", i(max_carry(sim, id) as i32))));
            let walk = kenshi_char::encumbrance::strength_xp_from_walking(load(sim, id), p.carrying.is_some(), &ec);
            l.push(dash_v("Strength XP rate (walking):", format!("{}%", i((walk * 100.0) as i32))));
            l.push(dash("Attack speed with heavy weapons:"));
            l.push(dash("Chance to break free or resist kidnapping attempts"));
            l.push(dash_v("Martial arts damage", i(damages(sim, id).0 as i32)));
            let weapon = if 0.0 < f.weapon_weight {
                f.weapon_weight
            } else {
                p.inventory.equipped().find(|it| it.kind == Some(kenshi_data::ItemType::Weapon)).map_or(0.0, |it| it.weight)
            };
            l.push(dash_v("Strength XP rate (combat):", format!("{}%", i((athletics_xp(sim, id, weapon) * 100.0) as i32))));
            train(&mut l, &["Carrying people or overloading inventory", "Using a heavier weapon"]);
        }
        StatToughness => {
            let mc = &sim.arena.sh.mc;
            let t = toughness_share(sim, id);
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Damage resistance:", format!("{}%", i((damage_resistance(sim, id) * 100.0) as i32))));
            l.push(dash_v("Martial arts damage", i(damages(sim, id).0 as i32)));
            l.push(dash("Chance to resist stealth knock-outs"));
            l.push(dash_v("Toughness current XP rate:", n(hud_ui::toughness_xp(sim, id).0)));
            l.push(dash_v("Knockout time:", format!("{:.2}x", kenshi_char::medical::lerp(t, mc.knockout_mult_1, mc.knockout_mult_99))));
            let ko = kenshi_char::medical::Medical::ko_point(&f.stats, mc) as i32;
            l.push(format!("#afa68b-Knockout point:\t#afa68b{}\t", i(ko)));
            l.push(dash_v("Wound deterioration speed:", format!("{:.2}x", wound_speed(sim, id))));
            let stagger = kenshi_combat::stumble::stagger_threshold(f.level(StatToughness), f.body.maturity, sim.arena.sh.stumble_max);
            l.push(dash_v("Amount of damage it takes to stagger you:", i(stagger as i32)));
            train(&mut l, &["Getting hurt, getting beaten up, losing battles", "Not wearing armour, taking more damage", "Get up and fight instead of playing dead"]);
        }
        StatDexterity => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Attack speed:", format!("{:.2}", f.attack_speed)));
            l.push(dash_v("Block speed:", format!("{:.2}", f.defence_speed)));
            for s in ["Weapon cutting damage", "Rate of fire", "Reload speed"] {
                l.push(dash(s));
            }
            train(&mut l, &["Attacking with light weapons"]);
        }
        StatMeleeAttack => {
            l.push(heading("Stats Affected:"));
            l.push(dash("Frequency of attacks on opponent"));
            l.push(dash("Chance of attacks not getting blocked"));
            train(&mut l, &["Fighting with swords", "Using special training equipment", fighting[0], fighting[1]]);
        }
        StatMeleeDefence => {
            l.push(heading("Stats Affected:"));
            l.push(dash("Chance of blocking incoming attacks"));
            train(&mut l, &["Getting hurt, getting beaten up, losing battles", "Blocking incoming attacks", fighting[0], fighting[1]]);
        }
        StatMartialarts => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Affects damage", i(damages(sim, id).0 as i32)));
            for s in ["Unlocks better techniques", "Frequency of unarmed attacks on opponent", "Chance of attacks not getting blocked", "Reduces injury when striking metal"] {
                l.push(dash(s));
            }
            train(&mut l, &["Fighting unarmed", "Fighting encumbered (for strength)", "Using special training equipment", fighting[0], fighting[1]]);
        }
        StatDodge => {
            l.push(heading("Stats Affected:"));
            l.push(dash("Chance of evading attacks while unarmed"));
            l.push(dash("Chance of evading attacks while stumbling"));
            l.push(dash_v("Dodge XP rate:", format!("{}%", n(load(sim, id) * 100.0))));
            l.push(dash("(Training hindered by encumbrance)"));
            train(&mut l, &["Fighting unarmed", "Getting hit while stumbling"]);
        }
        StatAthletics => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Max run speed:", i(run_speed(sim, id) as i32)));
            l.push(dash_v("Current run speed:", i(p.own_speed as i32)));
            l.push(dash_v("Athletics XP bonus:", format!("{}%", i((athletics_xp(sim, id, p.own_speed) * 100.0) as i32))));
            train(&mut l, &["Running fast, with a light inventory"]);
        }
        StatSwimming => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Max swim speed:", i(max_swim(sim, id) as i32)));
            l.push(dash_v("Current swim speed:", i(swim_now(sim, id) as i32)));
            train(&mut l, &["Swimming around in water"]);
        }
        StatMedic => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("First aid skills:", work_rate(sim, id, stat)));
            train(&mut l, &["Healing people", "Crafting medkits"]);
        }
        StatKatanas | StatSabres | StatHackers | StatBlunt | StatHeavyweapons | StatPolearms => {
            l.push(heading("Stats Affected:"));
            l.push(dash("Amount of damage dealt"));
            train(&mut l, &["Attacking with this specific weapon"]);
        }
        StatTurrets | StatCrossbows => {
            let a = format!("{}%", i((turret_accuracy(sim, id, stat) * 100.0) as i32));
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Accuracy:", a.clone()));
            l.push(dash_v("Rate of fire:", a));
            l.push(dash("Reload speed"));
            train(&mut l, &[if stat == StatTurrets { "Using harpoon and crossbow turrets" } else { "Using crossbows and ranged weapons" }]);
        }
        StatPerception => {
            l.push(heading("Stats Affected:"));
            for s in ["Accuracy", "Range:", "Shooting moving targets:"] {
                l.push(dash(s));
            }
            train(&mut l, &["Using turrets and ranged weapons"]);
        }
        StatFriendlyFire => {
            // F033889: the precision level x 0.015, at most 1
            let v = (level(sim, id, StatFriendlyFire, false) * 0.015).min(1.0);
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Friendly fire avoidance:", format!("{}%", i((v * 100.0) as i32))));
            train(&mut l, &["Accidentally shooting your friends"]);
        }
        StatThieving => {
            l.push(heading("Stats Affected:"));
            l.push(dash("Stealing items"));
            l.push(dash("Selling stolen items"));
            train(&mut l, &["Stealing things"]);
        }
        StatLockpicking => {
            l.push(heading("Stats Affected:"));
            l.push(dash("Lock-picking doors & cages"));
            train(&mut l, &["Picking locks/cages", "Special training equipment"]);
        }
        StatStealth => {
            l.push(heading("Stats Affected:"));
            for s in ["Ability to remain undetected while sneaking", "Avoiding discovery when in disguise", "Avoiding discovery when you have a bounty"] {
                l.push(dash(s));
            }
            l.push(heading("Aided by:"));
            l.push(dash("Staying in the darkness"));
            l.push(dash("Special gear"));
            l.push(heading("Hindered by:"));
            l.push(dash("Encumbrance / heavy armour"));
            l.push(dash("Wounded legs or torso."));
            train(&mut l, &["Using stealth mode with enemies around"]);
        }
        StatAssassination => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Stealthy knock-outs:", work_rate(sim, id, stat)));
            for s in ["Chance to successfully kidnap someone", "Chance to break free when being carried away", "Resist knock-out and kidnapping attempts"] {
                l.push(dash(s));
            }
            train(&mut l, &["Trying stealthy knock-outs"]);
        }
        StatEngineering => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Building things:", work_rate(sim, id, stat)));
            l.push(dash_v("Repairing things:", work_rate(sim, id, stat)));
            train(&mut l, &["Building things ", "Repairing things "]);
        }
        StatScience => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Research rate:", work_rate(sim, id, stat)));
            train(&mut l, &["Researching things at a research bench", "Doing science", "Being sciency"]);
        }
        StatLabouring => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Mining:", work_rate(sim, id, stat)));
            l.push(dash_v("Using machinery:", work_rate(sim, id, stat)));
            train(&mut l, &["Work hard"]);
        }
        StatFarming => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Harvesting speed:", work_rate(sim, id, stat)));
            // F022899 with no farm: lerp(farming / 100, 0.5, 2) within 0 .. 1
            let y = kenshi_char::medical::lerp(level(sim, id, stat, false) * 0.01, 0.5, 2.0).clamp(0.0, 1.0);
            l.push(dash_v("Harvesting yield:", format!("{}%", i((y * 100.0) as i32))));
            train(&mut l, &["Work hard"]);
        }
        StatCooking => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Cooking:", work_rate(sim, id, stat)));
            train(&mut l, &["Work hard"]);
        }
        StatSmithingWeapon => {
            l.push(heading("Stats Affected:"));
            l.push(dash_v("Crafting weapons (speed):", work_rate(sim, id, stat)));
            l.push(dash_v("Weapon quality:", format!("[{}]", weapon_model(sim, id))));
            train(&mut l, &["Crafting weapons"]);
        }
        StatSmithingArmour | StatSmithingBow => {
            // F046221: the grade's quality at the buffed level
            let q = kenshi_game::production::grade_quality(level(sim, id, stat, false) as i32 as f32, false) as i32;
            l.push(heading("Stats Affected:"));
            if stat == StatSmithingArmour {
                l.push(dash_v("Crafting armour (speed):", work_rate(sim, id, stat)));
                l.push(dash_v("Armour quality:", format!("[{}]", grade_name(q))));
                train(&mut l, &["Crafting armour and parts"]);
            } else {
                l.push(dash_v("Crafting crossbows (speed):", work_rate(sim, id, stat)));
                l.push(dash_v("Crafting crossbow bolts (speed):", work_rate(sim, id, stat)));
                l.push(dash_v("Crossbow quality:", format!("[{}]", grade_name(q))));
                train(&mut l, &["Crafting crossbows and bolts"]);
            }
        }
        _ => {}
    }
    l
}

/// @fn F047303
///
/// The muscle note under the next level's bar, in #444444: strength, weapon and armour
/// smithing "[Affects physical bulk]"; science and cooking "[Negatively affects visible muscle
/// definition]"; athletics and swimming "[Slightly affects muscle definition]"; dexterity and
/// martial arts "[Affects visible muscle definition]".
pub fn muscle_note(stat: StatsEnumerated) -> Option<&'static str> {
    Some(match stat {
        StatStrength | StatSmithingWeapon | StatSmithingArmour => "[Affects physical bulk]",
        StatScience | StatCooking => "[Negatively affects visible muscle definition]",
        StatAthletics | StatSwimming => "[Slightly affects muscle definition]",
        StatDexterity | StatMartialarts => "[Affects visible muscle definition]",
        _ => return None,
    })
}

/// @fn F047303
///
/// The way to the next level: the unbuffed level's fraction (F047040 with its flag, less its
/// floor) as a share of 1.
pub fn next_level(sim: &Sim, id: usize, stat: StatsEnumerated) -> f32 {
    let v = level(sim, id, stat, true);
    v - v.floor()
}

/// The second description panel's lines after the bar (F047303): the muscle note, then
/// "Description:" (#afa68b) and the description.
pub fn description(stat: StatsEnumerated) -> Vec<String> {
    let mut l = Vec::new();
    if let Some(m) = muscle_note(stat) {
        l.push(format!("#444444{m}\t\t"));
    }
    l.push(heading("Description:"));
    l.extend(info(stat).map(|s| s.description.to_string()).filter(|d| !d.is_empty()));
    l
}

/// The panel lines' font, Kenshi_WordWrapEmpty's (the standard font).
pub fn font(gui: &kenshi_gui::GuiRes, assets: &AssetServer, name: &str) -> TextFont {
    let (h, px) = gui.0.fonts.get(name).map_or((Handle::default(), 14.0), |f| (assets.load(f.file.clone()), f.screen_px()));
    TextFont { font: bevy::text::FontSource::Handle(h), font_size: bevy::text::FontSize::Px(px), ..default() }
}
