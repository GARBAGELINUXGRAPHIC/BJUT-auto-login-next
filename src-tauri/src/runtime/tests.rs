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
async fn focus_and_background_still_fetch_traffic_only_when_online() {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    let app = fixture(&listener, MonitorMode::TcpKeepAlive);
    let state = app.state::<Runtime>();
    let requests = async {
        for reason in [
            Check::Background {
                generation: 0,
                offline_at: None,
            },
            Check::Focus,
        ] {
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
            check(app.handle(), Check::Focus),
            reply(&listener, "GET /probe ", "503 Unavailable")
        );
        assert!(!result.ok().unwrap().connectivity.online());
        assert!(state.traffic.lock().unwrap().is_none());
    };
    timeout(Duration::from_secs(5), requests).await.unwrap();
}

#[tokio::test]
async fn offline_http_probe_triggers_portal_selection_and_login_in_both_modes() {
    for mode in [MonitorMode::Http, MonitorMode::TcpKeepAlive] {
        let listener = TcpListener::bind("[::1]:0").await.unwrap();
        let app = fixture(&listener, mode);
        let monitor =
            monitor_with_notification(app.handle().clone(), |_| panic!("unexpected TCP warning"));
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
async fn peer_close_triggers_http_and_login_before_any_tcp_reconnect_or_poll_tick() {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    let app = fixture(&listener, MonitorMode::TcpKeepAlive);
    let monitor =
        monitor_with_notification(app.handle().clone(), |_| panic!("unexpected TCP warning"));
    let requests = async {
        // The first close finds healthy HTTP and rearms TCP. The second requires login.
        for _ in 0..2 {
            reply(&listener, "GET /probe ", "200 OK").await;
            reply(&listener, "GET /eportal/", "200 OK").await;
            // A portal test URL resolves its TCP destination via an HTTP request.
            reply(&listener, "GET /probe ", "200 OK").await;
            let (peer, _) = listener.accept().await.unwrap();
            drop(peer);
        }
        reply(&listener, "GET /probe ", "503 Unavailable").await;
        reply(&listener, "GET / ", "200 OK").await;
        reply(&listener, "POST / ", "200 OK").await;
    };
    tokio::select! {
        _ = monitor => panic!("monitor exited"),
        result = timeout(Duration::from_secs(5), requests) => result.unwrap(),
    }
}

#[tokio::test]
async fn failed_foreground_refresh_hands_its_result_to_background_login() {
    let listener = TcpListener::bind("[::1]:0").await.unwrap();
    let app = fixture(&listener, MonitorMode::TcpKeepAlive);
    let requests = async {
        let (refresh, ()) = tokio::join!(
            check(app.handle(), Check::Refresh),
            reply(&listener, "GET /probe ", "503 Unavailable")
        );
        assert!(!refresh.ok().unwrap().connectivity.online());
        tokio::select! {
            _ = monitor_with_notification(app.handle().clone(), |_| panic!("unexpected TCP warning")) => panic!("monitor exited"),
            _ = async {
                reply(&listener, "GET / ", "200 OK").await;
                reply(&listener, "POST / ", "200 OK").await;
            } => {}
        }
    };
    timeout(Duration::from_secs(5), requests).await.unwrap();
}

#[tokio::test]
async fn healthy_http_with_failed_tcp_warns_once_and_keeps_polling() {
    // The HTTP endpoint works, but its address cannot open the required IPv6 socket.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app = fixture(&listener, MonitorMode::TcpKeepAlive);
    let state = app.state::<Runtime>();
    state.config.lock().unwrap().settings.polling_interval = 200;
    let warnings = std::cell::Cell::new(0);
    let monitor = monitor_with_notification(app.handle().clone(), |_| {
        assert!(state.tcp_warning.load(Ordering::Relaxed));
        warnings.set(warnings.get() + 1);
    });
    let requests = async {
        for round in 0..3 {
            reply(&listener, "GET /probe ", "200 OK").await;
            if round > 0 {
                assert!(state.tcp_warning.load(Ordering::Relaxed));
                assert_eq!(warnings.get(), 1);
            }
            reply(&listener, "GET /eportal/", "200 OK").await;
            reply(&listener, "GET /probe ", "200 OK").await;
        }
    };
    tokio::select! {
        _ = monitor => panic!("monitor exited"),
        result = timeout(Duration::from_secs(5), requests) => result.unwrap(),
    }
    assert_eq!(warnings.get(), 1);
}
