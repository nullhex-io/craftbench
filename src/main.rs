#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use craftbench::advice::{advise, apply_live, tier_rank, Advice, Engine, Verdict};
use craftbench::bag::{self, Bag, Entry};
use craftbench::data::{Live, NinjaLine};
use craftbench::item::{self, Item, Kind, Rarity, Side};
use craftbench::price::{self, Job, SearchKind, Update, NINJA_KEY, PRICES_KEY};
use craftbench::update::{self, Release};
use eframe::egui::{
    self, Align, Color32, FontData, FontDefinitions, FontFamily, FontId, Frame, Label, Layout, Margin, Pos2, RichText, Sense,
    Shape, Stroke, TextStyle, Vec2,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};

// Colours from the HUD mockup.
/// Key of the status line for a self-update.
const UPDATE_KEY: &str = "update";
/// poe.ninja unique prices are refreshed this often (seconds).
const NINJA_EVERY: u64 = 12 * 3600;
const BG: Color32 = Color32::from_rgb(0x05, 0x07, 0x0c);
const TEXT: Color32 = Color32::from_rgb(0xcf, 0xe3, 0xff);
const DIM: Color32 = Color32::from_rgb(0x7f, 0x91, 0xa8);
const CYAN: Color32 = Color32::from_rgb(0x29, 0xe1, 0xff);
const GREEN: Color32 = Color32::from_rgb(0x3d, 0xff, 0xa2);
const YELLOW: Color32 = Color32::from_rgb(0xff, 0xd2, 0x3d);
const LINE: Color32 = Color32::from_rgb(0x12, 0x30, 0x4a);
const ROW: Color32 = Color32::from_rgb(0x0a, 0x12, 0x20);
const ROW_SEL: Color32 = Color32::from_rgb(0x0d, 0x1a, 0x2e);
const CARD: Color32 = Color32::from_rgb(0x08, 0x10, 0x1c);
const SUFFIX: Color32 = Color32::from_rgb(0xc7, 0x7d, 0xff);
const RARE: Color32 = Color32::from_rgb(0xff, 0xe1, 0x4d);
const UNIQUE: Color32 = Color32::from_rgb(0xff, 0x8a, 0x3d);
const MAGIC: Color32 = Color32::from_rgb(0x88, 0x88, 0xff);
const NORMAL: Color32 = Color32::from_rgb(0xc8, 0xd3, 0xe0);
const SALVAGE: Color32 = Color32::from_rgb(0x6b, 0x7c, 0x93);
const RED: Color32 = Color32::from_rgb(0xff, 0x5c, 0x5c);

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

fn rarity_color(r: Rarity) -> Color32 {
    match r {
        Rarity::Normal => NORMAL,
        Rarity::Magic => MAGIC,
        Rarity::Rare => RARE,
        Rarity::Unique => UNIQUE,
        Rarity::Other => TEXT,
    }
}

fn verdict_colors(v: Verdict) -> (Color32, Color32) {
    match v {
        Verdict::Craft => (GREEN, Color32::from_rgb(0x0e, 0x2d, 0x22)),
        Verdict::Check => (CYAN, Color32::from_rgb(0x0f, 0x22, 0x38)),
        Verdict::Base => (NORMAL, Color32::from_rgb(0x0f, 0x22, 0x38)),
        Verdict::Salvage => (SALVAGE, Color32::from_rgb(0x0f, 0x1a, 0x26)),
        Verdict::Sell => (YELLOW, Color32::from_rgb(0x2d, 0x26, 0x0b)),
        Verdict::Chance => (UNIQUE, Color32::from_rgb(0x2d, 0x1c, 0x0b)),
    }
}

/// The next automatic poe.ninja refresh: 12 hours after the last one, or 1 hour when any
/// type failed (or was never fetched) then.
fn ninja_next(n: &craftbench::data::Ninja) -> u64 {
    let partial = price::NINJA_TYPES.iter().any(|t| n.types.get(*t) != Some(&n.fetched));
    n.fetched + if partial { 3600 } else { NINJA_EVERY }
}

/// Advice for a bag entry; a live price check overrides a unique's poe.ninja verdict.
fn advise_entry(engine: &Engine, item: &Item, entry: &Entry) -> Advice {
    let mut a = advise(engine, item);
    if let Some(r) = &entry.price {
        apply_live(&mut a, item, r, &engine.prices);
    }
    a
}

struct Captured {
    item: Item,
    advice: Advice,
}

struct App {
    engine: Engine,
    bag: Bag,
    parsed: Vec<Captured>,
    selected: Option<usize>,
    /// Scroll the bag list to the selected entry on the next frame (set by a capture).
    scroll_to_selected: bool,
    /// After an in-place update: (entry index, the entry before it, the new raw text),
    /// for "Keep both". Cleared by the next capture.
    undo: Option<(usize, Entry, String)>,
    message: String,
    hotkey: String,
    /// F6 control (Windows): `true` registers F6 again (the "Retry F6" button), `false`
    /// releases it (before an update starts the new exe). Returns the new status.
    retry_hotkey: Option<Box<dyn FnMut(bool) -> String>>,
    bag_path: Option<PathBuf>,
    rx: Receiver<Result<String, String>>,
    fonts_set: bool,
    /// Requests to the trade-site worker, and its replies.
    net_tx: Sender<Job>,
    net_rx: Receiver<Update>,
    /// Price-check progress or error per bag raw text; PRICES_KEY for exchange refreshes.
    price_status: HashMap<String, String>,
    /// A newer GitHub release, the update check's result for the version's hover, and
    /// whether an update is downloading.
    update: Option<Release>,
    update_note: String,
    updating: bool,
    /// Item name -> currency-exchange id.
    exchange_ids: HashMap<String, String>,
    /// Cached live exchange prices (live_prices.json beside bag.json).
    live_path: Option<PathBuf>,
    /// Cached poe.ninja unique prices (ninja_uniques.json beside bag.json).
    ninja_path: Option<PathBuf>,
    /// Unix seconds of the next automatic poe.ninja refresh, and whether one is running.
    ninja_next: u64,
    ninja_busy: bool,
    /// Raw text of the item whose plan prices were last refreshed automatically.
    refreshed_for: Option<String>,
    /// Exchange refreshes queued or running.
    prices_jobs: usize,
    /// "Valuable uniques" window and its text filter.
    show_uniques: bool,
    unique_filter: String,
    /// Sort column (0 name, 1 base, 2 value, 3 listings, 4 NeverSink tier) and descending.
    unique_sort: (usize, bool),
    /// The Uniques window shows bases worth an Orb of Chance instead of all uniques.
    chance_view: bool,
}

impl App {
    fn new(rx: Receiver<Result<String, String>>, hotkey: String, ctx_cell: Arc<OnceLock<egui::Context>>) -> App {
        let mut engine = Engine::load();
        let bag_path = bag::default_path();
        let live_path = bag_path.as_ref().map(|p| p.with_file_name("live_prices.json"));
        if let Some(l) = live_path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()) {
            engine.prices.live = l;
        }
        let ninja_path = bag_path.as_ref().map(|p| p.with_file_name("ninja_uniques.json"));
        if let Some(n) = ninja_path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()) {
            engine.ninja = n;
        }
        let ninja_next = ninja_next(&engine.ninja);
        let (net_tx, job_rx) = channel();
        let (upd_tx, net_rx) = channel();
        let wake = Arc::new(move || {
            if let Some(c) = ctx_cell.get() {
                c.request_repaint();
            }
        });
        price::spawn(job_rx, upd_tx, wake, engine.prices.price("Exalted Orb").unwrap_or(0.004));
        let _ = net_tx.send(Job::CheckUpdate);
        let mut notes: Vec<String> = engine.notice.iter().cloned().collect();
        let bag = match bag_path.as_deref().map(Bag::load) {
            Some(Err(e)) => {
                notes.push(e);
                Bag::default()
            }
            Some(Ok(b)) => b,
            None => Bag::default(),
        };
        let mut app = App {
            engine,
            bag: Bag { items: vec![], auto_price_off: bag.auto_price_off },
            parsed: vec![],
            selected: None,
            scroll_to_selected: false,
            undo: None,
            message: String::new(),
            hotkey,
            retry_hotkey: None,
            bag_path,
            rx,
            fonts_set: false,
            net_tx,
            net_rx,
            price_status: HashMap::new(),
            update: None,
            update_note: "Checking for updates".into(),
            updating: false,
            exchange_ids: serde_json::from_str(include_str!("../data/exchange_ids.json")).expect("embedded exchange_ids.json"),
            live_path,
            ninja_path,
            ninja_next,
            ninja_busy: false,
            refreshed_for: None,
            prices_jobs: 0,
            show_uniques: false,
            unique_filter: String::new(),
            unique_sort: (2, true),
            chance_view: false,
        };
        let mut dropped = 0;
        for e in &bag.items {
            match item::parse(&e.raw) {
                Ok(it) => {
                    let advice = advise_entry(&app.engine, &it, e);
                    app.parsed.push(Captured { item: it, advice });
                    app.bag.items.push(e.clone());
                }
                Err(_) => dropped += 1,
            }
        }
        if dropped > 0 {
            // Keep the full file before the next save drops those entries.
            if let Some(p) = &app.bag_path {
                let bad = bag::backup_path(p);
                let kept = bag.save(&bad).map(|_| format!("saved the full bag as {}", bad.display())).unwrap_or_else(|e| format!("could not save a copy ({e})"));
                notes.push(format!("{dropped} bag item(s) could not be read; {kept}."));
            }
        }
        app.message = notes.join(" ");
        app.selected = app.newest();
        app
    }

    /// Index of the most recently captured bag entry.
    fn newest(&self) -> Option<usize> {
        (0..self.bag.items.len()).max_by_key(|&i| (self.bag.items[i].captured_at, i))
    }

    /// Keep only the bag entries for which `keep` is true; the selection follows its item.
    fn retain(&mut self, keep: impl Fn(usize, &Entry, &Captured) -> bool) {
        let sel = self.selected.and_then(|i| self.bag.items.get(i)).map(|e| e.raw.clone());
        let before = self.bag.items.len();
        let (items, parsed): (Vec<Entry>, Vec<Captured>) = std::mem::take(&mut self.bag.items)
            .into_iter()
            .zip(std::mem::take(&mut self.parsed))
            .enumerate()
            .filter(|(i, (e, c))| keep(*i, e, c))
            .map(|(_, p)| p)
            .unzip();
        self.bag.items = items;
        self.parsed = parsed;
        self.selected = sel.and_then(|raw| self.bag.items.iter().position(|e| e.raw == raw)).or_else(|| self.newest());
        self.message = format!("Removed {} item(s).", before - self.bag.items.len());
        self.save();
    }

    fn save(&mut self) {
        if let Err(e) = self.try_save() {
            self.message = e;
        }
    }

    fn try_save(&self) -> Result<(), String> {
        match &self.bag_path {
            Some(p) => self.bag.save(p).map_err(|e| format!("Could not save the bag: {e}")),
            None => Ok(()),
        }
    }

    /// One captured clipboard text: add it to the bag or update the matching entry.
    fn capture(&mut self, text: &str) {
        let it = match item::parse(text) {
            Ok(it) => it,
            Err(e) => {
                self.message = e;
                return;
            }
        };
        let advice = advise(&self.engine, &it);
        let pairs: Vec<(Item, String)> = self.parsed.iter().map(|c| (c.item.clone(), c.advice.base.clone())).collect();
        self.undo = None;
        match bag::update_target(&pairs, self.selected, &it, &advice.base) {
            Some(i) => {
                self.undo = Some((i, self.bag.items[i].clone(), text.to_string()));
                let change = bag::diff(&self.parsed[i].item, &it);
                self.message = if change.is_empty() { "Same item: nothing changed.".into() } else { "Updated the item in the bag.".into() };
                // Changed mods make the old price wrong.
                let price = if change.is_empty() { self.bag.items[i].price.take() } else { None };
                self.bag.items[i] = Entry { raw: text.to_string(), change, price, captured_at: price::now() };
                self.parsed[i] = Captured { item: it, advice };
                self.selected = Some(i);
            }
            None => {
                self.message = format!("Added {}.", it.name);
                self.bag.items.push(Entry { raw: text.to_string(), captured_at: price::now(), ..Default::default() });
                self.parsed.push(Captured { item: it, advice });
                self.selected = Some(self.parsed.len() - 1);
            }
        }
        self.save();
        self.scroll_to_selected = true;
        if let Some(i) = self.selected {
            let c = &mut self.parsed[i];
            c.advice = advise_entry(&self.engine, &c.item, &self.bag.items[i]);
            // CHECK and CRAFT items (not uniques: poe.ninja prices them) get an automatic live check.
            let verdict = c.advice.verdict;
            let auto = craftbench::advice::auto_price(&c.item, &c.advice);
            if !self.bag.auto_price_off && self.bag.items[i].price.is_none() {
                if auto {
                    self.queue_price(i);
                } else if verdict != Verdict::Chance {
                    // CHANCE needs no note: Check price there prices a replacement white base.
                    let text = if c.item.unidentified {
                        "unidentified: identify it, then F6 again to price it".to_string()
                    } else {
                        format!("auto price skipped ({}); press Check price", verdict.label())
                    };
                    // Never overwrite a check already queued or running for the same text.
                    self.price_status.entry(self.bag.items[i].raw.clone()).or_insert(text);
                }
            }
        }
    }

    /// "Keep both": the last in-place update was a different item. Put the old entry back
    /// and add the capture as its own entry.
    fn keep_both(&mut self) {
        let Some((at, old, raw)) = self.undo.take() else { return };
        // The bag may have changed since: use the index if it still holds that text, else search.
        let found = if self.bag.items.get(at).is_some_and(|e| e.raw == raw) { Some(at) } else { self.bag.items.iter().position(|e| e.raw == raw) };
        let Some(i) = found else {
            self.message = "That item is no longer in the bag.".into();
            return;
        };
        let Ok(old_item) = item::parse(&old.raw) else { return };
        let new = std::mem::replace(&mut self.bag.items[i], old);
        let new_item = std::mem::replace(&mut self.parsed[i], Captured { advice: advise_entry(&self.engine, &old_item, &self.bag.items[i]), item: old_item }).item;
        // A price kept by the update belonged to the old entry.
        let entry = Entry { raw: new.raw, captured_at: new.captured_at, ..Default::default() };
        self.parsed.push(Captured { advice: advise_entry(&self.engine, &new_item, &entry), item: new_item });
        self.bag.items.push(entry);
        self.selected = Some(self.parsed.len() - 1);
        self.scroll_to_selected = true;
        self.message = "Kept both items.".into();
        self.save();
    }

    fn refresh_ninja(&mut self) {
        if !self.ninja_busy {
            self.ninja_busy = true;
            // Until the reply; a failure moves it to an hour from then.
            self.ninja_next = u64::MAX;
            self.price_status.insert(NINJA_KEY.into(), "poe.ninja: refreshing".into());
            let _ = self.net_tx.send(Job::Ninja);
        }
    }

    /// Queue one trade price check for bag entry `i` (the Trade button's query).
    fn queue_price(&mut self, i: usize) {
        let key = self.bag.items[i].raw.clone();
        // Only a queued or running check blocks a new one; failure and skip notes do not.
        let notes = ["price check failed", "auto price skipped", "unidentified:"];
        if self.price_status.get(&key).is_some_and(|s| !notes.iter().any(|n| s.starts_with(n))) {
            return;
        }
        let c = &self.parsed[i];
        let good: Vec<bool> = c.advice.mods.iter().map(|m| m.good.is_some()).collect();
        let t = &self.engine.trade;
        let (query, relaxed, kind) = if c.advice.verdict == Verdict::Chance {
            // Price a replacement white base for the Omen of Chance decision.
            let q = craftbench::trade::base_query(&c.advice.base);
            (q.clone(), q, SearchKind::Base)
        } else {
            let q = |relaxed| craftbench::trade::query(&c.item, &c.advice.base, t, &good, relaxed);
            (q(false), q(true), SearchKind::Item)
        };
        self.price_status.insert(key.clone(), "price check queued".into());
        let _ = self.net_tx.send(Job::Item { key, query, relaxed, kind });
    }

    /// Live exchange prices for the selected item's plan (and Divine in exalted);
    /// without `force`, only prices older than an hour. Returns false when an automatic
    /// refresh has to wait for the one already running (a forced one is queued behind it).
    fn refresh_prices(&mut self, force: bool) -> bool {
        let Some(i) = self.selected.filter(|&i| i < self.parsed.len()) else { return true };
        if self.prices_jobs > 0 && !force {
            return false;
        }
        let mut names = vec!["Divine Orb".to_string()];
        for n in self.parsed[i].advice.steps.iter().flat_map(|s| &s.items) {
            // The Exalted Orb price comes from Divine Orb bought with exalted.
            let n = if n == "Exalted Orb" { "Divine Orb".to_string() } else { n.clone() };
            if !names.contains(&n) {
                names.push(n);
            }
        }
        let live = &self.engine.prices.live;
        let stale = |n: &String| force || live.get(if n == "Divine Orb" { "Exalted Orb" } else { n }).is_none_or(|l| price::now().saturating_sub(l.at) >= 3600);
        let items: Vec<(String, String)> =
            names.into_iter().filter(stale).filter_map(|n| self.exchange_ids.get(&n).map(|id| (n.clone(), id.clone()))).collect();
        if items.is_empty() {
            return true;
        }
        self.price_status.insert(PRICES_KEY.into(), format!("refreshing {} prices", items.len()));
        self.prices_jobs += 1;
        let _ = self.net_tx.send(Job::Currency(items));
        true
    }

    /// Replies from the trade-site worker.
    fn net_updates(&mut self) {
        let mut live_changed = false;
        while let Ok(u) = self.net_rx.try_recv() {
            match u {
                Update::Latest(Ok(r)) if update::newer(&r.tag, env!("CARGO_PKG_VERSION")) => {
                    self.update_note = format!("{} is available", r.tag);
                    self.update = Some(r);
                }
                Update::Latest(Ok(r)) => self.update_note = format!("Up to date (latest release {})", r.tag),
                Update::Latest(Err(e)) => self.update_note = format!("Update check failed: {e}"),
                Update::Downloaded(Ok(exe)) => {
                    self.updating = false;
                    // Save the bag first; if that fails, keep this version and the download.
                    if let Err(e) = self.try_save() {
                        self.price_status.insert(UPDATE_KEY.into(), format!("Update stopped: {e}. Fix it, then click Update again."));
                        continue;
                    }
                    // Swap the exe, free F6, start the new exe and exit; returns only on failure.
                    let (hotkey, retry) = (&mut self.hotkey, &mut self.retry_hotkey);
                    let e = update::install(&exe, &mut || {
                        if let Some(r) = retry.as_mut() {
                            *hotkey = r(false);
                        }
                        // The new exe starts next and must find the mutex free.
                        #[cfg(windows)]
                        win::release_single_instance();
                    });
                    // Update failed: take the mutex back if it was released.
                    #[cfg(windows)]
                    win::claim_single_instance(false);
                    if let Some(r) = self.retry_hotkey.as_mut().filter(|_| !self.hotkey.starts_with("F6 ready")) {
                        self.hotkey = r(true);
                    }
                    self.price_status.insert(UPDATE_KEY.into(), format!("Update failed: {e}"));
                }
                Update::Downloaded(Err(e)) => {
                    self.updating = false;
                    self.price_status.insert(UPDATE_KEY.into(), format!("Update failed: {e}"));
                }
                Update::Status { key, text } if text.is_empty() => {
                    self.price_status.remove(&key);
                }
                Update::Status { key, text } => {
                    self.price_status.insert(key, text);
                }
                Update::Item { key, result } => {
                    self.price_status.remove(&key);
                    match result {
                        Ok(r) => {
                            for (e, c) in self.bag.items.iter_mut().zip(&mut self.parsed).filter(|(e, _)| e.raw == key) {
                                e.price = Some(r.clone());
                                c.advice = advise_entry(&self.engine, &c.item, e);
                            }
                            self.save();
                        }
                        Err(e) => {
                            self.price_status.insert(key, format!("price check failed: {e}"));
                        }
                    }
                }
                Update::CurrencyDone { error } => {
                    self.prices_jobs = self.prices_jobs.saturating_sub(1);
                    // An error stays visible until the last queued refresh ends without one.
                    match error {
                        Some(e) => {
                            self.price_status.insert(PRICES_KEY.into(), format!("price refresh failed: {e}"));
                        }
                        None if self.prices_jobs == 0 => {
                            self.price_status.remove(PRICES_KEY);
                        }
                        None => {}
                    }
                }
                Update::Ninja(results) => {
                    self.ninja_busy = false;
                    let total = results.len();
                    let failed: Vec<String> = results.iter().filter(|(_, r)| r.is_err()).map(|(t, _)| t.clone()).collect();
                    let first_error = results.iter().find_map(|(t, r)| r.as_ref().err().map(|e| (t.clone(), e.clone()))).unwrap_or_default();
                    let (n, updated) = self.engine.ninja.merge(results, price::now());
                    if updated == 0 {
                        // Every type failed: keep the cache as it is; try again in an hour.
                        self.ninja_next = price::now() + 3600;
                        let (t, e) = first_error;
                        self.price_status.insert(NINJA_KEY.into(), format!("poe.ninja refresh failed ({t}: {e}); using cached prices"));
                    } else {
                        // Failed types kept their cached lines; they are retried in an hour.
                        if let Some(p) = &self.ninja_path {
                            let _ = serde_json::to_string(&n).map(|s| std::fs::write(p, s));
                        }
                        self.engine.ninja = n;
                        self.ninja_next = ninja_next(&self.engine.ninja);
                        if failed.is_empty() {
                            self.price_status.remove(NINJA_KEY);
                        } else {
                            let msg = format!("poe.ninja: {updated} of {total} updated (failed: {}: {})", failed.join(", "), first_error.1);
                            self.price_status.insert(NINJA_KEY.into(), msg);
                        }
                        live_changed = true;
                    }
                }
                Update::Currency { name, div } => {
                    self.engine.prices.live.insert(name, Live { div, at: price::now() });
                    live_changed = true;
                }
            }
        }
        if live_changed {
            if let Some(p) = &self.live_path {
                let _ = serde_json::to_string(&self.engine.prices.live).map(|s| std::fs::write(p, s));
            }
            for (c, e) in self.parsed.iter_mut().zip(&self.bag.items) {
                c.advice = advise_entry(&self.engine, &c.item, e);
            }
        }
        let sel = self.selected.and_then(|i| self.bag.items.get(i)).map(|e| e.raw.clone());
        if sel.is_some() && sel != self.refreshed_for && self.refresh_prices(false) {
            self.refreshed_for = sel;
        }
    }

    fn remove(&mut self, i: usize) {
        self.bag.items.remove(i);
        self.parsed.remove(i);
        self.selected = match self.selected {
            Some(s) if s > i => Some(s - 1),
            Some(s) if s == i => (!self.parsed.is_empty()).then(|| i.min(self.parsed.len() - 1)),
            s => s,
        };
        self.save();
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        if !self.fonts_set {
            setup_style(ui.ctx());
            self.fonts_set = true;
        }
        while let Ok(r) = self.rx.try_recv() {
            match r {
                Ok(text) => self.capture(&text),
                Err(e) => self.message = e,
            }
        }
        self.net_updates();
        // poe.ninja unique prices: on start when older than 12 hours, then every 12 hours.
        if price::now() >= self.ninja_next {
            self.refresh_ninja();
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(600));
        if self.show_uniques && self.uniques_window(ui.ctx()) {
            self.refresh_ninja();
        }

        egui::Panel::top("top").frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(22, 12))).show(ui, |ui| self.header(ui));
        egui::Panel::left("bag")
            .exact_size(360.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(BG).inner_margin(Margin { left: 22, right: 8, top: 8, bottom: 8 }))
            .show(ui, |ui| self.bag_list(ui));
        let sel = self.selected.filter(|&i| i < self.parsed.len());
        egui::Panel::left("card")
            .exact_size(420.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(8, 8)))
            .show(ui, |ui| match sel {
                Some(i) => self.card(ui, i),
                None => {
                    ui.add_space(40.0);
                    ui.label(RichText::new("Hover an item in the game and press F6,\nor copy it and press Paste.").color(DIM));
                }
            });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin { left: 8, right: 22, top: 8, bottom: 8 }))
            .show(ui, |ui| {
                if let Some(i) = sel {
                    egui::ScrollArea::vertical().id_salt("plan").show(ui, |ui| self.plan(ui, i));
                }
            });
    }

    /// "Valuable uniques": poe.ninja's unique prices (or the chance bases), filterable and
    /// sortable. Returns true when Refresh was pressed.
    fn uniques_window(&mut self, ctx: &egui::Context) -> bool {
        let (filter, sort, chance, engine, busy) = (&mut self.unique_filter, &mut self.unique_sort, &mut self.chance_view, &self.engine, self.ninja_busy);
        let mut open = true;
        let mut refresh = false;
        egui::Window::new("Valuable uniques").open(&mut open).default_size([600.0, 640.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(chance, false, "All uniques");
                ui.selectable_value(chance, true, "Chance bases").on_hover_text(format!("Normal bases worth an Orb of Chance ({})", engine.chance.source));
                ui.label("Filter");
                ui.text_edit_singleline(filter);
                let n = &engine.ninja;
                let age = match n.lines.iter().map(|l| (n.type_time(&l.ninja_type), &l.ninja_type)).min() {
                    None => "not fetched yet".into(),
                    Some((t, ty)) if t < n.fetched => format!("poe.ninja, {}; {ty} {}", price::age(n.fetched), price::age(t)),
                    Some(_) => format!("poe.ninja, {}", price::age(n.fetched)),
                };
                ui.label(RichText::new(age).size(11.0).color(DIM));
                refresh = ui.add_enabled(!busy, egui::Button::new("Refresh")).on_hover_text("Fetch poe.ninja unique prices now").clicked();
            });
            let f = filter.to_lowercase();
            if *chance {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("chance").striped(true).num_columns(3).show(ui, |ui| {
                        for h in ["Base", "Unique", "Value"] {
                            ui.label(RichText::new(h).size(11.0).color(CYAN));
                        }
                        ui.end_row();
                        for (b, cb) in &engine.chance.bases {
                            for t in cb.targets.iter().filter(|t| f.is_empty() || b.to_lowercase().contains(&f) || t.unique.to_lowercase().contains(&f)) {
                                let base = ui.label(b.as_str());
                                if let Some(n) = &cb.note {
                                    base.on_hover_text(n);
                                }
                                ui.label(RichText::new(&t.unique).color(UNIQUE));
                                let mut v = engine.unique_value(&t.unique, b, &t.note);
                                if let Some(m) = t.max_ilvl {
                                    v.push_str(&format!(" (item level {m} or less)"));
                                }
                                ui.label(v);
                                ui.end_row();
                            }
                        }
                    });
                });
                return;
            }
            // Best tier over the line's base and every base of the unique.
            let tier = |l: &NinjaLine| {
                std::iter::once(&l.base_type)
                    .chain(engine.unique_bases.get(&l.name).into_iter().flatten())
                    .filter_map(|b| engine.unique_tier(b))
                    .max_by_key(|t| tier_rank(Some(t)))
            };
            let mut rows: Vec<&NinjaLine> =
                engine.ninja.lines.iter().filter(|l| f.is_empty() || l.name.to_lowercase().contains(&f) || l.base_type.to_lowercase().contains(&f)).collect();
            rows.sort_by(|a, b| {
                let o = match sort.0 {
                    0 => a.name.cmp(&b.name),
                    1 => a.base_type.cmp(&b.base_type),
                    2 => a.value.total_cmp(&b.value),
                    3 => a.listings.cmp(&b.listings),
                    _ => tier_rank(tier(a)).cmp(&tier_rank(tier(b))),
                };
                if sort.1 {
                    o.reverse()
                } else {
                    o
                }
            });
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("uniques").striped(true).num_columns(5).show(ui, |ui| {
                    // Click a header to sort by it; click again to reverse.
                    for (c, h) in ["Name", "Base", "Value", "Listings", "NeverSink tier"].into_iter().enumerate() {
                        let arrow = if sort.0 == c { if sort.1 { " v" } else { " ^" } } else { "" };
                        if ui.add(Label::new(RichText::new(format!("{h}{arrow}")).size(11.0).color(CYAN)).sense(Sense::click())).clicked() {
                            *sort = if sort.0 == c { (c, !sort.1) } else { (c, c >= 2) };
                        }
                    }
                    ui.end_row();
                    for l in rows {
                        let name = if l.corrupted { format!("{} (corrupted)", l.name) } else { l.name.clone() };
                        ui.label(RichText::new(name).color(UNIQUE));
                        ui.label(RichText::new(&l.base_type).color(DIM));
                        ui.label(format!("~{:.2} div", l.value)).on_hover_text(price::fetched_text(engine.ninja.type_time(&l.ninja_type)));
                        ui.label(l.listings.to_string());
                        ui.label(RichText::new(tier(l).unwrap_or("-")).color(DIM));
                        ui.end_row();
                    }
                });
            });
        });
        self.show_uniques = open;
        refresh
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("// CRAFTBENCH").size(20.0).color(CYAN).family(bold()));
            ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).color(DIM)).on_hover_text(&self.update_note);
            if let Some(r) = self.update.clone() {
                let b = ui.add_enabled(!self.updating, egui::Button::new(format!("Update to {}", r.tag)));
                if b.on_hover_text("Download the signed release from GitHub, check its signature, then restart").clicked() {
                    self.updating = true;
                    self.price_status.insert(UPDATE_KEY.into(), format!("Downloading {}", r.tag));
                    let _ = self.net_tx.send(Job::Update(r));
                }
            }
            ui.add_space(16.0);
            ui.label(RichText::new(format!("F6 capture · {} items", self.parsed.len())).color(DIM));
            let log = capture_log_path().map_or("no data folder".into(), |p| p.display().to_string());
            ui.label(RichText::new(format!("· {}", self.hotkey)).color(if self.hotkey.starts_with("F6 ready") { GREEN } else { YELLOW }))
                .on_hover_text(format!("Capture log: {log}"));
            if !self.hotkey.starts_with("F6 ready") {
                if let Some(retry) = self.retry_hotkey.as_mut() {
                    if ui.button("Retry F6").clicked() {
                        self.hotkey = retry(true);
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Uniques").on_hover_text("Unique prices from poe.ninja, and chance bases").clicked() {
                    self.show_uniques = !self.show_uniques;
                }
                if ui.button("Refresh prices").on_hover_text("Live exchange prices for this plan's currency").clicked() {
                    self.refresh_prices(true);
                }
                let mut auto = !self.bag.auto_price_off;
                if ui.checkbox(&mut auto, "Auto price").on_hover_text("Price check each captured item on the trade site").changed() {
                    self.bag.auto_price_off = !auto;
                    self.save();
                }
                for key in [PRICES_KEY, NINJA_KEY, UPDATE_KEY] {
                    if let Some(s) = self.price_status.get(key) {
                        ui.label(RichText::new(s).color(YELLOW));
                    }
                }
                if ui.button("Clear bag").clicked() {
                    self.bag.items.clear();
                    self.parsed.clear();
                    self.selected = None;
                    self.save();
                }
                ui.menu_button("Clean up", |ui| {
                    if ui.button("Remove SALVAGE items").clicked() {
                        self.retain(|_, _, c| c.advice.verdict != Verdict::Salvage);
                    }
                    if ui.button("Remove items older than 1 hour").clicked() {
                        let cutoff = price::now().saturating_sub(3600);
                        self.retain(|_, e, _| e.captured_at >= cutoff);
                    }
                    if ui.add_enabled(self.selected.is_some(), egui::Button::new("Keep only the selected item")).clicked() {
                        let sel = self.selected;
                        self.retain(|i, _, _| Some(i) == sel);
                    }
                });
                if ui.button("Paste").clicked() {
                    match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                        Ok(t) => self.capture(&t),
                        Err(e) => self.message = format!("Clipboard: {e}"),
                    }
                }
                if self.undo.is_some() && ui.button("Keep both (this is a different item)").clicked() {
                    self.keep_both();
                }
                if !self.message.is_empty() {
                    ui.label(RichText::new(&self.message).color(TEXT));
                }
            });
        });
        let r = ui.max_rect();
        ui.painter().line_segment([Pos2::new(r.left() - 22.0, r.bottom() + 12.0), Pos2::new(r.right() + 22.0, r.bottom() + 12.0)], Stroke::new(1.0, LINE));
    }

    fn bag_list(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("BAG").size(11.0).color(DIM));
        ui.add_space(4.0);
        let mut remove = None;
        egui::ScrollArea::vertical().id_salt("bag").show(ui, |ui| {
            for (i, c) in self.parsed.iter().enumerate() {
                let sel = self.selected == Some(i);
                let resp = Frame::new()
                    .fill(if sel { ROW_SEL } else { ROW })
                    .inner_margin(Margin { left: 14, right: 10, top: 8, bottom: 8 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - 120.0);
                                ui.add(Label::new(RichText::new(&c.item.name).size(15.0).color(rarity_color(c.item.rarity))).truncate());
                                let sub = if c.advice.base != c.item.name { c.advice.base.clone() } else { String::new() };
                                ui.label(RichText::new(sub).size(12.0).color(DIM));
                            });
                            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                                ui.horizontal(|ui| {
                                    if ui.add(Label::new(RichText::new("x").color(DIM)).sense(Sense::click())).on_hover_text("Remove").clicked() {
                                        remove = Some(i);
                                    }
                                    let (fg, bg) = verdict_colors(c.advice.verdict);
                                    ui.label(RichText::new(format!(" {} ", c.advice.verdict.label())).size(11.0).color(fg).background_color(bg).family(bold()));
                                });
                                ui.label(RichText::new(&c.advice.note).size(11.0).color(DIM));
                            });
                        });
                    })
                    .response;
                if sel {
                    let r = resp.rect;
                    ui.painter().line_segment([r.left_top(), r.left_bottom()], Stroke::new(3.0, CYAN));
                    if self.scroll_to_selected {
                        resp.scroll_to_me(None);
                    }
                }
                if resp.interact(Sense::click()).clicked() {
                    self.selected = Some(i);
                }
                ui.add_space(6.0);
            }
        });
        self.scroll_to_selected = false;
        if let Some(i) = remove {
            self.remove(i);
        }
    }

    fn card(&mut self, ui: &mut egui::Ui, i: usize) {
        let rect = ui.max_rect();
        let cut = 24.0;
        let pts = vec![
            rect.left_top(),
            Pos2::new(rect.right() - cut, rect.top()),
            Pos2::new(rect.right(), rect.top() + cut),
            rect.right_bottom(),
            Pos2::new(rect.left() + cut, rect.bottom()),
            Pos2::new(rect.left(), rect.bottom() - cut),
        ];
        ui.painter().add(Shape::convex_polygon(pts, CARD, Stroke::new(1.0, LINE)));
        let c = &self.parsed[i];
        let change = &self.bag.items[i].change;
        let entry = &self.bag.items[i];
        let status = self.price_status.get(&entry.raw);
        let mut trade = None;
        let mut check = false;
        Frame::new().inner_margin(Margin::symmetric(18, 16)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("card").show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !change.is_empty() {
                    Frame::new().fill(Color32::from_rgb(0x0b, 0x22, 0x19)).stroke(Stroke::new(1.0, GREEN)).inner_margin(Margin::same(8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("CHANGED").size(11.0).color(GREEN).family(bold()));
                        for l in change {
                            let col = if l.starts_with("added") { GREEN } else if l.starts_with("removed") { RED } else { YELLOW };
                            ui.add(Label::new(RichText::new(l).size(12.0).color(col)).wrap());
                        }
                    });
                    ui.add_space(8.0);
                }
                let it = &c.item;
                ui.vertical_centered(|ui| {
                    ui.add(Label::new(RichText::new(&it.name).size(22.0).color(rarity_color(it.rarity))).wrap());
                    let mut sub = format!("{} · item level {}", c.advice.base, it.item_level);
                    if it.quality > 0 {
                        sub.push_str(&format!(" · {}% quality", it.quality));
                    }
                    ui.label(RichText::new(sub).size(13.0).color(DIM));
                    let mut flags = vec![];
                    if it.corrupted {
                        flags.push("CORRUPTED");
                    }
                    if it.any_fractured() {
                        flags.push("FRACTURED");
                    }
                    if it.unidentified {
                        flags.push("UNIDENTIFIED");
                    }
                    if !flags.is_empty() {
                        ui.label(RichText::new(flags.join(" · ")).size(11.0).color(RED));
                    }
                    if !it.advanced && it.rarity != Rarity::Normal {
                        ui.label(RichText::new("tiers unknown, copy with the app's F6").size(12.0).color(YELLOW));
                    }
                });
                ui.add_space(10.0);
                for m in &it.implicits {
                    mod_row(ui, "implicit", DIM, &m.lines.join("\n"), None, false);
                }
                let mut order: Vec<usize> = (0..it.mods.len()).collect();
                order.sort_by_key(|&k| match it.mods[k].side {
                    Side::Prefix => 0,
                    Side::Suffix => 1,
                    _ => 2,
                });
                for k in order {
                    let m = &it.mods[k];
                    let info = &c.advice.mods[k];
                    let (label, col) = match m.side {
                        Side::Prefix => ("prefix", CYAN),
                        Side::Suffix => ("suffix", SUFFIX),
                        Side::Unique => ("unique", UNIQUE),
                        _ => ("mod", DIM),
                    };
                    let kind = match (m.unrevealed, m.kind) {
                        (true, _) => " [unrevealed desecrated]",
                        (_, Kind::Fractured) => " [fractured]",
                        (_, Kind::Desecrated) => " [desecrated]",
                        (_, Kind::Crafted) => " [crafted]",
                        _ => "",
                    };
                    let extra = if m.fractured && m.kind != Kind::Fractured { " [fractured]" } else { "" };
                    let text = format!("{}{kind}{extra}", m.lines.join("\n"));
                    mod_row(ui, label, col, &text, info.tier, info.good.is_some());
                }
                if matches!(it.rarity, Rarity::Magic | Rarity::Rare) && it.advanced {
                    for _ in 0..it.open_prefixes() {
                        mod_row(ui, "open", DIM, "Open prefix", None, false);
                    }
                    for _ in 0..it.open_suffixes() {
                        mod_row(ui, "open", DIM, "Open suffix", None, false);
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let max = it.max_per_side();
                        ui.label(RichText::new(format!("Prefixes {}/{max}", it.prefixes())).size(12.0).color(DIM));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("Suffixes {}/{max}", it.suffixes())).size(12.0).color(DIM));
                        });
                    });
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    check = ui.button("Check price").on_hover_text("Search the trade site from the app").clicked();
                    let hover = if it.rarity == Rarity::Unique {
                        "Opens the official trade site: non-corrupted listings, same search as the price check"
                    } else {
                        "Opens the official trade site in your browser"
                    };
                    if ui.button("Open on trade site").on_hover_text(hover).clicked() {
                        let good: Vec<bool> = c.advice.mods.iter().map(|m| m.good.is_some()).collect();
                        trade = Some(craftbench::trade::search_url(it, &c.advice.base, &self.engine.trade, &good));
                    }
                });
                if let Some(s) = status {
                    ui.add(Label::new(RichText::new(s).size(12.0).color(YELLOW)).wrap());
                }
                if let Some(r) = &entry.price {
                    price_block(ui, r, &self.engine.prices);
                }
            });
        });
        if let Some(url) = trade {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        if check {
            self.queue_price(i);
        }
    }

    fn plan(&self, ui: &mut egui::Ui, i: usize) {
        let a = &self.parsed[i].advice;
        let (fg, bg) = verdict_colors(a.verdict);
        Frame::new().fill(bg).stroke(Stroke::new(1.0, fg)).inner_margin(Margin::symmetric(18, 14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(a.verdict.label()).size(20.0).color(fg).family(bold()));
            ui.add(Label::new(RichText::new(&a.reason).color(TEXT)).wrap());
        });
        for w in &a.warnings {
            ui.add_space(4.0);
            ui.add(Label::new(RichText::new(format!("! {w}")).size(12.0).color(YELLOW)).wrap());
        }
        if a.steps.is_empty() {
            return;
        }
        for (n, s) in a.steps.iter().enumerate() {
            if n < 2 {
                ui.add_space(if n == 0 { 10.0 } else { 4.0 });
                ui.label(RichText::new(if n == 0 { "NEXT STEP" } else { "AFTER THAT, OR INSTEAD" }).size(11.0).color(DIM));
                ui.add_space(4.0);
            }
            let border = if n == 0 { CYAN } else { LINE };
            Frame::new().fill(ROW).stroke(Stroke::new(1.0, border)).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut indent = 0.0;
                ui.horizontal_top(|ui| {
                    let badge = ui.label(RichText::new(format!(" {} ", n + 1)).size(15.0).color(BG).background_color(CYAN).family(bold()));
                    indent = badge.rect.width() + ui.spacing().item_spacing.x;
                    let w = ui.available_width() - 160.0;
                    ui.allocate_ui_with_layout(Vec2::new(w.max(120.0), 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.add(Label::new(RichText::new(&s.title).size(15.0).family(bold()).color(TEXT)).wrap());
                        if !s.effect.is_empty() {
                            ui.add(Label::new(RichText::new(&s.effect).size(13.0).color(TEXT)).wrap());
                        }
                    });
                    ui.allocate_ui_with_layout(Vec2::new(150.0, 0.0), Layout::top_down(Align::Max), |ui| {
                        if !s.odds.is_empty() {
                            ui.add(Label::new(RichText::new(&s.odds).size(12.0).color(TEXT)).wrap());
                        }
                        if !s.cost.is_empty() {
                            ui.add(Label::new(RichText::new(&s.cost).size(12.0).color(YELLOW).family(bold())).wrap());
                        }
                        if !s.source.is_empty() {
                            ui.add(Label::new(RichText::new(&s.source).size(10.0).color(DIM)).wrap());
                        }
                    });
                });
                ui.horizontal_top(|ui| {
                    ui.add_space(indent);
                    ui.vertical(|ui| step_details(ui, n, s));
                });
            });
            ui.add_space(6.0);
        }
        if let Some((n, s)) = a.steps.iter().enumerate().find(|(_, s)| s.p.is_some()) {
            let p = s.p.unwrap_or(0.0) as f32;
            let estimate = if s.caveat.is_empty() { "" } else { " (estimate)" };
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(200.0, 8.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, LINE);
                let mut f = r;
                f.set_width(r.width() * p.clamp(0.0, 1.0));
                ui.painter().rect_filled(f, 0.0, GREEN);
                let what = if s.odds.contains("keeper") || s.odds.contains("junk") { "as planned" } else { "chance of a good mod" };
                ui.label(RichText::new(format!("Step {}: {:.1}% {what}{estimate}", n + 1, p * 100.0)).size(12.0).color(TEXT));
            });
        }
        if a.steps.iter().any(|s| !s.items.is_empty()) {
            ui.add_space(6.0);
            ui.label(RichText::new("After each orb, press F6 again: the plan updates.").size(11.0).color(DIM));
        }
    }
}

/// A plan step under its title: the labelled lines, the comparison table and the notes.
fn step_details(ui: &mut egui::Ui, n: usize, s: &craftbench::advice::Step) {
    if !s.wanted.is_empty() {
        let mut w: Vec<String> = s.wanted.iter().take(4).map(|(l, p)| format!("{l} {:.1}%", p * 100.0)).collect();
        if s.wanted.len() > 4 {
            w.push(format!("+{} more", s.wanted.len() - 4));
        }
        tag_line(ui, "WANTED", DIM, &w.join(" · "));
    }
    if !s.hit.is_empty() {
        tag_line(ui, "HIT", GREEN, &s.hit);
    }
    if !s.miss.is_empty() {
        tag_line(ui, "MISS", RED, &s.miss);
    }
    if !s.options.is_empty() {
        ui.add_space(2.0);
        egui::Grid::new(("compare", n)).spacing([12.0, 2.0]).min_col_width(0.0).min_row_height(0.0).show(ui, |ui| {
            let head = |t: &str| RichText::new(t).size(10.0).color(DIM);
            ui.label(head("COMPARE"));
            ui.label(head("chance"));
            ui.label(head("each"));
            ui.label(head(&s.per));
            ui.end_row();
            for o in &s.options {
                let col = if o.picked { TEXT } else { DIM };
                let cell = |t: &str| RichText::new(t).size(11.0).color(col);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // Monospace: the space is as wide as the marker, so names line up.
                    ui.label(RichText::new(if o.picked { "> " } else { "  " }).size(11.0).color(CYAN).family(bold()));
                    ui.label(cell(&o.name));
                });
                ui.label(cell(&o.chance.map_or("?".into(), |p| format!("{:.1}%", p * 100.0))));
                ui.label(cell(&o.each));
                ui.label(cell(&o.per));
                ui.end_row();
            }
        });
    }
    for t in s.notes.iter().chain(std::iter::once(&s.caveat).filter(|c| !c.is_empty())) {
        ui.add(Label::new(RichText::new(t).size(12.0).color(DIM)).wrap());
    }
}

/// A small coloured label (like PREFIX/SUFFIX in the item panel) and its text.
fn tag_line(ui: &mut egui::Ui, tag: &str, col: Color32, text: &str) {
    ui.horizontal_top(|ui| {
        ui.add_sized([56.0, 16.0], Label::new(RichText::new(tag).size(10.0).color(col)));
        ui.add(Label::new(RichText::new(text).size(12.0).color(TEXT)).wrap());
    });
}

/// Last price check: matches, up to 8 cheapest listings, median of the cheapest 5.
fn price_block(ui: &mut egui::Ui, r: &price::PriceResult, prices: &craftbench::data::Prices) {
    ui.add_space(8.0);
    let mut head = format!("PRICE · {} matches", r.total);
    if r.relaxed {
        head.push_str(" · similar items (relaxed)");
    }
    ui.label(RichText::new(head).size(11.0).color(DIM));
    if let Some(n) = &r.note {
        ui.add(Label::new(RichText::new(n).size(11.0).color(YELLOW)).wrap());
    }
    let left_out = r.listings.iter().filter(|l| price::to_div(l, prices).is_none()).count();
    let mut t = String::new();
    if let Some(m) = price::median_div(&r.listings, prices) {
        ui.label(RichText::new(format!("~{m:.2} div")).size(18.0).color(GREEN).family(bold()));
        t.push_str("median of the 5 cheapest");
    }
    if left_out > 0 {
        t.push_str(&format!(" ({left_out} in other currencies left out)"));
    }
    if !t.is_empty() {
        ui.label(RichText::new(t.trim_start()).size(11.0).color(DIM));
    }
    for l in r.listings.iter().take(8) {
        let div = price::to_div(l, prices).map_or("  (not converted)".into(), |d| format!("  ~{d:.2} div"));
        ui.label(RichText::new(format!("{} {}{div}", l.amount, l.currency)).size(13.0).color(TEXT));
    }
    ui.label(RichText::new(format!("checked {}", price::age(r.checked))).size(11.0).color(DIM));
}

fn mod_row(ui: &mut egui::Ui, kind: &str, kind_col: Color32, text: &str, tier: Option<u32>, good: bool) {
    let resp = ui.horizontal(|ui| {
        ui.add_sized([64.0, 18.0], Label::new(RichText::new(kind.to_uppercase()).size(10.0).color(kind_col)));
        let w = ui.available_width() - 44.0;
        ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
            let mut t = RichText::new(text).size(14.0).color(if kind == "open" { DIM } else { TEXT });
            if kind == "open" {
                t = t.italics();
            }
            if good {
                t = t.color(GREEN);
            }
            ui.add(Label::new(t).wrap());
        });
        if let Some(t) = tier {
            ui.label(RichText::new(format!(" T{t} ")).size(11.0).color(BG).background_color(CYAN).family(bold()));
        }
    });
    let (r, full) = (resp.response.rect, ui.max_rect());
    ui.painter().line_segment([Pos2::new(full.left(), r.bottom() + 3.0), Pos2::new(full.right(), r.bottom() + 3.0)], Stroke::new(1.0, LINE));
    ui.add_space(7.0);
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("jbm".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"))));
    fonts.font_data.insert("jbm-bold".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"))));
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(fam).or_default().insert(0, "jbm".into());
    }
    let mut b = vec!["jbm-bold".to_string()];
    b.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(bold(), b);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = BG;
        v.override_text_color = Some(TEXT);
        v.widgets.inactive.weak_bg_fill = ROW_SEL;
        v.widgets.inactive.bg_fill = ROW_SEL;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x12, 0x2a, 0x44);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, CYAN);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(0x12, 0x30, 0x4a);
    });
}

// ---------- capture: one F6 = one Ctrl+Alt+C + one clipboard read ----------

/// `capture.log` beside bag.json: one line per F6 press.
fn capture_log_path() -> Option<PathBuf> {
    bag::default_path().map(|p| p.with_file_name("capture.log"))
}

/// Unix seconds and the UTC time of day, for the capture log.
#[cfg(windows)]
fn log_time() -> String {
    let t = price::now();
    let d = t % 86_400;
    format!("{t} ({:02}:{:02}:{:02} UTC)", d / 3600, d % 3600 / 60, d % 60)
}

/// Append one line; past 200 KB keep only the last 100 KB (from a line start).
#[cfg(windows)]
fn append_capture_log(line: &str) {
    use std::io::Write;
    let Some(p) = capture_log_path() else { return };
    let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{line}");
    }
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 200_000) {
        if let Ok(data) = std::fs::read(&p) {
            let tail = &data[data.len().saturating_sub(100_000)..];
            let start = tail.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
            let _ = std::fs::write(&p, &tail[start..]);
        }
    }
}

#[cfg(windows)]
mod win {
    use std::time::{Duration, Instant};
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows::core::{w, BOOL, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM};
    use windows::Win32::System::Threading::{CreateMutexW, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
        VIRTUAL_KEY, VK_CONTROL, VK_F6, VK_MENU,
    };

    const VK_C: VIRTUAL_KEY = VIRTUAL_KEY(0x43);

    /// The single-instance mutex, held for the whole process (0 = not held).
    static MUTEX: AtomicIsize = AtomicIsize::new(0);

    /// Take the single-instance mutex; false if another copy holds it. With `wait` (a copy the
    /// updater just started) it retries for up to 3 s while the old copy exits; otherwise it checks
    /// once. Access denied means an elevated copy holds it. Other errors fail open.
    pub fn claim_single_instance(wait: bool) -> bool {
        if MUTEX.load(Ordering::SeqCst) != 0 {
            return true;
        }
        for attempt in 0..if wait { 30 } else { 1 } {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(100));
            }
            match unsafe { CreateMutexW(None, false, w!("Local\\craftbench-single-instance")) } {
                Ok(h) if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS => {
                    let _ = unsafe { CloseHandle(h) };
                }
                Ok(h) => {
                    MUTEX.store(h.0 as isize, Ordering::SeqCst);
                    return true;
                }
                Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {}
                Err(_) => return true,
            }
        }
        false
    }

    /// Let go of the mutex so the freshly started new exe can take it.
    pub fn release_single_instance() {
        let h = MUTEX.swap(0, Ordering::SeqCst);
        if h != 0 {
            let _ = unsafe { CloseHandle(HANDLE(h as *mut _)) };
        }
    }

    /// The window's process runs an exe with the same file name as ours (case-insensitive).
    fn same_exe_name(hwnd: HWND, own: &str) -> bool {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return false };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.is_ok();
        let _ = unsafe { CloseHandle(process) };
        let path = String::from_utf16_lossy(&buf[..if ok { len as usize } else { 0 }]);
        path.rsplit(['\\', '/']).next().is_some_and(|name| name.eq_ignore_ascii_case(own))
    }

    /// EnumWindows state: our exe's file name in, the found window out.
    struct Search {
        own: String,
        found: isize,
    }

    unsafe extern "system" fn find_craftbench(hwnd: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut buf = [0u16; 64];
        let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
        let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        // "Craftbench 1.5.3": the name, a space, then a version digit.
        let ours = title.strip_prefix("Craftbench ").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
        if ours && unsafe { IsWindowVisible(hwnd) }.as_bool() && same_exe_name(hwnd, &search.own) {
            search.found = hwnd.0 as isize;
            return false.into();
        }
        true.into()
    }

    /// Restore (if minimised) and raise the other copy's window.
    pub fn focus_other_copy() {
        let Some(own) = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())) else { return };
        let mut search = Search { own, found: 0 };
        let _ = unsafe { EnumWindows(Some(find_craftbench), LPARAM(&mut search as *mut Search as isize)) };
        if search.found != 0 {
            let hwnd = HWND(search.found as *mut _);
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    /// The key is down right now (physically or from injected input).
    fn is_down(vk: VIRTUAL_KEY) -> bool {
        (unsafe { GetAsyncKeyState(vk.0 as i32) } as u16) & 0x8000 != 0
    }

    /// One key event in its own SendInput call, with the virtual key and its scan code
    /// (games reading raw input see the scan code), then `hold` ms. Returns SendInput's result.
    fn send(vk: VIRTUAL_KEY, up: bool, hold: u64) -> u32 {
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        std::thread::sleep(Duration::from_millis(hold));
        sent
    }

    fn foreground_title() -> String {
        let mut buf = [0u16; 256];
        let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut buf) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// Sends Ctrl+Alt+C once (every key-up always sent), waits up to 1000 ms for the
    /// clipboard sequence number to change (not a clipboard read), then reads the
    /// clipboard once. Each press appends one line to capture.log.
    pub fn copy_item() -> Result<String, String> {
        // Only the game's title is logged; F6 elsewhere must not record what is open.
        let title = foreground_title();
        let window = if title.contains("Path of Exile") { format!("{title:?}") } else { "other".into() };
        let mut log = format!("{} window={window}", crate::log_time());
        let result = copy(&mut log);
        match &result {
            // Only item text is quoted; anything else copied (a password, say) is only counted.
            Ok(text) if craftbench::item::parse(text).is_ok() => {
                let first = text.lines().next().unwrap_or("").chars().take(80).collect::<String>();
                log.push_str(&format!(" parsed=true first={first:?}"));
            }
            Ok(text) => log.push_str(&format!(" parsed=false text_len={}", text.chars().count())),
            Err(e) => log.push_str(&format!(" error={e:?}")),
        }
        crate::append_capture_log(&log);
        result
    }

    fn copy(log: &mut String) -> Result<String, String> {
        // The handler fires on F6's release; if it still reads as down, give it one short moment.
        if is_down(VK_F6) {
            std::thread::sleep(Duration::from_millis(30));
        }
        log.push_str(&format!(" down: f6={} ctrl={} alt={} c={}", is_down(VK_F6), is_down(VK_CONTROL), is_down(VK_MENU), is_down(VK_C)));
        let before = unsafe { GetClipboardSequenceNumber() };
        // The game samples keys once per frame: C is held 60 ms so a slow frame still sees it.
        let sent_at = Instant::now();
        let sends: Vec<u32> = [(VK_CONTROL, false, 30), (VK_MENU, false, 30), (VK_C, false, 60), (VK_C, true, 20), (VK_MENU, true, 20), (VK_CONTROL, true, 0)]
            .into_iter()
            .map(|(vk, up, hold)| send(vk, up, hold))
            .collect();
        log.push_str(&format!(" sendinput={sends:?} send_ms={}", sent_at.elapsed().as_millis()));
        if sends.iter().any(|&n| n != 1) {
            log.push_str(" clipboard=not polled");
            return Err("Could not send Ctrl+Alt+C (blocked by another program?).".into());
        }
        let start = Instant::now();
        while unsafe { GetClipboardSequenceNumber() } == before {
            if start.elapsed() > Duration::from_millis(1000) {
                log.push_str(" clipboard=unchanged after 1000ms");
                return Err("Nothing copied: hover an item in the game, then press F6.".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        log.push_str(&format!(" clipboard=changed after {}ms", start.elapsed().as_millis()));
        arboard::Clipboard::new().and_then(|mut cb| cb.get_text()).map_err(|e| format!("Clipboard: {e}"))
    }
}

#[cfg(windows)]
type HeldHotkey = (global_hotkey::GlobalHotKeyManager, global_hotkey::hotkey::HotKey);

#[cfg(windows)]
fn register_hotkey(tx: Sender<Result<String, String>>, ctx: Arc<OnceLock<egui::Context>>) -> (Option<HeldHotkey>, String) {
    use global_hotkey::hotkey::{Code, HotKey};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use std::sync::atomic::{AtomicBool, Ordering};
    let manager = match GlobalHotKeyManager::new() {
        Ok(m) => m,
        Err(e) => return (None, format!("F6 not registered ({e}): use Paste")),
    };
    let hk = HotKey::new(None, Code::F6);
    if let Err(e) = manager.register(hk) {
        return (None, format!("F6 not registered ({e}). Another program (often a second Craftbench) holds F6: close it, then press Retry F6. Paste still works."));
    }
    let id = hk.id();
    let busy = Arc::new(AtomicBool::new(false));
    GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
        // Act on the release, so F6 is no longer held when Ctrl+Alt+C is sent.
        if ev.id != id || ev.state != HotKeyState::Released {
            return;
        }
        if busy.swap(true, Ordering::SeqCst) {
            // Nothing is sent to the game for this press.
            append_capture_log(&format!("{} skipped: capture in progress", log_time()));
            return;
        }
        let (tx, ctx, busy) = (tx.clone(), ctx.clone(), busy.clone());
        std::thread::spawn(move || {
            let _ = tx.send(win::copy_item());
            busy.store(false, Ordering::SeqCst);
            if let Some(c) = ctx.get() {
                c.request_repaint();
            }
        });
    }));
    (Some((manager, hk)), "F6 ready".into())
}

fn main() -> eframe::Result {
    // One copy only: a second launch raises the first copy's window and exits.
    #[cfg(windows)]
    {
        // `--after-update`: the old copy is still exiting, so wait for the mutex.
        let after_update = std::env::args().any(|a| a == "--after-update");
        if !win::claim_single_instance(after_update) {
            win::focus_other_copy();
            return Ok(());
        }
        update::sweep_leftovers();
    }
    let (tx, rx) = channel();
    let ctx_cell: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    // The closure owns the hotkey manager. Each call unregisters F6 and drops the old
    // manager; `true` then registers F6 again (Retry F6), `false` leaves it free.
    #[cfg(windows)]
    let mut register = {
        let ctx = ctx_cell.clone();
        let mut held: Option<HeldHotkey> = None;
        move |again: bool| {
            if let Some((m, hk)) = held.take() {
                let _ = m.unregister(hk);
            }
            if !again {
                return "F6 released for the update".to_string();
            }
            let (h, status) = register_hotkey(tx.clone(), ctx.clone());
            held = h;
            status
        }
    };
    // A just-updated instance may start before the old one has freed F6: retry briefly.
    // This only registers the hotkey; nothing is sent to the game.
    #[cfg(windows)]
    let hotkey = {
        let mut status = register(true);
        for _ in 0..5 {
            if status.starts_with("F6 ready") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
            status = register(true);
        }
        status
    };
    #[cfg(not(windows))]
    let hotkey = {
        drop(tx);
        "F6 hotkey is Windows-only: use Paste".to_string()
    };
    let mut app = App::new(rx, hotkey, ctx_cell.clone());
    #[cfg(windows)]
    {
        app.retry_hotkey = Some(Box::new(register));
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("Craftbench ", env!("CARGO_PKG_VERSION")))
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("embedded icon.png"))
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([1000.0, 600.0]),
        ..Default::default()
    };
    eframe::run_ui_native("craftbench", options, move |ui, _frame| {
        let _ = ctx_cell.set(ui.ctx().clone());
        app.ui(ui);
    })
}
