//! A small blocking HTTPS client: the sync worker's API and Cloudflare's own API.

use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(40)))
        .user_agent(concat!("Octerm/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Turn a response into JSON, or into a readable error.
fn finish(resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(u16, Value), String> {
    let mut resp = resp.map_err(net_error)?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|_| Value::String(text.chars().take(300).collect()));
    Ok((status, v))
}

fn net_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "The server did not answer in time.".into(),
        ureq::Error::HostNotFound => "The server's name could not be found (no internet, or the address is wrong).".into(),
        ureq::Error::ConnectionFailed => "Could not connect to the server.".into(),
        e => e.to_string(),
    }
}

pub fn error_text(v: &Value) -> String {
    if let Some(s) = v.get("error").and_then(|e| e.as_str()) {
        return s.to_string();
    }
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    v.to_string()
}

/// The sync worker.
#[derive(Clone)]
pub struct Worker {
    pub base: String,
    pub token: String,
    pub epoch: i64,
    agent: ureq::Agent,
}

#[derive(Debug)]
pub enum ApiError {
    /// The device token was refused: this device was removed.
    Unauthorized(String),
    /// The sync server is no longer there (workers.dev answers 404 with its own page).
    Gone(String),
    Other(String),
}

impl ApiError {
    /// The server answered and said no (as opposed to not being reached, or the device token
    /// being unknown).
    pub fn refused(&self) -> bool {
        matches!(self, ApiError::Other(s) if s.ends_with(')') && s.contains("(HTTP "))
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Unauthorized(s) | ApiError::Gone(s) | ApiError::Other(s) => f.write_str(s),
        }
    }
}

impl From<String> for ApiError {
    fn from(s: String) -> Self {
        ApiError::Other(s)
    }
}

pub fn normalize_url(input: &str) -> String {
    let s = input.trim().trim_end_matches('/');
    if s.is_empty() {
        return String::new();
    }
    if s.contains("://") {
        return s.to_string();
    }
    if s.contains('.') || s.contains(':') {
        let local = s.starts_with("localhost") || s.starts_with("127.");
        return format!("{}://{}", if local { "http" } else { "https" }, s);
    }
    // A bare workers.dev subdomain.
    format!("https://{}.{}.workers.dev", super::WORKER_NAME, s)
}

impl Worker {
    pub fn new(base: &str, token: &str) -> Worker {
        Worker { base: normalize_url(base), token: token.to_string(), epoch: 1, agent: agent() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    fn check(&self, r: Result<(u16, Value), String>) -> Result<Value, ApiError> {
        let (status, v) = r?;
        match status {
            200..=299 => Ok(v),
            401 => Err(ApiError::Unauthorized(error_text(&v))),
            // Every answer of the sync worker is JSON; a 404 page is Cloudflare saying it is gone.
            404 if !v.is_object() => Err(ApiError::Gone("The sync server was deleted.".into())),
            _ => Err(ApiError::Other(format!("{} (HTTP {})", error_text(&v), status))),
        }
    }

    pub fn get(&self, path: &str) -> Result<Value, ApiError> {
        let mut req = self.agent.get(self.url(path)).header("x-octerm-epoch", self.epoch.to_string());
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        self.check(finish(req.call()))
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value, ApiError> {
        let mut req = self.agent.post(self.url(path)).header("x-octerm-epoch", self.epoch.to_string());
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        self.check(finish(req.send_json(body)))
    }

    pub fn delete(&self, path: &str) -> Result<Value, ApiError> {
        let mut req = self.agent.delete(self.url(path));
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        self.check(finish(req.call()))
    }

    /// True when the address answers as an Octerm sync server.
    pub fn ping(&self) -> Result<(), String> {
        let v = self.get("/v1/ping").map_err(|e| e.to_string())?;
        if v.get("app").and_then(|a| a.as_str()) == Some("octerm-sync") {
            Ok(())
        } else {
            Err("That address is not an Octerm sync server.".into())
        }
    }

    /// The protocol version the server runs (`VERSION` in the worker).
    pub fn version(&self) -> Result<i64, String> {
        let v = self.get("/v1/ping").map_err(|e| e.to_string())?;
        if v.get("app").and_then(|a| a.as_str()) != Some("octerm-sync") {
            return Err("That address is not an Octerm sync server.".into());
        }
        Ok(v.get("version").and_then(|x| x.as_i64()).unwrap_or(1))
    }
}

/// Cloudflare's REST API, with an API token.
pub struct Cloudflare {
    pub base: String,
    token: String,
    agent: ureq::Agent,
}

impl Cloudflare {
    pub fn new(token: &str) -> Cloudflare {
        Cloudflare { base: "https://api.cloudflare.com/client/v4".into(), token: token.trim().to_string(), agent: agent() }
    }

    fn done(&self, r: Result<(u16, Value), String>) -> Result<Value, String> {
        let (status, v) = r?;
        if v.get("success").and_then(|s| s.as_bool()) == Some(true) {
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
        let first = v.get("errors").and_then(|e| e.as_array()).and_then(|a| a.first()).cloned();
        let code = first.as_ref().and_then(|e| e.get("code")).and_then(|c| c.as_i64()).unwrap_or(0);
        let msg = first
            .as_ref()
            .map(|e| format!("{} (code {})", e.get("message").and_then(|m| m.as_str()).unwrap_or("error"), code))
            .unwrap_or_else(|| format!("HTTP {}: {}", status, error_text(&v)));
        // 6003/6111/9106: the token is malformed; 1000/10000: not valid or not allowed.
        let bad_token = matches!(code, 6003 | 6111 | 9106 | 1000 | 10000) || status == 401 || status == 403;
        Err(if bad_token {
            format!("Cloudflare refused the token. Check that you pasted all of it and that it has Workers Scripts: Edit and D1: Edit on your account. ({})", msg)
        } else {
            format!("Cloudflare: {}", msg)
        })
    }

    pub fn get(&self, path: &str) -> Result<Value, String> {
        self.done(finish(self.agent.get(format!("{}{}", self.base, path)).header("authorization", format!("Bearer {}", self.token)).call()))
    }

    pub fn delete(&self, path: &str) -> Result<Value, String> {
        self.done(finish(self.agent.delete(format!("{}{}", self.base, path)).header("authorization", format!("Bearer {}", self.token)).call()))
    }

    pub fn send(&self, method: &str, path: &str, body: &Value) -> Result<Value, String> {
        let url = format!("{}{}", self.base, path);
        let auth = format!("Bearer {}", self.token);
        let r = match method {
            "PUT" => self.agent.put(url).header("authorization", auth).send_json(body),
            "PATCH" => self.agent.patch(url).header("authorization", auth).send_json(body),
            _ => self.agent.post(url).header("authorization", auth).send_json(body),
        };
        self.done(finish(r))
    }

    /// PUT a multipart body (used to upload the worker script).
    pub fn put_multipart(&self, path: &str, parts: &[(&str, &str, &str, &[u8])]) -> Result<Value, String> {
        let boundary = format!("octerm-{}", super::crypto::sha256_hex(&super::crypto::random::<16>()));
        let mut body = Vec::new();
        for (name, filename, ctype, data) in parts {
            body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
            if filename.is_empty() {
                body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{}\"\r\n", name).as_bytes());
            } else {
                body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\n", name, filename).as_bytes());
            }
            body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", ctype).as_bytes());
            body.extend_from_slice(data);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
        let r = self
            .agent
            .put(format!("{}{}", self.base, path))
            .header("authorization", format!("Bearer {}", self.token))
            .header("content-type", format!("multipart/form-data; boundary={}", boundary))
            .send(&body[..]);
        self.done(finish(r))
    }
}
