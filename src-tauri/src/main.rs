#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod local;
mod remote;
mod store;
mod widget;
mod surface;

use chrono::Datelike;
use notify::{RecursiveMode, Watcher};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
use store::{Settings, View};
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

enum SyncRequest {
    Now,
    ScheduleChanged,
}

struct App {
    zone_item: MenuItem<tauri::Wry>,
    db: PathBuf,
    data_dir: PathBuf,
    refresh: mpsc::Sender<SyncRequest>,
    busy: Arc<AtomicBool>,
    smoke: Option<PathBuf>,
    surface: Mutex<surface::Layout>,
}

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}
fn setup_error(error: Box<dyn std::error::Error + Send + Sync>) -> Box<dyn std::error::Error> {
    error
}
fn settings(db: &Path) -> store::Result<Settings> {
    Ok(store::get(&store::open(db)?, "settings").unwrap_or_default())
}
fn known(agent: &str) -> bool {
    matches!(agent, "codex" | "agy" | "claude")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    view: View,
    current: [View; 3],
    settings: Settings,
    busy: bool,
    autostart: bool,
    expiry_accounts: Vec<store::AccountExpiryItem>,
}

#[tauri::command]
async fn dashboard(
    detailed: Option<bool>,
    app: AppHandle,
    state: State<'_, App>,
    agent: Option<String>,
    account: Option<String>,
    agy_account: Option<String>,
) -> Result<Snapshot, String> {
    let db = state.db.clone();
    let detail = detailed.unwrap_or(true);
    let busy = state.busy.load(Ordering::Relaxed);
    let autostart = autostart_value(&app).unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let db = store::open(&db)?;
        let settings: Settings = store::get(&db, "settings").unwrap_or_default();
        let selected = agent
            .as_deref()
            .filter(|s| known(s))
            .unwrap_or(&settings.agent);
        let agy_sel = agy_account
            .as_deref()
            .or_else(|| (selected == "agy").then_some(account.as_deref()).flatten());
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Snapshot {
            view: store::view(&db, selected, detail, account.as_deref())?,
            current: [
                store::view(&db, "codex", false, None)?,
                store::view(&db, "agy", false, agy_sel)?,
                store::view(&db, "claude", false, None)?,
            ],
            settings,
            busy,
            autostart,
            expiry_accounts: if detail {
                store::expiry_accounts(&db)?
            } else {
                Vec::new()
            },
        })
    })
    .await
    .map_err(message)?
    .map_err(message)
}

#[tauri::command]
fn preferences(
    app: AppHandle,
    state: State<'_, App>,
    theme: String,
    agent: String,
    group: usize,
    pinned: bool,
    opacity: Option<u8>,
) -> Result<(), String> {
    if !known(&agent)
        || !matches!(theme.as_str(), "dark" | "light")
        || group > 64
        || opacity.is_some_and(|v| !(40..=100).contains(&v))
    {
        return Err("无效设置".into());
    }
    if let Some(w) = app.get_webview_window("ball") {
        w.set_always_on_top(pinned).map_err(message)?;
    }
    let mut db = store::open(&state.db).map_err(message)?;
    store::update_settings(&mut db, |p| {
        p.theme = theme;
        p.agent = agent;
        p.group = group;
        p.pinned = pinned;
        if let Some(v) = opacity {
            p.opacity = v;
        }
    })
    .map_err(message)?;
    let _ = app.emit("usage-changed", ());
    Ok(())
}

#[tauri::command]
fn refresh_quota(state: State<'_, App>) -> Result<(), String> {
    state.refresh.send(SyncRequest::Now).map_err(message)
}

#[tauri::command]
fn agy_login_profile(state: State<'_, App>, profile: String) -> Result<(), String> {
    remote::launch_agy_login(&profile, Some(&state.data_dir))
}

fn zone_caption(zone: &str) -> String {
    let name = match zone {
        "" => "跟随系统",
        "Asia/Shanghai" => "北京时间",
        "Asia/Tokyo" => "东京",
        "America/New_York" => "纽约",
        "America/Los_Angeles" => "洛杉矶",
        "Europe/London" => "伦敦",
        other => other,
    };
    format!("时区设置（{name}）")
}

#[tauri::command]
fn sync_settings(
    app: AppHandle,
    state: State<'_, App>,
    minutes: u64,
    time_zone: String,
    on_start: bool,
) -> Result<(), String> {
    if !time_zone.is_empty() && time_zone.parse::<chrono_tz::Tz>().is_err() {
        return Err("无效时区".into());
    }
    if !matches!(minutes, 1 | 5 | 15 | 60 | 180 | 360 | 720 | 1440) {
        return Err("无效同步间隔".into());
    }
    let mut db = store::open(&state.db).map_err(message)?;
    let caption = zone_caption(&time_zone);
    store::update_settings(&mut db, |p| {
        p.sync_minutes = minutes;
        p.time_zone = time_zone;
        p.sync_on_start = on_start;
    })
    .map_err(message)?;
    state.zone_item.set_text(caption).map_err(message)?;
    state
        .refresh
        .send(SyncRequest::ScheduleChanged)
        .map_err(message)?;
    app.emit("usage-changed", ()).map_err(message)
}

#[tauri::command]
fn save_account_expiry(
    app: AppHandle,
    state: State<'_, App>,
    agent: String,
    key: String,
    mode: String,
    day: Option<u8>,
    date: Option<String>,
) -> Result<(), String> {
    if !known(&agent) || key.trim().is_empty() {
        return Err("无效账号".into());
    }
    let parsed_date = match date.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(
            chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d")
                .map_err(|_| "日期格式应为 YYYY-MM-DD".to_string())?,
        ),
        None => None,
    };
    let rule = match mode.as_str() {
        "monthly" => {
            let d = day
                .or_else(|| parsed_date.map(|dt| dt.day() as u8))
                .ok_or_else(|| "请填写每月续费日（1-31）".to_string())?;
            if !(1..=31).contains(&d) {
                return Err("续费日必须在 1 到 31 之间".into());
            }
            store::ManualExpiry {
                mode,
                date: parsed_date,
                day: Some(d),
            }
        }
        "fixed" => {
            let d = parsed_date.ok_or_else(|| "请选择固定到期日期".to_string())?;
            store::ManualExpiry {
                mode,
                date: Some(d),
                day: None,
            }
        }
        "none" => store::ManualExpiry {
            mode,
            date: None,
            day: None,
        },
        _ => return Err("无效到期模式".into()),
    };
    let mut db = store::open(&state.db).map_err(message)?;
    store::set_manual_expiry(&mut db, &agent, key.trim(), rule).map_err(message)?;
    app.emit("usage-changed", ()).map_err(message)
}

#[tauri::command]
async fn add_project_folder(
    app: AppHandle,
    state: State<'_, App>,
    folder: String,
) -> Result<(), String> {
    let db = state.db.clone();
    tauri::async_runtime::spawn_blocking(move || -> store::Result<()> {
        let folder = local::workspace(folder.trim().trim_matches('"'));
        if !Path::new(&folder).is_dir() {
            return Err("请输入一个存在的绝对目录路径".into());
        }
        let path = local::workspace(&fs::canonicalize(folder)?.to_string_lossy());
        store::add_project(
            &store::open(&db)?,
            "all",
            &path,
            "manual",
            chrono::Utc::now().timestamp(),
        )?;
        app.emit("usage-changed", ())?;
        Ok(())
    })
    .await
    .map_err(message)?
    .map_err(message)
}

#[tauri::command]
fn quit_ball(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn startup(app: AppHandle, enabled: bool) -> Result<bool, String> {
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE},
        RegKey,
    };
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let key = if enabled {
        root.create_subkey(RUN_KEY).map_err(message)?.0
    } else {
        match root.open_subkey_with_flags(RUN_KEY, KEY_QUERY_VALUE | KEY_SET_VALUE) {
            Ok(key) => key,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(message(error)),
        }
    };
    let exe = std::env::current_exe().map_err(message)?;
    let exe = exe.to_string_lossy();
    if enabled && !autostart_value(&app).unwrap_or(false) {
        key.set_value("UsageBall", &format!("\"{exe}\""))
            .map_err(message)?;
    }
    if !enabled {
        for name in ["UsageBall", "Usage Ball"] {
            if key
                .get_value::<String, _>(name)
                .is_ok_and(|value| value.trim_matches('"').eq_ignore_ascii_case(&exe))
            {
                key.delete_value(name).map_err(message)?;
            }
        }
    }
    autostart_value(&app).map_err(message)
}


fn menu_action(app: &AppHandle, event: tauri::menu::MenuEvent) {
    match event.id().as_ref() {
        action @ ("show" | "sync-settings" | "time-zone" | "theme") => { let _ = app.emit("surface-action", action); }
        "sync" => { let _ = refresh_quota(app.state()); }
        "quit" => app.exit(0),
        _ => {}
    }
}

#[tauri::command]
fn web_ready(window: WebviewWindow, state: State<'_, App>, verified: Option<bool>) -> Result<(), String> {
    surface::show(&window).map_err(message)?;
    if let (Some(path),Some(result)) = (&state.smoke, verified) {
        let data=serde_json::json!({"webviewReady":[window.label()],"expandCollapse":result,"appVersion":env!("CARGO_PKG_VERSION")});
        fs::write(path, data.to_string()).map_err(message)?;
    }
    Ok(())
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn autostart_value(_: &AppHandle) -> std::io::Result<bool> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let key = match root.open_subkey(RUN_KEY) {
        Ok(key) => key,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let exe = std::env::current_exe()?;
    Ok(["UsageBall", "Usage Ball"].into_iter().any(|name| {
        key.get_value::<String, _>(name).is_ok_and(|value| {
            value
                .trim_matches('"')
                .eq_ignore_ascii_case(&exe.to_string_lossy())
        })
    }))
}

fn work_area(window: &WebviewWindow) -> store::Result<[i32; 4]> {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    let hwnd = window.hwnd()?.0;
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok([
        info.rcWork.left,
        info.rcWork.top,
        info.rcWork.right,
        info.rcWork.bottom,
    ])
}

fn workers(
    app: AppHandle,
    db: PathBuf,
    busy: Arc<AtomicBool>,
    requests: mpsc::Receiver<SyncRequest>,
) {
    let db_local = db.clone();
    let local_app = app.clone();
    let (initial, imported) = mpsc::sync_channel(1);
    let (scan_local, local_changes) = mpsc::sync_channel(1);
    let watch_changes = scan_local.clone();
    std::thread::spawn(move || {
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if event.as_ref().is_ok_and(|e| {
                (e.kind.is_create() || e.kind.is_modify() || e.kind.is_remove())
                    && e.paths.iter().any(|p| local::is_relevant_path(p))
            }) {
                let _ = watch_changes.try_send(());
            }
        });
        let mut _watcher = watcher.ok();
        if let Some(w) = _watcher.as_mut() {
            for path in local::watched_paths() {
                if path.is_dir() {
                    let _ = w.watch(&path, RecursiveMode::Recursive);
                }
            }
        }
        let mut first = Some(initial);
        loop {
            let is_first = first.is_some();
            if let Ok(mut conn) = store::open(&db_local) {
                if let Ok((_, changed)) = local::scan_with_change(&mut conn) {
                    if is_first || changed {
                        let _ = local_app.emit("usage-changed", ());
                    }
                }
            }
            if let Some(s) = first.take() {
                let _ = s.try_send(());
            }
            if local_changes.recv_timeout(Duration::from_secs(60)).is_ok() {
                std::thread::sleep(Duration::from_millis(3000));
                while local_changes.try_recv().is_ok() {}
            }
        }
    });
    std::thread::spawn(move || {
        // Import existing local usage before taking the first reconciliation baseline.
        let _ = imported.recv_timeout(Duration::from_secs(3));
        let mut last = Instant::now();
        let mut start_now = settings(&db).unwrap_or_default().sync_on_start;
        let mut retry = false;
        let (export, exports) = mpsc::sync_channel(1);
        let export_db = db.clone();
        std::thread::spawn(move || while exports.recv().is_ok() {
            if let Ok(c) = store::open(&export_db) {
                if let Err(e) = widget::export(&c) { eprintln!("Widget export failed: {e}"); }
            }
        });
        loop {
            let minutes = settings(&db).unwrap_or_default().sync_minutes.clamp(1, 1440);
            let wait = Duration::from_secs(if retry { 60 } else { minutes * 60 }).saturating_sub(last.elapsed());
            if !start_now {
                match requests.recv_timeout(wait) {
                    Ok(SyncRequest::ScheduleChanged) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Ok(SyncRequest::Now) => retry = false,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
            start_now = false;
            while requests.try_recv().is_ok() {}
            busy.store(true, Ordering::Relaxed);
            let _ = scan_local.try_send(());
            let _ = app.emit("usage-changed", ());
            // Only the coordinator writes results. Late replies cannot overwrite a newer round.
            enum SyncResult {
                Codex(store::Remote),
                Agy(Vec<(String, store::Remote)>),
            }
            let (send, replies) = mpsc::channel();
            let mut pending = vec!["codex", "agy"];
            {
                let send = send.clone();
                std::thread::spawn(move || { let _ = send.send(SyncResult::Codex(remote::codex())); });
            }
            {
                let send = send.clone();
                let data_dir = db.parent().map(Path::to_path_buf);
                std::thread::spawn(move || { let _ = send.send(SyncResult::Agy(remote::agy_profiles(data_dir.as_deref()))); });
            }
            drop(send);
            let deadline = Instant::now() + Duration::from_secs(100);
            let mut failed = false;
            while let Ok(item) = replies.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                match item {
                    SyncResult::Codex(result) => {
                        pending.retain(|&agent| agent != result.agent);
                        failed |= matches!(result.state.as_str(), "offline" | "changed" | "pending");
                        failed |= store::open(&db).and_then(|mut c| store::save_remote(&mut c, &result)).is_err();
                    }
                    SyncResult::Agy(results) => {
                        pending.retain(|&agent| agent != "agy");
                        failed |= results.iter().any(|(_, r)| matches!(r.state.as_str(), "offline" | "changed" | "pending"));
                        let (actual_term, actual_desk) = remote::actual_agy_logins();
                        failed |= store::open(&db)
                            .and_then(|mut c| {
                                store::save_agy_profiles_with_logins(
                                    &mut c,
                                    &results,
                                    actual_term.as_ref(),
                                    actual_desk.as_ref(),
                                )
                            })
                            .is_err();
                    }
                }
                let _ = app.emit("usage-changed", ());
            }
            for agent in pending {
                failed = true;
                let mut result = store::Remote::new(agent);
                result.state = "timeout".into();
                let _ = store::open(&db).and_then(|mut c| store::save_remote(&mut c, &result));
            }
            retry = failed && !retry;
            last = Instant::now();
            let _ = export.try_send(());
            busy.store(false, Ordering::Relaxed);
            let _ = app.emit("usage-changed", ());
        }
    });
}

fn audit(args: &[String]) -> store::Result<()> {
    let path = PathBuf::from(args.get(2).ok_or("missing audit database")?);
    let output = args.get(3).ok_or("missing audit output")?;
    store::initialize(&path)?;
    let mut db = store::open(&path)?;
    let errors = local::scan(&mut db)?;
    let data_dir = path.parent().map(Path::to_path_buf);
    let online = std::thread::spawn(move || remote::agy_profiles(data_dir.as_deref()));
    let codex = remote::codex();
    let agy_results = online.join().map_err(|_| "AGY sync thread failed")?;
    store::save_remote(&mut db, &codex)?;
    let (actual_term, actual_desk) = remote::actual_agy_logins();
    store::save_agy_profiles_with_logins(
        &mut db,
        &agy_results,
        actual_term.as_ref(),
        actual_desk.as_ref(),
    )?;
    let mut report = serde_json::Map::new();
    for agent in ["codex", "agy"] {
        let mut v = serde_json::to_value(store::view(&db, agent, true, None)?)?;
        if let Some(obj) = v.as_object_mut() {
            obj.remove("history");
            obj.remove("unassignedHistory");
            obj.remove("days");
            obj.remove("accounts");
            obj.remove("currentAccount");
            let count = obj
                .remove("projects")
                .and_then(|x| x.as_array().map(Vec::len))
                .unwrap_or(0);
            obj.insert("projectCount".into(), count.into());
            if let Some(id) = obj.get_mut("identity").and_then(|x| x.as_object_mut()) {
                id.remove("key");
                id.insert("label".into(), "[redacted]".into());
            }
        }
        report.insert(agent.into(), v);
    }
    report.insert("localSourceErrors".into(), errors.into());
    fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--audit") {
        if let Err(e) = audit(&args) {
            if let Some(path) = args.get(3) {
                let _ = fs::write(
                    path,
                    format!("{{\"error\":{}}}", serde_json::json!(e.to_string())),
                );
            }
            std::process::exit(1)
        }
        return;
    }
    let smoke = args
        .windows(2)
        .find(|p| p[0] == "--verify-webview")
        .map(|p| PathBuf::from(&p[1]));
    if let Some(path) = smoke.clone() {
        std::panic::set_hook(Box::new(move |e| {
            let _ = fs::write(
                &path,
                serde_json::json!({"error":e.to_string()}).to_string(),
            );
        }));
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(ball) = app.get_webview_window("ball") {
                let _ = app.emit("surface-action", "restore");
                let _ = surface::show(&ball);
                let _ = ball.set_focus();
            }
        }))
        .on_menu_event(menu_action)
        .invoke_handler(tauri::generate_handler![
            dashboard,
            preferences,
            refresh_quota,
            agy_login_profile,
            sync_settings,
            save_account_expiry,
            add_project_folder,
            quit_ball,
            surface::resize_surface,
            surface::layout,
            surface::stage,
            startup,
            web_ready
        ])
        .setup(move |app| {
            let data = app
                .path()
                .app_local_data_dir()?
                .with_file_name("Usage Ball Data");
            fs::create_dir_all(&data)?;
            remote::ensure_agy_profile_dirs(Some(&data));
            let path = data.join("usage-v1.sqlite3");
            store::initialize(&path).map_err(setup_error)?;
            let prefs = settings(&path).map_err(setup_error)?;
            let (tx, rx) = mpsc::channel();
            let busy = Arc::new(AtomicBool::new(false));
            let zone = MenuItem::with_id(app, "time-zone", zone_caption(&prefs.time_zone), true, None::<&str>)?;
            let theme = MenuItem::with_id(app, "theme", "深浅模式切换", true, None::<&str>)?;
            let sync = MenuItem::with_id(app, "sync", "立即同步", true, None::<&str>)?;
            let sync_settings =
                MenuItem::with_id(app, "sync-settings", "同步设置", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&sync, &sync_settings, &zone, &theme, &quit])?;
            app.manage(App {
                zone_item: zone,
                db: path.clone(),
                data_dir: data.clone(),
                refresh: tx,
                busy: busy.clone(),
                smoke: smoke.clone(),
                surface: Mutex::default(),
            });
            let ball = WebviewWindowBuilder::new(app, "ball", WebviewUrl::App("index.html".into()))
                .title("用量悬浮球")
                .inner_size(surface::BALL, surface::BALL)
                .min_inner_size(surface::BALL, surface::BALL)
                .initialization_script(if smoke.is_some() { "window.usageBallVerifyMotion=true" } else { "" })
                .transparent(true)
                .decorations(false)
                .resizable(false)
                .shadow(false)
                .always_on_top(prefs.pinned)
                .skip_taskbar(true)
                .visible(false)
                .focused(false)
                .build()?;
            ball.with_webview(|webview| unsafe {
                if let Ok(core) = webview.controller().CoreWebView2() {
                    if let Ok(settings) = core.Settings() {
                        let _ = settings.SetAreDefaultContextMenusEnabled(false);
                    }
                }
            })?;
            surface::start(&ball, prefs.position).map_err(setup_error)?;
            ball.on_window_event({
                let handle = app.handle().clone();
                move |event| if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = handle.emit("surface-action", "close");
                }
            });

            TrayIconBuilder::new()
                .icon(
                    app.default_window_icon()
                        .ok_or("missing application icon")?
                        .clone(),
                )
                .tooltip("用量悬浮球")
                .menu(&menu)
                .build(app)?;
            workers(app.handle().clone(), path, busy, rx);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("无法启动用量悬浮球");
}
