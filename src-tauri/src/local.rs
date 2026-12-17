use crate::{
    remote,
    store::{self, Event, Result},
};
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::UNIX_EPOCH,
};
use walkdir::WalkDir;

fn get_str<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn timestamp(v: &Value) -> Option<i64> {
    v.as_i64()
        .map(|n| if n > 100_000_000_000 { n / 1000 } else { n })
        .or_else(|| {
            let text = v.as_str()?;
            DateTime::parse_from_rfc3339(text)
                .ok()
                .map(|d| d.timestamp())
        })
}

fn tokens(v: &Value, key: &str) -> i64 {
    v[key].as_i64().unwrap_or(0).max(0)
}

pub fn workspace(text: &str) -> String {
    let unc = text
        .strip_prefix(r"\\?\UNC\")
        .map(|path| format!(r"\\{path}"));
    let text = unc.as_deref().unwrap_or(text);
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    if text.starts_with("file:") {
        if let Ok(url) = tauri::Url::parse(text) {
            if let Ok(p) = url.to_file_path() {
                return workspace(&p.to_string_lossy());
            }
        }
        return String::new();
    }
    let clean = text.replace('/', "\\");
    if !Path::new(&clean).is_absolute() {
        return String::new();
    }
    Path::new(&clean)
        .components()
        .collect::<PathBuf>()
        .to_string_lossy()
        .into_owned()
}

fn signature(path: &Path) -> std::io::Result<String> {
    let m = fs::metadata(path)?;
    let ns = m
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    Ok(format!("{}:{ns}", m.len()))
}

fn checkpoint<T: serde::de::DeserializeOwned>(
    db: &Connection,
    path: &str,
) -> Result<Option<(String, T)>> {
    let old: Option<(String, String)> = db
        .query_row(
            "SELECT signature,cursor FROM files WHERE path=?1",
            [path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(old.and_then(|(sig, cursor)| serde_json::from_str(&cursor).ok().map(|value| (sig, value))))
}

fn save_checkpoint(db: &Connection, path: &str, sig: &str, cursor: &impl Serialize) -> Result<()> {
    db.execute(
        "INSERT INTO files VALUES(?1,?2,?3) ON CONFLICT(path) DO UPDATE
        SET signature=excluded.signature,cursor=excluded.cursor",
        params![path, sig, serde_json::to_string(cursor)?],
    )?;
    Ok(())
}

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
struct Usage {
    input: i64,
    cached: i64,
    write: i64,
    output: i64,
    total: i64,
}

impl Usage {
    fn read(v: &Value) -> Self {
        Self {
            input: tokens(v, "input_tokens"),
            cached: tokens(v, "cached_input_tokens"),
            write: tokens(v, "cache_write_input_tokens"),
            output: tokens(v, "output_tokens"),
            total: tokens(v, "total_tokens"),
        }
    }
    fn difference(self, old: Self, last: Self) -> Self {
        if self.total < old.total || self.input < old.input || self.output < old.output {
            return Self {
                total: if last.total > 0 {
                    last.total
                } else {
                    self.total
                },
                ..last
            };
        }
        Self {
            input: self.input - old.input,
            output: self.output - old.output,
            total: self.total - old.total,
            cached: self.cached.saturating_sub(old.cached).max(0),
            write: self.write.saturating_sub(old.write).max(0),
        }
    }
}

fn codex_cost(model: &str, u: Usage) -> Option<f64> {
    // USD per million tokens, standard API equivalents. Subscription charges are independent.
    let (input, cache, output, write) = match model {
        "gpt-6.2-astra" => (4.0, 0.20, 20.0, Some(5.0)),
        "gpt-6.2-sol" | "gpt-6.1-sol" => (1.0, 0.05, 5.0, Some(1.25)),
        "gpt-6-astra" => (5.0, 0.50, 25.0, Some(6.25)),
        "gpt-6-sol" => (1.0, 0.10, 5.0, Some(1.25)),
        "gpt-6.1-terra" => (0.50, 0.025, 3.0, Some(0.625)),
        "gpt-6-luna" => (0.05, 0.005, 0.25, Some(0.0625)),
        "gpt-5.6-sol" => (2.50, 0.25, 15.0, Some(3.125)),
        "gpt-5.6-terra" => (1.0, 0.10, 6.0, Some(1.25)),
        "gpt-5.6-luna" => (0.10, 0.01, 0.60, Some(0.125)),
        "gpt-5.5" => (2.50, 0.25, 15.0, None),
        "gpt-5.4-mini" => (0.75, 0.075, 4.50, None),
        "gpt-5.3-codex" | "gpt-5.2" => (1.75, 0.175, 14.0, None),
        _ => return None,
    };
    if u.total > 0 && u.input + u.output == 0 {
        return None;
    }
    let cached = u.cached.min(u.input);
    let written = u.write.min((u.input - cached).max(0));
    let write_cost = if written == 0 {
        0.0
    } else {
        written as f64 * write?
    };
    Some(
        ((u.input - cached - written) as f64 * input
            + cached as f64 * cache
            + u.output as f64 * output
            + write_cost)
            / 1_000_000.0,
    )
}

fn agy_transcript_cost(
    model: &str,
    input: i64,
    cache_read: i64,
    output: i64,
    thinking: i64,
) -> Option<f64> {
    let m = model.trim().to_ascii_lowercase();
    if m.starts_with("gpt-") {
        return codex_cost(
            &m,
            Usage {
                input: input + cache_read,
                cached: cache_read,
                write: 0,
                output: output + thinking,
                total: input + cache_read + output + thinking,
            },
        );
    }
    // Conservative public API pricing (USD per 1M tokens) for published standard models only.
    // Preview or internal models without published pricing return None.
    let (in_rate, cache_rate, out_rate) = if m.starts_with("gemini-2.5-pro") {
        (1.25, 0.3125, 10.0)
    } else if m.starts_with("gemini-2.5-flash") {
        (0.15, 0.0375, 0.60)
    } else if m.starts_with("gemini-2.0-flash") {
        (0.10, 0.025, 0.40)
    } else if m.starts_with("claude-opus-4") {
        (15.0, 1.50, 75.0)
    } else if m.starts_with("claude-sonnet-4")
        || m.starts_with("claude-3-7-sonnet")
        || m.starts_with("claude-3-5-sonnet")
    {
        (3.0, 0.30, 15.0)
    } else {
        return None;
    };
    let total_out = output.max(0) + thinking.max(0);
    let total_in = input.max(0);
    let total_cache = cache_read.max(0);
    if total_in + total_cache + total_out == 0 {
        return None;
    }
    Some(
        (total_in as f64 * in_rate + total_cache as f64 * cache_rate + total_out as f64 * out_rate)
            / 1_000_000.0,
    )
}

#[derive(Default, Serialize, Deserialize)]
struct Cursor {
    offset: u64,
    header: String,
    session: String,
    account: String,
    cwd: String,
    model: String,
    total: Usage,
}

fn codex_file(db: &Connection, path: &Path) -> Result<()> {
    let name = path.to_string_lossy();
    let sig = signature(path)?;
    let old = checkpoint::<Cursor>(db, &name)?;
    if old.as_ref().is_some_and(|(stored, _)| stored == &sig) {
        return Ok(());
    }

    let mut rd = BufReader::new(File::open(path)?);
    let mut first = Vec::new();
    rd.read_until(b'\n', &mut first)?;
    let head = store::hash(&String::from_utf8_lossy(&first));
    let len = rd.get_ref().metadata()?.len();
    let extend = old.as_ref().is_some_and(|(old_sig, s)| {
        s.offset <= len
            && s.header == head
            && old_sig
                .split(':')
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .is_some_and(|n| n < len)
    });
    let mut state = if extend {
        old.map(|(_, s)| s).unwrap_or_default()
    } else {
        Cursor {
            header: head,
            ..Default::default()
        }
    };
    rd.seek(SeekFrom::Start(state.offset))?;
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = rd.read_until(b'\n', &mut line)?;
        if size == 0 {
            break;
        }
        let parsed = serde_json::from_slice::<Value>(&line);
        if parsed.is_err() && !line.ends_with(b"\n") {
            break;
        }
        let offset = state.offset;
        state.offset += size as u64;
        let Ok(v) = parsed else { continue };
        let payload = &v["payload"];
        let ts = timestamp(&v["timestamp"]).unwrap_or_default();
        match get_str(&v, "type") {
            "session_meta" => {
                state.session = payload["session_id"]
                    .as_str()
                    .or_else(|| payload["id"].as_str())
                    .unwrap_or("")
                    .into();
                let account = get_str(payload, "creator_account_id");
                state.account = if account.is_empty()
                    || !matches!(get_str(payload, "model_provider"), "" | "openai")
                {
                    String::new()
                } else {
                    remote::codex_scope(account)
                };
                state.cwd = workspace(get_str(payload, "cwd"));
                store::add_project(db, "codex", &state.cwd, "session", ts)?;
            }
            "turn_context" => {
                let dir = workspace(get_str(payload, "cwd"));
                if !dir.is_empty() {
                    state.cwd = dir;
                    store::add_project(db, "codex", &state.cwd, "session", ts)?;
                }
                if let Some(m) = payload["model"].as_str() {
                    state.model = m.into();
                }
            }
            "event_msg"
                if get_str(payload, "type") == "token_count" && !state.session.is_empty() =>
            {
                let info = &payload["info"];
                let cumulative = &info["total_token_usage"];
                if !cumulative.is_object() {
                    continue;
                }
                let current = Usage::read(cumulative);
                let inc = current.difference(state.total, Usage::read(&info["last_token_usage"]));
                state.total = current;
                // Session ID + timestamp + cumulative position deduplicates a copied or archived rollout.
                let id = format!(
                    "codex:{}:{}:{}:{}",
                    state.session,
                    get_str(&v, "timestamp"),
                    current.total,
                    offset
                );
                store::append(
                    db,
                    Event {
                        id: &id,
                        agent: "codex",
                        account: &state.account,
                        source: "codex-session",
                        ts,
                        model: &state.model,
                        tokens: inc.total,
                        cost: codex_cost(&state.model, inc),
                        project: &state.cwd,
                    },
                )?;
            }
            _ => {}
        }
    }
    save_checkpoint(db, &name, &sig, &state)
}

fn agy_projects(root: &Path) -> HashMap<String, Vec<String>> {
    let mut result = HashMap::new();
    let Ok(db) = Connection::open_with_flags(
        root.join("conversation_summaries.db"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        return result;
    };
    let Ok(mut stmt) =
        db.prepare("SELECT conversation_id, workspace_uris FROM conversation_summaries")
    else {
        return result;
    };
    let Ok(mut rows) = stmt.query([]) else {
        return result;
    };
    while let Ok(Some(row)) = rows.next() {
        let (Ok(id), Ok(raw)) = (row.get::<_, String>(0), row.get::<_, String>(1)) else {
            continue;
        };
        let Ok(uris) = serde_json::from_str::<Vec<String>>(&raw) else {
            continue;
        };
        let projects: Vec<_> = uris
            .iter()
            .map(|s| workspace(s))
            .filter(|p| !p.is_empty())
            .collect();
        if !projects.is_empty() {
            result.insert(id, projects);
        }
    }
    result
}

fn agy_key(source: &str, cascade: &str, step: i64) -> String {
    format!("agy:{source}:{cascade}:{step}")
}

#[derive(Clone, Serialize)]
struct AgyTurn {
    start: i64,
    end: i64,
    account: String,
}

fn agy_log_time(line: &str, file_date: NaiveDate) -> Option<i64> {
    let stamp = line.get(1..21)?;
    let month: u32 = stamp.get(..2)?.parse().ok()?;
    let year = match (file_date.month(), month) {
        (12, 1) => file_date.year() + 1,
        (1, 12) => file_date.year() - 1,
        _ => file_date.year(),
    };
    let dt = NaiveDateTime::parse_from_str(&format!("{year}{stamp}"), "%Y%m%d %H:%M:%S%.f").ok()?;
    Local
        .from_local_datetime(&dt)
        .single()
        .map(|d| d.timestamp())
}

fn agy_log_turns(log: &str, date: NaiveDate) -> Vec<(&str, AgyTurn)> {
    let Some(email) = remote::agy_log_account(log) else {
        return vec![];
    };
    let account = remote::agy_scope(email);
    let mut authenticated = false;
    let mut requests = Vec::new();
    let mut last = 0;
    for line in log.lines() {
        let Some(ts) = agy_log_time(line, date) else {
            continue;
        };
        last = last.max(ts);
        authenticated |= remote::agy_authenticated_email(line).is_some();
        if let Some((prefix, rest)) = line.split_once("] Sending user message to conversation ") {
            if authenticated
                && prefix
                    .split_whitespace()
                    .last()
                    .is_some_and(|s| s.starts_with("server.go:"))
            {
                if let Some(cascade) = rest.split_whitespace().next() {
                    requests.push((cascade, ts));
                }
            }
        }
    }
    requests
        .iter()
        .enumerate()
        .filter_map(|(i, &(cascade, start))| {
            let end = requests.get(i + 1).map_or(last, |(_, ts)| ts - 1);
            (end >= start).then(|| {
                (
                    cascade,
                    AgyTurn {
                        start,
                        end,
                        account: account.clone(),
                    },
                )
            })
        })
        .collect()
}

type AgyLogCache = HashMap<PathBuf, (String, Vec<(String, AgyTurn)>)>;

fn agy_cli_turns(root: &Path) -> HashMap<String, Vec<AgyTurn>> {
    static CACHE: OnceLock<Mutex<AgyLogCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut turns = HashMap::<String, Vec<AgyTurn>>::new();
    let mut paths = json_files(root, |n| n.starts_with("cli-") && n.ends_with(".log"));
    paths.sort_unstable();
    let live: HashSet<&PathBuf> = paths.iter().collect();
    if let Ok(mut guard) = cache.lock() {
        guard.retain(|p, _| live.contains(p));
    }
    for path in paths {
        let Some(date) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.get(4..12))
            .and_then(|part| NaiveDate::parse_from_str(part, "%Y%m%d").ok())
        else {
            continue;
        };
        let Ok(sig) = signature(&path) else {
            continue;
        };
        if let Ok(guard) = cache.lock() {
            if let Some((cached_sig, cached_turns)) = guard.get(&path) {
                if *cached_sig == sig {
                    for (cascade, turn) in cached_turns {
                        turns.entry(cascade.clone()).or_default().push(turn.clone());
                    }
                    continue;
                }
            }
        }
        if let Ok(log) = fs::read_to_string(&path) {
            let parsed: Vec<(String, AgyTurn)> = agy_log_turns(&log, date)
                .into_iter()
                .map(|(cascade, turn)| (cascade.to_owned(), turn))
                .collect();
            for (cascade, turn) in &parsed {
                turns.entry(cascade.clone()).or_default().push(turn.clone());
            }
            if let Ok(mut guard) = cache.lock() {
                guard.insert(path, (sig, parsed));
            }
        }
    }
    turns
}

fn agy_turn_account(turns: &[AgyTurn], ts: i64) -> Option<&str> {
    let mut candidates = turns.iter().filter(|t| (t.start..=t.end).contains(&ts));
    let account = &candidates.next()?.account;
    candidates.all(|t| t.account == *account).then_some(account)
}

fn agy_plugin(db: &Connection, path: &Path, projects: &HashMap<String, Vec<String>>) -> Result<()> {
    let name = path.to_string_lossy();
    let sig = signature(path)?;
    if checkpoint::<u8>(db, &name)?.is_some_and(|(s, version)| s == sig && version == 2) {
        return Ok(());
    }
    let bytes = fs::read(path)?;
    let data: Value =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
    let Some(calls) = data["calls"].as_object() else {
        return Ok(());
    };
    for (key, row) in calls {
        let source = get_str(row, "source");
        if !matches!(source, "cli" | "desktop") {
            continue;
        }
        let cascade = get_str(row, "cascadeId");
        let id = match (cascade, row["stepIndex"].as_i64()) {
            ("", _) | (_, None) if source == "cli" => format!("agy:call:{key}"),
            ("", _) | (_, None) => format!("agy:desktop:call:{key}"),
            (_, Some(step)) => agy_key(source, cascade, step),
        };
        let scope = row["accountScopeKey"]
            .as_str()
            .or_else(|| data["accountScopeKey"].as_str())
            .unwrap_or("");
        let account = if scope.starts_with("acct_")
            && scope.len() == 21
            && scope[5..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            scope
        } else {
            ""
        };
        if source == "desktop" && account.is_empty() {
            continue;
        }
        let ts = timestamp(&row["timestamp"])
            .or_else(|| timestamp(&row["created_at"]))
            .unwrap_or_default();
        let model = [
            get_str(row, "modelExactId"),
            get_str(row, "model"),
            get_str(row, "requestedModel"),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("");
        let cost = row["isPriced"]
            .as_bool()
            .unwrap_or(false)
            .then(|| row["costUSD"].as_f64())
            .flatten();
        let project = projects
            .get(cascade)
            .and_then(|p| p.first())
            .map_or("", String::as_str);
        store::append(
            db,
            Event {
                id: &id,
                agent: "agy",
                account,
                source: "agy-plugin",
                ts,
                model,
                tokens: tokens(row, "totalTokens"),
                cost,
                project,
            },
        )?;
    }
    save_checkpoint(db, &name, &sig, &2)
}

#[derive(Default, Serialize, Deserialize)]
struct TranscriptCursor {
    offset: u64,
    turns_hash: String,
}

fn agy_transcript(
    db: &Connection,
    path: &Path,
    projects: &HashMap<String, Vec<String>>,
    turns: &HashMap<String, Vec<AgyTurn>>,
) -> Result<()> {
    let name = path.to_string_lossy();
    // brain/<conversation>/.system_generated/logs/transcript_full.jsonl
    let Some(cascade) = path
        .ancestors()
        .nth(3)
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
    else {
        return Ok(());
    };
    let turns = turns.get(cascade).map_or(&[][..], Vec::as_slice);
    let file_sig = signature(path)?;
    let turns_hash = store::hash(&serde_json::to_string(turns)?);
    let old = checkpoint::<TranscriptCursor>(db, &name)?;
    if old
        .as_ref()
        .is_some_and(|(s, c)| s == &file_sig && c.turns_hash == turns_hash)
    {
        return Ok(());
    }
    let project = projects
        .get(cascade)
        .and_then(|p| p.first())
        .map_or("", String::as_str);
    let mut rd = BufReader::new(File::open(path)?);
    let len = rd.get_ref().metadata()?.len();
    let extend = old.as_ref().is_some_and(|(old_sig, c)| {
        c.turns_hash == turns_hash
            && c.offset <= len
            && old_sig
                .split(':')
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .is_some_and(|n| n <= len)
    });
    let mut offset = if extend {
        old.map(|(_, c)| c.offset).unwrap_or(0)
    } else {
        0
    };
    rd.seek(SeekFrom::Start(offset))?;
    let mut seen_invalid = false;
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = rd.read_until(b'\n', &mut line)?;
        if size == 0 {
            break;
        }
        let parsed = serde_json::from_slice::<Value>(&line);
        if parsed.is_err() && !line.ends_with(b"\n") {
            seen_invalid = true;
            break;
        }
        offset += size as u64;
        let Ok(row) = parsed else {
            seen_invalid = true;
            continue;
        };
        if get_str(&row, "type") != "PLANNER_RESPONSE" || get_str(&row, "status") != "DONE" {
            continue;
        }
        let Some(step) = row["step_index"].as_i64() else {
            continue;
        };
        let Some(ts) = timestamp(&row["created_at"]) else {
            continue;
        };
        let id = agy_key("cli", cascade, step);
        let input_tokens = tokens(&row, "input_tokens");
        let cache_read_tokens = tokens(&row, "cache_read_tokens");
        let output_tokens = tokens(&row, "output_tokens");
        let thinking_tokens = tokens(&row, "thinking_tokens");
        let total = input_tokens + cache_read_tokens + output_tokens + thinking_tokens;
        let model_name = get_str(&row, "model");
        let cost = agy_transcript_cost(
            model_name,
            input_tokens,
            cache_read_tokens,
            output_tokens,
            thinking_tokens,
        );
        let account = agy_turn_account(turns, ts).unwrap_or("");
        store::append(
            db,
            Event {
                id: &id,
                agent: "agy",
                account,
                source: if account.is_empty() {
                    "agy-transcript"
                } else {
                    "agy-cli-log"
                },
                ts,
                model: model_name,
                tokens: total,
                cost,
                project,
            },
        )?;
    }
    if !seen_invalid {
        save_checkpoint(
            db,
            &name,
            &file_sig,
            &TranscriptCursor { offset, turns_hash },
        )?;
    }
    Ok(())
}

fn json_files(root: &Path, filter: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    WalkDir::new(root)
        .max_depth(8)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            !e.file_type().is_dir()
                || !matches!(
                    e.file_name().to_str(),
                    Some("steps" | "tasks" | "scratch" | "raw" | "node_modules")
                )
        })
        .filter_map(|x| x.ok())
        .filter(|e| e.file_type().is_file() && e.file_name().to_str().is_some_and(&filter))
        .map(|e| e.into_path())
        .collect()
}

pub fn is_relevant_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if name == "transcript_full.jsonl"
        || name == "transcript.jsonl"
        || name == "pricing_ledger_v1.json"
        || name.starts_with("conversation_summaries.db")
    {
        return true;
    }
    if name.starts_with("rollout-") && name.ends_with(".jsonl") {
        return true;
    }
    if name.starts_with("cli-") && name.ends_with(".log") {
        return true;
    }
    if name.ends_with(".json")
        && !name.contains(".bak")
        && path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            == Some("account_ledgers")
    {
        return true;
    }
    false
}

pub fn scan(conn: &mut Connection) -> Result<u32> {
    scan_with_change(conn).map(|(errors, _)| errors)
}

pub fn scan_with_change(conn: &mut Connection) -> Result<(u32, bool)> {
    let before_changes = conn.total_changes();
    let mut errors = 0;
    let now = Utc::now().timestamp();
    let codex = remote::codex_home();
    let gemini = remote::gemini();
    let cli = gemini.join("antigravity-cli");
    let agy = gemini.join("antigravity");
    let mut projects = agy_projects(&agy);
    for (conversation, dirs) in agy_projects(&cli) {
        projects.entry(conversation).or_default().extend(dirs);
    }
    // Take a write transaction per source file so realtime ingestion doesn't block quota
    // updates while walking directories. File offsets and new events commit together.
    for root in ["sessions", "archived_sessions"] {
        for path in json_files(&codex.join(root), |n| {
            n.starts_with("rollout-") && n.ends_with(".jsonl")
        }) {
            let tx = conn.transaction()?;
            match codex_file(&tx, &path) {
                Ok(()) => tx.commit()?,
                Err(_) => errors += 1,
            }
        }
    }
    for root in [&cli, &agy] {
        let mut paths = json_files(&root.join("account_ledgers"), |n| {
            n.ends_with(".json") && !n.contains(".bak")
        });
        let pricing = root.join("pricing_ledger_v1.json");
        if pricing.is_file() {
            paths.push(pricing);
        }
        for path in paths {
            let tx = conn.transaction()?;
            match agy_plugin(&tx, &path, &projects) {
                Ok(()) => tx.commit()?,
                Err(_) => errors += 1,
            }
        }
    }
    let transcripts = json_files(&cli.join("brain"), |n| {
        n == "transcript_full.jsonl" || n == "transcript.jsonl"
    });
    let turns = agy_cli_turns(&cli.join("log"));
    for path in transcripts {
        if path.file_name().is_some_and(|s| s == "transcript.jsonl")
            && path.with_file_name("transcript_full.jsonl").is_file()
        {
            continue;
        }
        let tx = conn.transaction()?;
        match agy_transcript(&tx, &path, &projects, &turns) {
            Ok(()) => tx.commit()?,
            Err(_) => errors += 1,
        }
    }
    let tx = conn.transaction()?;
    for project in projects.values().flatten() {
        store::add_project(&tx, "agy", project, "session", now)?;
    }
    tx.commit()?;
    let changed = conn.total_changes() > before_changes;
    let tx = conn.transaction()?;
    store::set(&tx, "local-at", &now)?;
    store::set(&tx, "local-errors", &errors)?;
    tx.commit()?;
    Ok((errors, changed))
}

pub fn watched_paths() -> Vec<PathBuf> {
    vec![
        remote::codex_home().join("sessions"),
        remote::codex_home().join("archived_sessions"),
        remote::gemini().join("antigravity"),
        remote::gemini().join("antigravity-cli"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agy_transcript_attribution_requires_an_authenticated_turn() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
        let first = concat!(
            "I1208 11:00:01.110000 1 server_oauth.go:226] OAuth: authenticated successfully as first@example.test\n",
            "I1208 11:00:04.110000 1 server.go:1887] Sending user message to conversation one\n",
            "I1208 11:00:22.110000 1 server.go:1337] Stream goroutine exited for one\n",
        );
        let second = first.replace("first@", "second@");
        let mut turns = agy_log_turns(first, date);
        let (_, turn) = turns.pop().unwrap();
        let start = turn.start;
        let end = turn.end;
        let scope = remote::agy_scope("first@example.test");
        let mut candidates = vec![turn];
        assert_eq!(
            agy_turn_account(&candidates, start + 5),
            Some(scope.as_str())
        );
        assert!(agy_turn_account(&candidates, start - 1).is_none());
        assert!(agy_turn_account(&candidates, end + 1).is_none());
        candidates.push(agy_log_turns(&second, date).pop().unwrap().1);
        assert!(agy_turn_account(&candidates, start + 5).is_none());
        assert!(agy_log_turns(&format!("{first}{second}"), date).is_empty());
    }

    #[test]
    fn agy_transcript_cost_only_prices_published_models() {
        let son = agy_transcript_cost("claude-sonnet-4-5", 1_000_000, 1_000_000, 100_000, 0).unwrap();
        assert!((son - 4.80).abs() < 1e-9);
        let gem = agy_transcript_cost("gemini-2.5-flash", 1_000_000, 0, 1_000_000, 0).unwrap();
        assert!((gem - 0.75).abs() < 1e-9);
        assert!(agy_transcript_cost("gemini-4-hydrogen-high", 1_000_000, 0, 100_000, 0).is_none());
        assert!(agy_transcript_cost("claude-opus-5-5-high", 1_000_000, 0, 100_000, 0).is_none());
    }
}
