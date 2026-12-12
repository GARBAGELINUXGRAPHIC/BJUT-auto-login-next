#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;
mod keepalive;
mod network;
mod runtime;
mod settings;
mod updates;
mod vault;

use network::{Network, Route};
use runtime::{Check, CheckError, Log, Runtime, Snapshot, log, log_error};
use serde::Serialize;
use settings::{Level, Settings};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_opener::OpenerExt;
use vault::Accounts;

#[derive(Serialize)]
struct View {
    settings: Settings,
    snapshot: Option<Snapshot>,
    traffic: Option<runtime::TrafficSnapshot>,
    logs: Vec<runtime::Log>,
    transport: String,
    #[serde(rename = "tcpWarning")]
    tcp_warning: bool,
    release: Option<updates::Release>,
}
#[tauri::command]
fn initial_state(state: State<'_, Runtime>) -> View {
    View {
        settings: state.current().0,
        snapshot: state.snapshot.lock().unwrap().clone(),
        traffic: state.traffic.lock().unwrap().clone(),
        logs: state.logs.lock().unwrap().1.iter().cloned().collect(),
        transport: state.transport.lock().unwrap().clone(),
        tcp_warning: state.tcp_warning.load(std::sync::atomic::Ordering::Relaxed),
        release: state.updates.pending.lock().unwrap().clone(),
    }
}
fn autostart(app: &AppHandle, enable: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    if manager.is_enabled().map_err(|e| e.to_string())? != enable {
        if enable {
            manager.enable()
        } else {
            manager.disable()
        }
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
#[tauri::command]
fn save_settings(
    app: AppHandle,
    state: State<'_, Runtime>,
    mut value: Settings,
) -> Result<Settings, String> {
    value.validate()?;
    let mut config = state.config.lock().unwrap();
    let changed = config.settings.network_changed(&value);
    let update = config.settings.auto_update != value.auto_update;
    let startup = config.settings.start_on_login != value.start_on_login;
    let network = if config.settings.address_groups != value.address_groups
        || config.settings.auth_mode != value.auth_mode
    {
        Some(Network::new(&value)?)
    } else {
        None
    };
    if startup {
        autostart(&app, value.start_on_login)?;
    }
    if let Err(e) = settings::save_json(&state.dir.join("settings.json"), &value) {
        if startup {
            autostart(&app, config.settings.start_on_login)?;
        }
        return Err(e.to_string());
    }
    if let Some(net) = network {
        config.net = net;
    }
    let previous = std::mem::replace(&mut config.settings, value.clone());
    if changed {
        state.restart();
    }
    if update {
        state.update_wake.send_replace(value.auto_update);
    }
    drop(config);
    for (label, old, new) in [
        (
            "自动认证",
            previous.auto_auth_enabled,
            value.auto_auth_enabled,
        ),
        ("自动更新", previous.auto_update, value.auto_update),
        ("开机自启", previous.start_on_login, value.start_on_login),
    ] {
        if old != new {
            let status = if new { "启用" } else { "禁用" };
            log(&app, Level::Info, format!("{label}已{status}"));
        }
    }
    if previous.log_level != value.log_level {
        log(
            &app,
            Level::Info,
            format!("日志等级已改为 {:?}", value.log_level),
        );
    }
    if previous.theme != value.theme {
        log(&app, Level::Info, format!("主题已改为 {}", value.theme));
    }
    if previous.auth_mode != value.auth_mode {
        log(
            &app,
            Level::Info,
            format!("认证模式已改为 {:?}", value.auth_mode),
        );
    }
    if previous.address_groups != value.address_groups {
        log(&app, Level::Debug, "认证地址群组已更新");
    }
    Ok(value)
}
#[tauri::command]
async fn get_accounts(app: AppHandle, state: State<'_, Runtime>) -> Result<Accounts, Log> {
    log(&app, Level::Debug, "正在读取已保存的凭证…");
    let accounts = state
        .accounts()
        .await
        .map_err(|e| log_error(&app, format!("读取凭证失败：{e}")))?;
    let message = if accounts
        .selected_credentials()
        .is_some_and(|c| c.complete())
    {
        "已加载保存的凭证"
    } else {
        "未找到完整的已保存凭证"
    };
    log(&app, Level::Debug, message);
    Ok(accounts)
}
#[tauri::command]
async fn set_accounts(
    app: AppHandle,
    state: State<'_, Runtime>,
    value: Accounts,
) -> Result<(), Log> {
    let fallback = state
        .save_accounts(value)
        .await
        .map_err(|e| log_error(&app, format!("保存凭证失败：{e}")))?;
    if fallback {
        log(&app, Level::Warn, "系统凭证库不可用，已用本机密钥加密保存");
    }
    Ok(())
}
#[tauri::command]
async fn refresh(app: AppHandle) -> Result<Snapshot, CheckError> {
    runtime::check(&app, Check::Refresh).await
}
#[tauri::command]
async fn refresh_traffic(app: AppHandle) -> Result<(), CheckError> {
    runtime::refresh_traffic(&app).await
}
#[tauri::command]
async fn login(
    app: AppHandle,
    state: State<'_, Runtime>,
    route: Route,
) -> Result<Snapshot, CheckError> {
    let accounts = state
        .accounts()
        .await
        .map_err(|e| CheckError::Logged(log_error(&app, format!("读取凭证失败：{e}"))))?;
    let credentials = accounts
        .selected_credentials()
        .cloned()
        .map(|c| c.for_manual_login())
        .filter(|c| c.complete())
        .ok_or(CheckError::Message("请先添加并选择校园网账号"))?;
    runtime::check(&app, Check::Login(route, credentials)).await
}
#[tauri::command]
async fn test_endpoint(
    app: AppHandle,
    state: State<'_, Runtime>,
    url: String,
) -> Result<bool, String> {
    let target = settings::test_url(&url)
        .inspect_err(|e| log(&app, Level::Error, format!("测试地址无效：{e}")))?;
    let reachable = state
        .current()
        .1
        .reachable(&url, std::time::Duration::from_secs(3))
        .await;
    let (level, result) = if reachable {
        (Level::Info, "可访问")
    } else {
        (Level::Warn, "不可访问")
    };
    log(
        &app,
        level,
        format!("测试地址{result}：{}", &target[..url::Position::AfterPath]),
    );
    Ok(reachable)
}
#[tauri::command]
fn record_error(app: AppHandle, message: String) -> Log {
    log_error(&app, message)
}
#[tauri::command]
fn clear_logs(state: State<'_, Runtime>) -> u64 {
    let mut logs = state.logs.lock().unwrap();
    logs.1.clear();
    logs.0
}
#[tauri::command]
async fn check_updates(app: AppHandle) -> Result<Option<updates::Release>, Log> {
    updates::check(&app).await
}
#[tauri::command]
fn dismiss_release(state: State<'_, Runtime>) {
    *state.updates.pending.lock().unwrap() = None;
}
#[tauri::command]
fn open_download(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(updates::DOWNLOAD, None::<&str>)
        .map_err(|e| e.to_string())
}
#[tauri::command]
fn open_devtools(window: tauri::WebviewWindow) {
    window.open_devtools();
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            desktop::show(app)
        }))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            initial_state,
            save_settings,
            get_accounts,
            set_accounts,
            refresh,
            refresh_traffic,
            login,
            test_endpoint,
            record_error,
            clear_logs,
            check_updates,
            dismiss_release,
            open_download,
            open_devtools
        ])
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            let (s, migrated) =
                settings::load(&dir.join("settings.json"), &app.path().config_dir()?)?;
            let auto = s.start_on_login;
            let level = s.log_level;
            app.manage(Runtime::new(dir, s)?);
            let handle = app.handle();
            log(handle, Level::Info, format!("当前日志等级：{level:?}"));
            desktop::tray(handle)?;
            if let Err(e) = autostart(handle, auto) {
                log(handle, Level::Warn, format!("无法同步开机自启：{e}"));
            }
            if migrated {
                log(
                    handle,
                    Level::Info,
                    "已导入旧版设置，请在本版首次使用时填写校园网凭证",
                );
            }
            desktop::watch_resume(handle)?;
            tauri::async_runtime::spawn(runtime::monitor(handle.clone()));
            tauri::async_runtime::spawn(updates::automatic(handle.clone()));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
            if matches!(event, tauri::WindowEvent::Focused(true))
                && let Some(state) = window.try_state::<Runtime>()
            {
                let tcp = state.config.lock().unwrap().settings.monitor_mode
                    == settings::MonitorMode::TcpKeepAlive;
                let stale = state
                    .snapshot
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|v| runtime::now().saturating_sub(v.checked_at) > 30_000);
                if tcp && stale {
                    let app = window.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = runtime::check(&app, Check::Focus).await;
                    });
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("无法启动 BJUT 校园网自动认证")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                desktop::show(_app);
            }
        });
}
