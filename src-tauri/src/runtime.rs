use crate::{
    desktop, keepalive,
    network::{Connectivity, Credentials, Network, Route, Traffic},
    settings::{AuthMode, Level, MonitorMode, Settings},
    updates::Updates,
    vault::{self, Accounts},
};
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    sync::{Mutex as AsyncMutex, watch},
    time::{MissedTickBehavior, interval, sleep},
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
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrafficSnapshot {
    pub updated_at: u64,
    pub data: Traffic,
}
pub struct Config {
    pub settings: Settings,
    pub net: Network,
}
#[derive(Clone, Copy, Default)]
struct MonitorWake {
    generation: u64,
    offline_at: Option<u64>,
}
pub enum Check {
    Refresh,
    Focus,
    Login(Route, Credentials),
    Background {
        generation: u64,
        offline_at: Option<u64>,
    },
}
pub struct Runtime {
    pub dir: PathBuf,
    pub config: Mutex<Config>,
    pub snapshot: Mutex<Option<Snapshot>>,
    pub traffic: Mutex<Option<TrafficSnapshot>>,
    pub transport: Mutex<String>,
    pub logs: Mutex<(u64, VecDeque<Log>)>,
    wake: watch::Sender<MonitorWake>,
    pub tcp_warning: AtomicBool,
    pub update_wake: watch::Sender<bool>,
    pub updates: Updates,
    flow: AsyncMutex<()>,
    accounts: AsyncMutex<Option<Accounts>>,
}
impl Runtime {
    pub fn new(dir: PathBuf, settings: Settings) -> Result<Self, String> {
        let net = Network::new(&settings)?;
        let (wake, _) = watch::channel(MonitorWake::default());
        let (update_wake, _) = watch::channel(settings.auto_update);
        Ok(Self {
            dir,
            config: Mutex::new(Config { settings, net }),
            snapshot: Mutex::new(None),
            traffic: Mutex::new(None),
            transport: Mutex::new(String::new()),
            logs: Mutex::new((0, VecDeque::new())),
            wake,
            tcp_warning: AtomicBool::new(false),
            update_wake,
            updates: Updates::default(),
            flow: AsyncMutex::new(()),
            accounts: AsyncMutex::new(None),
        })
    }
    pub fn current(&self) -> (Settings, Network) {
        let c = self.config.lock().unwrap();
        (c.settings.clone(), c.net.clone())
    }
    pub fn restart(&self) {
        self.wake.send_modify(|wake| {
            wake.generation = wake.generation.wrapping_add(1);
            wake.offline_at = None;
        });
    }
    pub async fn accounts(&self) -> Result<Accounts, String> {
        let mut cache = self.accounts.lock().await;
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
    pub async fn save_accounts(&self, accounts: Accounts) -> Result<bool, String> {
        accounts.validate()?;
        let mut cache = self.accounts.lock().await;
        if cache.as_ref() == Some(&accounts) {
            return Ok(false);
        }
        let path = self.dir.join("credentials.json");
        let value = accounts.clone();
        let fallback = tokio::task::spawn_blocking(move || vault::write(&path, &value))
            .await
            .map_err(|e| e.to_string())??;
        *cache = Some(accounts);
        Ok(fallback)
    }
}
pub fn log(app: &AppHandle<impl tauri::Runtime>, level: Level, message: impl Into<String>) {
    let state = app.state::<Runtime>();
    if level <= state.config.lock().unwrap().settings.log_level {
        append_log(app, level, message.into());
    }
}
pub fn log_error(app: &AppHandle<impl tauri::Runtime>, message: impl Into<String>) -> Log {
    append_log(app, Level::Error, message.into())
}
fn append_log(app: &AppHandle<impl tauri::Runtime>, level: Level, message: String) -> Log {
    let state = app.state::<Runtime>();
    let mut logs = state.logs.lock().unwrap();
    logs.0 += 1;
    let entry = Log {
        id: logs.0,
        at: now(),
        level,
        message,
    };
    if logs.1.len() >= 200 {
        logs.1.pop_front();
    }
    logs.1.push_back(entry.clone());
    let _ = app.emit_to("main", "log-entry", &entry);
    entry
}
fn transport(app: &AppHandle<impl tauri::Runtime>, label: &str) {
    let state = app.state::<Runtime>();
    let mut current = state.transport.lock().unwrap();
    if current.as_str() != label {
        *current = label.to_owned();
        let _ = app.emit_to("main", "transport", label);
    }
}
async fn check_connectivity(
    app: &AppHandle<impl tauri::Runtime>,
    net: &Network,
    s: &Settings,
) -> Connectivity {
    let families = if s.auth_mode == AuthMode::Lgn6Only {
        "IPv6"
    } else {
        "IPv4 + IPv6"
    };
    log(
        app,
        Level::Debug,
        format!("使用 HTTP 检测 {families} 网络连通性…"),
    );
    let status = net.connectivity(s).await;
    let v4 = status
        .ipv4
        .map(|v| v.to_string())
        .unwrap_or_else(|| "未检测".into());
    log(
        app,
        Level::Debug,
        format!("检查结果：IPv4 = {v4}，IPv6 = {}", status.ipv6),
    );
    status
}
async fn sign_in(
    app: &AppHandle<impl tauri::Runtime>,
    net: &Network,
    status: Connectivity,
    route: Route,
    credentials: &Credentials,
    generation: u64,
) -> Result<bool, String> {
    if !credentials.complete() {
        return Err("请输入学号和密码".into());
    }
    let report = |level, message| log(app, level, message);
    let attempt = net.login_attempt(&report);
    let routes = attempt.routes(route, status).await?;
    let attempted = !routes.is_empty();
    if !attempted {
        log(app, Level::Info, "网络已连通，无需认证");
    }
    for entry in routes {
        if generation != app.state::<Runtime>().wake.borrow().generation {
            return Err("设置已更新，重新检测网络".into());
        }
        log(app, Level::Info, entry.label());
        attempt.authenticate(entry, credentials).await?;
    }
    Ok(attempted)
}
#[derive(Serialize)]
#[serde(untagged)]
pub enum CheckError {
    Logged(Log),
    Message(&'static str),
}

async fn fetch_traffic(
    app: &AppHandle<impl tauri::Runtime>,
    net: &Network,
    mode: AuthMode,
) -> Result<Traffic, String> {
    log(app, Level::Debug, "获取流量信息…");
    let info = net.traffic(mode).await?;
    log(
        app,
        Level::Debug,
        format!(
            "已用流量 {}，套餐 {}，余额 {}",
            info.used_traffic, info.total_traffic, info.balance
        ),
    );
    Ok(info)
}

fn publish_traffic(app: &AppHandle<impl tauri::Runtime>, data: Option<Traffic>, updated_at: u64) {
    let traffic = data.map(|data| TrafficSnapshot { updated_at, data });
    *app.state::<Runtime>().traffic.lock().unwrap() = traffic.clone();
    let _ = app.emit_to("main", "traffic-status", &traffic);
}

pub async fn refresh_traffic(app: &AppHandle<impl tauri::Runtime>) -> Result<(), CheckError> {
    let state = app.state::<Runtime>();
    let _guard = state.flow.lock().await;
    let generation = state.wake.borrow().generation;
    let (s, net) = state.current();
    let info = fetch_traffic(app, &net, s.auth_mode)
        .await
        .map_err(|e| CheckError::Logged(log_error(app, format!("刷新流量信息失败：{e}"))))?;
    if generation != state.wake.borrow().generation {
        return Err(CheckError::Message("网络设置已更新"));
    }
    publish_traffic(app, Some(info), now());
    Ok(())
}

/// Manual and background work use the same gate, including post-login verification.
pub async fn check(
    app: &AppHandle<impl tauri::Runtime>,
    reason: Check,
) -> Result<Snapshot, CheckError> {
    let state = app.state::<Runtime>();
    let _guard = state.flow.lock().await;
    let generation = state.wake.borrow().generation;
    let (s, net) = state.current();
    let auto = matches!(reason, Check::Background { .. });
    let refreshed = matches!(reason, Check::Refresh | Check::Focus);
    let include_traffic = !matches!(reason, Check::Refresh);
    let mut login = None;
    let known = match reason {
        Check::Refresh | Check::Focus => {
            log(app, Level::Debug, "刷新网络状态");
            None
        }
        Check::Login(route, credentials) => {
            log(app, Level::Info, format!("手动认证：{}", route.label()));
            login = Some((route, credentials));
            (route != Route::Auto).then_some(Connectivity {
                ipv4: None,
                ipv6: false,
            })
        }
        Check::Background {
            generation: expected,
            offline_at,
        } => {
            if expected != generation {
                return Err(CheckError::Message("网络设置已更新"));
            }
            offline_at.and_then(|at| {
                state
                    .snapshot
                    .lock()
                    .unwrap()
                    .as_ref()
                    .filter(|v| v.checked_at == at && !v.connectivity.online())
                    .map(|v| v.connectivity)
            })
        }
    };
    let mut status = match known {
        Some(status) => status,
        None => check_connectivity(app, &net, &s).await,
    };
    let is_manual = login.is_some();
    if login.is_none() && auto && s.auto_auth_enabled && !status.online() {
        match state.accounts().await.map(|accounts| {
            accounts
                .selected_credentials()
                .cloned()
                .filter(|c| c.clone().for_manual_login().complete())
        }) {
            Ok(Some(c)) => {
                log(app, Level::Info, "网络连通性检查未通过，尝试自动登录…");
                login = Some((Route::Auto, c));
            }
            Ok(None) => log(app, Level::Warn, "已启用自动认证，请先添加并选择校园网账号"),
            Err(e) => log(app, Level::Error, format!("读取凭证失败：{e}")),
        }
    }
    if let Some((route, c)) = login {
        match sign_in(app, &net, status, route, &c, generation).await {
            Ok(attempted) => {
                if attempted {
                    log(app, Level::Debug, "认证请求已完成，5 秒后复查网络连通性");
                }
                sleep(Duration::from_secs(5)).await;
                status = check_connectivity(app, &net, &s).await;
                if attempted && status.online() {
                    log(app, Level::Info, "认证成功");
                } else if attempted && !is_manual {
                    log(app, Level::Warn, "自动认证后网络仍未连通");
                }
            }
            Err(e) => {
                let entry = log_error(app, format!("认证失败：{e}"));
                if is_manual {
                    return Err(CheckError::Logged(entry));
                }
            }
        }
    }
    let traffic = if include_traffic && status.online() {
        fetch_traffic(app, &net, s.auth_mode)
            .await
            .inspect_err(|e| log(app, Level::Warn, format!("获取流量信息失败：{e}")))
            .ok()
    } else {
        None
    };
    if generation != state.wake.borrow().generation {
        return Err(CheckError::Message("网络设置已更新"));
    }
    let snapshot = Snapshot {
        checked_at: now(),
        connectivity: status,
    };
    *state.snapshot.lock().unwrap() = Some(snapshot.clone());
    if include_traffic {
        publish_traffic(app, traffic, snapshot.checked_at);
    }
    desktop::tray_status(app, status.online());
    let _ = app.emit_to("main", "network-status", &snapshot);
    if refreshed && s.monitor_mode == MonitorMode::TcpKeepAlive && !status.online() {
        // Pass the failed foreground probe to the monitor while still holding the check gate.
        state.wake.send_if_modified(|wake| {
            if wake.generation != generation {
                return false;
            }
            wake.generation = wake.generation.wrapping_add(1);
            wake.offline_at = Some(snapshot.checked_at);
            true
        });
    }
    if is_manual && !status.online() {
        return Err(CheckError::Logged(log_error(app, "认证后网络仍未连通")));
    }
    Ok(snapshot)
}
fn tcp_warning(app: &AppHandle<impl tauri::Runtime>, active: bool) -> bool {
    let state = app.state::<Runtime>();
    let changed = state.tcp_warning.swap(active, Ordering::Relaxed) != active;
    if changed {
        let _ = app.emit_to("main", "tcp-warning", active);
    }
    changed
}

pub async fn monitor(app: AppHandle) {
    monitor_with_notification(app, desktop::notify_tcp_failure).await;
}

async fn monitor_with_notification<R: tauri::Runtime>(
    app: AppHandle<R>,
    notify: impl Fn(&AppHandle<R>),
) {
    let state = app.state::<Runtime>();
    let mut wake = state.wake.subscribe();
    log(&app, Level::Info, "后台检测任务已启动");
    'settings: loop {
        let MonitorWake {
            generation,
            mut offline_at,
        } = *wake.borrow_and_update();
        let (s, net) = state.current();
        let tcp = s.monitor_mode == MonitorMode::TcpKeepAlive;
        if !tcp {
            tcp_warning(&app, false);
        }
        let mut poll = interval(Duration::from_millis(s.polling_interval));
        poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = wake.changed() => continue 'settings,
                _ = poll.tick() => {}
            }
            transport(
                &app,
                if tcp {
                    "TCP · HTTP 复查中"
                } else {
                    "HTTP 轮询"
                },
            );
            let result = check(
                &app,
                Check::Background {
                    generation,
                    offline_at: offline_at.take(),
                },
            )
            .await;
            if wake.has_changed().unwrap_or(true) {
                continue 'settings;
            }
            if !tcp {
                continue;
            }
            if !result.is_ok_and(|snapshot| snapshot.connectivity.online()) {
                tcp_warning(&app, false);
                transport(&app, "TCP · 等待下次 HTTP 检查");
                continue;
            }
            let opened = tokio::select! {
                biased;
                _ = wake.changed() => continue 'settings,
                result = keepalive::open(&net, &s) => result,
            };
            let mut sockets = match opened {
                Ok(sockets) => sockets,
                Err(error) => {
                    log(
                        &app,
                        Level::Warn,
                        format!("HTTP 检查已通过，TCP 保活建连失败：{error}"),
                    );
                    transport(&app, "TCP · 建连失败，等待 HTTP 复查");
                    if tcp_warning(&app, true) {
                        notify(&app);
                    }
                    continue;
                }
            };
            tcp_warning(&app, false);
            transport(&app, "TCP · 保活中");
            log(&app, Level::Info, "TCP 保活套接字已建立");
            let reason = tokio::select! {
                biased;
                _ = wake.changed() => continue 'settings,
                reason = sockets.disconnected() => reason,
            };
            log(&app, Level::Warn, format!("{reason}，立即进行 HTTP 复查"));
            poll.reset_immediately();
        }
    }
}

#[cfg(test)]
mod tests;
