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

/// One plan step, drawn as short separate lines.
#[derive(Clone, Debug, Default)]
pub struct Step {
    /// The currency or currencies to use.
    pub title: String,
    /// One sentence: what this step does to the item.
    pub effect: String,
    /// What to do after a good or a bad result; empty when it does not apply.
    pub hit: String,
    pub miss: String,
    /// Wanted mod families this step can roll, each with its chance, most likely first.
    pub wanted: Vec<(String, f64)>,
    /// The alternatives compared for this step; one is picked.
    pub options: Vec<Opt>,
    /// Heading of the options' last column ("per good mod").
    pub per: String,
    /// Up to 3 short facts that change what the player does.
    pub notes: Vec<String>,
    /// How far to trust the odds ("Odds are estimates: ..."), once per step.
    pub caveat: String,
    pub odds: String,
    pub p: Option<f64>,
    /// "~23 ex", and where that price comes from ("live, 3m ago"; may be empty).
    pub cost: String,
    pub source: String,
    /// Currency, omen, essence or bone names of this step and its options (for live prices).
    pub items: Vec<String>,
}

/// One row of a step's comparison table.
#[derive(Clone, Debug)]
pub struct Opt {
    pub name: String,
    /// Chance of the result the step is after (a good mod, or hitting junk).
    pub chance: Option<f64>,
    /// Price of one try, and the expected price per success ("-" when unknown).
    pub each: String,
    pub per: String,
    pub picked: bool,
}

impl Step {
    fn hit(mut self, s: &str) -> Step {
        self.hit = s.into();
        self
    }
    fn miss(mut self, s: &str) -> Step {
        self.miss = s.into();
        self
    }
    fn note(mut self, s: impl Into<String>) -> Step {
        self.notes.push(s.into());
        self
    }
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

/// Marker in a step's `miss`, replaced once all steps are known.
const JUNK: &str = "{junk}";

/// Essences that work on Rares like Perfect Essences (strategy.md 2.2), not on Magic items.
const RARE_ESSENCES: [&str; 6] =
    ["Essence of Hysteria", "Essence of Delirium", "Essence of Horror", "Essence of Insanity", "Essence of the Abyss", "Essence of the Breach"];

/// One alternative to compare: table name, currencies used, chance of success.
struct Cand {
    name: String,
    items: Vec<String>,
    chance: Option<f64>,
}

impl Cand {
    fn new(name: impl Into<String>, items: &[&str], chance: Option<f64>) -> Cand {
        Cand { name: name.into(), items: names(items), chance }
    }
}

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
        Some(data.add_mod_odds(&q, &|mi, rank| slot.good_label(&data.mods[mi], rank).map(str::to_string)))
    }
    fn step(&self, title: impl Into<String>, effect: impl Into<String>, odds: Option<&Odds>, cost: &[&str]) -> Step {
        let (cost_s, source) = self.e.prices.cost(cost);
        Step {
            title: title.into(),
            effect: effect.into(),
            wanted: odds.map(Odds::wanted).unwrap_or_default(),
            caveat: odds.map(Odds::caveat).unwrap_or_default(),
            odds: odds.map(|o| o.label()).unwrap_or_else(|| "odds unknown".into()),
            p: odds.and_then(|o| o.p()),
            cost: cost_s,
            source,
            items: names(cost),
            ..Default::default()
        }
    }
    /// Step without computed odds.
    fn info(&self, title: impl Into<String>, effect: impl Into<String>, odds: &str, cost: &[&str]) -> Step {
        let (cost_s, source) = if cost.is_empty() { Default::default() } else { self.e.prices.cost(cost) };
        Step { title: title.into(), effect: effect.into(), odds: odds.into(), cost: cost_s, source, items: names(cost), ..Default::default() }
    }
    /// Table rows for the alternatives and the index of the one to use: the lowest
    /// price per success, else (prices or chances unknown) the first.
    fn compare(&self, cands: &[Cand]) -> (Vec<Opt>, usize) {
        let prices = &self.e.prices;
        let each: Vec<Option<f64>> = cands.iter().map(|c| prices.sum(&c.items.iter().map(String::as_str).collect::<Vec<_>>())).collect();
        let per: Vec<Option<f64>> = cands.iter().zip(&each).map(|(c, e)| Some(e.as_ref()? / c.chance.filter(|&p| p > 0.0)?)).collect();
        let pick = per.iter().enumerate().filter_map(|(i, p)| Some((i, (*p)?))).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |x| x.0);
        let rows = cands
            .iter()
            .enumerate()
            .map(|(i, c)| Opt {
                name: c.name.clone(),
                chance: c.chance,
                each: each[i].map_or("?".into(), |v| prices.fmt(v)),
                per: per[i].map_or("-".into(), |v| prices.fmt(v)),
                picked: i == pick,
            })
            .collect();
        (rows, pick)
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

    /// Lesser, plain or Greater Essence giving the best tier of a good mod this item does
    /// not have yet (the cheaper on a tie): (essence, mod text, tier, target label).
    fn magic_essence(&self) -> Option<(String, String, u32, String)> {
        let base = self.base_id.as_deref()?;
        let (_, slot) = self.slot?;
        let have = self.groups(None);
        let data = &self.e.data;
        let prices = &self.e.prices;
        data.essences
            .iter()
            .filter(|es| {
                let n = es.name.as_str();
                (n.starts_with("Lesser Essence of") || n.starts_with("Essence of") || n.starts_with("Greater Essence of")) && !RARE_ESSENCES.contains(&n)
            })
            .filter_map(|es| {
                let &(mi, lvl) = es.bases.get(base)?;
                let d = &data.mods[mi];
                let rank = rank_of(data, mi, base, lvl)?;
                if d.g.iter().any(|g| have.contains(g)) || self.item.item_level < lvl {
                    return None;
                }
                let label = slot.good_label(d, rank)?;
                Some((es.name.clone(), mod_text(data, mi, base, lvl), rank, label.to_string()))
            })
            .min_by(|a, b| a.2.cmp(&b.2).then_with(|| prices.price(&a.0).unwrap_or(f64::MAX).total_cmp(&prices.price(&b.0).unwrap_or(f64::MAX))))
    }

    /// Perfect, Corrupted or special Essence, or Alloy, that adds a good mod, with the
    /// Crystallisation side that removes junk: (essence, mod text, target label, removed
    /// side, junk on side, removable on side).
    fn perfect_swap(&self) -> Option<(String, String, String, Side, usize, usize)> {
        if self.item.has_kind(Kind::Crafted) || self.item.mods.iter().any(|m| m.name.as_deref() == Some("of the Essence")) {
            return None;
        }
        let base = self.base_id.as_deref()?;
        let (_, slot) = self.slot?;
        let have = self.groups(None);
        let data = &self.e.data;
        let mut best: Option<(String, String, String, Side, usize, usize)> = None;
        for es in &data.essences {
            if !(es.name.starts_with("Perfect Essence of") || es.name.ends_with("Alloy") || RARE_ESSENCES.contains(&es.name.as_str())) {
                continue;
            }
            let Some(&(mi, lvl)) = es.bases.get(base) else { continue };
            let d = &data.mods[mi];
            let Some(rank) = rank_of(data, mi, base, lvl) else { continue };
            if d.g.iter().any(|g| have.contains(g)) {
                continue;
            }
            let Some(label) = slot.good_label(d, rank) else { continue };
            let add_side = if d.a == 'p' { Side::Prefix } else { Side::Suffix };
            for rm in [Side::Prefix, Side::Suffix] {
                let (junk, removable) = self.junk_on(Some(rm));
                let room = rm == add_side
                    || (if add_side == Side::Prefix { self.item.open_prefixes() } else { self.item.open_suffixes() }) > 0;
                if junk.is_empty() || !room {
                    continue;
                }
                let better = best.as_ref().is_none_or(|b| junk.len() * b.5 > b.4 * removable);
                if better {
                    best = Some((es.name.clone(), mod_text(data, mi, base, lvl), label.to_string(), rm, junk.len(), removable));
                }
            }
        }
        best
    }

    /// Junk mods (removable and not wanted) on one side or on the whole item, and how
    /// many removable (not fractured) mods are there.
    fn junk_on(&self, side: Option<Side>) -> (Vec<usize>, usize) {
        let removable: Vec<usize> = (0..self.item.mods.len())
            .filter(|&i| !self.item.mods[i].fractured && side.is_none_or(|s| self.item.mods[i].side == s))
            .collect();
        let junk = removable.iter().copied().filter(|&i| self.mods[i].good.is_none()).collect();
        (junk, removable.len())
    }

    /// The side whose removable mods are most often junk (prefix on a tie), if it has junk:
    /// (side, its junk mods, its removable count).
    fn junk_side(&self) -> Option<(Side, Vec<usize>, usize)> {
        let (pj, pn) = self.junk_on(Some(Side::Prefix));
        let (sj, sn) = self.junk_on(Some(Side::Suffix));
        let pick_suffix = !sj.is_empty() && (pj.is_empty() || sj.len() * pn > pj.len() * sn);
        match pick_suffix {
            true => Some((Side::Suffix, sj, sn)),
            false if !pj.is_empty() => Some((Side::Prefix, pj, pn)),
            false => None,
        }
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

/// A mod's text with its value ranges at this level filled in: "7-9% increased Attack Speed".
fn mod_text(data: &Data, mi: usize, base: &str, lvl: u32) -> String {
    let t = &data.mods[mi].t;
    let Some(row) = data.ladder(mi, base).and_then(|l| l.iter().find(|r| r.0 == lvl)) else { return t.clone() };
    let num = |x: f64| if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x}") };
    let mut ranges = row.2.iter();
    t.split('#').enumerate().fold(String::new(), |mut out, (i, part)| {
        if i > 0 {
            out.push_str(&ranges.next().map_or("#".into(), |r| if r[0] == r[1] { num(r[0]) } else { format!("{}-{}", num(r[0]), num(r[1])) }));
        }
        out.push_str(part);
        out
    })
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
            None => format!("No white {} listed in divine/exalted/chaos: price it by hand.", a.base),
        };
        if let Some(s) = a.steps.iter_mut().find(|s| s.title == "Omen of Chance") {
            s.notes = vec![line];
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
        if s.miss == JUNK {
            s.miss = if i + 1 < n { format!("go to step {}", i + 2) } else { "stop; sell or salvage it as is".into() };
        }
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
    a.steps.push(
        c.info("Orb of Chance", "Turns this Normal item into a random unique of its base, or destroys it.", "odds not published", &["Orb of Chance"])
            .hit("press F6 to price the unique")
            .miss("the item is gone or worth nothing")
            .note("Jackpot uniques take about 1,000 to 2,000 orbs or more (community estimate); most results are junk."),
    );
    a.steps.push(
        c.info("Omen of Chance", "Keeps the base when the Orb of Chance fails; it is used up on every attempt.", "", &["Omen of Chance"])
            .note(omen_line(&a.base, None, &c.e.prices)),
    );
    true
}

/// Omen of Chance only saves the white base on a failed roll (it does not change the odds)
/// and is used up every attempt: worth it only when it costs less than another white base.
/// Both prices are live: the omen from the exchange, the base from Check price.
pub fn omen_line(base: &str, base_div: Option<f64>, prices: &Prices) -> String {
    let omen = prices.live.get("Omen of Chance").map(|l| l.div);
    match (base_div, omen) {
        (Some(x), Some(o)) if x > o => format!("Use it: a new {base} costs ~{}, more than the omen.", prices.fmt(x)),
        (Some(x), Some(_)) => format!("Skip it: a new {base} costs ~{}, less than the omen.", prices.fmt(x)),
        (Some(x), None) => format!("Use it only if it costs less than a new {base} (~{}); press Refresh prices.", prices.fmt(x)),
        (None, _) => format!("Use it only if a new white {base} costs more; press Check price to see."),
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
            a.steps.push(c.info("Salvage or vendor", "Vendor it for gold, or salvage it if it has quality or sockets.", "", &[]));
            return;
        }
        None => return,
    }
    let (t, floor) = c.trans_tier();
    let o = c.odds(true, true, floor, None);
    let level = if floor > 0 { format!(" of level {floor}+") } else { String::new() };
    a.steps.push(
        c.step(format!("{t}Orb of Transmutation"), format!("Makes it Magic with one random mod{level}."), o.as_ref(), &[&format!("{t}Orb of Transmutation")])
            .hit("go to step 2")
            .miss("vendor it for Transmute shards; use another base"),
    );
    magic_finish(c, a, 2, true);
    // The cheap volume gamble that skips the Magic stage (strategy.md 2.1).
    let o = c.odds(true, true, 0, None);
    let mut s = c.step("Orb of Alchemy", "Makes it Rare with 4 random mods: a cheap gamble that skips the Magic stage.", o.as_ref(), &["Orb of Alchemy"]);
    if let Some(p) = s.p.take() {
        s.odds = format!("{:.1}% good per mod", p * 100.0);
    }
    a.steps.push(s.hit("press F6 and follow the new plan").miss("vendor it for Regal shards"));
    a.steps.push(c.info("Or sell the white base", "Good high-level bases sell as they are: check Trade first.", "", &[]));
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
        a.steps.push(
            c.info("Vendor", "Vendor it for Transmute shards (there is no scouring in PoE2).", "", &[])
                .note("Keep 3 of the same base for the Forgemaster's Bench if the base is good."),
        );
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

/// Augment (if a slot is open) then an essence or a Regal.
fn magic_finish(c: &Ctx, a: &mut Advice, first: usize, augment: bool) {
    let item = c.item;
    if augment {
        let (t, floor) = c.trans_tier();
        let (p, s) = if item.rarity == Rarity::Normal { (true, true) } else { (item.open_prefixes() > 0, item.open_suffixes() > 0) };
        let o = c.odds(p, s, floor, None);
        let level = if floor > 0 { format!(" of level {floor}+") } else { String::new() };
        a.steps.push(
            c.step(format!("{t}Orb of Augmentation"), format!("Adds a second random mod{level}."), o.as_ref(), &[&format!("{t}Orb of Augmentation")])
                .hit(&format!("go to step {}", first + 1))
                .miss("stop, unless the first mod is rare and valuable"),
        );
    }
    match c.magic_essence() {
        Some((ess, text, rank, label)) => {
            let mut effect = format!("Makes it Rare and adds \"{text}\" (T{rank}) for sure.");
            if effect.len() > 100 {
                effect = format!("Makes it Rare and adds a T{rank} {label} mod for sure.");
            }
            a.steps.push(c.info(ess.clone(), effect, "guaranteed", &[&ess]));
        }
        None => {
            // Plain Regal by default; Greater/Perfect only as options (no tier rule in strategy.md).
            let o = c.odds(true, true, 0, None);
            let mut cands = vec![Cand::new("Regal Orb", &["Regal Orb"], o.as_ref().and_then(Odds::p))];
            let mut all = vec![o.clone()];
            for (orb, floor) in [("Greater Regal Orb", 35), ("Perfect Regal Orb", 50)] {
                if item.item_level >= floor {
                    let of = c.odds(true, true, floor, None);
                    cands.push(Cand::new(orb, &[orb], of.as_ref().and_then(Odds::p)));
                    all.push(of);
                }
            }
            let (mut rows, _) = c.compare(&cands);
            rows.iter_mut().enumerate().for_each(|(i, r)| r.picked = i == 0);
            let mut s = c.step("Regal Orb", "Makes it Rare and adds one random mod.", o.as_ref(), &["Regal Orb"])
                .note("No essence adds a wanted mod on this base.");
            if rows.len() > 1 {
                s.items = cands.iter().flat_map(|c| c.items.clone()).collect();
                s.caveat = Odds::caveat_of(all.iter().flatten());
                s.options = rows;
                s.per = "per good mod".into();
            }
            a.steps.push(s);
        }
    }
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
        a.steps.push(
            c.info("Salvage or vendor", "Vendor it for Regal shards, or salvage it if it has quality or sockets.", "", &[])
                .note("Three failed rares of one base can go to the Forgemaster's Bench."),
        );
    }

    // Fracture first (before exalting or desecrating).
    let fracturable: Vec<usize> = (0..item.mods.len())
        .filter(|&i| !matches!(item.mods[i].kind, Kind::Desecrated) && !item.mods[i].unrevealed)
        .collect();
    let good_f = fracturable.iter().filter(|&&i| c.mods[i].good.is_some()).count();
    if a.verdict != Verdict::Salvage && !item.any_fractured() && fracturable.len() >= 4 && good_f >= 3 {
        let p = good_f as f64 / fracturable.len() as f64;
        let mut s = c
            .info(
                "Fracturing Orb",
                format!("Locks one random mod for good: {good_f} of {} fracturable mods are keepers.", fracturable.len()),
                &format!("{:.0}% keeper", p * 100.0),
                &["Fracturing Orb"],
            )
            .note("Only worth it if the finished item sells for about 4 div or more.")
            .note("Fracture before desecrating, and never after a Forgemark or Bloodmark (it fractures the mark).");
        s.p = Some(p);
        a.steps.push(s);
    }

    if open > 0 {
        exalt_step(c, a, op, os);
    }

    // Junk removal: essence or alloy swap, Chaos, Annulment.
    let junk_any = !c.junk_on(None).0.is_empty();
    if matches!(a.verdict, Verdict::Craft | Verdict::Check) && junk_any {
        if let Some((ess, text, label, side, junk, n)) = c.perfect_swap() {
            let omen = if side == Side::Prefix { "Omen of Sinistral Crystallisation" } else { "Omen of Dextral Crystallisation" };
            let p = junk as f64 / n as f64;
            let mut effect = format!("Removes a random {}, then adds \"{text}\" for sure.", side_name(side));
            if effect.len() > 100 {
                effect = format!("Removes a random {}, then adds a {label} mod for sure.", side_name(side));
            }
            let mut s = c
                .info(format!("{ess} + {omen}"), effect, &format!("{:.0}% hits junk", p * 100.0), &[&ess, omen])
                .hit("stop and price check")
                .miss("a keeper is gone: price check what is left")
                .note("It uses the item's one crafted-mod slot and cannot be removed later: do it last.");
            s.p = Some(p);
            a.steps.push(s);
        }
        chaos_step(c, a, op, os);
        annul_step(c, a);
    }

    // Desecration: after fracturing; needs ilvl 65 for the exclusive mods.
    if a.verdict != Verdict::Salvage && open > 0 && item.item_level >= 65 && !item.has_kind(Kind::Desecrated) && (k >= 3 || c.is_weapon()) {
        if let Some(bone) = c.slot.and_then(|s| s.1.bone.as_deref()) {
            let (effect, omen) = match (op > 0, os > 0) {
                (true, false) => ("Adds a desecrated prefix (suffixes are full); reveal it at the Well of Souls.", None),
                (false, true) => ("Adds a desecrated suffix (prefixes are full); reveal it at the Well of Souls.", None),
                _ if op >= os => ("Adds a desecrated prefix (the omen picks the side); reveal it at the Well of Souls.", Some("Omen of Sinistral Necromancy")),
                _ => ("Adds a desecrated suffix (the omen picks the side); reveal it at the Well of Souls.", Some("Omen of Dextral Necromancy")),
            };
            let mut cost = vec![bone];
            if let Some(o) = omen {
                cost.push(o);
            }
            let title = format!("{bone}{}", omen.map(|o| format!(" + {o}")).unwrap_or_default());
            let mut s = c
                .info(title, effect, "odds unknown", &cost)
                .hit("keep the best of the three options")
                .miss("none is a keeper: stop and sell")
                .note("Arm Omen of Abyssal Echoes first to reroll the three options once.");
            s.caveat = "Desecrated mod weights are unknown.".into();
            a.steps.push(s);
        }
    }

    if a.verdict == Verdict::Check {
        finish_steps(c, a);
    }
}

/// Selling a CHECK item: quality, price check, Divine when the rolls are low, then the
/// optional Vaal Orb (strategy.md 2.7, 3.1, 3.4).
fn finish_steps(c: &Ctx, a: &mut Advice) {
    let item = c.item;
    let tool = match c.slot.map(|s| s.0) {
        Some("martial_weapon") => Some("Blacksmith's Whetstone"),
        Some("caster_weapon" | "sceptre") => Some("Arcanist's Etcher"),
        Some("body" | "helmet" | "gloves" | "boots" | "shield") => Some("Armourer's Scrap"),
        _ => None,
    };
    if let Some(t) = tool.filter(|_| item.quality < 20) {
        a.steps.push(c.info(t, format!("Raises quality: use it until the item has 20% (now {}%) before selling.", item.quality), "", &[t]));
    }
    a.steps.push(c.info("Price check, then sell or keep", "Press Check price or open the trade site, and compare with listed items.", "", &[]));
    if let Some(avg) = roll_average(item).filter(|&x| x < 0.75) {
        a.steps.push(
            c.info("Divine Orb", format!("Rerolls the numbers of every mod; yours average {:.0}% of their ranges.", avg * 100.0), "", &["Divine Orb"])
                .hit("price check it again")
                .note("Worth it only if the orb costs under a quarter of the item's price."),
        );
    }
    a.steps.push(
        c.info("Optional: Vaal Orb", "Corrupts the item: nothing can be crafted on it afterwards.", "odds not published", &["Vaal Orb"])
            .hit("price check the corrupted item")
            .miss("keep or sell it as it is")
            .note("Outcomes: an extra socket, up to half the mods rerolled, a corrupted enchantment, wilder values, or nothing.")
            .note("Only for an item you will keep or sell corrupted."),
    );
}

/// Where the item's rolls sit in their ranges on average (0 = lowest, 1 = highest),
/// fractured mods excluded; None when a range is unknown or nothing rolls.
fn roll_average(item: &Item) -> Option<f64> {
    let mut v = vec![];
    for m in item.mods.iter().filter(|m| !m.fractured) {
        if m.unrevealed {
            return None;
        }
        for r in m.rolls.iter().flatten() {
            let (lo, hi) = r.range?;
            let (lo, hi) = (lo.min(hi), lo.max(hi));
            if hi > lo {
                v.push(((r.value - lo) / (hi - lo)).clamp(0.0, 1.0));
            }
        }
    }
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

/// Chaos Orb alone, with an Erasure omen, or with Omen of Whittling: the cheapest per
/// junk mod hit (strategy.md 2.6). The new mod's odds exclude the removed mod's groups.
fn chaos_step(c: &Ctx, a: &mut Advice, op: usize, os: usize) {
    let item = c.item;
    let (junk, n) = c.junk_on(None);
    // Per row: the first junk mod it removes, for the new mod's odds.
    let mut cands = vec![Cand::new("Chaos Orb", &["Chaos Orb"], Some(junk.len() as f64 / n as f64))];
    let mut target = vec![junk[0]];
    let mut kind = vec![None];
    if let Some((side, sj, sn)) = c.junk_side() {
        let omen = if side == Side::Prefix { "Omen of Sinistral Erasure" } else { "Omen of Dextral Erasure" };
        cands.push(Cand::new(format!("{omen} + Chaos Orb"), &[omen, "Chaos Orb"], Some(sj.len() as f64 / sn as f64)));
        target.push(sj[0]);
        kind.push(Some(side));
    }
    let mut unknown_levels = false;
    let mut low = vec![];
    match c.lowest_level_mods() {
        None => unknown_levels = true,
        Some(l) => {
            let lj: Vec<usize> = l.iter().copied().filter(|&i| c.mods[i].good.is_none()).collect();
            if let Some(&first) = lj.first() {
                cands.push(Cand::new("Omen of Whittling + Chaos Orb", &["Omen of Whittling", "Chaos Orb"], Some(lj.len() as f64 / l.len() as f64)));
                target.push(first);
                kind.push(None);
                low = l;
            }
        }
    }
    let (rows, pick) = c.compare(&cands);
    let whittling = cands[pick].name.starts_with("Omen of Whittling");
    let i = target[pick];
    let side = item.mods[i].side;
    let o = c.odds(side == Side::Prefix || op > 0, side == Side::Suffix || os > 0, 0, Some(i));
    let effect = match (whittling, kind[pick]) {
        (true, _) if low.len() == 1 => {
            let e = format!("Removes \"{}\" (the lowest-level mod) and adds a random mod.", item.mods[i].lines.join(" / "));
            if e.len() <= 100 { e } else { "Removes the lowest-level mod (junk) and adds a random mod.".into() }
        }
        (true, _) => format!("Removes one of the {} lowest-level mods and adds a random mod.", low.len()),
        (false, Some(s)) => format!("Removes a random {} and adds a random mod.", side_name(s)),
        (false, None) => "Removes one random mod and adds a random one.".into(),
    };
    let names: Vec<&str> = cands[pick].items.iter().map(String::as_str).collect();
    let mut s = c.step(cands[pick].name.clone(), effect, o.as_ref(), &names).hit("stop and price check").miss(JUNK);
    if whittling && low.iter().any(|&j| c.mods[j].good.is_some()) {
        s = s.note("Careful: it may remove a keeper tied at the lowest level instead.");
    }
    if unknown_levels {
        s = s.note("Some mod levels are unknown, so the app can't tell what Whittling removes: check the levels in game.");
    }
    s.items = cands.iter().flat_map(|c| c.items.clone()).collect();
    s.options = rows;
    s.per = "per junk hit".into();
    a.steps.push(s);
}

/// Orb of Annulment alone, with an Annulment omen, or with Omen of Light on a junk
/// desecrated mod: the cheapest per junk mod hit. It frees a slot.
fn annul_step(c: &Ctx, a: &mut Advice) {
    let item = c.item;
    let (junk, n) = c.junk_on(None);
    let mut cands = vec![Cand::new("Orb of Annulment", &["Orb of Annulment"], Some(junk.len() as f64 / n as f64))];
    let mut effects = vec!["Removes one random mod and adds nothing, freeing a slot.".to_string()];
    if let Some((side, sj, sn)) = c.junk_side() {
        let omen = if side == Side::Prefix { "Omen of Sinistral Annulment" } else { "Omen of Dextral Annulment" };
        cands.push(Cand::new(format!("{omen} + Orb of Annulment"), &[omen, "Orb of Annulment"], Some(sj.len() as f64 / sn as f64)));
        effects.push(format!("Removes a random {} and adds nothing, freeing a slot.", side_name(side)));
    }
    let desecrated: Vec<usize> = (0..item.mods.len()).filter(|&i| item.mods[i].kind == Kind::Desecrated && !item.mods[i].fractured).collect();
    let dj = desecrated.iter().filter(|&&i| !item.mods[i].unrevealed && c.mods[i].good.is_none()).count();
    if dj > 0 {
        cands.push(Cand::new("Omen of Light + Orb of Annulment", &["Omen of Light", "Orb of Annulment"], Some(dj as f64 / desecrated.len() as f64)));
        let which = if desecrated.len() == 1 { "the" } else { "a" };
        effects.push(format!("Removes {which} desecrated mod and adds nothing, freeing a slot."));
    }
    let (rows, pick) = c.compare(&cands);
    let p = cands[pick].chance.unwrap_or(0.0);
    let names: Vec<&str> = cands[pick].items.iter().map(String::as_str).collect();
    let mut s = c
        .info(cands[pick].name.clone(), effects[pick].clone(), &format!("{:.0}% hits junk", p * 100.0), &names)
        .hit("press F6 to plan the free slot")
        .miss("a keeper is gone: price check what is left");
    if p < 0.5 {
        s = s.note("It is more likely to remove a keeper than junk.");
    }
    s.p = Some(p);
    s.items = cands.iter().flat_map(|c| c.items.clone()).collect();
    s.options = rows;
    s.per = "per junk hit".into();
    a.steps.push(s);
}

/// Exalted Orb tiers (plain, Greater from ilvl 35, Perfect from 50), each unforced or,
/// with both sides open, with a side-forcing omen; the cheapest per good mod is used.
fn exalt_step(c: &Ctx, a: &mut Advice, op: usize, os: usize) {
    let item = c.item;
    let prices = &c.e.prices;
    // Per tier: (orb, forcing omen and its side, odds).
    let mut tiers = vec![];
    for (tier, floor) in [("", 0), ("Greater ", 35), ("Perfect ", 50)] {
        if item.item_level < floor {
            continue;
        }
        let orb = format!("{tier}Exalted Orb");
        let mut variants = vec![(None, c.odds(op > 0, os > 0, floor, None))];
        if op > 0 && os > 0 {
            variants.push((Some(("Omen of Sinistral Exaltation", Side::Prefix)), c.odds(true, false, floor, None)));
            variants.push((Some(("Omen of Dextral Exaltation", Side::Suffix)), c.odds(false, true, floor, None)));
        }
        let per = |(omen, o): &(Option<(&str, Side)>, Option<Odds>)| -> Option<f64> {
            let p = o.as_ref()?.p().filter(|&p| p > 0.0)?;
            let omen_price = match omen {
                Some((n, _)) => prices.price(n)?,
                None => 0.0,
            };
            Some((prices.price(&orb)? + omen_price) / p)
        };
        let best = variants.iter().enumerate().filter_map(|(i, v)| Some((i, per(v)?))).min_by(|x, y| x.1.total_cmp(&y.1)).map_or(0, |b| b.0);
        let (omen, odds) = variants.swap_remove(best);
        tiers.push((orb, omen, odds));
    }
    let cands: Vec<Cand> = tiers
        .iter()
        .map(|(orb, omen, o)| match omen {
            Some((n, _)) => Cand::new(format!("{n} + {orb}"), &[orb.as_str(), n], o.as_ref().and_then(Odds::p)),
            None => Cand::new(orb.clone(), &[orb.as_str()], o.as_ref().and_then(Odds::p)),
        })
        .collect();
    let (rows, pick) = c.compare(&cands);
    let (orb, omen, used) = &tiers[pick];
    let p = used.as_ref().and_then(Odds::p);
    let caveat = Odds::caveat_of(tiers.iter().filter_map(|t| t.2.as_ref()));
    if p == Some(0.0) {
        let mut s = c.info(format!("Skip the {orb}"), "No wanted mod can roll on the open side at this item level.", "0% good", &[]).note("Use the desecration or essence options instead.");
        s.caveat = caveat;
        a.steps.push(s);
        return;
    }
    let effect = match (omen, op > 0, os > 0) {
        (Some((_, Side::Prefix)), ..) => "Adds one random prefix (the omen forces the side).",
        (Some(_), ..) => "Adds one random suffix (the omen forces the side).",
        (None, true, false) => "Adds one random prefix (suffixes are full).",
        (None, false, true) => "Adds one random suffix (prefixes are full).",
        _ => "Adds one random prefix or suffix.",
    };
    let names: Vec<&str> = cands[pick].items.iter().map(String::as_str).collect();
    let title = if a.verdict == Verdict::Salvage { format!("Optional gamble: {}", cands[pick].name) } else { cands[pick].name.clone() };
    let mut s = c.step(title, effect, used.as_ref(), &names);
    if op > 0 && os > 0 && omen.is_none() && rows[pick].per != "-" {
        s = s.note("Forcing a side with Omen of Sinistral or Dextral Exaltation is not cheaper per good mod here.");
    }
    if op + os >= 2 {
        s = s.note("Omen of Greater Exaltation adds two mods with one orb.");
    }
    if c.is_weapon() {
        s = s.note("On weapons use Chaos/Whittling spam or a Preserved Jawbone + Necromancy omen; T1 attack speed is 1 in 180.");
    } else if p.is_some_and(|p| p < 0.02) {
        s = s.note("Under 2%: do not slam; buy an item that has the mod or use a guaranteed route.");
    }
    s = if a.verdict == Verdict::Salvage { s.hit("price check it").miss("vendor it") } else { s.hit("stop and price check").miss(JUNK) };
    s.caveat = caveat;
    s.items = cands.iter().flat_map(|c| c.items.clone()).collect();
    s.options = rows;
    s.per = "per good mod".into();
    a.steps.push(s);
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
            a.steps.push(c.info(format!("{mark} on your best mod"), "The Forgemaster's Bench raises the marked mod one tier.", "+1 tier", &[mark]));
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
