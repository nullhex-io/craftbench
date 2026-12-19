//! Parser for the game's item clipboard text (Ctrl+C and Ctrl+Alt+C).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Prefix,
    Suffix,
    Implicit,
    Unique,
    /// Explicit mod copied without advanced headers: side not known.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Normal,
    Fractured,
    Desecrated,
    Crafted,
}

/// One number on a mod line: the rolled value and, with Ctrl+Alt+C, its range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roll {
    pub value: f64,
    pub range: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    pub side: Side,
    pub kind: Kind,
    pub name: Option<String>,
    pub tier: Option<u32>,
    pub tags: String,
    /// Display lines with the ranges removed, e.g. "+15% to Cold Resistance".
    pub lines: Vec<String>,
    /// Per line: text with numbers replaced by '#'.
    pub templates: Vec<String>,
    /// Per line: the numbers on that line.
    pub rolls: Vec<Vec<Roll>>,
    /// Unrevealed desecrated mod ("Veiled").
    pub unrevealed: bool,
    /// Fractured, kept apart from `kind` because a mod can be both crafted and fractured.
    pub fractured: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub class: String,
    pub rarity: Rarity,
    /// Name line(s) as shown; for Normal and Magic items this is the full title.
    pub name: String,
    /// Base type as far as the text says it (rare/unique second line, normal title).
    /// Magic bases are resolved against the data (`base_from_title`).
    pub base: String,
    pub item_level: u32,
    /// "Requires: Level N"; identifying does not change it, crafting can.
    pub required_level: Option<u32>,
    pub quality: u32,
    pub corrupted: bool,
    pub fractured: bool,
    pub unidentified: bool,
    /// True when the text has `{ ... Modifier ... }` headers (Ctrl+Alt+C).
    pub advanced: bool,
    pub implicits: Vec<Mod>,
    pub mods: Vec<Mod>,
}

impl Item {
    pub fn prefixes(&self) -> usize {
        self.mods.iter().filter(|m| m.side == Side::Prefix).count()
    }
    pub fn suffixes(&self) -> usize {
        self.mods.iter().filter(|m| m.side == Side::Suffix).count()
    }
    /// Max affixes per side: magic 1, rare 3 (jewels 2).
    pub fn max_per_side(&self) -> usize {
        match self.rarity {
            Rarity::Magic => 1,
            Rarity::Rare if self.class.contains("Jewel") => 2,
            Rarity::Rare => 3,
            _ => 0,
        }
    }
    pub fn open_prefixes(&self) -> usize {
        self.max_per_side().saturating_sub(self.prefixes())
    }
    pub fn open_suffixes(&self) -> usize {
        self.max_per_side().saturating_sub(self.suffixes())
    }
    pub fn has_kind(&self, k: Kind) -> bool {
        self.mods.iter().any(|m| m.kind == k)
    }
    /// Fractured item or any fractured mod: no Fracturing Orb, Forgemark or Bloodmark.
    pub fn any_fractured(&self) -> bool {
        self.fractured || self.mods.iter().any(|m| m.fractured)
    }
}

const SEP: &str = "--------";

/// Parse clipboard text. Returns an error message when it is not a PoE item.
pub fn parse(text: &str) -> Result<Item, String> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r').trim()).collect();
    let rarity_at = lines
        .iter()
        .position(|l| l.starts_with("Rarity: "))
        .ok_or("Not a Path of Exile item (no Rarity line).")?;
    if rarity_at > 1 {
        return Err("Not a Path of Exile item.".into());
    }
    let class = lines
        .iter()
        .find_map(|l| l.strip_prefix("Item Class: "))
        .unwrap_or("")
        .to_string();
    let rarity = match &lines[rarity_at]["Rarity: ".len()..] {
        "Normal" => Rarity::Normal,
        "Magic" => Rarity::Magic,
        "Rare" => Rarity::Rare,
        "Unique" => Rarity::Unique,
        _ => Rarity::Other,
    };
    let title: Vec<&str> = lines[rarity_at + 1..]
        .iter()
        .take_while(|l| **l != SEP)
        .copied()
        .filter(|l| !l.is_empty())
        .collect();
    if title.is_empty() {
        return Err("Not a Path of Exile item (no name).".into());
    }
    let name = title[0].to_string();
    let base = if title.len() >= 2 {
        title[1].to_string()
    } else {
        title[0].trim_start_matches("Superior ").to_string()
    };

    let mut item = Item {
        class,
        rarity,
        name,
        base,
        item_level: 0,
        required_level: None,
        quality: 0,
        corrupted: false,
        fractured: false,
        unidentified: false,
        advanced: lines.iter().any(|l| is_header(l)),
        implicits: vec![],
        mods: vec![],
    };

    for l in &lines {
        if let Some(v) = l.strip_prefix("Item Level: ") {
            item.item_level = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = l.strip_prefix("Requires: Level ") {
            // "Requires: Level 26, 43 (augmented) Int"
            item.required_level = v.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok());
        } else if let Some(v) = l.strip_prefix("Quality: +") {
            item.quality = v.split('%').next().and_then(|n| n.parse().ok()).unwrap_or(0);
        } else if *l == "Corrupted" {
            item.corrupted = true;
        } else if *l == "Fractured Item" {
            item.fractured = true;
        } else if l.starts_with("Unidentified") {
            item.unidentified = true;
        }
    }

    if item.advanced {
        parse_advanced(&lines, &mut item);
    } else {
        parse_plain(&lines, &mut item);
    }
    Ok(item)
}

fn is_header(l: &str) -> bool {
    l.starts_with("{ ") && l.ends_with(" }") && l.contains("Modifier")
}

fn parse_advanced(lines: &[&str], item: &mut Item) {
    let mut current: Option<Mod> = None;
    let flush = |m: Option<Mod>, item: &mut Item| {
        if let Some(m) = m {
            match m.side {
                Side::Implicit => item.implicits.push(m),
                _ => item.mods.push(m),
            }
        }
    };
    for l in lines {
        if is_header(l) {
            flush(current.take(), item);
            current = Some(parse_header(&l[2..l.len() - 2]));
        } else if *l == SEP {
            flush(current.take(), item);
        } else if let Some(m) = current.as_mut() {
            if !l.is_empty() {
                add_line(m, l);
            }
        }
    }
    flush(current, item);
}

fn parse_header(h: &str) -> Mod {
    let (head, tags) = match h.split_once(" — ") {
        Some((a, b)) => (a, b.trim().to_string()),
        None => (h, String::new()),
    };
    let mut kind = Kind::Normal;
    let mut fractured = false;
    let mut rest = head;
    // Qualifiers come in any order ("Crafted Fractured Prefix", "Fractured Crafted Prefix").
    'strip: loop {
        for (word, k) in [("Fractured ", Kind::Fractured), ("Desecrated ", Kind::Desecrated), ("Crafted ", Kind::Crafted)] {
            if let Some(r) = rest.strip_prefix(word) {
                rest = r;
                if k == Kind::Fractured {
                    fractured = true;
                } else {
                    kind = k;
                }
                continue 'strip;
            }
        }
        break;
    }
    if fractured && kind == Kind::Normal {
        kind = Kind::Fractured;
    }
    let side = if rest.starts_with("Prefix") {
        Side::Prefix
    } else if rest.starts_with("Suffix") {
        Side::Suffix
    } else if rest.starts_with("Unique") {
        Side::Unique
    } else {
        // Implicit, and anything unknown (enchant headers etc.) is kept off the affix count.
        Side::Implicit
    };
    let name = rest.split('"').nth(1).map(str::to_string);
    let tier = rest
        .split_once("(Tier: ")
        .or_else(|| rest.split_once("(Rank: "))
        .and_then(|(_, t)| t.split(')').next())
        .and_then(|t| t.trim().parse().ok());
    let unrevealed = name.as_deref() == Some("Veiled");
    Mod {
        side,
        kind: if unrevealed { Kind::Desecrated } else { kind },
        name,
        tier,
        tags,
        lines: vec![],
        templates: vec![],
        rolls: vec![],
        unrevealed,
        fractured,
    }
}

fn strip_unscalable(l: &str) -> &str {
    l.trim_end_matches(" — Unscalable Value")
}

fn add_line(m: &mut Mod, l: &str) {
    let mut text = strip_unscalable(l).to_string();
    // Suffixes in any order, like the header qualifiers.
    'strip: loop {
        for (tag, k) in [(" (fractured)", Kind::Fractured), (" (desecrated)", Kind::Desecrated), (" (crafted)", Kind::Crafted)] {
            if let Some(t) = text.strip_suffix(tag) {
                text = t.to_string();
                if k == Kind::Fractured {
                    m.fractured = true;
                    if m.kind == Kind::Normal {
                        m.kind = k;
                    }
                } else {
                    m.kind = k;
                }
                continue 'strip;
            }
        }
        break;
    }
    if let Some(t) = text.strip_suffix(" (implicit)") {
        text = t.to_string();
    }
    let (display, template, rolls) = split_numbers(&text);
    m.lines.push(display);
    m.templates.push(template);
    m.rolls.push(rolls);
}

/// Plain Ctrl+C: explicit mods are the first unannotated section after the item level.
fn parse_plain(lines: &[&str], item: &mut Item) {
    let Some(start) = lines.iter().position(|l| l.starts_with("Item Level: ")) else {
        return;
    };
    let sections: Vec<&[&str]> = lines[start..].split(|l| *l == SEP).skip(1).collect();
    for sec in sections {
        let sec: Vec<&str> = sec.iter().copied().filter(|l| !l.is_empty()).collect();
        if sec.is_empty() {
            continue;
        }
        if sec.iter().all(|l| strip_unscalable(l).ends_with("(implicit)")) {
            for l in sec {
                let mut m = parse_header("Implicit Modifier");
                add_line(&mut m, l);
                item.implicits.push(m);
            }
            continue;
        }
        let annotated = sec.iter().any(|l| {
            l.ends_with("(rune)") || l.ends_with("(enchant)") || l.starts_with("Grants Skill") || l.starts_with("Note:")
        }) || matches!(sec[0], "Corrupted" | "Fractured Item" | "Unidentified" | "Mirrored" | "Sanctified");
        if annotated {
            continue;
        }
        if item.rarity == Rarity::Normal {
            break;
        }
        for l in sec {
            let mut m = parse_header(if item.rarity == Rarity::Unique { "Unique Modifier" } else { "Modifier" });
            if item.rarity != Rarity::Unique {
                m.side = Side::Unknown;
            }
            add_line(&mut m, l);
            item.mods.push(m);
        }
        break;
    }
}

/// Split "Adds 5(1-5) to 82(62-89) Lightning Damage" into display text
/// "Adds 5 to 82 Lightning Damage", template "Adds # to # Lightning Damage" and rolls.
pub fn split_numbers(s: &str) -> (String, String, Vec<Roll>) {
    let b = s.as_bytes();
    let mut display = String::new();
    let mut template = String::new();
    let mut rolls = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let (value, end) = read_num(b, i);
            display.push_str(&s[i..end]);
            template.push('#');
            i = end;
            let mut range = None;
            if i < b.len() && b[i] == b'(' {
                if let Some(close) = s[i..].find(')') {
                    let inner = &s[i + 1..i + close];
                    if inner == "..." {
                        i += close + 1;
                    } else if let Some(r) = parse_range(inner) {
                        range = Some(r);
                        i += close + 1;
                    }
                }
            }
            rolls.push(Roll { value, range });
        } else {
            let ch = s[i..].chars().next().unwrap();
            display.push(ch);
            template.push(ch);
            i += ch.len_utf8();
        }
    }
    (display, template, rolls)
}

fn read_num(b: &[u8], start: usize) -> (f64, usize) {
    let mut end = start;
    while end < b.len() && (b[end].is_ascii_digit() || (b[end] == b'.' && end + 1 < b.len() && b[end + 1].is_ascii_digit())) {
        end += 1;
    }
    let v = std::str::from_utf8(&b[start..end]).unwrap().parse().unwrap_or(0.0);
    (v, end)
}

fn parse_range(inner: &str) -> Option<(f64, f64)> {
    // "a-b", where a or b may be negative: split at a '-' that follows a digit.
    let b = inner.as_bytes();
    let cut = (1..b.len()).find(|&k| b[k] == b'-' && b[k - 1].is_ascii_digit())?;
    let lo: f64 = inner[..cut].parse().ok()?;
    let hi: f64 = inner[cut + 1..].parse().ok()?;
    Some((lo.min(hi), lo.max(hi)))
}
