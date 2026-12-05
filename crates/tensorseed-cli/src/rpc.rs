// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! A read-only JSON-RPC client for `check-attestation --rpc` (EVM nodes for
//! EAS targets, Solana nodes for `sas` targets).
//!
//! This is the only place in Tensorseed that talks to a chain node, and it
//! is built to be unable to do more than read:
//!
//! - Methods come from the [`Method`] enum, so a request for anything else
//!   cannot be built. Every method is a read; none signs, sends, or
//!   subscribes. A unit test pins the list.
//! - The URL may hold a provider key, in its path, its query, or as
//!   `user:password@`. It is never printed, logged, or written: errors and
//!   reports name only `scheme://host[:port]` (see [`Endpoint::label`]), and
//!   transport errors are stripped of their URL before they leave here.
//! - `https` only, except a loopback address for a node on this machine.
//! - 15 second timeout, 1 MiB response cap, at most 2 redirects and only
//!   within the same scheme, host, and port.
//! - No header, cookie, or token is added, and no environment variable is
//!   read.

use std::fmt;
use std::time::Duration;

use anyhow::{Result, bail};
use reqwest::Url;
use serde_json::{Value, json};

/// How long one request may take.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// Largest response body read.
pub const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_REDIRECTS: usize = 2;

/// Every JSON-RPC method this client can send. All are reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// `eth_chainId`
    ChainId,
    /// `eth_getBlockByNumber` (to turn a block tag into a number)
    GetBlockByNumber,
    /// `eth_getCode`
    GetCode,
    /// `eth_call`
    Call,
    /// `eth_getTransactionReceipt`
    GetTransactionReceipt,
    /// Solana `getGenesisHash` (which cluster the node is on)
    SolanaGenesisHash,
    /// Solana `getMultipleAccounts` (account data at one slot)
    SolanaMultipleAccounts,
}

impl Method {
    /// Every method, for the allowlist test.
    #[cfg(test)]
    pub const ALL: [Self; 7] = [
        Self::ChainId,
        Self::GetBlockByNumber,
        Self::GetCode,
        Self::Call,
        Self::GetTransactionReceipt,
        Self::SolanaGenesisHash,
        Self::SolanaMultipleAccounts,
    ];

    /// The method name on the wire.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ChainId => "eth_chainId",
            Self::GetBlockByNumber => "eth_getBlockByNumber",
            Self::GetCode => "eth_getCode",
            Self::Call => "eth_call",
            Self::GetTransactionReceipt => "eth_getTransactionReceipt",
            Self::SolanaGenesisHash => "getGenesisHash",
            Self::SolanaMultipleAccounts => "getMultipleAccounts",
        }
    }
}

/// Why a request produced no answer. Its text never holds the URL.
#[derive(Debug)]
pub enum RpcError {
    /// Connection, TLS, timeout, or redirect trouble.
    Transport(String),
    /// A non-success HTTP status.
    Http(u16),
    /// The body was larger than [`MAX_RESPONSE`].
    TooLarge,
    /// The body was not a valid JSON-RPC answer.
    Malformed(String),
    /// The node answered with a JSON-RPC error.
    Node {
        /// The error code.
        code: i64,
        /// The message, with control characters removed and cut short.
        message: String,
    },
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(m) => write!(f, "{m}"),
            Self::Http(s) if (300..400).contains(s) => write!(
                f,
                "HTTP {s}: a redirect to another host, scheme, or port is refused"
            ),
            Self::Http(s) => write!(f, "HTTP {s}"),
            Self::TooLarge => write!(f, "the answer is larger than {MAX_RESPONSE} bytes"),
            Self::Malformed(m) => write!(f, "not a JSON-RPC answer: {m}"),
            Self::Node { code, message } => write!(f, "the node refused ({code}): {message}"),
        }
    }
}

impl std::error::Error for RpcError {}

/// A node URL that has passed the scheme rules. Holds the full URL (which
/// may contain a key) and a safe label.
#[derive(Clone)]
pub struct Endpoint {
    url: Url,
    label: String,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Endpoint({})", self.label)
    }
}

impl Endpoint {
    /// Check a `--rpc` value.
    ///
    /// # Errors
    ///
    /// Fails for a value that is not a URL, is not `https`, or is `http` to
    /// anything but this machine. The message never repeats the value.
    pub fn parse(s: &str) -> Result<Self> {
        let Ok(url) = Url::parse(s.trim()) else {
            bail!("an --rpc value is not a valid URL (it is not shown, because it may hold a key)");
        };
        let Some(host) = url.host_str().filter(|h| !h.is_empty()) else {
            bail!("an --rpc URL has no host");
        };
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|a| a.is_loopback());
        match url.scheme() {
            "https" => {}
            "http" if loopback => {}
            "http" => bail!(
                "an --rpc URL uses http to a host other than this machine; use https (a key sent over http can be read by anyone on the path)"
            ),
            other => bail!("an --rpc URL uses the {other} scheme; only https is allowed"),
        }
        let mut label = format!("{}://{}", url.scheme(), url.host_str().unwrap_or_default());
        if let Some(p) = url.port() {
            label.push_str(&format!(":{p}"));
        }
        Ok(Self { url, label })
    }

    /// `scheme://host[:port]`, safe to print.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }
}

/// The client. One per run.
pub struct Client {
    http: reqwest::Client,
}

impl Client {
    /// Build the client.
    ///
    /// # Errors
    ///
    /// Fails if the TLS backend cannot start.
    pub fn new() -> Result<Self> {
        let policy = reqwest::redirect::Policy::custom(|a| {
            let same = a
                .previous()
                .first()
                .is_some_and(|first| first.origin() == a.url().origin());
            if a.previous().len() > MAX_REDIRECTS || !same {
                a.stop()
            } else {
                a.follow()
            }
        });
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(policy)
            .user_agent(concat!("tensorseed/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self { http })
    }

    /// Send one request and return its `result`.
    ///
    /// # Errors
    ///
    /// See [`RpcError`]. None of its texts holds the URL.
    pub async fn call(
        &self,
        ep: &Endpoint,
        method: Method,
        params: Value,
    ) -> Result<Value, RpcError> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method.name(), "params": params});
        let mut r = self
            .http
            .post(ep.url.clone())
            .json(&body)
            .send()
            .await
            .map_err(|e| RpcError::Transport(transport_text(&e)))?;
        if !r.status().is_success() {
            return Err(RpcError::Http(r.status().as_u16()));
        }
        let mut buf = Vec::new();
        while let Some(c) = r
            .chunk()
            .await
            .map_err(|e| RpcError::Transport(transport_text(&e)))?
        {
            if buf.len() + c.len() > MAX_RESPONSE {
                return Err(RpcError::TooLarge);
            }
            buf.extend_from_slice(&c);
        }
        parse_answer(&buf)
    }
}

/// A reqwest error as text, without its URL.
fn transport_text(e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        "the request timed out"
    } else if e.is_connect() {
        "could not connect"
    } else if e.is_redirect() {
        "too many redirects"
    } else if e.is_decode() || e.is_body() {
        "the answer could not be read"
    } else {
        "the request failed"
    };
    kind.to_string()
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(160).collect()
}

/// Read a JSON-RPC response body into its `result`.
fn parse_answer(body: &[u8]) -> Result<Value, RpcError> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|_| RpcError::Malformed("the body is not JSON".into()))?;
    let Some(o) = v.as_object() else {
        return Err(RpcError::Malformed("the body is not an object".into()));
    };
    if o.get("id") != Some(&json!(1)) {
        return Err(RpcError::Malformed(
            "the answer is for a different request".into(),
        ));
    }
    if let Some(e) = o.get("error") {
        return Err(RpcError::Node {
            code: e.get("code").and_then(Value::as_i64).unwrap_or(0),
            message: clean(e.get("message").and_then(Value::as_str).unwrap_or("")),
        });
    }
    o.get("result")
        .cloned()
        .ok_or_else(|| RpcError::Malformed("the answer has no result".into()))
}

/// A `0x` hex quantity (`eth_chainId`, a block number) as a number.
///
/// # Errors
///
/// Fails when the value is not a `0x` string of hex digits that fits.
pub fn quantity(v: &Value) -> Result<u64, RpcError> {
    v.as_str()
        .and_then(|s| s.strip_prefix("0x"))
        .filter(|h| !h.is_empty() && h.len() <= 16)
        .and_then(|h| u64::from_str_radix(h, 16).ok())
        .ok_or_else(|| RpcError::Malformed("expected a hex number".into()))
}

/// `0x` hex data (`eth_getCode`, `eth_call`) as bytes.
///
/// # Errors
///
/// Fails when the value is not `0x` followed by whole bytes of hex.
pub fn data(v: &Value) -> Result<Vec<u8>, RpcError> {
    v.as_str()
        .and_then(|s| s.strip_prefix("0x"))
        .and_then(|h| hex::decode(h).ok())
        .ok_or_else(|| RpcError::Malformed("expected hex data".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_read_methods_can_be_built() {
        let names: Vec<&str> = Method::ALL.iter().map(|m| m.name()).collect();
        assert_eq!(
            names,
            [
                "eth_chainId",
                "eth_getBlockByNumber",
                "eth_getCode",
                "eth_call",
                "eth_getTransactionReceipt",
                "getGenesisHash",
                "getMultipleAccounts"
            ]
        );
        // Nothing that signs, sends, simulates, airdrops, or subscribes.
        for n in &names {
            for banned in [
                "send",
                "sign",
                "subscribe",
                "personal",
                "simulate",
                "airdrop",
                "request",
            ] {
                assert!(!n.to_ascii_lowercase().contains(banned), "{n}");
            }
        }
        // The one EVM method with "accounts" in it would list wallet keys.
        assert!(!names.contains(&"eth_accounts"));
        // The only place a method name is written is Method::name.
        let src = include_str!("rpc.rs");
        let body = src.split("#[cfg(test)]\nmod tests").next().unwrap();
        let wire = body.matches("\"eth_").count() + body.matches("\"get").count();
        assert_eq!(
            wire,
            Method::ALL.len(),
            "a method name is written elsewhere"
        );
    }

    #[test]
    fn the_scheme_rules_and_the_label() {
        let ok = Endpoint::parse("https://node.example/v3/SECRETKEY?apikey=SECRET2").unwrap();
        assert_eq!(ok.label(), "https://node.example");
        assert!(!format!("{ok:?}").contains("SECRET"));
        let port = Endpoint::parse("https://user:SECRET3@node.example:8545/x").unwrap();
        assert_eq!(port.label(), "https://node.example:8545");
        assert_eq!(
            Endpoint::parse("http://127.0.0.1:8545").unwrap().label(),
            "http://127.0.0.1:8545"
        );
        assert!(Endpoint::parse("http://localhost:8545").is_ok());
        assert!(Endpoint::parse("http://[::1]:8545").is_ok());
        for bad in [
            "http://node.example/SECRETKEY",
            "http://10.0.0.5/SECRETKEY",
            "ws://node.example/SECRETKEY",
            "ftp://node.example",
            "file:///etc/passwd",
            "SECRETKEY",
        ] {
            let e = Endpoint::parse(bad).unwrap_err().to_string();
            assert!(
                !e.contains("SECRETKEY") && !e.contains("node.example"),
                "{e}"
            );
        }
    }

    #[test]
    fn answers_are_read_strictly() {
        let ok = br#"{"jsonrpc":"2.0","id":1,"result":"0x2105"}"#;
        assert_eq!(quantity(&parse_answer(ok).unwrap()).unwrap(), 0x2105);
        assert!(matches!(
            parse_answer(br#"{"jsonrpc":"2.0","id":2,"result":"0x1"}"#),
            Err(RpcError::Malformed(_))
        ));
        assert!(matches!(
            parse_answer(br#"{"jsonrpc":"2.0","id":1}"#),
            Err(RpcError::Malformed(_))
        ));
        assert!(matches!(
            parse_answer(b"<html>"),
            Err(RpcError::Malformed(_))
        ));
        let e = parse_answer(
            br#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"bad\nblock tag"}}"#,
        )
        .unwrap_err();
        assert_eq!(e.to_string(), "the node refused (-32602): badblock tag");
        assert!(quantity(&json!("0x")).is_err());
        assert!(quantity(&json!("12")).is_err());
        assert!(quantity(&json!("0x11111111111111111")).is_err());
        assert_eq!(data(&json!("0x")).unwrap(), Vec::<u8>::new());
        assert!(data(&json!("0xabc")).is_err());
    }
}
