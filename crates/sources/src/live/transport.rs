use super::*;
use reqwest::{blocking::Client, redirect::Policy};
use std::{io::Read, time::Duration};
#[derive(Default)]
pub struct Request {
    pub url: String,
    pub token: String,
    pub rpc: Option<Json>,
    pub session: Option<String>,
    /// How the reply is wanted, as a `Prefer` header says it.
    pub prefer: Option<&'static str>,
    pub public: bool,
}
#[derive(Default)]
pub struct Response {
    pub status: u16,
    pub bytes: Vec<u8>,
    pub session: Option<String>,
    pub content_type: String,
}
pub const AUTH: &str = "Sign-in expired or access denied. Sign in again with read access.";
impl Response {
    pub fn check(&self) -> Result<(), String> {
        match self.status {
            200..=299 => Ok(()),
            401 | 403 => Err(AUTH.into()),
            429 => Err("Request limit reached. Wait before syncing again.".into()),
            _ => Err(format!(
                "Connector returned HTTP {}. Check the account and try again.",
                self.status
            )),
        }
    }
    pub fn json(&self) -> Result<Json, String> {
        self.check()?;
        serde_json::from_slice(&self.bytes)
            .map_err(|_| "Unexpected connector response. Check the address.".into())
    }
}
pub trait Transport {
    fn send(&self, r: Request) -> Result<Response, String>;
}
pub struct Http;
fn client() -> reqwest::blocking::ClientBuilder {
    Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(45))
}
impl Transport for Http {
    fn send(&self, r: Request) -> Result<Response, String> {
        // Reuse the connection pool for paginated provider reads. Every
        // public link needs a fresh pool pinned to its validated resolution.
        static API: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
        let unavailable = |_| "Cannot open the HTTPS client.".to_owned();
        let http = if r.public {
            let url = link::public_url(&r.url)?;
            let addrs = url
                .socket_addrs(|| None)
                .map_err(|_| "Link host did not resolve.")?;
            if addrs.is_empty() || addrs.iter().any(|a| !link::public_ip(a.ip())) {
                return Err("Use a public link.".into());
            }
            client()
                .resolve_to_addrs(url.host_str().unwrap(), &addrs)
                .build()
                .map_err(unavailable)?
        } else {
            API.get_or_init(|| client().build().map_err(unavailable))
                .clone()?
        };
        let mut req = if let Some(body) = r.rpc {
            http.post(&r.url)
                .json(&body)
                .header("Accept", "application/json, text/event-stream")
                .header("MCP-Protocol-Version", "2025-06-18")
        } else {
            http.get(&r.url)
        };
        if let Some(session) = r.session {
            req = req.header("Mcp-Session-Id", session);
        }
        if let Some(prefer) = r.prefer {
            req = req.header("Prefer", prefer);
        }
        if !r.token.is_empty() {
            req = req.bearer_auth(r.token);
        }
        let reply = req
            .send()
            .map_err(|_| "Connection failed. Check the address and try again.")?;
        let header = |name: &str| {
            reply
                .headers()
                .get(name)
                .and_then(|x| x.to_str().ok())
                .map(String::from)
        };
        let mut response = Response {
            status: reply.status().as_u16(),
            session: header("mcp-session-id"),
            content_type: header("content-type").unwrap_or_default(),
            ..Default::default()
        };
        const MAX: u64 = 16 << 20;
        reply
            .take(MAX + 1)
            .read_to_end(&mut response.bytes)
            .map_err(|_| "Incomplete connector reply.")?;
        if response.bytes.len() as u64 > MAX {
            return Err("Connector response exceeded 16 MiB.".into());
        }
        Ok(response)
    }
}
