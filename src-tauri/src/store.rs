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

pub fn view(
    c: &Connection,
    agent: &str,
    detailed: bool,
    selected_account: Option<&str>,
) -> Result<View> {
    let active: Option<Remote> = get(c, &format!("active/{agent}"));
    let details = if detailed && agent == "agy" {
        agy_account_details(c)
    } else {
        BTreeMap::new()
    };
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
    }
    if let Some(id) = current.as_ref().filter(|_| detailed) {
        accounts.insert(id.key.clone(), id.clone());
    }
    let identity = selected_account
        .and_then(|key| accounts.get(key).cloned())
        .or(current);
    let account = identity.as_ref().map_or("", |i| i.key.as_str());
    let historical = identity.is_some() && current_account.as_deref() != Some(account);
    let (quota_at, buckets) = get::<(i64, Vec<Bucket>)>(c, &format!("quota/{agent}/{account}"))
        .map_or((None, vec![]), |(ts, b)| (Some(ts), b));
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
    let usage_status = active
        .as_ref()
        .map(|r| r.usage_status.clone())
        .unwrap_or_else(|| "pending".into());
    let coverage_note = details.get(account).and_then(|d| d.coverage_note.clone());
    Ok(View {
        state: if historical {
            "historical".into()
        } else {
            active.as_ref().map(|r| r.state.clone()).unwrap_or_else(|| {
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
            active.map(|r| r.checked_at)
        },
        quota_at,
        quota_corrected,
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
}
