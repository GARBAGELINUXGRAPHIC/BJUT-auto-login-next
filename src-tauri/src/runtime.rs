use crate::{
    desktop, keepalive,
    network::{Connectivity, Credentials, Network, Route, Traffic},
    settings::{Level, MonitorMode, Settings},
    updates::Updates,
    vault,
};
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    sync::{Mutex as AsyncMutex, watch},
    time::sleep,
};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
#[derive(Clone, Serialize)]
pub struct Log {
    pub id: u64,
    pub at: u64,
    pub level: Level,
    pub message: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub checked_at: u64,
    pub connectivity: Connectivity,
    pub traffic: Option<Traffic>,
}
pub struct Config {
    pub settings: Settings,
    pub net: Network,
}
pub struct Runtime {
    pub dir: PathBuf,
    pub config: Mutex<Config>,
    pub snapshot: Mutex<Option<Snapshot>>,
    pub transport: Mutex<String>,
    pub logs: Mutex<(u64, VecDeque<Log>)>,
    pub wake: watch::Sender<u64>,
    pub update_wake: watch::Sender<bool>,
    pub updates: Updates,
    flow: AsyncMutex<()>,
    credentials: AsyncMutex<Option<Credentials>>,
}
impl Runtime {
    pub fn new(dir: PathBuf, settings: Settings) -> Result<Self, String> {
        let net = Network::new(&settings)?;
        let (wake, _) = watch::channel(0);
        let (update_wake, _) = watch::channel(settings.auto_update);
        Ok(Self {
            dir,
            config: Mutex::new(Config { settings, net }),
            snapshot: Mutex::new(None),
            transport: Mutex::new(String::new()),
            logs: Mutex::new((0, VecDeque::new())),
            wake,
            update_wake,
            updates: Updates::default(),
            flow: AsyncMutex::new(()),
            credentials: AsyncMutex::new(None),
        })
    }
    pub fn current(&self) -> (Settings, Network) {
        let c = self.config.lock().unwrap();
        (c.settings.clone(), c.net.clone())
    }
    pub fn restart(&self) {
        self.wake.send_modify(|n| *n = n.wrapping_add(1));
    }
    pub async fn credentials(&self) -> Result<Credentials, String> {
        let mut cache = self.credentials.lock().await;
        if let Some(c) = cache.as_ref() {
            return Ok(c.clone());
        }
        let path = self.dir.join("credentials.json");
        let c = tokio::task::spawn_blocking(move || vault::read(&path))
            .await
            .map_err(|e| e.to_string())??;
        *cache = Some(c.clone());
        Ok(c)
    }
    pub async fn save_credentials(&self, c: Credentials) -> Result<bool, String> {
        let mut cache = self.credentials.lock().await;
        if cache.as_ref() == Some(&c) {
            return Ok(false);
        }
        let path = self.dir.join("credentials.json");
        let value = c.clone();
        let fallback = tokio::task::spawn_blocking(move || vault::write(&path, &value))
            .await
            .map_err(|e| e.to_string())??;
        *cache = Some(c);
        Ok(fallback)
    }
}
pub fn log(app: &AppHandle, level: Level, message: impl Into<String>) {
    let state = app.state::<Runtime>();
    if level > state.config.lock().unwrap().settings.log_level {
        return;
    }
    let mut logs = state.logs.lock().unwrap();
    logs.0 += 1;
    let entry = Log {
        id: logs.0,
        at: now(),
        level,
        message: message.into(),
    };
    if logs.1.len() >= 200 {
        logs.1.pop_front();
    }
    logs.1.push_back(entry.clone());
    let _ = app.emit_to("main", "log-entry", entry);
}
fn transport(app: &AppHandle, label: &str) {
    let state = app.state::<Runtime>();
    let mut current = state.transport.lock().unwrap();
    if current.as_str() != label {
        *current = label.to_owned();
        let _ = app.emit_to("main", "transport", label);
    }
}
async fn sign_in(
    app: &AppHandle,
    net: &Network,
    s: &Settings,
    status: Connectivity,
    route: Route,
    credentials: &Credentials,
    generation: u64,
) -> Result<(), String> {
    if !credentials.complete() {
        return Err("请输入学号和密码".into());
    }
    let mut attempt = net.login_attempt();
    let routes = attempt.routes(route, s.auth_mode, status).await?;
    if routes.is_empty() {
        log(app, Level::Info, "网络已连通，无需认证");
    }
    for entry in routes {
        if generation != *app.state::<Runtime>().wake.borrow() {
            return Err("设置已更新，重新检测网络".into());
        }
        log(app, Level::Info, entry.label());
        attempt.authenticate(entry, credentials).await?;
    }
    Ok(())
}
/// Manual and background work use the same gate, including post-login verification.
pub async fn check(
    app: &AppHandle,
    auto: bool,
    manual: Option<(Route, Credentials)>,
) -> Result<Snapshot, String> {
    let state = app.state::<Runtime>();
    let _guard = state.flow.lock().await;
    let generation = *state.wake.borrow();
    let (s, net) = state.current();
    let forced = manual.as_ref().is_some_and(|(r, _)| *r != Route::Auto);
    let mut status = if forced {
        Connectivity {
            ipv4: None,
            ipv6: false,
        }
    } else {
        net.connectivity(&s).await
    };
    let mut manual_error = None;
    let mut login = manual;
    let is_manual = login.is_some();
    if login.is_none() && auto && s.auto_auth_enabled && !status.online() {
        match state.credentials().await {
            Ok(c) if c.complete() => login = Some((Route::Auto, c)),
            Ok(_) => log(app, Level::Warn, "已启用自动认证，请先填写学号和密码"),
            Err(e) => log(app, Level::Error, format!("读取凭证失败：{e}")),
        }
    }
    if let Some((route, c)) = login {
        match sign_in(app, &net, &s, status, route, &c, generation).await {
            Ok(()) => sleep(Duration::from_secs(5)).await,
            Err(e) => {
                log(app, Level::Error, format!("认证失败：{e}"));
                if is_manual {
                    manual_error = Some(e);
                }
            }
        }
        status = net.connectivity(&s).await;
    }
    let traffic = if status.online() {
        match net.traffic(s.auth_mode).await {
            Ok(info) => Some(info),
            Err(e) => {
                log(app, Level::Warn, format!("获取流量信息失败：{e}"));
                None
            }
        }
    } else {
        None
    };
    if generation != *state.wake.borrow() {
        return Err("网络设置已更新".into());
    }
    let snapshot = Snapshot {
        checked_at: now(),
        connectivity: status,
        traffic,
    };
    *state.snapshot.lock().unwrap() = Some(snapshot.clone());
    desktop::tray_status(app, status.online());
    let _ = app.emit_to("main", "network-status", &snapshot);
    log(
        app,
        Level::Debug,
        format!(
            "IPv4 {}，IPv6 {}",
            status
                .ipv4
                .map(|v| if v { "在线" } else { "离线" })
                .unwrap_or("未检测"),
            if status.ipv6 { "在线" } else { "离线" }
        ),
    );
    if let Some(e) = manual_error {
        return Err(e);
    }
    if is_manual && !status.online() {
        log(app, Level::Warn, "认证后网络仍未连通");
        return Err("认证后网络仍未连通".into());
    }
    Ok(snapshot)
}
pub async fn monitor(app: AppHandle) {
    let state = app.state::<Runtime>();
    let mut wake = state.wake.subscribe();
    'settings: loop {
        wake.borrow_and_update();
        let (s, net) = state.current();
        let tcp = s.monitor_mode == MonitorMode::TcpKeepAlive;
        loop {
            transport(
                &app,
                if tcp {
                    "TCP · 检查中"
                } else {
                    "HTTP 轮询"
                },
            );
            let snapshot = check(&app, true, None).await;
            if wake.has_changed().unwrap_or(true) {
                continue 'settings;
            }
            if !tcp {
                tokio::select! { _ = wake.changed() => continue 'settings, _ = sleep(Duration::from_millis(s.polling_interval)) => continue }
            }
            if snapshot.as_ref().is_ok_and(|v| v.connectivity.online()) {
                let mut verifying = false;
                loop {
                    if verifying {
                        transport(&app, "TCP · 新建连接复核中");
                    }
                    let opened = tokio::select! {
                        _ = wake.changed() => continue 'settings,
                        result = keepalive::open(&net, &s) => result,
                    };
                    match opened {
                        Ok(mut sockets) => {
                            transport(&app, "TCP · 保活中");
                            log(&app, Level::Info, "TCP 保活已连接");
                            let reason = tokio::select! {
                                _ = wake.changed() => continue 'settings,
                                reason = sockets.disconnected() => reason,
                            };
                            log(&app, Level::Warn, reason);
                        }
                        Err(e) => {
                            log(&app, Level::Warn, format!("TCP 保活连接失败：{e}"));
                            if verifying {
                                break;
                            }
                        }
                    }
                    verifying = true;
                }
                transport(&app, "TCP · 检查网络连通性");
                let _ = check(&app, true, None).await;
            }
            transport(&app, "TCP · 等待下次检查");
            tokio::select! { _ = wake.changed() => continue 'settings, _ = sleep(Duration::from_millis(s.polling_interval)) => {} }
        }
    }
}
