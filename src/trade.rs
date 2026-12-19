//! Prefilled search on the official trade site (opened in the browser by the player).

use crate::item::{Item, Kind, Rarity, Side};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

pub const LEAGUE: &str = "Conquerors of Wraeclast";

#[derive(Deserialize)]
pub struct TradeStats {
    /// category (explicit, implicit, fractured, desecrated, crafted) -> text -> stat id
    stats: HashMap<String, HashMap<String, String>>,
}

impl TradeStats {
    /// Stat id for a mod line template ("+#% to Cold Resistance").
    fn id_for(&self, template: &str, side: Side, kind: Kind, local: bool) -> Option<&str> {
        let t = template.trim_start_matches('+');
        let cats: &[&str] = match (side, kind) {
            (Side::Implicit, _) => &["implicit"],
            (_, Kind::Fractured) => &["explicit", "fractured"],
            (_, Kind::Desecrated) => &["explicit", "desecrated"],
            (_, Kind::Crafted) => &["explicit", "crafted"],
            (_, Kind::Normal) => &["explicit"],
        };
        for cat in cats {
            let Some(m) = self.stats.get(*cat) else { continue };
            if local {
                if let Some(id) = m.get(&format!("{t} (Local)")) {
                    return Some(id);
                }
            }
            if let Some(id) = m.get(t).or_else(|| m.get(template)) {
                return Some(id);
            }
        }
        None
    }
}

fn is_weapon(class: &str) -> bool {
    ["Sword", "Axe", "Mace", "Dagger", "Claw", "Flail", "Spear", "Quarterstaves", "Bow", "Crossbow", "Talisman", "Trap", "Wand", "Staves", "Sceptre"]
        .iter()
        .any(|w| class.contains(w))
}

fn is_armour(class: &str) -> bool {
    ["Body Armours", "Helmets", "Gloves", "Boots", "Shields", "Bucklers", "Foci", "Targes"].contains(&class)
}

/// Trade site URL with the base type and the item's mods as stat filters (see `query`).
pub fn search_url(item: &Item, base: &str, ts: &TradeStats, good: &[bool]) -> String {
    format!(
        "https://www.pathofexile.com/trade2/search/poe2/{}?q={}",
        encode(LEAGUE),
        encode(&query(item, base, ts, good, false).to_string())
    )
}

/// Search body `{"query":..., "sort":...}`: implicits as enabled filters, every explicit
/// mod as a filter, with the non-good ones disabled when any mod in `good` (parallel to
/// item.mods) is marked. Minimums are 90% of the roll; `relaxed` uses 75% and drops the
/// disabled filters ("check similar").
pub fn query(item: &Item, base: &str, ts: &TradeStats, good: &[bool], relaxed: bool) -> Value {
    let any_good = good.iter().any(|&g| g);
    let factor = if relaxed { 0.75 } else { 0.9 };
    let explicit = item.mods.iter().enumerate().filter(|(_, m)| matches!(m.side, Side::Prefix | Side::Suffix | Side::Unknown) && !m.unrevealed);
    let mods = item.implicits.iter().map(|m| (m, false)).chain(explicit.map(|(i, m)| (m, any_good && !good.get(i).copied().unwrap_or(false))));
    /// One stat filter: rolls of every contributing mod line are summed before the minimum.
    struct Filter {
        id: String,
        sum: Option<f64>,
        /// Every contributing line is a whole number of at most 10 (+3 Melee).
        small: bool,
        lines: f64,
        disabled: bool,
    }
    let mut mins: Vec<Filter> = vec![];
    for (m, disabled) in mods {
        if relaxed && disabled {
            continue;
        }
        for (template, rolls) in m.templates.iter().zip(&m.rolls) {
            let defence = ["Armour", "Evasion", "Energy Shield", "Block"].iter().any(|d| template.contains(d));
            let local = is_weapon(&item.class) || (is_armour(&item.class) && defence);
            let Some(id) = ts.id_for(template, m.side, m.kind, local) else { continue };
            let value = (!rolls.is_empty()).then(|| rolls.iter().map(|r| r.value).sum::<f64>() / rolls.len() as f64);
            let small = value.is_some_and(|v| v.fract() == 0.0 && v <= 10.0) && rolls.iter().all(|r| r.value.fract() == 0.0 && r.value <= 10.0);
            // The same stat from two mods (e.g. a hybrid) is summed on the site.
            // Merge only filters that are both enabled or both disabled.
            match mins.iter_mut().find(|f| f.id == id && f.disabled == disabled) {
                Some(f) => {
                    f.sum = Some(f.sum.unwrap_or(0.0) + value.unwrap_or(0.0));
                    f.small &= small;
                    f.lines += 1.0;
                }
                None => mins.push(Filter { id: id.to_string(), sum: value, small, lines: 1.0, disabled }),
            }
        }
    }
    let filters: Vec<_> = mins
        .into_iter()
        .map(|f| match f.sum {
            Some(v) => {
                // Small whole-number rolls (+3 to Level of all Melee Skills) stay exact: 90% of 3
                // would also match +2. Relaxed allows one less per contributing roll.
                let min = match (f.small, relaxed) {
                    (true, false) => v,
                    (true, true) => (v * factor).floor().max(v - f.lines),
                    _ => (v * factor).floor(),
                };
                json!({ "id": f.id, "disabled": f.disabled, "value": { "min": min } })
            }
            None => json!({ "id": f.id, "disabled": f.disabled }),
        })
        .collect();
    let mut query = json!({
        "status": { "option": "available" },
        "type": base,
        "stats": [{ "type": "and", "filters": filters }],
    });
    if item.rarity == Rarity::Unique {
        // Non-corrupted copies only.
        // An unidentified unique's name line is only its base type: search by base.
        if !item.unidentified {
            query["name"] = json!(item.name);
        }
        query["filters"] = json!({ "misc_filters": { "filters": { "corrupted": { "option": "false" } } } });
    }
    if matches!(item.rarity, Rarity::Normal | Rarity::Magic) {
        query["filters"] = json!({ "misc_filters": { "filters": { "ilvl": { "min": item.item_level } } } });
    }
    json!({ "query": query, "sort": { "price": "asc" } })
}

/// White copies of a base type (rarity normal, not corrupted, any item level), cheapest
/// first: what a replacement base costs when deciding on an Omen of Chance.
pub fn base_query(base: &str) -> Value {
    json!({
        "query": {
            "status": { "option": "available" },
            "type": base,
            "stats": [{ "type": "and", "filters": [] }],
            "filters": {
                "type_filters": { "filters": { "rarity": { "option": "normal" } } },
                "misc_filters": { "filters": { "corrupted": { "option": "false" } } },
            },
        },
        "sort": { "price": "asc" },
    })
}

pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
