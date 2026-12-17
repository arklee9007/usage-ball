use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone, Utc};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path, time::Duration as Wait};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub alias: Option<String>,
    pub plan: Option<String>,
    #[serde(default)]
    pub plan_expires_on: Option<NaiveDate>,
    #[serde(default)]
    pub reset_count: Option<u64>,
    #[serde(default)]
    pub profiles: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ManualExpiry {
    pub mode: String, // "monthly" | "fixed" | "none"
    #[serde(default)]
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub day: Option<u8>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountExpiryItem {
    pub agent: String,
    pub key: String,
    pub label: String,
    pub alias: Option<String>,
    pub api_expires_on: Option<NaiveDate>,
    pub resolved_expires_on: Option<NaiveDate>,
    pub manual: Option<ManualExpiry>,
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(28)
}

pub fn resolve_manual_expiry(rule: &ManualExpiry, today: NaiveDate) -> Option<NaiveDate> {
    match rule.mode.as_str() {
        "fixed" => rule.date,
        "monthly" => {
            let day = rule
                .day
                .map(|d| d.clamp(1, 31) as u32)
                .or_else(|| rule.date.map(|d| d.day()))?;
            if let Some(anchor) = rule.date.filter(|&d| d >= today) {
                return Some(anchor);
            }
            let (mut y, mut m) = match rule.date {
                Some(anchor) => (anchor.year(), anchor.month()),
                None => (today.year(), today.month()),
            };
            for _ in 0..2400 {
                let d = day.min(days_in_month(y, m));
                let candidate = NaiveDate::from_ymd_opt(y, m, d)?;
                if candidate >= today {
                    return Some(candidate);
                }
                if m == 12 {
                    y += 1;
                    m = 1;
                } else {
                    m += 1;
                }
            }
            None
        }
        _ => None,
    }
}

pub fn default_manual_expiry(_agent: &str, _id: &Identity) -> Option<ManualExpiry> {
    None
}

pub fn manual_expiries(c: &Connection) -> BTreeMap<String, ManualExpiry> {
    get(c, "manual-expiry").unwrap_or_default()
}

pub fn set_manual_expiry(
    c: &mut Connection,
    agent: &str,
    key: &str,
    rule: ManualExpiry,
) -> Result<()> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut map: BTreeMap<String, ManualExpiry> = get(&tx, "manual-expiry").unwrap_or_default();
    map.insert(format!("{agent}/{key}"), rule);
    set(&tx, "manual-expiry", &map)?;
    tx.commit()?;
    Ok(())
}

fn effective_manual_expiry(
    map: &BTreeMap<String, ManualExpiry>,
    agent: &str,
    id: &Identity,
) -> Option<ManualExpiry> {
    map.get(&format!("{agent}/{}", id.key))
        .cloned()
        .or_else(|| default_manual_expiry(agent, id))
}

fn apply_manual_expiry(
    map: &BTreeMap<String, ManualExpiry>,
    agent: &str,
    id: &mut Identity,
    today: NaiveDate,
) {
    if id.plan_expires_on.is_none() {
        id.plan_expires_on = effective_manual_expiry(map, agent, id)
            .as_ref()
            .and_then(|rule| resolve_manual_expiry(rule, today));
    }
}

pub fn expiry_accounts(c: &Connection) -> Result<Vec<AccountExpiryItem>> {
    let manual_map = manual_expiries(c);
    let agy_details = agy_account_details(c);
    let today = Local::now().date_naive();
    let mut out = Vec::new();
    for agent in ["codex", "agy"] {
        let mut map = accounts(c, agent)?;
        if let Some(active) = get::<Remote>(c, &format!("active/{agent}")).and_then(|r| r.identity)
        {
            map.insert(active.key.clone(), active);
        }
        for mut id in map.into_values() {
            if agent == "agy" {
                if let Some(details) = agy_details.get(&id.key) {
                    details.apply(&mut id);
                }
            }
            let api_expires_on = id.plan_expires_on;
            let manual = effective_manual_expiry(&manual_map, agent, &id);
            let manual_resolved = manual
                .as_ref()
                .and_then(|rule| resolve_manual_expiry(rule, today));
            let resolved_expires_on = api_expires_on.or(manual_resolved);
            out.push(AccountExpiryItem {
                agent: agent.to_string(),
                key: id.key,
                label: id.label,
                alias: id.alias,
                api_expires_on,
                resolved_expires_on,
                manual,
            });
        }
    }
    Ok(out)
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgyProfiles {
    pub terminal: Option<String>,
    pub desktop: Option<String>,
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    pub remaining: Option<f64>,
    pub resets_at: Option<i64>,
    pub disabled: bool,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub name: String,
    pub short: Quota,
    pub weekly: Quota,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub agent: String,
    pub state: String,
    pub identity: Option<Identity>,
    pub checked_at: i64,
    pub quota_fetched: bool,
    pub buckets: Vec<Bucket>,
    pub official_total: Option<i64>,
    pub official_days: BTreeMap<String, i64>,
    pub usage_status: String,
}

impl Remote {
    pub fn new(agent: &str) -> Self {
        Self {
            agent: agent.into(),
            state: "pending".into(),
            identity: None,
            checked_at: Utc::now().timestamp(),
            quota_fetched: false,
            buckets: vec![],
            official_total: None,
            official_days: BTreeMap::new(),
            usage_status: "pending".into(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: String,
    pub agent: String,
    pub group: usize,
    pub pinned: bool,
    pub position: Option<[i32; 2]>,
    pub sync_minutes: u64,
    pub time_zone: String,
    pub sync_on_start: bool,
    pub opacity: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            agent: "codex".into(),
            group: 0,
            pinned: true,
            position: None,
            sync_minutes: 15,
            time_zone: String::new(),
            sync_on_start: true,
            opacity: 80,
        }
    }
}

pub fn hash(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Wait::from_secs(8))?;
    Ok(conn)
}

pub fn initialize(path: &Path) -> Result<()> {
    let conn = open(path)?;
    conn.execute_batch("
        PRAGMA journal_mode = WAL;
        CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS events(
            id TEXT PRIMARY KEY, agent TEXT NOT NULL, account TEXT NOT NULL,
            source TEXT NOT NULL, ts INTEGER NOT NULL, model TEXT NOT NULL,
            tokens INTEGER NOT NULL CHECK(tokens > 0), cost REAL
        );
        CREATE INDEX IF NOT EXISTS by_activity ON events(agent, account, ts);
        CREATE TABLE IF NOT EXISTS evidence(
            event TEXT NOT NULL, account TEXT NOT NULL, project TEXT NOT NULL,
            cost REAL, source TEXT NOT NULL, PRIMARY KEY(event, account, project, source)
        );
        CREATE TABLE IF NOT EXISTS projects(
            agent TEXT NOT NULL, path TEXT NOT NULL COLLATE NOCASE, source TEXT NOT NULL,
            first_seen INTEGER NOT NULL, PRIMARY KEY(agent, path, source)
        );
        CREATE TABLE IF NOT EXISTS files(path TEXT PRIMARY KEY, signature TEXT NOT NULL, cursor TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS other_devices(
            seq INTEGER PRIMARY KEY, agent TEXT NOT NULL, account TEXT NOT NULL,
            ts INTEGER NOT NULL, official INTEGER NOT NULL, local INTEGER NOT NULL,
            UNIQUE(agent, account, official, local)
        );
    ")?;
    Ok(())
}

pub fn get<T: serde::de::DeserializeOwned>(c: &Connection, key: &str) -> Option<T> {
    let raw: String = c
        .query_row("SELECT value FROM kv WHERE key=?1", [key], |r| r.get(0))
        .ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn set(c: &Connection, key: &str, value: &impl Serialize) -> Result<()> {
    c.execute(
        "INSERT INTO kv VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, serde_json::to_string(value)?],
    )?;
    Ok(())
}

pub fn update_settings(c: &mut Connection, update: impl FnOnce(&mut Settings)) -> Result<()> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut prefs = get(&tx, "settings").unwrap_or_default();
    update(&mut prefs);
    set(&tx, "settings", &prefs)?;
    tx.commit()?;
    Ok(())
}

pub struct Event<'a> {
    pub id: &'a str,
    pub agent: &'a str,
    pub account: &'a str,
    pub source: &'a str,
    pub ts: i64,
    pub model: &'a str,
    pub tokens: i64,
    pub cost: Option<f64>,
    pub project: &'a str,
}

pub fn append(c: &Connection, e: Event<'_>) -> Result<()> {
    if e.tokens <= 0 || !(946684800..=4102444800).contains(&e.ts) {
        return Ok(());
    }
    let cost = e.cost.filter(|n| n.is_finite() && *n >= 0.0);
    c.execute(
        "INSERT OR IGNORE INTO events VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![e.id, e.agent, e.account, e.source, e.ts, e.model, e.tokens, cost],
    )?;
    if !e.account.is_empty() || !e.project.is_empty() || cost.is_some() {
        c.execute(
            "INSERT OR IGNORE INTO evidence VALUES(?1,?2,?3,?4,?5)",
            params![e.id, e.account, e.project, cost, e.source],
        )?;
    }
    add_project(c, e.agent, e.project, "session", e.ts)
}

pub fn add_project(c: &Connection, agent: &str, path: &str, source: &str, ts: i64) -> Result<()> {
    if !path.is_empty() {
        c.execute(
            "INSERT OR IGNORE INTO projects VALUES(?1,?2,?3,?4)",
            params![agent, path, source, ts],
        )?;
    }
    Ok(())
}

pub fn save_remote(c: &mut Connection, r: &Remote) -> Result<()> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let key = format!("active/{}", r.agent);
    let previous: Option<Remote> = get(&tx, &key);
    if let Some(id) = previous.as_ref().and_then(|p| p.identity.as_ref()) {
        let identity_key = format!("identity/{}/{}", r.agent, id.key);
        if get::<Identity>(&tx, &identity_key).is_none() {
            set(&tx, &identity_key, id)?;
        }
    }
    let mut active = r.clone();
    if active.identity.is_none()
        && (active.agent == "codex" || active.state == "timeout" || active.state == "offline")
        && matches!(active.state.as_str(), "offline" | "missing" | "timeout")
    {
        active.identity = previous.and_then(|p| p.identity);
    }
    if let Some(id) = &mut active.identity {
        let identity_key = format!("identity/{}/{}", r.agent, id.key);
        if !r.quota_fetched && id.reset_count.is_none() {
            id.reset_count =
                get::<Identity>(&tx, &identity_key).and_then(|cached| cached.reset_count);
        }
        set(&tx, &identity_key, id)?;
        let cache_key = format!("quota/{}/{}", r.agent, id.key);
        if r.quota_fetched {
            set(&tx, &cache_key, &(r.checked_at, &r.buckets))?;
            tx.execute(
                "DELETE FROM kv WHERE key=?1",
                [format!("quota-corrected/{}/{}", r.agent, id.key)],
            )?;
        }
        if let Some(official) = r.official_total {
            let local: i64 = tx.query_row(
                "SELECT COALESCE(SUM(tokens),0) FROM events WHERE agent=?1 AND account=?2 AND ts<=?3",
                params![r.agent, id.key, r.checked_at], |row| row.get(0))?;
            let unscoped: i64 = tx.query_row(
                "SELECT COALESCE(SUM(tokens),0) FROM events WHERE agent=?1 AND account='' AND ts<=?2",
                params![r.agent, r.checked_at], |row| row.get(0))?;
            // An unscoped event might belong to the current account, so it cannot be assigned to
            // another device. Keep the official sample separate when the comparison is ambiguous.
            let comparable = unscoped == 0 && local <= official;
            set(
                &tx,
                &format!("usage/{}/{}", r.agent, id.key),
                &(
                    r.checked_at,
                    official,
                    local,
                    unscoped,
                    comparable,
                    &r.official_days,
                ),
            )?;
            if comparable {
                tx.execute("INSERT OR IGNORE INTO other_devices(agent,account,ts,official,local) VALUES(?1,?2,?3,?4,?5)",
                    params![r.agent, id.key, r.checked_at, official, local])?;
            }
        }
    }
    set(&tx, &key, &active)?;
    tx.commit()?;
    Ok(())
}

fn save_remote_identity_and_quota(
    tx: &Connection,
    r: &Remote,
    active: &mut Remote,
) -> Result<()> {
    if let Some(id) = &mut active.identity {
        let identity_key = format!("identity/{}/{}", r.agent, id.key);
        if !r.quota_fetched && id.reset_count.is_none() {
            id.reset_count =
                get::<Identity>(tx, &identity_key).and_then(|cached| cached.reset_count);
        }
        set(tx, &identity_key, id)?;
        let cache_key = format!("quota/{}/{}", r.agent, id.key);
        if r.quota_fetched {
            set(tx, &cache_key, &(r.checked_at, &r.buckets))?;
            tx.execute(
                "DELETE FROM kv WHERE key=?1",
                [format!("quota-corrected/{}/{}", r.agent, id.key)],
            )?;
        }
    }
    Ok(())
}

pub fn save_agy_profiles(c: &mut Connection, results: &[(String, Remote)]) -> Result<()> {
    save_agy_profiles_inner(c, results, None)
}

pub fn save_agy_profiles_with_logins(
    c: &mut Connection,
    results: &[(String, Remote)],
    actual_terminal: Option<&(String, String)>,
    actual_desktop: Option<&(String, String)>,
) -> Result<()> {
    save_agy_profiles_inner(c, results, Some((actual_terminal, actual_desktop)))
}

fn save_agy_profiles_inner(
    c: &mut Connection,
    results: &[(String, Remote)],
    actual_logins: Option<(Option<&(String, String)>, Option<&(String, String)>)>,
) -> Result<()> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut profiles: AgyProfiles = get(&tx, "agy-profiles").unwrap_or_default();
    if !results.iter().any(|(p, _)| p == "default") {
        profiles.default = None;
    }
    let mut saved: Vec<(String, Remote)> = Vec::with_capacity(results.len());
    for (profile, r) in results {
        let mut active = r.clone();
        if matches!(profile.as_str(), "terminal" | "desktop") {
            let pkey = format!("active/agy/{profile}");
            let previous: Option<Remote> = get(&tx, &pkey);
            if let Some(id) = previous.as_ref().and_then(|p| p.identity.as_ref()) {
                let identity_key = format!("identity/agy/{}", id.key);
                if get::<Identity>(&tx, &identity_key).is_none() {
                    set(&tx, &identity_key, id)?;
                }
            }
            if active.identity.is_none()
                && matches!(active.state.as_str(), "offline" | "missing" | "timeout")
            {
                active.identity = previous.and_then(|p| p.identity);
            }
            save_remote_identity_and_quota(&tx, r, &mut active)?;
            set(&tx, &pkey, &active)?;
            if actual_logins.is_none() {
                let bound = active.identity.as_ref().map(|id| id.key.clone());
                if profile == "terminal" {
                    profiles.terminal = bound;
                } else {
                    profiles.desktop = bound;
                }
            }
        } else {
            save_remote_identity_and_quota(&tx, r, &mut active)?;
            if actual_logins.is_none() {
                if active.identity.is_some() {
                    profiles.default = active.identity.as_ref().map(|id| id.key.clone());
                } else if active.state == "signed-out" {
                    profiles.default = None;
                }
            }
        }
        saved.push((profile.clone(), active));
    }
    if let Some((actual_terminal, actual_desktop)) = actual_logins {
        profiles.terminal = actual_terminal.map(|(k, _)| k.clone());
        profiles.desktop = actual_desktop.map(|(k, _)| k.clone());
        profiles.default = None;
        for (key, email) in [actual_terminal, actual_desktop].into_iter().flatten() {
            let identity_key = format!("identity/agy/{key}");
            if get::<Identity>(&tx, &identity_key).is_none() {
                set(
                    &tx,
                    &identity_key,
                    &Identity {
                        key: key.clone(),
                        label: email.clone(),
                        ..Default::default()
                    },
                )?;
            }
        }
    }
    let order = |p: &str| match p {
        "terminal" => 0,
        "desktop" => 1,
        _ => 2,
    };
    let primary = saved
        .iter()
        .filter(|(_, r)| r.state == "online")
        .min_by_key(|(p, _)| order(p))
        .or_else(|| {
            saved
                .iter()
                .filter(|(_, r)| r.identity.is_some())
                .min_by_key(|(p, _)| order(p))
        })
        .or_else(|| {
            saved
                .iter()
                .filter(|(_, r)| r.state != "signed-out")
                .min_by_key(|(p, _)| order(p))
        })
        .or_else(|| saved.first())
        .map(|(_, r)| r.clone())
        .unwrap_or_else(|| Remote::new("agy"));
    set(&tx, "active/agy", &primary)?;
    set(&tx, "agy-profiles", &profiles)?;
    tx.commit()?;
    Ok(())
}

#[derive(Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    tokens: i64,
    cost: Option<f64>,
    priced: i64,
    rows: i64,
}

impl Stats {
    fn add(&mut self, tokens: i64, cost: Option<f64>) {
        self.tokens += tokens;
        self.rows += 1;
        if let Some(n) = cost {
            self.cost = Some(self.cost.unwrap_or_default() + n);
            self.priced += 1;
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    state: String,
    identity: Option<Identity>,
    accounts: Vec<Identity>,
    current_account: Option<String>,
    historical: bool,
    attempted_at: Option<i64>,
    quota_at: Option<i64>,
    quota_corrected: bool,
    quota_estimated: bool,
    local_at: Option<i64>,
    local_source_errors: Option<u32>,
    buckets: Vec<Bucket>,
    today: Stats,
    last30: Stats,
    total: Stats,
    week: Stats,
    quota_windows: Vec<Option<QuotaWindow>>,
    first_recorded_day: Option<NaiveDate>,
    last_recorded_day: Option<NaiveDate>,
    recorded_days: u32,
    coverage_note: Option<String>,
    days: BTreeMap<String, Stats>,
    history: Vec<(i64, String, String, i64, Option<f64>, String)>,
    unassigned_history: Vec<(i64, String, String, i64, Option<f64>, String)>,
    projects: Vec<(String, String, i64, i64, Option<i64>)>,
    unassigned: Stats,
    usage_status: String,
    official: Option<OfficialView>,
    #[serde(default)]
    agy_profiles: Option<AgyProfiles>,
}

fn assign_agy_profiles(id: &mut Identity, agy_profiles: &AgyProfiles) {
    id.profiles.clear();
    if agy_profiles.terminal.as_deref() == Some(id.key.as_str()) {
        id.profiles.push("terminal".into());
    }
    if agy_profiles.desktop.as_deref() == Some(id.key.as_str()) {
        id.profiles.push("desktop".into());
    }
    if id.profiles.is_empty() && agy_profiles.default.as_deref() == Some(id.key.as_str()) {
        id.profiles.push("default".into());
    }
}

type Official = (i64, i64, i64, i64, bool, BTreeMap<String, i64>);

#[derive(Serialize)]
struct QuotaWindow {
    start: i64,
    through: i64,
    usage: Stats,
}

impl QuotaWindow {
    fn new(quota_at: i64, reset: i64) -> Option<Self> {
        let start = reset.checked_sub(Duration::weeks(1).num_seconds())?;
        let through = quota_at.min(reset.saturating_sub(1));
        (start > 0 && through >= start).then(|| Self {
            start,
            through,
            usage: Stats::default(),
        })
    }

    fn add(&mut self, group: &str, model: &str, ts: i64, tokens: i64, cost: Option<f64>) {
        if !(self.start..=self.through).contains(&ts) {
            return;
        }
        let model = model.to_ascii_lowercase();
        let belongs = match group {
            "Gemini Models" => model.starts_with("gemini-"),
            "Claude and GPT models" => model.starts_with("claude-") || model.starts_with("gpt-"),
            _ => false,
        };
        if belongs {
            self.usage.add(tokens, cost);
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OfficialView {
    at: i64,
    total: i64,
    local: i64,
    unscoped: i64,
    other: Option<i64>,
    today: Option<i64>,
    last30: Option<i64>,
}

fn accounts(c: &Connection, agent: &str) -> Result<BTreeMap<String, Identity>> {
    let mut stmt = c.prepare(
        "SELECT account FROM events WHERE agent=?1 AND account!=''
         UNION SELECT v.account FROM evidence v JOIN events e ON e.id=v.event WHERE e.agent=?1 AND v.account!=''
         UNION SELECT substr(key,length(?2)+1) FROM kv WHERE key GLOB ?2 || '*'
         UNION SELECT substr(key,length(?3)+1) FROM kv WHERE key GLOB ?3 || '*'",
    )?;
    let mut rows = stmt.query(params![
        agent,
        format!("identity/{agent}/"),
        format!("quota/{agent}/")
    ])?;
    let mut result = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        if !key.is_empty() {
            let id = get(c, &format!("identity/{agent}/{key}")).unwrap_or_else(|| Identity {
                label: format!(
                    "本地账号 {}",
                    key.rsplit([':', '_'])
                        .next()
                        .unwrap_or(&key)
                        .chars()
                        .take(12)
                        .collect::<String>()
                ),
                key: key.clone(),
                ..Default::default()
            });
            result.insert(key, id);
        }
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgyAccountDetails {
    alias: Option<String>,
    plan: Option<String>,
    plan_expires_on: Option<NaiveDate>,
    coverage_note: Option<String>,
}

fn agy_account_details(c: &Connection) -> BTreeMap<String, AgyAccountDetails> {
    c.path()
        .filter(|path| !path.is_empty())
        .and_then(|path| fs::read(Path::new(path).with_file_name("agy-accounts.json")).ok())
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

impl AgyAccountDetails {
    fn apply(&self, id: &mut Identity) {
        id.alias.clone_from(&self.alias);
        if self.plan.is_some() {
            id.plan.clone_from(&self.plan);
            id.plan_expires_on = self.plan_expires_on;
        }
    }
}

fn restore_if_reset_passed(q: &mut Quota, period: i64, now: i64) -> bool {
    if q.disabled {
        return false;
    }
    let Some(reset) = q.resets_at.filter(|&r| r > 0 && now >= r) else {
        return false;
    };
    let steps = (now - reset) / period + 1;
    q.remaining = Some(100.0);
    q.resets_at = Some(reset + steps * period);
    true
}

fn apply_agy_reset_estimation(buckets: &mut [Bucket], now: i64) -> bool {
    let mut estimated = false;
    for bucket in buckets {
        estimated |= restore_if_reset_passed(&mut bucket.short, 5 * 3600, now);
        estimated |= restore_if_reset_passed(&mut bucket.weekly, 7 * 86400, now);
    }
    estimated
}

pub fn view(
    c: &Connection,
    agent: &str,
    detailed: bool,
    selected_account: Option<&str>,
) -> Result<View> {
    let active: Option<Remote> = get(c, &format!("active/{agent}"));
    let agy_profiles: AgyProfiles = if agent == "agy" {
        get(c, "agy-profiles").unwrap_or_default()
    } else {
        AgyProfiles::default()
    };
    let active_terminal: Option<Remote> = if agent == "agy" {
        get(c, "active/agy/terminal")
    } else {
        None
    };
    let active_desktop: Option<Remote> = if agent == "agy" {
        get(c, "active/agy/desktop")
    } else {
        None
    };
    let details = if detailed && agent == "agy" {
        agy_account_details(c)
    } else {
        BTreeMap::new()
    };
    let manual_map = manual_expiries(c);
    let today = Local::now().date_naive();
    let mut current = active.as_ref().and_then(|r| r.identity.clone());
    let current_account = current.as_ref().map(|id| id.key.clone());
    let mut accounts = if detailed && agent != "claude" {
        accounts(c, agent)?
    } else {
        BTreeMap::new()
    };
    for id in accounts.values_mut().chain(current.iter_mut()) {
        if let Some(details) = details.get(&id.key) {
            details.apply(id);
        }
        if agent == "agy" {
            assign_agy_profiles(id, &agy_profiles);
        }
        apply_manual_expiry(&manual_map, agent, id, today);
    }
    if let Some(id) = current.as_ref().filter(|_| detailed) {
        accounts.insert(id.key.clone(), id.clone());
    }
    let identity = selected_account
        .filter(|k| !k.is_empty())
        .and_then(|key| {
            accounts.get(key).cloned().or_else(|| {
                let mut id = get::<Identity>(c, &format!("identity/{agent}/{key}"))?;
                if agent == "agy" {
                    assign_agy_profiles(&mut id, &agy_profiles);
                }
                apply_manual_expiry(&manual_map, agent, &mut id, today);
                Some(id)
            })
        })
        .or(current);
    let account = identity.as_ref().map_or("", |i| i.key.as_str());
    let is_query_live = |r: Option<&Remote>| {
        r.is_some_and(|r| {
            r.identity.as_ref().map(|id| id.key.as_str()) == Some(account)
                && r.state != "signed-out"
        })
    };
    let is_live = current_account.as_deref() == Some(account)
        || (agent == "agy"
            && (agy_profiles.terminal.as_deref() == Some(account)
                || agy_profiles.desktop.as_deref() == Some(account)
                || agy_profiles.default.as_deref() == Some(account)
                || is_query_live(active_terminal.as_ref())
                || is_query_live(active_desktop.as_ref())));
    let historical = identity.is_some() && !is_live;
    let active_for_account = if agent == "agy" && !historical {
        [active_terminal.as_ref(), active_desktop.as_ref(), active.as_ref()]
            .into_iter()
            .flatten()
            .find(|r| r.identity.as_ref().map(|id| id.key.as_str()) == Some(account))
            .cloned()
            .or_else(|| active.clone())
    } else {
        active.clone()
    };
    let (quota_at, mut buckets) = get::<(i64, Vec<Bucket>)>(c, &format!("quota/{agent}/{account}"))
        .map_or((None, vec![]), |(ts, b)| (Some(ts), b));
    let quota_estimated = if historical && agent == "agy" {
        apply_agy_reset_estimation(&mut buckets, Utc::now().timestamp())
    } else {
        false
    };
    let quota_corrected = get(c, &format!("quota-corrected/{agent}/{account}")).unwrap_or(false);
    let zone = get::<Settings>(c, "settings").and_then(|s| s.time_zone.parse::<chrono_tz::Tz>().ok());
    let calendar_day = |dt: chrono::DateTime<Utc>| match zone {
        Some(z) => dt.with_timezone(&z).date_naive(),
        None => dt.with_timezone(&Local).date_naive(),
    };
    let local = calendar_day(Utc::now());
    let cutoff = local - Duration::days(29);
    let monday = local - Duration::days(i64::from(local.weekday().num_days_from_monday()));
    let mut today = Stats::default();
    let mut last30 = Stats::default();
    let mut total = Stats::default();
    let mut week = Stats::default();
    let mut quota_windows: Vec<_> = if agent == "agy" && detailed {
        buckets
            .iter()
            .map(|group| QuotaWindow::new(quota_at?, group.weekly.resets_at?))
            .collect()
    } else {
        vec![]
    };
    let mut first_recorded_day = None;
    let mut last_recorded_day = None;
    let mut recorded_days = 0;
    let mut unassigned = Stats::default();
    let mut by_day = BTreeMap::<NaiveDate, Stats>::new();
    let mut history = Vec::new();
    let mut unassigned_history = Vec::new();
    let mut by_project = BTreeMap::<String, (i64, i64)>::new();

    if detailed {
        let mut stmt = c.prepare(
            "SELECT e.ts,e.model,
                CASE WHEN e.agent='agy' AND e.source='agy-transcript'
                          AND EXISTS (SELECT 1 FROM evidence v WHERE v.event=e.id AND v.source='agy-cli-log')
                     THEN 'agy-cli-log' ELSE e.source END,
                e.tokens,
                COALESCE((SELECT MAX(cost) FROM evidence v WHERE v.event=e.id AND v.source='agy-plugin'),e.cost),
                COALESCE((SELECT MIN(project) FROM evidence v WHERE v.event=e.id AND v.project!=''),''),
                CASE WHEN e.agent='agy' THEN
                    CASE WHEN EXISTS (SELECT 1 FROM evidence v WHERE v.event=e.id AND account!='' AND source='agy-plugin')
                         THEN (SELECT CASE WHEN COUNT(DISTINCT account)=1 THEN MAX(account) ELSE '' END FROM evidence v WHERE v.event=e.id AND account!='' AND source='agy-plugin')
                         WHEN EXISTS (SELECT 1 FROM evidence v WHERE v.event=e.id AND account!='' AND source='agy-cli-log')
                         THEN (SELECT CASE WHEN COUNT(DISTINCT account)=1 THEN MAX(account) ELSE '' END FROM evidence v WHERE v.event=e.id AND account!='' AND source='agy-cli-log')
                         WHEN (SELECT COUNT(DISTINCT account) FROM evidence v WHERE v.event=e.id AND account!='')=1
                         THEN (SELECT MAX(account) FROM evidence v WHERE v.event=e.id) ELSE '' END
                    ELSE e.account END
             FROM events e WHERE e.agent=?1 ORDER BY e.ts DESC,e.id DESC")?;
        let mut rows = stmt.query([agent])?;
        while let Some(r) = rows.next()? {
            let ts: i64 = r.get(0)?;
            let tokens: i64 = r.get(3)?;
            let cost: Option<f64> = r.get(4)?;
            let effective: String = r.get(6)?;
            if effective.is_empty() {
                unassigned.add(tokens, cost);
                if unassigned_history.len() < 200 {
                    unassigned_history.push((ts, r.get(1)?, r.get(2)?, tokens, cost, r.get(5)?));
                }
            }
            if effective != account || account.is_empty() {
                continue;
            }
            let Some(dt) = Utc.timestamp_opt(ts, 0).single() else {
                continue;
            };
            let day = calendar_day(dt);
            if first_recorded_day != Some(day) {
                recorded_days += 1;
            }
            first_recorded_day = Some(day);
            last_recorded_day = last_recorded_day.or(Some(day));
            total.add(tokens, cost);
            if day == local {
                today.add(tokens, cost);
            }
            if day >= cutoff && day <= local {
                last30.add(tokens, cost);
            }
            if day >= monday && day <= local {
                week.add(tokens, cost);
            }
            let model: String = r.get(1)?;
            for (group, window) in buckets.iter().zip(&mut quota_windows) {
                if let Some(window) = window {
                    window.add(&group.name, &model, ts, tokens, cost);
                }
            }
            if day >= local - Duration::days(300) && day <= local {
                by_day.entry(day).or_default().add(tokens, cost);
            }
            let project: String = r.get(5)?;
            if !project.is_empty() {
                let entry = by_project.entry(project.to_lowercase()).or_insert((0, ts));
                entry.0 += tokens;
            }
            if history.len() < 200 {
                history.push((ts, model, r.get(2)?, tokens, cost, project));
            }
        }
    }
    let mut projects = Vec::new();
    if detailed {
        let mut stmt = c.prepare(
            "SELECT path,GROUP_CONCAT(source),MIN(first_seen) FROM projects
             WHERE (source='session' AND agent=?1) OR (source='manual' AND agent='all' AND ?1!='claude')
             GROUP BY path ORDER BY path COLLATE NOCASE")?;
        let mut rows = stmt.query([agent])?;
        while let Some(r) = rows.next()? {
            let path: String = r.get(0)?;
            let metrics = by_project.get(&path.to_lowercase());
            let source: String = r.get(1)?;
            if historical && metrics.is_none() && !source.split(',').any(|s| s == "manual") {
                continue;
            }
            projects.push((
                path,
                source,
                r.get(2)?,
                metrics.map_or(0, |v| v.0),
                metrics.map(|v| v.1),
            ));
        }
    }

    let official = get::<Official>(c, &format!("usage/{agent}/{account}")).map(
        |(at, official, local_sum, unscoped, ok, days)| {
            let utc_today = Utc::now().date_naive();
            let since = (utc_today - Duration::days(29)).to_string();
            let until = utc_today.to_string();
            OfficialView {
                at,
                total: official,
                local: local_sum,
                unscoped,
                other: ok.then_some(official - local_sum),
                today: days.get(&until).copied(),
                last30: (!days.is_empty())
                    .then(|| days.range(since..=until).map(|(_, n)| *n).sum::<i64>()),
            }
        },
    );
    let usage_status = active_for_account
        .as_ref()
        .map(|r| r.usage_status.clone())
        .unwrap_or_else(|| "pending".into());
    let coverage_note = details.get(account).and_then(|d| d.coverage_note.clone());
    Ok(View {
        state: if historical {
            "historical".into()
        } else {
            active_for_account.as_ref().map(|r| r.state.clone()).unwrap_or_else(|| {
                if agent == "claude" {
                    "placeholder".into()
                } else {
                    "pending".into()
                }
            })
        },
        identity,
        current_account,
        accounts: accounts.into_values().collect(),
        historical,
        attempted_at: if historical {
            None
        } else {
            active_for_account.map(|r| r.checked_at)
        },
        quota_at,
        quota_corrected,
        quota_estimated,
        local_at: get(c, "local-at"),
        local_source_errors: get(c, "local-errors"),
        buckets,
        today,
        last30,
        total,
        week,
        quota_windows,
        first_recorded_day,
        last_recorded_day,
        recorded_days,
        coverage_note,
        days: by_day
            .into_iter()
            .map(|(d, s)| (d.to_string(), s))
            .collect(),
        history,
        unassigned_history,
        projects,
        unassigned,
        official,
        usage_status,
        agy_profiles: (agent == "agy").then_some(agy_profiles),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE kv(key TEXT PRIMARY KEY,value TEXT NOT NULL);
            CREATE TABLE events(id TEXT PRIMARY KEY,agent TEXT,account TEXT,source TEXT,ts INTEGER,model TEXT,tokens INTEGER,cost REAL);
            CREATE TABLE evidence(event TEXT, account TEXT, project TEXT,cost REAL,source TEXT,PRIMARY KEY(event,account,project,source));
            CREATE TABLE projects(agent TEXT,path TEXT,source TEXT,first_seen INTEGER,PRIMARY KEY(agent,path,source));
            CREATE TABLE other_devices(seq INTEGER PRIMARY KEY,agent TEXT,account TEXT,ts INTEGER,official INTEGER,local INTEGER,UNIQUE(agent,account,official,local));"
        ).unwrap();
        db
    }

    fn account(agent: &str, key: &str, remaining: f64) -> Remote {
        let mut r = Remote::new(agent);
        r.identity = Some(Identity {
            key: key.into(),
            label: "Test".into(),
            ..Default::default()
        });
        r.state = "online".into();
        r.quota_fetched = true;
        r.buckets.push(Bucket {
            name: "test".into(),
            short: Quota::default(),
            weekly: Quota {
                remaining: Some(remaining),
                resets_at: Some(r.checked_at + 3600),
                disabled: false,
            },
        });
        r
    }

    fn event(c: &Connection, agent: &str, id: &str, account: &str, tokens: i64, source: &str) {
        append(
            c,
            Event {
                id,
                agent,
                account,
                source,
                ts: Utc::now().timestamp(),
                model: "model",
                tokens,
                cost: None,
                project: r"D:\project",
            },
        )
        .unwrap();
    }

    #[test]
    fn offline_keeps_the_previous_accounts_quota_and_switches_are_isolated() {
        let mut c = memory();
        let mut a = account("agy", "account-a", 24.0);
        let mut b = account("agy", "account-b", 57.0);
        b.checked_at = a.checked_at + 600;
        event(&c, "agy", "a", "account-a", 11, "agy-plugin");
        event(&c, "agy", "b", "account-b", 22, "agy-plugin");
        event(&c, "agy", "unknown", "", 33, "agy-transcript");
        event(&c, "agy", "b", "", 22, "agy-transcript");
        save_remote(&mut c, &a).unwrap();
        set(&c, "quota-corrected/agy/account-a", &true).unwrap();
        let mut offline = Remote::new("agy");
        offline.state = "offline".into();
        offline.identity = a.identity.clone();
        offline.checked_at = a.checked_at + 500;
        save_remote(&mut c, &offline).unwrap();
        let v = view(&c, "agy", true, None).unwrap();
        assert_eq!(v.identity.unwrap().key, "account-a");
        assert_eq!(v.quota_at, Some(a.checked_at));
        assert!(v.quota_corrected);
        assert_eq!(v.total.tokens, 11);
        assert_eq!(v.unassigned.tokens, 33);

        save_remote(&mut c, &b).unwrap();
        let v = view(&c, "agy", true, None).unwrap();
        assert_eq!(v.buckets[0].weekly.remaining, Some(57.0));
        assert_eq!(v.quota_at, Some(b.checked_at));
        assert_eq!(v.total.tokens, 22);
        assert_eq!(v.unassigned.tokens, 33);
        let history = view(&c, "agy", true, Some("account-a")).unwrap();
        assert!(history.historical);
        assert_eq!(history.current_account.as_deref(), Some("account-b"));
        assert_eq!(history.buckets[0].weekly.remaining, Some(24.0));
        assert_eq!(history.total.tokens, 11);
        assert_eq!(history.quota_at, Some(a.checked_at));
        assert!(history.quota_corrected);
        let mut unknown = Remote::new("agy");
        unknown.state = "identity-unknown".into();
        save_remote(&mut c, &unknown).unwrap();
        assert!(view(&c, "agy", true, None).unwrap().identity.is_none());
        assert!(view(&c, "agy", true, Some("account-b")).unwrap().historical);
        let mut logout = Remote::new("agy");
        logout.state = "signed-out".into();
        save_remote(&mut c, &logout).unwrap();
        let v = view(&c, "agy", true, None).unwrap();
        assert!(v.identity.is_none());
        assert!(v.quota_at.is_none());
        a.checked_at += 900;
        save_remote(&mut c, &a).unwrap();
        let v = view(&c, "agy", true, None).unwrap();
        assert_eq!(v.total.tokens, 11);
        assert_eq!(v.quota_at, Some(a.checked_at));
        assert!(!v.quota_corrected);
    }

    #[test]
    fn recovered_ledger_evidence_is_deduplicated_and_conflicts_stay_unassigned() {
        let mut c = memory();
        save_remote(&mut c, &account("agy", "current", 24.0)).unwrap();
        event(&c, "agy", "recovered", "stale", 37, "agy-transcript");
        event(&c, "agy", "recovered", "current", 37, "agy-cli-log");
        event(&c, "agy", "recovered", "current", 37, "agy-cli-log");
        event(&c, "agy", "conflict", "current", 11, "agy-cli-log");
        event(&c, "agy", "conflict", "another", 11, "agy-cli-log");
        let v = view(&c, "agy", true, None).unwrap();
        assert_eq!(v.total.tokens, 37);
        assert_eq!(v.week.tokens, 37);
        assert_eq!(v.unassigned.tokens, 11);
        assert_eq!(v.history[0].2, "agy-cli-log");
    }

    #[test]
    fn old_settings_load_and_partial_updates_preserve_each_other() {
        let mut c = memory();
        set(
            &c,
            "settings",
            &serde_json::json!({"theme":"light","pinned":false}),
        )
        .unwrap();
        assert_eq!(get::<Settings>(&c, "settings").unwrap().sync_minutes, 15);
        update_settings(&mut c, |p| {
            p.sync_minutes = 360;
            p.time_zone = "Asia/Shanghai".into();
        }).unwrap();
        update_settings(&mut c, |p| p.position = Some([300, 400])).unwrap();
        let prefs: Settings = get(&c, "settings").unwrap();
        assert_eq!(prefs.theme, "light");
        assert!(!prefs.pinned);
        assert_eq!(prefs.sync_minutes, 360);
        assert_eq!(prefs.time_zone, "Asia/Shanghai");
        assert!(prefs.sync_on_start);
        assert_eq!(prefs.position, Some([300, 400]));
    }

    #[test]
    fn official_reconciliation_preserves_local_records_and_deduplicates() {
        let mut c = memory();
        let mut r = account("codex", "current", 42.0);
        r.official_total = Some(200);
        event(&c, "codex", "a", "current", 75, "codex-session");
        event(&c, "codex", "a", "current", 75, "codex-session");
        save_remote(&mut c, &r).unwrap();
        save_remote(&mut c, &r).unwrap();
        let v = view(&c, "codex", true, None).unwrap();
        assert_eq!(v.total.tokens, 75);
        assert_eq!(v.official.unwrap().other, Some(125));
        let count: i64 = c
            .query_row("SELECT count(*) FROM other_devices", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
        r.official_total = Some(50);
        save_remote(&mut c, &r).unwrap();
        let v = view(&c, "codex", true, None).unwrap();
        assert_eq!(v.total.tokens, 75);
        assert_eq!(v.official.unwrap().other, None);
    }

    #[test]
    fn non_current_agy_account_estimates_restored_quota_when_reset_passes() {
        let mut c = memory();
        let now = Utc::now().timestamp();
        let mut a = account("agy", "account-a", 15.0);
        a.buckets = vec![
            Bucket {
                name: "Gemini Models".into(),
                short: Quota {
                    remaining: Some(20.0),
                    resets_at: Some(now - 600),
                    disabled: false,
                },
                weekly: Quota {
                    remaining: Some(15.0),
                    resets_at: Some(now - 120),
                    disabled: false,
                },
            },
            Bucket {
                name: "Claude and GPT models".into(),
                short: Quota {
                    remaining: Some(50.0),
                    resets_at: Some(now + 3600),
                    disabled: false,
                },
                weekly: Quota {
                    remaining: Some(30.0),
                    resets_at: Some(now - 60),
                    disabled: false,
                },
            },
        ];
        save_remote(&mut c, &a).unwrap();

        let b = account("agy", "account-b", 72.0);
        save_remote(&mut c, &b).unwrap();

        let v = view(&c, "agy", true, Some("account-a")).unwrap();
        assert!(v.historical);
        assert!(v.quota_estimated);
        assert_eq!(v.buckets[0].short.remaining, Some(100.0));
        assert!(v.buckets[0].short.resets_at.unwrap() > now);
        assert_eq!(v.buckets[0].weekly.remaining, Some(100.0));
        assert!(v.buckets[0].weekly.resets_at.unwrap() > now);
        // Claude/GPT short has not reset yet, weekly has reset.
        assert_eq!(v.buckets[1].short.remaining, Some(50.0));
        assert_eq!(v.buckets[1].weekly.remaining, Some(100.0));
        assert!(v.buckets[1].weekly.resets_at.unwrap() > now);

        // Real login & sync overwrites with official values.
        a.checked_at = now + 10;
        a.buckets[0].short.remaining = Some(88.0);
        a.buckets[0].weekly.remaining = Some(91.0);
        save_remote(&mut c, &a).unwrap();

        let live = view(&c, "agy", true, None).unwrap();
        assert!(!live.historical);
        assert!(!live.quota_estimated);
        assert_eq!(live.buckets[0].short.remaining, Some(88.0));
        assert_eq!(live.buckets[0].weekly.remaining, Some(91.0));
    }

    #[test]
    fn dual_profile_agy_merges_by_email_and_tracks_profile_badges() {
        let mut c = memory();
        let hist = account("agy", "acct_hist", 15.0);
        save_remote(&mut c, &hist).unwrap();

        let term = account("agy", "acct_term", 64.0);
        let desk = account("agy", "acct_desk", 82.0);
        save_agy_profiles(
            &mut c,
            &[("terminal".into(), term), ("desktop".into(), desk)],
        )
        .unwrap();

        let v_term = view(&c, "agy", true, Some("acct_term")).unwrap();
        assert!(!v_term.historical);
        assert_eq!(v_term.state, "online");
        assert_eq!(v_term.buckets[0].weekly.remaining, Some(64.0));
        assert_eq!(v_term.accounts.len(), 3);
        let by_key: BTreeMap<String, Vec<String>> = v_term
            .accounts
            .iter()
            .map(|a| (a.key.clone(), a.profiles.clone()))
            .collect();
        assert_eq!(by_key["acct_term"], vec!["terminal"]);
        assert_eq!(by_key["acct_desk"], vec!["desktop"]);
        assert!(by_key["acct_hist"].is_empty());

        // Desktop profile is live, not historical, and capsule (detailed=false) sees its quota.
        let v_desk = view(&c, "agy", false, Some("acct_desk")).unwrap();
        assert!(!v_desk.historical);
        assert_eq!(v_desk.state, "online");
        assert_eq!(v_desk.buckets[0].weekly.remaining, Some(82.0));

        // Historical account stays historical.
        let v_hist = view(&c, "agy", true, Some("acct_hist")).unwrap();
        assert!(v_hist.historical);
        assert_eq!(v_hist.state, "historical");

        // Both profiles logged into the same account merge into one row with both badges.
        let shared_a = account("agy", "acct_term", 55.0);
        let shared_b = account("agy", "acct_term", 55.0);
        save_agy_profiles(
            &mut c,
            &[("terminal".into(), shared_a), ("desktop".into(), shared_b)],
        )
        .unwrap();
        let v_shared = view(&c, "agy", true, Some("acct_term")).unwrap();
        let shared_row = v_shared
            .accounts
            .iter()
            .find(|a| a.key == "acct_term")
            .unwrap();
        assert_eq!(shared_row.profiles, vec!["terminal", "desktop"]);
    }

    #[test]
    fn single_account_desktop_only_and_terminal_only_cases_work() {
        let signed_out = || {
            let mut r = Remote::new("agy");
            r.state = "signed-out".into();
            r
        };

        // 1. Default login only (both terminal & desktop empty)
        let mut c = memory();
        let def = account("agy", "acct_def", 70.0);
        save_agy_profiles(
            &mut c,
            &[
                ("terminal".into(), signed_out()),
                ("desktop".into(), signed_out()),
                ("default".into(), def),
            ],
        )
        .unwrap();
        let v_def = view(&c, "agy", true, None).unwrap();
        assert_eq!(v_def.state, "online");
        assert!(!v_def.historical);
        assert_eq!(v_def.identity.as_ref().unwrap().profiles, vec!["default"]);
        let ap = v_def.agy_profiles.as_ref().unwrap();
        assert_eq!(ap.terminal, None);
        assert_eq!(ap.desktop, None);
        assert_eq!(ap.default.as_deref(), Some("acct_def"));

        // 2. Desktop-only (terminal empty)
        let mut c = memory();
        let desk = account("agy", "acct_desk", 88.0);
        save_agy_profiles(
            &mut c,
            &[
                ("terminal".into(), signed_out()),
                ("desktop".into(), desk),
                ("default".into(), signed_out()),
            ],
        )
        .unwrap();
        let v_desk = view(&c, "agy", true, None).unwrap();
        assert_eq!(v_desk.state, "online");
        assert!(!v_desk.historical);
        assert_eq!(v_desk.buckets[0].weekly.remaining, Some(88.0));
        assert_eq!(v_desk.identity.as_ref().unwrap().profiles, vec!["desktop"]);
        let ap = v_desk.agy_profiles.as_ref().unwrap();
        assert_eq!(ap.terminal, None);
        assert_eq!(ap.desktop.as_deref(), Some("acct_desk"));

        // 3. Terminal-only (desktop empty)
        let mut c = memory();
        let term = account("agy", "acct_term", 91.0);
        save_agy_profiles(
            &mut c,
            &[
                ("terminal".into(), term),
                ("desktop".into(), signed_out()),
                ("default".into(), signed_out()),
            ],
        )
        .unwrap();
        let v_term = view(&c, "agy", true, None).unwrap();
        assert_eq!(v_term.state, "online");
        assert!(!v_term.historical);
        assert_eq!(v_term.buckets[0].weekly.remaining, Some(91.0));
        assert_eq!(v_term.identity.as_ref().unwrap().profiles, vec!["terminal"]);
        let ap = v_term.agy_profiles.as_ref().unwrap();
        assert_eq!(ap.terminal.as_deref(), Some("acct_term"));
        assert_eq!(ap.desktop, None);
    }

    #[test]
    fn actual_logins_control_badges_while_dual_profile_keeps_live_quota() {
        let mut c = memory();
        let term = account("agy", "acct_2026", 75.0);
        let desk = account("agy", "acct_9007", 90.0);
        let actual_term = ("acct_2026".to_string(), "tisunset2026@gmail.com".to_string());
        let actual_desk = ("acct_2026".to_string(), "tisunset2026@gmail.com".to_string());

        // Both actual terminal and actual desktop are 2026; 9007 only provides live quota.
        save_agy_profiles_with_logins(
            &mut c,
            &[("terminal".into(), term.clone()), ("desktop".into(), desk.clone())],
            Some(&actual_term),
            Some(&actual_desk),
        )
        .unwrap();

        let v_2026 = view(&c, "agy", true, Some("acct_2026")).unwrap();
        let by_key: BTreeMap<String, Vec<String>> = v_2026
            .accounts
            .iter()
            .map(|a| (a.key.clone(), a.profiles.clone()))
            .collect();
        assert_eq!(by_key["acct_2026"], vec!["terminal", "desktop"]);
        assert!(by_key["acct_9007"].is_empty());

        // 9007 still has live quota (not historical) even with no badge.
        let v_9007 = view(&c, "agy", true, Some("acct_9007")).unwrap();
        assert!(!v_9007.historical);
        assert_eq!(v_9007.state, "online");
        assert_eq!(v_9007.buckets[0].weekly.remaining, Some(90.0));
        assert!(v_9007.identity.as_ref().unwrap().profiles.is_empty());

        // When desktop app later logs into 9007, 9007 gets desktop badge and 2026 keeps terminal.
        let actual_desk_9007 = ("acct_9007".to_string(), "arklee9007@gmail.com".to_string());
        save_agy_profiles_with_logins(
            &mut c,
            &[("terminal".into(), term), ("desktop".into(), desk)],
            Some(&actual_term),
            Some(&actual_desk_9007),
        )
        .unwrap();

        let v_after = view(&c, "agy", true, Some("acct_2026")).unwrap();
        let by_key_after: BTreeMap<String, Vec<String>> = v_after
            .accounts
            .iter()
            .map(|a| (a.key.clone(), a.profiles.clone()))
            .collect();
        assert_eq!(by_key_after["acct_2026"], vec!["terminal"]);
        assert_eq!(by_key_after["acct_9007"], vec!["desktop"]);
    }

    #[test]
    fn manual_expiry_monthly_advances_fixed_stays_and_api_wins() {
        let monthly_12 = ManualExpiry {
            mode: "monthly".into(),
            date: None,
            day: Some(12),
        };
        assert_eq!(
            resolve_manual_expiry(&monthly_12, NaiveDate::from_ymd_opt(2026, 12, 17).unwrap()),
            NaiveDate::from_ymd_opt(2027, 1, 12)
        );
        assert_eq!(
            resolve_manual_expiry(&monthly_12, NaiveDate::from_ymd_opt(2026, 12, 12).unwrap()),
            NaiveDate::from_ymd_opt(2026, 12, 12)
        );

        let monthly_29 = ManualExpiry {
            mode: "monthly".into(),
            date: None,
            day: Some(29),
        };
        assert_eq!(
            resolve_manual_expiry(&monthly_29, NaiveDate::from_ymd_opt(2026, 12, 17).unwrap()),
            NaiveDate::from_ymd_opt(2026, 12, 29)
        );
        assert_eq!(
            resolve_manual_expiry(&monthly_29, NaiveDate::from_ymd_opt(2027, 1, 30).unwrap()),
            NaiveDate::from_ymd_opt(2027, 2, 28)
        );

        let fixed_past = ManualExpiry {
            mode: "fixed".into(),
            date: NaiveDate::from_ymd_opt(2026, 1, 5),
            day: None,
        };
        assert_eq!(
            resolve_manual_expiry(&fixed_past, NaiveDate::from_ymd_opt(2026, 12, 17).unwrap()),
            NaiveDate::from_ymd_opt(2026, 1, 5)
        );

        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("expiry.sqlite3");
        initialize(&db).unwrap();
        let mut c = open(&db).unwrap();

        let mut codex = Remote::new("codex");
        codex.state = "online".into();
        codex.identity = Some(Identity {
            key: "codex:abc".into(),
            label: "user1@example.com".into(),
            plan: Some("plus".into()),
            ..Default::default()
        });
        save_remote(&mut c, &codex).unwrap();
        let v_codex = view(&c, "codex", true, Some("codex:abc")).unwrap();
        assert_eq!(v_codex.identity.unwrap().plan_expires_on, None);

        let mut agy_alpha = Remote::new("agy");
        agy_alpha.state = "online".into();
        agy_alpha.identity = Some(Identity {
            key: "acct_alpha".into(),
            label: "user2@example.com".into(),
            plan: Some("Pro".into()),
            ..Default::default()
        });
        save_remote(&mut c, &agy_alpha).unwrap();

        let mut agy_beta = Remote::new("agy");
        agy_beta.state = "online".into();
        agy_beta.identity = Some(Identity {
            key: "acct_beta".into(),
            label: "user3@example.com".into(),
            plan: Some("Pro".into()),
            plan_expires_on: NaiveDate::from_ymd_opt(2027, 6, 15),
            ..Default::default()
        });
        save_remote(&mut c, &agy_beta).unwrap();

        // API value wins even if manual expiry is overridden
        set_manual_expiry(
            &mut c,
            "agy",
            "acct_beta",
            ManualExpiry {
                mode: "fixed".into(),
                date: NaiveDate::from_ymd_opt(2029, 1, 1),
                day: None,
            },
        )
        .unwrap();
        let v_beta = view(&c, "agy", true, Some("acct_beta")).unwrap();
        assert_eq!(
            v_beta.identity.unwrap().plan_expires_on,
            NaiveDate::from_ymd_opt(2027, 6, 15)
        );

        // User edit persists for acct_alpha
        set_manual_expiry(
            &mut c,
            "agy",
            "acct_alpha",
            ManualExpiry {
                mode: "fixed".into(),
                date: NaiveDate::from_ymd_opt(2028, 5, 1),
                day: None,
            },
        )
        .unwrap();
        let v_alpha = view(&c, "agy", true, Some("acct_alpha")).unwrap();
        assert_eq!(
            v_alpha.identity.unwrap().plan_expires_on,
            NaiveDate::from_ymd_opt(2028, 5, 1)
        );
    }
}
