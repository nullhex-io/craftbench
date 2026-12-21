<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/wordmark.svg">
    <img src="assets/logo/wordmark-light.svg" alt="craftbench" width="420">
  </picture>
</p>

<p align="center"><b>Hover an item in Path of Exile 2, press F6, and see whether it's worth keeping.</b></p>

Craftbench is a small Windows companion app for **Path of Exile 2** that sorts your loot: salvage it, keep it or price check it. It reads the item under your cursor and shows:

- **Every mod with its tier**, prefix or suffix, and its fractured, desecrated or crafted marks, plus the open prefix and suffix slots.
- **A verdict:** `KEEP`, `CHECK`, `SELL`, `BASE`, `SALVAGE` or `CHANCE`, with a one-line reason.
- **What each orb does to it:** for the currencies, essences and omens that can be used on the item, the chance of a mod you want, what a bad result costs, and the price at live exchange rates. It states odds and costs; it does not tell you how to craft.
- **A price check:** a live search on the official trade site for similar items, showing the cheapest asks and an estimate.
- **Unique items:** whether a unique is worth selling or only worth vendoring, from a twice-daily poe.ninja snapshot, with a fallback to NeverSink's filter tiers.
- **Orb of Chance targets:** which white bases are worth chancing (Heavy Belt into Headhunter, Utility Belt into Mageblood and so on), and what an Omen of Chance costs next to a replacement base.

After you use an orb, press F6 again. The item updates in place in your list, with the change since last time.

![Craftbench window](docs/screenshot.png)

## Install

1. Download `craftbench.exe` from the [latest release](https://github.com/nullhex-io/craftbench/releases/latest).
2. Run it. Windows SmartScreen may warn about an unrecognised app the first time. Choose **More info**, then **Run anyway**.
3. Run Path of Exile 2 in **windowed** or **windowed fullscreen**, hover an item, and press **F6**.

There's no installer. Your item list (`bag.json`), price cache and a small capture log live in `%APPDATA%\craftbench`.

### Updating

Craftbench checks GitHub for a new release when it starts. If there is one, the header shows **Update**. Clicking it downloads the new version, checks its signature against the key built into the app, and restarts. An update that doesn't carry a valid signature is refused.

## How it stays within Grinding Gear Games' rules

GGG's rule for macros and third-party tools, in their [developer documentation](https://www.pathofexile.com/developer/docs), is one action that interacts with the game per key press, with no logic, timing or automation. GGG doesn't approve or certify individual tools, so use any third-party tool at your own risk. Craftbench is built to stay inside that rule:

- **One F6 press sends exactly one Ctrl+Alt+C** (the game's own "copy item" shortcut), then reads the clipboard once. Nothing repeats, loops or runs on a timer.
- **No game memory, files or network traffic** are read or changed.
- **No automated crafting or trading.** Craftbench only shows information. You use every orb and make every trade yourself.

## What it connects to

| Service | What for | When |
|---|---|---|
| `pathofexile.com/api/trade2` | Price checks, currency prices | On capture (only `CHECK` and `KEEP` items) or when you press Check price |
| `poe.ninja` | Unique item value snapshot | At start if older than 12 hours, then every 12 hours |
| `api.github.com` | Checking for a new release | At start |

Requests identify as `craftbench/<version> (+https://github.com/nullhex-io/craftbench)`. Craftbench doesn't sign in to anything and sends no item data anywhere except the trade search itself. The trade site's rate limits apply per IP address and are shared with your browser, so Craftbench waits rather than going over them.

## Data

- **Mods and tiers:** [poe2db.tw](https://poe2db.tw) (CC BY-NC-SA 3.0).
- **Spawn weights:** Prohibited Library (recombinator research), used with permission. They are community estimates, not game data, and were measured before 1.0 (the recombinator is not in 1.0), so some may have changed. Treat odds as a good guide, not a guarantee.
  - Jewels, charms and tablets have no weights, and neither do desecrated mods or Grasping Mail. A few weapon mods are also missing. Where too many of the possible mods are unweighted, Craftbench says "odds unknown" instead of guessing. Otherwise it marks the number "(some weights unknown)".
  - Claws, daggers, flails, and one and two hand axes and swords borrow the weights of other weapons for the few mods that have none, and say so.
- **Item bases and stat ids:** the official trade API's data endpoints.
- **Unique tiers:** [NeverSink's loot filter](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2).
- **Chance targets:** [Maxroll](https://maxroll.gg/poe2/meta/best-unique-items-to-chance) and [poe2tools](https://poe2tools.net/en/orb-of-chance/) lists, checked for the 1.0 patch.

`data/` is regenerated with the scripts in `tools/` after each patch.

## Build from source

You need Rust 1.85 or newer.

```sh
cargo build --release
```

To cross-compile on Linux, install mingw-w64 and the `x86_64-pc-windows-gnu` target, then run `cargo build --release --target x86_64-pc-windows-gnu`. Tests run with `cargo test`.

## Credits

- Item text test fixtures come from [Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2) (MIT).
- [JetBrains Mono](https://www.jetbrains.com/lp/mono/) font (SIL OFL 1.1).
- poe2db, poe.ninja, NeverSink, Maxroll, poe2tools and the Prohibited Library for the data and research this builds on.

## Licence

The code is MIT licensed (see [LICENSE](LICENSE)). The mods, tiers and essences derived from poe2db in `data/` are CC BY-NC-SA 3.0 (see [DATA-LICENSE.md](DATA-LICENSE.md)). The spawn weights are the Prohibited Library's, used with permission, and are not relicensed by this project.

Craftbench is a fan-made tool. It isn't affiliated with or endorsed by Grinding Gear Games. Path of Exile is a trademark of Grinding Gear Games.
