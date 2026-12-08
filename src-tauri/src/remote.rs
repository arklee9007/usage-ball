use crate::store::{hash, Bucket, Identity, Remote};
use chrono::{DateTime, NaiveDate, Utc};
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

pub fn profile() -> PathBuf {
    env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
}
pub fn codex_home() -> PathBuf {
    env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| profile().join(".codex"))
}
pub fn gemini() -> PathBuf {
    profile().join(".gemini")
}

fn exe(name: &str) -> Option<PathBuf> {
    let extra = if name == "agy" {
        env::var_os("LOCALAPPDATA").map(|s| PathBuf::from(s).join("agy/bin/agy.exe"))
    } else {
        let npm = env::var_os("APPDATA")
            .map(PathBuf::from)?
            .join("npm/node_modules/@openai/codex/node_modules/@openai");
        fs::read_dir(npm)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|d| d.file_name().to_string_lossy().starts_with("codex-win32-"))
            .map(|d| d.path().join("vendor"))
            .flat_map(|p| fs::read_dir(p).ok().into_iter().flatten().flatten())
            .map(|d| d.path())
            .flat_map(|p| [p.join("codex/codex.exe"), p.join("bin/codex.exe")])
            .find(|p| p.is_file())
    };
    let native_name = format!("{name}.exe");
    env::var_os("PATH")
        .into_iter()
        .flat_map(|value| env::split_paths(&value).collect::<Vec<_>>())
        .map(|dir| dir.join(&native_name))
        .find(|p| p.is_file())
        .or(extra.filter(|p| p.is_file()))
}

fn http() -> Option<Client> {
    Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(Policy::none())
        .build()
        .ok()
}

fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    // Use the user's existing login and a neutral working directory.
    cmd.current_dir(profile()).stderr(Stdio::null());
    cmd
}

struct Process {
    child: Child,
    lines: Receiver<String>,
}

impl Process {
    fn launch(cmd: &mut Command, piped_input: bool) -> Option<Self> {
        let mut child = cmd
            .stdin(if piped_input {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Some(Self { child, lines })
    }

    fn send(&mut self, value: &Value) -> Option<()> {
        let stdin = self.child.stdin.as_mut()?;
        writeln!(stdin, "{value}").ok()?;
        stdin.flush().ok()
    }

    fn call(&mut self, id: i32, method: &str, params: Option<Value>) -> Option<Value> {
        let mut request = json!({"id":id, "method":method});
        if let Some(p) = params {
            request["params"] = p;
        }
        self.send(&request)?;
        let end = Instant::now() + Duration::from_secs(28);
        loop {
            let line = self
                .lines
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .ok()?;
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if v["id"].as_i64() == Some(i64::from(id)) {
                    return Some(v);
                }
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

pub fn codex_scope(id: &str) -> String {
    format!("codex:{}", hash(id))
}
pub fn agy_scope(email: &str) -> String {
    format!("acct_{}", &hash(&email.trim().to_lowercase())[..16])
}

fn codex_identity(value: &Value) -> Option<Identity> {
    let account = value.pointer("/result/account")?.as_object()?;
    let id = value
        .pointer("/result/workspaceRouting/chatgptAccountId")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/result/userId").and_then(Value::as_str));
    let email = account.get("email").and_then(Value::as_str);
    let key = id
        .map(codex_scope)
        .unwrap_or_else(|| format!("codex:{}", hash(email.unwrap_or("API Key"))));
    let label = email
        .filter(|s| !s.trim().is_empty())
        .or_else(|| account.get("workspaceName").and_then(Value::as_str))
        .or_else(|| {
            (account.get("type").and_then(Value::as_str) == Some("apiKey")).then_some("API Key")
        })
        .unwrap_or_default();
    let plan = account
        .get("planType")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(Identity {
        key,
        label: label.into(),
        plan,
        plan_expires_on: None,
        reset_count: None,
    })
}

fn reset_count(quota: &Value) -> Option<u64> {
    quota
        .pointer("/rateLimitResetCredits/availableCount")?
        .as_u64()
}

fn web_reset_count(account: &str) -> Option<u64> {
    let raw = fs::read(codex_home().join("auth.json")).ok()?;
    let login: Value = serde_json::from_slice(&raw).ok()?;
    let tokens = login.get("tokens")?;
    if tokens["account_id"].as_str()? != account {
        return None;
    }
    let reply: Value = http()?
        .get("https://chatgpt.com/backend-api/wham/rate-limit-reset-credits")
        .bearer_auth(tokens["access_token"].as_str()?)
        .header("ChatGPT-Account-Id", account)
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .ok()?;
    reply["available_count"].as_u64()
}

fn codex_bucket(v: &Value) -> Option<Bucket> {
    let mut group = Bucket {
        name: "Codex".into(),
        ..Default::default()
    };
    let mut found = false;
    for w in [&v["primary"], &v["secondary"]] {
        let q = match w["windowDurationMins"].as_i64() {
            Some(300) => &mut group.short,
            Some(10080) => &mut group.weekly,
            _ => continue,
        };
        q.remaining = w["usedPercent"]
            .as_f64()
            .filter(|p| (0.0..=100.0).contains(p))
            .map(|p| 100.0 - p);
        q.resets_at = w["resetsAt"].as_i64().filter(|n| *n > 0);
        found |= q.remaining.is_some() || q.resets_at.is_some();
    }
    found.then_some(group)
}

pub fn codex() -> Remote {
    let mut r = Remote::new("codex");
    let Some(bin) = exe("codex") else {
        r.state = "missing".into();
        return r;
    };
    r.state = "offline".into();
    let Some(mut child) = Process::launch(
        command(&bin).args(["app-server", "--listen", "stdio://"]),
        true,
    ) else {
        return r;
    };
    let hello = json!({"clientInfo":{"name":"usage-ball","version":"1.0.0"},"capabilities":{"experimentalApi":true}});
    if child
        .call(1, "initialize", Some(hello))
        .and_then(|v| v.get("result").cloned())
        .is_none()
    {
        return r;
    }
    if child.send(&json!({"method":"initialized"})).is_none() {
        return r;
    }
    let args = json!({"refreshToken":false});
    let Some(before) = child.call(2, "account/read", Some(args.clone())) else {
        return r;
    };
    if before
        .pointer("/result/account")
        .is_some_and(Value::is_null)
    {
        r.state = "signed-out".into();
        return r;
    }
    let Some(mut identity) = codex_identity(&before) else {
        return r;
    };
    r.identity = Some(identity.clone());
    let quota = child.call(3, "account/rateLimits/read", None);
    let quota = quota.as_ref().and_then(|v| v.get("result"));
    let workspace = before
        .pointer("/result/workspaceRouting/chatgptAccountId")
        .and_then(Value::as_str);
    let resets = quota
        .and_then(reset_count)
        .or_else(|| workspace.and_then(web_reset_count));
    let usage = child.call(4, "account/usage/read", None);
    let Some(after) = child.call(5, "account/read", Some(args)) else {
        return r;
    };
    if !codex_identity(&after).is_some_and(|a| a.key == identity.key) {
        r.state = "changed".into();
        r.identity = None;
        return r;
    }
    if let Some(q) = quota {
        let request_account = q["accountId"].as_str().map(codex_scope);
        if request_account
            .as_ref()
            .is_some_and(|key| key != &identity.key)
        {
            r.state = "changed".into();
            r.identity = None;
            return r;
        }
        let bucket = &q["rateLimits"];
        if let Some(plan) = bucket["planType"].as_str() {
            identity.plan = Some(plan.to_string());
        }
        r.quota_fetched = true;
        r.buckets.extend(codex_bucket(bucket));
        r.state = "online".into();
    }
    identity.reset_count = resets;
    r.identity = Some(identity);
    if let Some(ref u) = usage {
        r.official_total = u
            .pointer("/result/summary/lifetimeTokens")
            .and_then(Value::as_i64)
            .filter(|n| *n >= 0);
        if let Some(values) = u
            .pointer("/result/dailyUsageBuckets")
            .and_then(Value::as_array)
        {
            r.official_days.extend(values.iter().filter_map(|v| {
                let day = v["startDate"].as_str()?;
                chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
                Some((day.to_string(), v["tokens"].as_i64().filter(|n| *n >= 0)?))
            }));
        }
    }
    r.usage_status = if r.official_total.is_some() {
        "available"
    } else if usage
        .as_ref()
        .and_then(|v| v.pointer("/error/code"))
        .and_then(Value::as_i64)
        == Some(-32601)
    {
        "unsupported"
    } else {
        "unavailable"
    }
    .into();
    r.checked_at = Utc::now().timestamp();
    r
}

#[derive(serde::Deserialize)]
struct AgyIdentity {
    id_token_email: Option<String>,
    token: Option<AgyToken>,
}

#[derive(serde::Deserialize)]
struct AgyToken {
    access_token: Option<String>,
}

impl AgyIdentity {
    fn access_token(&self) -> Option<&str> {
        self.token
            .as_ref()?
            .access_token
            .as_deref()
            .filter(|token| !token.trim().is_empty())
    }
}

pub fn agy_identity_file() -> PathBuf {
    gemini().join("antigravity-cli/antigravity-oauth-token")
}

fn agy_login(path: &Path) -> Option<AgyIdentity> {
    for attempt in 0..4 {
        if let Ok(file) = fs::File::open(path) {
            if let Ok(login) = serde_json::from_reader(BufReader::new(file)) {
                return Some(login);
            }
        }
        if !path.is_file() || attempt == 3 {
            break;
        }
        // The CLI can rewrite the login document during OAuth refresh.
        std::thread::sleep(Duration::from_millis(160));
    }
    None
}

struct AgyEmail {
    address: String,
    verified: bool,
}

fn resolve_agy_email(
    login: &AgyIdentity,
    verify: impl FnOnce(&AgyIdentity) -> Option<String>,
) -> Option<AgyEmail> {
    if let Some(address) = verify(login) {
        return Some(AgyEmail {
            address,
            verified: true,
        });
    }
    let hint = login.id_token_email.as_deref()?.trim();
    hint.contains('@').then(|| AgyEmail {
        address: hint.to_owned(),
        verified: false,
    })
}

pub fn agy_email(path: &Path) -> Option<String> {
    resolve_agy_email(&agy_login(path)?, verified_agy_email).map(|email| email.address)
}

fn verified_agy_email(login: &AgyIdentity) -> Option<String> {
    let access_token = login.access_token()?;
    let user: Value = http()?
        .get("https://www.googleapis.com/oauth2/v3/userinfo")
        .bearer_auth(access_token)
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .ok()?;
    let email = user["email"].as_str()?.trim();
    (user["email_verified"].as_bool() == Some(true) && email.contains('@'))
        .then(|| email.to_owned())
}

fn agy_identity(email: &str) -> Identity {
    let mut identity = Identity {
        key: agy_scope(email),
        label: email.into(),
        ..Default::default()
    };
    for root in [
        gemini().join("antigravity-cli"),
        gemini().join("antigravity"),
    ] {
        let Ok(raw) = fs::read(root.join("token_usage_archive_v2.json")) else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<Value>(&raw) else {
            continue;
        };
        let plan = &v["planStatus"];
        if plan["email"]
            .as_str()
            .is_some_and(|e| e.eq_ignore_ascii_case(email))
        {
            identity.plan = plan["planName"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            identity.plan_expires_on = plan["validEndDate"]
                .as_str()
                .and_then(|date| NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok());
            if identity.plan.is_some() || identity.plan_expires_on.is_some() {
                break;
            }
        }
    }
    identity
}

pub fn agy() -> Remote {
    let first = agy_once();
    if first.state == "changed" {
        std::thread::sleep(Duration::from_secs(2));
        return agy_once();
    }
    first
}

fn agy_once() -> Remote {
    let mut r = Remote::new("agy");
    r.usage_status = "quota-only".into();
    let path = agy_identity_file();
    let before = agy_login(&path);
    let Some(bin) = exe("agy") else {
        r.state = "missing".into();
        return r;
    };
    r.state = "offline".into();
    let Some(child) = Process::launch(command(&bin).args(["usage", "--json"]), false) else {
        return r;
    };
    let end = Instant::now() + Duration::from_secs(45);
    let mut raw = String::new();
    while let Ok(line) = child
        .lines
        .recv_timeout(end.saturating_duration_since(Instant::now()))
    {
        raw.push_str(&line);
        raw.push('\n');
        if raw.len() > 2_000_000 {
            return r;
        }
    }
    let same_login = || {
        let after = agy_login(&path);
        before.as_ref().and_then(AgyIdentity::access_token)
            == after.as_ref().and_then(AgyIdentity::access_token)
            && before.as_ref().and_then(|l| l.id_token_email.as_deref())
                == after.as_ref().and_then(|l| l.id_token_email.as_deref())
    };
    if !same_login() {
        r.state = "changed".into();
        return r;
    }
    let parsed = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')).ok();
    let groups = parsed
        .as_ref()
        .and_then(|v| v.pointer("/command/data/groups"))
        .and_then(Value::as_array);
    let email = before
        .as_ref()
        .and_then(|login| resolve_agy_email(login, verified_agy_email));
    if !same_login() {
        r.state = "changed".into();
        return r;
    }
    r.identity = email.as_ref().map(|email| agy_identity(&email.address));
    if let Some(groups) = groups {
        // A stale email hint can identify the card, but new quotas require a verified account.
        if !email.is_some_and(|email| email.verified) {
            r.state = "identity-unknown".into();
            return r;
        }
        for g in groups {
            let Some(name) = g["name"].as_str() else {
                continue;
            };
            let mut group = Bucket {
                name: name.to_string(),
                ..Default::default()
            };
            if let Some(buckets) = g["buckets"].as_array() {
                for b in buckets {
                    let target = match b["window"].as_str() {
                        Some("5h") => &mut group.short,
                        Some("weekly") => &mut group.weekly,
                        _ => continue,
                    };
                    target.disabled = b["disabled"].as_bool().unwrap_or(false);
                    if !target.disabled {
                        target.remaining = b["remaining_fraction"]
                            .as_f64()
                            .filter(|p| (0.0..=1.0).contains(p))
                            .map(|p| p * 100.0);
                        target.resets_at = b["reset_time"]
                            .as_str()
                            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
                            .map(|t| t.timestamp());
                    }
                }
            }
            r.buckets.push(group);
        }
        r.quota_fetched = true;
        r.state = "online".into();
    } else if before.is_none() {
        r.state = if path.exists() {
            "identity-unknown"
        } else {
            "signed-out"
        }
        .into();
    }
    r.checked_at = Utc::now().timestamp();
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_agy_email_takes_priority_over_the_saved_hint() {
        let login: AgyIdentity =
            serde_json::from_value(json!({"id_token_email": "previous@example.test"})).unwrap();
        let verified = resolve_agy_email(&login, |_| Some("current@example.test".into())).unwrap();
        assert_eq!(verified.address, "current@example.test");
        assert!(verified.verified);

        let fallback = resolve_agy_email(&login, verified_agy_email).unwrap();
        assert_eq!(fallback.address, "previous@example.test");
        assert!(!fallback.verified);

        let unknown: AgyIdentity = serde_json::from_value(json!({"id_token_email": ""})).unwrap();
        assert!(resolve_agy_email(&unknown, verified_agy_email).is_none());
    }
}
