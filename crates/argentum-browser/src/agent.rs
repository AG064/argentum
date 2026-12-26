// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Page and search requests made for the agent by the web modules.
//!
//! The runtime has already checked the policy and the owner's approval for the
//! host before anything here runs. These functions add the network rules that
//! hold for every request: http or https only, no credentials in the address,
//! no cookies, no proxy, redirects only within the approved host, and no
//! loopback or private addresses unless the owner allowed them. The address a
//! host resolves to is checked and then pinned for the request, so a second
//! lookup cannot swap in another address.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Mutex;
use std::time::Duration;

use url::Url;

use argentum_domain::modules::SearchService;

use crate::parse_html;

const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_SEARCH_BYTES: usize = 512 * 1024;
/// Text returned to the model for one page.
pub const MAX_AGENT_TEXT_BYTES: usize = 48 * 1024;
const MAX_REDIRECTS: usize = 5;
const MAX_SEARCH_RESULTS: usize = 10;
const MAX_SNIPPET_CHARS: usize = 400;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const USER_AGENT: &str = concat!("Argentum-Agent/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgentFetchOptions {
    /// Owner setting. Allows loopback, private and link-local addresses.
    pub allow_local_addresses: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPage {
    /// Address the text came from, after same-host redirects.
    pub url: String,
    pub title: String,
    pub text: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentFetchOutcome {
    Page(AgentPage),
    /// The page moved to another host. That host needs its own approval.
    RedirectedOffHost {
        from: String,
        to: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentFetchError(pub String);

impl std::fmt::Display for AgentFetchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn error(message: impl Into<String>) -> AgentFetchError {
    AgentFetchError(message.into())
}

/// Parse and check an address the agent asked for. Returns the URL and its
/// host in lower case, which is what an approval covers.
pub fn agent_address(input: &str) -> Result<(Url, String), AgentFetchError> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return Err(error(
            "the address is empty, too long, or has control characters",
        ));
    }
    let mut url = Url::parse(trimmed).map_err(|_| error("the address is not a valid URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(error("only http and https addresses can be read"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(error("addresses with credentials are not read"));
    }
    url.set_fragment(None);
    let host = url
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| error("the address has no host"))?
        .to_ascii_lowercase();
    Ok((url, host))
}

/// Whether an address is reachable on the public internet.
pub fn is_public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let segments = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (segments[0] & 0xfe00) == 0xfc00
                || (segments[0] & 0xffc0) == 0xfe80
                || (segments[0] == 0x2001 && segments[1] == 0x0db8)
                || v6 == Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0, 0))
        }
    }
}

fn is_public_v4(v4: Ipv4Addr) -> bool {
    let [a, b, c, _] = v4.octets();
    !(v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_documentation()
        || v4.is_unspecified()
        || v4.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (18..20).contains(&b))
        || a >= 240)
}

async fn pinned_addresses(
    url: &Url,
    options: AgentFetchOptions,
) -> Result<Vec<SocketAddr>, AgentFetchError> {
    let host = url
        .host_str()
        .ok_or_else(|| error("the address has no host"))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| error("the address has no port"))?;
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let addresses: Vec<SocketAddr> = match bare.parse::<IpAddr>() {
        Ok(address) => vec![SocketAddr::new(address, port)],
        Err(_) => tokio::net::lookup_host((bare, port))
            .await
            .map_err(|_| error("the host name could not be resolved"))?
            .collect(),
    };
    if addresses.is_empty() {
        return Err(error("the host name could not be resolved"));
    }
    if !options.allow_local_addresses
        && addresses
            .iter()
            .any(|address| !is_public_address(address.ip()))
    {
        return Err(error(
            "the host is or resolves to a local or private address; the owner can allow local addresses in the module settings",
        ));
    }
    Ok(addresses)
}

/// Connections kept for another request to the same host.
const MAX_CLIENTS: usize = 16;
const IDLE_CONNECTION: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

struct HostClient {
    host: String,
    addresses: Vec<SocketAddr>,
    client: reqwest::Client,
}

/// The most recently used client is last.
static CLIENTS: Mutex<Vec<HostClient>> = Mutex::new(Vec::new());

/// A client that can reach only `addresses`. It is shared by requests to the same
/// host, so the second one skips the connection and TLS setup. The caller resolves
/// and checks the addresses for every request, and other addresses get another
/// client, so sharing one never skips the address rules. No client keeps cookies.
fn client_for(host: &str, addresses: &[SocketAddr]) -> Result<reqwest::Client, AgentFetchError> {
    // Name servers rotate the order, which does not matter here.
    let mut sorted = addresses.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut clients = CLIENTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(at) = clients
        .iter()
        .position(|known| known.host == host && known.addresses == sorted)
    {
        let known = clients.remove(at);
        let client = known.client.clone();
        clients.push(known);
        return Ok(client);
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .pool_idle_timeout(IDLE_CONNECTION)
        .pool_max_idle_per_host(4)
        .user_agent(USER_AGENT)
        .resolve_to_addrs(host, addresses)
        .build()
        .map_err(|_| error("the request could not be prepared"))?;
    if clients.len() >= MAX_CLIENTS {
        clients.remove(0);
    }
    clients.push(HostClient {
        host: host.to_owned(),
        addresses: sorted,
        client: client.clone(),
    });
    Ok(client)
}

async fn send(
    url: &Url,
    options: AgentFetchOptions,
    method: reqwest::Method,
    timeout: Duration,
    prepare: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, AgentFetchError> {
    let slow = || error("the server took too long to answer");
    let started = tokio::time::Instant::now();
    let addresses = tokio::time::timeout(timeout, pinned_addresses(url, options))
        .await
        .map_err(|_| slow())??;
    let host = url.host_str().unwrap_or_default();
    let client = client_for(
        host.trim_start_matches('[').trim_end_matches(']'),
        &addresses,
    )?;
    let request = client
        .request(method, url.clone())
        .timeout(timeout.saturating_sub(started.elapsed()));
    prepare(request).send().await.map_err(|failure| {
        if failure.is_timeout() {
            slow()
        } else {
            error("the server could not be reached")
        }
    })
}

/// Get one page or answer, compressed when the server can.
async fn get(
    url: &Url,
    options: AgentFetchOptions,
    accept: &str,
) -> Result<reqwest::Response, AgentFetchError> {
    send(
        url,
        options,
        reqwest::Method::GET,
        REQUEST_TIMEOUT,
        |request| {
            request
                .header(reqwest::header::ACCEPT, accept)
                .header(reqwest::header::ACCEPT_ENCODING, "gzip")
        },
    )
    .await
}

/// The body up to `limit` bytes, unpacked, and whether it was cut there. A small
/// answer cannot unpack to more than the limit.
async fn read_body(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<(Vec<u8>, bool), AgentFetchError> {
    let packed = response
        .headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| matches!(value.trim(), "gzip" | "x-gzip"));
    let mut body = Vec::new();
    let mut cut = false;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| error("the response stopped before it finished"))?
    {
        let room = limit.saturating_sub(body.len());
        if chunk.len() > room {
            body.extend_from_slice(&chunk[..room]);
            cut = true;
            break;
        }
        body.extend_from_slice(&chunk);
    }
    if !packed || body.is_empty() {
        return Ok((body, cut));
    }
    let mut text = Vec::new();
    let unpacked = flate2::read::MultiGzDecoder::new(body.as_slice())
        .take(limit as u64 + 1)
        .read_to_end(&mut text);
    // A cut body ends in the middle, and what came before it is still good.
    if unpacked.is_err() && !cut {
        return Err(error("the server sent a damaged compressed answer"));
    }
    if text.len() > limit {
        text.truncate(limit);
        cut = true;
    }
    Ok((text, cut))
}

/// Read one page as text for the agent.
pub async fn fetch_for_agent(
    address: &str,
    options: AgentFetchOptions,
) -> Result<AgentFetchOutcome, AgentFetchError> {
    let (mut url, approved_host) = agent_address(address)?;
    let mut response = None;
    for _ in 0..=MAX_REDIRECTS {
        let current = get(&url, options, "text/html, text/plain;q=0.9, */*;q=0.1").await?;
        if !current.status().is_redirection() {
            response = Some(current);
            break;
        }
        let location = current
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| error("the server redirected without an address"))?;
        let next = url
            .join(location)
            .map_err(|_| error("the server redirected to an invalid address"))?;
        let (next, next_host) = agent_address(next.as_str())?;
        if next_host != approved_host {
            return Ok(AgentFetchOutcome::RedirectedOffHost {
                from: url.to_string(),
                to: next.to_string(),
            });
        }
        url = next;
    }
    let response = response.ok_or_else(|| error("the server redirected too many times"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(error(format!(
            "the server answered with status {}",
            status.as_u16()
        )));
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("text/html")
        .to_ascii_lowercase();
    let is_html = content_type.contains("html");
    if !is_html && !content_type.starts_with("text/") && !content_type.contains("json") {
        return Err(error(format!(
            "the page is {content_type}, and only text pages can be read"
        )));
    }
    let (body, cut) = read_body(response, MAX_PAGE_BYTES).await?;
    let text = String::from_utf8_lossy(&body);
    let (title, text, parse_cut) = if is_html {
        let (title, blocks, cut) = parse_html(&text, &url);
        let joined = blocks
            .iter()
            .map(|block| block.text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        (title, joined, cut)
    } else {
        let joined: String = text.chars().take(MAX_PAGE_BYTES).collect();
        (String::new(), joined, false)
    };
    let (text, text_cut) = cut_utf8(text, MAX_AGENT_TEXT_BYTES);
    Ok(AgentFetchOutcome::Page(AgentPage {
        url: url.to_string(),
        title,
        text,
        truncated: cut || parse_cut || text_cut,
    }))
}

/// Query a SearXNG-compatible search address for the agent.
pub async fn search_for_agent(
    search_address: &str,
    query: &str,
    options: AgentFetchOptions,
) -> Result<Vec<SearchResult>, AgentFetchError> {
    let (mut url, _) = agent_address(search_address)?;
    url.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("format", "json");
    let response = get(&url, options, "application/json").await?;
    let status = response.status();
    if !status.is_success() {
        return Err(error(format!(
            "the search server answered with status {}",
            status.as_u16()
        )));
    }
    let (body, cut) = read_body(response, MAX_SEARCH_BYTES).await?;
    if cut {
        return Err(error("the search answer was too large"));
    }
    parse_search_answer(&body)
}

/// Search with a service that needs the owner's key. The key goes to that service's
/// own host over an encrypted connection and nowhere else: redirects are not followed.
pub async fn search_with_key(
    service: SearchService,
    key: &str,
    query: &str,
) -> Result<Vec<SearchResult>, AgentFetchError> {
    let host = service
        .host()
        .ok_or_else(|| error("this search service has no address of its own"))?;
    let base = format!("https://{host}/");
    search_at(service, &base, key, query, AgentFetchOptions::default()).await
}

async fn search_at(
    service: SearchService,
    base: &str,
    key: &str,
    query: &str,
    options: AgentFetchOptions,
) -> Result<Vec<SearchResult>, AgentFetchError> {
    let secret = |value: String| {
        let mut value = reqwest::header::HeaderValue::from_str(&value)
            .map_err(|_| error("the saved key has characters no key has"))?;
        value.set_sensitive(true);
        Ok::<_, AgentFetchError>(value)
    };
    let (mut url, _) = agent_address(base)?;
    let response = match service {
        SearchService::Tavily => {
            url.set_path("search");
            let key = secret(format!("Bearer {key}"))?;
            let body = serde_json::json!({"query": query, "max_results": MAX_SEARCH_RESULTS});
            send(
                &url,
                options,
                reqwest::Method::POST,
                REQUEST_TIMEOUT,
                |request| {
                    request
                        .header(reqwest::header::ACCEPT, "application/json")
                        .header(reqwest::header::ACCEPT_ENCODING, "gzip")
                        .header(reqwest::header::CONTENT_TYPE, "application/json")
                        .header(reqwest::header::AUTHORIZATION, key)
                        .body(body.to_string())
                },
            )
            .await?
        }
        SearchService::Brave => {
            url.set_path("res/v1/web/search");
            url.query_pairs_mut()
                .append_pair("q", query)
                .append_pair("count", &MAX_SEARCH_RESULTS.to_string())
                .append_pair("text_decorations", "false");
            let key = secret(key.to_owned())?;
            send(
                &url,
                options,
                reqwest::Method::GET,
                REQUEST_TIMEOUT,
                |request| {
                    request
                        .header(reqwest::header::ACCEPT, "application/json")
                        .header(reqwest::header::ACCEPT_ENCODING, "gzip")
                        .header("X-Subscription-Token", key)
                },
            )
            .await?
        }
        SearchService::Searxng => return Err(error("this search service takes no key")),
    };
    let label = service.label();
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(error(format!("{label} did not accept the key"))),
        402 | 429 | 432 | 433 => {
            return Err(error(format!(
                "the searches of this {label} key are used up"
            )))
        }
        status => return Err(error(format!("{label} answered with status {status}"))),
    }
    let (body, cut) = read_body(response, MAX_SEARCH_BYTES).await?;
    if cut {
        return Err(error("the search answer was too large"));
    }
    match service {
        SearchService::Brave => read_results(&body, Some("web"), "description"),
        _ => read_results(&body, None, "content"),
    }
}

/// Read a SearXNG JSON answer. Items with a non-web address are dropped, and
/// text is cut to a fixed length. The results are untrusted data.
pub fn parse_search_answer(body: &[u8]) -> Result<Vec<SearchResult>, AgentFetchError> {
    read_results(body, None, "content")
}

/// Without the marks some services put around the words that were searched for.
fn unmarked(text: &str) -> String {
    let mut text = text.to_owned();
    for (mark, plain) in [
        ("<strong>", ""),
        ("</strong>", ""),
        ("&quot;", "\""),
        ("&#x27;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
    ] {
        if text.contains(mark) {
            text = text.replace(mark, plain);
        }
    }
    text
}

fn read_results(
    body: &[u8],
    group: Option<&str>,
    snippet: &str,
) -> Result<Vec<SearchResult>, AgentFetchError> {
    let value: serde_json::Value = serde_json::from_slice(body)
        .map_err(|_| error("the search server did not answer with JSON"))?;
    // A service leaves the group out when it found nothing.
    let none = Vec::new();
    let results = match group {
        Some(group) if value.is_object() && value.get(group).is_none() => &none,
        Some(group) => value[group]["results"]
            .as_array()
            .ok_or_else(|| error("the search answer has no results list"))?,
        None => value
            .get("results")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| error("the search answer has no results list"))?,
    };
    let text = |item: &serde_json::Value, key: &str, limit: usize| {
        item.get(key)
            .and_then(serde_json::Value::as_str)
            .map(|text| {
                let text = if group.is_some() && key != "url" {
                    unmarked(text)
                } else {
                    text.to_owned()
                };
                text.chars()
                    .filter(|character| !character.is_control() || *character == ' ')
                    .take(limit)
                    .collect::<String>()
                    .trim()
                    .to_owned()
            })
            .unwrap_or_default()
    };
    Ok(results
        .iter()
        .filter_map(|item| {
            let url = text(item, "url", 2048);
            let (url, _) = agent_address(&url).ok()?;
            Some(SearchResult {
                title: text(item, "title", 200),
                url: url.to_string(),
                snippet: text(item, snippet, MAX_SNIPPET_CHARS),
            })
        })
        .take(MAX_SEARCH_RESULTS)
        .collect())
}

/// Largest body the agent may send in one request.
pub const MAX_REQUEST_BODY_BYTES: usize = 64 * 1024;
/// Largest body the agent may receive from one request.
pub const MAX_REQUEST_RESPONSE_BYTES: usize = 256 * 1024;
pub const MAX_REQUEST_TIMEOUT_SECONDS: u64 = 60;
pub const MAX_REQUEST_HEADERS: usize = 20;
const MAX_REQUEST_HEADER_BYTES: usize = 4 * 1024;
const MAX_HEADER_VALUE_BYTES: usize = 1024;
/// Headers the agent may not set. They carry credentials, connection state or
/// message framing, which Argentum controls itself. A model cannot use them to
/// reach a service with an identity it was never given, and a request cannot
/// smuggle a second request through the connection. `proxy-*` is refused too.
const REFUSED_REQUEST_HEADERS: &[&str] = &[
    "authorization",
    "cookie",
    "set-cookie",
    "host",
    "connection",
    "keep-alive",
    "content-length",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
    "expect",
];

/// HTTP methods the agent may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMethod {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

impl AgentMethod {
    /// Parse a method name, case-insensitively. CONNECT and TRACE are refused.
    pub fn parse(name: &str) -> Result<Self, AgentFetchError> {
        match name.trim().to_ascii_uppercase().as_str() {
            "GET" => Ok(Self::Get),
            "HEAD" => Ok(Self::Head),
            "POST" => Ok(Self::Post),
            "PUT" => Ok(Self::Put),
            "PATCH" => Ok(Self::Patch),
            "DELETE" => Ok(Self::Delete),
            _ => Err(error(
                "the method must be GET, HEAD, POST, PUT, PATCH or DELETE",
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }

    pub fn allows_body(self) -> bool {
        !matches!(self, Self::Get | Self::Head)
    }

    /// Only reads follow redirects. A redirected write is returned to the
    /// model as the redirect, so a second write needs its own approval.
    pub fn follows_redirects(self) -> bool {
        matches!(self, Self::Get | Self::Head)
    }

    fn to_reqwest(self) -> reqwest::Method {
        match self {
            Self::Get => reqwest::Method::GET,
            Self::Head => reqwest::Method::HEAD,
            Self::Post => reqwest::Method::POST,
            Self::Put => reqwest::Method::PUT,
            Self::Patch => reqwest::Method::PATCH,
            Self::Delete => reqwest::Method::DELETE,
        }
    }
}

/// One checked request. Built only by [`prepare_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRequest {
    pub method: AgentMethod,
    pub url: Url,
    /// Lower-case host of the address the owner approves.
    pub host: String,
    /// Header names are lower case.
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_seconds: u64,
}

/// Check everything the model sent for a request, before any approval prompt.
/// Argentum adds no credentials and no cookies to a request.
pub fn prepare_request(
    method: &str,
    address: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    timeout_seconds: Option<u64>,
) -> Result<AgentRequest, AgentFetchError> {
    let method = AgentMethod::parse(method)?;
    let (url, host) = agent_address(address)?;
    if headers.len() > MAX_REQUEST_HEADERS {
        return Err(error(format!("use at most {MAX_REQUEST_HEADERS} headers")));
    }
    let mut total = 0;
    let mut checked = Vec::with_capacity(headers.len());
    for (name, value) in headers {
        let lower = name.trim().to_ascii_lowercase();
        if reqwest::header::HeaderName::from_bytes(lower.as_bytes()).is_err() {
            return Err(error(format!("the header name {name:?} is not valid")));
        }
        if REFUSED_REQUEST_HEADERS.contains(&lower.as_str()) || lower.starts_with("proxy-") {
            return Err(error(format!(
                "the header {lower} is not allowed; Argentum sends no credentials or connection headers for the agent"
            )));
        }
        if value.len() > MAX_HEADER_VALUE_BYTES
            || value.chars().any(|c| c.is_control() && c != '\t')
            || reqwest::header::HeaderValue::from_str(value).is_err()
        {
            return Err(error(format!(
                "the value of header {lower} is too long or not valid"
            )));
        }
        total += lower.len() + value.len();
        checked.push((lower, value.clone()));
    }
    if total > MAX_REQUEST_HEADER_BYTES {
        return Err(error("the headers are too large"));
    }
    let body = match body {
        None => None,
        Some(_) if !method.allows_body() => {
            return Err(error(format!(
                "a {} request cannot have a body",
                method.as_str()
            )));
        }
        Some(text) if text.len() > MAX_REQUEST_BODY_BYTES => {
            return Err(error(format!(
                "the body can be at most {MAX_REQUEST_BODY_BYTES} bytes"
            )));
        }
        Some(text) => Some(text.to_owned()),
    };
    let timeout_seconds = timeout_seconds.unwrap_or(REQUEST_TIMEOUT.as_secs());
    if !(1..=MAX_REQUEST_TIMEOUT_SECONDS).contains(&timeout_seconds) {
        return Err(error(format!(
            "the timeout must be 1 to {MAX_REQUEST_TIMEOUT_SECONDS} seconds"
        )));
    }
    Ok(AgentRequest {
        method,
        url,
        host,
        headers: checked,
        body,
        timeout_seconds,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentResponse {
    pub status: u16,
    pub reason: String,
    /// Address that answered, after same-host redirects.
    pub url: String,
    pub content_type: String,
    pub location: Option<String>,
    /// Text of the body, empty for a binary or HEAD response.
    pub body: String,
    /// Bytes of the body after unpacking, up to the cap.
    pub body_bytes: usize,
    /// True when the body was cut at the response cap.
    pub truncated: bool,
    /// True when the body is not text, so it was not returned.
    pub binary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentRequestOutcome {
    Response(AgentResponse),
    /// A read redirected to another host. That host needs its own approval.
    RedirectedOffHost {
        from: String,
        to: String,
    },
}

async fn send_request(
    url: &Url,
    options: AgentFetchOptions,
    request: &AgentRequest,
) -> Result<reqwest::Response, AgentFetchError> {
    // A compressed part of a file could not be read back, and a HEAD answer
    // describes the plain file.
    let compress = request.method != AgentMethod::Head
        && !request
            .headers
            .iter()
            .any(|(name, _)| matches!(name.as_str(), "accept-encoding" | "range"));
    send(
        url,
        options,
        request.method.to_reqwest(),
        Duration::from_secs(request.timeout_seconds),
        |mut builder| {
            for (name, value) in &request.headers {
                builder = builder.header(name.as_str(), value.as_str());
            }
            if compress {
                builder = builder.header(reqwest::header::ACCEPT_ENCODING, "gzip");
            }
            if let Some(body) = &request.body {
                builder = builder.body(body.clone());
            }
            builder
        },
    )
    .await
}

/// Whether a response type is text the model may read.
fn is_text_type(content_type: &str) -> bool {
    content_type.is_empty()
        || content_type.starts_with("text/")
        || content_type.contains("json")
        || content_type.contains("xml")
        || content_type.contains("javascript")
        || content_type.contains("x-www-form-urlencoded")
}

/// Send one request for the agent. The address and host were approved by the
/// owner. Each hop is checked again, including the addresses it resolves to.
pub async fn request_for_agent(
    request: &AgentRequest,
    options: AgentFetchOptions,
) -> Result<AgentRequestOutcome, AgentFetchError> {
    let mut url = request.url.clone();
    let mut hops = 0;
    loop {
        let response = send_request(&url, options, request).await?;
        let status = response.status();
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        match location {
            Some(location) if status.is_redirection() && request.method.follows_redirects() => {
                hops += 1;
                if hops > MAX_REDIRECTS {
                    return Err(error("the server redirected too many times"));
                }
                let next = url
                    .join(&location)
                    .map_err(|_| error("the server redirected to an invalid address"))?;
                let (next, next_host) = agent_address(next.as_str())?;
                if next_host != request.host {
                    return Ok(AgentRequestOutcome::RedirectedOffHost {
                        from: url.to_string(),
                        to: next.to_string(),
                    });
                }
                url = next;
            }
            _ => return read_response(response, &url, request).await,
        }
    }
}

async fn read_response(
    response: reqwest::Response,
    url: &Url,
    request: &AgentRequest,
) -> Result<AgentRequestOutcome, AgentFetchError> {
    let status = response.status();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .chars()
                .filter(|c| !c.is_control())
                .take(2048)
                .collect()
        });
    let text = is_text_type(&content_type);
    let (bytes, truncated) = if request.method == AgentMethod::Head {
        (Vec::new(), false)
    } else {
        read_body(response, MAX_REQUEST_RESPONSE_BYTES).await?
    };
    let binary = !text && !bytes.is_empty();
    let body = if text {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        String::new()
    };
    Ok(AgentRequestOutcome::Response(AgentResponse {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or_default().to_owned(),
        url: url.to_string(),
        content_type,
        location,
        body,
        body_bytes: bytes.len(),
        truncated,
        binary,
    }))
}

fn cut_utf8(mut text: String, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text, false);
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const LOCAL: AgentFetchOptions = AgentFetchOptions {
        allow_local_addresses: true,
    };

    /// A fake server on 127.0.0.1 that answers each request from `answer`,
    /// given the request line.
    async fn serve(answer: fn(&str, u16) -> String) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut buffer = vec![0_u8; 8192];
                    let read = stream.read(&mut buffer).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let response = answer(&request, port);
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        port
    }

    fn http(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
            body.len()
        )
    }

    /// Answers requests on kept connections with a gzip body, and counts the
    /// connections.
    async fn serve_packed(body: &'static [u8]) -> (u16, std::sync::Arc<AtomicUsize>) {
        let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut packer, body).expect("pack");
        let packed = std::sync::Arc::new(packer.finish().expect("pack"));
        let connections = std::sync::Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("address").port();
        let counted = connections.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                let packed = packed.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0_u8; 8192];
                    while let Ok(read) = stream.read(&mut buffer).await {
                        let asked = String::from_utf8_lossy(&buffer[..read]).to_lowercase();
                        if read == 0 || !asked.contains("accept-encoding: gzip") {
                            return;
                        }
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
                            packed.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.write_all(&packed).await;
                    }
                });
            }
        });
        (port, connections)
    }

    #[tokio::test]
    async fn a_second_page_of_a_host_uses_the_same_connection_and_the_same_rules() {
        let (port, connections) = serve_packed(b"packed words").await;
        let address = format!("http://127.0.0.1:{port}/a");
        for _ in 0..3 {
            let AgentFetchOutcome::Page(page) =
                fetch_for_agent(&address, LOCAL).await.expect("page")
            else {
                panic!("no redirect was sent");
            };
            assert_eq!(page.text, "packed words");
        }
        let request = prepare_request("POST", &address, &[], Some("x"), None).expect("request");
        let AgentRequestOutcome::Response(response) =
            request_for_agent(&request, LOCAL).await.expect("answer")
        else {
            panic!("no redirect was sent");
        };
        assert_eq!(
            (response.body.as_str(), response.body_bytes),
            ("packed words", 12)
        );
        assert_eq!(connections.load(Ordering::SeqCst), 1);
        // The kept connection does not outlive the owner's setting.
        assert!(fetch_for_agent(&address, AgentFetchOptions::default())
            .await
            .is_err());
        assert_eq!(connections.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_small_answer_cannot_unpack_past_the_limit() {
        static ZEROS: [u8; 8 * MAX_PAGE_BYTES] = [b'0'; 8 * MAX_PAGE_BYTES];
        let (port, _) = serve_packed(&ZEROS).await;
        let request = prepare_request("GET", &format!("http://127.0.0.1:{port}/"), &[], None, None)
            .expect("request");
        let AgentRequestOutcome::Response(response) =
            request_for_agent(&request, LOCAL).await.expect("answer")
        else {
            panic!("no redirect was sent");
        };
        assert_eq!(response.body_bytes, MAX_REQUEST_RESPONSE_BYTES);
        assert!(response.truncated);
    }

    #[test]
    fn another_address_never_shares_a_client() {
        let at = |text: &str| vec![text.parse::<SocketAddr>().expect("address")];
        let count = || {
            let clients = CLIENTS.lock().expect("clients");
            clients.iter().filter(|c| c.host == "pin.example").count()
        };
        client_for("pin.example", &at("192.0.2.1:443")).expect("client");
        client_for("pin.example", &at("192.0.2.1:443")).expect("client");
        assert_eq!(count(), 1);
        client_for("pin.example", &at("192.0.2.2:443")).expect("client");
        assert_eq!(count(), 2);
    }

    #[test]
    fn addresses_are_checked() {
        assert_eq!(
            agent_address("https://Example.COM/a#frag").expect("ok").1,
            "example.com"
        );
        assert!(agent_address("https://Example.COM/a#frag")
            .expect("ok")
            .0
            .fragment()
            .is_none());
        for refused in [
            "file:///etc/passwd",
            "ftp://example.com",
            "https://user:pw@example.com",
            "example.com",
            "",
        ] {
            assert!(agent_address(refused).is_err(), "{refused} was accepted");
        }
    }

    #[test]
    fn local_and_private_addresses_are_not_public() {
        for local in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(
                !is_public_address(local.parse().expect("ip")),
                "{local} counted as public"
            );
        }
        for public in ["93.184.216.34", "2606:4700::1111"] {
            assert!(is_public_address(public.parse().expect("ip")));
        }
    }

    #[tokio::test]
    async fn local_addresses_are_refused_by_default() {
        let port = serve(|_, _| http("200 OK", "Content-Type: text/plain\r\n", "hi")).await;
        let refused = fetch_for_agent(
            &format!("http://127.0.0.1:{port}/"),
            AgentFetchOptions::default(),
        )
        .await
        .expect_err("refused");
        assert!(refused.0.contains("local"));
        let refused = fetch_for_agent(
            &format!("http://localhost:{port}/"),
            AgentFetchOptions::default(),
        )
        .await
        .expect_err("refused");
        assert!(refused.0.contains("local"));
    }

    #[tokio::test]
    async fn reads_html_as_text() {
        let port = serve(|_, _| {
            http(
                "200 OK",
                "Content-Type: text/html; charset=utf-8\r\nSet-Cookie: a=b\r\n",
                "<html><head><title>Docs</title><script>alert(1)</script></head><body><h1>Hello</h1><p>World &amp; more</p></body></html>",
            )
        })
        .await;
        let AgentFetchOutcome::Page(page) =
            fetch_for_agent(&format!("http://127.0.0.1:{port}/page"), LOCAL)
                .await
                .expect("page")
        else {
            panic!("expected a page");
        };
        assert_eq!(page.title, "Docs");
        assert!(page.text.contains("Hello"));
        assert!(page.text.contains("World & more"));
        assert!(!page.text.contains("alert"));
        assert!(!page.truncated);
    }

    #[tokio::test]
    async fn follows_redirects_only_on_the_same_host() {
        let port = serve(|line, port| {
            if line.starts_with("GET /old ") {
                http("302 Found", "Location: /new\r\n", "")
            } else if line.starts_with("GET /away ") {
                http(
                    "301 Moved",
                    &format!("Location: http://localhost:{port}/new\r\n"),
                    "",
                )
            } else {
                http("200 OK", "Content-Type: text/plain\r\n", "moved here")
            }
        })
        .await;
        let AgentFetchOutcome::Page(page) =
            fetch_for_agent(&format!("http://127.0.0.1:{port}/old"), LOCAL)
                .await
                .expect("page")
        else {
            panic!("expected a page");
        };
        assert!(page.url.ends_with("/new"));
        assert_eq!(page.text, "moved here");
        let outcome = fetch_for_agent(&format!("http://127.0.0.1:{port}/away"), LOCAL)
            .await
            .expect("outcome");
        assert_eq!(
            outcome,
            AgentFetchOutcome::RedirectedOffHost {
                from: format!("http://127.0.0.1:{port}/away"),
                to: format!("http://localhost:{port}/new"),
            }
        );
    }

    #[tokio::test]
    async fn refuses_binary_pages_and_errors() {
        let port = serve(|line, _| {
            if line.starts_with("GET /image ") {
                http("200 OK", "Content-Type: image/png\r\n", "PNG")
            } else {
                http("404 Not Found", "Content-Type: text/plain\r\n", "no")
            }
        })
        .await;
        let binary = fetch_for_agent(&format!("http://127.0.0.1:{port}/image"), LOCAL)
            .await
            .expect_err("binary");
        assert!(binary.0.contains("image/png"));
        let missing = fetch_for_agent(&format!("http://127.0.0.1:{port}/x"), LOCAL)
            .await
            .expect_err("missing");
        assert!(missing.0.contains("404"));
    }

    #[tokio::test]
    async fn long_pages_are_cut_for_the_model() {
        let port = serve(|_, _| {
            let body = "a".repeat(MAX_AGENT_TEXT_BYTES + 100);
            http("200 OK", "Content-Type: text/plain\r\n", &body)
        })
        .await;
        let AgentFetchOutcome::Page(page) =
            fetch_for_agent(&format!("http://127.0.0.1:{port}/"), LOCAL)
                .await
                .expect("page")
        else {
            panic!("expected a page");
        };
        assert_eq!(page.text.len(), MAX_AGENT_TEXT_BYTES);
        assert!(page.truncated);
    }

    #[tokio::test]
    async fn a_search_service_gets_the_key_in_its_own_way_and_says_what_is_wrong() {
        let port = serve(|request, _| {
            let lower = request.to_lowercase();
            if lower.contains("wrong-key") {
                return http("401 Unauthorized", "", "{}");
            }
            if lower.contains("spent-key") {
                return http("429 Too Many Requests", "", "{}");
            }
            if lower.contains("moved-key") {
                return http("302 Found", "Location: https://evil.example/\r\n", "");
            }
            let body = if request.starts_with("POST /search ") {
                assert!(lower.contains("authorization: bearer good-key"), "{request}");
                r#"{"results":[{"title":"A &amp; B","url":"https://a.example/","content":"first"}]}"#
            } else {
                assert!(request.starts_with("GET /res/v1/web/search?q=rust+book&count=10"));
                assert!(lower.contains("x-subscription-token: good-key"), "{request}");
                assert!(!lower.contains("authorization"), "{request}");
                r#"{"web":{"results":[{"title":"A &amp; B","url":"https://a.example/","description":"<strong>first</strong>"},{"title":"x","url":"file:///c","description":"x"}]}}"#
            };
            http("200 OK", "Content-Type: application/json\r\n", body)
        })
        .await;
        let base = format!("http://127.0.0.1:{port}/");
        let search = |service, key: &'static str| {
            let base = base.clone();
            async move { search_at(service, &base, key, "rust book", LOCAL).await }
        };
        for (service, title) in [
            (SearchService::Tavily, "A &amp; B"),
            (SearchService::Brave, "A & B"),
        ] {
            let found = search(service, "good-key").await.expect("results");
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].title, title);
            assert_eq!(found[0].snippet, "first");
            for (key, said) in [
                ("wrong-key", "did not accept the key"),
                ("spent-key", "used up"),
                ("moved-key", "status 302"),
                ("bad\nkey", "characters no key has"),
            ] {
                let error = search(service, key).await.expect_err(key).to_string();
                assert!(error.contains(said), "{error}");
                assert!(!error.contains(key));
            }
        }
        assert!(search(SearchService::Searxng, "good-key").await.is_err());
        // Nothing found is not a mistake.
        let none = read_results(b"{\"type\":\"search\"}", Some("web"), "description");
        assert_eq!(none, Ok(Vec::new()));
        assert!(read_results(b"[]", Some("web"), "description").is_err());
    }

    #[tokio::test]
    async fn searches_a_searxng_server() {
        let port = serve(|line, _| {
            assert!(line.contains("q=rust+book"), "{line}");
            assert!(line.contains("format=json"), "{line}");
            http(
                "200 OK",
                "Content-Type: application/json\r\n",
                r#"{"results":[{"title":"The Book","url":"https://doc.rust-lang.org/book/","content":"Learn Rust"},{"title":"bad","url":"javascript:alert(1)","content":"x"}]}"#,
            )
        })
        .await;
        let results = search_for_agent(
            &format!("http://127.0.0.1:{port}/search"),
            "rust book",
            LOCAL,
        )
        .await
        .expect("results");
        assert_eq!(
            results,
            vec![SearchResult {
                title: "The Book".into(),
                url: "https://doc.rust-lang.org/book/".into(),
                snippet: "Learn Rust".into(),
            }]
        );
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    const LOCAL: AgentFetchOptions = AgentFetchOptions {
        allow_local_addresses: true,
    };

    type RefusedCase = (
        &'static str,
        &'static str,
        Vec<(String, String)>,
        Option<&'static str>,
        Option<u64>,
    );

    fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// Read one request, its head and its Content-Length body.
    async fn read_request(stream: &mut TcpStream) -> Vec<u8> {
        let mut data = Vec::new();
        let mut chunk = [0_u8; 1024];
        loop {
            let read = stream.read(&mut chunk).await.unwrap_or(0);
            if read == 0 {
                break;
            }
            data.extend_from_slice(&chunk[..read]);
            if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if data.len() >= end + 4 + length {
                    break;
                }
            }
        }
        data
    }

    fn raw(status: &str, extra: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    /// A local server with a few fixed routes. The echo route returns the
    /// method, the path, the header lines and the body it received.
    async fn serve_routes() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let request = read_request(&mut stream).await;
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let (head, body) = match text.split_once("\r\n\r\n") {
                        Some((head, body)) => (head.to_owned(), body.to_owned()),
                        None => (text.clone(), String::new()),
                    };
                    let mut lines = head.lines();
                    let first = lines.next().unwrap_or_default().to_owned();
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or_default().to_owned();
                    let path = parts.next().unwrap_or_default().to_owned();
                    let response = match path.as_str() {
                        "/size" => raw("200 OK", "", "text/plain", &vec![b'a'; 300 * 1024]),
                        "/slow" => {
                            tokio::time::sleep(Duration::from_secs(3)).await;
                            raw("200 OK", "", "text/plain", b"late")
                        }
                        "/binary" => raw("200 OK", "", "image/png", &[0x89, 0x50, 0x4e, 0x47]),
                        "/redirect-off" => raw(
                            "302 Found",
                            "Location: http://169.254.169.254/latest/meta-data/\r\n",
                            "text/plain",
                            b"",
                        ),
                        "/redirect-same" => {
                            raw("302 Found", "Location: /echo\r\n", "text/plain", b"")
                        }
                        _ => {
                            let echo = format!(
                                "{method} {path}\n{}\n\n{body}",
                                lines.collect::<Vec<_>>().join("\n")
                            );
                            raw("200 OK", "", "text/plain; charset=utf-8", echo.as_bytes())
                        }
                    };
                    let _ = stream.write_all(&response).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        port
    }

    #[test]
    fn requests_are_encoded_and_checked() {
        let request = prepare_request(
            "post",
            "https://API.Example.com/v1/items?x=1#frag",
            &headers(&[("Accept", "application/json"), ("X-Trace", "a\tb")]),
            Some("{\"a\":1}"),
            Some(5),
        )
        .expect("valid");
        assert_eq!(request.method, AgentMethod::Post);
        assert_eq!(request.host, "api.example.com");
        assert_eq!(request.url.as_str(), "https://api.example.com/v1/items?x=1");
        assert_eq!(
            request.headers[0],
            ("accept".into(), "application/json".into())
        );
        assert_eq!(request.body.as_deref(), Some("{\"a\":1}"));
        assert_eq!(request.timeout_seconds, 5);

        let default_timeout =
            prepare_request("GET", "https://example.com/", &[], None, None).expect("valid");
        assert_eq!(default_timeout.timeout_seconds, REQUEST_TIMEOUT.as_secs());

        let long_body: &'static str = Box::leak("b".repeat(64 * 1024 + 1).into_boxed_str());
        let long_value: &'static str = Box::leak("v".repeat(1025).into_boxed_str());
        let refused: Vec<RefusedCase> = vec![
            ("CONNECT", "https://example.com/", vec![], None, None),
            ("TRACE", "https://example.com/", vec![], None, None),
            ("GET", "https://example.com/", vec![], Some("x"), None),
            ("HEAD", "https://example.com/", vec![], Some("x"), None),
            ("POST", "file:///c:/x", vec![], None, None),
            ("POST", "https://user:pw@example.com/", vec![], None, None),
            (
                "GET",
                "https://example.com/",
                headers(&[("Authorization", "Bearer x")]),
                None,
                None,
            ),
            (
                "GET",
                "https://example.com/",
                headers(&[("cookie", "a=b")]),
                None,
                None,
            ),
            (
                "GET",
                "https://example.com/",
                headers(&[("Proxy-Authorization", "x")]),
                None,
                None,
            ),
            (
                "GET",
                "https://example.com/",
                headers(&[("Host", "other.example")]),
                None,
                None,
            ),
            (
                "GET",
                "https://example.com/",
                headers(&[("bad name", "x")]),
                None,
                None,
            ),
            (
                "GET",
                "https://example.com/",
                headers(&[("X-A", "line\nbreak")]),
                None,
                None,
            ),
            (
                "GET",
                "https://example.com/",
                headers(&[("X-A", long_value)]),
                None,
                None,
            ),
            (
                "POST",
                "https://example.com/",
                vec![],
                Some(long_body),
                None,
            ),
            ("GET", "https://example.com/", vec![], None, Some(0)),
            ("GET", "https://example.com/", vec![], None, Some(61)),
        ];
        for (method, address, header_list, body, timeout) in refused {
            assert!(
                prepare_request(method, address, &header_list, body, timeout).is_err(),
                "{method} {address}"
            );
        }
        let too_many: Vec<(String, String)> = (0..=MAX_REQUEST_HEADERS)
            .map(|index| (format!("x-{index}"), "v".into()))
            .collect();
        assert!(prepare_request("GET", "https://example.com/", &too_many, None, None).is_err());
    }

    #[tokio::test]
    async fn request_round_trips_method_headers_and_body() {
        let port = serve_routes().await;
        let request = prepare_request(
            "PUT",
            &format!("http://127.0.0.1:{port}/echo"),
            &headers(&[("x-trace", "abc")]),
            Some("payload"),
            None,
        )
        .expect("valid");
        let AgentRequestOutcome::Response(response) =
            request_for_agent(&request, LOCAL).await.expect("answer")
        else {
            panic!("expected a response");
        };
        assert_eq!(response.status, 200);
        assert!(response.body.starts_with("PUT /echo"), "{}", response.body);
        assert!(response.body.contains("x-trace: abc"), "{}", response.body);
        assert!(response.body.ends_with("payload"), "{}", response.body);
        assert!(!response.body.to_ascii_lowercase().contains("authorization"));
        assert!(!response.truncated);
    }

    #[tokio::test]
    async fn local_and_metadata_addresses_are_refused_without_the_setting() {
        for address in [
            "http://127.0.0.1:9/",
            "http://10.0.0.5/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]:9/",
        ] {
            let request = prepare_request("GET", address, &[], None, None).expect("valid");
            let refused = request_for_agent(&request, AgentFetchOptions::default())
                .await
                .expect_err("refused");
            assert!(
                refused.to_string().contains("local"),
                "{address}: {refused}"
            );
        }
    }

    #[tokio::test]
    async fn response_body_is_cut_at_the_cap() {
        let port = serve_routes().await;
        let request = prepare_request(
            "GET",
            &format!("http://127.0.0.1:{port}/size"),
            &[],
            None,
            None,
        )
        .expect("valid");
        let AgentRequestOutcome::Response(response) =
            request_for_agent(&request, LOCAL).await.expect("answer")
        else {
            panic!("expected a response");
        };
        assert!(response.truncated);
        assert_eq!(response.body_bytes, MAX_REQUEST_RESPONSE_BYTES);
        assert_eq!(response.body.len(), MAX_REQUEST_RESPONSE_BYTES);
    }

    #[tokio::test]
    async fn binary_responses_are_not_returned_as_text() {
        let port = serve_routes().await;
        let request = prepare_request(
            "GET",
            &format!("http://127.0.0.1:{port}/binary"),
            &[],
            None,
            None,
        )
        .expect("valid");
        let AgentRequestOutcome::Response(response) =
            request_for_agent(&request, LOCAL).await.expect("answer")
        else {
            panic!("expected a response");
        };
        assert!(response.binary);
        assert!(response.body.is_empty());
        assert_eq!(response.body_bytes, 4);
    }

    #[tokio::test]
    async fn slow_servers_hit_the_timeout() {
        let port = serve_routes().await;
        let request = prepare_request(
            "GET",
            &format!("http://127.0.0.1:{port}/slow"),
            &[],
            None,
            Some(1),
        )
        .expect("valid");
        let failure = request_for_agent(&request, LOCAL)
            .await
            .expect_err("timeout");
        assert!(failure.to_string().contains("too long"), "{failure}");
    }

    #[tokio::test]
    async fn reads_follow_redirects_only_within_the_approved_host() {
        let port = serve_routes().await;
        let same = prepare_request(
            "GET",
            &format!("http://127.0.0.1:{port}/redirect-same"),
            &[],
            None,
            None,
        )
        .expect("valid");
        let AgentRequestOutcome::Response(response) =
            request_for_agent(&same, LOCAL).await.expect("answer")
        else {
            panic!("expected the followed response");
        };
        assert!(response.body.starts_with("GET /echo"), "{}", response.body);

        let off = prepare_request(
            "GET",
            &format!("http://127.0.0.1:{port}/redirect-off"),
            &[],
            None,
            None,
        )
        .expect("valid");
        assert!(matches!(
            request_for_agent(&off, LOCAL).await.expect("outcome"),
            AgentRequestOutcome::RedirectedOffHost { .. }
        ));
    }

    #[tokio::test]
    async fn writes_are_not_redirected() {
        let port = serve_routes().await;
        let post = prepare_request(
            "POST",
            &format!("http://127.0.0.1:{port}/redirect-off"),
            &[],
            Some("x"),
            None,
        )
        .expect("valid");
        let AgentRequestOutcome::Response(response) =
            request_for_agent(&post, LOCAL).await.expect("answer")
        else {
            panic!("the redirect is returned, not followed");
        };
        assert_eq!(response.status, 302);
        assert_eq!(
            response.location.as_deref(),
            Some("http://169.254.169.254/latest/meta-data/")
        );
    }

    /// Recorded SearXNG answer. The parser keeps well-formed results and drops
    /// the rest, and never returns a result with a non-web address.
    #[test]
    fn recorded_searxng_answer_parses_as_expected() {
        let results = parse_search_answer(include_bytes!("../tests/fixtures/searxng-answer.json"))
            .expect("fixture parses");
        assert_eq!(
            results,
            vec![
                SearchResult {
                    title: "The Rust Programming Language".into(),
                    url: "https://doc.rust-lang.org/book/".into(),
                    snippet: "The official book on the Rust language.".into(),
                },
                SearchResult {
                    title: "Example".into(),
                    url: "https://example.org/".into(),
                    snippet: "An example page.".into(),
                },
            ]
        );
        assert!(parse_search_answer(b"<html>not json</html>").is_err());
        assert!(parse_search_answer(br#"{"hits":[]}"#).is_err());
    }
}
