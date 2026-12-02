// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! The seller-side signing proxy (docs/plans/verified-serving.md, 5.1).
//!
//! It sits on loopback between the TLS reverse proxy and an OpenAI
//! compatible runtime. Requests and buyer headers are forwarded unchanged
//! (hop-by-hop headers excepted). Every non-streaming JSON response is
//! signed with the response key and gets the `X-Tensorseed-*` headers.
//! A streaming (SSE) response is passed through as it arrives and closed
//! with a signed SSE comment line over the hash of every streamed byte;
//! its headers say `X-Tensorseed-Signature-Mode: sse-trailer`. Other
//! responses (HTML, plain text) are passed through unsigned, with the
//! request id echoed. `Accept-Encoding` is not forwarded, so the signed
//! bytes are the identity-encoded body. The claim is served at
//! [`WELL_KNOWN_CLAIM`], and the
//! `revocations.json` next to the claim file (if any) at
//! [`WELL_KNOWN_REVOCATIONS`],
//! read on every request so a new revocation is served at once. The proxy
//! refuses to start with an expired or revoked claim.
//!
//! Since 0.4.0 the proxy also signs a usage receipt (`ts.response-sig/2`)
//! for every response it signs, binding the exact request body, method,
//! path, and status to the response and its reported token counts
//! ([`ReceiptMode`], dual-signed by default). For a stream, the receipt
//! line comes first and the `ts.response-sig/1` line, which covers it,
//! comes last. With [`StreamUsage::Inject`] (seller opt-in, off by
//! default) the proxy asks the engine for stream usage when the buyer did
//! not; the receipt still hashes the request bytes the buyer sent.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::signing::{
    H_CLAIM, H_MODEL, H_RECEIPT, H_REQUEST_ID, H_SIGNATURE_MODE, MODE_SSE_TRAILER, RECEIPT_NONE,
    RECEIPT_SSE_TRAILER, ReceiptFields, ResponseKey, Revocations, UsageScanner, WELL_KNOWN_CLAIM,
    WELL_KNOWN_REVOCATIONS, claim_from_bytes, extract_usage, load_claim, load_revocations,
    mint_request_id, revocations_path, sse_trailer, valid_receipt_method, valid_receipt_path,
    valid_request_id,
};

/// Which response signatures the proxy writes (`--receipts`,
/// `inference.receipts`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReceiptMode {
    /// `ts.response-sig/1` and the `ts.response-sig/2` receipt (default).
    #[default]
    Both,
    /// `ts.response-sig/1` only (deprecated; for 0.3 behavior).
    V1,
    /// The receipt only, for sellers whose buyers all run 0.4 or later. A
    /// response a receipt cannot describe still gets a v1 signature.
    V2,
}

impl ReceiptMode {
    fn v1(self) -> bool {
        self != Self::V2
    }
    fn v2(self) -> bool {
        self != Self::V1
    }
}

/// Whether the proxy asks the engine for usage on streams
/// (`--stream-usage`, `inference.stream_usage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamUsage {
    /// Forward requests unchanged (default).
    #[default]
    Off,
    /// Add `stream_options.include_usage: true` to streaming chat and
    /// completion requests that do not ask for it.
    Inject,
}

/// Proxy settings beyond the claim and key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProxyOptions {
    /// Response signatures to write.
    pub receipts: ReceiptMode,
    /// Stream usage injection.
    pub stream_usage: StreamUsage,
}

/// Largest request or non-streaming response body (bytes).
pub const MAX_BODY: usize = 64 * 1024 * 1024;

const HOP_BY_HOP: [&str; 10] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
    "content-length",
];

struct ProxyState {
    http: reqwest::Client,
    upstream: String,
    key: ResponseKey,
    claim_sha256: String,
    served_model_id: String,
    claim_path: PathBuf,
    opts: ProxyOptions,
}

/// A bound signing proxy.
pub struct SignProxy {
    listener: tokio::net::TcpListener,
    state: Arc<ProxyState>,
}

/// Check that `key` is the response key named in the claim at `claim_path`.
///
/// # Errors
///
/// Fails when the claim does not verify, names another key, has expired,
/// or is revoked in the `revocations.json` next to it.
pub fn check_claim_key(claim_path: &Path, key: &ResponseKey) -> anyhow::Result<(String, String)> {
    let (claim, _) = load_claim(claim_path)?;
    let now = i64::try_from(tensorseed_core::time::unix_now()).unwrap_or(i64::MAX);
    if let Some(x) = claim.expired_at(now) {
        bail!(
            "the claim at {} expired at {x}; write a fresh one with `tensorseed claim-serving`",
            claim_path.display()
        );
    }
    let revs = load_revocations(&revocations_path(claim_path))?;
    if let Some(t) = revs.revoked_from(&claim)
        && t <= now
    {
        bail!(
            "the claim at {} is revoked in {}; write a new claim to serve again",
            claim_path.display(),
            revocations_path(claim_path).display()
        );
    }
    if claim.response_key.pubkey != key.pubkey_hex() {
        bail!(
            "the claim at {} names response key {}, but the loaded key is {}; write a new claim for this key",
            claim_path.display(),
            claim.response_key.pubkey,
            key.pubkey_hex()
        );
    }
    Ok((claim.claim_sha256, claim.served_model_id))
}

impl SignProxy {
    /// Bind `listen`, forwarding to `upstream` (a root URL such as
    /// `http://127.0.0.1:8080`, without `/v1`).
    ///
    /// # Errors
    ///
    /// Fails when the claim does not match the key, the upstream URL is not
    /// http(s), or the address cannot be bound.
    pub async fn bind(
        listen: SocketAddr,
        upstream: &str,
        claim_path: &Path,
        key: ResponseKey,
        opts: ProxyOptions,
    ) -> anyhow::Result<Self> {
        let (claim_sha256, served_model_id) = check_claim_key(claim_path, &key)?;
        let up = reqwest::Url::parse(upstream).with_context(|| format!("upstream {upstream:?}"))?;
        if !matches!(up.scheme(), "http" | "https") {
            bail!("upstream must be an http or https URL");
        }
        let upstream = upstream.trim_end_matches('/').to_string();
        if upstream.ends_with("/v1") {
            bail!("give the upstream root (for example http://127.0.0.1:8080), not the /v1 base");
        }
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(600))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let listener = tokio::net::TcpListener::bind(listen)
            .await
            .with_context(|| format!("cannot listen on {listen}"))?;
        Ok(Self {
            listener,
            state: Arc::new(ProxyState {
                http,
                upstream,
                key,
                claim_sha256,
                served_model_id,
                claim_path: claim_path.to_path_buf(),
                opts,
            }),
        })
    }

    /// The bound address.
    ///
    /// # Errors
    ///
    /// Fails if the socket has no local address.
    pub fn local_addr(&self) -> anyhow::Result<SocketAddr> {
        Ok(self.listener.local_addr()?)
    }

    /// `claim_sha256` the proxy signs with.
    #[must_use]
    pub fn claim_sha256(&self) -> &str {
        &self.state.claim_sha256
    }

    /// Serve until `shutdown` completes.
    ///
    /// # Errors
    ///
    /// Fails when the server stops with an I/O error.
    pub async fn run(
        self,
        shutdown: impl std::future::Future<Output = ()> + Send + 'static,
    ) -> anyhow::Result<()> {
        let app = axum::Router::new()
            .route(WELL_KNOWN_CLAIM, axum::routing::get(claim_handler))
            .route(
                WELL_KNOWN_REVOCATIONS,
                axum::routing::get(revocations_handler),
            )
            .fallback(proxy_handler)
            .with_state(self.state);
        axum::serve(self.listener, app)
            .with_graceful_shutdown(shutdown)
            .await?;
        Ok(())
    }
}

fn json_error(status: StatusCode, msg: &str) -> Response {
    let body = serde_json::json!({"error": {"message": msg, "type": "tensorseed_proxy"}});
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

async fn claim_handler(State(st): State<Arc<ProxyState>>) -> Response {
    let Ok(raw) = tokio::fs::read(&st.claim_path).await else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "claim file is not readable",
        );
    };
    match claim_from_bytes(&raw) {
        Ok((c, _)) if c.claim_sha256 == st.claim_sha256 => {
            ([(header::CONTENT_TYPE, "application/json")], raw).into_response()
        }
        Ok(_) => json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the claim file changed since the proxy started; restart it",
        ),
        Err(_) => json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "claim file does not verify",
        ),
    }
}

async fn revocations_handler(State(st): State<Arc<ProxyState>>) -> Response {
    let path = revocations_path(&st.claim_path);
    let raw = match tokio::fs::read(&path).await {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return json_error(StatusCode::NOT_FOUND, "no revocations");
        }
        Err(_) => {
            return json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "revocation list is not readable",
            );
        }
    };
    match Revocations::parse(&raw) {
        Ok(_) => ([(header::CONTENT_TYPE, "application/json")], raw).into_response(),
        Err(_) => json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "revocation list is malformed",
        ),
    }
}

fn copy_headers(from: &HeaderMap, to: &mut HeaderMap) {
    for (k, v) in from {
        if !HOP_BY_HOP.contains(&k.as_str()) {
            to.append(k.clone(), v.clone());
        }
    }
}

fn set(h: &mut HeaderMap, name: &'static str, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        h.insert(HeaderName::from_static(name), v);
    }
}

async fn proxy_handler(State(st): State<Arc<ProxyState>>, req: Request) -> Response {
    let request_id = match req.headers().get(H_REQUEST_ID) {
        Some(v) => match v.to_str() {
            Ok(s) if valid_request_id(s) => s.to_string(),
            _ => {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    "X-Tensorseed-Request-Id must be 1 to 128 of A-Z a-z 0-9 . _ ~ : -",
                );
            }
        },
        None => match mint_request_id() {
            Ok(id) => id,
            Err(_) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "random source failed"),
        },
    };
    let (parts, body) = req.into_parts();
    let path = parts
        .uri
        .path_and_query()
        .map_or_else(|| "/".to_string(), |p| p.as_str().to_string());
    let body = match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return json_error(StatusCode::PAYLOAD_TOO_LARGE, "request body is too large"),
    };
    // What a receipt names: the exact bytes the buyer sent, before any
    // injection, and the path without the query.
    let receipt_path = parts.uri.path();
    let receipt_ok = st.opts.receipts.v2()
        && valid_receipt_method(parts.method.as_str())
        && valid_receipt_path(receipt_path);
    let pending = receipt_ok.then(|| ReceiptFields {
        timestamp: String::new(),
        method: parts.method.as_str().to_string(),
        path: receipt_path.to_string(),
        status: 0,
        request_sha256: tensorseed_core::hash::sha256_bytes(&body),
        body_sha256: String::new(),
        usage: crate::signing::Usage::default(),
        signature: String::new(),
    });
    // v1 is written unless the seller chose v2 and a receipt is possible.
    let sign_v1 = st.opts.receipts.v1() || !receipt_ok;
    let body = if st.opts.stream_usage == StreamUsage::Inject
        && parts.method == axum::http::Method::POST
    {
        inject_stream_usage(receipt_path, body)
    } else {
        body
    };
    let mut fwd = HeaderMap::new();
    copy_headers(&parts.headers, &mut fwd);
    // The signature covers the identity-encoded body; ask for it.
    fwd.remove(header::ACCEPT_ENCODING);
    fwd.insert(
        HeaderName::from_static(H_REQUEST_ID),
        HeaderValue::from_str(&request_id).unwrap_or_else(|_| HeaderValue::from_static("invalid")),
    );
    let url = format!("{}{path}", st.upstream);
    let up = st
        .http
        .request(parts.method.clone(), &url)
        .headers(fwd)
        .body(body)
        .send()
        .await;
    let up = match up {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(request_id = %request_id, "upstream request failed: {e}");
            return json_error(StatusCode::BAD_GATEWAY, "upstream is unavailable");
        }
    };
    let status = up.status();
    let mut headers = HeaderMap::new();
    copy_headers(up.headers(), &mut headers);
    let ctype = up
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    tracing::debug!(request_id = %request_id, %status, path = %parts.uri.path(), "proxied");
    set(&mut headers, H_REQUEST_ID, &request_id);
    let pending = pending.map(|mut f| {
        f.status = status.as_u16();
        f
    });

    if ctype.starts_with("text/event-stream") {
        set(&mut headers, H_CLAIM, &st.claim_sha256);
        set(&mut headers, H_MODEL, &st.served_model_id);
        if sign_v1 {
            set(&mut headers, H_SIGNATURE_MODE, MODE_SSE_TRAILER);
        }
        if st.opts.receipts.v2() {
            let v = if pending.is_some() {
                RECEIPT_SSE_TRAILER
            } else {
                RECEIPT_NONE
            };
            set(&mut headers, H_RECEIPT, v);
        }
        let s = StreamSigner {
            up,
            hash: Sha256::new(),
            scan: pending.is_some().then(UsageScanner::new),
            st: st.clone(),
            rid: request_id,
            pending,
            sign_v1,
        };
        let stream = futures_util::stream::unfold(Some(s), |s| async move {
            let mut s = s?;
            match s.up.chunk().await {
                Ok(Some(c)) => {
                    s.hash.update(&c);
                    if let Some(scan) = &mut s.scan {
                        scan.feed(&c);
                    }
                    Some((Ok::<Bytes, std::io::Error>(c), Some(s)))
                }
                Ok(None) => Some((Ok(Bytes::from(s.trailers())), None)),
                Err(e) => Some((Err(std::io::Error::other(e)), None)),
            }
        });
        let mut resp = Response::new(Body::from_stream(stream));
        *resp.status_mut() = status;
        *resp.headers_mut() = headers;
        return resp;
    }

    let body = match read_capped(up, MAX_BODY).await {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(request_id = %request_id, "reading upstream body: {e:#}");
            return json_error(StatusCode::BAD_GATEWAY, "upstream body could not be read");
        }
    };
    if ctype.contains("json") {
        let now = tensorseed_core::time::now_rfc3339();
        if sign_v1 {
            let f = st.key.sign_response(
                &st.claim_sha256,
                &request_id,
                &st.served_model_id,
                &now,
                &body,
            );
            for (n, v) in f.headers() {
                set(&mut headers, n, v);
            }
        }
        if st.opts.receipts.v2() {
            match pending {
                Some(mut f) => {
                    f.timestamp = now;
                    f.body_sha256 = tensorseed_core::hash::sha256_bytes(&body);
                    f.usage = extract_usage(&body, false);
                    let f =
                        st.key
                            .sign_receipt(&st.claim_sha256, &request_id, &st.served_model_id, f);
                    set(&mut headers, H_CLAIM, &st.claim_sha256);
                    set(&mut headers, H_MODEL, &st.served_model_id);
                    set(&mut headers, H_RECEIPT, &f.line());
                }
                None => set(&mut headers, H_RECEIPT, RECEIPT_NONE),
            }
        }
    }
    let mut resp = Response::new(Body::from(body));
    *resp.status_mut() = status;
    *resp.headers_mut() = headers;
    resp
}

/// State of one signed stream.
struct StreamSigner {
    up: reqwest::Response,
    hash: Sha256,
    scan: Option<UsageScanner>,
    st: Arc<ProxyState>,
    rid: String,
    pending: Option<ReceiptFields>,
    sign_v1: bool,
}

impl StreamSigner {
    /// The closing lines: the receipt (over every engine byte), then the
    /// v1 line (over every byte before it, the receipt included).
    fn trailers(self) -> String {
        let now = tensorseed_core::time::now_rfc3339();
        let mut out = String::new();
        let mut hash = self.hash;
        if let Some(mut f) = self.pending {
            f.timestamp.clone_from(&now);
            f.body_sha256 = hex::encode(hash.clone().finalize());
            f.usage = self.scan.map(|s| s.finish()).unwrap_or_default();
            let f = self.st.key.sign_receipt(
                &self.st.claim_sha256,
                &self.rid,
                &self.st.served_model_id,
                f,
            );
            out = f.sse_trailer();
            hash.update(out.as_bytes());
        }
        if self.sign_v1 {
            let f = self.st.key.sign_digest(
                &self.st.claim_sha256,
                &self.rid,
                &self.st.served_model_id,
                &now,
                &hex::encode(hash.finalize()),
            );
            out.push_str(&sse_trailer(&f));
        }
        out
    }
}

/// Add `stream_options.include_usage: true` to a streaming chat or
/// completion request that does not ask for it. Anything else (another
/// path, not JSON, not streaming, already asking) is forwarded unchanged.
fn inject_stream_usage(path: &str, body: Bytes) -> Bytes {
    if !(path.ends_with("/chat/completions") || path.ends_with("/completions")) {
        return body;
    }
    let Ok(serde_json::Value::Object(mut m)) = serde_json::from_slice(&body) else {
        return body;
    };
    if m.get("stream") != Some(&serde_json::Value::Bool(true)) {
        return body;
    }
    let opts = m
        .entry("stream_options")
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    let Some(o) = opts.as_object_mut() else {
        return body;
    };
    if o.get("include_usage") == Some(&serde_json::Value::Bool(true)) {
        return body;
    }
    o.insert("include_usage".into(), serde_json::Value::Bool(true));
    serde_json::to_vec(&m).map_or(body, Bytes::from)
}

async fn read_capped(mut r: reqwest::Response, max: usize) -> anyhow::Result<Bytes> {
    let mut buf = Vec::new();
    while let Some(c) = r.chunk().await? {
        if buf.len() + c.len() > max {
            bail!("response body is larger than {max} bytes");
        }
        buf.extend_from_slice(&c);
    }
    Ok(Bytes::from(buf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signing::ClaimFile;
    use crate::signing::tests::{claim, key};
    use crate::signing::{
        DEFAULT_MAX_SKEW_SECS, Expect, H_BODY, H_SIGNATURE, ReceiptExpect, SigError,
        VerifiedResponse, extract_signed, verify_fields, verify_response,
    };
    use axum::routing::{get, post};

    async fn upstream() -> SocketAddr {
        async fn chat() -> Response {
            (
                [(header::CONTENT_TYPE, "application/json")],
                r#"{"id":"c1","choices":[{"message":{"content":"hi"}}]}"#,
            )
                .into_response()
        }
        async fn echo(h: HeaderMap) -> Response {
            let m: serde_json::Map<String, serde_json::Value> = h
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").into()))
                .collect();
            (
                [(header::CONTENT_TYPE, "application/json")],
                serde_json::Value::Object(m).to_string(),
            )
                .into_response()
        }
        async fn stream() -> Response {
            (
                [(header::CONTENT_TYPE, "text/event-stream")],
                "data: {\"a\":1}\n\ndata: [DONE]\n\n",
            )
                .into_response()
        }
        async fn html() -> Response {
            ([(header::CONTENT_TYPE, "text/html")], "<p>ok</p>").into_response()
        }
        // Streams back the request it saw, then usage.
        async fn echo_stream(body: Bytes) -> Response {
            let mut out = b"data: ".to_vec();
            out.extend_from_slice(&body);
            out.extend_from_slice(b"\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":1}}\n\ndata: [DONE]\n\n");
            ([(header::CONTENT_TYPE, "text/event-stream")], out).into_response()
        }
        async fn usage() -> Response {
            (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, "application/json")],
                r#"{"error":"bad","usage":{"prompt_tokens":2,"completion_tokens":0}}"#,
            )
                .into_response()
        }
        let app = axum::Router::new()
            .route("/v1/chat/completions", post(chat))
            .route("/x/chat/completions", post(echo_stream))
            .route("/v1/bad", post(usage).put(usage))
            .route("/echo", post(echo))
            .route("/stream", post(stream))
            .route("/", get(html));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        addr
    }

    struct Harness {
        base: String,
        claim_sha256: String,
        _dir: tempfile::TempDir,
        _stop: tokio::sync::oneshot::Sender<()>,
    }

    async fn proxy() -> Harness {
        proxy_with(ProxyOptions::default()).await
    }

    async fn proxy_with(opts: ProxyOptions) -> Harness {
        let up = upstream().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("served-weights.json");
        let c = claim();
        c.write(&path).unwrap();
        let p = SignProxy::bind(
            "127.0.0.1:0".parse().unwrap(),
            &format!("http://{up}"),
            &path,
            key(),
            opts,
        )
        .await
        .unwrap();
        let addr = p.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(p.run(async {
            let _ = rx.await;
        }));
        Harness {
            base: format!("http://{addr}"),
            claim_sha256: c.claim_sha256,
            _dir: dir,
            _stop: tx,
        }
    }

    fn pairs(h: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
        h.iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_string()))
            .collect()
    }

    fn expect<'a>(h: &'a Harness, rid: Option<&'a str>) -> Expect<'a> {
        Expect {
            pubkey: key().pubkey(),
            claim_sha256: &h.claim_sha256,
            served_model_id: "org/tiny",
            request_id: rid,
            requested_model: Some("org/tiny"),
            now_unix: i64::try_from(tensorseed_core::time::unix_now()).unwrap(),
            max_skew_secs: DEFAULT_MAX_SKEW_SECS,
            claim_expires_unix: None,
            claim_revoked_unix: None,
        }
    }

    /// The v1 signature alone, as a 0.3 verifier reads it.
    fn check(
        h: &Harness,
        headers: &[(String, String)],
        body: &[u8],
        rid: Option<&str>,
    ) -> Result<(), SigError> {
        let (f, signed) = extract_signed(headers, body)?;
        verify_fields(&f, signed, &expect(h, rid))
    }

    /// Every signature, the receipt required and checked against `req`.
    fn check_all(
        h: &Harness,
        headers: &[(String, String)],
        body: &[u8],
        req: &[u8],
        path: &str,
        status: u16,
    ) -> Result<VerifiedResponse, SigError> {
        verify_response(
            headers,
            body,
            &expect(h, None),
            &ReceiptExpect {
                request_body: Some(req),
                method: Some("POST"),
                path: Some(path),
                status: Some(status),
                require: true,
            },
        )
    }

    #[tokio::test]
    async fn signs_json_and_echoes_request_id() {
        let h = proxy().await;
        let http = reqwest::Client::new();
        let r = http
            .post(format!("{}/v1/chat/completions", h.base))
            .header(H_REQUEST_ID, "buyer-42")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success());
        let headers = pairs(r.headers());
        let body = r.bytes().await.unwrap();
        check(&h, &headers, &body, Some("buyer-42")).unwrap();
        // A wrong expected request id, a changed body, and a changed
        // header each fail.
        assert_eq!(
            check(&h, &headers, &body, Some("other")),
            Err(SigError::RequestId)
        );
        let mut tampered = body.to_vec();
        tampered[10] ^= 1;
        assert_eq!(
            check(&h, &headers, &tampered, None),
            Err(SigError::BodyHash)
        );
        let mut hs = headers.clone();
        for (k, v) in &mut hs {
            if k == H_BODY {
                *v = crate::signing::tests::tests_sha("x");
            }
        }
        assert!(check(&h, &hs, b"x", None).is_err());
        let mut hs = headers.clone();
        hs.retain(|(k, _)| k != H_SIGNATURE);
        assert_eq!(
            check(&h, &hs, &body, None),
            Err(SigError::Missing(H_SIGNATURE))
        );
    }

    #[tokio::test]
    async fn mints_ids_forwards_headers_and_rejects_bad_ids() {
        let h = proxy().await;
        let http = reqwest::Client::new();
        let r = http
            .post(format!("{}/echo", h.base))
            .header("authorization", "Bearer buyer-token")
            .header("accept-encoding", "gzip")
            .header("x-buyer", "1")
            .send()
            .await
            .unwrap();
        let rid = r.headers()[H_REQUEST_ID].to_str().unwrap().to_string();
        assert_eq!(rid.len(), 64);
        let headers = pairs(r.headers());
        let body = r.bytes().await.unwrap();
        check(&h, &headers, &body, Some(&rid)).unwrap();
        let seen: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(seen["authorization"], "Bearer buyer-token");
        assert_eq!(seen["x-buyer"], "1");
        assert_eq!(seen[H_REQUEST_ID], rid.as_str());
        assert!(seen.get("accept-encoding").is_none());

        let r = http
            .post(format!("{}/echo", h.base))
            .header(H_REQUEST_ID, "has space")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn streams_end_with_a_signed_trailer() {
        let h = proxy().await;
        let r = reqwest::Client::new()
            .post(format!("{}/stream", h.base))
            .header(H_REQUEST_ID, "s-1")
            .send()
            .await
            .unwrap();
        assert_eq!(r.headers()[H_SIGNATURE_MODE], MODE_SSE_TRAILER);
        let headers = pairs(r.headers());
        let body = r.bytes().await.unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            text.starts_with("data: {\"a\":1}\n\ndata: [DONE]\n\n: ts.response-sig/2 timestamp=")
        );
        assert!(text.contains("prompt_tokens=- completion_tokens=- signature="));
        assert_eq!(text.matches("\n: ts.response-sig/1 ").count(), 1);
        check(&h, &headers, &body, Some("s-1")).unwrap();
        let v = check_all(&h, &headers, &body, b"", "/stream", 200).unwrap();
        assert!(v.v1.is_some() && !v.receipt.unwrap().fields.usage.reported());
        // Dropping an event breaks it; cutting the trailer leaves it unsigned.
        let cut = text.replacen("data: {\"a\":1}\n\n", "", 1);
        assert_eq!(
            check(&h, &headers, cut.as_bytes(), None),
            Err(SigError::BodyHash)
        );
        let head = text.split(": ts.response-sig/2").next().unwrap();
        assert!(check(&h, &headers, head.as_bytes(), None).is_err());
    }

    #[tokio::test]
    async fn json_receipts_bind_the_request_and_usage() {
        let h = proxy().await;
        let http = reqwest::Client::new();
        let req = br#"{"model":"org/tiny","messages":[]}"#;
        let r = http
            .post(format!("{}/v1/bad?x=1", h.base))
            .header(H_REQUEST_ID, "j-1")
            .body(&req[..])
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        let headers = pairs(r.headers());
        let body = r.bytes().await.unwrap();
        check(&h, &headers, &body, Some("j-1")).unwrap();
        // The path in the receipt has no query; usage comes from the body.
        let v = check_all(&h, &headers, &body, req, "/v1/bad", 400).unwrap();
        let rc = v.receipt.unwrap().fields;
        assert_eq!(
            (rc.usage.prompt_tokens, rc.usage.completion_tokens),
            (Some(2), Some(0))
        );
        assert_eq!(
            check_all(&h, &headers, &body, b"{}", "/v1/bad", 400).unwrap_err(),
            SigError::RequestMismatch
        );
        assert_eq!(
            check_all(&h, &headers, &body, req, "/v1/bad", 200).unwrap_err(),
            SigError::StatusMismatch
        );
        // A method a receipt cannot name: v1 only, and the header says so.
        let r = http
            .put(format!("{}/v1/bad", h.base))
            .body(&req[..])
            .send()
            .await
            .unwrap();
        assert_eq!(r.headers()[H_RECEIPT], RECEIPT_NONE);
        assert!(r.headers().get(H_SIGNATURE).is_some());
    }

    #[tokio::test]
    async fn receipt_modes_and_stream_usage_injection() {
        let req = br#"{"model":"org/tiny","stream":true}"#;
        let send = |h: &Harness| {
            let url = format!("{}/x/chat/completions", h.base);
            async move {
                let r = reqwest::Client::new()
                    .post(url)
                    .body(&req[..])
                    .send()
                    .await
                    .unwrap();
                let headers = pairs(r.headers());
                (headers, r.bytes().await.unwrap())
            }
        };
        // Default: both, request unchanged, usage from the engine's event.
        let h = proxy().await;
        let (headers, body) = send(&h).await;
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.starts_with("data: {\"model\":\"org/tiny\",\"stream\":true}\n"));
        let v = check_all(&h, &headers, &body, req, "/x/chat/completions", 200).unwrap();
        assert!(v.v1.is_some());
        assert_eq!(v.receipt.unwrap().fields.usage.prompt_tokens, Some(3));

        // v1 only: no receipt, so requiring one fails.
        let h = proxy_with(ProxyOptions {
            receipts: ReceiptMode::V1,
            ..ProxyOptions::default()
        })
        .await;
        let (headers, body) = send(&h).await;
        assert!(!headers.iter().any(|(k, _)| k == H_RECEIPT));
        assert!(!String::from_utf8_lossy(&body).contains("ts.response-sig/2"));
        check(&h, &headers, &body, None).unwrap();
        assert_eq!(
            check_all(&h, &headers, &body, req, "/x/chat/completions", 200).unwrap_err(),
            SigError::ReceiptMissing
        );

        // v2 only: no v1 trailer or mode header.
        let h = proxy_with(ProxyOptions {
            receipts: ReceiptMode::V2,
            ..ProxyOptions::default()
        })
        .await;
        let (headers, body) = send(&h).await;
        assert!(!headers.iter().any(|(k, _)| k == H_SIGNATURE_MODE));
        assert!(!String::from_utf8_lossy(&body).contains("ts.response-sig/1"));
        let v = check_all(&h, &headers, &body, req, "/x/chat/completions", 200).unwrap();
        assert!(v.v1.is_none() && v.receipt.is_some());

        // Inject: the engine sees include_usage; the receipt still names the
        // bytes the buyer sent.
        let h = proxy_with(ProxyOptions {
            stream_usage: StreamUsage::Inject,
            ..ProxyOptions::default()
        })
        .await;
        let (headers, body) = send(&h).await;
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            text.contains("\"stream_options\":{\"include_usage\":true}"),
            "{text}"
        );
        check_all(&h, &headers, &body, req, "/x/chat/completions", 200).unwrap();
    }

    #[test]
    fn injection_only_touches_streaming_completions() {
        let b = |s: &str| Bytes::from(s.to_string());
        let same = |p: &str, s: &str| assert_eq!(inject_stream_usage(p, b(s)), b(s), "{p} {s}");
        same("/v1/embeddings", r#"{"stream":true}"#);
        same("/v1/chat/completions", r#"{"stream":false}"#);
        same("/v1/chat/completions", r#"{"stream":"true"}"#);
        same("/v1/chat/completions", "not json");
        same(
            "/v1/chat/completions",
            r#"{"stream":true,"stream_options":{"include_usage":true}}"#,
        );
        same(
            "/v1/chat/completions",
            r#"{"stream":true,"stream_options":1}"#,
        );
        let out = inject_stream_usage(
            "/v1/completions",
            b(r#"{"stream":true,"stream_options":{"continuous_usage_stats":false}}"#),
        );
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["stream_options"]["include_usage"], true);
        assert_eq!(v["stream_options"]["continuous_usage_stats"], false);
    }

    #[tokio::test]
    async fn serves_the_claim_and_passes_other_content_unsigned() {
        let h = proxy().await;
        let http = reqwest::Client::new();
        let raw = http
            .get(format!("{}{WELL_KNOWN_CLAIM}", h.base))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let (c, _) = claim_from_bytes(&raw).unwrap();
        assert_eq!(c.claim_sha256, h.claim_sha256);
        let r = http.get(format!("{}/", h.base)).send().await.unwrap();
        assert!(r.headers().get(H_SIGNATURE).is_none());
        assert!(r.headers().get(H_REQUEST_ID).is_some());
    }

    #[tokio::test]
    async fn refuses_a_claim_for_another_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.json");
        claim().write(&path).unwrap();
        let other = ResponseKey::from_seed(&[9; 32]);
        let e = SignProxy::bind(
            "127.0.0.1:0".parse().unwrap(),
            "http://127.0.0.1:1",
            &path,
            other,
            ProxyOptions::default(),
        )
        .await
        .err()
        .unwrap();
        assert!(e.to_string().contains("names response key"));
        let e = SignProxy::bind(
            "127.0.0.1:0".parse().unwrap(),
            "http://127.0.0.1:1/v1",
            &path,
            key(),
            ProxyOptions::default(),
        )
        .await
        .err()
        .unwrap();
        assert!(e.to_string().contains("upstream root"));
    }
}
