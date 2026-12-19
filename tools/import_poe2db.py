#!/usr/bin/env python3
"""Build craftbench's data files.

  data/craftdata.json     bases, base items, mods, tier ladders and essences, from the
                          poe2db.tw item class pages (CC BY-NC-SA 3.0)
  data/trade_stats.json   mod text -> trade stat id      (trade API data/stats)
  data/exchange_ids.json  currency name -> exchange id   (trade API data/static, optional)
  data/unique_bases.json  unique name -> its base types  (trade API data/items, optional)

Usage: python3 tools/import_poe2db.py [--weights SHEET.xlsx] <cache_dir> <trade2_stats.json> <trade2_items.json> <out_dir> [trade2_static.json]

--weights names the private spreadsheet of recombinator research (not in this
repository, used with permission). With it, equipment tier rows that poe2db leaves
unweighted take the research weight of the same mod and affix tier name on the same
base class and side; jewels, charms and tablets are never filled. Without it, the output is built
from poe2db alone.

poe2db pages are downloaded once into <cache_dir> (at least 1 s apart, as
craftbench/<version> from Cargo.toml) and read from there afterwards; delete a
page to fetch it again.

Each class page carries a `ModsView({...})` JSON blob. Its `DropChance` is the
spawn weight when it is a string such as "1000"; the integer 1 only means "can
roll". Weights of 1 or unknown become -1. Classes with weights still missing borrow
the same mod's weight at the same tier level from a sibling class (weapons from
other weapons, STR shields from Bucklers); such bases are flagged "borrowed". Base items come from each page's item list, kept
only when the trade API knows the base type.
"""
import html
import json
import os
import re
import sys
import time
import tomllib
import xml.etree.ElementTree as ET
import zipfile
import urllib.request
from datetime import date

URL = "https://poe2db.tw/us/"
ATTRS = [("str", "STR"), ("dex", "DEX"), ("int", "INT"), ("str_dex", "STR/DEX"), ("str_int", "STR/INT"), ("dex_int", "DEX/INT")]
# page slug -> (base name, group)
PAGES = {
    "Rings": ("Ring", "Jewellery"),
    "Amulets": ("Amulet", "Jewellery"),
    "Belts": ("Belt", "Jewellery"),
    **{f"Body_Armours_{a}": (f"Body Armour ({n})", "Body Armours") for a, n in ATTRS},
    "Grasping_Mail": ("Grasping Mail", "Body Armours"),
    **{f"Helmets_{a}": (f"Helmet ({n})", "Helmets") for a, n in ATTRS},
    **{f"Gloves_{a}": (f"Gloves ({n})", "Gloves") for a, n in ATTRS},
    **{f"Boots_{a}": (f"Boots ({n})", "Boots") for a, n in ATTRS},
    "Tower_Shields": ("Shield (STR)", "Offhands"),
    "Targes": ("Shield (STR/DEX)", "Offhands"),
    "Crest_Shields": ("Shield (STR/INT)", "Offhands"),
    "Bucklers": ("Shield (DEX)", "Offhands"),
    "Foci": ("Focus", "Offhands"),
    "Quivers": ("Quiver", "Offhands"),
    "Claws": ("Claw", "One-Handed Weapons"),
    "Daggers": ("Dagger", "One-Handed Weapons"),
    "Flails": ("Flail", "One-Handed Weapons"),
    "One_Hand_Axes": ("One Hand Axe", "One-Handed Weapons"),
    "One_Hand_Maces": ("One Hand Mace", "One-Handed Weapons"),
    "One_Hand_Swords": ("One Hand Sword", "One-Handed Weapons"),
    "Spears": ("Spear", "One-Handed Weapons"),
    "Sceptres": ("Sceptre", "One-Handed Weapons"),
    "Wands": ("Wand", "One-Handed Weapons"),
    "Bows": ("Bow", "Two-Handed Weapons"),
    "Crossbows": ("Crossbow", "Two-Handed Weapons"),
    "Quarterstaves": ("Warstaff", "Two-Handed Weapons"),
    "Staves": ("Staff", "Two-Handed Weapons"),
    "Talismans": ("Talisman", "Two-Handed Weapons"),
    "Two_Hand_Axes": ("Two Hand Axe", "Two-Handed Weapons"),
    "Two_Hand_Maces": ("Two Hand Mace", "Two-Handed Weapons"),
    "Two_Hand_Swords": ("Two Hand Sword", "Two-Handed Weapons"),
    "Ruby": ("Ruby", "Jewels"),
    "Emerald": ("Emerald", "Jewels"),
    "Sapphire": ("Sapphire", "Jewels"),
    "Charms": ("Charm", "Charms"),
    **{f"{t}_Tablet": (f"{t} Precursor Tablet", "Tablets") for t in ("Abyss", "Breach", "Delirium", "Expedition", "Irradiated", "Overseer", "Ritual", "Temple")},
}
# Classes without real weights -> (sibling classes to borrow from, in order; how the UI names them).
ONE_HAND = (["One_Hand_Maces", "Spears", "Bows"], "One Hand Maces, Spears and Bows")
TWO_HAND = (["Two_Hand_Maces", "Bows", "Crossbows"], "Two Hand Maces, Bows and Crossbows")
SHIELD = (["Bucklers"], "Bucklers")
BORROW = {"Claws": ONE_HAND, "Daggers": ONE_HAND, "Flails": ONE_HAND, "One_Hand_Axes": ONE_HAND, "One_Hand_Swords": ONE_HAND,
          "Two_Hand_Axes": TWO_HAND, "Two_Hand_Swords": TWO_HAND,
          "Tower_Shields": SHIELD, "Targes": SHIELD, "Crest_Shields": SHIELD}
AFFIX = {"1": "p", "2": "s"}

with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "Cargo.toml"), "rb") as _f:
    UA = f"craftbench/{tomllib.load(_f)['package']['version']} (+https://github.com/nullhex-io/craftbench)"
_last = [0.0]


def get(url):
    """One request, at least 1 s after the previous one."""
    time.sleep(max(0.0, _last[0] + 1.0 - time.time()))
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": UA}), timeout=60) as r:
            return r.read()
    finally:
        _last[0] = time.time()


def page(cache, slug):
    """A poe2db page from the cache, downloading it (politely) when missing."""
    path = os.path.join(cache, slug + ".html")
    if not os.path.exists(path):
        body = get(URL + slug)
        with open(path, "wb") as f:
            f.write(body)
    with open(path, encoding="utf-8") as f:
        return f.read()


def mods_view(text):
    i = text.index("ModsView(") + len("ModsView(")
    return json.JSONDecoder().raw_decode(text[i:])[0]


def page_items(text, mv):
    """Base item names: an item page's own base, or the N names under a class page's
    "<class> Item /N" heading."""
    if mv["opt"].get("BaseItemName"):
        return [mv["opt"]["BaseItemName"]]
    for h in re.finditer(r"<h5[^>]*>(.*?)</h5>", text):
        m = re.search(r"Item /(\d+)$", strip(h.group(1)))
        if m:
            names = re.findall(r'class="whiteitem[^"]*"[^>]*>([^<]+)</a>', text[h.end():])
            return [html.unescape(x).strip() for x in names[: int(m.group(1))]]
    return []


def strip(s):
    return html.unescape(re.sub(r"<[^>]+>", "", s)).strip()


def template(s):
    """poe2db mod HTML -> (template with every number as '#', value ranges), the way
    the app reads item text: hybrid lines joined with ', '."""
    s = s.replace('<span class="ndash">—</span>', "—")
    vals = []

    def value(m):
        inner = m.group(1)
        sign = re.match(r"[+-]?", inner).group(0)
        nums = [float(x) for x in re.findall(r"-?\d+(?:\.\d+)?", inner[len(sign):])]
        if nums and all(n < 0 for n in nums):
            sign, nums = sign + "-", [-n for n in nums]
        vals.append([min(nums), max(nums)] if nums else [0.0, 0.0])
        return f"{sign}\x00"

    s = re.sub(r"<span class='mod-value'>([^<]*)</span>", value, s)
    lines = [strip(ln) for ln in re.split(r"<br\s*/?>", s)]
    out, ranges, k = [], [], 0
    for ln in lines:
        t = ""
        for tok in re.split(r"(\x00|\d+(?:\.\d+)?)", ln):
            if tok == "\x00":
                t += "#"
                ranges.append(vals[k])
                k += 1
            elif tok and tok[0].isdigit():
                t += "#"
                ranges.append([float(tok), float(tok)])
            else:
                t += tok
        out.append(t)
    return ", ".join(x for x in out if x), ranges


def weight(row):
    dc = row.get("DropChance")
    if isinstance(dc, str) and dc.strip().isdigit() and int(dc) != 1:
        return int(dc)
    return -1


def sheets(path):
    """The tabs of an .xlsx as {name: {row number: {column letter: text}}}, read with the standard library."""
    ns = {"m": "http://schemas.openxmlformats.org/spreadsheetml/2006/main", "r": "http://schemas.openxmlformats.org/officeDocument/2006/relationships"}
    q = "{%s}" % ns["m"]
    with zipfile.ZipFile(path) as z:
        strings = ["".join(t.text or "" for t in si.iter(q + "t")) for si in ET.fromstring(z.read("xl/sharedStrings.xml")).findall("m:si", ns)]
        rels = {r.get("Id"): r.get("Target") for r in ET.fromstring(z.read("xl/_rels/workbook.xml.rels"))}
        out = {}
        for sh in ET.fromstring(z.read("xl/workbook.xml")).iter(q + "sheet"):
            rows = {}
            for r in ET.fromstring(z.read("xl/" + rels[sh.get("{%s}id" % ns["r"])])).iter(q + "row"):
                row = {}
                for c in r.findall("m:c", ns):
                    v = c.find("m:v", ns)
                    if v is not None:
                        row[re.match("[A-Z]+", c.get("r")).group(0)] = strings[int(v.text)] if c.get("t") == "s" else v.text
                rows[int(r.get("r"))] = row
            out[sh.get("name")] = rows
    return out


def mod_key(text):
    """Mod text with numbers, "+", "#" and spacing normalised, so poe2db's and the sheet's wording compare."""
    return re.sub(r"\s+", " ", re.sub(r"[+#\d.]", "", text.lower())).strip()


def fill_weights(path, bases, named):
    """Fill unknown (-1) equipment rows from the research spreadsheet. `named` holds
    (slug, side, mod text, tier name, row) for every poe2db normal tier row. A sheet tier
    is used only when base class, side, mod text and tier name all match. Returns
    (filled, differing, unmatched sheet tiers)."""
    tabs = sheets(path)
    slug_of = {v[0].upper(): k for k, v in PAGES.items()}
    slug_of["BUCKLER"] = "Bucklers"
    # (slug, side, mod key, tier name) -> [(level, weight)]
    by_key = {}
    unmapped, bad_rows, bad_cells = set(), 0, 0
    for n, w in tabs["WEIGHTS"].items():
        lv, nm = tabs["ILVLS"].get(n, {}), tabs["NAMES"].get(n, {})
        if n == 1:
            continue
        if not (w.get("A") and w.get("C") and w.get("B", "")[:1] in ("P", "S")) or any(t.get(c) != w.get(c) for t in (lv, nm) for c in "ABC"):
            bad_rows += 1
            continue
        slug = slug_of.get(w["A"])
        if not slug:
            if not re.fullmatch(r"(FIRE|ICE|LIGHTNING|PHYSICAL|CHAOS) (WAND|STAFF)", w["A"]):  # no per-element classes here, on purpose
                unmapped.add(w["A"])
            continue
        if bases[slug]["group"] in ("Jewels", "Charms", "Tablets"):
            continue
        for col in "DEFGHIJKLMNOP":
            if col in w:
                try:
                    by_key.setdefault((slug, w["B"][0].lower(), mod_key(w["C"]), nm[col]), []).append((int(float(lv[col])), round(float(w[col]))))
                except (KeyError, ValueError):
                    bad_cells += 1
    used, filled, differ = set(), 0, 0
    for slug, side, text, name, row in named:
        key = (slug, side, mod_key(text), name)
        cand = by_key.get(key, [])
        # the same level, else the only tier of that mod and name (tiers moved level in 1.0)
        pick = [c for c in cand if c[0] == row[0]] or (cand if len(cand) == 1 else [])
        if not pick:
            continue
        used.add((key, pick[0][0]))
        if row[1] == -1:
            row[1] = pick[0][1]
            filled += 1
        elif row[1] != pick[0][1]:
            differ += 1
    unmatched = sum(1 for k, c in by_key.items() for lv, _ in c if (k, lv) not in used)
    if unmapped:
        print(f"Spreadsheet classes with no class here: {', '.join(sorted(unmapped))}")
    if bad_rows or bad_cells:
        print(f"Spreadsheet rows skipped (tabs disagree or unreadable): {bad_rows}; unreadable cells skipped: {bad_cells}")
    return filled, differ, unmatched


def main(cache, stats, trade_items, out_dir, static=None, weights=None):
    os.makedirs(cache, exist_ok=True)
    it = json.load(open(trade_items, encoding="utf-8"))
    trade_bases = {e["type"] for g in it["result"] for e in g["entries"] if "name" not in e}

    bases, items, mods, tiers, index = {}, {}, [], {}, {}
    named = []  # (slug, side, mod text, tier name, row) for the --weights fill
    essence_rows = []  # (essence name, base id, row)
    dropped = set()

    def mod_index(a, k, t, groups):
        key = (a, k, t, tuple(groups))
        if key not in index:
            index[key] = len(mods)
            mods.append({"id": f"{a}{k}:{t}", "t": t, "a": a, "k": k, "g": groups})
            tiers[str(index[key])] = {}
        return index[key]

    for slug, (name, group) in PAGES.items():
        text = page(cache, slug)
        mv = mods_view(text)
        bases[slug] = {"name": name, "group": group, "borrowed": False}
        for n in page_items(text, mv):
            if n in trade_bases:
                items.setdefault(n, slug)
            else:
                dropped.add(n)
        for kind, k in (("normal", "n"), ("desecrated", "d")):
            for r in mv.get(kind) or []:
                a = AFFIX.get(str(r.get("ModGenerationTypeID")))
                if not a:
                    continue
                t, ranges = template(r["str"])
                mi = mod_index(a, k, t, list(r.get("ModFamilyList") or []))
                row = [int(r["Level"]), weight(r) if k == "n" else -1, ranges]
                tiers[str(mi)].setdefault(slug, []).append(row)
                if k == "n":
                    named.append((slug, a, t, r["Name"], row))
        for kind in ("essence", "perfect_essence"):
            for r in mv.get(kind) or []:
                if AFFIX.get(str(r.get("ModGenerationTypeID"))):
                    essence_rows.append((strip(r["Name"]), slug, r))

    # Essences: the forced mod is the normal mod with that exact tier on this base when
    # there is one, otherwise an essence-only mod (weight 0).
    essences = {}
    for ename, slug, r in essence_rows:
        a = AFFIX[str(r["ModGenerationTypeID"])]
        t, ranges = template(r["str"])
        groups = list(r.get("ModFamilyList") or [])
        lvl = int(r["Level"])
        mi = index.get((a, "n", t, tuple(groups)))
        if mi is None or not any(row[0] == lvl and row[2] == ranges for row in tiers[str(mi)].get(slug, [])):
            mi = mod_index(a, "e", t, groups)
            ladder = tiers[str(mi)].setdefault(slug, [])
            if not any(row[0] == lvl and row[2] == ranges for row in ladder):
                ladder.append([lvl, 0, ranges])
        essences.setdefault(ename, {})[slug] = [mi, lvl]

    for bt in tiers.values():
        for ladder in bt.values():
            ladder.sort(key=lambda row: row[0])

    if weights:
        filled, differ, unmatched = fill_weights(weights, bases, named)
        print(f"Filled {filled} unknown weights; {differ} rows where both sources have a weight and differ (poe2db's kept); {unmatched} spreadsheet tiers match no poe2db row")

    # Borrow weights where gaps remain.
    for slug, (sibs, label) in BORROW.items():
        n = 0
        for bt in tiers.values():
            for row in bt.get(slug, []):
                if row[1] != -1:
                    continue
                for sb in sibs:
                    match = [x for x in bt.get(sb, []) if x[0] == row[0] and x[1] > 0]
                    if match:
                        row[1] = match[0][1]
                        n += 1
                        break
        if n:
            bases[slug].update(borrowed=True, borrowed_from=label)

    out = {
        "source": (f"poe2db.tw (CC BY-NC-SA 3.0). Spawn weights: Prohibited Library (recombinator research), used with permission; fetched {date.today().isoformat()}" if weights else
                   f"poe2db.tw (CC BY-NC-SA 3.0), weights are community estimates from the Prohibited Library recombinator research; fetched {date.today().isoformat()}"),
        "bases": bases,
        "items": items,
        "mods": mods,
        "tiers": tiers,
        "essences": [{"name": n, "bases": b} for n, b in essences.items()],
    }
    with open(f"{out_dir}/craftdata.json", "w", encoding="utf-8") as f:
        json.dump(out, f, separators=(",", ":"), ensure_ascii=False)
    print(f"{len(bases)} bases, {len(items)} base items, {len(mods)} mods, {len(essences)} essences")
    if dropped:
        print(f"Left out, not on the trade API ({len(dropped)}): {', '.join(sorted(dropped))}")

    # Trade stats: text template -> stat id, per category we search with.
    st = json.load(open(stats, encoding="utf-8"))
    keep = {}
    for r in st["result"]:
        if r["id"] not in ("explicit", "implicit", "fractured", "desecrated", "crafted"):
            continue
        m = keep.setdefault(r["id"], {})
        for e in r["entries"]:
            if "|" in e["id"]:
                continue
            m.setdefault(e["text"], e["id"])
    with open(f"{out_dir}/trade_stats.json", "w", encoding="utf-8") as f:
        json.dump({"source": "https://www.pathofexile.com/api/trade2/data/stats (snapshot 2026-12-19)", "stats": keep},
                  f, separators=(",", ":"), ensure_ascii=False, sort_keys=True)

    # Unique name -> every base type it can drop on (e.g. Titan Mitts and Runemastered Titan Mitts).
    ub = {}
    for g in it["result"]:
        for e in g["entries"]:
            # Skip placeholder entries such as "INCOMPLETE" (no real unique name is all capitals).
            if e.get("flags", {}).get("unique") and any(ch.islower() for ch in e["name"]):
                lst = ub.setdefault(e["name"], [])
                if e["type"] not in lst:
                    lst.append(e["type"])
    with open(f"{out_dir}/unique_bases.json", "w", encoding="utf-8") as f:
        json.dump(ub, f, indent=0, ensure_ascii=False, sort_keys=True)

    # Currency exchange ids: item name -> exchange id ("Omen of Whittling" -> "omen-of-whittling").
    if static:
        sd = json.load(open(static, encoding="utf-8"))
        ids = {e["text"]: e["id"] for c in sd["result"] for e in c["entries"] if "text" in e}
        with open(f"{out_dir}/exchange_ids.json", "w", encoding="utf-8") as f:
            json.dump(ids, f, indent=0, ensure_ascii=False, sort_keys=True)


if __name__ == "__main__":
    args = sys.argv[1:]
    weights = None
    if "--weights" in args:
        i = args.index("--weights")
        weights = args[i + 1] if i + 1 < len(args) else sys.exit(__doc__)
        del args[i:i + 2]
    if len(args) not in (4, 5):
        sys.exit(__doc__)
    main(*args, *([None] * (5 - len(args))), weights)
