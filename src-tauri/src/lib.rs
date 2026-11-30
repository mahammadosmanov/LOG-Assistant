mod config;
mod excel_probe;
mod sync_engine;
mod tray_icons;

use crate::config::AppConfig;
use crate::excel_probe::probe_excel;
use crate::sync_engine::{DashboardSnapshot, SignalKind, SyncEngine, TrayStatus};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;

/// Interval between background update checks.
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
}

/// Asks the configured endpoint for a newer, signed release. The updater plugin
/// rejects any package whose signature does not match the embedded public key.
async fn fetch_update(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    let updater = app
        .updater()
        .map_err(|e| format!("Güncelleyici hazır değil: {e}"))?;
    let found = updater
        .check()
        .await
        .map_err(|e| format!("Güncelleme denetlenemedi: {e}"))?;
    Ok(found.map(|u| UpdateInfo {
        version: u.version.clone(),
        current_version: u.current_version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
    }))
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    fetch_update(&app).await
}

#[tauri::command]
fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Downloads, verifies and installs the update. Only runs when the user clicks
/// the button, and never while they are inside LOG.
#[tauri::command]
async fn install_update(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let in_log = { state.engine.lock().unwrap().is_in_log() };
    if in_log {
        return Err("Güncellemeden önce LOG'dan çıkın.".to_string());
    }
    let updater = app
        .updater()
        .map_err(|e| format!("Güncelleyici hazır değil: {e}"))?;
    let update = updater
        .check()
        .await
        .map_err(|e| format!("Güncelleme denetlenemedi: {e}"))?
        .ok_or_else(|| "Yeni sürüm yok.".to_string())?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("Güncelleme kurulamadı: {e}"))?;
    app.restart();
}

/// Checks shortly after start and then every UPDATE_CHECK_INTERVAL. Found updates are
/// announced to the UI; nothing is installed without the user's click.
fn start_update_checks(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        loop {
            if let Ok(Some(info)) = tauri::async_runtime::block_on(fetch_update(&app)) {
                let _ = app.emit("update:available", info);
            }
            std::thread::sleep(UPDATE_CHECK_INTERVAL);
        }
    });
}

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub config_path: PathBuf,
    pub engine: Mutex<SyncEngine>,
    pub dialog_open: AtomicBool,
    pub last_blur_hide_ms: AtomicI64,
    pub notify_tx: mpsc::Sender<()>,
    pub last_notified_incoming_id: Mutex<Option<String>>,
    pub last_notified_reply_key: Mutex<Option<String>>,
    pub last_notified_handoff_expires: Mutex<Option<i64>>,
    pub last_tray_status: Mutex<Option<TrayStatus>>,
    pub last_tray_tooltip: Mutex<Option<String>>,
    pub last_toast: Mutex<Option<ToastPayload>>,
    pub tray: Mutex<Option<TrayIcon>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToastPayload {
    pub kind: String,
    pub title: String,
    pub body: String,
    pub note: Option<String>,
    pub signal_id: Option<String>,
    pub sender_name: Option<String>,
    pub play_sound: bool,
    pub expires_ms: Option<i64>,
    pub theme: String,
}

#[tauri::command]
async fn get_config(state: tauri::State<'_, AppState>) -> Result<AppConfig, String> {
    Ok(state.config.lock().unwrap().clone())
}

#[tauri::command]
async fn save_config(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    new_config: AppConfig,
) -> Result<DashboardSnapshot, String> {
    let theme_val;
    {
        let mut cfg = state.config.lock().unwrap();
        let mut updated = new_config;
        if updated.user_id.trim().is_empty() {
            updated.user_id = cfg.user_id.clone();
        }
        updated.save_to(&state.config_path)?;
        theme_val = updated.theme.clone();
        *cfg = updated;
    }
    let _ = app.emit_to("toast", "theme:changed", theme_val);
    let _ = state.notify_tx.send(());
    Ok(refresh_and_emit(&app, &state))
}

#[tauri::command]
async fn get_snapshot(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<DashboardSnapshot, String> {
    Ok(refresh_and_emit(&app, &state))
}

#[tauri::command]
fn set_dialog_guard(state: tauri::State<'_, AppState>, open: bool) {
    state.dialog_open.store(open, Ordering::SeqCst);
}

#[tauri::command]
async fn enter_log(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    open_excel: bool,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.enter_log(&cfg)?
    };
    if open_excel && !cfg.excel_path.trim().is_empty() {
        let _ = app.opener().open_path(cfg.excel_path.trim(), None::<&str>);
    }
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn open_excel_only(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    if cfg.excel_path.trim().is_empty() {
        return Err("Excel dosya yolu ayarlanmadı.".to_string());
    }
    app.opener()
        .open_path(cfg.excel_path.trim(), None::<&str>)
        .map_err(|e| format!("Excel açılamadı: {e}"))
}

#[tauri::command]
async fn leave_log(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.leave_log(&cfg)?
    };
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn force_release_stale_lock(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.force_release_stale_lock(&cfg)?
    };
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn send_entry_request(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    note: Option<String>,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.send_entry_request(&cfg, note)?
    };
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn cancel_entry_request(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.cancel_entry_request(&cfg)?
    };
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn respond_eta(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    minutes: u32,
    signal_id: Option<String>,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.respond_eta(&cfg, minutes, signal_id)?
    };
    hide_toast_window(&app);
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn mark_leaving_now(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    signal_id: Option<String>,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.mark_leaving_now(&cfg, signal_id)?
    };
    hide_toast_window(&app);
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn sim_toggle(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    enable: bool,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.sim_toggle(&cfg, enable)?
    };
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn sim_action(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    action: String,
) -> Result<DashboardSnapshot, String> {
    let cfg = state.config.lock().unwrap().clone();
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.sim_action(&cfg, &action)?
    };
    sync_ui_effects(&app, &state, &snap, &cfg);
    Ok(snap)
}

#[tauri::command]
async fn show_test_toast(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    let payload = ToastPayload {
        kind: "incoming_request".to_string(),
        title: "LOG'a giriş isteği".to_string(),
        body: "İş arkadaşınız LOG'a girmek istiyor.".to_string(),
        note: Some("Önizleme bildirimi — tek tıkla yanıt verebilirsiniz".to_string()),
        signal_id: Some("test-signal".to_string()),
        sender_name: Some("İş arkadaşınız".to_string()),
        play_sound: cfg.sound_enabled,
        expires_ms: None,
        theme: cfg.theme,
    };
    show_toast_window(&app, payload);
    Ok(())
}

#[tauri::command]
async fn get_latest_toast(state: tauri::State<'_, AppState>) -> Result<Option<ToastPayload>, String> {
    Ok(state.last_toast.lock().unwrap().clone())
}

#[tauri::command]
fn dismiss_toast(app: AppHandle) {
    hide_toast_window(&app);
}

#[tauri::command]
async fn toast_action(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    action: String,
    signal_id: Option<String>,
) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    match action.as_str() {
        "leaving_now" => {
            if signal_id.as_deref() == Some("test-signal") {
                hide_toast_window(&app);
                return Ok(());
            }
            let snap = {
                let mut eng = state.engine.lock().unwrap();
                eng.mark_leaving_now(&cfg, signal_id)?
            };
            hide_toast_window(&app);
            sync_ui_effects(&app, &state, &snap, &cfg);
        }
        "wait_5" => {
            if signal_id.as_deref() == Some("test-signal") {
                hide_toast_window(&app);
                return Ok(());
            }
            let snap = {
                let mut eng = state.engine.lock().unwrap();
                eng.respond_eta(&cfg, 5, signal_id)?
            };
            hide_toast_window(&app);
            sync_ui_effects(&app, &state, &snap, &cfg);
        }
        "enter_now" => {
            let snap = {
                let mut eng = state.engine.lock().unwrap();
                eng.enter_log(&cfg)?
            };
            if cfg.auto_open_excel && !cfg.excel_path.trim().is_empty() {
                let _ = app.opener().open_path(cfg.excel_path.trim(), None::<&str>);
            }
            hide_toast_window(&app);
            sync_ui_effects(&app, &state, &snap, &cfg);
        }
        "dismiss" => hide_toast_window(&app),
        _ => hide_toast_window(&app),
    }
    Ok(())
}

#[tauri::command]
fn report_ui_status(msg: String) {
    eprintln!("[UI] {msg}");
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

#[tauri::command]
async fn get_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        };
        let subkey = to_wide_null(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = to_wide_null("LOGAssistant");
        let mut hkey: HKEY = std::ptr::null_mut();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return false;
            }
            let status = RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            RegCloseKey(hkey);
            return status == 0;
        }
    }
    #[cfg(not(windows))]
    false
}

#[tauri::command]
async fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
            KEY_SET_VALUE, REG_SZ,
        };
        let subkey = to_wide_null(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = to_wide_null("LOGAssistant");
        let mut hkey: HKEY = std::ptr::null_mut();
        unsafe {
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            ) != 0
            {
                return Err("Windows başlangıç kayıt defteri anahtarı açılamadı.".to_string());
            }
            if enabled {
                let exe = std::env::current_exe()
                    .map_err(|e| {
                        RegCloseKey(hkey);
                        format!("Uygulama yolu alınamadı: {e}")
                    })?;
                let exe_wide = to_wide_null(&format!("\"{}\"", exe.display()));
                let byte_len = (exe_wide.len() * 2) as u32;
                let res = RegSetValueExW(
                    hkey,
                    val_name.as_ptr(),
                    0,
                    REG_SZ,
                    exe_wide.as_ptr() as *const u8,
                    byte_len,
                );
                RegCloseKey(hkey);
                if res != 0 {
                    return Err("Windows başlangıç kaydı güncellenemedi.".to_string());
                }
            } else {
                let _ = RegDeleteValueW(hkey, val_name.as_ptr());
                RegCloseKey(hkey);
            }
        }
        return Ok(enabled);
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Otomatik başlatma ayarı Windows üzerinde geçerlidir.".to_string())
    }
}

#[tauri::command]
fn hide_main_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

fn refresh_and_emit(app: &AppHandle, state: &AppState) -> DashboardSnapshot {
    let cfg = state.config.lock().unwrap().clone();
    // Probe the file system before taking the engine lock so slow shares do not freeze commands.
    let probe = probe_excel(Path::new(cfg.excel_path.trim()));
    let snap = {
        let mut eng = state.engine.lock().unwrap();
        eng.tick_with_probe(&cfg, SyncEngine::now_ms(), probe)
    };
    sync_ui_effects(app, state, &snap, &cfg);
    snap
}

fn sync_ui_effects(app: &AppHandle, state: &AppState, snap: &DashboardSnapshot, cfg: &AppConfig) {
    let _ = app.emit("snapshot:update", snap);
    update_tray_visuals(state, snap);
    check_and_trigger_notifications(app, state, snap, cfg);
}

fn update_tray_visuals(state: &AppState, snap: &DashboardSnapshot) {
    let status_changed = {
        let mut last_status = state.last_tray_status.lock().unwrap();
        let changed = *last_status != Some(snap.tray_status);
        *last_status = Some(snap.tray_status);
        changed
    };

    let tooltip = match snap.tray_status {
        TrayStatus::Disconnected => {
            if snap.configured {
                "LOG Assistant · Klasör bağlantısı yok".to_string()
            } else {
                "LOG Assistant · Kurulum bekleniyor".to_string()
            }
        }
        TrayStatus::Available => format!("LOG Assistant · {} Müsait", snap.excel_filename),
        TrayStatus::SelfInLog => {
            let mins = snap
                .self_user
                .entered_at_ms
                .map(|t| (snap.now_ms - t).max(0) / 60_000)
                .unwrap_or(0);
            format!("LOG Assistant · LOG'dasınız ({mins} dk)")
        }
        TrayStatus::PeerInLog => {
            let who = snap
                .lock_holder_name
                .as_deref()
                .unwrap_or("İş arkadaşınız");
            let mins = snap
                .lock_acquired_ms
                .map(|t| (snap.now_ms - t).max(0) / 60_000)
                .unwrap_or(0);
            format!("LOG Assistant · {who} LOG'da ({mins} dk)")
        }
        TrayStatus::ActionNeeded => {
            if let Some(ref req) = snap.incoming_request {
                format!("LOG Assistant · {} giriş istiyor!", req.sender_name)
            } else if snap.priority_handoff.is_some() {
                "LOG Assistant · Sıra sizde! LOG müsait".to_string()
            } else {
                "LOG Assistant · Dikkat gerekli".to_string()
            }
        }
    };

    let tooltip_changed = {
        let mut last_tip = state.last_tray_tooltip.lock().unwrap();
        let changed = last_tip.as_deref() != Some(tooltip.as_str());
        if changed {
            *last_tip = Some(tooltip.clone());
        }
        changed
    };

    // Clone tray handle and drop mutex BEFORE calling Tauri tray methods
    // (which dispatch to main UI thread on Windows).
    let tray_opt = state.tray.lock().unwrap().clone();
    let Some(tray) = tray_opt else {
        return;
    };

    if status_changed {
        let icon = tray_icons::build_tray_icon(snap.tray_status);
        let _ = tray.set_icon(Some(icon));
    }
    if tooltip_changed {
        let _ = tray.set_tooltip(Some(&tooltip));
    }
}

fn check_and_trigger_notifications(
    app: &AppHandle,
    state: &AppState,
    snap: &DashboardSnapshot,
    cfg: &AppConfig,
) {
    if !cfg.toast_enabled {
        return;
    }

    // 1. Incoming entry request while I am in LOG
    if let Some(ref req) = snap.incoming_request {
        let mut last = state.last_notified_incoming_id.lock().unwrap();
        if last.as_deref() != Some(&req.signal_id) {
            *last = Some(req.signal_id.clone());
            drop(last);
            show_toast_window(
                app,
                ToastPayload {
                    kind: "incoming_request".to_string(),
                    title: "LOG'a giriş isteği".to_string(),
                    body: format!("{} LOG'a girmek istiyor.", req.sender_name),
                    note: req.note.clone(),
                    signal_id: Some(req.signal_id.clone()),
                    sender_name: Some(req.sender_name.clone()),
                    play_sound: cfg.sound_enabled,
                    expires_ms: None,
                    theme: cfg.theme.clone(),
                },
            );
            return;
        }
    } else {
        *state.last_notified_incoming_id.lock().unwrap() = None;
    }

    // 2. Priority handoff ready for me (colleague just exited while I was waiting)
    if let Some(ref handoff) = snap.priority_handoff {
        if handoff.reserved_for_id == cfg.user_id && snap.now_ms < handoff.expires_ms {
            let mut last = state.last_notified_handoff_expires.lock().unwrap();
            if *last != Some(handoff.expires_ms) {
                *last = Some(handoff.expires_ms);
                drop(last);
                show_toast_window(
                    app,
                    ToastPayload {
                        kind: "your_turn".to_string(),
                        title: "LOG Müsait!".to_string(),
                        body: format!(
                            "{} LOG'dan çıktı. Sıra sizin için ayrıldı.",
                            handoff.released_by_name
                        ),
                        note: None,
                        signal_id: None,
                        sender_name: Some(handoff.released_by_name.clone()),
                        play_sound: cfg.sound_enabled,
                        expires_ms: Some(handoff.expires_ms),
                        theme: cfg.theme.clone(),
                    },
                );
                return;
            }
        }
    }

    // 3. Peer replied to my request ("5 dakika bekle" or "Şimdi çıkıyorum")
    if let Some(ref out) = snap.outgoing_request {
        if let Some(reply_kind) = out.peer_reply_kind {
            let key = format!(
                "{}:{:?}:{:?}",
                out.signal_id, reply_kind, out.eta_until_ms
            );
            let mut last = state.last_notified_reply_key.lock().unwrap();
            if last.as_deref() != Some(&key) {
                *last = Some(key);
                drop(last);
                let who = snap
                    .colleague
                    .as_ref()
                    .map(|c| c.display_name.as_str())
                    .unwrap_or("İş arkadaşınız");
                let (title, body) = match reply_kind {
                    SignalKind::LeavingNow => (
                        "Çıkış yanıtı".to_string(),
                        format!("{who} şimdi LOG'dan çıkıyor."),
                    ),
                    SignalKind::EtaReply => (
                        "Bekleme süresi".to_string(),
                        out.eta_note
                            .clone()
                            .unwrap_or_else(|| format!("{who} kısa süre içinde çıkacak.")),
                    ),
                    _ => return,
                };
                show_toast_window(
                    app,
                    ToastPayload {
                        kind: "peer_reply".to_string(),
                        title,
                        body,
                        note: None,
                        signal_id: None,
                        sender_name: Some(who.to_string()),
                        play_sound: cfg.sound_enabled,
                        expires_ms: out.eta_until_ms,
                        theme: cfg.theme.clone(),
                    },
                );
            }
        }
    }
}

fn show_toast_window(app: &AppHandle, payload: ToastPayload) {
    let state = app.state::<AppState>();
    *state.last_toast.lock().unwrap() = Some(payload.clone());
    let Some(toast) = app.get_webview_window("toast") else {
        return;
    };
    position_toast_window(&toast);
    let _ = toast.show();
    let _ = app.emit_to("toast", "toast:show", payload);
}

fn hide_toast_window(app: &AppHandle) {
    if let Some(toast) = app.get_webview_window("toast") {
        let _ = toast.hide();
    }
}

fn clamp_window_position(
    work_pos: PhysicalPosition<i32>,
    work_size: PhysicalSize<u32>,
    win_size: PhysicalSize<u32>,
    margin: i32,
    top_aligned: bool,
) -> PhysicalPosition<i32> {
    let min_x = work_pos.x;
    let max_x = work_pos.x + (work_size.width as i32 - win_size.width as i32);
    let desired_x = max_x - margin;
    let x = if max_x <= min_x {
        min_x
    } else {
        desired_x.clamp(min_x, max_x)
    };

    let min_y = work_pos.y;
    let max_y = work_pos.y + (work_size.height as i32 - win_size.height as i32);
    let desired_y = if top_aligned {
        min_y + margin
    } else {
        max_y - margin
    };
    let y = if max_y <= min_y {
        min_y
    } else {
        desired_y.clamp(min_y, max_y)
    };

    PhysicalPosition::new(x, y)
}

fn position_window_corner(
    win: &WebviewWindow,
    default_size: PhysicalSize<u32>,
    margin_logical: f64,
) {
    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| win.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let work = monitor.work_area();
    let win_size = win.outer_size().unwrap_or(default_size);
    let scale = monitor.scale_factor();
    let margin = (margin_logical * scale).round() as i32;

    #[cfg(windows)]
    let top_aligned = false;
    #[cfg(not(windows))]
    let top_aligned = true;

    let pos = clamp_window_position(work.position, work.size, win_size, margin, top_aligned);
    let _ = win.set_position(pos);
}

fn position_main_window(win: &WebviewWindow) {
    position_window_corner(win, PhysicalSize::new(412, 620), 14.0);
}

fn position_toast_window(win: &WebviewWindow) {
    position_window_corner(win, PhysicalSize::new(368, 170), 16.0);
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn toggle_main_window(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let state = app.state::<AppState>();
    let hidden_just_now = now_unix_ms() - state.last_blur_hide_ms.load(Ordering::SeqCst) < 320;
    if hidden_just_now {
        return;
    }
    if win.is_visible().unwrap_or(false) {
        let _ = win.hide();
    } else {
        position_main_window(&win);
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        position_main_window(&win);
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn start_background_loop(app: AppHandle, notify_rx: mpsc::Receiver<()>) {
    std::thread::spawn(move || {
        let mut watcher: Option<RecommendedWatcher> = None;
        let mut watched_excel_parent: Option<PathBuf> = None;
        let mut watched_sync_dir: Option<PathBuf> = None;

        loop {
            // Rebind file watcher if configured directory changed
            let (cfg, sync_dir_opt, excel_parent_opt) = {
                let state = app.state::<AppState>();
                let cfg = state.config.lock().unwrap().clone();
                let sync_dir = cfg.resolve_sync_dir();
                let excel_parent = if cfg.excel_path.trim().is_empty() {
                    None
                } else {
                    PathBuf::from(cfg.excel_path.trim())
                        .parent()
                        .map(|p| p.to_path_buf())
                };
                (cfg, sync_dir, excel_parent)
            };

            if watcher.is_none() || watched_excel_parent != excel_parent_opt || watched_sync_dir != sync_dir_opt {
                let tx_clone = app.state::<AppState>().notify_tx.clone();
                if let Ok(mut w) = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
                    if res.is_ok() {
                        let _ = tx_clone.send(());
                    }
                }) {
                    if let Some(ref p) = excel_parent_opt {
                        if p.exists() {
                            let _ = w.watch(p, RecursiveMode::NonRecursive);
                        }
                    }
                    if let Some(ref s) = sync_dir_opt {
                        if s.exists() {
                            let _ = w.watch(s, RecursiveMode::NonRecursive);
                        }
                    }
                    watcher = Some(w);
                    watched_excel_parent = excel_parent_opt;
                    watched_sync_dir = sync_dir_opt;
                }
            }

            {
                let state = app.state::<AppState>();
                let probe = probe_excel(Path::new(cfg.excel_path.trim()));
                let snap = {
                    let mut eng = state.engine.lock().unwrap();
                    eng.tick_with_probe(&cfg, SyncEngine::now_ms(), probe)
                };
                sync_ui_effects(&app, &state, &snap, &cfg);
            }

            // Wait up to 1.5s or wake immediately on filesystem event
            let _ = notify_rx.recv_timeout(Duration::from_millis(1500));
            while notify_rx.try_recv().is_ok() {}
        }
    });
}

fn resolve_app_config_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(appdata).join("com.logassistant.app");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("com.logassistant.app");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("com.logassistant.app");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join(".config")
                .join("com.logassistant.app");
        }
    }
    std::env::temp_dir().join("LOGAssistant")
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let config_dir = resolve_app_config_dir();
    let config_path = config_dir.join("config.json");
    let config = AppConfig::load_from(&config_path);
    let (notify_tx, notify_rx) = mpsc::channel();

    let state = AppState {
        config: Mutex::new(config),
        config_path,
        engine: Mutex::new(SyncEngine::new()),
        dialog_open: AtomicBool::new(false),
        last_blur_hide_ms: AtomicI64::new(0),
        notify_tx,
        last_notified_incoming_id: Mutex::new(None),
        last_notified_reply_key: Mutex::new(None),
        last_notified_handoff_expires: Mutex::new(None),
        last_tray_status: Mutex::new(None),
        last_tray_tooltip: Mutex::new(None),
        last_toast: Mutex::new(None),
        tray: Mutex::new(None),
    };

    tauri::Builder::default()
        .manage(state)
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            // Build Tray Menu
            let open_item = MenuItem::with_id(app, "open", "LOG Assistant'ı Göster", true, None::<&str>)?;
            let enter_item = MenuItem::with_id(app, "enter", "LOG'a Gir & Excel'i Aç", true, None::<&str>)?;
            let leave_item = MenuItem::with_id(app, "leave", "LOG'dan Çıktım", true, None::<&str>)?;
            let req_item = MenuItem::with_id(app, "request", "Giriş İsteği Gönder", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItem::with_id(app, "quit", "Çıkış", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &enter_item, &leave_item, &req_item, &sep, &quit_item])?;

            let initial_icon = tray_icons::build_tray_icon(TrayStatus::Available);
            let tray = TrayIconBuilder::with_id("log-tray")
                .icon(initial_icon)
                .tooltip("LOG Assistant")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_main_window(tray.app_handle());
                    }
                })
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_main_window(app),
                    "enter" => {
                        let state = app.state::<AppState>();
                        let cfg = state.config.lock().unwrap().clone();
                        let res = {
                            let mut eng = state.engine.lock().unwrap();
                            eng.enter_log(&cfg)
                        };
                        if let Ok(snap) = res {
                            if cfg.auto_open_excel && !cfg.excel_path.trim().is_empty() {
                                let _ = app.opener().open_path(cfg.excel_path.trim(), None::<&str>);
                            }
                            sync_ui_effects(app, &state, &snap, &cfg);
                        } else {
                            show_main_window(app);
                        }
                    }
                    "leave" => {
                        let state = app.state::<AppState>();
                        let cfg = state.config.lock().unwrap().clone();
                        let res = {
                            let mut eng = state.engine.lock().unwrap();
                            eng.leave_log(&cfg)
                        };
                        if let Ok(snap) = res {
                            sync_ui_effects(app, &state, &snap, &cfg);
                        }
                    }
                    "request" => {
                        let state = app.state::<AppState>();
                        let cfg = state.config.lock().unwrap().clone();
                        let res = {
                            let mut eng = state.engine.lock().unwrap();
                            eng.send_entry_request(&cfg, None)
                        };
                        if let Ok(snap) = res {
                            sync_ui_effects(app, &state, &snap, &cfg);
                        } else {
                            show_main_window(app);
                        }
                    }
                    "quit" => {
                        let state = app.state::<AppState>();
                        let cfg = state.config.lock().unwrap().clone();
                        state.engine.lock().unwrap().shutdown_cleanup(&cfg);
                        app.exit(0);
                    }
                    _ => {}
                })
                .build(app)?;

            *app.state::<AppState>().tray.lock().unwrap() = Some(tray);

            if let Some(main_win) = app.get_webview_window("main") {
                position_main_window(&main_win);
                let _ = main_win.set_focus();
                let app_handle = app.handle().clone();
                main_win.on_window_event(move |event| match event {
                    WindowEvent::Focused(false) => {
                        let state = app_handle.state::<AppState>();
                        let (pinned, configured) = {
                            let cfg = state.config.lock().unwrap();
                            (cfg.pinned, cfg.is_configured())
                        };
                        let dialog_open = state.dialog_open.load(Ordering::SeqCst);
                        if configured && !pinned && !dialog_open {
                            if let Some(w) = app_handle.get_webview_window("main") {
                                state.last_blur_hide_ms.store(now_unix_ms(), Ordering::SeqCst);
                                let _ = w.hide();
                            }
                        }
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        if let Some(w) = app_handle.get_webview_window("main") {
                            let _ = w.hide();
                        }
                    }
                    _ => {}
                });
            }

            if let Some(toast_win) = app.get_webview_window("toast") {
                let app_handle = app.handle().clone();
                toast_win.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        if let Some(w) = app_handle.get_webview_window("toast") {
                            let _ = w.hide();
                        }
                    }
                });
            }

            start_background_loop(app.handle().clone(), notify_rx);
            start_update_checks(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            get_snapshot,
            set_dialog_guard,
            enter_log,
            open_excel_only,
            leave_log,
            force_release_stale_lock,
            send_entry_request,
            cancel_entry_request,
            respond_eta,
            mark_leaving_now,
            sim_toggle,
            sim_action,
            show_test_toast,
            get_latest_toast,
            dismiss_toast,
            toast_action,
            get_autostart_enabled,
            set_autostart_enabled,
            report_ui_status,
            hide_main_window,
            check_update,
            install_update,
            get_app_version
        ])
        .build(tauri::generate_context!())
        .expect("LOG Assistant başlatılırken hata oluştu")
        .run(|app_handle, event| {
            // Release our lock and presence on every exit path (quit, logoff, Cmd+Q).
            if let tauri::RunEvent::Exit = event {
                let state = app_handle.state::<AppState>();
                let cfg = state.config.lock().unwrap().clone();
                state.engine.lock().unwrap().shutdown_cleanup(&cfg);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_position_on_negative_multi_monitor_coords() {
        let pos = clamp_window_position(
            PhysicalPosition::new(-1920, -200),
            PhysicalSize::new(1920, 1080),
            PhysicalSize::new(412, 620),
            14,
            false,
        );
        assert_eq!(pos.x, -1920 + (1920 - 412) - 14);
        assert_eq!(pos.y, -200 + (1080 - 620) - 14);
    }

    #[test]
    fn clamps_position_on_small_screen_without_underflow() {
        let pos = clamp_window_position(
            PhysicalPosition::new(100, 50),
            PhysicalSize::new(360, 500),
            PhysicalSize::new(412, 620),
            14,
            true,
        );
        assert_eq!(pos.x, 100);
        assert_eq!(pos.y, 50);
    }

    #[test]
    fn positions_top_right_for_macos_and_bottom_right_for_windows() {
        let top = clamp_window_position(
            PhysicalPosition::new(0, 25),
            PhysicalSize::new(1440, 875),
            PhysicalSize::new(412, 620),
            14,
            true,
        );
        assert_eq!(top, PhysicalPosition::new(1440 - 412 - 14, 25 + 14));

        let bottom = clamp_window_position(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(1920, 1032),
            PhysicalSize::new(368, 170),
            16,
            false,
        );
        assert_eq!(bottom, PhysicalPosition::new(1920 - 368 - 16, 1032 - 170 - 16));
    }
}
