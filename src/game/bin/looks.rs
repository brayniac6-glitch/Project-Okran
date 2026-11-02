//! People's looks (port_map `char`): each of the world's people drawn as themselves, from the
//! game data as fcs.def describes it: the CHARACTER's "race" (else one of its faction's
//! "races" by their shares), female by its "female chance" (a race with no female mesh: male),
//! a head of the race's "heads male" / "heads female", a hairstyle of the race's "hairs" by
//! their "% of how commonly used" (only the faction's "hairstyles" when it lists any; none when
//! the character is "shaved"), a beard for a man the same way, a hair colour of the race's "hair
//! colors" by their shares ("color 1", 0xRRGGBB), and what they wear: the armour equipped in
//! their inventory, a backpack among it; their clothes painted with the CHARACTER's "color"
//! (F037403), else (assumption) the faction's "color" (the game's fallback, AppearanceHuman
//! +0x158, is not traced).
//!
//! (assumption) The game's own rolls (and its saved morph faces, "morph num") are not decompiled:
//! each person's are drawn from a generator seeded by their number, so a look stays the same.
//! (stand-in) The race is how they look only: the simulation's people share one race's
//! movement and anatomy.

use kenshi_data::{GameData, GameDataContainer, ItemType};
use kenshi_game::sim::Person;
use kenshi_render::character::CharacterSpec;

use kenshi_game::looks_roll::refs;

/// The look of person `p` (None for animals and those without a CHARACTER record).
pub fn look_of(data: &GameDataContainer, install: &std::path::Path, p: &Person, squad: Option<&GameData>, fallback_race: &str) -> Option<CharacterSpec> {
    let (race, female, mut roll) = kenshi_game::looks_roll::race_and_sex(data, install, p, squad, fallback_race)?;
    let ch = p.character.as_deref().and_then(|c| data.get(c))?;
    let faction = p.faction.as_deref().and_then(|f| data.get(f));
    let colour = ch.refs("color").first().or_else(|| faction.and_then(|f| f.refs("color").first())).map(|(c, _)| c.clone());
    let mut spec = CharacterSpec::new(&race.name);
    spec.female = female;
    spec.colour = colour.clone();
    // a named character: its body file's head, hair, beard and hair colour
    if let Some(body) = kenshi_game::body_file::body_of(install, data, &ch.string_id) {
        let shaved = p.shaved || ch.bools.get("shaved").copied().unwrap_or(false);
        let mut spec = spec_of_body(data, race, female, &body, shaved);
        spec.wear = worn(p);
        spec.colour = colour;
        return Some(spec);
    }
    let heads = refs(data, race, if female { "heads female" } else { "heads male" });
    spec.head = roll.pick(&heads).map(|h| h.name.clone());
    // hair and beard: the race's, kept to the faction's styles when it names any
    let styles: Vec<String> = faction.map(|f| f.refs("hairstyles").iter().map(|(s, _)| s.clone()).collect()).unwrap_or_default();
    let hairs: Vec<(&GameData, f32)> = refs(data, race, "hairs")
        .into_iter()
        .filter(|(h, _)| styles.is_empty() || styles.contains(&h.string_id))
        .collect();
    let beard = |h: &GameData| h.ints.get("attach slot") == Some(&13);
    let shaved = p.shaved || ch.bools.get("shaved").copied().unwrap_or(false);
    if !shaved {
        let scalp: Vec<_> = hairs.iter().filter(|(h, _)| !beard(h)).copied().collect();
        if let Some(h) = roll.pick(&scalp) {
            spec.hairs.push(h.name.clone());
        }
    }
    if !female {
        // (assumption) a man is clean-shaven as often as all the race's beards together are
        // worn: a beard by its share against an equal share of none
        let beards: Vec<_> = hairs.iter().filter(|(h, _)| beard(h)).copied().collect();
        let total: f32 = beards.iter().map(|(_, w)| *w).sum();
        if roll.next() < 0.5
            && total > 0.0
            && let Some(b) = roll.pick(&beards)
        {
            spec.hairs.push(b.name.clone());
        }
    }
    let colours = refs(data, race, "hair colors");
    if let Some(c) = roll.pick(&colours).and_then(|c| c.ints.get("color 1").copied()) {
        let c = c as u32;
        spec.hair_colour = [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0];
    }
    spec.wear = worn(p);
    Some(spec)
}

/// The look an appearance gives (a body file, or a save's CHARACTER_APPEARANCE): its head, hair,
/// beard, hair colour (F037428: setHSB of its "Hair Colour", "Hair Saturation" and "Hair
/// Brightness" x 0.01), "Skin Tone" and "idle stance" on `race`.
pub fn spec_of_body(data: &GameDataContainer, race: &GameData, female: bool, body: &kenshi_game::body_file::BodyFile, shaved: bool) -> CharacterSpec {
    let mut spec = CharacterSpec::new(&race.name);
    spec.female = female;
    let name = |id: &Option<String>| id.as_deref().map(|s| data.get(s).map_or(s.to_string(), |r| r.name.clone()));
    spec.head = name(&body.head);
    if !shaved && let Some(h) = name(&body.hair) {
        spec.hairs.push(h);
    }
    if !female && let Some(b) = name(&body.beard) {
        spec.hairs.push(b);
    }
    spec.hair_colour = kenshi_game::body_file::hair_colour(|k| body.values.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
    spec.skin_tone = body.skin_tone;
    spec.idle = body.idle_stance.clone();
    spec
}

/// A look as an appearance to save: its race, sex, head, hair and beard (by record), the body's
/// sliders `values` (the hair colour's three among them, else the look's colour as getHSB x 100,
/// F021090), its "Skin Tone" and "idle stance".
pub fn body_of_spec(data: &GameDataContainer, spec: &CharacterSpec, values: Option<&std::collections::HashMap<String, f32>>) -> kenshi_game::body_file::BodyFile {
    let race = data.of_type(ItemType::Race).find(|r| r.name == spec.race);
    let among = |cat: &str, name: &str| race.and_then(|r| refs(data, r, cat).into_iter().find(|(h, _)| h.name == name).map(|(h, _)| h.string_id.clone()));
    let head = spec.head.as_deref().and_then(|h| among(if spec.female { "heads female" } else { "heads male" }, h));
    let beard = |n: &str| race.is_some_and(|r| refs(data, r, "hairs").iter().any(|(h, _)| h.name == n && h.ints.get("attach slot") == Some(&13)));
    let hair = spec.hairs.iter().find(|h| !beard(h)).and_then(|h| among("hairs", h));
    let bear = spec.hairs.iter().find(|h| beard(h)).and_then(|h| among("hairs", h));
    let mut values: Vec<(String, f32)> = values.map(|v| v.iter().map(|(k, x)| (k.clone(), *x)).collect()).unwrap_or_default();
    values.sort_by(|a, b| a.0.cmp(&b.0));
    if !values.iter().any(|(n, _)| n == "Hair Colour") {
        values.extend(kenshi_game::body_file::hair_sliders(spec.hair_colour).map(|(n, v)| (n.to_string(), v)));
        values.sort_by(|a, b| a.0.cmp(&b.0));
    }
    kenshi_game::body_file::BodyFile {
        race: race.map(|r| r.string_id.clone()),
        female: spec.female,
        head,
        hair,
        beard: bear,
        values,
        skin_tone: spec.skin_tone,
        idle_stance: spec.idle.clone(),
    }
}

/// The records of the clothing (armour, a backpack) `p` has on.
pub fn worn(p: &Person) -> Vec<String> {
    p.inventory
        .equipped()
        .filter(|i| matches!(i.kind, Some(ItemType::Armour | ItemType::Container)))
        .map(|i| i.record.clone())
        .collect()
}

/// The limb attachments of person `id` (F022550, `CharacterSpec::limbs`): for each limb slot
/// (left arm, right arm, left leg, right leg) a robotic limb's LIMB_REPLACEMENT (state 2), or
/// for a lost limb (state 1) the race's "limb replacement" whose "slot" is the slot + 50 (the
/// stump); an intact limb none.
pub fn limbs_of(sim: &kenshi_game::sim::Sim, id: usize) -> Vec<String> {
    (0..4).filter_map(|slot| limb_attachment(sim, id, slot)).collect()
}

/// The LIMB_REPLACEMENT attached at limb slot `slot` of person `id` (`limbs_of`), if any.
pub fn limb_attachment(sim: &kenshi_game::sim::Sim, id: usize, slot: usize) -> Option<String> {
    if let Some(it) = sim.folk[id].limbs[slot].as_ref() {
        return Some(it.record.clone());
    }
    if !sim.limb_lost(id, slot) {
        return None;
    }
    let race = sim.race_of(id).or_else(|| sim.data.of_type(ItemType::Race).find(|r| r.name == "Greenlander").map(|r| r.string_id.clone()));
    let r = sim.data.get(&race?)?;
    r.refs("limb replacement").iter().filter_map(|(s, _)| sim.data.get(s)).find(|l| l.ints.get("slot") == Some(&(slot as i32 + 50))).map(|l| l.string_id.clone())
}

/// @fn F037450
///
/// The legs' fit as the body's attachments set it: the worn boots' "boot height" (an attachment
/// of "slot" 9), the left and right leg attachments' "offset" (a LIMB_REPLACEMENT of "slot" 52 /
/// 53: a robotic leg, or a lost leg's stump). Returns (the body's lift, the animation's +0x2cc:
/// with both legs attached the lower offset, else the boot height; the legs' ratio, CharBody
/// +0x190: none attached 0; the left alone (boot + 4) / (left + 4); the right alone, or both,
/// the lower side's (its offset + 4) / (the other's + 4), negative when the right is the higher
/// (both alike: 0, the right alone at the boot height: -1)).
pub fn leg_fit(sim: &kenshi_game::sim::Sim, id: usize) -> (f32, f32) {
    let data = &sim.data;
    let boot = sim.folk[id]
        .inventory
        .equipped()
        .filter(|i| i.kind == Some(ItemType::Armour) && i.slot == 9)
        .filter_map(|i| data.get(&i.record))
        .map(|r| r.floats.get("boot height").copied().unwrap_or(0.0))
        .last()
        .unwrap_or(0.0);
    let offset = |slot: usize| limb_attachment(sim, id, slot).and_then(|s| data.get(&s)).map(|r| r.floats.get("offset").copied().unwrap_or(0.0));
    let (left, right) = (offset(2), offset(3));
    let lift = match (left, right) {
        (Some(l), Some(r)) => l.min(r),
        _ => boot,
    };
    let ratio = match (left, right) {
        (None, None) => 0.0,
        (Some(l), None) => (boot + 4.0) / (l + 4.0),
        (None, Some(r)) => {
            if r < boot {
                (r + 4.0) / (boot + 4.0)
            } else {
                -((boot + 4.0) / (r + 4.0))
            }
        }
        (Some(l), Some(r)) => {
            if r < l {
                (r + 4.0) / (l + 4.0)
            } else if r > l {
                -((l + 4.0) / (r + 4.0))
            } else {
                0.0
            }
        }
    };
    (lift, ratio)
}

/// A look's key: people who look the same share one body.
pub fn key(spec: &CharacterSpec) -> String {
    format!(
        "{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        spec.race,
        spec.female,
        spec.head,
        spec.hairs,
        spec.wear,
        spec.hair_colour.map(|c| (c * 255.0) as u8),
        spec.colour,
        spec.skin_tone.map(|c| (c * 255.0) as u8),
        spec.limbs
    )
}
