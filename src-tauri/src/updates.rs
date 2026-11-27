use crate::{
    network::Network,
    runtime::{Log, Runtime, log, log_error},
    settings::Level,
};
use serde::{Deserialize, Serialize};
use std::{sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{sync::Mutex as AsyncMutex, time::sleep};

pub const DOWNLOAD: &str = "https://quitsense.cn/apps/bjutautologin/download";
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    version: String,
    release_notes: String,
}
type CheckResult = Result<Option<Release>, Log>;
#[derive(Default)]
pub struct Updates {
    gate: AsyncMutex<()>,
    // Concurrent requests share the one completed attempt, including its error.
    completed: Mutex<(u64, Option<CheckResult>)>,
    pub pending: Mutex<Option<Release>>,
    succeeded: Mutex<bool>,
}
#[derive(Deserialize)]
struct Reply {
    success: bool,
    data: Option<String>,
    message: Option<String>,
}
async fn query(net: &Network, method: &str) -> Result<String, String> {
    let url = format!("https://ipv4.quitsense.cn:10443/api/bjutautologin/{method}");
    let response = Network::send(net.get(&url)?.timeout(Duration::from_secs(15))).await?;
    let reply: Reply = response
        .json()
        .await
        .map_err(|e| e.without_url().to_string())?;
    if !reply.success {
        return Err(reply.message.unwrap_or_else(|| "更新服务不可用".into()));
    }
    reply.data.ok_or_else(|| "更新服务返回了空数据".into())
}
async fn fetch(app: &AppHandle, net: &Network) -> Result<Option<Release>, String> {
    let current = &app.package_info().version;
    log(app, Level::Debug, format!("当前版本：{current}"));
    let (tag, notes) = tokio::try_join!(
        query(net, "getLatestTag"),
        query(net, "getLatestReleaseNotes")
    )?;
    let version = tag.trim().trim_start_matches(['v', 'V']);
    let latest =
        semver::Version::parse(version).map_err(|_| format!("未知的更新版本 {version}"))?;
    log(
        app,
        Level::Debug,
        format!("更新服务返回版本：{latest}，当前版本：{current}"),
    );
    Ok((&latest > current).then(|| Release {
        version: version.into(),
        release_notes: notes,
    }))
}
pub async fn check(app: &AppHandle) -> CheckResult {
    let state = app.state::<Runtime>();
    let updates = &state.updates;
    let seen = updates.completed.lock().unwrap().0;
    let _gate = updates.gate.lock().await;
    {
        let previous = updates.completed.lock().unwrap();
        if previous.0 != seen
            && let Some(result) = &previous.1
        {
            return result.clone();
        }
    }
    log(app, Level::Info, "正在检查更新");
    let result = fetch(app, &state.current().1)
        .await
        .map_err(|e| log_error(app, format!("检查更新失败：{e}")));
    if let Ok(release) = &result {
        *updates.succeeded.lock().unwrap() = true;
        *updates.pending.lock().unwrap() = release.clone();
        if let Some(info) = release {
            log(app, Level::Info, format!("发现新版本 {}", info.version));
            let _ = app.emit_to("main", "release", info);
            crate::desktop::notify_release(app, &info.version);
        } else {
            log(app, Level::Info, "当前已是最新版本");
        }
    }
    *updates.completed.lock().unwrap() = (seen + 1, Some(result.clone()));
    result
}
pub async fn automatic(app: AppHandle) {
    let state = app.state::<Runtime>();
    let mut enabled = state.update_wake.subscribe();
    if !*enabled.borrow() {
        log(&app, Level::Info, "启动时自动检查更新已禁用");
    }
    loop {
        let on = *enabled.borrow_and_update();
        if *state.updates.succeeded.lock().unwrap() {
            return;
        }
        if on {
            if check(&app).await.is_ok() {
                return;
            }
            log(&app, Level::Info, "更新检查将在 15 分钟后重试");
            tokio::select! { _ = sleep(Duration::from_secs(900)) => {}, _ = enabled.changed() => {} }
        } else if enabled.changed().await.is_err() {
            return;
        }
    }
}
