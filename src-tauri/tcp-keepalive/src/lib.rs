use socket2::{SockRef, TcpKeepalive};
use std::{io, net::SocketAddr, time::Duration};
use tokio::{io::AsyncReadExt, net::TcpStream, time::timeout};

fn configure(stream: &TcpStream, idle: u64, interval: u64) -> io::Result<()> {
    let params = TcpKeepalive::new()
        .with_time(Duration::from_secs(idle))
        .with_interval(Duration::from_secs(interval));
    SockRef::from(stream).set_tcp_keepalive(&params)
}
pub async fn connect_any(
    addresses: Vec<SocketAddr>,
    ipv6: bool,
    idle: u64,
    interval: u64,
) -> Result<TcpStream, String> {
    let mut last = if ipv6 {
        "未解析到 IPv6 地址"
    } else {
        "未解析到 IPv4 地址"
    }
    .to_owned();
    for addr in addresses.into_iter().filter(|a| a.is_ipv6() == ipv6) {
        match timeout(Duration::from_secs(3), TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => {
                configure(&stream, idle, interval)
                    .map_err(|e| format!("系统无法设置 TCP 保活：{e}"))?;
                return Ok(stream);
            }
            Ok(Err(e)) => last = e.to_string(),
            Err(_) => last = "TCP 连接超时".into(),
        }
    }
    Err(last)
}
pub struct Connections {
    ipv4: Option<TcpStream>,
    ipv6: TcpStream,
}
impl Connections {
    pub fn new(ipv4: Option<TcpStream>, ipv6: TcpStream) -> Self {
        Self { ipv4, ipv6 }
    }
    pub async fn disconnected(&mut self) -> String {
        // The kernel emits keepalive probes. A blocked read wakes on FIN, RST or a failed keepalive.
        // Received data is consumed; it does not imply loss and must not cause a busy readable loop.
        async fn wait(stream: &mut TcpStream, family: &str) -> String {
            let mut buf = [0; 1024];
            loop {
                match stream.read(&mut buf).await {
                    Ok(0) => return format!("{family} 对端关闭连接"),
                    Err(e) => return format!("{family} TCP 连接中断：{e}"),
                    Ok(_) => {}
                }
            }
        }
        match &mut self.ipv4 {
            Some(v4) => {
                tokio::select! { why = wait(v4,"IPv4") => why, why = wait(&mut self.ipv6,"IPv6") => why }
            }
            None => wait(&mut self.ipv6, "IPv6").await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::AsyncWriteExt, net::TcpListener};

    #[cfg(windows)]
    fn windows_seconds(stream: &TcpStream, option: i32) -> u32 {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{IPPROTO_TCP, getsockopt};
        let mut seconds = 0u32;
        let mut length = std::mem::size_of_val(&seconds) as i32;
        // Winsock supplies a DWORD in seconds for TCP_KEEPIDLE / TCP_KEEPINTVL on Windows 10 1709+.
        let result = unsafe {
            getsockopt(
                stream.as_raw_socket() as _,
                IPPROTO_TCP,
                option,
                (&mut seconds as *mut u32).cast(),
                &mut length,
            )
        };
        assert_eq!(result, 0, "{}", io::Error::last_os_error());
        seconds
    }
    fn assert_timers(stream: &TcpStream, idle: u64, interval: u64) {
        let socket = SockRef::from(stream);
        assert!(socket.keepalive().unwrap());
        #[cfg(unix)]
        {
            assert_eq!(
                socket.tcp_keepalive_time().unwrap(),
                Duration::from_secs(idle)
            );
            assert_eq!(
                socket.tcp_keepalive_interval().unwrap(),
                Duration::from_secs(interval)
            );
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Networking::WinSock::{TCP_KEEPIDLE, TCP_KEEPINTVL};
            assert_eq!(windows_seconds(stream, TCP_KEEPIDLE), idle as u32);
            assert_eq!(windows_seconds(stream, TCP_KEEPINTVL), interval as u32);
        }
    }
    #[tokio::test]
    async fn dual_stack_reads_back_custom_timers_sends_no_payload_and_detects_fin() {
        let (l4, l6) = tokio::try_join!(
            TcpListener::bind("127.0.0.1:0"),
            TcpListener::bind("[::1]:0")
        )
        .unwrap();
        let (addr4, addr6) = (l4.local_addr().unwrap(), l6.local_addr().unwrap());
        let (v4, v6) = tokio::try_join!(
            connect_any(vec![addr4], false, 1, 2),
            connect_any(vec![addr6], true, 1, 2)
        )
        .unwrap();
        assert_timers(&v4, 1, 2);
        assert_timers(&v6, 1, 2);
        let mut pair = Connections::new(Some(v4), v6);
        let (mut peer4, _) = l4.accept().await.unwrap();
        let (mut peer6, _) = l6.accept().await.unwrap();
        let mut byte = [0];
        assert!(
            timeout(Duration::from_millis(1250), peer4.read(&mut byte))
                .await
                .is_err()
        );
        peer6.write_all(b"fixture").await.unwrap();
        drop(peer6);
        assert!(
            timeout(Duration::from_secs(2), pair.disconnected())
                .await
                .unwrap()
                .starts_with("IPv6")
        );
        drop(pair);
        assert_eq!(
            timeout(Duration::from_secs(2), peer4.read(&mut byte))
                .await
                .unwrap()
                .unwrap(),
            0
        );
        let again = connect_any(vec![addr4], false, 7, 3).await.unwrap();
        assert_timers(&again, 7, 3);
    }
    #[tokio::test]
    async fn ipv6_only_reconnects_after_reset_and_cancels_without_leaving_a_socket() {
        let listener = TcpListener::bind("[::1]:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(connect_any(vec![addr], false, 3, 1).await.is_err());
        let stream = connect_any(vec![addr], true, 3, 1).await.unwrap();
        let mut connections = Connections::new(None, stream);
        let (peer, _) = listener.accept().await.unwrap();
        SockRef::from(&peer)
            .set_linger(Some(Duration::ZERO))
            .unwrap();
        drop(peer);
        assert!(
            timeout(Duration::from_secs(2), connections.disconnected())
                .await
                .unwrap()
                .starts_with("IPv6")
        );
        let stream = connect_any(vec![addr], true, 13, 4).await.unwrap();
        assert_timers(&stream, 13, 4);
        let mut next = Connections::new(None, stream);
        let (mut peer, _) = listener.accept().await.unwrap();
        assert!(
            timeout(Duration::from_millis(50), next.disconnected())
                .await
                .is_err()
        );
        drop(next);
        assert_eq!(
            timeout(Duration::from_secs(2), peer.read(&mut [0]))
                .await
                .unwrap()
                .unwrap(),
            0
        );
    }
}
