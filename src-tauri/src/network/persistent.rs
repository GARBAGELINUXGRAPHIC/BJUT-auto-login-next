//! One HTTP/1.1 sender per monitored address family, plus a separate traffic connection.
use super::{
    AuthMode, Connectivity, Network, Settings, TIMEOUT, Target, portal, portal_http, test_url,
};
use futures_util::{StreamExt, stream::FuturesUnordered};
use http_body_util::Empty;
use hyper::{Request, Uri, body::Bytes, client::conn::http1, header};
use std::time::Duration;
use tokio::{task::JoinHandle, time::timeout};
use tower_service::Service;
use url::Position;

struct Connection {
    sender: http1::SendRequest<Empty<Bytes>>,
    driver: JoinHandle<()>,
    path: String,
    host: String,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

impl Connection {
    async fn open(target: &Target, uri: &str, ipv6: Option<bool>) -> Option<Self> {
        let (mut url, original) = target.destination(uri, true).ok()?;
        url.set_fragment(None);
        if matches!(
            (ipv6, url.host()?),
            (Some(true), url::Host::Ipv4(_)) | (Some(false), url::Host::Ipv6(_))
        ) {
            return None;
        }
        let mut resolver = target.resolver.clone();
        resolver.ipv6 = ipv6;
        let mut connector = portal_http::connector(resolver).ok()?;
        let io = connector
            .call(url.as_str().parse::<Uri>().ok()?)
            .await
            .ok()?;
        let (sender, connection) = http1::handshake(io).await.ok()?;
        let driver = tokio::spawn(async move {
            let _ = connection.await;
        });
        Some(Self {
            sender,
            driver,
            path: url[Position::BeforePath..].to_owned(),
            host: original
                .unwrap_or_else(|| url[Position::BeforeHost..Position::AfterPort].to_owned()),
        })
    }

    async fn get(&mut self) -> Option<Bytes> {
        let req = Request::get(&self.path)
            .header(header::HOST, &self.host)
            .header(header::CONNECTION, "keep-alive")
            .body(Empty::new())
            .ok()?;
        self.sender.ready().await.ok()?;
        let response = self.sender.send_request(req).await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        portal_http::response_body(reqwest::Response::from(response.map(reqwest::Body::wrap)))
            .await
            .ok()
    }
}

#[derive(Default)]
pub(super) struct Channel(Option<Connection>);

impl Channel {
    async fn closed(&mut self) {
        match &mut self.0 {
            Some(conn) => {
                let _ = (&mut conn.driver).await;
            }
            None => std::future::pending().await,
        }
    }

    pub(super) async fn request(
        &mut self,
        net: &Network,
        uri: &str,
        ipv6: Option<bool>,
    ) -> Option<Bytes> {
        let limit = if ipv6.is_some() {
            Duration::from_secs(3)
        } else {
            TIMEOUT
        };
        if let Some(mut conn) = self.0.take()
            && let Ok(Some(body)) = timeout(limit, conn.get()).await
        {
            self.0 = Some(conn);
            return Some(body);
        }
        // A failed request on an existing connection gets a fresh HTTP check.
        let url = test_url(uri).ok()?;
        let targets = portal(url.host_str()?)
            .and_then(|key| net.groups.get(key))
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(net.default.as_ref()));
        let mut pending: FuturesUnordered<_> = targets
            .iter()
            .map(|target| async {
                let mut conn = Connection::open(target, uri, ipv6).await?;
                let body = conn.get().await?;
                Some((conn, body))
            })
            .collect();
        timeout(limit, async {
            while let Some(result) = pending.next().await {
                if let Some((conn, body)) = result {
                    self.0 = Some(conn);
                    return Some(body);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }
}

#[derive(Default)]
pub(crate) struct Probes {
    v4: Channel,
    v6: Channel,
}
impl Probes {
    pub(crate) async fn closed(&mut self) -> &'static str {
        tokio::select! {
            _ = self.v4.closed() => "IPv4",
            _ = self.v6.closed() => "IPv6",
        }
    }

    pub(crate) async fn check(&mut self, net: &Network, s: &Settings) -> Connectivity {
        let v6 = self.v6.request(net, &s.ipv6_test_url, Some(true));
        if s.auth_mode == AuthMode::Lgn6Only {
            return Connectivity {
                ipv4: None,
                ipv6: v6.await.is_some(),
            };
        }
        let (a, b) = tokio::join!(self.v4.request(net, &s.ipv4_test_url, Some(false)), v6);
        Connectivity {
            ipv4: Some(a.is_some()),
            ipv6: b.is_some(),
        }
    }
}

#[cfg(test)]
#[tokio::test]
#[ignore = "requires a live BJUT connection"]
async fn campus_http_reuse() {
    let s = Settings {
        monitor_mode: crate::settings::MonitorMode::HttpKeepAlive,
        ..Settings::default()
    };
    let net = Network::new(&s).unwrap();
    let mut probes = Probes::default();
    let mut ids = None;
    for round in 0..4 {
        if round > 0 {
            tokio::time::sleep(Duration::from_millis(s.polling_interval)).await;
        }
        let status = probes.check(&net, &s).await;
        assert!(status.online(), "{status:?}");
        net.traffic(s.auth_mode).await.unwrap();
        let traffic = net.traffic_channel.as_ref().unwrap().lock().await;
        let current =
            [&probes.v4, &probes.v6, &traffic].map(|ch| ch.0.as_ref().unwrap().driver.id());
        println!("round {round}: {current:?}");
        assert_eq!(*ids.get_or_insert(current), current);
    }
}
