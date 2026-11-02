//! Map items (MAP_ITEM, 0x66): right-clicked in the player's inventory they put towns on the map.
//!
//! Spec: F043894 (the towns a map item would reveal: its "towns" list, Item +0x1f0, the count
//! returned), F043895 (each of them discovered, the count kept at +0x1ec), F042772 (the
//! inventory's right click on an item of the player's: a map item's messages, then the item
//! gone; a money item turned into cats, F043897, crate::refusal), F044625 (the map item's
//! tooltip: "[Location already known]" or "[Right-click to learn new map locations]" and its
//! "Towns:").
use crate::sim::{Lcg, Sim};

/// F042772's lines (0x1417078b0, 0x141707908, 0x141707938).
pub const ALL_KNOWN: &str = "You already know all these locations, no new information can be learned.";
/// F044625's lines (0x1417158c0, 0x141715890, 0x141715884).
pub const TIP_KNOWN: &str = "Location already known";
pub const TIP_LEARN: &str = "Right-click to learn new map locations";
pub const TIP_TOWNS: &str = "Towns:";

/// F042772: "{1,num} location added to the map." / "{1,num} locations added to the map." by
/// the count (F023066's singular for 1).
pub fn added_line(n: usize) -> String {
    if n == 1 { format!("{n} location added to the map.") } else { format!("{n} locations added to the map.") }
}

/// The mt19937 F043894 draws its picks with. (assumption) As the standard generator (Kenshi's
/// is MSVC's std::mt19937, its seeding inlined in F043894).
struct Mt {
    s: [u32; 624],
    i: usize,
}

impl Mt {
    fn new(seed: u32) -> Mt {
        let mut s = [0u32; 624];
        s[0] = seed;
        for k in 1..624 {
            s[k] = (s[k - 1] ^ (s[k - 1] >> 30)).wrapping_mul(0x6c07_8965).wrapping_add(k as u32);
        }
        Mt { s, i: 624 }
    }

    fn next(&mut self) -> u32 {
        if self.i >= 624 {
            for k in 0..624 {
                let y = (self.s[k] & 0x8000_0000) | (self.s[(k + 1) % 624] & 0x7fff_ffff);
                self.s[k] = self.s[(k + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
            }
            self.i = 0;
        }
        let mut y = self.s[self.i];
        self.i += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// @fn F022367
    ///
    /// A uniform double in [a, b) (MSVC's generate_canonical: two draws, 64 bits).
    fn uniform(&mut self, a: f64, b: f64) -> f64 {
        let x0 = self.next() as f64;
        let x1 = self.next() as f64;
        (x0 + x1 * 4294967296.0) / 18446744073709551616.0 * (b - a) + a
    }
}

/// @fn F050548
///
/// rand()'s whole number in [a, b].
pub(crate) fn rand_range(rng: &mut Lcg, a: i32, b: i32) -> i32 {
    (a + (rng.uniform() * (b - a + 1) as f32) as i32).clamp(a, b)
}

impl Sim {
    /// @fn F043894
    ///
    /// The towns (indices into `towns`) map item `record` reveals: of each of its "towns" (a TOWN
    /// record, its values the count to take and the weight) not of "type" 0, 8 or 10, those of
    /// its placements not yet discovered (F048809, the town's vtable 0x328); when the count
    /// (0: all) is fewer, the list is partly shuffled first with rand() (F050548; none for a
    /// list of two), and the first so many taken; those of weight above 0 also go on a weighted
    /// list. With "unlock count" 0, or no more weighted than it, all taken are revealed;
    /// otherwise "unlock count" picks by weight, each picked one off the list (F044013), with an
    /// mt19937 seeded by the item (+0x70: its handle's serial). (stand-in) The seed is the
    /// record's (Okran's items have no handles). `rng` stands in for the C library's rand().
    pub fn map_item_towns(&self, record: &str, rng: &mut Lcg) -> Vec<usize> {
        let Some(r) = self.data.get(record) else { return vec![] };
        let mut all: Vec<usize> = Vec::new();
        let mut weighted: Vec<(usize, f32)> = Vec::new();
        for (town, v) in r.refs("towns") {
            let Some(tr) = self.data.get(town) else { continue };
            let kind = tr.ints.get("type").copied().unwrap_or(0);
            if matches!(kind, 0 | 8 | 10) {
                continue;
            }
            // its placements not discovered, those discovered taken out by the last one put
            // in their place
            let mut list: Vec<usize> = (0..self.towns.len()).filter(|&k| self.towns[k].record == *town).collect();
            let mut k = 0;
            while k < list.len() {
                if self.world.discovered.contains(&self.towns[list[k]].id) {
                    list.swap_remove(k);
                } else {
                    k += 1;
                }
            }
            let size = list.len() as i32;
            let n = if 0 < v[0] && v[0] < size { v[0] } else { size };
            if n < size {
                let mut left = if n < 1 { size } else { n };
                let mut j = 0;
                if size != 2 {
                    while j < size - 2 && left >= 1 {
                        let o = rand_range(rng, j, size - 1);
                        list.swap(j as usize, o as usize);
                        j += 1;
                        left -= 1;
                    }
                }
            }
            for &t in list.iter().take(n.max(0) as usize) {
                let w = v[1] as f32;
                if 0.0 < w {
                    weighted.push((t, w));
                }
                all.push(t);
            }
        }
        let unlock = r.ints.get("unlock count").copied().unwrap_or(0);
        // the weighted list keyed by the running total: a town twice keeps one entry (its later
        // total), its weight the last given
        let mut pool: Vec<(usize, f32)> = Vec::new();
        for (t, w) in weighted {
            match pool.iter_mut().find(|(p, _)| *p == t) {
                Some(e) => e.1 = w,
                None => pool.push((t, w)),
            }
        }
        if unlock == 0 || pool.len() as i32 <= unlock {
            return all;
        }
        let mut mt = Mt::new(seed_of(record));
        let mut out = Vec::new();
        for _ in 0..unlock {
            let t = if pool.len() == 1 {
                pool[0].0
            } else {
                let total: f32 = pool.iter().map(|p| p.1).sum();
                let x = mt.uniform(0.0, total as f64) as f32;
                let mut run = 0.0;
                pool.iter().find(|(_, w)| {
                    run += w;
                    x < run
                }).map_or(pool[pool.len() - 1].0, |p| p.0)
            };
            pool.retain(|p| p.0 != t);
            out.push(t);
        }
        out
    }

    /// @fn F043895
    ///
    /// Map item `record` used: each town it reveals (F043894) discovered (its vtable 0x330;
    /// vtable 0x320 sets its +0x182 too, (not ported) read by nothing found); how many.
    pub fn use_map_item(&mut self, record: &str) -> usize {
        let mut rng = Lcg(self.rng.0);
        let towns = self.map_item_towns(record, &mut rng);
        self.rng = rng;
        for &t in &towns {
            let id = self.towns[t].id.clone();
            self.world.discovered.insert(id);
        }
        towns.len()
    }

    /// @fn F042772
    ///
    /// The inventory's right click on item `idx` of section `section` of `owner`'s inventory:
    /// only one of the player's (a character of theirs, their building). A map item (0x66)
    /// reveals its towns, "{n} locations added to the map." and is gone, or, nothing new,
    /// "You already know all these locations, no new information can be learned." and stays;
    /// a money item (item function 14) turns into cats (F043897) and is gone. Whether anything
    /// happened. (not ported) Its research item branch (0x15, F029640).
    pub fn item_right_click(&mut self, owner: usize, section: usize, idx: usize) -> bool {
        let ours = if owner < self.folk.len() { self.folk[owner].player } else { owner.checked_sub(crate::base::BUILDING_OWNER).is_some_and(|b| b < self.buildings.len()) };
        if !ours {
            return false;
        }
        let Some(item) = self.inv(owner).and_then(|i| i.sections.get(section)).and_then(|s| s.items.get(idx)).map(|p| p.item.clone()) else { return false };
        if item.kind == Some(kenshi_data::ItemType::MapItem) {
            let n = self.use_map_item(&item.record);
            if n == 0 {
                self.messages.push(ALL_KNOWN.to_string());
            } else {
                self.messages.push(added_line(n));
                // the inventory's vtable 0x30 with 1: one of the stack
                if let Some(s) = self.inv_mut(owner).and_then(|i| i.sections.get_mut(section)) {
                    if s.items[idx].item.quantity > 1 {
                        s.items[idx].item.quantity -= 1;
                    } else {
                        s.items.remove(idx);
                    }
                }
            }
            return true;
        }
        if self.is_money(&item) {
            // vtable 0x30 with -1: the whole stack
            if let Some(i) = self.inv_mut(owner) {
                let _ = i.take(section, idx);
            }
            self.money_item(&item);
            return true;
        }
        false
    }

    /// @fn F044625
    ///
    /// A map item's tooltip lines: "[Location already known]" when it would reveal nothing,
    /// else "[Right-click to learn new map locations]" and "Towns: " with their names, a name
    /// more than once with its count (" (2)"), ", " between. (stand-in) rand() is a copy of the
    /// game's generator, so the tooltip leaves it as it was.
    pub fn map_item_tip(&self, record: &str) -> Vec<String> {
        let mut rng = Lcg(self.rng.0);
        let towns = self.map_item_towns(record, &mut rng);
        if towns.is_empty() {
            return vec![format!("[{TIP_KNOWN}]")];
        }
        // by name, in name order (a std::map)
        let mut names: std::collections::BTreeMap<String, u32> = Default::default();
        for t in towns {
            *names.entry(self.towns[t].name.clone()).or_default() += 1;
        }
        let list: Vec<String> = names.into_iter().map(|(n, c)| if c > 1 { format!("{n} ({c})") } else { n }).collect();
        vec![format!("[{TIP_LEARN}]"), format!("{TIP_TOWNS} {}", list.join(", "))]
    }
}

/// (stand-in) The item's handle serial (+0x70) F043894 seeds its mt19937 with: the record's
/// string id hashed (FNV-1a).
fn seed_of(record: &str) -> u32 {
    record.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        assert_eq!(added_line(1), "1 location added to the map.");
        assert_eq!(added_line(4), "4 locations added to the map.");
    }

    #[test]
    fn mt19937_matches_the_reference() {
        // the standard generator's 10000th draw from seed 5489 is 4123659995
        let mut m = Mt::new(5489);
        let mut x = 0;
        for _ in 0..10000 {
            x = m.next();
        }
        assert_eq!(x, 4123659995);
    }
}
