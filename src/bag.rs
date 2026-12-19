//! The bag: captured items, update-in-place after crafting, and persistence.

use crate::item::{Item, Kind, Mod, Rarity, Side};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Entry {
    /// The clipboard text as captured; re-parsed on load.
    pub raw: String,
    /// What changed at the last update (shown as a banner).
    #[serde(default)]
    pub change: Vec<String>,
    /// Last trade price check.
    #[serde(default)]
    pub price: Option<crate::price::PriceResult>,
    /// Unix seconds of the last capture; set to the load time for old bag files.
    #[serde(default)]
    pub captured_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Bag {
    pub items: Vec<Entry>,
    /// The header's "Auto price" toggle, stored inverted so old bag files default to on.
    #[serde(default)]
    pub auto_price_off: bool,
}

/// `%APPDATA%\craftbench\bag.json` on Windows, the XDG data dir on Linux.
pub fn default_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("craftbench").join("bag.json"))
}

impl Bag {
    /// A missing file is an empty bag. A file that does not parse is renamed to
    /// bag.json.bad (so the next save cannot overwrite it) and reported.
    /// Entries from before `captured_at` count as captured now, so the age clean-up
    /// does not remove them all right after an upgrade.
    pub fn load(path: &Path) -> Result<Bag, String> {
        let parsed = match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str::<Bag>(&s).map_err(|e| e.to_string()).map(|mut b| {
                let now = crate::price::now();
                b.items.iter_mut().filter(|e| e.captured_at == 0).for_each(|e| e.captured_at = now);
                b
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Bag::default()),
            Err(e) => Err(e.to_string()),
        };
        parsed.map_err(|e| {
            let bad = backup_path(path);
            match std::fs::rename(path, &bad) {
                Ok(()) => format!("Bag file was unreadable ({e}); moved it to {}.", bad.display()),
                Err(re) => format!("Bag file was unreadable ({e}) and could not be moved aside ({re})."),
            }
        })
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }
}

/// First free bag.json.bad, bag.json.bad2, ... so an earlier backup is never overwritten.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut n = 1;
    loop {
        let p = path.with_extension(if n == 1 { "json.bad".to_string() } else { format!("json.bad{n}") });
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// Which bag entry a new capture updates: the selected one if it has the same base type
/// and item level and looks like the same item (`same_item`), else one with the same name,
/// base and item level (both identified), else none. `items` holds (parsed item, resolved base) per entry.
pub fn update_target(items: &[(Item, String)], selected: Option<usize>, new: &Item, new_base: &str) -> Option<usize> {
    if let Some(i) = selected {
        if let Some((it, b)) = items.get(i) {
            if b == new_base && it.item_level == new.item_level && same_item(it, new) {
                return Some(i);
            }
        }
    }
    items.iter().position(|(it, b)| {
        b == new_base && it.item_level == new.item_level && !it.unidentified && !new.unidentified && it.name == new.name
    })
}

/// Whether `new` is `old` after identifying or a crafting step, not another item of the
/// same base and item level. Unidentified PoE2 items show no "Requires: Level" (it comes
/// from the mods), so two unidentified captures are indistinguishable: never the same
/// (a duplicate entry is harmless), and identifying the selected one is trusted
/// ("Keep both" undoes a wrong guess).
fn same_item(old: &Item, new: &Item) -> bool {
    if old.unidentified && new.unidentified {
        return false;
    }
    // Both missing (e.g. only "Requires: 113 Intelligence") counts as equal.
    let same_req = old.required_level == new.required_level;
    let rank = |r: Rarity| match r {
        Rarity::Normal => Some(0),
        Rarity::Magic => Some(1),
        Rarity::Rare => Some(2),
        // An Orb of Chance turns a white base into a unique.
        Rarity::Unique => Some(3),
        _ => None,
    };
    let identified = old.unidentified && !new.unidentified && old.rarity == new.rarity;
    let upgraded = matches!((rank(old.rarity), rank(new.rarity)), (Some(a), Some(b)) if a < b);
    // Fractured mods are ordinary explicit mods here. A plain Ctrl+C paste has no sides
    // (Side::Unknown) and splits hybrids into lines: compare line templates then, ignoring side.
    let plain = old.mods.iter().chain(&new.mods).any(|m| m.side == Side::Unknown);
    let (kept, total) = if plain {
        let mut left: Vec<&String> = new.mods.iter().flat_map(|m| &m.templates).collect();
        let old_t: Vec<&String> = old.mods.iter().flat_map(|m| &m.templates).collect();
        let kept = old_t.iter().filter(|t| left.iter().position(|n| n == *t).map(|i| left.remove(i)).is_some()).count();
        (kept, old_t.len())
    } else {
        (old.mods.iter().filter(|m| new.mods.iter().any(|n| same_mod(m, n))).count(), old.mods.len())
    };
    // Two mod-less items match only when both are identified (e.g. white bases).
    let mods_kept = if total == 0 {
        !old.unidentified && !new.unidentified && new.mods.is_empty() && same_req && old.rarity == new.rarity
    } else {
        kept * 2 >= total
    };
    // An unidentified item's name line is only its base type, so names count once identified.
    let same_name = matches!(new.rarity, Rarity::Rare | Rarity::Unique) && !old.unidentified && !new.unidentified && old.name == new.name;
    identified || upgraded || mods_kept || same_name
}

fn same_mod(a: &Mod, b: &Mod) -> bool {
    a.templates == b.templates && a.side == b.side
}

fn describe(m: &Mod) -> String {
    let side = match m.side {
        Side::Prefix => "prefix",
        Side::Suffix => "suffix",
        _ => "mod",
    };
    let tier = m.tier.map(|t| format!(" (T{t})")).unwrap_or_default();
    format!("{side} {}{tier}", m.lines.join(" / "))
}

/// Human-readable changes from `old` to `new`: added, removed, rerolled mods and rarity.
pub fn diff(old: &Item, new: &Item) -> Vec<String> {
    let mut out = vec![];
    if old.rarity != new.rarity {
        out.push(format!("rarity {:?} -> {:?}", old.rarity, new.rarity));
    }
    // Implicits are part of the price search, so a change must show (and re-price).
    let implicits = |i: &Item| i.implicits.iter().flat_map(|m| m.lines.clone()).collect::<Vec<_>>();
    if implicits(old) != implicits(new) {
        out.push(format!("implicit now {}", implicits(new).join(" / ")));
    }
    if !old.advanced || !new.advanced {
        // A plain Ctrl+C copy has no sides (Side::Unknown) and splits hybrid mods into
        // lines, so compare it line by line: it matches either side.
        let mut left: Vec<&String> = old.mods.iter().flat_map(|m| &m.lines).collect();
        for l in new.mods.iter().flat_map(|m| &m.lines) {
            match left.iter().position(|o| *o == l) {
                Some(i) => {
                    left.remove(i);
                }
                None => out.push(format!("added mod {l}")),
            }
        }
        out.extend(left.into_iter().map(|l| format!("removed mod {l}")));
        if !old.any_fractured() && new.any_fractured() {
            out.push("now fractured".into());
        }
        if old.corrupted != new.corrupted && new.corrupted {
            out.push("now corrupted".into());
        }
        return out;
    }
    let mut unmatched_old: Vec<&Mod> = old.mods.iter().collect();
    for m in &new.mods {
        match unmatched_old.iter().position(|o| same_mod(o, m)) {
            Some(i) => {
                let o = unmatched_old.remove(i);
                let tier_changed = o.tier.is_some() && m.tier.is_some() && o.tier != m.tier;
                // Fractured is reported on its own line below.
                let kind = |x: &Mod| if x.kind == Kind::Fractured { Kind::Normal } else { x.kind };
                if o.lines != m.lines || tier_changed || kind(o) != kind(m) {
                    out.push(format!("rerolled {} (was {})", describe(m), o.lines.join(" / ")));
                }
                if o.fractured != m.fractured {
                    out.push(format!("{} {}", if m.fractured { "now fractured:" } else { "no longer fractured:" }, describe(m)));
                }
            }
            None => out.push(format!("added {}", describe(m))),
        }
    }
    for o in unmatched_old {
        out.push(format!("removed {}", describe(o)));
    }
    if old.corrupted != new.corrupted && new.corrupted {
        out.push("now corrupted".into());
    }
    out
}
