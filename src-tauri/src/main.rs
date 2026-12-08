#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod local;
mod remote;
mod store;

use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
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
    AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

const BALL: f64 = 66.0;
const PANEL_SCALE: f64 = std::f64::consts::FRAC_1_SQRT_2;
const PANEL_MAX_WIDTH: f64 = 1000.0;
const PANEL_MAX_HEIGHT: f64 = 750.0;
const DOCK_WIDTH: f64 = 11.0;
const DOCK_LENGTH: f64 = 44.0;

enum SyncRequest {
    Now,
    ScheduleChanged,
}

struct App {
    db: PathBuf,
    refresh: mpsc::Sender<SyncRequest>,
    busy: Arc<AtomicBool>,
    smoke: Option<PathBuf>,
    ready: Mutex<Vec<String>>,
    panel: Mutex<PanelState>,
    dock: Mutex<DockState>,
    drag: Mutex<Option<WindowDrag>>,
    menu: Menu<tauri::Wry>,
}

#[derive(Clone, Copy)]
struct WindowDrag {
    from_panel: bool,
    grab: PhysicalPosition<i32>,
    ball: PhysicalPosition<i32>,
    panel: Option<PhysicalPosition<i32>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum DragPhase {
    Start,
    Move,
    Finish,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Serialize)]
struct DockMotion {
    side: Edge,
    hidden: bool,
    generation: u32,
}

#[derive(Default)]
struct DockState {
    edge: Option<Edge>,
    generation: u32,
    settled: bool,
}

#[derive(Clone, Copy, Default, Serialize)]
struct PanelMotion {
    sequence: u32,
    open: bool,
    origin: [f64; 2],
}

#[derive(Default)]
struct PanelState {
    motion: PanelMotion,
    completed: u32,
    measurements: Vec<MotionMeasurement>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct MotionMeasurement {
    duration_ms: u32,
    elapsed_ms: f64,
    frames: Vec<[f64; 2]>,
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
struct Snapshot {
    view: View,
    settings: Settings,
    busy: bool,
    autostart: bool,
}

#[tauri::command]
async fn dashboard(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, App>,
    agent: Option<String>,
    account: Option<String>,
) -> Result<Snapshot, String> {
    let db = state.db.clone();
    let detail = window.label() == "panel";
    let busy = state.busy.load(Ordering::Relaxed);
    let autostart = autostart_value(&app).unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let db = store::open(&db)?;
        let settings: Settings = store::get(&db, "settings").unwrap_or_default();
        let selected = agent
            .as_deref()
            .filter(|s| known(s))
            .unwrap_or(&settings.agent);
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Snapshot {
            view: store::view(&db, selected, detail, account.as_deref())?,
            settings,
            busy,
            autostart,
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
) -> Result<(), String> {
    if !known(&agent) || !matches!(theme.as_str(), "dark" | "light") || group > 64 {
        return Err("无效设置".into());
    }
    if let Some(w) = app.get_webview_window("panel") {
        w.set_always_on_top(pinned).map_err(message)?;
    }
    let mut db = store::open(&state.db).map_err(message)?;
    store::update_settings(&mut db, |p| {
        p.theme = theme;
        p.agent = agent;
        p.group = group;
        p.pinned = pinned;
    })
    .map_err(message)?;
    let _ = app.emit("usage-changed", ());
    Ok(())
}

#[tauri::command]
fn refresh_quota(state: State<'_, App>) {
    let _ = state.refresh.send(SyncRequest::Now);
}

#[tauri::command]
fn sync_settings(
    app: AppHandle,
    state: State<'_, App>,
    hours: u64,
    on_start: bool,
) -> Result<(), String> {
    if !matches!(hours, 1 | 3 | 6 | 12 | 24) {
        return Err("无效同步间隔".into());
    }
    let mut db = store::open(&state.db).map_err(message)?;
    store::update_settings(&mut db, |p| {
        p.sync_hours = hours;
        p.sync_on_start = on_start;
    })
    .map_err(message)?;
    state
        .refresh
        .send(SyncRequest::ScheduleChanged)
        .map_err(message)?;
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
fn ball_menu(window: WebviewWindow, state: State<'_, App>) -> Result<(), String> {
    if window.label() == "ball" {
        window.popup_menu(&state.menu).map_err(message)?;
    }
    Ok(())
}

#[tauri::command]
fn toggle_panel(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    if window.label() == "ball"
        && app
            .state::<App>()
            .dock
            .lock()
            .map_err(message)?
            .edge
            .is_some()
    {
        return set_dock(&app, &window, None).map_err(message);
    }
    toggle(&app, window.label() == "panel").map_err(message)
}

#[tauri::command]
fn panel_motion_state(state: State<'_, App>) -> Result<PanelMotion, String> {
    Ok(state.panel.lock().map_err(message)?.motion)
}

#[tauri::command]
fn panel_motion_finished(
    window: WebviewWindow,
    app: AppHandle,
    sequence: u32,
    measurement: Option<MotionMeasurement>,
) -> Result<(), String> {
    if window.label() == "panel" {
        finish_panel_motion(&app, &window, sequence, measurement).map_err(message)?;
    }
    Ok(())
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
        "show" => {
            let _ = toggle(app, false);
        }
        "sync" => refresh_quota(app.state()),
        "sync-settings" => {
            let state = app.state::<App>();
            let open = state.panel.lock().is_ok_and(|p| p.motion.open);
            if !open {
                let _ = toggle(app, false);
            }
            let _ = app.emit_to("panel", "open-sync-settings", ());
        }
        "quit" => app.exit(0),
        _ => {}
    }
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

fn wait_for_panel(
    app: &AppHandle,
    panel: &WebviewWindow,
    visible: bool,
    step: usize,
) -> store::Result<()> {
    let state = app.state::<App>();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if state.panel.lock().map_err(message)?.measurements.len() >= step
            && panel.is_visible()? == visible
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(
                format!("panel motion {step} was not recorded at the expected visibility").into(),
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn webview_zoom(window: &WebviewWindow) -> store::Result<f64> {
    let (tx, rx) = mpsc::channel();
    window.with_webview(move |webview| {
        let mut zoom = 1.0;
        let result = unsafe { webview.controller().ZoomFactor(&mut zoom) };
        let _ = tx.send(result.map(|()| zoom));
    })?;
    Ok(rx.recv_timeout(Duration::from_secs(5))??)
}

fn verify_membership(panel: &WebviewWindow) -> store::Result<serde_json::Value> {
    panel.eval(include_str!("../../scripts/verify-membership.js"))?;
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        let (tx, rx) = mpsc::channel();
        panel.eval_with_callback("window.usageBallMembershipCheck ?? null", move |json| {
            let _ = tx.send(json);
        })?;
        let report: serde_json::Value =
            serde_json::from_str(&rx.recv_timeout(Duration::from_secs(5))?)?;
        if !report.is_null() {
            if let Some(error) = report["error"].as_str() {
                return Err(error.to_owned().into());
            }
            return Ok(report);
        }
        if Instant::now() >= deadline {
            return Err("membership check timed out".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn wait_until(mut check: impl FnMut() -> store::Result<bool>) -> store::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !check()? {
        if Instant::now() >= deadline {
            return Err("batch2 verification timed out".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}

fn verify_batch2(
    app: &AppHandle,
    ball: &WebviewWindow,
    panel: &WebviewWindow,
) -> store::Result<serde_json::Value> {
    let state = app.state::<App>();
    let original = settings(&state.db)?;
    panel.eval("document.querySelector('[data-action=pin]').click()")?;
    wait_until(|| {
        Ok(panel.is_always_on_top()? != original.pinned
            && settings(&state.db)?.pinned != original.pinned)
    })?;
    panel.eval("document.querySelector('[data-action=pin]').click()")?;
    wait_until(|| {
        Ok(panel.is_always_on_top()? == original.pinned
            && settings(&state.db)?.pinned == original.pinned)
    })?;

    let position = ball.outer_position()?;
    let full = visible_ball_size(ball)?;
    let bounds = work_area(ball)?;
    ball.set_position(PhysicalPosition::new(
        bounds[0],
        (bounds[1] + bounds[3]) / 2,
    ))?;
    wait_until(|| Ok(ball.outer_position()?.x == bounds[0]))?;
    // Window operations that alter the WebView region run on the UI thread.
    let (tx, rx) = mpsc::channel();
    let app_for_dock = app.clone();
    let ball_for_dock = ball.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(settle_ball(&app_for_dock, &ball_for_dock, false));
    })?;
    rx.recv_timeout(Duration::from_secs(5))??;
    wait_until(|| Ok(visible_ball_size(ball)?.width < full.width / 3))?;
    let strip = visible_ball_size(ball)?;
    ball.eval("document.querySelector('.orb').click()")?;
    wait_until(|| {
        Ok(state.dock.lock().map_err(message)?.settled && visible_ball_size(ball)? == full)
    })?;
    let strip_click_kept_panel_closed = !panel.is_visible()?;
    ball.set_position(position)?;

    let startup_before = autostart_value(app)?;
    app.emit_to("panel", "open-sync-settings", ())?;
    let startup_check = (|| -> store::Result<()> {
        let click_startup = "{ const clickWhenReady = () => { const input = document.querySelector('#startup'); if (input && !input.disabled) input.click(); else setTimeout(clickWhenReady, 40); }; clickWhenReady(); }";
        panel.eval(click_startup)?;
        wait_until(|| Ok(autostart_value(app)? != startup_before))?;
        panel.eval(click_startup)?;
        wait_until(|| Ok(autostart_value(app)? == startup_before))?;
        Ok(())
    })();
    if startup_check.is_err() && autostart_value(app)? != startup_before {
        startup(app.clone(), startup_before)?;
    }
    startup_check?;

    let (tx, rx) = mpsc::channel();
    ball.with_webview(move |webview| unsafe {
        let mut enabled = true.into();
        let result = webview
            .controller()
            .CoreWebView2()
            .and_then(|core| core.Settings())
            .and_then(|settings| settings.AreDefaultContextMenusEnabled(&mut enabled));
        let _ = tx.send(result.map(|()| !enabled.as_bool()));
    })?;
    let webview_menu_disabled = rx.recv_timeout(Duration::from_secs(5))??;
    let menu: Vec<String> = state
        .menu
        .items()?
        .iter()
        .map(|item| item.id().as_ref().to_owned())
        .collect();
    Ok(serde_json::json!({
        "pinToggledAndRestored": true,
        "orbStrip": strip,
        "stripClickKeptPanelClosed": strip_click_kept_panel_closed,
        "startupToggledAndRestored": true,
        "startupBefore": startup_before,
        "webviewMenuDisabled": webview_menu_disabled,
        "menuItems": menu,
    }))
}

fn verify_webview(app: &AppHandle) -> store::Result<serde_json::Value> {
    let ball = app.get_webview_window("ball").ok_or("missing ball")?;
    let panel = app.get_webview_window("panel").ok_or("missing panel")?;
    let initially_visible = ball.is_visible()? && !panel.is_visible()?;
    let before = visible_ball_size(&ball)?;
    ball.eval("document.querySelector('button.orb').click()")?;
    wait_for_panel(app, &panel, true, 1)?;
    let expanded = visible_ball_size(&ball)?;
    let panel_size = panel.outer_size()?;
    let panel_zoom = webview_zoom(&panel)?;
    let membership = verify_membership(&panel)?;
    panel.eval("document.querySelector('.control[data-action=toggle]').click()")?;
    wait_for_panel(app, &panel, false, 2)?;
    let after_panel_button = visible_ball_size(&ball)?;
    ball.eval("document.querySelector('button.orb').click()")?;
    wait_for_panel(app, &panel, true, 3)?;
    ball.eval("document.querySelector('button.orb').click()")?;
    wait_for_panel(app, &panel, false, 4)?;
    let after_ball_button = visible_ball_size(&ball)?;
    let batch2 = verify_batch2(app, &ball, &panel)?;
    let state = app.state::<App>();
    let measurements = {
        let mut panel_state = state.panel.lock().map_err(message)?;
        std::mem::take(&mut panel_state.measurements)
    };
    Ok(serde_json::json!({
        "expandCollapse": initially_visible && ball.is_visible()?,
        "panelMotion": measurements,
        "ballPhysicalSizes": [before, expanded, after_panel_button, after_ball_button],
        "ballScaleFactor": ball.scale_factor()?,
        "ballZoom": webview_zoom(&ball)?,
        "panelPhysicalSize": panel_size,
        "panelScaleFactor": panel.scale_factor()?,
        "panelZoom": panel_zoom,
        "workArea": work_area(&ball)?,
        "membership": membership,
        "batch2": batch2,
    }))
}

#[tauri::command]
fn web_ready(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, App>,
    dom_ready: bool,
) -> Result<(), String> {
    let Some(path) = &state.smoke else {
        return Ok(());
    };
    if !dom_ready {
        return Err("WebView DOM did not mount".into());
    }
    let mut ready = state.ready.lock().map_err(message)?;
    let label = window.label().to_owned();
    if !ready.contains(&label) {
        ready.push(label);
        if ready.len() == 2 {
            let labels = ready.clone();
            let path = path.clone();
            std::thread::spawn(move || {
                let mut data = match verify_webview(&app) {
                    Ok(data) => data,
                    Err(error) => serde_json::json!({"error": error.to_string()}),
                };
                data["webviewReady"] = serde_json::json!(labels);
                data["appVersion"] = serde_json::json!(env!("CARGO_PKG_VERSION"));
                if let Ok(bytes) = serde_json::to_vec_pretty(&data) {
                    let _ = fs::write(path, bytes);
                }
            });
        }
    }
    Ok(())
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

fn mask(window: &WebviewWindow, radius: f64) -> store::Result<()> {
    use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
    let hwnd = window.hwnd()?.0;
    let size = window.outer_size()?;
    let diameter = (radius * 2.0 * window.scale_factor()?).round() as i32;
    unsafe {
        let region = CreateRoundRectRgn(
            0,
            0,
            size.width as i32 + 1,
            size.height as i32 + 1,
            diameter,
            diameter,
        );
        if !region.is_null() && SetWindowRgn(hwnd, region, 1) == 0 {
            DeleteObject(region);
        }
    }
    Ok(())
}

fn mask_ball(ball: &WebviewWindow, scale: f64) -> store::Result<tauri::PhysicalSize<u32>> {
    let app = ball.app_handle();
    let state = app.state::<App>();
    let dock = state.dock.lock().map_err(message)?;
    apply_ball_mask(ball, scale, dock.edge, dock.settled)
}

fn apply_ball_mask(
    ball: &WebviewWindow,
    scale: f64,
    edge: Option<Edge>,
    settled: bool,
) -> store::Result<tauri::PhysicalSize<u32>> {
    use windows_sys::Win32::Graphics::Gdi::{
        CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn,
    };
    let size = tauri::LogicalSize::new(BALL, BALL).to_physical::<u32>(scale);
    let hwnd = ball.hwnd()?.0;
    let width = size.width as i32;
    let height = size.height as i32;
    unsafe {
        let strip = (DOCK_WIDTH * scale).ceil() as i32;
        let inset = ((BALL - DOCK_LENGTH) * scale / 2.0).floor() as i32;
        let diameter = (54.0 * scale).round() as i32;
        // Keep the native hit region outside the SVG's antialiased contour.
        let region = match (settled, edge) {
            (false, _) => CreateRectRgn(0, 0, width, height),
            (true, None) => CreateRoundRectRgn(0, 0, width, height, diameter, diameter),
            (true, Some(Edge::Left)) => CreateRectRgn(0, inset, strip, height - inset),
            (true, Some(Edge::Right)) => CreateRectRgn(width - strip, inset, width, height - inset),
            (true, Some(Edge::Top)) => CreateRectRgn(inset, 0, width - inset, strip),
            (true, Some(Edge::Bottom)) => {
                CreateRectRgn(inset, height - strip, width - inset, height)
            }
        };
        if region.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        if SetWindowRgn(hwnd, region, 1) == 0 {
            let error = std::io::Error::last_os_error();
            DeleteObject(region);
            return Err(error.into());
        }
    }
    Ok(size)
}

fn set_dock(app: &AppHandle, ball: &WebviewWindow, edge: Option<Edge>) -> store::Result<()> {
    let state = app.state::<App>();
    let mut dock = state.dock.lock().map_err(message)?;
    let previous = dock.edge;
    if previous == edge {
        return Ok(());
    }
    let Some(side) = edge.or(previous) else {
        return Ok(());
    };
    apply_ball_mask(ball, ball.scale_factor()?, edge, false)?;
    dock.edge = edge;
    dock.settled = false;
    dock.generation = dock.generation.wrapping_add(1);
    let motion = DockMotion {
        side,
        hidden: edge.is_some(),
        generation: dock.generation,
    };
    drop(dock);
    app.emit_to("ball", "ball-dock", motion)?;
    Ok(())
}

#[tauri::command]
fn ball_dock_finished(
    window: WebviewWindow,
    state: State<'_, App>,
    generation: u32,
) -> Result<(), String> {
    if window.label() == "ball" {
        let mut dock = state.dock.lock().map_err(message)?;
        if dock.generation == generation && !dock.settled {
            apply_ball_mask(
                &window,
                window.scale_factor().map_err(message)?,
                dock.edge,
                true,
            )
            .map_err(message)?;
            dock.settled = true;
        }
    }
    Ok(())
}

fn visible_ball_size(ball: &WebviewWindow) -> store::Result<tauri::PhysicalSize<u32>> {
    use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::GetWindowRgnBox};
    let mut bounds = RECT::default();
    if unsafe { GetWindowRgnBox(ball.hwnd()?.0, &mut bounds) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(tauri::PhysicalSize::new(
        (bounds.right - bounds.left) as u32,
        (bounds.bottom - bounds.top) as u32,
    ))
}

fn place(
    window: &WebviewWindow,
    x: i32,
    y: i32,
    bounds: [i32; 4],
    size: tauri::PhysicalSize<u32>,
) -> store::Result<()> {
    let right = (bounds[2] - size.width as i32).max(bounds[0]);
    let bottom = (bounds[3] - size.height as i32).max(bounds[1]);
    window.set_position(PhysicalPosition::new(
        x.clamp(bounds[0], right),
        y.clamp(bounds[1], bottom),
    ))?;
    Ok(())
}

fn anchor_panel(
    panel: &WebviewWindow,
    anchor: PhysicalPosition<i32>,
    ball_size: tauri::PhysicalSize<u32>,
    bounds: [i32; 4],
    scale: f64,
) -> store::Result<()> {
    let size = panel.outer_size()?;
    let gap = (12.0 * scale) as i32;
    let left = anchor.x - size.width as i32 - gap;
    let right = anchor.x + ball_size.width as i32 + gap;
    let x = if left >= bounds[0] {
        left
    } else if right + size.width as i32 <= bounds[2] {
        right
    } else {
        (bounds[0] + bounds[2] - size.width as i32) / 2
    };
    let y = anchor.y + ball_size.height as i32 - size.height as i32;
    place(panel, x, y, bounds, size)
}

fn toggle(app: &AppHandle, close_only: bool) -> store::Result<()> {
    let Some(ball) = app.get_webview_window("ball") else {
        return Ok(());
    };
    let Some(panel) = app.get_webview_window("panel") else {
        return Ok(());
    };
    let state = app.state::<App>();
    let mut panel_state = state.panel.lock().map_err(message)?;
    let open = !panel_state.motion.open;
    if open && close_only {
        return Ok(());
    }
    set_dock(app, &ball, None)?;
    let bounds = work_area(&ball)?;
    let position = ball.outer_position()?;
    let ball_size = tauri::LogicalSize::new(BALL, BALL).to_physical::<u32>(ball.scale_factor()?);
    place(&ball, position.x, position.y, bounds, ball_size)?;
    ball.show()?;
    let anchor = ball.outer_position()?;
    if open && !panel.is_visible()? {
        let scale = ball.scale_factor()?;
        let width = (((bounds[2] - bounds[0]) as f64 / scale) - 26.0).clamp(430.0, PANEL_MAX_WIDTH);
        let height =
            (((bounds[3] - bounds[1]) as f64 / scale) - 30.0).clamp(320.0, PANEL_MAX_HEIGHT);
        panel.set_size(tauri::LogicalSize::new(
            width * PANEL_SCALE,
            height * PANEL_SCALE,
        ))?;
        anchor_panel(&panel, anchor, ball_size, bounds, scale)?;
        mask(&panel, 28.0 * PANEL_SCALE)?;
        panel.show()?;
    }
    let mut origin = panel_state.motion.origin;
    if panel_state.completed == panel_state.motion.sequence {
        let position = panel.outer_position()?;
        let size = panel.outer_size()?;
        origin = [
            ((f64::from(anchor.x - position.x) + f64::from(ball_size.width) / 2.0)
                / f64::from(size.width))
            .clamp(0.0, 1.0),
            ((f64::from(anchor.y - position.y) + f64::from(ball_size.height) / 2.0)
                / f64::from(size.height))
            .clamp(0.0, 1.0),
        ];
    }
    let motion = PanelMotion {
        sequence: panel_state.motion.sequence + 1,
        open,
        origin,
    };
    panel_state.motion = motion;
    drop(panel_state);

    let delivery = app.emit_to("panel", "panel-motion", motion);
    if open {
        let _ = panel.set_focus();
    } else {
        // Keep collapse usable if the panel WebView stalls or misses the event.
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let app = handle.clone();
            let _ = handle.run_on_main_thread(move || {
                let _ = finish_panel_motion(&app, &panel, motion.sequence, None);
            });
        });
    }
    let _ = app.emit("usage-changed", ());
    delivery?;
    Ok(())
}

fn finish_panel_motion(
    app: &AppHandle,
    panel: &WebviewWindow,
    sequence: u32,
    measurement: Option<MotionMeasurement>,
) -> store::Result<()> {
    let state = app.state::<App>();
    let mut panel_state = state.panel.lock().map_err(message)?;
    if panel_state.motion.sequence != sequence || panel_state.completed == sequence {
        return Ok(());
    }
    if !panel_state.motion.open {
        let restore_focus = panel.is_focused()?;
        panel.hide()?;
        if restore_focus {
            if let Some(ball) = app.get_webview_window("ball") {
                let _ = ball.set_focus();
            }
        }
    }
    panel_state.completed = sequence;
    if let Some(measurement) = measurement.filter(|_| state.smoke.is_some()) {
        panel_state.measurements.push(measurement);
    }
    Ok(())
}

fn dock_edge(
    position: PhysicalPosition<i32>,
    bounds: [i32; 4],
    size: tauri::PhysicalSize<u32>,
    limit: i32,
) -> Option<Edge> {
    [
        (position.x - bounds[0], Edge::Left),
        (bounds[2] - position.x - size.width as i32, Edge::Right),
        (position.y - bounds[1], Edge::Top),
        (bounds[3] - position.y - size.height as i32, Edge::Bottom),
    ]
    .into_iter()
    .min_by_key(|(gap, _)| *gap)
    .filter(|(gap, _)| *gap <= limit)
    .map(|(_, edge)| edge)
}

fn settle_ball(app: &AppHandle, window: &WebviewWindow, persist: bool) -> store::Result<()> {
    let p = window.outer_position()?;
    let bounds = work_area(window)?;
    let scale = window.scale_factor()?;
    let size = tauri::LogicalSize::new(BALL, BALL).to_physical::<u32>(scale);
    let edge = dock_edge(p, bounds, size, (9.0 * scale).round() as i32);
    if edge.is_some() {
        toggle(app, true)?;
    }
    let (x, y) = match edge {
        Some(Edge::Left) => (bounds[0], p.y),
        Some(Edge::Right) => (bounds[2] - size.width as i32, p.y),
        Some(Edge::Top) => (p.x, bounds[1]),
        Some(Edge::Bottom) => (p.x, bounds[3] - size.height as i32),
        None => (p.x, p.y),
    };
    place(window, x, y, bounds, size)?;
    set_dock(app, window, edge)?;
    let p = window.outer_position()?;
    if edge.is_none() && app.state::<App>().panel.lock().map_err(message)?.motion.open {
        if let Some(panel) = app.get_webview_window("panel") {
            let position = panel.outer_position()?;
            let panel_size = panel.outer_size()?;
            if position.x < bounds[0]
                || position.y < bounds[1]
                || position.x + panel_size.width as i32 > bounds[2]
                || position.y + panel_size.height as i32 > bounds[3]
            {
                anchor_panel(&panel, p, size, bounds, scale)?;
            }
        }
    }
    if persist {
        let mut db = store::open(&app.state::<App>().db)?;
        store::update_settings(&mut db, |prefs| prefs.position = Some([p.x, p.y]))?;
    }
    Ok(())
}

impl WindowDrag {
    fn move_to_cursor(self, ball: &WebviewWindow, panel: &WebviewWindow) -> store::Result<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, SWP_NOACTIVATE, SWP_NOSIZE,
            SWP_NOZORDER,
        };
        let cursor = ball.cursor_position()?;
        let dx = cursor.x as i32 - self.grab.x;
        let dy = cursor.y as i32 - self.grab.y;
        let mut batch = unsafe { BeginDeferWindowPos(if self.panel.is_some() { 2 } else { 1 }) };
        if batch.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        // Batch both positions so the panel and orb receive the same delta.
        for (window, position) in [(ball, Some(self.ball)), (panel, self.panel)] {
            if let Some(p) = position {
                batch = unsafe {
                    DeferWindowPos(
                        batch,
                        window.hwnd()?.0,
                        std::ptr::null_mut(),
                        p.x + dx,
                        p.y + dy,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    )
                };
                if batch.is_null() {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
        }
        if unsafe { EndDeferWindowPos(batch) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[tauri::command]
fn drag_windows(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, App>,
    phase: DragPhase,
    grab: Option<[i32; 2]>,
) -> Result<(), String> {
    let ball = app.get_webview_window("ball").ok_or("missing ball")?;
    let panel = app.get_webview_window("panel").ok_or("missing panel")?;
    let from_panel = window.label() == "panel";
    let finished = matches!(phase, DragPhase::Finish | DragPhase::Cancel);
    let drag = if matches!(phase, DragPhase::Start) {
        let open = state.panel.lock().map_err(message)?.motion.open;
        if (from_panel && !open) || state.dock.lock().map_err(message)?.edge.is_some() {
            return Ok(());
        }
        let [x, y] = grab.ok_or("missing drag origin")?;
        let client = window.inner_position().map_err(message)?;
        let drag = WindowDrag {
            from_panel,
            grab: PhysicalPosition::new(client.x + x, client.y + y),
            ball: ball.outer_position().map_err(message)?,
            panel: open.then(|| panel.outer_position()).transpose().map_err(message)?,
        };
        *state.drag.lock().map_err(message)? = Some(drag);
        drag
    } else {
        let mut active = state.drag.lock().map_err(message)?;
        let Some(drag) = active.filter(|drag| drag.from_panel == from_panel) else {
            return Ok(());
        };
        if finished {
            *active = None;
        }
        drag
    };
    let movement = if matches!(phase, DragPhase::Cancel) {
        Ok(())
    } else {
        drag.move_to_cursor(&ball, &panel)
    };
    if finished {
        settle_ball(&app, &ball, true).map_err(message)?;
    }
    movement.map_err(message)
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
            if event
                .as_ref()
                .is_ok_and(|e| e.kind.is_create() || e.kind.is_modify() || e.kind.is_remove())
            {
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
            if let Ok(mut conn) = store::open(&db_local) {
                let _ = local::scan(&mut conn);
                let _ = local_app.emit("usage-changed", ());
            }
            if let Some(s) = first.take() {
                let _ = s.try_send(());
            }
            let _ = local_changes.recv_timeout(Duration::from_secs(25));
            std::thread::sleep(Duration::from_millis(1400));
            while local_changes.try_recv().is_ok() {}
        }
    });
    std::thread::spawn(move || {
        // Import existing local usage before taking the first reconciliation baseline.
        let _ = imported.recv_timeout(Duration::from_secs(120));
        let mut last = Instant::now();
        let mut start_now = settings(&db).unwrap_or_default().sync_on_start;
        loop {
            let hours = settings(&db).unwrap_or_default().sync_hours.clamp(1, 24);
            let wait = Duration::from_secs(hours * 3600).saturating_sub(last.elapsed());
            if !start_now {
                match requests.recv_timeout(wait) {
                    Ok(SyncRequest::ScheduleChanged) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Ok(SyncRequest::Now) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
            start_now = false;
            while requests.try_recv().is_ok() {}
            last = Instant::now();
            busy.store(true, Ordering::Relaxed);
            let _ = scan_local.try_send(());
            let _ = app.emit("usage-changed", ());
            std::thread::scope(|scope| {
                for read in [remote::codex, remote::agy] {
                    let app = &app;
                    let db = &db;
                    scope.spawn(move || {
                        let r = read();
                        if let Ok(mut c) = store::open(db) {
                            let _ = store::save_remote(&mut c, &r);
                        }
                        let _ = app.emit("usage-changed", ());
                    });
                }
            });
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
    let online = std::thread::spawn(remote::agy);
    let codex = remote::codex();
    let agy = online.join().map_err(|_| "AGY sync thread failed")?;
    let mut report = serde_json::Map::new();
    for r in [codex, agy] {
        store::save_remote(&mut db, &r)?;
        let mut v = serde_json::to_value(store::view(&db, &r.agent, true, None)?)?;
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
        report.insert(r.agent, v);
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
                let _ = set_dock(app, &ball, None);
                let _ = ball.show();
                let _ = ball.set_focus();
            }
        }))
        .on_menu_event(menu_action)
        .invoke_handler(tauri::generate_handler![
            dashboard,
            preferences,
            refresh_quota,
            sync_settings,
            add_project_folder,
            ball_menu,
            ball_dock_finished,
            toggle_panel,
            panel_motion_state,
            panel_motion_finished,
            startup,
            drag_windows,
            web_ready
        ])
        .setup(move |app| {
            let data = app
                .path()
                .app_local_data_dir()?
                .with_file_name("Usage Ball Data");
            fs::create_dir_all(&data)?;
            let path = data.join("usage-v1.sqlite3");
            store::initialize(&path).map_err(setup_error)?;
            let prefs = settings(&path).map_err(setup_error)?;
            let (tx, rx) = mpsc::channel();
            let busy = Arc::new(AtomicBool::new(false));
            let show = MenuItem::with_id(app, "show", "展开 / 收起面板", true, None::<&str>)?;
            let sync = MenuItem::with_id(app, "sync", "立即同步", true, None::<&str>)?;
            let sync_settings =
                MenuItem::with_id(app, "sync-settings", "同步设置", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &sync, &sync_settings, &quit])?;
            app.manage(App {
                db: path.clone(),
                refresh: tx,
                busy: busy.clone(),
                smoke: smoke.clone(),
                ready: Mutex::new(vec![]),
                panel: Mutex::new(PanelState::default()),
                dock: Mutex::new(DockState {
                    settled: true,
                    ..Default::default()
                }),
                drag: Mutex::new(None),
                menu: menu.clone(),
            });
            let ball = WebviewWindowBuilder::new(app, "ball", WebviewUrl::App("index.html".into()))
                .title("用量悬浮球")
                .inner_size(BALL, BALL)
                .transparent(true)
                .decorations(false)
                .resizable(false)
                .shadow(false)
                .always_on_top(true)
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
            ball.on_window_event({
                let handle = app.handle().clone();
                move |event| {
                    if let tauri::WindowEvent::ScaleFactorChanged { scale_factor, .. } = event {
                        if let Some(ball) = handle.get_webview_window("ball") {
                            let _ = mask_ball(&ball, *scale_factor);
                        }
                    }
                }
            });
            let panel_init = if smoke.is_some() {
                "window.usageBallView = 'panel'; window.usageBallVerifyMotion = true;"
            } else {
                "window.usageBallView = 'panel';"
            };
            let panel =
                WebviewWindowBuilder::new(app, "panel", WebviewUrl::App("index.html".into()))
                    .initialization_script(panel_init)
                    .title("用量面板")
                    .inner_size(
                        PANEL_MAX_WIDTH * PANEL_SCALE,
                        PANEL_MAX_HEIGHT * PANEL_SCALE,
                    )
                    .transparent(true)
                    .decorations(false)
                    .resizable(false)
                    .shadow(false)
                    .always_on_top(prefs.pinned)
                    .skip_taskbar(true)
                    .visible(false)
                    .build()?;
            panel.set_zoom(PANEL_SCALE)?;
            panel.on_window_event({
                let handle = app.handle().clone();
                move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = toggle(&handle, true);
                    }
                }
            });
            let bounds = work_area(&ball).map_err(setup_error)?;
            // Keep the hit area at the orb's dimensions if Windows widens its host window.
            let size = mask_ball(&ball, ball.scale_factor()?).map_err(setup_error)?;
            let [x, y] = prefs.position.unwrap_or([
                bounds[2] - size.width as i32 - 26,
                bounds[3] - size.height as i32 - 25,
            ]);
            place(&ball, x, y, bounds, size).map_err(setup_error)?;
            ball.show()?;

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
