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
        ..Default::default()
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

fn agy_identity_file_in(dir: &Path) -> PathBuf {
    let unified = dir.join("antigravity-oauth-token-unified");
    if unified.is_file() {
        unified
    } else {
        dir.join("antigravity-oauth-token")
    }
}

pub fn agy_profile_root(data_dir: Option<&Path>) -> PathBuf {
    let legacy = Path::new(r"D:\agy-profiles");
    if legacy.is_dir() {
        return legacy.to_path_buf();
    }
    if let Some(dir) = data_dir {
        return dir.join("agy-profiles");
    }
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(profile)
        .join("Usage Ball Data")
        .join("agy-profiles")
}

pub fn ensure_agy_profile_dirs(data_dir: Option<&Path>) -> PathBuf {
    let root = agy_profile_root(data_dir);
    for name in ["terminal", "desktop"] {
        let _ = fs::create_dir_all(root.join(name));
    }
    root
}

pub fn launch_agy_login(profile_name: &str, data_dir: Option<&Path>) -> std::result::Result<(), String> {
    if !matches!(profile_name, "terminal" | "desktop") {
        return Err("无效的配置类型".into());
    }
    let profile_dir = ensure_agy_profile_dirs(data_dir).join(profile_name);
    let bin = exe("agy").ok_or_else(|| "未找到 agy 命令".to_string())?;
    let mut cmd = Command::new(&bin);
    cmd.arg("login")
        .current_dir(&profile_dir)
        .env("USERPROFILE", &profile_dir)
        .env("HOME", &profile_dir)
        .env("SSH_CONNECTION", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x00000010;
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    }
    cmd.spawn().map_err(|e| format!("无法启动登录窗口: {e}"))?;
    Ok(())
}

pub fn agy_identity_file_for(home: Option<&Path>) -> PathBuf {
    let gemini_dir = home.map(|h| h.join(".gemini")).unwrap_or_else(gemini);
    agy_identity_file_in(&gemini_dir.join("antigravity-cli"))
}

#[allow(dead_code)]
pub fn agy_identity_file() -> PathBuf {
    agy_identity_file_for(None)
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

fn is_valid_agy_email(email: &str) -> bool {
    let Some((name, domain)) = email.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && domain.contains('.')
        && !domain.contains('@')
        && !email.contains(char::is_whitespace)
}

pub fn agy_authenticated_email(line: &str) -> Option<&str> {
    let (prefix, email) = line.rsplit_once("] OAuth: authenticated successfully as ")?;
    let source = prefix.split_whitespace().last()?;
    let (file, _) = source.split_once(':')?;
    let email = email.trim();
    (file == "server_oauth.go" && is_valid_agy_email(email)).then_some(email)
}

pub fn agy_terminal_email_from(path: &Path) -> Option<String> {
    let login = agy_login(path)?;
    login.access_token()?;
    let email = login.id_token_email.as_deref()?.trim();
    is_valid_agy_email(email).then(|| email.to_string())
}

pub fn agy_desktop_app_storage_file() -> Option<PathBuf> {
    env::var_os("APPDATA").map(|dir| {
        PathBuf::from(dir)
            .join("Antigravity")
            .join("app_storage.json")
    })
}

pub fn agy_desktop_email_from(path: &Path) -> Option<String> {
    let raw = fs::read(path).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    let email = v.get("agy.onboarding.lastLoginUsername")?.as_str()?.trim();
    is_valid_agy_email(email).then(|| email.to_string())
}

pub fn actual_agy_logins() -> (Option<(String, String)>, Option<(String, String)>) {
    let terminal = agy_terminal_email_from(&agy_identity_file_for(None))
        .map(|email| (agy_scope(&email), email));
    let desktop = agy_desktop_app_storage_file()
        .and_then(|path| agy_desktop_email_from(&path))
        .map(|email| (agy_scope(&email), email));
    (terminal, desktop)
}

pub fn agy_log_account(log: &str) -> Option<&str> {
    let mut emails = log.lines().filter_map(agy_authenticated_email);
    let first = emails.next()?;
    emails
        .all(|email| email.eq_ignore_ascii_case(first))
        .then_some(first)
}

fn agy_identity(email: &str, home: Option<&Path>) -> Identity {
    let mut identity = Identity {
        key: agy_scope(email),
        label: email.into(),
        ..Default::default()
    };
    let mut roots = Vec::new();
    if let Some(h) = home {
        let g = h.join(".gemini");
        roots.push(g.join("antigravity-cli"));
        roots.push(g.join("antigravity"));
    }
    roots.push(gemini().join("antigravity-cli"));
    roots.push(gemini().join("antigravity"));
    for root in roots {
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

#[allow(dead_code)]
pub fn agy() -> Remote {
    agy_with_home(None)
}

pub fn agy_with_home(home: Option<&Path>) -> Remote {
    let first = agy_once(home);
    if first.state == "changed" {
        std::thread::sleep(Duration::from_secs(2));
        return agy_once(home);
    }
    first
}

pub fn agy_profiles(data_dir: Option<&Path>) -> Vec<(String, Remote)> {
    let root = ensure_agy_profile_dirs(data_dir);
    let handles: Vec<_> = ["terminal", "desktop"]
        .into_iter()
        .map(|name| {
            let name = name.to_string();
            let path = root.join(&name);
            std::thread::spawn(move || (name, agy_with_home(Some(&path))))
        })
        .collect();
    let mut results: Vec<(String, Remote)> = handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .collect();
    let (actual_terminal, _) = actual_agy_logins();
    let missing_terminal_quota = actual_terminal.as_ref().is_some_and(|(key, _)| {
        !results
            .iter()
            .any(|(_, r)| r.identity.as_ref().map(|id| id.key.as_str()) == Some(key.as_str()))
    });
    if results.iter().any(|(_, r)| r.state == "signed-out") || missing_terminal_quota {
        results.push(("default".into(), agy_with_home(None)));
    }
    results
}

fn agy_once(home: Option<&Path>) -> Remote {
    let mut r = Remote::new("agy");
    r.usage_status = "quota-only".into();
    let path = agy_identity_file_for(home);
    let before = agy_login(&path);
    let Some(bin) = exe("agy") else {
        r.state = "missing".into();
        return r;
    };
    r.state = "offline".into();
    // A quota response contains no email. Use the authenticated principal from
    // this exact invocation's private log, never the OAuth file's email hint.
    let Ok(log_dir) = tempfile::tempdir() else {
        return r;
    };
    let log_path = log_dir.path().join("usage.log");
    let mut cmd = command(&bin);
    if let Some(h) = home {
        cmd.env("USERPROFILE", h)
            .env("HOME", h)
            .env("SSH_CONNECTION", "1");
    }
    let Some(mut child) = Process::launch(
        cmd.arg("--log-file")
            .arg(&log_path)
            .args(["usage", "--json"]),
        false,
    ) else {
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
    let succeeded = loop {
        match child.child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => break false,
        }
    };
    r.checked_at = Utc::now().timestamp();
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
    let parsed = succeeded
        .then(|| serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')).ok())
        .flatten();
    let groups = parsed
        .as_ref()
        .and_then(|v| v.pointer("/command/data/groups"))
        .and_then(Value::as_array);
    let log = fs::read_to_string(log_path).unwrap_or_default();
    let email = agy_log_account(&log);
    r.identity = email.map(|e| agy_identity(e, home));
    if let Some(groups) = groups {
        if email.is_none() {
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
                            .map(|t| t.timestamp())
                            .filter(|ts| *ts > 0);
                    }
                }
            }
            if [&group.short, &group.weekly]
                .iter()
                .any(|q| q.disabled || q.remaining.is_some())
            {
                r.buckets.push(group);
            }
        }
        if !r.buckets.is_empty() {
            r.quota_fetched = true;
            r.state = "online".into();
        }
    } else if before.is_none() && email.is_none() {
        r.state = if path.exists() {
            "identity-unknown"
        } else {
            "signed-out"
        }
        .into();
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_identity_requires_one_account_authenticated_by_that_invocation() {
        let hint = "I1208 10:00:00.000 1 server_oauth.go:221] applyAuthResult: email=previous@example.test";
        let current = "I1208 10:00:00.001 1 server_oauth.go:226] OAuth: authenticated successfully as current@example.test";
        let changed = current.replace("current@", "another@");
        assert!(agy_log_account(hint).is_none());
        assert_eq!(
            agy_log_account(&format!("{hint}\n{current}")),
            Some("current@example.test")
        );
        assert!(agy_log_account(&format!("{current}\n{changed}")).is_none());
    }

    #[test]
    fn agy_identity_file_prefers_unified_and_falls_back_to_legacy() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("antigravity-oauth-token");
        let unified = dir.path().join("antigravity-oauth-token-unified");

        assert_eq!(agy_identity_file_in(dir.path()), legacy);

        fs::write(&legacy, "{}").unwrap();
        assert_eq!(agy_identity_file_in(dir.path()), legacy);

        fs::write(&unified, "{}").unwrap();
        assert_eq!(agy_identity_file_in(dir.path()), unified);
    }

    #[test]
    fn agy_login_reads_unified_identity_format() {
        let dir = tempfile::tempdir().unwrap();
        let unified = dir.path().join("antigravity-oauth-token-unified");
        fs::write(
            &unified,
            r#"{"token":{"access_token":"test-access","token_type":"Bearer","refresh_token":"test-refresh","expiry":"2026-12-16T00:00:00Z"},"auth_method":"consumer","unified":true,"id_token_email":"user@example.test","tier_display_name":"Pro"}"#,
        )
        .unwrap();
        let login = agy_login(&unified).expect("unified login should parse");
        assert_eq!(login.id_token_email.as_deref(), Some("user@example.test"));
        assert_eq!(login.access_token(), Some("test-access"));
    }

    #[test]
    fn agy_identity_file_for_uses_profile_home() {
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join(".gemini").join("antigravity-cli");
        fs::create_dir_all(&cli).unwrap();
        let unified = cli.join("antigravity-oauth-token-unified");
        fs::write(&unified, "{}").unwrap();
        assert_eq!(agy_identity_file_for(Some(dir.path())), unified);
    }

    #[test]
    fn ensure_agy_profile_dirs_creates_terminal_and_desktop() {
        let dir = tempfile::tempdir().unwrap();
        let root = agy_profile_root(Some(dir.path()));
        if !Path::new(r"D:\agy-profiles").is_dir() {
            let created = ensure_agy_profile_dirs(Some(dir.path()));
            assert_eq!(created, root);
            assert!(created.join("terminal").is_dir());
            assert!(created.join("desktop").is_dir());
        }
    }

    #[test]
    fn actual_agy_email_helpers_parse_terminal_and_desktop_files() {
        let dir = tempfile::tempdir().unwrap();
        let term_file = dir.path().join("antigravity-oauth-token-unified");
        fs::write(
            &term_file,
            r#"{"id_token_email":"user2026@example.com","token":{"access_token":"tok"}}"#,
        )
        .unwrap();
        assert_eq!(
            agy_terminal_email_from(&term_file).as_deref(),
            Some("user2026@example.com")
        );

        let app_storage = dir.path().join("app_storage.json");
        fs::write(
            &app_storage,
            r#"{"agy.onboarding.lastLoginUsername":"desk9007@example.com"}"#,
        )
        .unwrap();
        assert_eq!(
            agy_desktop_email_from(&app_storage).as_deref(),
            Some("desk9007@example.com")
        );

        fs::write(&app_storage, r#"{"agy.onboarding.lastLoginUsername":""}"#).unwrap();
        assert_eq!(agy_desktop_email_from(&app_storage), None);
    }
}
