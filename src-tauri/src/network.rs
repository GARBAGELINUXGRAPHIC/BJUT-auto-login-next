use crate::settings::{AuthMode, Level, Settings, bare_ip, test_url};
mod persistent;
#[path = "network/portal_http.rs"]
mod portal_http;
use futures_util::{StreamExt, stream::FuturesUnordered};
use hyper::body::Bytes;
use hyper_util::client::legacy::connect::dns::Name as HyperName;
pub(crate) use persistent::Probes;
use portal_http::{Encoding, Payload};
use reqwest::{
    Client, RequestBuilder, Response,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{net::lookup_host, sync::OnceCell};

async fn addresses(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    Ok(lookup_host((bare_ip(host), port)).await?.collect())
}

// Keep the portal hostname in TLS requests while connecting to this candidate.
#[derive(Clone)]
struct PortalResolver {
    ipv6: Option<bool>,
    mapping: Option<(String, String)>,
}
impl PortalResolver {
    fn lookup(&self, name: &str) -> Resolving {
        let host = self
            .mapping
            .as_ref()
            .filter(|(origin, _)| origin == name)
            .map_or(name, |(_, address)| address.as_str())
            .to_owned();
        let family = self.ipv6;
        Box::pin(async move {
            Ok(Box::new(
                addresses(&host, 0)
                    .await?
                    .into_iter()
                    .filter(move |a| family.is_none_or(|v| a.is_ipv6() == v)),
            ) as Addrs)
        })
    }
}
impl Resolve for PortalResolver {
    fn resolve(&self, name: Name) -> Resolving {
        self.lookup(name.as_str())
    }
}
impl tower_service::Service<HyperName> for PortalResolver {
    type Response = Addrs;
    type Error = Box<dyn std::error::Error + Send + Sync>;
    type Future = Resolving;
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, name: HyperName) -> Resolving {
        self.lookup(name.as_str())
    }
}

struct Target {
    base: Option<url::Url>,
    address: Option<String>,
    probe: Client,
    resolver: PortalResolver,
    login_client: OnceCell<portal_http::PortalClient>,
}

struct ProbeResponse<'a> {
    target: &'a Target,
    body: Bytes,
}

#[derive(Clone)]
pub struct Network {
    traffic_channel: Option<Arc<tokio::sync::Mutex<persistent::Channel>>>,
    client: Client,
    default: Arc<Target>,
    groups: Arc<HashMap<&'static str, Vec<Target>>>,
    mode: AuthMode,
}

pub struct LoginAttempt<'a> {
    net: &'a Network,
    log: &'a (dyn Fn(Level, String) + Sync),
    winners: HashMap<&'static str, OnceCell<&'a Target>>,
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
    pub fn for_manual_login(self) -> Self {
        // ECMAScript String.trim() also strips BOM and leaves U+0085 intact.
        let trim = |s: String| {
            s.trim_matches(|ch: char| ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace()))
                .to_owned()
        };
        Self {
            username: trim(self.username),
            password: trim(self.password),
        }
    }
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
        let resolver = PortalResolver {
            ipv6: None,
            mapping: mapping
                .filter(|_| base.is_none())
                .map(|(origin, addr)| (origin.to_owned(), addr.to_owned())),
        };
        let mut probe = Client::builder()
            .timeout(TIMEOUT)
            .redirect(Policy::none())
            .http1_title_case_headers();
        if resolver.mapping.is_some() {
            probe = probe.dns_resolver(Arc::new(resolver.clone()));
        }
        if mapping.is_some() {
            probe = probe.no_proxy();
        }
        Ok(Self {
            base,
            address,
            probe: probe.build().map_err(http_error)?,
            resolver,
            login_client: OnceCell::new(),
        })
    }

    fn destination(
        &self,
        uri: &str,
        use_member_path: bool,
    ) -> Result<(url::Url, Option<String>), String> {
        let mut url = test_url(uri)?;
        if let Some(base) = &self.base {
            let mut destination = base.clone();
            destination
                .set_port(base.port().or(url.port()))
                .map_err(|_| "端口无效")?;
            if !use_member_path || url.path() != "/" || url.query().is_some() {
                destination.set_path(url.path());
                destination.set_query(url.query());
            }
            url = destination;
        }
        // Bare overrides keep the portal's original HTTP Host and TLS name.
        let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
        let original = self
            .resolver
            .mapping
            .as_ref()
            .filter(|(origin, address)| {
                origin != address || url.host_str() != Some(origin.as_str())
            })
            .map(|_| host.to_owned());
        if original.is_some()
            && url.scheme() == "http"
            && url
                .host_str()
                .is_some_and(|h| bare_ip(h).parse::<IpAddr>().is_ok())
        {
            url.set_host(self.address.as_deref())
                .map_err(|_| "认证服务器地址无效")?;
        }
        Ok((url, original))
    }

    async fn probe(&self, uri: &str, timeout: Duration) -> Option<ProbeResponse<'_>> {
        let (url, original_host) = self.destination(uri, true).ok()?;
        let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
        let mut request = self
            .probe
            .get(url.clone())
            .header("Accept", portal_http::ACCEPT);
        if let Some(host) = &original_host {
            request = request.header("Host", host);
        }
        request = request
            .header("User-Agent", portal_http::USER_AGENT)
            .header("Accept-Encoding", portal_http::ACCEPT_ENCODING);
        if original_host.is_none() {
            request = request.header("Host", host);
        }
        let response = request
            .header("Connection", "close")
            .timeout(timeout)
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let body = portal_http::response_body(response).await.ok()?;
        Some(ProbeResponse { target: self, body })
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
            traffic_channel: (settings.monitor_mode == crate::settings::MonitorMode::HttpKeepAlive)
                .then(Default::default),
            default: Arc::new(Target::new(None)?),
            client: Client::builder()
                .timeout(TIMEOUT)
                .build()
                .map_err(http_error)?,
            groups: Arc::new(groups),
            mode: settings.auth_mode,
        })
    }

    pub fn login_attempt<'a>(
        &'a self,
        log: &'a (dyn Fn(Level, String) + Sync),
    ) -> LoginAttempt<'a> {
        LoginAttempt {
            net: self,
            log,
            winners: self
                .groups
                .keys()
                .map(|&portal| (portal, OnceCell::new()))
                .collect(),
        }
    }

    async fn probe(&self, uri: &str, timeout: Duration) -> Result<ProbeResponse<'_>, String> {
        let url = test_url(uri)?;
        let host = url.host_str().unwrap();
        let targets = portal(host)
            .and_then(|key| self.groups.get(key))
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(self.default.as_ref()));
        let mut pending: FuturesUnordered<_> = targets
            .iter()
            .map(|target| target.probe(uri, timeout))
            .collect();
        while let Some(result) = pending.next().await {
            if let Some(winner) = result {
                return Ok(winner);
            }
        }
        Err(format!("{host} 没有可用的目标地址"))
    }

    pub fn get(&self, uri: &str) -> Result<RequestBuilder, String> {
        Ok(self.client.get(test_url(uri)?))
    }

    pub async fn reachable(&self, url: &str, timeout: Duration) -> bool {
        self.probe(url, timeout).await.is_ok()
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
    async fn target(&self, portal: &'static str) -> Result<&'a Target, String> {
        self.winners[portal]
            .get_or_try_init(|| async {
                let target = self.net.probe(portal, TIMEOUT).await?.target;
                let member = match &target.base {
                    Some(base) => base.origin().ascii_serialization(),
                    None => target.address.as_deref().unwrap_or(portal).to_owned(),
                };
                (self.log)(Level::Debug, format!("认证入口 {portal} 选中地址 {member}"));
                Ok(target)
            })
            .await
            .copied()
    }

    pub async fn routes(
        &self,
        route: Route,
        connectivity: Connectivity,
    ) -> Result<Vec<Route>, String> {
        if self.net.mode == AuthMode::Lgn6Only {
            return Ok(if route == Route::Auto && connectivity.online() {
                vec![]
            } else {
                vec![Route::Lgn6]
            });
        }
        if route != Route::Auto {
            return Ok(vec![route]);
        }
        let (sushe, wlgn, lgn, lgn6) = tokio::join!(
            self.target(SUSHE),
            self.target(WLGN),
            self.target(LGN),
            self.target(LGN6)
        );
        let (sushe, wlgn, lgn, lgn6) = (sushe.is_ok(), wlgn.is_ok(), lgn.is_ok(), lgn6.is_ok());
        (self.log)(
            Level::Debug,
            format!("入口可达性：sushe = {sushe}，wlgn = {wlgn}，lgn = {lgn}，lgn6 = {lgn6}"),
        );
        select_routes(connectivity, sushe, wlgn, lgn, lgn6)
    }

    async fn login_response(
        &self,
        target: &Target,
        uri: &str,
        payload: Payload,
        stage: &str,
        c: &Credentials,
    ) -> Result<String, String> {
        let (status, body) = portal_http::send(target, uri, payload).await?;
        (self.log)(
            Level::Debug,
            format!(
                "{stage}返回信息（HTTP {status}）：{}",
                redact_credentials(&body, c)
            ),
        );
        if !status.is_success() {
            return Err(format!("认证服务器返回 HTTP {status}"));
        }
        Ok(body)
    }
    pub async fn authenticate(&self, route: Route, c: &Credentials) -> Result<(), String> {
        let form = |dual| {
            Payload::Form(Encoding::Qs.fields(&[
                ("DDDDD", c.username.as_str()),
                ("upass", c.password.as_str()),
                ("v46s", if dual { "0" } else { "2" }),
                ("0MKKey", ""),
            ]))
        };
        let (target, uri, payload) = match route {
            Route::Sushe => (
                self.target(SUSHE).await?,
                "http://10.21.221.98:801/eportal/portal/login",
                Payload::Query(Encoding::Qs.fields(&[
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
                ])),
            ),
            Route::Wlgn => (
                self.target(WLGN).await?,
                "http://10.21.251.3/drcom/login",
                Payload::Query(Encoding::AxiosParams.fields(&[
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
                ])),
            ),
            Route::Lgn6 | Route::Lgn6Dual => (
                self.target(LGN6).await?,
                LGN6,
                form(route == Route::Lgn6Dual),
            ),
            Route::LgnDual => {
                let (target, lgn6) = tokio::try_join!(self.target(LGN), self.target(LGN6))?;
                let lgn = match &target.base {
                    Some(base) => base.origin().ascii_serialization(),
                    None => format!(
                        "https://{}",
                        target.address.as_deref().unwrap_or("lgn.bjut.edu.cn")
                    ),
                };
                let html = self
                    .login_response(
                        lgn6,
                        &format!("{LGN6}V6?{lgn}"),
                        form(true),
                        "lgn 双栈登录第一步（lgn6）",
                        c,
                    )
                    .await?;
                let v6ip = portal_v6ip(&html);
                if v6ip.as_deref().unwrap_or_default().is_empty() {
                    (self.log)(Level::Warn, "无法获得 IPv6 地址，IPv6 可能不可用".into());
                }
                let mut fields = vec![
                    ("DDDDD", c.username.as_str()),
                    ("upass", c.password.as_str()),
                    ("0MKKey", "Login"),
                ];
                if let Some(ip) = v6ip.as_deref() {
                    fields.push(("v6ip", ip));
                }
                (target, LGN, Payload::Form(Encoding::Qs.fields(&fields)))
            }
            Route::Auto => return Err("尚未选择认证入口".into()),
        };
        self.login_response(target, uri, payload, route.label(), c)
            .await?;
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
        let body = if let Some(channel) = &self.traffic_channel {
            channel
                .lock()
                .await
                .request(self, &uri, None)
                .await
                .ok_or("流量查询没有可用的目标地址")?
        } else {
            self.probe(&uri, TIMEOUT).await?.body
        };
        parse_traffic(&String::from_utf8_lossy(&body))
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
        patterns.push(Encoding::Qs.value(value));
        patterns.push(Encoding::AxiosParams.value(value));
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
fn portal_v6ip(html: &str) -> Option<String> {
    let selector = scraper::Selector::parse("input[name=v6ip]").unwrap();
    scraper::Html::parse_document(html)
        .select(&selector)
        .next()
        .and_then(|input| input.value().attr("value"))
        .map(str::to_owned)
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
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::{TcpListener, TcpStream},
    };

    async fn expect_request(listener: &TcpListener, prefix: &str) -> TcpStream {
        let (stream, _) = listener.accept().await.unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.starts_with(prefix), "unexpected request: {line}");
        reader.into_inner()
    }

    #[test]
    fn manual_credentials_match_javascript_trim() {
        let typed = Credentials {
            username: "\u{feff} lab \n".into(),
            password: "\t A b+ \u{feff}".into(),
        };
        let manual = typed.clone().for_manual_login();
        assert_eq!(manual.username, "lab");
        assert_eq!(manual.password, "A b+");
        assert_ne!(manual.password, typed.password);
        assert_eq!(
            Credentials {
                username: "\u{85}".into(),
                password: "\u{feff} ".into()
            }
            .for_manual_login()
            .username,
            "\u{85}"
        );
    }

    #[tokio::test]
    async fn wlgn_login_connects_to_the_selected_member_with_the_portal_host() {
        let net = Network::new(&Settings::default()).unwrap();
        let uri = "http://10.21.251.3/drcom/login";
        for target in &net.groups[WLGN] {
            let (url, host) = target.destination(uri, false).unwrap();
            assert_eq!(url.host_str(), target.address.as_deref());
            assert_eq!(host.as_deref(), Some("10.21.251.3"));
        }
    }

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
            portal_v6ip("<input value='2001:db8::1' name=v6ip>").as_deref(),
            Some("2001:db8::1")
        );
        assert_eq!(portal_v6ip("<html></html>"), None);
        assert_eq!(portal_v6ip("<input name=v6ip>"), None);
        assert_eq!(
            portal_v6ip("<input name=v6ip value=''>").as_deref(),
            Some("")
        );
    }
    #[tokio::test]
    async fn overrides_keep_http_host_and_tls_origin() {
        let mut s = Settings::default();
        s.address_groups.sushe = vec!["127.0.0.1".into()];
        s.address_groups.lgn = vec!["[::1]".into()];
        let net = Network::new(&s).unwrap();
        let (http, host) = net.groups[SUSHE][0]
            .destination("http://10.21.221.98:801/test", false)
            .unwrap();
        assert_eq!(http.host_str(), Some("127.0.0.1"));
        assert_eq!(host.as_deref(), Some("10.21.221.98:801"));
        let (https, _) = net.groups[LGN][0]
            .destination("https://lgn.bjut.edu.cn:802/test", false)
            .unwrap();
        assert_eq!(https.host_str(), Some("lgn.bjut.edu.cn"));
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
        for winner in [Some("[::1]"), Some("127.0.0.1"), None] {
            let serve = async {
                // Neither endpoint answers until both have received their GET.
                let (mut a, mut b) = tokio::join!(
                    expect_request(&v4, "GET /probe "),
                    expect_request(&v6, "GET /probe ")
                );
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
                        b.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort")
                            .await
                            .unwrap();
                        b.shutdown().await.unwrap();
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
                    .and_then(|response| response.target.address.as_deref()),
                winner
            );
        }
    }

    #[tokio::test]
    async fn automatic_login_uses_the_first_complete_response_for_each_attempt() {
        let a = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let b = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut s = Settings::default();
        s.address_groups.sushe.clear();
        s.address_groups.wlgn.clear();
        s.address_groups.lgn.clear();
        s.address_groups.lgn6 = [&a, &b]
            .map(|listener| format!("http://{}/check", listener.local_addr().unwrap()))
            .to_vec();
        let net = Network::new(&s).unwrap();
        let partial = Connectivity {
            ipv4: Some(true),
            ipv6: false,
        };
        let credentials = Credentials {
            username: "fixture".into(),
            password: "fixture".into(),
        };
        for (slow, winner) in [(&a, &b), (&b, &a)] {
            let serve = async {
                let (mut pending, mut complete) = tokio::join!(
                    expect_request(slow, "GET /check HTTP/1.1"),
                    expect_request(winner, "GET /check HTTP/1.1")
                );
                pending
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\na")
                    .await
                    .unwrap();
                let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
                complete.write_all(ok).await.unwrap();
                let mut login = expect_request(winner, "POST / HTTP/1.1").await;
                login.write_all(ok).await.unwrap();
            };
            let login = async {
                let attempt = net.login_attempt(&|_, _| {});
                let routes = attempt.routes(Route::Auto, partial).await.unwrap();
                assert_eq!(routes, [Route::Lgn6]);
                attempt.authenticate(routes[0], &credentials).await.unwrap();
            };
            tokio::time::timeout(TIMEOUT, async { tokio::join!(serve, login) })
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn manual_login_probes_the_member_path_and_rejects_terminal_login_redirect() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut s = Settings::default();
        s.address_groups.sushe = vec![format!("http://{}/probe", listener.local_addr().unwrap())];
        let net = Network::new(&s).unwrap();
        let serve = async {
            let mut probe = expect_request(&listener, "GET /probe HTTP/1.1").await;
            probe
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
            let mut socket = expect_request(&listener, "GET /eportal/portal/login?").await;
            socket
                .write_all(b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        };
        let attempt = net.login_attempt(&|_, _| {});
        let credentials = Credentials {
            username: "fixture".into(),
            password: "fixture".into(),
        };
        let (result, ()) = tokio::time::timeout(TIMEOUT, async {
            tokio::join!(attempt.authenticate(Route::Sushe, &credentials), serve)
        })
        .await
        .unwrap();
        assert!(result.unwrap_err().contains("302"));
    }

    #[tokio::test]
    async fn selected_members_receive_their_own_login_protocol() {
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
                    let mut headers = String::new();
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
                        headers.push_str(&header);
                    }
                    assert!(headers.contains("Accept: application/json, text/plain, */*\r\n"));
                    assert!(headers.contains("User-Agent: axios/1.13.6\r\n"));
                    assert!(headers.contains("Accept-Encoding: gzip, compress, deflate, br\r\n"));
                    assert!(headers.contains("Connection: close\r\n"));
                    assert_eq!(
                        headers.contains("Content-Type: application/x-www-form-urlencoded\r\n"),
                        request.starts_with("POST ")
                    );
                    let mut body = vec![0; len];
                    socket.read_exact(&mut body).await.unwrap();
                    request.push_str(std::str::from_utf8(&body).unwrap());
                    assert!(request.contains(&field), "{request}");
                    socket.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).as_bytes()).await.unwrap();
                }
            });
            (url, task)
        }

        let c = Credentials {
            username: "fixture".into(),
            password: "test pass&~*'中".into(),
        };
        let mut s = Settings::default();
        let probe = ("GET /Check HTTP/1.1", "", "");
        let (sushe, a) = server(&[
            probe,
            (
                "GET /eportal/portal/login?",
                "user_account=fixture%40campus&user_password=test%20pass%26~%2A%27%E4%B8%AD&",
                "已登录 fixture user_password=test%20pass%26~%2A%27%E4%B8%AD",
            ),
        ])
        .await;
        let (wlgn, b) = server(&[
            probe,
            (
                "GET /drcom/login?",
                "DDDDD=fixture&upass=test+pass%26~*'%E4%B8%AD&",
                "",
            ),
        ])
        .await;
        let (lgn, c_server) =
            server(&[probe, ("POST / HTTP/1.1", "v6ip=2001%3Adb8%3A%3A1", "")]).await;
        let redirect = format!("POST /V6?{} HTTP/1.1", lgn.trim_end_matches("/Check"));
        let (lgn6, d) = server(&[
            probe,
            (
                "POST / HTTP/1.1",
                "DDDDD=fixture&upass=test%20pass%26~%2A%27%E4%B8%AD&v46s=2&0MKKey=",
                "",
            ),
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
                .routes(Route::Auto, offline)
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
                .routes(Route::Sushe, online)
                .await
                .unwrap(),
            vec![Route::Lgn6]
        );
        assert!(
            net.login_attempt(&|_, _| {})
                .routes(Route::Auto, online)
                .await
                .unwrap()
                .is_empty()
        );
        server.await.unwrap();
    }
}
