//! Embedded mod data (from poe2db.tw, see tools/import_poe2db.py), targets and prices.

use crate::item::{Item, Kind, Mod, Side};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Deserialize)]
pub struct BaseInfo {
    pub name: String,
    pub group: String,
    /// Weights copied from sibling classes, named in `borrowed_from` ("Bucklers").
    pub borrowed: bool,
    #[serde(default)]
    pub borrowed_from: String,
}

#[derive(Deserialize)]
pub struct ModDef {
    pub id: String,
    /// Template, e.g. "+#% to Cold Resistance"; hybrid lines joined with ", ".
    pub t: String,
    /// 'p' prefix, 's' suffix.
    pub a: char,
    /// 'n' normal pool, 'd' desecrated, 'e' essence/alloy only.
    pub k: char,
    /// Mod groups (one mod per group per item).
    pub g: Vec<String>,
}

/// (tier level, weight or -1 if unknown, value ranges)
pub type TierRow = (u32, i32, Vec<[f64; 2]>);

#[derive(Deserialize)]
pub struct Essence {
    pub name: String,
    /// base id -> (mod index, mod level)
    pub bases: HashMap<String, (usize, u32)>,
}

#[derive(Deserialize)]
struct RawData {
    source: String,
    bases: HashMap<String, BaseInfo>,
    items: HashMap<String, String>,
    mods: Vec<ModDef>,
    tiers: HashMap<String, HashMap<String, Vec<TierRow>>>,
    essences: Vec<Essence>,
}

pub struct Data {
    pub source: String,
    pub bases: HashMap<String, BaseInfo>,
    items: HashMap<String, String>,
    pub mods: Vec<ModDef>,
    /// per mod index: base id -> ladder sorted by tier level (lowest first)
    pub tiers: Vec<HashMap<String, Vec<TierRow>>>,
    pub essences: Vec<Essence>,
    by_template: HashMap<String, Vec<usize>>,
}

/// Result of matching an item mod against the data.
#[derive(Clone, Debug)]
pub struct Matched {
    pub mod_idx: usize,
    /// Tier from the top of the ladder for this base (1 = best).
    pub rank: Option<u32>,
    /// Tier level (the item level the tier needs).
    pub level: Option<u32>,
}

impl Data {
    pub fn load(json: &str) -> Result<Data, String> {
        let raw: RawData = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let mut tiers: Vec<HashMap<String, Vec<TierRow>>> = (0..raw.mods.len()).map(|_| HashMap::new()).collect();
        for (k, v) in raw.tiers {
            if let Ok(i) = k.parse::<usize>() {
                if i < tiers.len() {
                    tiers[i] = v;
                }
            }
        }
        let mut by_template: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, m) in raw.mods.iter().enumerate() {
            by_template.entry(m.t.to_lowercase()).or_default().push(i);
        }
        Ok(Data {
            source: raw.source,
            bases: raw.bases,
            items: raw.items,
            mods: raw.mods,
            tiers,
            essences: raw.essences,
            by_template,
        })
    }

    /// Base type name and data base id for an item. Magic titles contain affix
    /// words, so the longest known base name inside the title wins.
    pub fn resolve_base(&self, item: &Item) -> (String, Option<String>) {
        if let Some(id) = self.items.get(&item.base) {
            return (item.base.clone(), Some(id.clone()));
        }
        let best = self
            .items
            .iter()
            .filter(|(name, _)| item.name.contains(name.as_str()))
            .max_by_key(|(name, _)| name.len());
        match best {
            Some((name, id)) => (name.clone(), Some(id.clone())),
            None => (item.base.clone(), None),
        }
    }

    pub fn ladder(&self, mod_idx: usize, base: &str) -> Option<&Vec<TierRow>> {
        self.tiers[mod_idx].get(base)
    }

    /// Find the data mod for an item mod: template (any line order) + side + kind,
    /// then the tier whose value ranges fit the rolls best.
    pub fn match_mod(&self, base: Option<&str>, m: &Mod) -> Option<Matched> {
        if m.unrevealed || m.templates.is_empty() || matches!(m.side, Side::Implicit | Side::Unique) {
            return None;
        }
        // Ties go to the definition whose kind fits the mod (essence only for crafted mods).
        let preferred = |k: char| match m.kind {
            Kind::Crafted => k == 'e',
            Kind::Desecrated => k == 'd',
            _ => k == 'n',
        };
        let mut best: Option<((i32, bool), Matched)> = None;
        for perm in permutations(m.templates.len()) {
            let key = perm.iter().map(|&i| m.templates[i].as_str()).collect::<Vec<_>>().join(", ").to_lowercase();
            let Some(cands) = self.by_template.get(&key) else { continue };
            let rolls: Vec<_> = perm.iter().flat_map(|&i| m.rolls[i].iter().copied()).collect();
            for &ci in cands {
                let d = &self.mods[ci];
                let side_ok = match m.side {
                    Side::Prefix => d.a == 'p',
                    Side::Suffix => d.a == 's',
                    _ => true,
                };
                let kind_ok = match m.kind {
                    Kind::Desecrated => d.k == 'd' || d.k == 'n',
                    _ => d.k == 'n' || d.k == 'e',
                };
                if !side_ok || !kind_ok {
                    continue;
                }
                let mut cand = ((0, preferred(d.k)), Matched { mod_idx: ci, rank: None, level: None });
                if let Some(ladder) = base.and_then(|b| self.ladder(ci, b)) {
                    cand.0 .0 = 1;
                    for (i, row) in ladder.iter().enumerate() {
                        let rank = (ladder.len() - i) as u32;
                        let score = 1 + fit_score(&row.2, &rolls) + if m.tier == Some(rank) { 2 } else { 0 };
                        if score > cand.0 .0 {
                            cand = ((score, preferred(d.k)), Matched { mod_idx: ci, rank: Some(rank), level: Some(row.0) });
                        }
                    }
                }
                if best.as_ref().is_none_or(|b| cand.0 > b.0) {
                    best = Some(cand);
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Weighted odds of one random added mod (Exalt/Chaos/Regal/Augment/Transmute).
    /// `wanted` gives the target label of a wanted mod at a tier rank; the weight is also
    /// summed per label.
    pub fn add_mod_odds(&self, q: &OddsQuery, wanted: &dyn Fn(usize, u32) -> Option<String>) -> Odds {
        let from = self.bases.get(q.base).filter(|b| b.borrowed).map(|b| b.borrowed_from.clone());
        let mut o = Odds { estimated_from: from, ..Default::default() };
        for (i, d) in self.mods.iter().enumerate() {
            if d.k != 'n' || !((d.a == 'p' && q.prefix) || (d.a == 's' && q.suffix)) {
                continue;
            }
            if d.g.iter().any(|g| q.exclude.contains(g)) {
                continue;
            }
            let Some(ladder) = self.ladder(i, q.base) else { continue };
            for (ti, row) in ladder.iter().enumerate() {
                if row.0 > q.ilvl || row.0 < q.floor {
                    continue;
                }
                if row.1 < 0 {
                    o.unknown_rows += 1;
                    continue;
                }
                let w = row.1 as f64;
                o.known_rows += 1;
                o.pool += w;
                if let Some(label) = wanted(i, (ladder.len() - ti) as u32) {
                    o.good += w;
                    *o.by_label.entry(label).or_default() += w;
                }
            }
        }
        o
    }
}

pub struct OddsQuery<'a> {
    pub base: &'a str,
    pub ilvl: u32,
    pub prefix: bool,
    pub suffix: bool,
    /// Minimum modifier level (Greater 35, Perfect 50; Transmute/Augment 44/70).
    pub floor: u32,
    pub exclude: &'a HashSet<String>,
}

#[derive(Default, Debug, Clone)]
pub struct Odds {
    pub pool: f64,
    pub good: f64,
    /// Wanted weight per target label ("life").
    pub by_label: BTreeMap<String, f64>,
    pub unknown_rows: usize,
    pub known_rows: usize,
    /// The classes a borrowed ladder came from.
    pub estimated_from: Option<String>,
}

impl Odds {
    /// The chance of a good mod; none when nothing weighted can roll, or when more
    /// than a quarter of the tiers that can roll have no known weight.
    pub fn p(&self) -> Option<f64> {
        (self.pool > 0.0 && !self.too_unknown()).then(|| self.good / self.pool)
    }
    fn too_unknown(&self) -> bool {
        self.unknown_rows * 4 > self.unknown_rows + self.known_rows
    }
    /// Label for the UI: "37.5% good", "odds unknown". The caveat is shown apart.
    pub fn label(&self) -> String {
        match self.p() {
            None if self.too_unknown() => "odds unknown: too many unweighted mods".into(),
            None => "odds unknown".into(),
            Some(p) => format!("{:.1}% good", p * 100.0),
        }
    }

    /// Each wanted target label with its chance, most likely first; empty without odds.
    pub fn wanted(&self) -> Vec<(String, f64)> {
        if self.p().is_none() {
            return vec![];
        }
        let mut v: Vec<(String, f64)> = self.by_label.iter().map(|(l, w)| (l.clone(), w / self.pool)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// The one sentence every step with these odds must show: where the weights came
    /// from and whether some are unknown; empty when the odds are plain.
    pub fn caveat(&self) -> String {
        Odds::caveat_of([self])
    }

    /// The caveat for several odds shown together (a comparison table).
    pub fn caveat_of<'a>(all: impl IntoIterator<Item = &'a Odds>) -> String {
        let (mut from, mut unknown) = (None, false);
        for o in all {
            from = from.or(o.estimated_from.as_deref());
            unknown |= o.unknown_rows > 0;
        }
        match (from, unknown) {
            (Some(f), true) => format!("Odds are estimated from {f}; some mod weights are unknown."),
            (Some(f), false) => format!("Odds are estimated from {f}."),
            (None, true) => "Odds are estimates: some mod weights are unknown.".into(),
            (None, false) => String::new(),
        }
    }
}

/// How well rolls fit a tier's ranges: 4 for exact ranges, 2 for values inside.
fn fit_score(ranges: &[[f64; 2]], rolls: &[crate::item::Roll]) -> i32 {
    if ranges.len() != rolls.len() || rolls.is_empty() {
        return 0;
    }
    let exact = rolls.iter().zip(ranges).all(|(r, g)| {
        r.range.is_some_and(|(lo, hi)| (lo - g[0]).abs() < 0.011 && (hi - g[1]).abs() < 0.011)
    });
    if exact {
        return 4;
    }
    let inside = rolls.iter().zip(ranges).all(|(r, g)| r.value >= g[0] - 0.011 && r.value <= g[1] + 0.011);
    if inside {
        2
    } else {
        0
    }
}

fn permutations(n: usize) -> Vec<Vec<usize>> {
    match n {
        2 => vec![vec![0, 1], vec![1, 0]],
        3 => vec![vec![0, 1, 2], vec![0, 2, 1], vec![1, 0, 2], vec![1, 2, 0], vec![2, 0, 1], vec![2, 1, 0]],
        _ => vec![(0..n).collect()],
    }
}

// ---------- targets ----------

#[derive(Deserialize)]
pub struct Targets {
    pub slots: HashMap<String, Slot>,
}

#[derive(Deserialize)]
pub struct Slot {
    pub classes: Vec<String>,
    pub base_gate: Option<Gate>,
    pub good: Vec<Good>,
    /// Bone for desecration on this slot.
    pub bone: Option<String>,
}

#[derive(Deserialize)]
pub struct Gate {
    pub ilvl: u32,
    pub why: String,
}

#[derive(Deserialize)]
pub struct Good {
    pub groups: Vec<String>,
    /// Optional substring the template must contain (to pick one mod of a shared group).
    #[serde(default)]
    pub text: Option<String>,
    pub max_tier: u32,
    pub label: String,
}

impl Targets {
    pub fn slot_for(&self, class: &str) -> Option<(&str, &Slot)> {
        self.slots.iter().find(|(_, s)| s.classes.iter().any(|c| c == class)).map(|(k, s)| (k.as_str(), s))
    }
}

impl Slot {
    /// Label of the target this mod satisfies at this tier, if any.
    pub fn good_label(&self, d: &ModDef, rank: u32) -> Option<&str> {
        self.good
            .iter()
            .find(|g| {
                g.groups.iter().any(|x| d.g.contains(x))
                    && g.text.as_ref().is_none_or(|t| d.t.contains(t.as_str()))
                    && rank <= g.max_tier
            })
            .map(|g| g.label.as_str())
    }
}

// ---------- prices ----------

#[derive(Deserialize, Clone)]
pub struct Price {
    pub price: Option<f64>,
    pub checked: Option<String>,
}

#[derive(Deserialize)]
pub struct Prices {
    pub unit: String,
    pub prices: HashMap<String, Price>,
    /// Live currency-exchange prices (in `unit`), preferred over the table.
    #[serde(skip)]
    pub live: HashMap<String, Live>,
}

/// One refresh: per poe.ninja type, its parsed lines and Exalted-per-Divine rate, or an error.
pub type NinjaResults = Vec<(String, Result<(Vec<NinjaLine>, Option<f64>), String>)>;

/// poe.ninja unique prices (cached as ninja_uniques.json beside bag.json).
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Ninja {
    /// Unix seconds of the last refresh that updated any type; 0 = never fetched.
    pub fetched: u64,
    /// Unix seconds each type ("UniqueArmours") was last updated.
    #[serde(default)]
    pub types: BTreeMap<String, u64>,
    /// Exalted Orbs per Divine Orb at that time.
    pub ex_per_div: f64,
    pub lines: Vec<NinjaLine>,
}

/// One poe.ninja overview line (field names as in its API).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NinjaLine {
    pub name: String,
    #[serde(rename = "baseType")]
    pub base_type: String,
    /// Divines.
    #[serde(rename = "primaryValue")]
    pub value: f64,
    #[serde(rename = "listingCount")]
    pub listings: u64,
    #[serde(default)]
    pub corrupted: bool,
    /// The poe.ninja type it came from ("UniqueArmours"), so a failed type keeps its lines.
    #[serde(default, rename = "ninjaType")]
    pub ninja_type: String,
}

impl Ninja {
    /// One overview response: its lines (a line with null or missing fields is skipped)
    /// and the Exalted-per-Divine rate if given. No usable line is an error.
    pub fn parse(body: &str) -> Result<(Vec<NinjaLine>, Option<f64>), String> {
        let v: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("unexpected poe.ninja reply: {e}"))?;
        let lines = v["lines"].as_array().ok_or("unexpected poe.ninja reply: no lines")?;
        let parsed: Vec<NinjaLine> = lines.iter().filter_map(|l| serde_json::from_value(l.clone()).ok()).collect();
        if parsed.is_empty() {
            return Err(format!("no usable lines (of {})", lines.len()));
        }
        Ok((parsed, v["core"]["rates"]["exalted"].as_f64()))
    }

    /// When a line's type was last updated (the last refresh for lines cached before
    /// types were recorded).
    pub fn type_time(&self, ninja_type: &str) -> u64 {
        self.types.get(ninja_type).copied().unwrap_or(self.fetched)
    }

    /// The cache after a refresh: types that parsed replace their lines, failed types keep
    /// their cached ones, and the rate comes from the first type that gave one. Also returns
    /// how many types updated.
    pub fn merge(&self, results: NinjaResults, fetched: u64) -> (Ninja, usize) {
        let mut out = Ninja { fetched, types: self.types.clone(), ex_per_div: 0.0, lines: vec![] };
        let (mut updated, mut rate) = (0, None);
        for (t, r) in results {
            match r {
                Ok((lines, ex)) => {
                    updated += 1;
                    rate = rate.or(ex);
                    out.types.insert(t.clone(), fetched);
                    out.lines.extend(lines.into_iter().map(|l| NinjaLine { ninja_type: t.clone(), ..l }));
                }
                Err(_) => out.lines.extend(self.lines.iter().filter(|l| l.ninja_type == t).cloned()),
            }
        }
        out.ex_per_div = rate.unwrap_or(self.ex_per_div);
        (out, updated)
    }

    /// The line for a unique: name and base type, else name only (most listings). A
    /// non-corrupted line, or for a corrupted item a corrupted line when there is one.
    pub fn find(&self, name: &str, base: &str, corrupted: bool) -> Option<&NinjaLine> {
        let pick = |same_base: bool| {
            let m = || self.lines.iter().filter(move |l| l.name == name && (!same_base || l.base_type == base));
            corrupted.then(|| m().filter(|l| l.corrupted).max_by_key(|l| l.listings)).flatten().or_else(|| m().filter(|l| !l.corrupted).max_by_key(|l| l.listings))
        };
        pick(true).or_else(|| pick(false))
    }
}

/// Hand-written Orb of Chance bases (data/chance_bases.json). No prices: a target's
/// `note` is shown when poe.ninja has no price for it.
#[derive(Deserialize, Default)]
pub struct ChanceBases {
    pub source: String,
    pub checked: String,
    pub bases: BTreeMap<String, ChanceBase>,
}

#[derive(Deserialize)]
pub struct ChanceBase {
    pub targets: Vec<ChanceTarget>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Deserialize)]
pub struct ChanceTarget {
    pub unique: String,
    pub note: String,
    /// Only bases up to this item level can become it (Lifesprig: 5).
    #[serde(default)]
    pub max_ilvl: Option<u32>,
}

/// NeverSink's unique tiers by base type (data/unique_tiers.json, tools/import_filter_tiers.py).
#[derive(Deserialize, Default)]
pub struct UniqueTiers {
    pub version: String,
    pub checked: String,
    pub tiers: HashMap<String, String>,
}

/// A live exchange price and when it was fetched (unix seconds).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Live {
    pub div: f64,
    pub at: u64,
}

impl Prices {
    fn find(&self, name: &str) -> Option<&Price> {
        self.prices.get(name)
    }

    /// Live price if fetched, else the listed price, checked or not.
    pub fn price(&self, name: &str) -> Option<f64> {
        self.live.get(name).map(|l| l.div).or_else(|| self.find(name).and_then(|p| p.price))
    }

    /// Total price of these items, if every one is known.
    pub fn sum(&self, names: &[&str]) -> Option<f64> {
        names.iter().map(|n| self.price(n)).sum()
    }

    /// One price for the plan: "2.0 div" from 1 div; below that "23 ex" or "2.5 ex"
    /// when the Exalted Orb price is known, else "0.06 div".
    pub fn fmt(&self, v: f64) -> String {
        let ex = self.price("Exalted Orb").filter(|&e| e > 0.0).map(|e| v / e);
        match ex {
            _ if v >= 1.0 => format!("{v:.1} {}", self.unit),
            Some(x) if x >= 9.95 => format!("{x:.0} ex"),
            // A trailing ".0" is dropped; amounts that would round to 0 ex stay in div.
            Some(x) if x >= 0.05 => format!("{} ex", format!("{x:.1}").trim_end_matches(".0")),
            _ if v >= 0.01 => format!("{v:.2} {}", self.unit),
            _ => format!("{v:.3} {}", self.unit),
        }
    }

    /// ("~23 ex", "live, 3m ago"): the price and where it comes from (empty when it is
    /// the plain table price); ("price unknown", "") when any price is missing.
    pub fn cost(&self, names: &[&str]) -> (String, String) {
        if names.is_empty() {
            return ("-".into(), String::new());
        }
        let mut sum = 0.0;
        let mut unchecked = false;
        let mut any_static = false;
        let mut live_at: Option<u64> = None;
        for n in names {
            if let Some(l) = self.live.get(*n) {
                sum += l.div;
                live_at = Some(live_at.map_or(l.at, |a| a.min(l.at)));
                continue;
            }
            match self.find(n) {
                Some(Price { price: Some(p), checked }) => {
                    sum += p;
                    any_static = true;
                    unchecked |= checked.is_none();
                }
                _ => return ("price unknown".into(), String::new()),
            }
        }
        let source = match (unchecked, live_at) {
            (true, Some(at)) => format!("partly live, {}; price not checked", crate::price::age(at)),
            (true, None) => "price not checked".into(),
            (false, Some(at)) if any_static => format!("partly live, {}", crate::price::age(at)),
            (false, Some(at)) => format!("live, {}", crate::price::age(at)),
            _ => String::new(),
        };
        (format!("~{}", self.fmt(sum)), source)
    }
}
