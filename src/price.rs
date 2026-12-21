//! Live prices from the official trade site: item price checks (search + fetch) and
//! currency-exchange prices, plus poe.ninja and the update check. One worker thread
//! sends every request in order and obeys the trade site's rate-limit headers per
//! endpoint. Nothing here touches the game.

use crate::data::{Ninja, NinjaResults, Prices};
use crate::trade::{encode, LEAGUE};
use crate::update::{self, Release};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const API: &str = "https://www.pathofexile.com/api/trade2";
const UA: &str = concat!("craftbench/", env!("CARGO_PKG_VERSION"), " (+https://github.com/nullhex-io/craftbench)");
const NINJA: &str = "https://poe.ninja/poe2/api/economy/stash/current/item/overview";
/// poe.ninja unique overviews. Relics are left out: their type name is not known.
pub const NINJA_TYPES: [&str; 7] = ["UniqueArmours", "UniqueWeapons", "UniqueAccessories", "UniqueJewels", "UniqueFlasks", "UniqueCharms", "UniqueTablets"];
/// Key of the status line for poe.ninja refreshes.
pub const NINJA_KEY: &str = "ninja";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Listing {
    pub amount: f64,
    /// Trade currency id as listed ("exalted", "divine", "chaos", ...).
    pub currency: String,
}

/// What a price check searched: the item itself, or white copies of its base (CHANCE).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SearchKind {
    #[default]
    Item,
    Base,
}

/// Last price check of a bag item.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PriceResult {
    pub total: u64,
    /// Cheapest first, up to 10.
    pub listings: Vec<Listing>,
    /// Found with the relaxed "check similar" query.
    pub relaxed: bool,
    /// Something to know about this result (e.g. the relaxed retry failed).
    #[serde(default)]
    pub note: Option<String>,
    /// Unix seconds.
    pub checked: u64,
    /// Results saved before this field existed were item searches.
    #[serde(default)]
    pub kind: SearchKind,
}

/// "fetched HH:MM" in local time, with "D Mon" before the time when not today.
pub fn fetched_text(at: u64) -> String {
    let ((y, mo, d, h, mi), today) = (local(at), local(now()));
    if (y, mo, d) == (today.0, today.1, today.2) {
        format!("fetched {h:02}:{mi:02}")
    } else {
        let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(mo as usize).clamp(1, 12) - 1];
        format!("fetched {d} {mon} {h:02}:{mi:02}")
    }
}

/// Unix seconds as local (year, month, day, hour, minute); UTC off Windows.
fn local(at: u64) -> (i64, u32, u32, u32, u32) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let t = (at + 11_644_473_600) * 10_000_000;
        let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut utc, mut loc) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        if unsafe { FileTimeToSystemTime(&ft, &mut utc).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc)) }.is_ok() {
            return (loc.wYear as i64, loc.wMonth as u32, loc.wDay as u32, loc.wHour as u32, loc.wMinute as u32);
        }
    }
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let (z, s) = ((at / 86_400) as i64 + 719_468, at % 86_400);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + z.div_euclid(146_097) * 400 + (m <= 2) as i64;
    (y, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32, (s / 3600) as u32, (s % 3600 / 60) as u32)
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "5m ago", "3h ago", "2d ago".
pub fn age(at: u64) -> String {
    let m = now().saturating_sub(at) / 60;
    match m {
        0..60 => format!("{m}m ago"),
        60..2880 => format!("{}h ago", m / 60),
        _ => format!("{}d ago", m / 1440),
    }
}

/// Listings from a trade2 fetch response, in the order returned.
pub fn parse_fetch(v: &Value) -> Vec<Listing> {
    v["result"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let p = &r["listing"]["price"];
            Some(Listing { amount: p["amount"].as_f64()?, currency: p["currency"].as_str()?.to_string() })
        })
        .collect()
}

/// Listing price in divines (Divine, Exalted and Chaos only).
pub fn to_div(l: &Listing, prices: &Prices) -> Option<f64> {
    let name = match l.currency.as_str() {
        "divine" => "Divine Orb",
        "exalted" => "Exalted Orb",
        "chaos" => "Chaos Orb",
        _ => return None,
    };
    Some(l.amount * prices.price(name)?)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(v[n / 2]),
        _ => Some((v[n / 2 - 1] + v[n / 2]) / 2.0),
    }
}

/// Median divine value of the 5 cheapest convertible listings.
pub fn median_div(listings: &[Listing], prices: &Prices) -> Option<f64> {
    let mut v: Vec<f64> = listings.iter().filter_map(|l| to_div(l, prices)).collect();
    v.sort_by(f64::total_cmp);
    v.truncate(5);
    median(v)
}

/// Price per item from a currency-exchange response, converted with `rate` (currency
/// id -> unit). After conversion it ignores prices of `absurd` or more (5555 exalted in
/// the result unit); zero, negative and non-finite amounts are skipped.
///
/// The price is the median of the 4 cheapest listings of the cheapest group: the lowest
/// price that at least 2 other listings sit within twice of. One or two fake cheap
/// listings below half the real price are passed over, and so are overpriced
/// placeholder listings above the real sellers. With no such group (a thin market),
/// the median of them all.
pub fn exchange_median(v: &Value, rate: &dyn Fn(&str) -> Option<f64>, absurd: f64) -> Option<f64> {
    let results: Vec<&Value> = match &v["result"] {
        Value::Object(m) => m.values().collect(),
        Value::Array(a) => a.iter().collect(),
        _ => vec![],
    };
    let mut per: Vec<f64> = results
        .iter()
        .filter_map(|r| {
            let o = &r["listing"]["offers"][0];
            let (pay, items) = (o["exchange"]["amount"].as_f64()?, o["item"]["amount"].as_f64()?);
            let p = pay / items * rate(o["exchange"]["currency"].as_str()?)?;
            (pay > 0.0 && items > 0.0 && p.is_finite() && p > 0.0 && p < absurd).then_some(p)
        })
        .collect();
    per.sort_by(f64::total_cmp);
    let group = |i: usize| per[i..].iter().take_while(|&&p| p <= per[i] * 2.0).take(4).copied().collect::<Vec<f64>>();
    match (0..per.len()).map(group).find(|g| g.len() >= 3) {
        Some(g) => median(g),
        None => median(per),
    }
}

/// Limits per endpoint, learned from the X-Rate-Limit-* headers of every response.
#[derive(Default)]
struct Limiter {
    windows: HashMap<&'static str, Vec<Window>>,
    sent: HashMap<&'static str, Vec<Instant>>,
    blocked_until: Option<Instant>,
}

/// One rule ("max:period") with the server's state for that same rule, if reported.
struct Window {
    max: u32,
    period: u64,
    /// Server-reported hits and when they were reported.
    hits: Option<(u32, Instant)>,
}

impl Limiter {
    /// How long until a request to `ep` stays inside every window.
    fn wait(&self, ep: &'static str) -> Duration {
        let now = Instant::now();
        let mut until = self.blocked_until.unwrap_or(now);
        // Until the first response teaches the real rules: the tightest seen (exchange).
        let defaults = [(5, 15), (10, 90), (30, 300)].map(|(max, period)| Window { max, period, hits: None });
        let windows = self.windows.get(ep).map_or(&defaults[..], Vec::as_slice);
        let sent = self.sent.get(ep).map(Vec::as_slice).unwrap_or(&[]);
        for w in windows {
            let p = Duration::from_secs(w.period);
            let recent: Vec<&Instant> = sent.iter().filter(|t| now.duration_since(**t) < p).collect();
            if w.max > 0 && recent.len() as u32 >= w.max {
                until = until.max(*recent[recent.len() - w.max as usize] + p);
            }
            // Keep one request spare for the player's own browser on the same IP.
            if let Some((hits, at)) = w.hits {
                if hits + 1 >= w.max {
                    until = until.max(at + p);
                }
            }
        }
        until.saturating_duration_since(now)
    }

    fn block(&mut self, secs: u64) {
        let t = Instant::now() + Duration::from_secs(secs);
        self.blocked_until = Some(self.blocked_until.map_or(t, |b| b.max(t)));
    }

    fn sent(&mut self, ep: &'static str) {
        let v = self.sent.entry(ep).or_default();
        v.retain(|t| t.elapsed() < Duration::from_secs(7200));
        v.push(Instant::now());
    }

    /// Rules and states are paired per rule name, in header order.
    fn learn(&mut self, ep: &'static str, header: &dyn Fn(&str) -> Option<String>) {
        let Some(names) = header("x-rate-limit-rules") else { return };
        let nums = |s: &str| s.split(':').filter_map(|x| x.trim().parse().ok()).collect::<Vec<u64>>();
        let mut windows = vec![];
        for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            let rules = header(&format!("x-rate-limit-{name}")).unwrap_or_default();
            let states = header(&format!("x-rate-limit-{name}-state")).unwrap_or_default();
            let mut states = states.split(',').map(nums);
            for rule in rules.split(',').map(nums) {
                let state = states.next();
                let [max, period, ..] = rule[..] else { continue };
                let hits = match state.as_deref() {
                    Some(&[hits, sp, penalty, ..]) => {
                        // An active penalty counts whatever its period; hits only for the same rule.
                        if penalty > 0 {
                            self.block(penalty);
                        }
                        (sp == period).then(|| (hits as u32, Instant::now()))
                    }
                    _ => None,
                };
                windows.push(Window { max: max as u32, period, hits });
            }
        }
        if !windows.is_empty() {
            self.windows.insert(ep, windows);
        }
    }
}

pub enum Job {
    /// Price check of a bag item; `key` is the entry's raw text.
    Item { key: String, query: Value, relaxed: Value, kind: SearchKind },
    /// Exchange prices: (item name, exchange id).
    Currency(Vec<(String, String)>),
    /// All poe.ninja unique overviews.
    Ninja,
    /// Ask GitHub for the latest release (once per start).
    CheckUpdate,
    /// Download and verify this release (the player clicked Update).
    Update(Release),
}

pub enum Update {
    /// Progress text for an item key, or "prices" for exchange refreshes; empty clears it.
    Status { key: String, text: String },
    Item { key: String, result: Result<PriceResult, String> },
    /// Live price of one item in divines.
    Currency { name: String, div: f64 },
    /// An exchange refresh finished; the last error, if any.
    CurrencyDone { error: Option<String> },
    /// A poe.ninja refresh: per type, its lines or an error (merged into the cache).
    Ninja(NinjaResults),
    /// The latest GitHub release, or why the check failed.
    Latest(Result<Release, String>),
    /// The downloaded and verified exe, or why the update failed.
    Downloaded(Result<PathBuf, String>),
}

/// Key of the status line for exchange refreshes.
pub const PRICES_KEY: &str = "prices";

struct Net {
    agent: ureq::Agent,
    lim: Limiter,
    tx: Sender<Update>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Divines per Exalted Orb, for converting exchange listings.
    ex_div: f64,
}

/// Start the worker thread. `wake` asks the UI to repaint; `ex_div` is the
/// current Exalted Orb price in divines.
pub fn spawn(rx: Receiver<Job>, tx: Sender<Update>, wake: Arc<dyn Fn() + Send + Sync>, ex_div: f64) {
    std::thread::spawn(move || {
        let agent = ureq::AgentBuilder::new().user_agent(UA).timeout(Duration::from_secs(20)).build();
        let mut n = Net { agent, lim: Limiter::default(), tx, wake, ex_div };
        for job in rx {
            match job {
                Job::Item { key, query, relaxed, kind } => {
                    let result = n.item(&key, &query, &relaxed).map(|r| PriceResult { kind, ..r });
                    n.send(Update::Item { key, result });
                }
                Job::Currency(items) => {
                    let mut error = None;
                    for (name, id) in items {
                        if let Err(e) = n.currency(&name, &id) {
                            error = Some(format!("{name}: {e}"));
                            // Others would be converted with a stale Exalted rate.
                            if id == "divine" {
                                error = Some(format!("{name}: {e}; other prices not refreshed"));
                                break;
                            }
                        }
                    }
                    n.send(Update::CurrencyDone { error });
                }
                Job::Ninja => {
                    let result = n.ninja();
                    n.send(Update::Ninja(result));
                }
                Job::CheckUpdate => n.send(Update::Latest(update::latest(&n.agent))),
                Job::Update(r) => {
                    // On its own thread: price checks must not wait behind an 18 MB download.
                    let (agent, tx, wake) = (n.agent.clone(), n.tx.clone(), n.wake.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(Update::Downloaded(update::download(&agent, &r)));
                        wake();
                    });
                }
            }
        }
    });
}

impl Net {
    fn send(&self, u: Update) {
        let _ = self.tx.send(u);
        (self.wake)();
    }

    /// Every poe.ninja unique type, 2 s apart; each succeeds or fails on its own.
    fn ninja(&self) -> NinjaResults {
        let mut out = vec![];
        for (i, t) in NINJA_TYPES.iter().enumerate() {
            if i > 0 {
                std::thread::sleep(Duration::from_secs(2));
            }
            self.status(NINJA_KEY, format!("poe.ninja {}/{}", i + 1, NINJA_TYPES.len()));
            let body = self.agent.get(NINJA).query("league", LEAGUE).query("type", t).call().map_err(|e| e.to_string()).and_then(|r| r.into_string().map_err(|e| e.to_string()));
            out.push((t.to_string(), body.and_then(|b| Ninja::parse(&b))));
        }
        out
    }

    fn status(&self, key: &str, text: String) {
        self.send(Update::Status { key: key.into(), text });
    }

    /// One request within the limits; on 429 waits out Retry-After and tries once more.
    fn call(&mut self, ep: &'static str, key: &str, req: &dyn Fn(&ureq::Agent) -> Result<ureq::Response, Box<ureq::Error>>) -> Result<Value, String> {
        for attempt in 0..2 {
            loop {
                let w = self.lim.wait(ep);
                if w.is_zero() {
                    break;
                }
                self.status(key, format!("price check queued, {}s", w.as_secs() + 1));
                std::thread::sleep(w.min(Duration::from_secs(1)));
            }
            self.status(key, "checking price...".into());
            self.lim.sent(ep);
            match req(&self.agent).map_err(|e| *e) {
                Ok(r) => {
                    self.lim.learn(ep, &|h| r.header(h).map(str::to_string));
                    return r.into_json().map_err(|e| format!("bad reply: {e}"));
                }
                Err(ureq::Error::Status(429, r)) => {
                    self.lim.learn(ep, &|h| r.header(h).map(str::to_string));
                    self.lim.block(r.header("retry-after").and_then(|s| s.trim().parse().ok()).unwrap_or(60));
                    if attempt == 1 {
                        return Err("rate limited by the trade site; try later".into());
                    }
                }
                Err(ureq::Error::Status(code, r)) => {
                    self.lim.learn(ep, &|h| r.header(h).map(str::to_string));
                    let body: String = r.into_string().unwrap_or_default().chars().take(160).collect();
                    return Err(format!("trade site returned {code}: {body}"));
                }
                Err(e) => return Err(format!("network: {e}")),
            }
        }
        Err("rate limited by the trade site; try later".into())
    }

    fn search(&mut self, key: &str, q: &Value) -> Result<Value, String> {
        let url = format!("{API}/search/poe2/{}", encode(LEAGUE));
        self.call("search", key, &|a| a.post(&url).send_json(q.clone()).map_err(Box::new))
    }

    /// Search, then "check similar" once with the relaxed query if under 3 results,
    /// then fetch the 10 cheapest.
    fn item(&mut self, key: &str, query: &Value, relaxed: &Value) -> Result<PriceResult, String> {
        let total = |v: &Value| v["total"].as_u64().unwrap_or(0);
        let mut r = self.search(key, query)?;
        let mut was_relaxed = false;
        let mut note = None;
        // A query with nothing to relax (a white base) is not searched twice.
        if total(&r) < 3 && relaxed != query {
            match self.search(key, relaxed) {
                Ok(r2) if total(&r2) > total(&r) => {
                    r = r2;
                    was_relaxed = true;
                }
                Ok(_) => {}
                Err(e) => note = Some(format!("relaxed search failed: {e}")),
            }
        }
        let ids: Vec<&str> = r["result"].as_array().into_iter().flatten().filter_map(Value::as_str).take(10).collect();
        let listings = if ids.is_empty() {
            vec![]
        } else {
            let url = format!("{API}/fetch/{}?query={}&realm=poe2", ids.join(","), r["id"].as_str().unwrap_or(""));
            parse_fetch(&self.call("fetch", key, &|a| a.get(&url).call().map_err(Box::new))?)
        };
        Ok(PriceResult { total: total(&r), listings, relaxed: was_relaxed, note, checked: now(), kind: SearchKind::Item })
    }

    /// Exchange price of one item. "divine" is bought with exalted and sets the
    /// Exalted Orb price; others are bought with exalted or divine.
    fn currency(&mut self, name: &str, id: &str) -> Result<(), String> {
        let divine = id == "divine";
        let have = if divine { json!(["exalted"]) } else { json!(["exalted", "divine"]) };
        let body = json!({
            "query": { "status": { "option": "online" }, "have": have, "want": [id] },
            "sort": { "have": "asc" },
            "engine": "new",
        });
        let url = format!("{API}/exchange/poe2/{}", encode(LEAGUE));
        let v = self.call("exchange", PRICES_KEY, &|a| a.post(&url).send_json(body.clone()).map_err(Box::new))?;
        if divine {
            let ex = exchange_median(&v, &|c| (c == "exalted").then_some(1.0), 5555.0).ok_or("no listings")?;
            self.ex_div = 1.0 / ex;
            self.send(Update::Currency { name: "Exalted Orb".into(), div: self.ex_div });
        } else {
            let ex_div = self.ex_div;
            let rate = move |c: &str| match c {
                "divine" => Some(1.0),
                "exalted" => Some(ex_div),
                _ => None,
            };
            let div = exchange_median(&v, &rate, 5555.0 * ex_div).ok_or("no listings")?;
            self.send(Update::Currency { name: name.into(), div });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_pair_with_their_own_state() {
        let headers = |acct_hits: u32| {
            move |h: &str| -> Option<String> {
                // Header names are case-insensitive, as in ureq.
                Some(match h.to_ascii_lowercase().as_str() {
                    "x-rate-limit-rules" => "Ip,Account".into(),
                    "x-rate-limit-ip" => "15:60:120".into(),
                    "x-rate-limit-ip-state" => "1:60:0".into(),
                    "x-rate-limit-account" => "3:60:600".into(),
                    "x-rate-limit-account-state" => format!("{acct_hits}:60:0"),
                    _ => return None,
                })
            }
        };
        let mut l = Limiter::default();
        l.learn("search", &headers(2));
        // Account allows 3 per 60 s and reports 2: with one spare kept, the next send waits.
        assert!(l.wait("search") > Duration::from_secs(50));
        let mut l = Limiter::default();
        l.learn("search", &headers(1));
        assert_eq!(l.wait("search"), Duration::ZERO);
    }
}
