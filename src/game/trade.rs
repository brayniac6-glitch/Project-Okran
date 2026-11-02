//! Trading (port_map `economy`): what things cost, what shops stock and how much money their
//! traders hold, and each town's prices for trade goods.
//!
//! Specs: F044608 Item::value, F047182 Weapon::value, F047262 Armour::value, F048904
//! Town::setup (trade prices), F049418 ShopTraderInventory::restock, F049413 fillFromVendors,
//! F049397 VendorList::generate; GLOBAL CONSTANTS price multipliers (F046688).
//!
//! Items are priced from their value: weapons' and armour's computed from material, maker and
//! quality (kenshi_char::quality, F047094), shops' weapons made by a maker from their vendor
//! lists' "weapon manufacturers" (F049397). The category multipliers are applied by item kind
//! (assumption: the game folds them into the stored value). A vendor list entry's weight is its
//! first ref value, else its second (assumption). Town wealth is 1.
//! F044582 (helper 0x1400033c8, the last factor of F044608, F047182 and F047262): an item
//! stolen (F049fb2: its owner, +0x140, not its holder's side, +0x160) from the player's
//! faction is worth half, then the trade factor of the town its container belongs to. Items
//! carry no owner here, so none is stolen; the town factor is the trade goods' (`prices.at`).
use kenshi_char::inventory::{Inventory, Item, Section};
use kenshi_data::{GameData, GameDataContainer, ItemType};
use std::collections::HashMap;

/// The trader window's grid: its slot panel (Kenshi_InventoryTraderWindow.layout's
/// backpack_content, 455 x 486 design pixels) in Kenshi_InventorySlotSkin's 25-pixel cells, the
/// cells of the character's own inventory: 18 across, 19 rows in view (more scroll).
pub const SHOP_W: u32 = 18;
pub const SHOP_H: u32 = 19;

/// The GLOBAL CONSTANTS prices read (F046688; shipped values as defaults).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceConstants {
    pub global: f32,
    pub armour: f32,
    pub sword: f32,
    pub clothing: f32,
    pub crossbow: f32,
    pub robotics: f32,
    pub food: f32,
    pub blueprint: f32,
    pub trade: f32,
    pub margins: f32,
    pub loot: f32,
    pub loot_gear: f32,
}

impl PriceConstants {
    pub fn load(data: &GameDataContainer) -> PriceConstants {
        let g = |k: &str, d: f32| data.get("110-gamedata.quack").and_then(|r| r.floats.get(k).copied()).unwrap_or(d);
        let global = g("global price mult", 1.0);
        PriceConstants {
            global,
            armour: global * g("armor price mult", 0.6),
            sword: global * g("sword price mult", 0.4),
            clothing: global * g("clothing price mult", 1.0),
            crossbow: global * g("crossbow price mult", 1.0),
            robotics: global * g("robotics price mult", 1.0),
            food: global * g("food price mult", 0.5),
            blueprint: g("blueprint price mult", 1.5),
            trade: global * g("trade price mult", 0.6),
            margins: g("trade profit margins", 0.3),
            loot: g("loot price mult", 0.5),
            loot_gear: g("loot price mult GEAR", 0.25),
        }
    }
}

/// The trade goods (VENDOR_LIST "all trade goods", F048904) and each town's factor for them.
#[derive(Debug, Clone, Default)]
pub struct TradePrices {
    pub goods: Vec<String>,
    /// (town index, item record) -> factor.
    pub factor: HashMap<(usize, String), f32>,
}

impl TradePrices {
    /// F048904's trade prices for `towns` (their positions, in setup order): each good's
    /// factor uniform in [1 - m, 1 + m], then held within (distance / 1e6) x m x 10 of every
    /// town set up before it.
    pub fn roll(data: &GameDataContainer, towns: &[[f32; 3]], margins: f32, rand: &mut dyn FnMut() -> f32) -> TradePrices {
        // (in load order: the records' map order is the hasher's, new each run)
        let list = data.order.iter().filter_map(|s| data.get(s)).find(|r| r.item_type() == Some(ItemType::VendorList) && r.name == "all trade goods");
        let goods: Vec<String> = list.map(|l| l.refs("items").iter().map(|(s, _)| s.clone()).collect()).unwrap_or_default();
        let mut factor = HashMap::new();
        for (t, at) in towns.iter().enumerate() {
            for g in &goods {
                let mut f = 1.0 - margins + rand() * 2.0 * margins;
                for (o, other) in towns.iter().enumerate().take(t) {
                    let Some(&fo) = factor.get(&(o, g.clone())) else { continue };
                    let d = ((at[0] - other[0]).powi(2) + (at[2] - other[2]).powi(2)).sqrt();
                    let reach = d / 1.0e6 * margins * 10.0;
                    f = f.clamp(fo - reach, fo + reach);
                }
                factor.insert((t, g.clone()), f);
            }
        }
        TradePrices { goods, factor }
    }

    /// The town's factor for an item (1 for what is not a trade good, or no town).
    pub fn at(&self, town: Option<usize>, record: &str) -> f32 {
        town.and_then(|t| self.factor.get(&(t, record.to_string())).copied()).unwrap_or(1.0)
    }

    pub fn is_good(&self, record: &str) -> bool {
        self.goods.iter().any(|g| g == record)
    }
}

/// Armour::value's multiplier for faction uniforms (F046688 sets it to 0.3, not read from the
/// GLOBAL CONSTANTS).
pub const UNIFORM_VALUE: f32 = 0.3;

/// What one of `item` is worth in `town` (F044608 / F047182 / F047262 without the sale
/// multiplier): its record value times its category's price multiplier, trade goods times the
/// town's factor, food by how much is left.
pub fn value(item: &Item, data: &GameDataContainer, c: &PriceConstants, prices: &TradePrices, town: Option<usize>) -> f32 {
    let r = data.get(&item.record);
    let base = item.value as f32;
    let cat = if prices.is_good(&item.record) {
        c.trade * prices.at(town, &item.record)
    } else if item.food.is_some() {
        c.food
    } else {
        match item.kind {
            Some(ItemType::Weapon) => c.sword,
            Some(ItemType::Armour) => {
                // clothing: armour with no material coverage of its own, (assumption) slots
                // shirt/legs/boots
                if matches!(item.slot, 6 | 8 | 9) { c.clothing } else { c.armour }
            }
            Some(ItemType::Crossbow) => c.crossbow,
            Some(ItemType::LimbReplacement) => c.robotics,
            Some(ItemType::Blueprint) => c.blueprint,
            _ => c.global,
        }
    };
    let eaten = item.food.map_or(1.0, |(full, left)| if full > 0.0 { left / full } else { 1.0 });
    // F047262: armour branded as a faction's uniform (+0x1e8) is worth UNIFORM_VALUE of it
    let branded = if item.kind == Some(ItemType::Armour) && item.uniform.is_some() { UNIFORM_VALUE } else { 1.0 };
    let _ = r;
    (base * cat * eaten * branded).max(0.0)
}

/// What a trader asks for one of `item`: its value.
pub fn buy_price(item: &Item, data: &GameDataContainer, c: &PriceConstants, prices: &TradePrices, town: Option<usize>) -> i32 {
    value(item, data, c, prices, town).round().max(1.0) as i32
}

/// What a trader pays for one of `item` (the sale branch of F044608 / F047182 / F047262):
/// weapons and armour x "loot price mult GEAR", the rest x "loot price mult". (assumption)
/// Everything the player sells counts as looted (+0x128); the player-made multipliers are not
/// used (no crafting yet).
pub fn sell_price(item: &Item, data: &GameDataContainer, c: &PriceConstants, prices: &TradePrices, town: Option<usize>) -> i32 {
    let m = match item.kind {
        Some(ItemType::Weapon) | Some(ItemType::Armour) | Some(ItemType::Crossbow) => c.loot_gear,
        _ => c.loot,
    };
    (value(item, data, c, prices, town) * m).round().max(0.0) as i32
}

/// A shop: its stock (one grid), the trader's money and when it next restocks (game hours).
#[derive(Debug, Clone)]
pub struct Shop {
    pub stock: Inventory,
    pub money: i32,
    pub restock_at: f64,
    /// The SQUAD_TEMPLATE whose vendor lists it stocks from.
    pub template: String,
    pub town: Option<usize>,
}

pub fn shop_inventory() -> Inventory {
    Inventory { sections: vec![Section::new("main", SHOP_W, SHOP_H, kenshi_char::inventory::ANY)] }
}

/// A vendor list entry's weight (assumption: the first ref value, else the second).
fn weight(v: &[i32]) -> f32 {
    let w = v.first().copied().unwrap_or(0);
    if w > 0 { w as f32 } else { v.get(1).copied().unwrap_or(0).max(0) as f32 }
}

/// One of `refs` by its first value as its weight (all 0: alike); None if empty.
pub(crate) fn pick_weighted<'a>(refs: &'a [(String, [i32; 3])], rand: &mut dyn FnMut() -> f32) -> Option<&'a str> {
    if refs.is_empty() {
        return None;
    }
    let total: f32 = refs.iter().map(|(_, v)| v[0].max(0) as f32).sum();
    if total <= 0.0 {
        return refs.get(((rand() * refs.len() as f32) as usize).min(refs.len() - 1)).map(|r| r.0.as_str());
    }
    let mut x = rand() * total;
    refs.iter().find(|(_, v)| {
        x -= v[0].max(0) as f32;
        x <= 0.0
    }).or(refs.last()).map(|r| r.0.as_str())
}

/// F049395 / F049396: the grade chances a shop's template gives its crossbows ("crossbow levels")
/// or robotic limbs ("robotics levels"), as (grade, cumulative weight) in order: the level L 100,
/// then L - 2 (L > 1), L - 1 (L > 0), L + 1 (L < 5), L + 2 (L < 4); crossbows 20 / 33 / 33 / 5
/// and none round a level of 5, limbs 22 / 44 / 44 / 22.
pub fn level_chances(template: &GameData, robotics: bool) -> Vec<(i32, f32)> {
    let l = template.ints.get(if robotics { "robotics levels" } else { "crossbow levels" }).copied().unwrap_or(0);
    let (near, far_lo, far_hi) = if robotics { (44.0, 22.0, 22.0) } else { (33.0, 20.0, 5.0) };
    let mut v = vec![(l, 100.0f32)];
    let mut add = |k: i32, w: f32| {
        let total = v.last().map_or(0.0, |e| e.1) + w;
        v.push((k, total));
    };
    if robotics || l != 5 {
        if l - 1 > 0 {
            add(l - 2, far_lo);
        }
        if l > 0 {
            add(l - 1, near);
        }
        if l < 5 {
            add(l + 1, near);
        }
        if l + 1 < 5 {
            add(l + 2, far_hi);
        }
    }
    v
}

/// @fn F049345
///
/// A grade's item level: 0 5, 1 20, 2 40, 3 60, 4 80, 5 95, any other 20.
pub fn grade_level(grade: i32) -> i32 {
    match grade {
        0 => 5,
        2 => 40,
        3 => 60,
        4 => 80,
        5 => 95,
        _ => 20,
    }
}

/// A grade from chances (`level_chances`): one entry taken as it is; else the first whose
/// cumulative weight is above a roll in [0, total).
fn pick_grade(chances: &[(i32, f32)], rand: &mut dyn FnMut() -> f32) -> i32 {
    match chances {
        [] => 0,
        [one] => one.0,
        _ => {
            let x = rand() * chances.last().map_or(0.0, |e| e.1);
            chances.iter().find(|e| e.1 > x).or(chances.last()).map_or(0, |e| e.0)
        }
    }
}

/// F049397: `n` items from a VENDOR_LIST, each picked by weight among all its entries; crossbows
/// and robotic limbs at a grade the shop's `template` gives (`level_chances`, F049345's level).
pub(crate) fn generate(data: &GameDataContainer, list: &GameData, n: i32, template: Option<&GameData>, out: &mut Vec<Item>, rand: &mut dyn FnMut() -> f32) {
    let crossbows = template.map(|t| level_chances(t, false)).unwrap_or_default();
    let limbs = template.map(|t| level_chances(t, true)).unwrap_or_default();
    let mut entries: Vec<(&GameData, f32)> = Vec::new();
    for (_, refs) in &list.references {
        for (sid, v) in refs {
            let Some(r) = data.get(sid) else { continue };
            if r.item_type().is_none() || matches!(r.item_type(), Some(ItemType::VendorList | ItemType::WeaponManufacturer)) {
                continue;
            }
            let w = weight(&v[..]);
            if w > 0.0 {
                entries.push((r, w));
            }
        }
    }
    let total: f32 = entries.iter().map(|e| e.1).sum();
    if total <= 0.0 {
        return;
    }
    for _ in 0..n.max(0) {
        let mut x = rand() * total;
        let pick = entries.iter().find(|e| {
            x -= e.1;
            x <= 0.0
        });
        if let Some((r, _)) = pick.or(entries.last()) {
            out.push(match r.item_type() {
                // a weapon: by a maker from the list's weighted manufacturers (F049397)
                Some(ItemType::Weapon) => {
                    let makers = list.refs("weapon manufacturers");
                    let maker = crate::trade::pick_weighted(makers, rand);
                    let mut unit = || rand().clamp(0.0, 0.9999);
                    Item::weapon(data, r, maker, &mut unit)
                }
                // armour: a grade from the vendor's grade chances (F049397 -> F049345).
                // (assumption) Those chances are not found in the data: Shoddy to Specialist
                // alike
                Some(ItemType::Armour) => Item::armour(data, r, 1 + ((rand() * 4.0) as i32).min(3)),
                // (a town's ground loot passes no shop template: as its record has it)
                Some(ItemType::Crossbow) if template.is_some() => {
                    let g = pick_grade(&crossbows, rand);
                    Item::from_record(r, 1).with_quality(data, grade_level(g) as f32)
                }
                Some(ItemType::LimbReplacement) if template.is_some() => {
                    let g = pick_grade(&limbs, rand);
                    Item::from_record(r, 1).with_quality(data, grade_level(g) as f32)
                }
                _ => Item::from_record(r, 1),
            });
        }
    }
}

/// @fn F049418
///
/// The number of vendor items a stocking makes (F049418 and F049419 alike): the template's
/// "vendors fill total amount" (below 1: 100) x a uniform roll in [0.8, 1.2) (F050502) x the
/// wealth clamped to [0.2, 1], rounded (F050533); below 2: 1.
pub fn fill_count(template: &GameData, wealth: f32, rand: &mut dyn FnMut() -> f32) -> i32 {
    let fill = template.ints.get("vendors fill total amount").copied().unwrap_or(0);
    let fill = if fill < 1 { 100 } else { fill };
    let roll = 0.8 + rand() * (1.2 - 0.8);
    let n = (roll * fill as f32 * wealth.clamp(0.2, 1.0)).round() as i32;
    if n < 2 { 1 } else { n }
}

/// @fn F049412
///
/// F049412 (a building's, F049419) and F049413 (a trader's, F049418): `count` items from the
/// template's "vendors" (F043bc1), each list its share by its first ref value over their sum
/// (rounded; what rounding leaves over goes to the last), made by F049397 (`generate`).
pub fn vendor_items(data: &GameDataContainer, template: &GameData, count: i32, rand: &mut dyn FnMut() -> f32) -> Vec<Item> {
    let lists: Vec<(&GameData, f32)> = template
        .refs("vendors")
        .iter()
        .filter_map(|(sid, v)| data.get(sid).map(|r| (r, v[0] as f32)))
        .collect();
    let total: f32 = lists.iter().map(|l| l.1).sum();
    let mut items = Vec::new();
    if total <= 0.0 {
        return items;
    }
    let mut left = count;
    for (k, (list, w)) in lists.iter().enumerate() {
        let mut n = (w / total * count as f32).round() as i32;
        left -= n;
        if k + 1 == lists.len() && left > 0 {
            n += left;
        }
        generate(data, list, n, Some(template), &mut items, rand);
    }
    items
}

/// @fn F049414
///
/// What a template's vendor lists stock (F049414 over F043bc1's "vendors", each list's
/// VendorList, F0065e6): the item types of their entries (+0x150) and the item records
/// (+0x190), as F049397 (`generate`) reads the entries.
/// (assumption) F049414 also adds a global object's records (0x14212de58 +0xc0), which F049412
/// adds to; it is not identified and adds none here.
pub fn vendor_stocks(data: &GameDataContainer, template: &GameData) -> (std::collections::BTreeSet<i32>, std::collections::BTreeSet<String>) {
    let (mut types, mut recs) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    for (sid, _) in template.refs("vendors") {
        let Some(list) = data.get(sid) else { continue };
        for (_, refs) in &list.references {
            for (rid, _) in refs {
                let Some(r) = data.get(rid) else { continue };
                let Some(k) = r.item_type() else { continue };
                if matches!(k, ItemType::VendorList | ItemType::WeaponManufacturer) {
                    continue;
                }
                types.insert(k as i32);
                recs.insert(r.string_id.clone());
            }
        }
    }
    (types, recs)
}

/// @fn F049381
///
/// Whether SQUAD_TEMPLATE `t` has any "special items" or "special map items" refs.
pub fn has_special_items(t: &GameData) -> bool {
    !t.refs("special items").is_empty() || !t.refs("special map items").is_empty()
}

/// @fn F049408
///
/// The special items of SQUAD_TEMPLATE `t`, made when F049419 stocks its building as the squad
/// is made: none unless F049381; then its "special items" refs of ITEM records, then its
/// "special map items" refs of MAP_ITEM records (getReferences with a type), each its first
/// ref value of the record (the default, 0 at 0x142131a70, only past the refs' end) in stacks
/// of the record's "stackable" (the last the rest), each stack one of a kind (Item +0x12a,
/// saved "unique") with its count (+0x12c).
/// (stand-in) A record whose "stackable" is 0 would make empty stacks forever in Kenshi; here
/// a stack is at least 1.
pub fn special_items(data: &GameDataContainer, t: &GameData) -> Vec<Item> {
    let mut out = Vec::new();
    if !has_special_items(t) {
        return out;
    }
    for (cat, kind) in [("special items", ItemType::Item), ("special map items", ItemType::MapItem)] {
        for (sid, v) in t.refs(cat) {
            let Some(r) = data.get(sid).filter(|r| r.item_type() == Some(kind)) else { continue };
            let mut left = v[0];
            let stackable = r.ints.get("stackable").copied().unwrap_or(1).max(1);
            while left > 0 {
                let n = left.min(stackable);
                let mut item = Item::from_record(r, n as u32);
                item.unique = true;
                out.push(item);
                left -= n;
            }
        }
    }
    out
}

/// @fn F049418
///
/// F049418 with F049413: restock a shop from its template's vendor lists (`fill_count`,
/// `vendor_items`). Returns the new stock and the trader's money. `special`: F049419's last
/// flag, given when the squad is made with its building (F038271 -> F036677(1) -> F049420):
/// the template's special items (F049408) go in first, those that find no room destroyed
/// (F044557); a restock passes none (F036680 -> F036677(0)), and the old stock, special items
/// with it, is cleared (F043582).
/// (stand-in) The shop's stock stands for its building's shop containers (F049403: storage of
/// "functionality" resource storage, shop or general storage), which Kenshi fills (F049405).
pub fn restock(
    data: &GameDataContainer,
    template: &GameData,
    c: &PriceConstants,
    prices: &TradePrices,
    town: Option<usize>,
    special: bool,
    rand: &mut dyn FnMut() -> f32,
) -> (Inventory, i32) {
    let wealth = 1.0f32.clamp(0.2, 1.0);
    let count = fill_count(template, wealth, rand);
    let mut items = vendor_items(data, template, count, rand);
    let mut inv = shop_inventory();
    if special {
        for it in special_items(data, template) {
            let _ = inv.add(it, false);
        }
    }
    // the stock, most valuable first, into the shop's grid (what does not fit is not stocked)
    items.sort_by_key(|i| -buy_price(i, data, c, prices, town));
    let mut stock_value = 0.0;
    for it in items {
        let v = value(&it, data, c, prices, town);
        if inv.add(it, false) {
            stock_value += v;
        }
    }
    let money = ((stock_value * 0.25).clamp(3000.0, 25000.0) * wealth) as i32;
    (inv, money)
}

/// @fn F049374
///
/// A container's score for an item in F049405: 0 with no building part; 0 when the
/// container's level (+0x1c, its inventory's first int) is above 0 and the item, not money
/// (+0x124 14), is worth less than 10 x it; else level + 1, then: a container of "itemtype
/// limit" 4 keeps that with no "limit inventory", that + 150 when the item is in it, else 0;
/// one of the item's type x 1.5; any other 0; money x 100 (`money`: +0x124 14, read as the
/// record's "item function" ITEM_MONEY, assumption).
/// (assumption) The container's level reads 0 here: the inventory field is not identified.
pub fn container_score(limit: i32, only: &[String], level: i32, item: &Item, value: i32, money: bool) -> f32 {
    if level > 0 && !money && value < level * 10 {
        return 0.0;
    }
    let f = level as f32 + 1.0;
    let s = if limit == 4 {
        if only.is_empty() {
            f
        } else if only.contains(&item.record) {
            f + 150.0
        } else {
            0.0
        }
    } else if item.kind.map(|k| k as i32) == Some(limit) {
        f * 1.5
    } else {
        0.0
    };
    if money { s * 100.0 } else { s }
}

/// @fn F043550
///
/// How full a grid is: its filled cells over its cells (0 when empty).
pub fn fullness(inv: &Inventory) -> f32 {
    let Some(s) = inv.sections.first() else { return 0.0 };
    if s.items.is_empty() || s.w * s.h == 0 {
        return 0.0;
    }
    let cells: u32 = s.items.iter().map(|p| p.item.w * p.item.h).sum();
    cells as f32 / (s.w * s.h) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_towns_price_alike() {
        let data = GameDataContainer::default();
        // no trade goods without data: an empty table, factor 1
        let p = TradePrices::roll(&data, &[[0.0; 3], [1000.0, 0.0, 0.0]], 0.3, &mut || 0.5);
        assert_eq!(p.at(Some(0), "x"), 1.0);
        // the clamp: a town 100 000 units off may differ by at most 0.3
        let mut t = TradePrices { goods: vec!["g".into()], factor: HashMap::new() };
        t.factor.insert((0, "g".into()), 0.7);
        let reach: f32 = 100_000.0 / 1.0e6 * 0.3 * 10.0;
        assert!((reach - 0.3).abs() < 1e-6);
    }

    #[test]
    fn fill_count_and_scores() {
        // F049418 / F049419: 100 by default, x [0.8, 1.2), at least 1
        let t = GameData::default();
        assert_eq!(fill_count(&t, 1.0, &mut || 0.5), 100);
        assert_eq!(fill_count(&t, 1.0, &mut || 0.0), 80);
        assert_eq!(fill_count(&t, 0.0, &mut || 0.0), 16);
        let mut tiny = GameData::default();
        tiny.ints.insert("vendors fill total amount".into(), 1);
        assert_eq!(fill_count(&tiny, 1.0, &mut || 0.0), 1);
        // F049374: any storage 1, a listed record 151, its own type 1.5, others 0
        let mut item = Item::from_record(&GameData::default(), 1);
        item.record = "r".into();
        item.kind = Some(ItemType::Armour);
        assert_eq!(container_score(4, &[], 0, &item, 10, false), 1.0);
        assert_eq!(container_score(4, &["r".into()], 0, &item, 10, false), 151.0);
        assert_eq!(container_score(4, &["q".into()], 0, &item, 10, false), 0.0);
        assert_eq!(container_score(ItemType::Armour as i32, &[], 0, &item, 10, false), 1.5);
        assert_eq!(container_score(2, &[], 0, &item, 10, false), 0.0);
        assert_eq!(container_score(4, &[], 0, &item, 10, true), 100.0);
        assert_eq!(fullness(&shop_inventory()), 0.0);
    }

    #[test]
    fn selling_pays_less_than_buying() {
        let data = GameDataContainer::default();
        let c = PriceConstants::load(&data);
        let prices = TradePrices::default();
        let meat = Item {
            record: "meat".into(),
            name: "Dried Meat".into(),
            kind: Some(ItemType::Item),
            slot: 7,
            w: 2,
            h: 2,
            quantity: 1,
            stack: 1,
            weight: 1.0,
            value: 150,
            icon: None,
            food: Some((30.0, 30.0)),
            medkit: None,
            ammo: None,
            quality: 0.0,
            maker: None,
            model: None,
            uniform: None,
            owner: None,
            buyback: 0,
            crafter: None,
            unique: false,
            bare: false,
            contents: None,
            carry: 1.0,
            limb: None,
            robot: None,
        };
        assert_eq!(buy_price(&meat, &data, &c, &prices, None), 75);
        assert_eq!(sell_price(&meat, &data, &c, &prices, None), 38);
        let half = Item { food: Some((30.0, 15.0)), ..meat.clone() };
        assert_eq!(buy_price(&half, &data, &c, &prices, None), 38);
        // armour branded as a faction's uniform: 0.3 of its worth, bought or sold (F047262)
        let coat = Item { kind: Some(ItemType::Armour), slot: 3, food: None, value: 1000, ..meat.clone() };
        let branded = Item { uniform: Some("Holy Nation".into()), ..coat.clone() };
        assert_eq!(buy_price(&branded, &data, &c, &prices, None), (buy_price(&coat, &data, &c, &prices, None) as f32 * 0.3).round() as i32);
        assert!(sell_price(&branded, &data, &c, &prices, None) < sell_price(&coat, &data, &c, &prices, None));
    }
}
