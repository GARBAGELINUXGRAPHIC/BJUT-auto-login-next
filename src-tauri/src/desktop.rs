use crate::{runtime::log, settings::Level};
use tauri::{
    AppHandle, Manager,
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_opener::OpenerExt;

pub fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn resume(app: &AppHandle) {
    log(app, Level::Info, "系统已唤醒，重新检测网络");
    app.state::<crate::runtime::Runtime>().restart();
}

#[cfg(target_os = "macos")]
pub fn watch_resume(app: &AppHandle) -> tauri::Result<()> {
    use objc2_app_kit::{NSWorkspace, NSWorkspaceDidWakeNotification};
    use objc2_foundation::NSNotification;
    use std::ptr::NonNull;
    let app = app.clone();
    let callback = block2::RcBlock::new(move |_: NonNull<NSNotification>| resume(&app));
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // NSWorkspace retains the observer and copies its block for the process lifetime.
    unsafe {
        let _observer = center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidWakeNotification),
            None,
            None,
            &callback,
        );
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
pub fn watch_resume(app: &AppHandle) -> tauri::Result<()> {
    use tauri::Listener;
    let resumed = app.clone();
    app.listen("power-monitor://resume", move |_| resume(&resumed));
    app.plugin(tauri_plugin_power_monitor::init())
}
pub fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "show", "显示主界面", true, None::<&str>)?;
    let dev = MenuItem::with_id(app, "devtools", "打开开发者工具", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &dev, &separator, &quit])?;
    let bytes: &[u8] = if cfg!(target_os = "macos") {
        include_bytes!("../icons/tray-macTemplate.png")
    } else {
        include_bytes!("../icons/tray-blue.png")
    };
    TrayIconBuilder::with_id("network")
        .icon(Image::from_bytes(bytes)?)
        .icon_as_template(cfg!(target_os = "macos"))
        .tooltip("BJUT 校园网自动认证")
        .menu(&menu)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "show" => show(app),
            "devtools" => {
                show(app);
                if let Some(w) = app.get_webview_window("main") {
                    w.open_devtools();
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if matches!(e, TrayIconEvent::DoubleClick { .. }) {
                show(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
pub fn tray_status(app: &AppHandle<impl tauri::Runtime>, online: bool) {
    if let Some(tray) = app.tray_by_id("network") {
        let _ = tray.set_tooltip(Some(if online {
            "BJUT 校园网 · 已连接"
        } else {
            "BJUT 校园网 · 未连接"
        }));
        #[cfg(not(target_os = "macos"))]
        {
            let bytes: &[u8] = if online {
                include_bytes!("../icons/tray-green.png")
            } else {
                include_bytes!("../icons/tray-red.png")
            };
            if let Ok(image) = Image::from_bytes(bytes) {
                let _ = tray.set_icon(Some(image));
            }
        }
    }
}
pub fn notify_release(app: &AppHandle, version: &str) {
    notify(
        app,
        "更新可用",
        format!("新版本 {version} 已发布，点击打开下载页。"),
        "打开下载页",
        |app| {
            if let Err(e) = app
                .opener()
                .open_url(crate::updates::DOWNLOAD, None::<&str>)
            {
                log(app, Level::Warn, format!("无法打开下载页：{e}"));
            }
        },
    );
}
pub fn notify_tcp_failure(app: &AppHandle) {
    notify(
        app,
        "TCP 保活建连失败",
        "HTTP 检查已通过，建议切换到 HTTP 轮询。".into(),
        "打开应用",
        show,
    );
}
fn notify(
    app: &AppHandle,
    title: &'static str,
    body: String,
    action_label: &'static str,
    on_click: fn(&AppHandle),
) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut note = notify_rust::Notification::new();
        note.appname("BJUT 校园网自动认证")
            .summary(&format!("BJUT 校园网自动认证 · {title}"))
            .body(&body);
        #[cfg(target_os = "linux")]
        note.action("default", action_label);
        #[cfg(not(target_os = "linux"))]
        let _ = action_label;
        #[cfg(target_os = "windows")]
        note.app_id(&app.config().identifier);
        #[cfg(target_os = "macos")]
        let _ = notify_rust::set_application(&app.config().identifier);
        match note.show() {
            Ok(handle) => handle.wait_for_action(|action| {
                if action == "default" {
                    on_click(&app);
                }
            }),
            Err(e) => log(&app, Level::Warn, format!("{title}：无法显示系统通知：{e}")),
        }
    });
}
