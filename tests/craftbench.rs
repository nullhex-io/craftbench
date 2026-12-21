use craftbench::advice::{advise, Engine, Verdict};
use craftbench::bag::{self, Bag, Entry};
use craftbench::item::{parse, Kind, Rarity, Side};

fn fx(name: &str) -> String {
    std::fs::read_to_string(format!("tests/fixtures/{name}.txt")).unwrap()
}

#[test]
fn parses_equippable_fixtures() {
    use Rarity::*;
    // (fixture, rarity, item level, prefixes, suffixes, corrupted, fractured), expectations from the EE2 fixtures.
    // NormalShield: EE2 expects ilvl 82 but its own text says 54; the text wins.
    let cases = [
        ("NormalItem", Normal, 81, 0, 0, false, false),
        ("MagicItem", Magic, 32, 1, 1, false, false),
        ("RareItem", Rare, 80, 3, 1, false, false),
        ("UniqueItem", Unique, 81, 0, 0, false, false),
        ("RareWithImplicit", Rare, 79, 1, 3, false, false),
        ("HighDamageRareItem", Rare, 82, 3, 3, false, true),
        ("ArmourHighValueRareItem", Rare, 80, 3, 3, false, false),
        ("WandRareItem", Rare, 82, 2, 2, false, false),
        ("NormalShield", Normal, 54, 0, 0, false, false),
        ("TwoImplicitItem", Rare, 80, 2, 3, false, false),
        ("FracturedItem", Rare, 81, 3, 3, false, true),
        ("FracturedItemNoModMarked", Rare, 81, 3, 3, false, true),
        ("RequiresOneAttribute", Rare, 68, 0, 0, false, false),
        ("NewExplicitTypeDefinitions", Rare, 81, 3, 3, false, true),
        ("ItemAllTheModifierTypes", Rare, 80, 3, 3, true, true),
        ("SpectreIncSpirit", Rare, 79, 3, 3, false, false),
        ("UnidentifiedBase", Rare, 69, 0, 0, false, false),
        ("UnidentifiedTier", Magic, 54, 0, 0, false, false),
        ("CharmQuality", Magic, 80, 1, 1, false, false),
        ("BowThreeAugments", Rare, 80, 3, 3, true, false),
        ("HeartOfTheWell", Unique, 73, 2, 3, false, false),
        ("HighCritWeapon", Magic, 81, 1, 1, false, false),
        ("BloodMagicHelmet", Unique, 82, 0, 0, false, false),
        ("Mageblood", Unique, 81, 0, 0, false, false),
    ];
    let e = Engine::load();
    for (name, rarity, ilvl, p, s, corrupted, fractured) in cases {
        let it = parse(&fx(name)).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!((it.rarity, it.item_level, it.prefixes(), it.suffixes()), (rarity, ilvl, p, s), "{name}");
        assert_eq!((it.corrupted, it.fractured), (corrupted, fractured), "{name}");
        advise(&e, &it); // must not panic
    }
    let it = parse(&fx("NewExplicitTypeDefinitions")).unwrap();
    assert!(it.mods.iter().any(|m| m.kind == craftbench::item::Kind::Desecrated && m.side == Side::Suffix));
    assert!(parse(&fx("HeartOfTheWell")).unwrap().mods.iter().all(|m| m.unrevealed));
    // Non-gear and non-item text do not crash.
    assert!(parse(&fx("UncutSkillGem")).is_ok() && parse(&fx("RareMap")).is_ok());
    assert!(parse("hello world").is_err());
    // Plain Ctrl+C (no advanced headers): mods kept, tiers unknown.
    let plain: String = fx("RareItem").lines().filter(|l| !l.starts_with("{ ")).map(|l| format!("{l}\n")).collect();
    let it = parse(&plain).unwrap();
    assert!(!it.advanced && it.mods.len() == 5 && it.mods.iter().all(|m| m.side == Side::Unknown));
    assert_eq!(advise(&e, &it).verdict, Verdict::Check);
    // Line suffixes in either order.
    let it = parse(&plain.replace("Adds 5(1-5) to 82(62-89) Lightning Damage", "Adds 5(1-5) to 82(62-89) Lightning Damage (crafted) (fractured)")).unwrap();
    assert!(it.mods[0].fractured && it.mods[0].kind == Kind::Crafted);
    // Plain copy: an implicit line with " — Unscalable Value" is still an implicit.
    let plain = fx("RareWithImplicit")
        .lines()
        .filter(|l| !l.starts_with("{ "))
        .map(|l| if l.contains("Elemental Resistances") { "+8% to all Elemental Resistances (implicit) — Unscalable Value\n".to_string() } else { format!("{l}\n") })
        .collect::<String>();
    let it = parse(&plain).unwrap();
    // 5 lines: the hybrid mod is two lines in a plain copy.
    assert_eq!((it.implicits.len(), it.mods.len()), (1, 5));
}

/// The ring with T1 strength and T1 cold resistance: 2 good mods, 2 open prefixes.
fn crafting_ring() -> String {
    fx("RareWithImplicit")
        .replace("\"of the Wrestler\" (Tier: 7)", "\"of the Wrestler\" (Tier: 1)")
        .replace("+12(9-12) to Strength", "+33(31-33) to Strength")
        .replace("\"of the Penguin\" (Tier: 7)", "\"of the Penguin\" (Tier: 1)")
        .replace("+15(11-15)% to Cold Resistance", "+45(41-45)% to Cold Resistance")
}

#[test]
fn crafted_fractured_header_in_any_order() {
    let e = Engine::load();
    for q in ["Crafted Fractured", "Fractured Crafted"] {
        let t = fx("TwoImplicitItem").replace("{ Prefix Modifier \"Fecund\"", &format!("{{ {q} Prefix Modifier \"Fecund\""));
        let it = parse(&t).unwrap();
        let m = &it.mods[1];
        assert_eq!((m.side, m.kind, m.fractured), (Side::Prefix, Kind::Crafted, true), "{q}");
        assert!(!advise(&e, &it).steps.iter().any(|s| s.title.contains("Fracturing")), "{q}");
    }
}

#[test]
fn whittling_target_unknown_or_tied() {
    let e = Engine::load();
    let t = fx("TwoImplicitItem").replace("+94(73-97) to Stun Threshold", "+94(73-97) to Nonsense Rating");
    let a = advise(&e, &parse(&t).unwrap());
    // Unknown levels: no Whittling row, and a note that the app can't tell what it removes.
    let w = a.steps.iter().find(|s| s.title.contains("Chaos Orb")).expect("chaos step");
    assert!(w.notes.iter().any(|n| n.contains("can't tell which mod Whittling removes")), "{:?}", w.notes);
    assert!(!w.options.iter().any(|o| o.name.contains("Whittling")) && !w.title.contains("Whittling"), "{w:?}");
}

/// Every fixture's cards: short factual text, and removal cards state the computed keeper risk.
#[test]
fn cards_are_short_and_state_removal_risks() {
    let e = Engine::load();
    let mut texts: Vec<String> = std::fs::read_dir("tests/fixtures")
        .unwrap()
        .map(|d| d.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    texts.push(crafting_ring());
    let mut seen = 0;
    for t in texts {
        let a = advise(&e, &parse(&t).unwrap());
        for s in &a.steps {
            let mut texts = [&s.effect, &s.risk].into_iter().chain(&s.notes);
            assert!(texts.all(|t| !t.contains("go to step") && !t.contains("price check")), "{s:?}");
            assert!(s.effect.chars().count() <= 100 && s.risk.chars().count() <= 70, "{s:?}");
            assert!(s.notes.len() <= 2 && s.notes.iter().all(|n| n.chars().count() <= 120), "{:?}", s.notes);
            if s.title.contains("Chaos Orb") || s.title.contains("Orb of Annulment") {
                let hit = s.options.iter().find(|o| o.picked).and_then(|o| o.chance).unwrap();
                let want = if hit < 1.0 { format!("{:.0}% removes a keeper", (1.0 - hit) * 100.0) } else { String::new() };
                assert_eq!(s.risk, want, "{}", s.title);
                seen += 1;
            }
        }
    }
    assert!(seen > 0);
}

#[test]
fn essence_definition_only_for_crafted_mods() {
    let e = Engine::load();
    // Wand: the normal and essence "+2 to Level of all Spell Skills" ladders tie on this roll.
    for (head, kind) in [("Prefix Modifier", 'n'), ("Crafted Prefix Modifier", 'e')] {
        let t = format!("Item Class: Wands\nRarity: Rare\nX\nAttuned Wand\n--------\nItem Level: 80\n--------\n{{ {head} \"X\" }}\n+2 to Level of all Spell Skills\n");
        let it = parse(&t).unwrap();
        let m = e.data.match_mod(Some("Wands"), &it.mods[0]).unwrap();
        assert_eq!(e.data.mods[m.mod_idx].k, kind, "{head}");
    }
}

#[test]
fn ring_plan_offers_exalt_with_sinistral_odds() {
    let e = Engine::load();
    let it = parse(&fx("RareWithImplicit")).unwrap();
    assert_eq!((it.open_prefixes(), it.open_suffixes()), (2, 0));
    let a = advise(&e, &it);
    let step = a.steps.iter().find(|s| s.title.contains("Exalted Orb")).expect("exalt step");
    assert!(step.effect.contains("prefix"), "{}", step.effect);
    // Plain, Greater and Perfect are compared by price per good mod, and all are shown.
    let rows: Vec<&str> = step.options.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(rows, ["Exalted Orb", "Greater Exalted Orb", "Perfect Exalted Orb"]);
    assert_eq!(step.options.iter().filter(|o| o.picked).count(), 1);
    let p = step.p.expect("computed odds");
    assert!(p > 0.0 && p < 1.0, "{p}");
}

#[test]
fn recapture_with_extra_mod_updates_entry() {
    let e = Engine::load();
    let raw = fx("RareWithImplicit");
    let old = parse(&raw).unwrap();
    let old_base = advise(&e, &old).base;
    let crafted = raw.replace(
        "+143(124-151) to Evasion Rating\n",
        "+143(124-151) to Evasion Rating\n{ Prefix Modifier \"Hale\" (Tier: 7) — Life }\n+15(10-19) to maximum Life\n",
    );
    let new = parse(&crafted).unwrap();
    let a = advise(&e, &new);
    assert_eq!(bag::update_target(&[(old.clone(), old_base)], Some(0), &new, &a.base), Some(0));
    let change = bag::diff(&old, &new);
    assert_eq!(change, vec!["added prefix +15 to maximum Life (T7)".to_string()]);
    assert_eq!(new.open_prefixes(), 1);
    // A plain Ctrl+C copy then the advanced copy of the same item: no changes.
    let plain: String = raw
        .lines()
        .filter(|l| !l.starts_with("{ "))
        .map(|l| if l.contains("Elemental Resistances") { format!("{l} (implicit)\n") } else { format!("{l}\n") })
        .collect();
    assert_eq!(bag::diff(&parse(&plain).unwrap(), &old), Vec::<String>::new());
    // Fracturing alone is reported.
    let fractured = parse(&raw.replace("{ Prefix Modifier \"Vaporous\"", "{ Fractured Prefix Modifier \"Vaporous\"")).unwrap();
    assert_eq!(bag::diff(&old, &fractured), vec!["now fractured: prefix +143 to Evasion Rating (T3)".to_string()]);
    // An implicit change is reported (it is part of the price search).
    let implicit = parse(&raw.replace("+8(7-10)% to all Elemental Resistances", "+10(7-10)% to all Elemental Resistances")).unwrap();
    assert_eq!(bag::diff(&old, &implicit), vec!["implicit now +10% to all Elemental Resistances".to_string()]);
}

#[test]
fn bag_round_trip() {
    let dir = std::env::temp_dir().join(format!("craftbench-test-{}", std::process::id()));
    let path = dir.join("bag.json");
    let bag = Bag { items: vec![Entry { raw: fx("RareItem"), change: vec!["added suffix x".into()],
            price: Some(craftbench::price::PriceResult {
                total: 7,
                listings: vec![craftbench::price::Listing { amount: 2.5, currency: "divine".into() }],
                relaxed: true,
                note: None,
                checked: 1,
                kind: craftbench::price::SearchKind::Base,
            }),
            captured_at: 1_700_000_000,
        }],
        auto_price_off: true,
    };
    bag.save(&path).unwrap();
    assert_eq!(Bag::load(&path), Ok(bag));
    // Bag files from before captured_at still load; their entries count as captured now.
    std::fs::write(&path, r#"{"items":[{"raw":"x"}]}"#).unwrap();
    assert!(Bag::load(&path).unwrap().items[0].captured_at >= craftbench::price::now() - 60);
    // An unreadable bag is moved aside, not overwritten later.
    std::fs::write(&path, "{ not json").unwrap();
    assert!(Bag::load(&path).is_err());
    assert!(dir.join("bag.json.bad").exists() && !path.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn magic_and_regal_rules() {
    let e = Engine::load();
    // A magic item with a keeper is a BASE even below the item-level gate.
    let a = advise(&e, &parse(&fx("HighCritWeapon")).unwrap());
    assert_eq!(a.verdict, Verdict::Base);
    // The card is titled by the cheapest Regal per good mod; the others are table rows.
    let t = "Item Class: Quivers\nRarity: Normal\nFire Quiver\n--------\nItem Level: 82\n";
    let a = advise(&e, &parse(t).unwrap());
    let regal = a.steps.iter().find(|s| s.title.contains("Regal")).expect("regal step");
    assert_eq!(regal.title, "Regal Orb");
    assert!(regal.options.iter().any(|o| o.name == "Greater Regal Orb" && !o.picked), "{:?}", regal.options);
    // The Normal base also gets an Orb of Alchemy card after the Transmute route.
    assert!(a.steps.iter().position(|s| s.title == "Orb of Alchemy") > a.steps.iter().position(|s| s.title == "Regal Orb"));
}

#[test]
fn trade_keeps_disabled_junk_apart_from_good_filter() {
    let e = Engine::load();
    let it = parse(&fx("HighDamageRareItem")).unwrap();
    let a = advise(&e, &it);
    // Only the 173% physical mod is good; the hybrid 78% physical mod is junk here.
    let good: Vec<bool> = (0..it.mods.len()).map(|i| i == 0).collect();
    let url = craftbench::trade::search_url(&it, &a.base, &e.trade, &good);
    let q = url.split("?q=").nth(1).unwrap();
    let bytes = q.as_bytes();
    let mut dec = vec![];
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            dec.push(u8::from_str_radix(&q[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            dec.push(bytes[i]);
            i += 1;
        }
    }
    let v: serde_json::Value = serde_json::from_slice(&dec).unwrap();
    assert_eq!(v["query"]["status"]["option"], "available");
    let phys: Vec<_> = v["query"]["stats"][0]["filters"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["id"] == "explicit.stat_1509134228")
        .map(|f| (f["disabled"].as_bool().unwrap(), f["value"]["min"].as_f64().unwrap()))
        .collect();
    assert_eq!(phys, vec![(false, 155.0), (true, 70.0)]);
}

#[test]
fn amulet_query_includes_implicit_spirit() {
    let e = Engine::load();
    let it = parse(&fx("DragonBeads")).unwrap();
    let a = advise(&e, &it);
    let good: Vec<bool> = a.mods.iter().map(|m| m.good.is_some()).collect();
    let q = craftbench::trade::query(&it, &a.base, &e.trade, &good, false);
    let filters = q["query"]["stats"][0]["filters"].as_array().unwrap();
    let spirit = filters.iter().find(|f| f["id"] == "implicit.stat_3981240776").expect("implicit spirit filter");
    assert_eq!((spirit["disabled"].as_bool(), spirit["value"]["min"].as_f64()), (Some(false), Some(10.0)));
    // Small integer rolls stay exact: +3 Melee is min 3, not 2.
    let melee = filters.iter().find(|f| f["id"] == "explicit.stat_9187492").expect("melee filter");
    assert_eq!(melee["value"]["min"].as_f64(), Some(3.0));
    // Relaxed: 75% minimums and no disabled filters.
    let r = craftbench::trade::query(&it, &a.base, &e.trade, &good, true);
    let rf = r["query"]["stats"][0]["filters"].as_array().unwrap();
    assert!(rf.iter().all(|f| f["disabled"] == false) && rf.len() < filters.len());
}

#[test]
fn canned_trade_replies_give_median_prices() {
    use craftbench::price;
    let e = Engine::load();
    let fetch = serde_json::json!({ "result": [
        { "listing": { "price": { "type": "~price", "amount": 1, "currency": "divine" } } },
        { "listing": { "price": { "type": "~price", "amount": 300, "currency": "exalted" } } },
        { "listing": { "price": { "type": "~price", "amount": 2, "currency": "divine" } } },
        null,
        { "listing": { "price": { "type": "~price", "amount": 4, "currency": "divine" } } },
        { "listing": { "price": { "type": "~price", "amount": 5, "currency": "divine" } } },
        { "listing": { "price": { "type": "~price", "amount": 9, "currency": "divine" } } },
    ]});
    let listings = price::parse_fetch(&fetch);
    assert_eq!(listings.len(), 6);
    // Cheapest 5 in divines: 1, ~1.17, 2, 4, 5.
    assert_eq!(price::median_div(&listings, &e.prices), Some(2.0));
    // Exchange: 4 cheapest of 3, 3, 3, 4, ... divine; the 99999 exalted listing is ignored.
    let ex: serde_json::Value = serde_json::from_str(&std::fs::read_to_string("tests/fixtures/exchange_whittling.json").unwrap()).unwrap();
    let rate = |c: &str| match c {
        "divine" => Some(1.0),
        "exalted" => Some(0.004),
        _ => None,
    };
    assert_eq!(price::exchange_median(&ex, &rate, 5555.0 * 0.004), Some(3.0));
    // Zero amounts are skipped, so they cannot become the "cheapest" (or an infinite rate).
    let zero = serde_json::json!({ "result": {
        "a": { "listing": { "offers": [{ "exchange": { "currency": "exalted", "amount": 0 }, "item": { "amount": 1 } }] } },
        "b": { "listing": { "offers": [{ "exchange": { "currency": "exalted", "amount": 250 }, "item": { "amount": 1 } }] } },
    }});
    assert_eq!(price::exchange_median(&zero, &|c| (c == "exalted").then_some(1.0), 5555.0), Some(250.0));
}

#[test]
fn one_fake_cheap_exchange_listing_does_not_set_the_price() {
    // Divine Orb bought with exalted, live 21 Dec 2026: the "1 ex" listing used to win.
    let ex = [1, 250, 250, 288, 289, 300, 300, 300, 304, 310, 310, 320, 330, 335, 350, 500, 5555, 5555, 5555, 9999, 100000];
    let result: Vec<_> = ex
        .iter()
        .map(|a| serde_json::json!({ "listing": { "offers": [{ "exchange": { "currency": "exalted", "amount": a }, "item": { "amount": 1 } }] } }))
        .collect();
    let v = serde_json::json!({ "result": result });
    assert_eq!(craftbench::price::exchange_median(&v, &|c| (c == "exalted").then_some(1.0), 5555.0), Some(269.0));
    // Chaos Orb, same day: most listings are "1 divine or more for 1 chaos" placeholders
    // above the real sellers (15 to 29 ex, or 1 divine for 12). 1.6.0 took their median.
    let listing = |pay: f64, cur: &str, items: f64| serde_json::json!({ "listing": { "offers": [{ "exchange": { "currency": cur, "amount": pay }, "item": { "amount": items } }] } });
    let mut chaos: Vec<_> = [15.0, 15.0, 15.0, 15.0, 16.0, 16.0, 17.0, 18.0, 20.0, 20.0, 29.0, 500.0].iter().map(|&a| listing(a, "exalted", 1.0)).collect();
    chaos.extend((0..5).map(|_| listing(1.0, "divine", 12.0)));
    chaos.extend([1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 6.0, 9.0, 10.0, 10.0, 10.0, 34.0, 38.0, 99.0, 99.0, 500.0, 999.0].iter().map(|&a| listing(a, "divine", 1.0)));
    let in_ex = |c: &str| match c {
        "exalted" => Some(1.0),
        "divine" => Some(285.0),
        _ => None,
    };
    assert_eq!(craftbench::price::exchange_median(&serde_json::json!({ "result": chaos }), &in_ex, 5555.0), Some(15.0));
    // Omen of Whittling, same day, in divines: one fake at 0.1 and two at 1 below the real 3.
    let omen: Vec<_> = [0.105, 1.0, 1.0, 3.0, 3.0, 3.0, 3.0, 3.0, 4.5, 5.0, 5.0, 100.0, 100.0, 1000.0].iter().map(|&a| listing(a, "divine", 1.0)).collect();
    assert_eq!(craftbench::price::exchange_median(&serde_json::json!({ "result": omen }), &|c| (c == "divine").then_some(1.0), 19.5), Some(3.0));
}

#[test]
fn unique_not_on_ninja_uses_tier() {
    let mut e = Engine::load();
    let it = parse(&fx("UniqueItem")).unwrap();
    assert_eq!(it.name, "The Eternal Spark");
    let none = craftbench::price::PriceResult { total: 0, listings: vec![], relaxed: false, note: None, checked: 0, kind: Default::default() };
    // Not on poe.ninja (empty here): NeverSink's tier for the base decides; uniques are never auto-priced.
    e.tiers = serde_json::from_str(r#"{"version": "t", "checked": "t", "tiers": {"Crystal Focus": "t1"}}"#).unwrap();
    let mut a = advise(&e, &it);
    assert_eq!(a.verdict, Verdict::Sell);
    assert!(!craftbench::advice::auto_price(&it, &a));
    // An identified unique with no live listings goes to CHECK, tier or not.
    craftbench::advice::apply_live(&mut a, &it, &none, &e.prices);
    assert_eq!(a.verdict, Verdict::Check);
    // Another base of the same unique (by name) inherits the tier.
    let other = parse(&fx("UniqueItem").replace("\nCrystal Focus\n", "\nRunemastered Crystal Focus\n")).unwrap();
    assert_eq!(advise(&e, &other).verdict, Verdict::Sell);
    // Unidentified (the name line is the base type): never auto-priced, searched by base only,
    // and an empty result keeps the tier verdict.
    let unid = craftbench::item::Item { unidentified: true, name: "Crystal Focus".into(), ..it.clone() };
    let mut a = advise(&e, &unid);
    assert!(!craftbench::advice::auto_price(&unid, &a));
    assert!(craftbench::trade::query(&unid, &a.base, &e.trade, &[], false)["query"].get("name").is_none());
    craftbench::advice::apply_live(&mut a, &unid, &none, &e.prices);
    assert_eq!(a.verdict, Verdict::Sell);
    // A Runemastered base takes the plain base's tier even without the unique's name.
    let rune = craftbench::item::Item { base: "Runemastered Crystal Focus".into(), name: "Runemastered Crystal Focus".into(), ..unid.clone() };
    assert_eq!(advise(&e, &rune).verdict, Verdict::Sell);
    e.tiers = serde_json::from_str(r#"{"version": "t", "checked": "t", "tiers": {}}"#).unwrap();
    assert_eq!(advise(&e, &it).verdict, Verdict::Salvage);
}

#[test]
fn duplicate_stats_sum_before_flooring() {
    let e = Engine::load();
    // 173% and 77% increased Physical Damage: floor(250 x 0.9) = 225, not 155 + 69 = 224.
    let it = parse(&fx("HighDamageRareItem").replace("78(75-79)% increased Physical Damage", "77(75-79)% increased Physical Damage")).unwrap();
    let a = advise(&e, &it);
    let q = craftbench::trade::query(&it, &a.base, &e.trade, &[], false);
    let phys: Vec<_> = q["query"]["stats"][0]["filters"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["id"] == "explicit.stat_1509134228")
        .map(|f| f["value"]["min"].as_f64().unwrap())
        .collect();
    assert_eq!(phys, vec![225.0]);
}

#[test]
fn auto_price_only_for_check_and_craft() {
    let all = [Verdict::Keep, Verdict::Check, Verdict::Base, Verdict::Salvage, Verdict::Sell, Verdict::Chance];
    let allowed: Vec<_> = all.into_iter().filter(|v| v.auto_price()).collect();
    assert_eq!(allowed, vec![Verdict::Keep, Verdict::Check]);
}

#[test]
fn chance_base_and_omen_rule() {
    let mut e = Engine::load();
    e.chance = serde_json::from_str(
        r#"{"source": "t", "checked": "t", "bases": {"Heavy Belt": {"targets": [{"unique": "Headhunter", "note": "jackpot"}]}}}"#,
    )
    .unwrap();
    let it = parse("Item Class: Belts\nRarity: Normal\nHeavy Belt\n--------\nItem Level: 80\n").unwrap();
    let a = advise(&e, &it);
    assert_eq!(a.verdict, Verdict::Chance, "{}", a.reason);
    assert!(a.reason.contains("Heavy Belt can become Headhunter (jackpot)"), "{}", a.reason);
    // Omen at 0.5 div; Check price on the white base feeds the omen line.
    e.prices.live.insert("Omen of Chance".into(), craftbench::data::Live { div: 0.5, at: craftbench::price::now() });
    let omen = |base_div: f64| {
        let listing = craftbench::price::Listing { amount: base_div, currency: "divine".into() };
        let r = craftbench::price::PriceResult { total: 5, listings: vec![listing; 5], relaxed: false, note: None, checked: 0, kind: craftbench::price::SearchKind::Base };
        let mut a = advise(&e, &it);
        craftbench::advice::apply_live(&mut a, &it, &r, &e.prices);
        a.steps.iter().find(|s| s.title == "Omen of Chance").unwrap().notes[0].clone()
    };
    assert_eq!(omen(0.1), "A new Heavy Belt costs ~26 ex, less than the omen.");
    assert_eq!(omen(2.0), "A new Heavy Belt costs ~2.0 div, more than the omen.");
    // An empty base search says so; an item-kind result never feeds the omen rule.
    let mut a = advise(&e, &it);
    let empty = craftbench::price::PriceResult { total: 0, listings: vec![], relaxed: false, note: None, checked: 0, kind: craftbench::price::SearchKind::Base };
    craftbench::advice::apply_live(&mut a, &it, &empty, &e.prices);
    let line = |a: &craftbench::advice::Advice| a.steps.iter().find(|s| s.title == "Omen of Chance").unwrap().notes[0].clone();
    assert!(line(&a).contains("No white Heavy Belt listed in divine/exalted/chaos"), "{}", line(&a));
    let mut a = advise(&e, &it);
    let item_kind = craftbench::price::PriceResult { kind: craftbench::price::SearchKind::Item, ..empty };
    craftbench::advice::apply_live(&mut a, &it, &item_kind, &e.prices);
    assert!(line(&a).contains("not known until Check price runs"), "{}", line(&a));
}

#[test]
fn bag_updates_only_the_same_item() {
    let e = Engine::load();
    let raw = fx("RareWithImplicit");
    let old = parse(&raw).unwrap();
    let base = advise(&e, &old).base;
    let target = |new: &craftbench::item::Item| bag::update_target(&[(old.clone(), base.clone())], Some(0), new, &base);
    // Another rare of the same base and item level, no shared mods: a new entry.
    let other = raw
        .replace("Rune Loop", "Doom Coil")
        .replace("{ Prefix Modifier \"Vaporous\" (Tier: 3) — Defences }\n+143(124-151) to Evasion Rating\n", "{ Prefix Modifier \"Hale\" (Tier: 7) — Life }\n+15(10-19) to maximum Life\n")
        .replace("+12(9-12) to Strength", "+12(9-12) to Dexterity")
        .replace("8(8-12)% increased Mana Regeneration Rate\n5% increased Light Radius\n", "")
        .replace("{ Suffix Modifier \"of Warmth\" (Tier: 3) — Mana }\n", "")
        .replace("Cold Resistance", "Fire Resistance");
    assert_eq!(target(&parse(&other).unwrap()), None);
    // Unidentified items show no "Requires: Level" (real format).
    let unid = parse("Item Class: Rings\nRarity: Rare\nPrismatic Ring\n--------\nItem Level: 79\n--------\nUnidentified\n").unwrap();
    assert_eq!(unid.required_level, None);
    let up = |old: &craftbench::item::Item, new: &craftbench::item::Item| bag::update_target(&[(old.clone(), base.clone())], Some(0), new, &base);
    // Identifying the selected unidentified item updates it in place (whatever the level).
    assert_eq!(up(&unid, &old), Some(0));
    // Two unidentified rings never match: the second is a new entry.
    assert_eq!(up(&unid, &unid.clone()), None);
    // A chanced white base that became a unique: updated in place.
    let white = parse("Item Class: Rings\nRarity: Normal\nPrismatic Ring\n--------\nItem Level: 79\n").unwrap();
    let unique = craftbench::item::Item { rarity: craftbench::item::Rarity::Unique, name: "Some Unique".into(), ..white.clone() };
    assert_eq!(up(&white, &unique), Some(0));
    // Renamed so only the mod rule applies: an exalt keeps 3 of 3, a chaos 2 of 3.
    let three = raw.replace("{ Suffix Modifier \"of the Penguin\" (Tier: 7) — Elemental, Cold, Resistance }\n+15(11-15)% to Cold Resistance\n", "");
    let renamed = |t: &str| parse(&t.replace("Rune Loop", "Doom Coil")).unwrap();
    assert_eq!(up(&parse(&three).unwrap(), &renamed(&raw)), Some(0));
    let chaos = three.replace("+12(9-12) to Strength", "+12(9-12) to Dexterity");
    assert_eq!(up(&parse(&three).unwrap(), &renamed(&chaos)), Some(0));
}

fn ninja_fixture() -> craftbench::data::Ninja {
    let (lines, ex_per_div) = craftbench::data::Ninja::parse(&std::fs::read_to_string("tests/fixtures/ninja_accessories.json").unwrap()).unwrap();
    let n = craftbench::data::Ninja { fetched: craftbench::price::now() - 3 * 3600, types: Default::default(), ex_per_div: ex_per_div.unwrap(), lines };
    let types = vec![("UniqueAccessories".to_string(), Ok((n.lines.clone(), Some(n.ex_per_div))))];
    n.merge(types, n.fetched).0
}

#[test]
fn ninja_overview_parses_and_matches() {
    let n = ninja_fixture();
    assert_eq!((n.lines.len(), n.ex_per_div), (6, 274.1));
    // Name and base first, then name only.
    assert_eq!(n.find("Waistgate", "Heavy Belt", false).unwrap().value, 0.0073);
    assert_eq!(n.find("Waistgate", "Runemastered Heavy Belt", false).unwrap().value, 1.0);
    assert_eq!(n.find("Mageblood", "Some Other Belt", false).unwrap().value, 404.0);
    // Name only: the line with the most listings (Heavy Belt 2353, not Runemastered 13).
    assert_eq!(n.find("Waistgate", "Some Other Belt", false).unwrap().value, 0.0073);
    // A refresh where one type fails keeps that type's cached lines and updates the others.
    let line = |name: &str| craftbench::data::NinjaLine { name: name.into(), base_type: "Spear".into(), value: 2.0, listings: 9, corrupted: false, ninja_type: String::new() };
    let (old, _) = n.merge(vec![("UniqueWeapons".to_string(), Ok((vec![line("Old Spear")], None)))], 1);
    let old = craftbench::data::Ninja { lines: [old.lines, n.lines.clone()].concat(), ..old };
    let results = vec![("UniqueAccessories".to_string(), Err("timeout".to_string())), ("UniqueWeapons".to_string(), Ok((vec![line("New Spear")], Some(280.0))))];
    let (merged, updated) = old.merge(results, 2);
    assert_eq!((updated, merged.ex_per_div, merged.lines.len()), (1, 280.0, 7));
    assert!(merged.find("New Spear", "Spear", false).is_some() && merged.find("Old Spear", "Spear", false).is_none());
    // An empty reply counts as a failed type: its cached lines stay.
    let empty = craftbench::data::Ninja::parse(r#"{"core":{"rates":{"exalted":270.0}},"lines":[]}"#);
    assert!(empty.is_err());
    let (kept, updated) = merged.merge(vec![("UniqueAccessories".to_string(), empty)], 3);
    assert_eq!((updated, kept.lines.len(), kept.type_time("UniqueAccessories")), (0, 6, n.fetched));
    assert!(n.find("Not A Unique", "Utility Belt", false).is_none());
}

#[test]
fn ninja_decides_unique_verdicts() {
    let mut e = Engine::load();
    e.ninja = ninja_fixture();
    let unique = |name: &str, base: &str| parse(&format!("Item Class: Amulets\nRarity: Unique\n{name}\n{base}\n--------\nItem Level: 80\n")).unwrap();
    let a = advise(&e, &unique("Mageblood", "Utility Belt"));
    assert_eq!(a.verdict, Verdict::Sell);
    assert!(a.reason.starts_with("Expensive: ~404.0 div on poe.ninja (fetched "), "{}", a.reason);
    let yoke = unique("Yoke of Suffering", "Bloodstone Amulet");
    let a = advise(&e, &yoke);
    assert_eq!(a.verdict, Verdict::Salvage);
    assert_eq!(a.reason, "Cheap: ~222 ex on poe.ninja: vendor or disenchant.");
    e.ninja.lines.iter_mut().filter(|l| l.name == "Yoke of Suffering").for_each(|l| l.listings = 3);
    let a = advise(&e, &yoke);
    assert_eq!(a.verdict, Verdict::Check);
    assert!(a.reason.starts_with("Few listings on poe.ninja"), "{}", a.reason);
}

#[test]
fn borrowed_odds_name_their_source_and_unweighted_classes_say_unknown() {
    // One Hand Axes borrow a few weights from maces, spears and bows: every percentage
    // must name them, including the 0% "Skip" step (ilvl 10: no good suffix can roll yet).
    let e = Engine::load();
    let item = |class: &str, base: &str, ilvl: u32, mods: &str| {
        let t = format!("Item Class: {class}\nRarity: Rare\nX\n{base}\n--------\nItem Level: {ilvl}\n--------\n{mods}");
        advise(&e, &parse(&t).unwrap())
    };
    let full = "{ Prefix Modifier \"Heavy\" }\n+80(75-79)% increased Physical Damage\n{ Prefix Modifier \"Glinting\" }\nAdds 20(18-22) to 30(28-34) Physical Damage\n{ Prefix Modifier \"Tempered\" }\nAdds 3(2-4) to 6(5-7) Physical Damage\n";
    let mut zero = false;
    for ilvl in [82, 10] {
        let a = item("One Hand Axes", "Dull Hatchet", ilvl, full);
        let pct: Vec<_> = a.steps.iter().filter(|s| s.odds.contains("% good") || s.notes.iter().any(|n| n.contains("Under 2%"))).collect();
        assert!(!pct.is_empty(), "ilvl {ilvl}");
        for s in pct {
            assert!(s.caveat.contains("estimated from One Hand Maces, Spears and Bows"), "{s:?}");
            zero |= s.odds.starts_with("0% good");
        }
    }
    assert!(zero);
    // Grasping Mail has no weights at all, so no %.
    let open = "{ Prefix Modifier \"Hale\" }\n+150(150-174) to maximum Life\n{ Suffix Modifier \"of the Kiln\" }\n+40(36-40)% to Fire Resistance\n";
    let a = item("Body Armours", "Grasping Mail", 82, open);
    let ex = a.steps.iter().find(|s| s.title.contains("Exalted Orb")).unwrap();
    assert_eq!((ex.odds.as_str(), ex.p), ("odds unknown: too many unweighted mods", None));
}

#[test]
fn update_version_compare() {
    use craftbench::update::newer;
    assert!(newer("v1.5.2", "1.5.1") && newer("v1.10.0", "1.9.9") && newer("v2.0.0", "1.5.1"));
    assert!(!newer("v1.5.1", "1.5.1") && !newer("v1.4.9", "1.5.1"));
    assert!(!newer("1.6.0", "1.5.1") && !newer("v1.6.0-beta", "1.5.1") && !newer("v1.6", "1.5.1"));
}

#[test]
fn update_signature_checks() {
    use craftbench::update::verify;
    // Throwaway test key; only its public half is in the repo.
    let key = std::fs::read_to_string("tests/fixtures/update_test.pub").unwrap();
    let exe = std::fs::read("tests/fixtures/update_payload.bin").unwrap();
    let sig = std::fs::read_to_string("tests/fixtures/update_payload.bin.minisig").unwrap();
    assert_eq!(verify(key.trim(), &exe, &sig, "v9.9.9"), Ok(()));
    let mut tampered = exe.clone();
    tampered[0] ^= 1;
    assert!(verify(key.trim(), &tampered, &sig, "v9.9.9").unwrap_err().contains("does not match"));
    // The trusted comment names another release...
    assert!(verify(key.trim(), &exe, &sig, "v9.9.8").unwrap_err().contains("not \"craftbench v9.9.8\""));
    // ...and rewriting it to match fails the signature over the comment.
    let forged = sig.replace("craftbench v9.9.9", "craftbench v9.9.8");
    assert!(verify(key.trim(), &exe, &forged, "v9.9.8").unwrap_err().contains("does not match"));
    // The embedded release key decodes, and it is not the test key.
    assert!(verify(craftbench::update::PUBLIC_KEY, &exe, &sig, "v9.9.9").unwrap_err().contains("does not match"));
}

#[test]
fn rare_with_junk_gets_chaos_annulment_and_finishing_cards() {
    let e = Engine::load();
    let a = advise(&e, &parse(&fx("ArmourHighValueRareItem")).unwrap());
    assert_eq!(a.verdict, Verdict::Check);
    let titles: Vec<&str> = a.steps.iter().map(|s| s.title.as_str()).collect();
    let pos = |name: &str| titles.iter().position(|t| t.contains(name)).unwrap_or_else(|| panic!("{name} in {titles:?}"));
    // Junk removal (Chaos, then Annulment), then quality, Divine (rolls known) and Vaal last.
    assert!(pos("Chaos Orb") < pos("Orb of Annulment") && pos("Orb of Annulment") < pos("Divine Orb"));
    assert!(!titles.iter().any(|t| t.contains("Price check")));
    assert_eq!(titles.last(), Some(&"Vaal Orb"));
    for name in ["Chaos Orb", "Orb of Annulment"] {
        let s = &a.steps[pos(name)];
        assert!(!s.options.is_empty() && s.options.iter().all(|o| o.chance.is_some_and(|p| p > 0.0 && p <= 1.0)), "{:?}", s.options);
        assert_eq!(s.options.iter().filter(|o| o.picked).count(), 1);
        assert_eq!(s.title, s.options.iter().find(|o| o.picked).unwrap().name);
    }
    // At item level 35 or lower the Sanguar card still comes before the Vaal Orb.
    let low = advise(&e, &parse(&fx("ArmourHighValueRareItem").replace("Item Level: 80", "Item Level: 30")).unwrap());
    let low_titles: Vec<&str> = low.steps.iter().map(|s| s.title.as_str()).collect();
    assert!(low_titles.iter().any(|t| t.starts_with("Sanguar")), "{low_titles:?}");
    assert_eq!(low_titles.last(), Some(&"Vaal Orb"), "{low_titles:?}");
    // Armour under 20% quality gets Armourer's Scrap first.
    let it = parse(&fx("ArmourHighValueRareItem")).unwrap();
    assert_eq!(titles.contains(&"Armourer's Scrap"), it.quality < 20);
}

#[test]
fn magic_item_gets_annulment_and_alchemy_cards_and_defences_count_as_good() {
    let e = Engine::load();
    let a = advise(&e, &parse(&fx("MagicItem").replace("Item Level: 32", "Item Level: 82")).unwrap());
    assert_eq!(a.verdict, Verdict::Base);
    let titles: Vec<&str> = a.steps.iter().map(|s| s.title.as_str()).collect();
    assert!(titles.contains(&"Orb of Annulment") && titles.contains(&"Orb of Alchemy"), "{titles:?}");
    // Alchemy replaces the current mods, so its odds are those of the same base with no mods.
    let bare = fx("MagicItem").replace("Item Level: 32", "Item Level: 82").replace("Rarity: Magic", "Rarity: Normal").replace("Crackling Temple Maul of the Brute", "Temple Maul");
    let n = advise(&e, &parse(bare.split("{ Prefix").next().unwrap()).unwrap());
    let alch = |a: &craftbench::advice::Advice| a.steps.iter().find(|s| s.title == "Orb of Alchemy").unwrap().odds.clone();
    assert_eq!(alch(&a), alch(&n));
    // A T2 flat armour mod on a body armour is a wanted mod (it used to count as junk).
    let a = advise(&e, &parse(&fx("ArmourHighValueRareItem")).unwrap());
    assert_eq!(a.note, "4 good");
}

#[test]
fn perfect_exalt_is_used_when_cheapest_per_good_mod() {
    let mut e = Engine::load();
    let it = parse(&crafting_ring()).unwrap();
    let exalt = |e: &Engine| advise(e, &it).steps.into_iter().find(|s| s.title.contains("Exalted Orb")).unwrap();
    assert_eq!(exalt(&e).title, "Exalted Orb");
    e.prices.live.insert("Perfect Exalted Orb".into(), craftbench::data::Live { div: 0.0001, at: craftbench::price::now() });
    let s = exalt(&e);
    assert_eq!(s.title, "Perfect Exalted Orb");
    assert!(s.options.iter().any(|o| o.picked && o.name == "Perfect Exalted Orb"));
    assert!(s.notes.iter().any(|n| n.contains("Omen of Greater Exaltation")), "{:?}", s.notes);
    // One price format: div from 1 div, else exalted with one decimal under 10 ex.
    let ex = e.prices.price("Exalted Orb").unwrap();
    assert_eq!((e.prices.fmt(2.0), e.prices.fmt(23.0 * ex), e.prices.fmt(2.5 * ex), e.prices.fmt(ex)), ("2.0 div".into(), "23 ex".into(), "2.5 ex".into(), "1 ex".into()));
}
