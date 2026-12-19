# Data licences

The code in this repository is MIT licensed. The files in `data/` come from these sources:

| File | Source | Licence |
|---|---|---|
| `craftdata.json` (mods, tiers, weights, essences) | [poe2db.tw](https://poe2db.tw), built by `tools/import_poe2db.py` | [CC BY-NC-SA 3.0](https://creativecommons.org/licenses/by-nc-sa/3.0/) |
| `trade_stats.json`, `exchange_ids.json`, `unique_bases.json` | Path of Exile trade API data endpoints (Grinding Gear Games) | Game data, used for interoperability |
| `unique_tiers.json` | Derived from [NeverSink's loot filter](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2) tiers | MIT (NeverSink) |
| `chance_bases.json` | Compiled from public Maxroll and poe2tools lists (facts only, no prices) | MIT, as part of this repository |
| `targets.json`, `prices.json` | Written for this project | MIT |

Because `craftdata.json` is CC BY-NC-SA 3.0, you may share and adapt it for non-commercial purposes, with credit to poe2db, under the same licence.

Spawn weights: Prohibited Library (recombinator research), used with permission. They are community estimates, not data from the game client.
