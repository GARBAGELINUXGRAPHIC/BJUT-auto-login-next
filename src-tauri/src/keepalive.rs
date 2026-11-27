use crate::{
    network::Network,
    settings::{AuthMode, Settings, test_url},
};
use bjut_tcp_keepalive::{Connections, connect_any};
use std::time::Duration;
use tokio::{net::TcpStream, time::timeout};

const MAX_IDLE_SECS: u64 = 32_767; // Linux TCP_KEEPIDLE limit.
const PROBE_INTERVAL_SECS: u64 = 1;

async fn connect(net: &Network, s: &Settings, ipv6: bool) -> Result<TcpStream, String> {
    let url = test_url(if ipv6 {
        &s.ipv6_test_url
    } else {
        &s.ipv4_test_url
    })?;
    timeout(Duration::from_secs(8), async {
        let addresses = net.tcp_addresses(&url).await?;
        let idle_secs = s.polling_interval.div_ceil(1000).clamp(1, MAX_IDLE_SECS);
        connect_any(addresses, ipv6, idle_secs, PROBE_INTERVAL_SECS).await
    })
    .await
    .map_err(|_| "TCP 连接超时".to_owned())?
}
pub async fn open(net: &Network, s: &Settings) -> Result<Connections, String> {
    let v4 = async {
        if s.auth_mode == AuthMode::Lgn6Only {
            return Ok(None);
        }
        connect(net, s, false)
            .await
            .map(Some)
            .map_err(|e| format!("IPv4：{e}"))
    };
    let v6 = async {
        connect(net, s, true)
            .await
            .map_err(|e| format!("IPv6：{e}"))
    };
    let (ipv4, ipv6) = tokio::try_join!(v4, v6)?;
    Ok(Connections::new(ipv4, ipv6))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    #[tokio::test]
    async fn ipv6_only_skips_ipv4_and_rejects_wrong_address_family() {
        let l6 = TcpListener::bind("[::1]:0").await.unwrap();
        let mut settings = Settings {
            auth_mode: AuthMode::Lgn6Only,
            ipv4_test_url: "invalid; never used".into(),
            ipv6_test_url: format!("http://{}", l6.local_addr().unwrap()),
            ..Settings::default()
        };
        let network = Network::new(&settings).unwrap();
        let _sockets = open(&network, &settings).await.unwrap();
        settings.ipv6_test_url = "http://127.0.0.1:1".into();
        assert!(open(&network, &settings).await.is_err());
    }
}
