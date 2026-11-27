#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;
mod keepalive;
mod network;
mod runtime;
mod settings;
mod updates;
mod vault;

use network::{Credentials, Network, Route};
use runtime::{Runtime, Snapshot, log};
use serde::Serialize;
use settings::{Level, Settings};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_opener::OpenerExt;

#[derive(Serialize)]
struct View {
    settings: Settings,
    snapshot: Option<Snapshot>,
    logs: Vec<runtime::Log>,
    transport: String,
    release: Option<updates::Release>,
}
#[tauri::command]
fn initial_state(state: State<'_, Runtime>) -> View {
    View {
        settings: state.current().0,
        snapshot: state.snapshot.lock().unwrap().clone(),
        logs: state.logs.lock().unwrap().1.iter().cloned().collect(),
        transport: state.transport.lock().unwrap().clone(),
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
    let network = if config.settings.address_groups != value.address_groups {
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
    config.settings = value.clone();
    if changed {
        state.restart();
    }
    if update {
        state.update_wake.send_replace(value.auto_update);
    }
    Ok(value)
}
#[tauri::command]
async fn get_credentials(state: State<'_, Runtime>) -> Result<Credentials, String> {
    state.credentials().await
}
#[tauri::command]
async fn set_credentials(
    app: AppHandle,
    state: State<'_, Runtime>,
    value: Credentials,
) -> Result<(), String> {
    if state.save_credentials(value).await? {
        log(&app, Level::Warn, "系统凭证库不可用，已用本机密钥加密保存");
    }
    Ok(())
}
#[tauri::command]
async fn refresh(app: AppHandle) -> Result<Snapshot, String> {
    let snapshot = runtime::check(&app, false, None).await?;
    let state = app.state::<Runtime>();
    if !snapshot.connectivity.online()
        && state.current().0.monitor_mode == settings::MonitorMode::TcpKeepAlive
    {
        state.restart();
    }
    Ok(snapshot)
}
#[tauri::command]
async fn login(app: AppHandle, route: Route, credentials: Credentials) -> Result<Snapshot, String> {
    if !credentials.complete() {
        return Err("请输入学号和密码".into());
    }
    runtime::check(&app, false, Some((route, credentials))).await
}
#[tauri::command]
async fn test_endpoint(state: State<'_, Runtime>, url: String) -> Result<bool, String> {
    settings::test_url(&url)?;
    Ok(state
        .current()
        .1
        .reachable(&url, std::time::Duration::from_secs(3))
        .await)
}
#[tauri::command]
fn clear_logs(state: State<'_, Runtime>) -> u64 {
    let mut logs = state.logs.lock().unwrap();
    logs.1.clear();
    logs.0
}
#[tauri::command]
async fn check_updates(app: AppHandle) -> Result<Option<updates::Release>, String> {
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
            get_credentials,
            set_credentials,
            refresh,
            login,
            test_endpoint,
            clear_logs,
            check_updates,
            dismiss_release,
            open_download
        ])
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            let (s, migrated) =
                settings::load(&dir.join("settings.json"), &app.path().config_dir()?)?;
            let auto = s.start_on_login;
            app.manage(Runtime::new(dir, s)?);
            let handle = app.handle();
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
                        let _ = refresh(app).await;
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
