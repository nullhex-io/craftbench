//! Verdict and crafting plan: a small rule table over the parsed item.
//! Sources: research/strategy.md, currencies.md, community-*.md, youtube.md (newer wins).
//! Only omens obtainable in 1.0 are ever suggested (no Coronation, Alchemy or
//! Greater Annulment omens: currencies.md 6b).

use crate::data::{ChanceBases, Data, Ninja, NinjaLine, Odds, OddsQuery, Prices, Slot, Targets, UniqueTiers};
use crate::item::{Item, Kind, Rarity, Side};
use crate::trade::TradeStats;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Craft,
    Check,
    Base,
    Salvage,
    Sell,
    /// Normal item whose base can become a valuable unique with an Orb of Chance.
    Chance,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Craft => "CRAFT",
            Verdict::Check => "CHECK",
            Verdict::Base => "BASE",
            Verdict::Salvage => "SALVAGE",
            Verdict::Sell => "SELL",
            Verdict::Chance => "CHANCE",
        }
    }

    /// Only items that may be worth crafting or checking get an automatic trade price check
    /// (CHANCE items get the white-base search and poe.ninja's unique prices instead).
    pub fn auto_price(self) -> bool {
        matches!(self, Verdict::Check | Verdict::Craft)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ModInfo {
    pub tier: Option<u32>,
    pub level: Option<u32>,
    /// Target label when the mod counts as good for this slot.
    pub good: Option<String>,
    pub groups: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub title: String,
    pub detail: String,
    pub odds: String,
    pub p: Option<f64>,
    pub cost: String,
    /// Currency, omen, essence or bone names the cost is made of (for live prices).
    pub items: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Advice {
    pub verdict: Verdict,
    pub reason: String,
    /// Short note for the bag row.
    pub note: String,
    pub base: String,
    /// Parallel to `item.mods`.
    pub mods: Vec<ModInfo>,
    pub steps: Vec<Step>,
    pub warnings: Vec<String>,
    /// A unique judged by NeverSink's tier (not on poe.ninja): an empty live result on an
    /// unidentified one keeps it.
    pub tier_based: bool,
}

pub struct Engine {
    pub data: Data,
    pub targets: Targets,
    pub prices: Prices,
    pub trade: TradeStats,
    /// poe.ninja unique prices; empty until the app loads its cache or fetches.
    pub ninja: Ninja,
    /// Unique name -> every base type it drops on.
    pub unique_bases: HashMap<String, Vec<String>>,
    /// Normal bases worth an Orb of Chance.
    pub chance: ChanceBases,
    /// NeverSink unique tiers by base type.
    pub tiers: UniqueTiers,
    /// Problem loading the prices.json override, for the header.
    pub notice: Option<String>,
}

impl Engine {
    /// Embedded data; prices.json next to the executable overrides the built-in prices.
    pub fn load() -> Engine {
        let mut notice = None;
        let prices_override = std::env::current_exe()
            .ok()
            .and_then(|p| match std::fs::read_to_string(p.with_file_name("prices.json")) {
                Ok(s) => Some(s),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => {
                    notice = Some(format!("prices.json next to the app could not be read ({e}); using built-in prices."));
                    None
                }
            })
            .and_then(|s| match serde_json::from_str(&s) {
                Ok(p) => Some(p),
                Err(e) => {
                    notice = Some(format!("prices.json next to the app is invalid ({e}); using built-in prices."));
                    None
                }
            });
        Engine {
            data: Data::load(include_str!("../data/craftdata.json")).expect("embedded craftdata.json"),
            targets: serde_json::from_str(include_str!("../data/targets.json")).expect("embedded targets.json"),
            prices: prices_override
                .unwrap_or_else(|| serde_json::from_str(include_str!("../data/prices.json")).expect("embedded prices.json")),
            trade: serde_json::from_str(include_str!("../data/trade_stats.json")).expect("embedded trade_stats.json"),
            ninja: Ninja::default(),
            unique_bases: serde_json::from_str(include_str!("../data/unique_bases.json")).expect("embedded unique_bases.json"),
            chance: serde_json::from_str(include_str!("../data/chance_bases.json")).expect("embedded chance_bases.json"),
            tiers: serde_json::from_str(include_str!("../data/unique_tiers.json")).expect("embedded unique_tiers.json"),
            notice,
        }
    }

    /// "~2.00 div" from poe.ninja (unique on `base`), else the hand-written value note.
    pub fn unique_value(&self, unique: &str, base: &str, note: &str) -> String {
        match self.ninja.find(unique, base, false) {
            Some(l) => format!("~{:.2} div", l.value),
            None => note.to_string(),
        }
    }

    /// NeverSink tier of a unique base type ("t1", "multispecial", ...), if listed.
    /// Runemastered and Runeforged bases share the plain base's tier.
    pub fn unique_tier(&self, base: &str) -> Option<&str> {
        let plain = base.strip_prefix("Runemastered ").or_else(|| base.strip_prefix("Runeforged ")).unwrap_or(base);
        self.tiers.tiers.get(plain).map(String::as_str)
    }

    /// Best NeverSink tier over the item's base line and, once identified, every base its
    /// unique drops on (so Runemastered bases inherit the plain base's tier).
    pub fn best_tier(&self, item: &Item) -> Option<&str> {
        let named = if item.unidentified { None } else { self.unique_bases.get(&item.name) };
        std::iter::once(&item.base).chain(named.into_iter().flatten()).filter_map(|b| self.unique_tier(b)).max_by_key(|t| tier_rank(Some(t)))
    }
}

struct Ctx<'a> {
    e: &'a Engine,
    item: &'a Item,
    base_id: Option<String>,
    slot: Option<(&'a str, &'a Slot)>,
    mods: Vec<ModInfo>,
}

fn side_name(s: Side) -> &'static str {
    if s == Side::Prefix {
        "prefix"
    } else {
        "suffix"
    }
}

fn names(cost: &[&str]) -> Vec<String> {
    cost.iter().map(|s| s.to_string()).collect()
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        format!("{n} {one}es")
    }
}

/// Currency tier: (orb prefix, minimum modifier level). `perfect` is passed only
/// where strategy.md 3.2 allows Perfect orbs.
fn tier_for(ilvl: u32, greater: u32, perfect: Option<u32>) -> (&'static str, u32) {
    match perfect {
        Some(f) => ("Perfect ", f),
        None if ilvl >= greater => ("Greater ", greater),
        None => ("", 0),
    }
}

/// Marker in the exalt step, replaced once all steps are known.
const JUNK: &str = "{junk}";

impl Ctx<'_> {
    fn good_count(&self) -> usize {
        self.mods.iter().filter(|m| m.good.is_some()).count()
    }
    fn groups(&self, skip: Option<usize>) -> HashSet<String> {
        self.mods
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != skip)
            .flat_map(|(_, m)| m.groups.iter().cloned())
            .collect()
    }
    fn odds(&self, prefix: bool, suffix: bool, floor: u32, skip: Option<usize>) -> Option<Odds> {
        let base = self.base_id.as_deref()?;
        let (_, slot) = self.slot?;
        let exclude = self.groups(skip);
        let q = OddsQuery { base, ilvl: self.item.item_level, prefix, suffix, floor, exclude: &exclude };
        let data = &self.e.data;
        Some(data.add_mod_odds(&q, &|mi, rank| slot.good_label(&data.mods[mi], rank).is_some()))
    }
    fn cost(&self, names: &[&str]) -> String {
        self.e.prices.cost(names)
    }
    fn step(&self, title: impl Into<String>, detail: impl Into<String>, odds: Option<&Odds>, cost: &[&str]) -> Step {
        Step {
            title: title.into(),
            detail: detail.into(),
            odds: odds.map(|o| o.label()).unwrap_or_else(|| "odds unknown".into()),
            p: odds.and_then(|o| o.p()),
            cost: self.cost(cost),
            items: names(cost),
        }
    }
    /// Step without computed odds.
    fn info(&self, title: impl Into<String>, detail: impl Into<String>, odds: &str, cost: &[&str]) -> Step {
        Step {
            title: title.into(),
            detail: detail.into(),
            odds: odds.into(),
            p: None,
            cost: if cost.is_empty() { String::new() } else { self.cost(cost) },
            items: names(cost),
        }
    }
    /// Transmute/Augment tier: Perfect (floor 70) at ilvl 82+ on boots, gloves,
    /// helmets and jewellery, else Greater (floor 44) from ilvl 44 (strategy.md 3.2).
    fn trans_tier(&self) -> (&'static str, u32) {
        let jewellery_or_armour = matches!(self.slot.map(|s| s.0), Some("boots" | "gloves" | "helmet" | "ring" | "amulet" | "belt"));
        tier_for(self.item.item_level, 44, (self.item.item_level >= 82 && jewellery_or_armour).then_some(70))
    }
    fn is_weapon(&self) -> bool {
        matches!(self.slot.map(|s| s.0), Some("martial_weapon" | "caster_weapon" | "sceptre"))
    }

    /// Best Greater Essence giving a good mod this item does not have yet.
    fn greater_essence(&self) -> Option<(String, String, u32)> {
        let base = self.base_id.as_deref()?;
        let (_, slot) = self.slot?;
        let have = self.groups(None);
        let data = &self.e.data;
        data.essences.iter().filter(|es| es.name.starts_with("Greater Essence of")).find_map(|es| {
            let &(mi, lvl) = es.bases.get(base)?;
            let d = &data.mods[mi];
            let rank = rank_of(data, mi, base, lvl)?;
            if d.g.iter().any(|g| have.contains(g)) || self.item.item_level < lvl {
                return None;
            }
            slot.good_label(d, rank).map(|_| (es.name.clone(), d.t.clone(), rank))
        })
    }

    /// Perfect Essence or Alloy that adds a good mod, with the Crystallisation side
    /// that removes junk: (essence, mod text, removed side, junk on side, removable on side).
    fn perfect_swap(&self) -> Option<(String, String, Side, usize, usize)> {
        if self.item.has_kind(Kind::Crafted) || self.item.mods.iter().any(|m| m.name.as_deref() == Some("of the Essence")) {
            return None;
        }
        let base = self.base_id.as_deref()?;
        let (_, slot) = self.slot?;
        let have = self.groups(None);
        let data = &self.e.data;
        let mut best: Option<(String, String, Side, usize, usize)> = None;
        for es in &data.essences {
            if !(es.name.starts_with("Perfect Essence of") || es.name.ends_with("Alloy")) {
                continue;
            }
            let Some(&(mi, lvl)) = es.bases.get(base) else { continue };
            let d = &data.mods[mi];
            let Some(rank) = rank_of(data, mi, base, lvl) else { continue };
            if d.g.iter().any(|g| have.contains(g)) || slot.good_label(d, rank).is_none() {
                continue;
            }
            let add_side = if d.a == 'p' { Side::Prefix } else { Side::Suffix };
            for rm in [Side::Prefix, Side::Suffix] {
                let removable: Vec<usize> = (0..self.item.mods.len())
                    .filter(|&i| self.item.mods[i].side == rm && !self.item.mods[i].fractured)
                    .collect();
                let junk = removable.iter().filter(|&&i| self.mods[i].good.is_none()).count();
                let room = rm == add_side
                    || (if add_side == Side::Prefix { self.item.open_prefixes() } else { self.item.open_suffixes() }) > 0;
                if junk == 0 || !room {
                    continue;
                }
                let better = best.as_ref().is_none_or(|b| junk * b.4 > b.3 * removable.len());
                if better {
                    best = Some((es.name.clone(), d.t.clone(), rm, junk, removable.len()));
                }
            }
        }
        best
    }

    /// Removable mods sharing the lowest level (what Omen of Whittling + Chaos removes);
    /// None when any removable mod's level is unknown.
    fn lowest_level_mods(&self) -> Option<Vec<usize>> {
        let removable: Vec<usize> = (0..self.item.mods.len()).filter(|&i| !self.item.mods[i].fractured).collect();
        let levels = removable.iter().map(|&i| self.mods[i].level).collect::<Option<Vec<u32>>>()?;
        let min = levels.iter().min();
        Some(removable.into_iter().zip(&levels).filter(|(_, l)| Some(*l) == min).map(|(i, _)| i).collect())
    }
}

fn rank_of(data: &Data, mi: usize, base: &str, lvl: u32) -> Option<u32> {
    let ladder = data.ladder(mi, base).filter(|l| !l.is_empty())?;
    let i = ladder.iter().position(|r| r.0 == lvl).unwrap_or(ladder.len() - 1);
    Some((ladder.len() - i) as u32)
}

/// Unique verdict from listings: CHECK under 3 listed, SELL from a 0.5 div median,
/// SALVAGE below that with 20+ listed, else CHECK.
pub fn unique_verdict(listed: u64, median5_div: Option<f64>) -> Verdict {
    match median5_div {
        _ if listed < 3 => Verdict::Check,
        Some(m) if m >= 0.5 => Verdict::Sell,
        Some(_) if listed >= 20 => Verdict::Salvage,
        _ => Verdict::Check,
    }
}

/// Keep or vendor from poe.ninja: 1 div or more is worth selling (price it live before
/// listing); cheaper with 5+ listings is vendor material; under 5 listings needs a check.
pub fn ninja_verdict(a: &mut Advice, l: &NinjaLine, n: &Ninja) {
    let when = crate::price::fetched_text(n.type_time(&l.ninja_type));
    (a.verdict, a.reason, a.note) = if l.value >= 1.0 {
        let few = if l.listings < 5 { format!(" (only {} listed)", l.listings) } else { String::new() };
        (
            Verdict::Sell,
            format!("Expensive: ~{:.1} div on poe.ninja ({when}). Press Check price before listing.{few}", l.value),
            format!("~{:.1} div (ninja)", l.value),
        )
    } else if l.listings >= 5 {
        // Without a known Exalted rate, say it in Divines rather than "~0 ex".
        let cheap = if n.ex_per_div > 0.0 { format!("~{:.0} ex", l.value * n.ex_per_div) } else { format!("~{:.2} div", l.value) };
        (Verdict::Salvage, format!("Cheap: {cheap} on poe.ninja: vendor or disenchant."), "vendor".into())
    } else {
        (Verdict::Check, format!("Few listings on poe.ninja (~{:.2} div): price check it.", l.value), "price check".into())
    };
}

/// A unique poe.ninja does not list, judged by NeverSink's tier for its base type.
fn tier_verdict(a: &mut Advice, tier: Option<&str>) {
    let (v, reason, note) = match tier {
        Some("t1" | "t2") => (Verdict::Sell, "Every unique on this base is valuable (NeverSink T1/T2): price check and sell.", "sell"),
        Some("multispecialhigh" | "multispecial") => (Verdict::Check, "One unique on this base is valuable (NeverSink): price check.", "price check"),
        Some("earlyleague" | "t3boss") => (Verdict::Check, "Low value; worth something early in the league.", "low"),
        _ => (Verdict::Salvage, "Low tier in NeverSink's list: vendor or disenchant for a Chance Shard.", "vendor"),
    };
    (a.verdict, a.reason, a.note, a.tier_based) = (v, reason.into(), note.into(), true);
}

/// Automatic price check on capture: CHECK and CRAFT, never uniques (poe.ninja prices them)
/// or unidentified items (the search would only know the base name).
pub fn auto_price(item: &Item, a: &Advice) -> bool {
    !item.unidentified && item.rarity != Rarity::Unique && a.verdict.auto_price()
}

/// NeverSink tier order for sorting and picking the best: t1 highest, unlisted 0.
pub fn tier_rank(t: Option<&str>) -> u8 {
    match t {
        Some("t1") => 6,
        Some("t2") => 5,
        Some("multispecialhigh") => 4,
        Some("multispecial") => 3,
        Some("earlyleague") => 2,
        Some("t3boss") => 1,
        _ => 0,
    }
}

fn set_unique(a: &mut Advice, v: Verdict, line: &str, median: Option<f64>) {
    a.verdict = v;
    (a.reason, a.note) = match v {
        Verdict::Sell => (
            format!("Unique worth selling: {line}. Check price gives the live price of non-corrupted listings (unique mod rolls are not filtered)."),
            format!("~{:.2} div", median.unwrap_or(0.0)),
        ),
        Verdict::Salvage => (format!("Cheap unique: vendor or disenchant ({line})."), "vendor".into()),
        _ => (format!("Unique: price check it ({line})."), "price check".into()),
    };
}

/// A live price check of a unique (non-corrupted listings; unique mod rolls are not
/// filters) overrides the poe.ninja or tier verdict. Under 3 live listings or none convertible: CHECK.
pub fn apply_live(a: &mut Advice, item: &Item, r: &crate::price::PriceResult, prices: &Prices) {
    use crate::price::SearchKind;
    if a.verdict == Verdict::Chance {
        // Only a search of white copies of the base prices the omen decision.
        if r.kind != SearchKind::Base {
            return;
        }
        let line = match crate::price::median_div(&r.listings, prices) {
            Some(x) => omen_line(&a.base, Some(x), prices),
            None => format!("Omen of Chance: no white {} listed in divine/exalted/chaos: price it by hand.", a.base),
        };
        if let Some(s) = a.steps.iter_mut().find(|s| s.title == "Omen of Chance") {
            s.detail = line;
        }
        return;
    }
    if item.rarity != Rarity::Unique || r.kind != SearchKind::Item {
        return;
    }
    // An unidentified unique was searched by base only: no listings say nothing new about its tier.
    if r.total == 0 && a.tier_based && item.unidentified {
        return;
    }
    match crate::price::median_div(&r.listings, prices) {
        Some(m) if r.total >= 3 => {
            let line = format!(
                "live price of non-corrupted listings: {} listed, median of 5 cheapest ~{m:.2} div, {}; unique mod rolls are not filtered",
                r.total,
                crate::price::age(r.checked)
            );
            set_unique(a, unique_verdict(r.total, Some(m)), &line, Some(m));
        }
        _ => {
            a.verdict = Verdict::Check;
            a.reason = if r.total < 3 {
                format!("Fewer than 3 listed ({} non-corrupted): price check it by hand.", r.total)
            } else {
                "No listing priced in divine, exalted or chaos: price check it by hand.".into()
            };
            a.note = "price check".into();
        }
    }
}

pub fn advise(e: &Engine, item: &Item) -> Advice {
    let (base, base_id) = e.data.resolve_base(item);
    let slot = e.targets.slot_for(&item.class);
    let mods = item
        .mods
        .iter()
        .map(|m| {
            let mt = e.data.match_mod(base_id.as_deref(), m);
            let def = mt.as_ref().map(|x| &e.data.mods[x.mod_idx]);
            // Essence/alloy-only mods have one fixed tier.
            let tier = m.tier.or(mt.as_ref().and_then(|x| x.rank)).or(def.filter(|d| d.k == 'e').map(|_| 1));
            let good = match (slot, def, tier) {
                (Some((_, s)), Some(d), Some(t)) => s.good_label(d, t).map(str::to_string),
                _ => None,
            };
            ModInfo { tier, level: mt.as_ref().and_then(|x| x.level), good, groups: def.map(|d| d.g.clone()).unwrap_or_default() }
        })
        .collect();
    let c = Ctx { e, item, base_id, slot, mods };
    let mut a = Advice {
        verdict: Verdict::Salvage,
        reason: String::new(),
        note: String::new(),
        base,
        mods: vec![],
        steps: vec![],
        warnings: vec![],
        tier_based: false,
    };
    decide(&c, &mut a);
    warnings(&c, &mut a);
    let n = a.steps.len();
    for (i, s) in a.steps.iter_mut().enumerate() {
        let to = if i + 1 < n { format!("Junk: go to step {}.", i + 2) } else { "Junk: stop; sell or salvage as is.".into() };
        s.detail = s.detail.replace(JUNK, &to);
    }
    a.mods = c.mods;
    a
}

fn decide(c: &Ctx, a: &mut Advice) {
    let item = c.item;
    let k = c.good_count();
    let (op, os) = (item.open_prefixes(), item.open_suffixes());
    match item.rarity {
        Rarity::Other => {
            a.verdict = Verdict::Check;
            a.reason = "Not gear: nothing to craft here.".into();
            a.note = "not gear".into();
            return;
        }
        Rarity::Unique => {
            // poe.ninja decides; a unique it does not list falls back to NeverSink's tier.
            // An unidentified unique's name is its base type, so it never matches poe.ninja.
            let line = (!item.unidentified).then(|| c.e.ninja.find(&item.name, &item.base, item.corrupted)).flatten();
            match line {
                Some(l) => ninja_verdict(a, l, &c.e.ninja),
                None => tier_verdict(a, c.e.best_tier(item)),
            }
            return;
        }
        _ => {}
    }
    // Orb of Chance works on Normal items only, and not on corrupted or fractured ones (currencies.md).
    if item.rarity == Rarity::Normal && !item.corrupted && !item.any_fractured() && plan_chance(c, a) {
        return;
    }
    if item.unidentified {
        a.verdict = Verdict::Check;
        a.reason = "Unidentified: identify it, then press F6 again.".into();
        a.note = "unidentified".into();
        return;
    }
    if !item.advanced && item.rarity != Rarity::Normal {
        a.verdict = Verdict::Check;
        a.reason = "Tiers unknown: copy with the app's F6 (Ctrl+Alt+C), not plain Ctrl+C.".into();
        a.note = "tiers unknown".into();
        return;
    }
    if c.slot.is_none() {
        a.verdict = Verdict::Check;
        a.reason = format!("No crafting targets for {} yet (edit data/targets.json).", item.class);
        a.note = "no targets".into();
        return;
    }
    if item.corrupted {
        if k >= 3 {
            a.verdict = Verdict::Check;
            a.reason = format!("Corrupted with {k} good mods: price check it; it cannot be crafted.");
            a.note = "price check".into();
        } else {
            a.verdict = Verdict::Salvage;
            a.reason = format!("Corrupted: cannot be crafted, and only {k} good mod(s).");
            a.note = "corrupted".into();
        }
        return;
    }
    match item.rarity {
        Rarity::Normal => plan_normal(c, a),
        Rarity::Magic => plan_magic(c, a, k),
        _ => plan_rare(c, a, k, op, os),
    }
}

/// CHANCE when the base is in data/chance_bases.json (with a target this item level can
/// become); false otherwise. The omen line waits for a base price from Check price.
fn plan_chance(c: &Ctx, a: &mut Advice) -> bool {
    let Some(cb) = c.e.chance.bases.get(&a.base) else { return false };
    let targets: Vec<String> = cb
        .targets
        .iter()
        .filter(|t| t.max_ilvl.is_none_or(|m| c.item.item_level <= m))
        .map(|t| format!("{} ({})", t.unique, c.e.unique_value(&t.unique, &a.base, &t.note)))
        .collect();
    if targets.is_empty() {
        return false;
    }
    a.verdict = Verdict::Chance;
    a.reason = format!("Orb of Chance: {} can become {}.", a.base, targets.join(", "));
    if let Some(n) = &cb.note {
        a.reason.push_str(&format!(" {n}"));
    }
    a.note = "orb of chance".into();
    a.steps.push(c.info(
        "Orb of Chance",
        "Upgrades the Normal item to a random unique of this base, or destroys it. Odds are not published; community estimates for jackpot uniques are around 1 in 1,000 to 2,000 orbs or worse. Most results are destroyed or a low unique.",
        "odds not published",
        &["Orb of Chance"],
    ));
    a.steps.push(c.info("Omen of Chance", omen_line(&a.base, None, &c.e.prices), "", &["Omen of Chance"]));
    a.steps.push(c.info("Then press F6", "Hit: press F6 to price it. Miss: the item is gone or worth nothing.", "", &[]));
    true
}

/// Omen of Chance only saves the white base on a failed roll (it does not change the odds)
/// and is used up every attempt: worth it only when it costs less than another white base.
/// Both prices are live: the omen from the exchange, the base from Check price.
pub fn omen_line(base: &str, base_div: Option<f64>, prices: &Prices) -> String {
    let omen = prices.live.get("Omen of Chance").map(|l| l.div);
    let y = omen.map_or("price unknown; press Refresh prices".into(), |d| format!("~{d:.2} div"));
    match (base_div, omen) {
        (Some(x), Some(o)) if x > o => format!("Omen of Chance: YES, a replacement {base} costs ~{x:.2} div, more than the omen ({y})."),
        (Some(x), Some(_)) => format!("Omen of Chance: NO, a replacement {base} costs ~{x:.2} div, less than the omen ({y})."),
        (Some(x), None) => format!("Omen of Chance: only if it costs less than a replacement {base} (~{x:.2} div); omen {y}."),
        (None, _) => format!("Omen of Chance: only if a replacement white {base} costs more than the omen ({y}). Press Check price to see the base price."),
    }
}

fn plan_normal(c: &Ctx, a: &mut Advice) {
    let item = c.item;
    let gate = c.slot.and_then(|s| s.1.base_gate.as_ref());
    match gate {
        Some(g) if item.item_level >= g.ilvl => {
            a.verdict = Verdict::Base;
            a.reason = format!("Item level {} allows {}.", item.item_level, g.why);
            a.note = format!("ilvl {}", item.item_level);
        }
        Some(g) => {
            a.verdict = Verdict::Salvage;
            a.reason = format!("Item level {} is below {} needed for {}.", item.item_level, g.ilvl, g.why);
            a.note = format!("ilvl {}", item.item_level);
            a.steps.push(c.info("Salvage or vendor", "Vendor for gold, or salvage if it has quality or sockets.", "", &[]));
            return;
        }
        None => return,
    }
    let (t, floor) = c.trans_tier();
    let o = c.odds(true, true, floor, None);
    a.steps.push(c.step(
        format!("{t}Orb of Transmutation"),
        format!(
            "Normal to Magic with one random mod{}. Good mod: go to step 2. Junk: vendor it (Transmute shards) and use another base.",
            if floor > 0 { format!(" of level {floor}+") } else { String::new() }
        ),
        o.as_ref(),
        &[&format!("{t}Orb of Transmutation")],
    ));
    magic_finish(c, a, 2, true);
    a.steps.push(c.info("Or sell the white base", "Check Trade first: good high-level bases sell as they are.", "", &[]));
}

fn plan_magic(c: &Ctx, a: &mut Advice, k: usize) {
    let item = c.item;
    // BASE when the base passes the item-level gate or it already has a keeper.
    let gate = c.slot.and_then(|s| s.1.base_gate.as_ref());
    let gate_ok = gate.is_some_and(|g| item.item_level >= g.ilvl);
    if !gate_ok && k == 0 {
        a.verdict = Verdict::Salvage;
        a.reason = match gate {
            Some(g) => format!("No good mod, and item level {} is below {} needed for {}.", item.item_level, g.ilvl, g.why),
            None => "Magic with no good mod.".into(),
        };
        a.note = "no good mods".into();
        a.steps.push(c.info("Vendor", "Magic items give Transmute shards (there is no scouring in PoE2). Keep 3 of the same base for the Forgemaster's Bench if the base is good.", "", &[]));
        return;
    }
    a.verdict = Verdict::Base;
    a.reason = match (k, gate) {
        (0, Some(g)) => format!("Item level {} allows {}: finish it to Rare.", item.item_level, g.why),
        _ => format!("Magic base with {k} good mod(s): finish it to Rare, ideally with a guaranteed essence mod."),
    };
    a.note = "make rare".into();
    magic_finish(c, a, 1, item.mods.len() < 2);
}

/// Augment (if a slot is open) then Greater Essence or Regal.
fn magic_finish(c: &Ctx, a: &mut Advice, first: usize, augment: bool) {
    let item = c.item;
    let mut n = first;
    if augment {
        let (t, floor) = c.trans_tier();
        let (p, s) = if item.rarity == Rarity::Normal { (true, true) } else { (item.open_prefixes() > 0, item.open_suffixes() > 0) };
        let o = c.odds(p, s, floor, None);
        a.steps.push(c.step(
            format!("{t}Orb of Augmentation"),
            format!("Adds the second mod. Good: go to step {}. Junk: stop unless the first mod is rare and valuable.", n + 1),
            o.as_ref(),
            &[&format!("{t}Orb of Augmentation")],
        ));
        n += 1;
    }
    match c.greater_essence() {
        Some((ess, text, rank)) => a.steps.push(c.info(
            ess.clone(),
            format!("Magic to Rare with \"{text}\" (T{rank}) guaranteed. Beats a random Regal when that mod is wanted."),
            "guaranteed",
            &[&ess],
        )),
        None => {
            // Plain Regal by default; Greater/Perfect only as an option (no tier rule in strategy.md).
            let o = c.odds(true, true, 0, None);
            let mut d = String::from("Magic to Rare with one random mod (no Greater Essence gives a good mod on this base).");
            for (orb, floor) in [("Greater Regal Orb", 35), ("Perfect Regal Orb", 50)] {
                if item.item_level >= floor {
                    if let Some(o) = c.odds(true, true, floor, None) {
                        if let Some(p) = o.p() {
                            d.push_str(&format!(" Option: {orb} (mods level {floor}+) {:.1}% good{}, {}.", p * 100.0, o.caveat(), c.cost(&[orb])));
                        }
                    }
                }
            }
            a.steps.push(c.step("Regal Orb", d, o.as_ref(), &["Regal Orb"]));
        }
    }
    a.steps.push(c.info("Then press F6 again", format!("Step {} onwards: the plan updates from the new rare.", n + 1), "", &[]));
}

fn plan_rare(c: &Ctx, a: &mut Advice, k: usize, op: usize, os: usize) {
    let item = c.item;
    let open = op + os;
    let side_txt = match (op > 0, os > 0) {
        (true, true) => format!("{} and {}", plural(op, "open prefix"), plural(os, "open suffix")),
        (true, false) => plural(op, "open prefix"),
        (false, true) => plural(os, "open suffix"),
        _ => "no open slot".into(),
    };
    if k >= 3 {
        a.verdict = Verdict::Check;
        a.reason = format!("{k} good mods: price check it before spending more ({side_txt}).");
        a.note = "price check".into();
    } else if k == 2 && open > 0 && c.odds(op > 0, os > 0, 0, None).and_then(|o| o.p()) != Some(0.0) {
        a.verdict = Verdict::Craft;
        a.reason = format!("2 good mods and {side_txt}: one more good mod makes it sellable.");
        a.note = side_txt.clone();
    } else {
        a.verdict = Verdict::Salvage;
        a.reason = format!("Only {k} good mod(s) ({side_txt}): not worth more currency.");
        a.note = format!("{k} good");
        a.steps.push(c.info(
            "Salvage or vendor",
            "Vendor for Regal shards (salvage if it has quality or sockets). Three failed rares of one base can go to the Forgemaster's Bench.",
            "",
            &[],
        ));
    }

    // Fracture first (before exalting or desecrating).
    let fracturable: Vec<usize> = (0..item.mods.len())
        .filter(|&i| !matches!(item.mods[i].kind, Kind::Desecrated) && !item.mods[i].unrevealed)
        .collect();
    let good_f = fracturable.iter().filter(|&&i| c.mods[i].good.is_some()).count();
    if a.verdict != Verdict::Salvage && !item.any_fractured() && fracturable.len() >= 4 && good_f >= 3 {
        let p = good_f as f64 / fracturable.len() as f64;
        a.steps.push(Step {
            title: "Fracturing Orb".into(),
            detail: format!(
                "Locks one random mod for good: {good_f} of {} fracturable mods are keepers (desecrated mods do not count). Only if the finished item is worth about 4 div or more. Fracture before desecrating, and never after a Forgemark or Bloodmark (the orb fractures the mark).",
                fracturable.len()
            ),
            odds: format!("{:.0}% keeper", p * 100.0),
            p: Some(p),
            cost: c.cost(&["Fracturing Orb"]),
            items: names(&["Fracturing Orb"]),
        });
    }

    if open > 0 {
        exalt_step(c, a, op, os);
    }

    // Junk removal options.
    let junk_any = c.mods.iter().zip(&item.mods).any(|(m, im)| m.good.is_none() && !im.fractured);
    if a.verdict != Verdict::Salvage && (junk_any || open > 0) {
        let lead = if junk_any { "Junk mod on the item" } else { "If a step adds junk" };
        match c.lowest_level_mods() {
            None if junk_any => a.steps.push(c.info(
                "Omen of Whittling + Chaos Orb",
                format!("{lead}: Whittling makes the Chaos Orb remove the lowest-level mod, but some mod levels are unknown, so the app can't tell which mod that is. Check the levels in game before using it."),
                "odds unknown",
                &["Omen of Whittling", "Chaos Orb"],
            )),
            Some(low) => {
                let keepers: Vec<String> =
                    low.iter().filter(|&&i| c.mods[i].good.is_some()).map(|&i| format!("\"{}\"", item.mods[i].lines.join(" / "))).collect();
                if let Some(&i) = low.iter().find(|&&i| c.mods[i].good.is_none()) {
                    let m = &item.mods[i];
                    let lvl = c.mods[i].level.unwrap_or(0);
                    let side = m.side;
                    let o = c.odds(side == Side::Prefix || op > 0, side == Side::Suffix || os > 0, 0, Some(i));
                    let target = if low.len() == 1 {
                        format!("now \"{}\" (level {lvl}, junk)", m.lines.join(" / "))
                    } else {
                        format!("now one of {} tied mods at level {lvl}", low.len())
                    };
                    let mut d = format!("{lead}: Whittling makes the Chaos Orb remove the lowest-level mod, {target}, and add a random one.");
                    if !keepers.is_empty() {
                        d.push_str(&format!(" Careful: it may remove the tied keeper(s) {} instead.", keepers.join(", ")));
                    }
                    let mut s = c.step("Omen of Whittling + Chaos Orb", d, o.as_ref(), &["Omen of Whittling", "Chaos Orb"]);
                    if !keepers.is_empty() {
                        s.odds.push_str(" (approximate)");
                    }
                    a.steps.push(s);
                }
            }
            None => {}
        }
        if let Some((ess, text, side, junk, n)) = c.perfect_swap() {
            let omen = if side == Side::Prefix { "Omen of Sinistral Crystallisation" } else { "Omen of Dextral Crystallisation" };
            let p = junk as f64 / n as f64;
            a.steps.push(Step {
                title: format!("{ess} + {omen}"),
                detail: format!(
                    "Removes a random {} ({junk} of {n} are junk), then adds \"{text}\" for sure. Uses the item's one crafted-mod slot, and crafted mods cannot be removed later, so do this last.",
                    side_name(side)
                ),
                odds: format!("{:.0}% hits junk", p * 100.0),
                p: Some(p),
                cost: c.cost(&[&ess, omen]),
                items: names(&[&ess, omen]),
            });
        }
    }

    // Desecration: after fracturing; needs ilvl 65 for the exclusive mods.
    if a.verdict != Verdict::Salvage && open > 0 && item.item_level >= 65 && !item.has_kind(Kind::Desecrated) && (k >= 3 || c.is_weapon()) {
        if let Some(bone) = c.slot.and_then(|s| s.1.bone.as_deref()) {
            let (side, omen) = match (op > 0, os > 0) {
                (true, false) => ("Suffixes are full, so the bone adds a prefix.", None),
                (false, true) => ("Prefixes are full, so the bone adds a suffix.", None),
                _ => (
                    "Both sides are open: an Omen of Sinistral or Dextral Necromancy picks the side.",
                    Some(if op >= os { "Omen of Sinistral Necromancy" } else { "Omen of Dextral Necromancy" }),
                ),
            };
            let mut cost = vec![bone];
            if let Some(o) = omen {
                cost.push(o);
            }
            a.steps.push(Step {
                title: format!("{bone}{}", omen.map(|o| format!(" + {o}")).unwrap_or_default()),
                detail: format!(
                    "{side} Reveal at the Well of Souls and pick the best of three; arm Omen of Abyssal Echoes first for one reroll. If none is a keeper, stop and sell."
                ),
                odds: "odds unknown (desecrated weights unknown)".into(),
                p: None,
                cost: c.cost(&cost),
                items: names(&cost),
            });
        }
    }

    if a.verdict == Verdict::Check {
        let quality = matches!(c.slot.map(|s| s.0), Some("martial_weapon" | "body" | "helmet" | "gloves" | "boots" | "shield"));
        let mut d = String::from("Check price (or open the trade site): compare with listed items. ");
        if quality && item.quality < 20 {
            d.push_str("Raise quality to 20% first (Whetstone/Armourer's Scrap). ");
        }
        d.push_str("Divine Orb only last, and only if values are low and it costs under a quarter of the price.");
        a.steps.push(c.info("Price check, then sell or keep", d, "", &[]));
    }
}

fn exalt_step(c: &Ctx, a: &mut Advice, op: usize, os: usize) {
    let item = c.item;
    let floors: Vec<(&str, u32)> = [("", 0), ("Greater ", 35), ("Perfect ", 50)]
        .into_iter()
        .filter(|(_, f)| item.item_level >= *f)
        .collect();
    let p_of = |pre: bool, suf: bool, f: u32| c.odds(pre, suf, f, None);
    // Plain vs Greater: the lower expected cost per good hit (price / P(good)); Perfect is only mentioned.
    let plain = p_of(op > 0, os > 0, 0);
    let greater = floors.iter().find(|f| f.1 == 35).and_then(|_| p_of(op > 0, os > 0, 35));
    let per_hit = |o: &Option<Odds>, name: &str| -> Option<f64> {
        let p = o.as_ref()?.p().filter(|&p| p > 0.0)?;
        Some(c.e.prices.price(name)? / p)
    };
    let (cp, cg) = (per_hit(&plain, "Exalted Orb"), per_hit(&greater, "Greater Exalted Orb"));
    let (tier, floor) = match (cp, cg) {
        (Some(x), Some(y)) if y < x => ("Greater ", 35),
        _ => ("", 0),
    };
    let option = |name: &str, o: &Option<Odds>, cost: Option<f64>| {
        o.as_ref().and_then(|o| Some((o.p()?, o.caveat()))).map(|(p, caveat)| {
            let per = cost.map(|v| format!(", ~{v:.3} {} per good hit", c.e.prices.unit)).unwrap_or_default();
            format!("{name} {:.1}% good{caveat}{per}", p * 100.0)
        })
    };
    let orb = format!("{tier}Exalted Orb");
    let both = p_of(op > 0, os > 0, floor);
    let mut detail = String::new();
    let mut omen: Option<&str> = None;
    let mut used = both.clone();
    if op > 0 && os == 0 {
        detail.push_str(&format!(
            "Suffixes are full, so a plain {orb} can only add a prefix. Omen of Sinistral Exaltation is the prefix-forcing option; not needed here."
        ));
    } else if os > 0 && op == 0 {
        detail.push_str(&format!(
            "Prefixes are full, so a plain {orb} can only add a suffix. Omen of Dextral Exaltation is the suffix-forcing option; not needed here."
        ));
    } else {
        let pp = p_of(true, false, floor);
        let ps = p_of(false, true, floor);
        let (bp, bs, bb) = (pp.as_ref().and_then(Odds::p), ps.as_ref().and_then(Odds::p), both.as_ref().and_then(Odds::p));
        let best_single = match (bp, bs) {
            (Some(x), Some(y)) if x >= y => Some((x, "Omen of Sinistral Exaltation", "prefix", pp.clone())),
            (_, Some(y)) => Some((y, "Omen of Dextral Exaltation", "suffix", ps.clone())),
            (Some(x), None) => Some((x, "Omen of Sinistral Exaltation", "prefix", pp.clone())),
            _ => None,
        };
        match (best_single, bb) {
            (Some((p, o, s, odds)), Some(b)) if p > b + 0.02 => {
                let caveat = |x: &Option<Odds>| x.as_ref().map(Odds::caveat).unwrap_or_default();
                detail.push_str(&format!(
                    "Both sides are open. Arm {o} to force a {s}: {:.1}% good{} instead of {:.1}% unforced{}.",
                    p * 100.0,
                    caveat(&odds),
                    b * 100.0,
                    caveat(&both)
                ));
                omen = Some(o);
                used = odds;
            }
            _ => detail.push_str(
                "Both sides are open; forcing a side with Omen of Sinistral (prefix) or Dextral (suffix) Exaltation does not improve the odds here.",
            ),
        }
        detail.push_str(" With two open slots, Omen of Greater Exaltation adds two mods at once.");
    }
    let both_opts: Vec<String> =
        [option("Exalted Orb", &plain, cp), option("Greater Exalted Orb", &greater, cg)].into_iter().flatten().collect();
    if both_opts.len() == 2 && cp.is_some() && cg.is_some() {
        detail.push_str(&format!(" Compared: {}; the cheaper per good hit is used.", both_opts.join("; ")));
    }
    if let Some(of) = floors.iter().find(|f| f.1 == 50).and_then(|_| p_of(op > 0, os > 0, 50)) {
        if let Some(pf) = of.p() {
            detail.push_str(&format!(" Perfect Exalted Orb (level 50+ mods): {:.1}%{}.", pf * 100.0, of.caveat()));
        }
    }
    let p = used.as_ref().and_then(Odds::p);
    let caveat = used.as_ref().map(Odds::caveat).unwrap_or_default();
    if p == Some(0.0) {
        a.steps.push(c.info(
            format!("Skip the {orb}"),
            "No good mod can roll on the open side at this item level (the wanted families are already on the item or gated by level). Use the desecration or essence options instead.",
            &format!("0% good{caveat}"),
            &[],
        ));
        return;
    }
    if c.is_weapon() {
        detail.push_str(
            " On weapons the usual routes are Chaos/Whittling spam or a Preserved Jawbone with a Necromancy omen, not raw slams (an exalt for T1 attack speed is about 1 in 180).",
        );
    } else if p.is_some_and(|p| p < 0.02) {
        detail.push_str(&format!(" Under 2%{caveat}: do not slam; buy an item that already has the mod or use a guaranteed route."));
    }
    if a.verdict == Verdict::Salvage {
        detail.push_str(" Only worth it as a cheap gamble: hit a good mod and price check; junk and it goes to the vendor.");
    } else {
        detail.push_str(&format!(" Hit a good mod: stop and price check. {JUNK}"));
    }
    let title = match (a.verdict, omen) {
        (Verdict::Salvage, _) => format!("Optional gamble: {orb}"),
        (_, Some(o)) => format!("{o} + {orb}"),
        _ => orb.clone(),
    };
    let mut cost = vec![orb.as_str()];
    if let Some(o) = omen {
        cost.push(o);
    }
    a.steps.push(c.step(title, detail, used.as_ref(), &cost));
}

fn warnings(c: &Ctx, a: &mut Advice) {
    let item = c.item;
    if !matches!(item.rarity, Rarity::Magic | Rarity::Rare) || item.corrupted || item.unidentified || !item.advanced || c.slot.is_none() {
        return;
    }
    let slot = c.slot.map(|s| s.0).unwrap_or("");
    let crafting = matches!(a.verdict, Verdict::Craft | Verdict::Check | Verdict::Base);
    if !crafting || item.item_level == 0 {
        // no Sanguar advice for salvage/base items or an unknown item level
    } else if item.item_level <= 35 {
        let mark = match slot {
            "martial_weapon" | "caster_weapon" | "sceptre" | "quiver" => "Sanguar Resin",
            "ring" | "amulet" => "Sanguar Oil",
            _ => "Sanguar Thread",
        };
        if c.good_count() > 0 && !item.any_fractured() {
            let at = a.steps.iter().position(|s| s.title == "Then press F6 again").unwrap_or(a.steps.len());
            a.steps.insert(
                at,
                c.info(
                    format!("{mark} on your best mod"),
                    "Upgrading Forgemark: the Forgemaster's Bench raises the marked mod one tier. Works on items of level 35 or lower only.",
                    "+1 tier",
                    &[mark],
                ),
            );
        }
    } else {
        a.warnings.push(
            "Sanguar Resin/Thread/Oil only upgrade items of level 35 or lower. Forgemarks (any prefix or suffix) and Bloodmarks (suffix only) replace the marked mod with a random fractured one; they never upgrade it.".into(),
        );
    }
    if slot == "sceptre" {
        a.warnings.push("Never Bloodmark a sceptre: no Bloodforged sceptre mods exist, so it soft-locks the item.".into());
    }
    if matches!(slot, "amulet" | "gloves") && item.rarity == Rarity::Magic {
        a.warnings.push("+skill levels on amulets and gloves are about 1% per roll: buy a magic item that already has them, do not slam.".into());
    }
    if item.any_fractured() {
        a.warnings.push("Already fractured: no Fracturing Orb or Forgemark on this item.".into());
    }
    if let Some(id) = &c.base_id {
        if let Some(b) = c.e.data.bases.get(id).filter(|b| b.borrowed) {
            a.warnings.push(format!("Odds for this class are estimated: its weights are copied from {}.", b.borrowed_from));
        }
    }
}
