use super::*;
use tauri::test::{MockRuntime, mock_app};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};

fn fixture(listener: &TcpListener, mode: MonitorMode) -> tauri::App<MockRuntime> {
    let address = listener.local_addr().unwrap();
    let mut settings = Settings {
        monitor_mode: mode,
        auth_mode: AuthMode::Lgn6Only,
        polling_interval: 60_000,
        ipv6_test_url: format!("http://lgn6.bjut.edu.cn:{}/probe", address.port()),
        ..Settings::default()
    };
    settings.address_groups.lgn6 = vec![format!("http://{address}")];
    let runtime = Runtime::new(PathBuf::new(), settings).unwrap();
    *runtime.accounts.try_lock().unwrap() = Some(
        serde_json::from_value(serde_json::json!({
            "entries": [{"username": "fixture", "password": "fixture"}], "selected": 0
        }))
        .unwrap(),
    );
    let app = mock_app();
    app.manage(runtime);
    app
}

async fn reply(listener: &TcpListener, method_and_path: &str, status: &str) {
    reply_body(listener, method_and_path, status, "").await;
}

async fn reply_body(listener: &TcpListener, method_and_path: &str, status: &str, body: &str) {
    let (stream, _) = listener.accept().await.unwrap();
    let mut request = BufReader::new(stream);
    let mut line = String::new();
    request.read_line(&mut line).await.unwrap();
    assert!(
        line.starts_with(method_and_path),
        "unexpected request: {line}"
    );
    loop {
        line.clear();
        if request.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
            break;
        }
    }
    request
        .get_mut()
        .write_all(
            format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn manual_refreshes_only_request_and_update_their_own_card() {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    let app = fixture(&listener, MonitorMode::Http);
    let state = app.state::<Runtime>();
    let requests = async {
        let (result, ()) = tokio::join!(
            refresh_traffic(app.handle()),
            reply_body(
                &listener,
                "GET /eportal/",
                "200 OK",
                r#"{"user_info":{"use_flow":"1 GB"}}"#
            )
        );
        assert!(result.is_ok());
        assert!(state.snapshot.lock().unwrap().is_none());
        let traffic = || state.traffic.lock().unwrap().clone().unwrap();
        let first = traffic();
        assert_eq!(first.data.used_traffic, "1 GB");

        for status in ["503 Unavailable", "200 OK"] {
            let (result, ()) = tokio::join!(
                check(app.handle(), Check::Refresh),
                reply(&listener, "GET /probe ", status)
            );
            assert_eq!(
                result.ok().unwrap().connectivity.online(),
                status == "200 OK"
            );
            assert_eq!(traffic().data, first.data);
            assert_eq!(traffic().updated_at, first.updated_at);
        }
        let network = || state.snapshot.lock().unwrap().clone().unwrap();
        let before = network();
        let (result, ()) = tokio::join!(
            refresh_traffic(app.handle()),
            reply_body(
                &listener,
                "GET /eportal/",
                "200 OK",
                r#"{"user_info":{"use_flow":"2 GB"}}"#
            )
        );
        assert!(result.is_ok());
        let updated = traffic();
        assert_eq!(updated.data.used_traffic, "2 GB");
        let (result, ()) = tokio::join!(
            refresh_traffic(app.handle()),
            reply(&listener, "GET /eportal/", "503 Unavailable")
        );
        assert!(matches!(result, Err(CheckError::Logged(_))));
        assert_eq!(traffic().data, updated.data);
        assert_eq!(traffic().updated_at, updated.updated_at);
        assert_eq!(network().checked_at, before.checked_at);
        assert_eq!(network().connectivity, before.connectivity);
    };
    timeout(Duration::from_secs(5), requests).await.unwrap();
}

#[tokio::test]
async fn background_fetches_traffic_only_when_online() {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    let app = fixture(&listener, MonitorMode::HttpKeepAlive);
    let state = app.state::<Runtime>();
    let requests = async {
        state.config.lock().unwrap().settings.auto_auth_enabled = false;
        let background = || Check::Background {
            generation: 0,
            offline_at: None,
        };
        for reason in [background(), background()] {
            let (result, ()) = tokio::join!(check(app.handle(), reason), async {
                reply(&listener, "GET /probe ", "200 OK").await;
                reply_body(
                    &listener,
                    "GET /eportal/",
                    "200 OK",
                    r#"{"user_info":{"use_flow":"3 GB"}}"#,
                )
                .await;
            });
            let snapshot = result.ok().unwrap();
            assert!(snapshot.connectivity.online());
            let traffic = state.traffic.lock().unwrap().clone().unwrap();
            assert_eq!(traffic.data.used_traffic, "3 GB");
            assert_eq!(traffic.updated_at, snapshot.checked_at);
        }
        let (result, ()) = tokio::join!(
            check(app.handle(), background()),
            reply(&listener, "GET /probe ", "503 Unavailable")
        );
        assert!(!result.ok().unwrap().connectivity.online());
        assert!(state.traffic.lock().unwrap().is_none());
    };
    timeout(Duration::from_secs(5), requests).await.unwrap();
}

#[tokio::test]
async fn offline_http_probe_triggers_portal_selection_and_login_in_all_modes() {
    for mode in [MonitorMode::Http, MonitorMode::HttpKeepAlive] {
        let listener = TcpListener::bind("[::1]:0").await.unwrap();
        let app = fixture(&listener, mode);
        let monitor = monitor(app.handle().clone());
        let requests = async {
            reply(&listener, "GET /probe ", "503 Unavailable").await;
            reply(&listener, "GET / ", "200 OK").await;
            reply(&listener, "POST / ", "200 OK").await;
        };
        tokio::select! {
            _ = monitor => panic!("monitor exited"),
            result = timeout(Duration::from_secs(5), requests) => result.unwrap(),
        }
    }
}

#[tokio::test]
async fn failed_foreground_refresh_hands_its_result_to_background_login() {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    let app = fixture(&listener, MonitorMode::HttpKeepAlive);
    let requests = async {
        let (refresh, ()) = tokio::join!(
            check(app.handle(), Check::Refresh),
            reply(&listener, "GET /probe ", "503 Unavailable")
        );
        assert!(!refresh.ok().unwrap().connectivity.online());
        tokio::select! {
            _ = monitor(app.handle().clone()) => panic!("monitor exited"),
            _ = async {
                reply(&listener, "GET / ", "200 OK").await;
                reply(&listener, "POST / ", "200 OK").await;
            } => {}
        }
    };
    timeout(Duration::from_secs(5), requests).await.unwrap();
}

async fn persistent_reply(stream: &mut BufReader<tokio::net::TcpStream>, path: &str, body: &str) {
    let mut line = String::new();
    stream.read_line(&mut line).await.unwrap();
    assert!(line.starts_with(path), "{line}");
    let mut keep_alive = false;
    loop {
        line.clear();
        assert!(stream.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        keep_alive |= line.trim().eq_ignore_ascii_case("connection: keep-alive");
    }
    assert!(keep_alive);
    stream
        .get_mut()
        .write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn http_keep_alive_reuses_both_connections_and_isolates_traffic_close() {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    let app = fixture(&listener, MonitorMode::HttpKeepAlive);
    let state = app.state::<Runtime>();
    state.config.lock().unwrap().settings.polling_interval = 500;
    let monitor = monitor(app.handle().clone());
    let requests = async {
        let body = r#"{"user_info":{"use_flow":"3 GB"}}"#;
        let mut probe = BufReader::new(listener.accept().await.unwrap().0);
        persistent_reply(&mut probe, "GET /probe ", "").await;
        let mut traffic = BufReader::new(listener.accept().await.unwrap().0);
        persistent_reply(&mut traffic, "GET /eportal/", body).await;
        persistent_reply(&mut probe, "GET /probe ", "").await;
        persistent_reply(&mut traffic, "GET /eportal/", body).await;
        drop(traffic);
        persistent_reply(&mut probe, "GET /probe ", "").await;
        let mut traffic = BufReader::new(listener.accept().await.unwrap().0);
        persistent_reply(&mut traffic, "GET /eportal/", body).await;
        drop(probe);
        // A probe FIN wakes the monitor before the next scheduled tick.
        timeout(
            Duration::from_millis(350),
            reply(&listener, "GET /probe ", "200 OK"),
        )
        .await
        .unwrap();
        persistent_reply(&mut traffic, "GET /eportal/", body).await;
        assert!(
            state
                .snapshot
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .connectivity
                .online()
        );
    };
    tokio::select! {
        _ = monitor => panic!("monitor exited"),
        result = timeout(Duration::from_secs(5), requests) => result.unwrap(),
    }
}
