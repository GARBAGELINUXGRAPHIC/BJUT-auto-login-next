use crate::settings::{AuthMode, Level, Settings, bare_ip, test_url};
use futures_util::{StreamExt, stream::FuturesUnordered};
use reqwest::{
    Client, Method, RequestBuilder, Response,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::net::lookup_host;

async fn addresses(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    Ok(lookup_host((bare_ip(host), port)).await?.collect())
}

// Keep the portal hostname in TLS requests while connecting to this candidate.
struct PortalResolver {
    origin: String,
    address: String,
}
impl Resolve for PortalResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = if name.as_str() == self.origin {
            self.address.clone()
        } else {
            name.as_str().to_owned()
        };
        Box::pin(async move { Ok(Box::new(addresses(&host, 0).await?.into_iter()) as Addrs) })
    }
}

struct Target {
    base: Option<url::Url>,
    address: Option<String>,
    client: Client,
    probe: Client,
}

#[derive(Clone)]
pub struct Network {
    default: Arc<Target>,
    groups: Arc<HashMap<&'static str, Vec<Target>>>,
}

// A route probe and every login step in the same attempt share their winners.
pub struct LoginAttempt<'a> {
    net: &'a Network,
    log: &'a (dyn Fn(Level, String) + Sync),
    winners: HashMap<&'static str, &'a Target>,
}
#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Connectivity {
    pub ipv4: Option<bool>,
    pub ipv6: bool,
}
impl Connectivity {
    pub fn online(self) -> bool {
        self.ipv4.unwrap_or(true) && self.ipv6
    }
}
#[derive(Clone, Copy, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Route {
    Auto,
    Sushe,
    Wlgn,
    Lgn6,
    LgnDual,
    Lgn6Dual,
}
impl Route {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动选择认证入口",
            Self::Sushe => "宿舍登录",
            Self::Wlgn => "wlgn 登录",
            Self::Lgn6 => "lgn6 仅 IPv6 登录",
            Self::LgnDual => "lgn 双栈登录",
            Self::Lgn6Dual => "lgn6 双栈登录",
        }
    }
}
#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}
impl Credentials {
    pub fn complete(&self) -> bool {
        !self.username.is_empty() && !self.password.is_empty()
    }
    pub fn empty(&self) -> bool {
        self.username.is_empty() && self.password.is_empty()
    }
}
#[derive(Clone, Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Traffic {
    pub used_traffic: String,
    pub total_traffic: String,
    pub balance: String,
}

const SUSHE: &str = "http://10.21.221.98/";
const WLGN: &str = "https://wlgn.bjut.edu.cn/";
const LGN: &str = "https://lgn.bjut.edu.cn/";
const LGN6: &str = "https://lgn6.bjut.edu.cn/";
const TIMEOUT: Duration = Duration::from_secs(5);
fn http_error(e: reqwest::Error) -> String {
    e.without_url().to_string()
}

fn portal(host: &str) -> Option<&'static str> {
    match host {
        "10.21.221.98" => Some(SUSHE),
        "10.21.251.3" | "wlgn.bjut.edu.cn" => Some(WLGN),
        "lgn.bjut.edu.cn" => Some(LGN),
        "lgn6.bjut.edu.cn" => Some(LGN6),
        _ => None,
    }
}

impl Target {
    fn new(mapping: Option<(&str, &str)>) -> Result<Self, String> {
        let base = mapping
            .and_then(|(_, value)| value.contains("://").then(|| test_url(value)))
            .transpose()?;
        let address = mapping.map(|(_, value)| {
            base.as_ref()
                .and_then(|url| url.host_str())
                .unwrap_or(value)
                .to_owned()
        });
        let resolver = mapping.filter(|_| base.is_none()).map(|(origin, address)| {
            Arc::new(PortalResolver {
                origin: origin.to_owned(),
                address: address.to_owned(),
            })
        });
        let client = |probe| {
            let mut b = Client::builder().timeout(TIMEOUT);
            if let Some(r) = &resolver {
                b = b.dns_resolver(r.clone());
            }
            if mapping.is_some() {
                b = b.no_proxy();
            }
            if probe {
                b = b.redirect(Policy::none());
            }
            b.build().map_err(http_error)
        };
        Ok(Self {
            base,
            address,
            client: client(false)?,
            probe: client(true)?,
        })
    }

    fn request(&self, method: Method, uri: &str, probe: bool) -> Result<RequestBuilder, String> {
        let mut url = test_url(uri)?;
        if let Some(base) = &self.base {
            let mut destination = base.clone();
            destination
                .set_port(base.port().or(url.port()))
                .map_err(|_| "端口无效")?;
            if !probe || url.path() != "/" || url.query().is_some() {
                destination.set_path(url.path());
                destination.set_query(url.query());
            }
            url = destination;
        }
        let mut original = None;
        // Numeric HTTP origins bypass the resolver. Preserve Host including the portal port.
        if self.base.is_none()
            && let Some(addr) = &self.address
            && url.scheme() == "http"
            && url
                .host_str()
                .is_some_and(|h| bare_ip(h).parse::<IpAddr>().is_ok())
        {
            original = Some(url[url::Position::BeforeHost..url::Position::AfterPort].to_string());
            url.set_host(Some(addr)).map_err(|_| "认证服务器地址无效")?;
        }
        let client = if probe { &self.probe } else { &self.client };
        let mut r = client.request(method, url);
        if let Some(host) = original {
            r = r.header(reqwest::header::HOST, host);
        }
        Ok(r)
    }

    async fn probe(&self, uri: &str, timeout: Duration) -> Option<Response> {
        let response = self
            .request(Method::GET, uri, true)
            .ok()?
            .timeout(timeout)
            .send()
            .await
            .ok()?;
        response.status().is_success().then_some(response)
    }
}

impl Network {
    pub fn new(settings: &Settings) -> Result<Self, String> {
        let n = &settings.address_groups;
        let mut groups = HashMap::new();
        for (url, group) in [
            (SUSHE, &n.sushe),
            (WLGN, &n.wlgn),
            (LGN, &n.lgn),
            (LGN6, &n.lgn6),
        ] {
            let origin = test_url(url)?;
            let host = origin.host_str().unwrap();
            let targets = group
                .iter()
                .map(|addr| Target::new(Some((host, addr))))
                .collect::<Result<Vec<_>, _>>()?;
            groups.insert(url, targets);
        }
        Ok(Self {
            default: Arc::new(Target::new(None)?),
            groups: Arc::new(groups),
        })
    }

    pub fn login_attempt<'a>(
        &'a self,
        log: &'a (dyn Fn(Level, String) + Sync),
    ) -> LoginAttempt<'a> {
        LoginAttempt {
            net: self,
            log,
            winners: HashMap::new(),
        }
    }

    async fn probe(&self, uri: &str, timeout: Duration) -> Result<(&Target, Response), String> {
        let url = test_url(uri)?;
        let host = url.host_str().unwrap();
        let targets = portal(host)
            .and_then(|key| self.groups.get(key))
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(self.default.as_ref()));
        let mut pending: FuturesUnordered<_> = targets
            .iter()
            .map(|target| async move {
                target
                    .probe(uri, timeout)
                    .await
                    .map(|response| (target, response))
            })
            .collect();
        while let Some(result) = pending.next().await {
            if let Some(winner) = result {
                return Ok(winner);
            }
        }
        Err(format!("{host} 没有可用的目标地址"))
    }

    pub async fn tcp_addresses(&self, url: &url::Url) -> Result<Vec<SocketAddr>, String> {
        let host = url.host_str().ok_or("测试网址缺少主机")?;
        let port = url.port_or_known_default().ok_or("测试网址缺少端口")?;
        let (host, port) = if portal(host).is_some() {
            let (winner, res) = self.probe(url.as_str(), TIMEOUT).await?;
            let port = res
                .url()
                .port_or_known_default()
                .ok_or("测试网址缺少端口")?;
            (winner.address.as_deref().unwrap_or(host), port)
        } else {
            (host, port)
        };
        addresses(host, port).await.map_err(|e| e.to_string())
    }

    pub fn get(&self, uri: &str) -> Result<RequestBuilder, String> {
        self.default.request(Method::GET, uri, false)
    }

    pub async fn reachable(&self, url: &str, timeout: Duration) -> bool {
        match self.probe(url, timeout).await {
            Ok((_, response)) => response.bytes().await.is_ok(),
            Err(_) => false,
        }
    }
    pub async fn connectivity(&self, s: &Settings) -> Connectivity {
        let timeout = Duration::from_secs(3);
        let v6 = self.reachable(&s.ipv6_test_url, timeout);
        if s.auth_mode == AuthMode::Lgn6Only {
            return Connectivity {
                ipv4: None,
                ipv6: v6.await,
            };
        }
        let (v4, v6) = tokio::join!(self.reachable(&s.ipv4_test_url, timeout), v6);
        Connectivity {
            ipv4: Some(v4),
            ipv6: v6,
        }
    }
}

impl<'a> LoginAttempt<'a> {
    async fn target(&mut self, portal: &'static str) -> Result<&'a Target, String> {
        let target = if let Some(&target) = self.winners.get(portal) {
            target
        } else {
            let (target, _) = self.net.probe(portal, TIMEOUT).await?;
            self.winners.insert(portal, target);
            target
        };
        let member = match &target.base {
            Some(base) => base.origin().ascii_serialization(),
            None => target.address.as_deref().unwrap_or(portal).to_owned(),
        };
        (self.log)(Level::Debug, format!("认证入口 {portal} 选中地址 {member}"));
        Ok(target)
    }

    pub async fn routes(
        &mut self,
        route: Route,
        mode: AuthMode,
        connectivity: Connectivity,
    ) -> Result<Vec<Route>, String> {
        if route == Route::Auto && connectivity.online() {
            return Ok(vec![]);
        }
        if mode == AuthMode::Lgn6Only {
            return Ok(vec![Route::Lgn6]);
        }
        if route != Route::Auto {
            return Ok(vec![route]);
        }
        let (sushe, wlgn, lgn, lgn6) = tokio::join!(
            self.net.probe(SUSHE, TIMEOUT),
            self.net.probe(WLGN, TIMEOUT),
            self.net.probe(LGN, TIMEOUT),
            self.net.probe(LGN6, TIMEOUT)
        );
        (self.log)(
            Level::Debug,
            format!(
                "入口可达性：sushe = {}，wlgn = {}，lgn = {}，lgn6 = {}",
                sushe.is_ok(),
                wlgn.is_ok(),
                lgn.is_ok(),
                lgn6.is_ok()
            ),
        );
        let routes = select_routes(
            connectivity,
            sushe.is_ok(),
            wlgn.is_ok(),
            lgn.is_ok(),
            lgn6.is_ok(),
        )?;
        for (portal, result) in [(SUSHE, sushe), (WLGN, wlgn), (LGN, lgn), (LGN6, lgn6)] {
            if let Ok((target, _)) = result {
                self.winners.insert(portal, target);
            }
        }
        Ok(routes)
    }
    async fn login_response(
        &self,
        request: RequestBuilder,
        stage: &str,
        c: &Credentials,
    ) -> Result<String, String> {
        let response = request.send().await.map_err(http_error)?;
        let status = response.status();
        let result = response
            .error_for_status_ref()
            .map(|_| ())
            .map_err(http_error);
        let body = response.text().await.map_err(http_error)?;
        (self.log)(
            Level::Debug,
            format!(
                "{stage}返回信息（HTTP {status}）：{}",
                redact_credentials(&body, c)
            ),
        );
        result?;
        Ok(body)
    }
    pub async fn authenticate(&mut self, route: Route, c: &Credentials) -> Result<(), String> {
        let form = |dual| {
            [
                ("DDDDD", c.username.as_str()),
                ("upass", c.password.as_str()),
                ("v46s", if dual { "0" } else { "2" }),
                ("0MKKey", ""),
            ]
        };
        let request = match route {
            Route::Sushe => self
                .target(SUSHE)
                .await?
                .request(
                    Method::GET,
                    "http://10.21.221.98:801/eportal/portal/login",
                    false,
                )?
                .query(&[
                    ("callback", "dr1003"),
                    ("login_method", "1"),
                    ("user_account", &format!("{}@campus", c.username)),
                    ("user_password", &c.password),
                    ("wlan_user_ip", ""),
                    ("wlan_user_ipv6", ""),
                    ("wlan_user_mac", "000000000000"),
                    ("wlan_ac_ip", ""),
                    ("wlan_ac_name", ""),
                    ("jsVersion", "4.2.1"),
                    ("terminal_type", "1"),
                    ("lang", "zh-cn"),
                    ("v", &rand::random_range(1000..10000).to_string()),
                ]),
            Route::Wlgn => self
                .target(WLGN)
                .await?
                .request(Method::GET, "http://10.21.251.3/drcom/login", false)?
                .query(&[
                    ("callback", "dr1002"),
                    ("DDDDD", &c.username),
                    ("upass", &c.password),
                    ("0MKKey", "123456"),
                    ("R1", "0"),
                    ("R2", ""),
                    ("R3", "0"),
                    ("R6", "0"),
                    ("para", "00"),
                    ("v6ip", ""),
                    ("terminal_type", "1"),
                    ("lang", "zh-cn"),
                    ("jsVersion", "4.1"),
                    ("v", &rand::random_range(1..=1000).to_string()),
                ]),
            Route::Lgn6 | Route::Lgn6Dual => self
                .target(LGN6)
                .await?
                .request(Method::POST, LGN6, false)?
                .form(&form(route == Route::Lgn6Dual)),
            Route::LgnDual => {
                let target = self.target(LGN).await?;
                let lgn = match &target.base {
                    Some(base) => base.origin().ascii_serialization(),
                    None => format!(
                        "https://{}",
                        target.address.as_deref().unwrap_or("lgn.bjut.edu.cn")
                    ),
                };
                let first = self
                    .target(LGN6)
                    .await?
                    .request(Method::POST, &format!("{LGN6}V6?{lgn}"), false)?
                    .form(&form(true));
                let html = self
                    .login_response(first, "lgn 双栈登录第一步（lgn6）", c)
                    .await?;
                let v6ip = portal_v6ip(&html);
                if v6ip.is_empty() {
                    (self.log)(Level::Warn, "无法获得 IPv6 地址，IPv6 可能不可用".into());
                }
                target.request(Method::POST, LGN, false)?.form(&[
                    ("DDDDD", &*c.username),
                    ("upass", &*c.password),
                    ("0MKKey", "Login"),
                    ("v6ip", &v6ip),
                ])
            }
            Route::Auto => return Err("尚未选择认证入口".into()),
        };
        self.login_response(request, route.label(), c).await?;
        Ok(())
    }
}
impl Network {
    pub async fn send(request: RequestBuilder) -> Result<Response, String> {
        request
            .send()
            .await
            .and_then(Response::error_for_status)
            .map_err(http_error)
    }
    pub async fn traffic(&self, mode: AuthMode) -> Result<Traffic, String> {
        let portal = if mode == AuthMode::Lgn6Only {
            LGN6
        } else {
            LGN
        };
        let host = test_url(portal)?;
        let host = host.host_str().unwrap();
        let uri = format!(
            "https://{host}:802/eportal/portal/page/loadUserInfo?&program_index=79225954737327212323222f212e2723&page_index=755e577b7c4e27212323222f212e2320&user_account=&wlan_user_ip=&wlan_user_ipv6=&wlan_user_mac=262626262626262626262626&jsVersion=22384e&encrypt=1&v=8237&lang=zh"
        );
        let (_, response) = self.probe(&uri, TIMEOUT).await?;
        let text = response.text().await.map_err(http_error)?;
        parse_traffic(&text)
    }
}
// Portals sometimes echo form values or the GET query in a diagnostic response.
fn redact_credentials(body: &str, c: &Credentials) -> String {
    let mut patterns = Vec::new();
    for value in [&c.username, &c.password] {
        if value.is_empty() {
            continue;
        }
        patterns.push(value.to_string());
        let encoded: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
        patterns.push(encoded.replace('+', "%20"));
        patterns.push(encoded);
        let json = serde_json::Value::String(value.to_string()).to_string();
        patterns.push(json[1..json.len() - 1].to_owned());
        patterns.push(
            value
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\'', "&#39;"),
        );
    }
    patterns.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    patterns.dedup();
    patterns
        .iter()
        .fold(body.to_owned(), |s, pattern| s.replace(pattern, "***"))
}

fn select_routes(
    c: Connectivity,
    sushe: bool,
    wlgn: bool,
    lgn: bool,
    lgn6: bool,
) -> Result<Vec<Route>, String> {
    if c.online() {
        return Ok(vec![]);
    }
    if c.ipv4 == Some(true) {
        return if lgn6 {
            Ok(vec![Route::Lgn6])
        } else {
            Err("无法联络 lgn6 服务器".into())
        };
    }
    if wlgn {
        return Ok(if c.ipv6 {
            vec![Route::Wlgn]
        } else {
            vec![Route::Wlgn, Route::Lgn6]
        });
    }
    if sushe {
        return Ok(vec![Route::Sushe]);
    }
    if lgn {
        return Ok(vec![Route::LgnDual]);
    }
    Err("无法联络登录服务器".into())
}
fn portal_v6ip(html: &str) -> String {
    let selector = scraper::Selector::parse("input[name=v6ip]").unwrap();
    scraper::Html::parse_document(html)
        .select(&selector)
        .next()
        .and_then(|input| input.value().attr("value"))
        .unwrap_or_default()
        .to_owned()
}
fn parse_traffic(text: &str) -> Result<Traffic, String> {
    let text = text.trim().trim_end_matches(';').trim_end();
    let body = if text.starts_with('{') {
        text
    } else {
        text.split_once('(')
            .and_then(|(_, v)| v.strip_suffix(')'))
            .ok_or("流量接口返回格式异常")?
    };
    let json: serde_json::Value = serde_json::from_str(body).map_err(|_| "流量接口返回格式异常")?;
    let user = json
        .get("user_info")
        .and_then(|v| v.as_object())
        .ok_or("流量接口未返回用户信息")?;
    let field = |key| match user.get(key) {
        Some(serde_json::Value::String(s)) if !s.is_empty() => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => "Unknown".into(),
    };
    let total = match field("package_group_name").as_str() {
        "本科生默认套餐" => "30 GB",
        "本科生10元套餐" => "60 GB",
        "本科生20元套餐" => "120 GB",
        "本科生30元套餐" => "180 GB",
        "本科生60元套餐" => "400 GB",
        _ => "Unknown",
    };
    Ok(Traffic {
        used_traffic: field("use_flow"),
        balance: field("balance"),
        total_traffic: total.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[test]
    fn auto_route_matrix_preserves_priority_and_ipv6_repair() {
        let check = |v4, v6, s, w, l, l6| {
            select_routes(
                Connectivity {
                    ipv4: Some(v4),
                    ipv6: v6,
                },
                s,
                w,
                l,
                l6,
            )
        };
        assert_eq!(check(true, true, false, false, false, false), Ok(vec![]));
        assert_eq!(
            check(true, false, true, true, true, true),
            Ok(vec![Route::Lgn6])
        );
        assert!(check(true, false, true, true, true, false).is_err());
        assert_eq!(
            check(false, false, true, true, true, true),
            Ok(vec![Route::Wlgn, Route::Lgn6])
        );
        assert_eq!(
            check(false, true, true, true, true, true),
            Ok(vec![Route::Wlgn])
        );
        assert_eq!(
            check(false, false, true, false, true, false),
            Ok(vec![Route::Sushe])
        );
        assert_eq!(
            check(false, false, false, false, true, false),
            Ok(vec![Route::LgnDual])
        );
        assert!(check(false, false, false, false, false, false).is_err());
    }
    #[test]
    fn portal_payloads_handle_jsonp_and_zero_balance() {
        let traffic = parse_traffic(r#"dr1003({"user_info":{"package_group_name":"本科生10元套餐","balance":0,"use_flow":"1.5 GB"}});"#).unwrap();
        assert_eq!(
            traffic,
            Traffic {
                used_traffic: "1.5 GB".into(),
                balance: "0".into(),
                total_traffic: "60 GB".into()
            }
        );
        assert!(parse_traffic("jsonpReturn({});").is_err());
        assert_eq!(
            portal_v6ip("<input value='2001:db8::1' name=v6ip>"),
            "2001:db8::1"
        );
        assert!(portal_v6ip("<html></html>").is_empty());
    }
    #[tokio::test]
    async fn overrides_keep_http_host_and_tls_origin() {
        let mut s = Settings::default();
        s.address_groups.sushe = vec!["127.0.0.1".into()];
        s.address_groups.lgn = vec!["[::1]".into()];
        let net = Network::new(&s).unwrap();
        let http = net.groups[SUSHE][0]
            .request(Method::GET, "http://10.21.221.98:801/test", false)
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(http.url().host_str(), Some("127.0.0.1"));
        assert_eq!(http.headers().get("host").unwrap(), "10.21.221.98:801");
        let https = net.groups[LGN][0]
            .request(Method::GET, "https://lgn.bjut.edu.cn:802/test", false)
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(https.url().host_str(), Some("lgn.bjut.edu.cn"));
        let listener = TcpListener::bind("[::1]:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let url = format!("http://lgn.bjut.edu.cn:{port}/");
        let serve = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0; 1024];
            let n = stream.read(&mut buf).await.unwrap();
            assert!(
                String::from_utf8_lossy(&buf[..n])
                    .to_lowercase()
                    .contains(&format!("host: lgn.bjut.edu.cn:{port}"))
            );
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        };
        let (reached, ()) = tokio::time::timeout(TIMEOUT, async {
            tokio::join!(net.reachable(&url, TIMEOUT), serve)
        })
        .await
        .unwrap();
        assert!(reached);
    }

    #[tokio::test]
    async fn group_probes_concurrently_and_selects_again_each_round() {
        let v4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = v4.local_addr().unwrap().port();
        let v6 = TcpListener::bind(("::1", port)).await.unwrap();
        let mut s = Settings::default();
        s.address_groups.sushe = vec!["127.0.0.1".into(), "[::1]".into()];
        let net = Network::new(&s).unwrap();
        let uri = format!("http://10.21.221.98:{port}/probe");
        async fn receive(listener: &TcpListener) -> tokio::net::TcpStream {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0; 1024];
            let n = stream.read(&mut buf).await.unwrap();
            assert!(buf[..n].starts_with(b"GET /probe "));
            stream
        }
        for winner in [Some("[::1]"), Some("127.0.0.1"), None] {
            let serve = async {
                // Neither endpoint answers until both have received their GET.
                let (mut a, mut b) = tokio::join!(receive(&v4), receive(&v6));
                let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let error =
                    b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                match winner {
                    Some("[::1]") => b.write_all(ok).await.unwrap(),
                    Some(_) => {
                        b.write_all(error).await.unwrap();
                        a.write_all(ok).await.unwrap();
                    }
                    None => {
                        a.write_all(error).await.unwrap();
                        b.write_all(error).await.unwrap();
                    }
                }
                (a, b) // Keep the slow socket open until selection finishes.
            };
            let (selected, _sockets) = tokio::time::timeout(TIMEOUT, async {
                tokio::join!(net.probe(&uri, TIMEOUT), serve)
            })
            .await
            .unwrap();
            assert_eq!(
                selected
                    .ok()
                    .and_then(|(target, _)| target.address.as_deref()),
                winner
            );
        }
    }

    #[tokio::test]
    async fn selected_members_receive_their_own_login_protocol() {
        use tokio::io::{AsyncBufReadExt, BufReader};
        // Each mock checks the request line and the form/query required by its portal.
        async fn server(steps: &[(&str, &str, &str)]) -> (String, tokio::task::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/Check", listener.local_addr().unwrap());
            let steps: Vec<_> = steps
                .iter()
                .map(|&(line, fields, body)| (line.to_owned(), fields.to_owned(), body.to_owned()))
                .collect();
            let task = tokio::spawn(async move {
                for (line, field, reply) in steps {
                    let (socket, _) = listener.accept().await.unwrap();
                    let mut socket = BufReader::new(socket);
                    let mut request = String::new();
                    socket.read_line(&mut request).await.unwrap();
                    assert!(request.starts_with(&line), "{request}");
                    let mut len = 0;
                    loop {
                        let mut header = String::new();
                        socket.read_line(&mut header).await.unwrap();
                        if header == "\r\n" {
                            break;
                        }
                        if let Some(n) = header.to_lowercase().strip_prefix("content-length:") {
                            len = n.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0; len];
                    socket.read_exact(&mut body).await.unwrap();
                    request.push_str(std::str::from_utf8(&body).unwrap());
                    assert!(request.contains(&field), "{request}");
                    socket.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).as_bytes()).await.unwrap();
                }
            });
            (url, task)
        }

        let probe = ("GET /Check HTTP/1.1", "", "");
        let c = Credentials {
            username: "fixture".into(),
            password: "test pass&word".into(),
        };
        let mut s = Settings::default();
        let (sushe, a) = server(&[
            probe,
            (
                "GET /eportal/portal/login?",
                "user_account=fixture%40campus",
                "已登录 fixture user_password=test+pass%26word",
            ),
        ])
        .await;
        let (wlgn, b) = server(&[probe, ("GET /drcom/login?", "DDDDD=fixture", "")]).await;
        let (lgn, c_server) =
            server(&[probe, ("POST / HTTP/1.1", "v6ip=2001%3Adb8%3A%3A1", "")]).await;
        let redirect = format!("POST /V6?{} HTTP/1.1", lgn.trim_end_matches("/Check"));
        let (lgn6, d) = server(&[
            probe,
            ("POST / HTTP/1.1", "v46s=2", ""),
            probe,
            ("POST / HTTP/1.1", "v46s=0", ""),
            probe,
            (&redirect, "v46s=0", "<input name=v6ip value='2001:db8::1'>"),
        ])
        .await;
        s.address_groups.sushe = vec![sushe];
        s.address_groups.wlgn = vec![wlgn];
        s.address_groups.lgn = vec![lgn];
        s.address_groups.lgn6 = vec![lgn6];
        let net = Network::new(&s).unwrap();
        let messages = std::sync::Mutex::new(Vec::new());
        let report = |level, text| messages.lock().unwrap().push((level, text));
        for route in [
            Route::Sushe,
            Route::Wlgn,
            Route::Lgn6,
            Route::Lgn6Dual,
            Route::LgnDual,
        ] {
            net.login_attempt(&report)
                .authenticate(route, &c)
                .await
                .unwrap();
        }
        let messages = messages.into_inner().unwrap();
        let replies: Vec<_> = messages
            .iter()
            .filter(|(level, message)| *level == Level::Debug && message.contains("HTTP 200"))
            .map(|(_, message)| message.as_str())
            .collect();
        assert_eq!(replies.len(), 6);
        assert!(replies[0].contains("已登录 *** user_password=***"));
        assert!(replies[4].contains("lgn 双栈登录第一步（lgn6）"));
        assert!(replies[4].contains("name=v6ip"));
        assert!(replies[5].starts_with("lgn 双栈登录返回信息"));
        assert!(
            messages
                .iter()
                .any(|(_, message)| message.contains("选中地址 http://127.0.0.1:"))
        );
        for task in [a, b, c_server, d] {
            task.await.unwrap();
        }
    }

    #[tokio::test]
    async fn unreachable_groups_still_report_the_route_check() {
        let mut s = Settings::default();
        let g = &mut s.address_groups;
        for group in [&mut g.sushe, &mut g.wlgn, &mut g.lgn, &mut g.lgn6] {
            group.clear();
        }
        let net = Network::new(&s).unwrap();
        let messages = std::sync::Mutex::new(Vec::new());
        let report = |level, message| messages.lock().unwrap().push((level, message));
        let offline = Connectivity {
            ipv4: Some(false),
            ipv6: false,
        };
        assert!(
            net.login_attempt(&report)
                .routes(Route::Auto, s.auth_mode, offline)
                .await
                .is_err()
        );
        assert_eq!(
            messages.into_inner().unwrap(),
            [(
                Level::Debug,
                "入口可达性：sushe = false，wlgn = false，lgn = false，lgn6 = false".into()
            )]
        );
    }

    #[tokio::test]
    async fn redirect_is_offline_and_ipv6_only_skips_ipv4_probe() {
        let mut s = Settings {
            auth_mode: AuthMode::Lgn6Only,
            ..Settings::default()
        };
        s.address_groups.sushe = vec!["127.0.0.1".into()];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        s.ipv4_test_url = format!("http://10.21.221.98:{port}/forbidden");
        s.ipv6_test_url = format!("http://10.21.221.98:{port}/test");
        let server = tokio::spawn(async move {
            for status in ["302 Found", "200 OK"] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 2048];
                let n = stream.read(&mut request).await.unwrap();
                assert!(request[..n].starts_with(b"GET /test "));
                stream.write_all(format!("HTTP/1.1 {status}\r\nLocation: /forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            }
        });
        let net = Network::new(&s).unwrap();
        assert_eq!(
            net.connectivity(&s).await,
            Connectivity {
                ipv4: None,
                ipv6: false
            }
        );
        assert_eq!(
            net.connectivity(&s).await,
            Connectivity {
                ipv4: None,
                ipv6: true
            }
        );
        let online = Connectivity {
            ipv4: None,
            ipv6: true,
        };
        assert_eq!(
            net.login_attempt(&|_, _| {})
                .routes(Route::Sushe, s.auth_mode, online)
                .await
                .unwrap(),
            vec![Route::Lgn6]
        );
        assert!(
            net.login_attempt(&|_, _| {})
                .routes(Route::Auto, s.auth_mode, online)
                .await
                .unwrap()
                .is_empty()
        );
        server.await.unwrap();
    }
}
