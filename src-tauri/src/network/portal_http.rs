//! HTTP/1.1 authentication requests. Axios appends its wlgn query after URL parsing:
//! a literal apostrophe survives on the wire. Passing it through url::Url would encode it.
use super::{PortalResolver, TIMEOUT, Target, http_error};
use http_body_util::Full;
use hyper::{Method, Request, StatusCode, Uri, body::Bytes, header};
use hyper_rustls::HttpsConnector;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::io::Read;

pub(super) const ACCEPT: &str = "application/json, text/plain, */*";
pub(super) const USER_AGENT: &str = "axios/1.13.6";
pub(super) const ACCEPT_ENCODING: &str = "gzip, compress, deflate, br";

const QS: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
const AXIOS: &AsciiSet = &QS
    .remove(b'!')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'*')
    .remove(b':')
    .remove(b'$')
    .remove(b',');

#[derive(Clone, Copy)]
pub(super) enum Encoding {
    Qs,
    AxiosParams,
}

impl Encoding {
    pub(super) fn value(self, input: &str) -> String {
        match self {
            Self::Qs => utf8_percent_encode(input, QS).to_string(),
            Self::AxiosParams => utf8_percent_encode(input, AXIOS)
                .to_string()
                .replace("%20", "+"),
        }
    }

    pub(super) fn fields(self, fields: &[(&str, &str)]) -> String {
        fields
            .iter()
            .map(|(key, value)| format!("{}={}", self.value(key), self.value(value)))
            .collect::<Vec<_>>()
            .join("&")
    }
}

pub(super) enum Payload {
    Query(String),
    Form(String),
}

pub(super) type PortalClient = Client<HttpsConnector<HttpConnector<PortalResolver>>, Full<Bytes>>;

pub(super) fn connector(
    resolver: PortalResolver,
) -> Result<HttpsConnector<HttpConnector<PortalResolver>>, String> {
    let mut http = HttpConnector::new_with_resolver(resolver);
    http.enforce_http(false);
    let https = hyper_rustls::HttpsConnectorBuilder::new()
        .with_native_roots()
        .map_err(|e| e.to_string())?
        .https_or_http()
        .enable_http1()
        .wrap_connector(http);
    Ok(https)
}

pub(super) fn client(resolver: PortalResolver) -> Result<PortalClient, String> {
    let https = connector(resolver)?;
    Ok(Client::builder(TokioExecutor::new())
        .http1_title_case_headers(true)
        .build(https))
}

pub(super) async fn send(
    target: &Target,
    uri: &str,
    payload: Payload,
) -> Result<(StatusCode, String), String> {
    let (mut url, mut original_host) = target.destination(uri, false)?;
    url.set_fragment(None);
    let (uri, mut form) = match payload {
        Payload::Query(q) => (format!("{url}?{q}"), None),
        Payload::Form(body) => (url.to_string(), Some(Bytes::from(body))),
    };
    let mut uri = uri.parse::<Uri>().map_err(|_| "认证请求地址无效")?;
    let client = target
        .login_client
        .get_or_try_init(|| async { client(target.resolver.clone()) })
        .await?;
    // follow-redirects (Axios' Node transport) permits up to 21 redirects.
    tokio::time::timeout(TIMEOUT, async {
        for _ in 0..=21 {
            let method = if form.is_some() {
                Method::POST
            } else {
                Method::GET
            };
            let mut req = Request::builder()
                .method(method)
                .uri(&uri)
                .header(header::ACCEPT, ACCEPT);
            if form.is_some() {
                req = req.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
            }
            if let Some(host) = &original_host {
                req = req.header(header::HOST, host);
            }
            req = req.header(header::USER_AGENT, USER_AGENT);
            if let Some(body) = &form {
                req = req.header(header::CONTENT_LENGTH, body.len());
            }
            req = req.header(header::ACCEPT_ENCODING, ACCEPT_ENCODING);
            if original_host.is_none() {
                req = req.header(
                    header::HOST,
                    uri.authority().ok_or("认证请求缺少主机")?.as_str(),
                );
            }
            let req = req
                .header(header::CONNECTION, "close")
                .body(Full::new(form.clone().unwrap_or_default()))
                .map_err(|e| e.to_string())?;
            let response = client.request(req).await.map_err(|e| e.to_string())?;
            let status = response.status();
            if status.is_redirection()
                && let Some(location) = response
                    .headers()
                    .get(header::LOCATION)
                    .filter(|v| !v.is_empty())
            {
                let location = location.to_str().map_err(|_| "认证重定向地址无效")?;
                // follow-redirects resolves relative locations against the outgoing Host.
                let mut base = uri.clone().into_parts();
                if let Some(host) = original_host.take() {
                    base.authority = Some(host.parse().map_err(|_| "认证主机无效")?);
                }
                let base = Uri::from_parts(base).map_err(|_| "认证请求地址无效")?;
                let mut next = url::Url::parse(&base.to_string())
                    .and_then(|base| base.join(location))
                    .map_err(|_| "认证重定向地址无效")?;
                next.set_fragment(None);
                uri = next.as_str().parse().map_err(|_| "认证重定向地址无效")?;
                if matches!(status.as_u16(), 301..=303) {
                    form = None;
                }
                continue;
            }
            let bytes =
                response_body(reqwest::Response::from(response.map(reqwest::Body::wrap))).await?;
            let text =
                String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes));
            return Ok((status, text.into_owned()));
        }
        Err("认证重定向次数过多".into())
    })
    .await
    .map_err(|_| "认证请求超时")?
}

pub(super) async fn response_body(response: reqwest::Response) -> Result<Bytes, String> {
    let encoding = response
        .headers()
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let empty = response.status() == StatusCode::NO_CONTENT;
    let bytes = response.bytes().await.map_err(http_error)?;
    if empty || bytes.is_empty() {
        return Ok(bytes);
    }
    let mut decoded = Vec::new();
    let body = bytes.as_ref();
    match encoding.as_str() {
        "br" => brotli::Decompressor::new(body, 4096).read_to_end(&mut decoded),
        "gzip" | "x-gzip" | "compress" | "x-compress" | "deflate" => {
            if body.starts_with(&[0x1f, 0x8b]) {
                flate2::read::MultiGzDecoder::new(body).read_to_end(&mut decoded)
            } else if encoding == "deflate" && body[0] != 0x78 {
                flate2::read::DeflateDecoder::new(body).read_to_end(&mut decoded)
            } else {
                flate2::read::ZlibDecoder::new(body).read_to_end(&mut decoded)
            }
        }
        _ => return Ok(bytes),
    }
    .map_err(|e| format!("解压认证服务器响应失败：{e}"))?;
    Ok(decoded.into())
}
