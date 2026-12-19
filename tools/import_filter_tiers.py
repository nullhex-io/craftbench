#!/usr/bin/env python3
"""Unique tiers by base type from NeverSink's PoE2 loot filter -> data/unique_tiers.json.

Reads the `Show # ... $type->uniques $tier->X` blocks and their `BaseType == "..."` lists
for the tiers craftbench uses. A base listed in several tiers keeps the first (the filter
checks blocks top to bottom). Bases in no kept tier (NeverSink t3 and lower) are left out.

Usage: python3 tools/import_filter_tiers.py <neversink.filter> <out.json> <checked YYYY-MM-DD>
"""
import json
import re
import shlex
import sys

KEEP = ["t1", "t2", "multispecialhigh", "multispecial", "earlyleague", "t3boss"]


def main(path, out, checked):
    lines = open(path, encoding="utf-8-sig").read().splitlines()
    version = next((l.split(":", 1)[1].strip() for l in lines[:20] if l.startswith("# VERSION:")), None)
    if not version:
        sys.exit("no '# VERSION:' line in the filter header")
    tiers, tier = {}, None
    for line in lines:
        s = line.strip()
        if s.startswith(("Show", "Hide")):
            m = re.search(r"\$type->uniques \$tier->(\S+)", s)
            tier = m.group(1) if m and m.group(1) in KEEP else None
        elif tier and s.startswith("BaseType =="):
            for base in shlex.split(s[len("BaseType =="):]):
                tiers.setdefault(base, tier)
    missing = [t for t in KEEP if t not in tiers.values()]
    if missing:
        sys.exit(f"tiers not found in the filter: {missing}")
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"source": "NeverSink's Indepth Loot Filter for PoE2, unique tiers by base type",
                   "version": version, "checked": checked, "tiers": dict(sorted(tiers.items()))},
                  f, indent=0, ensure_ascii=False)
        f.write("\n")
    print(f"{len(tiers)} bases from filter {version}")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(*sys.argv[1:])
