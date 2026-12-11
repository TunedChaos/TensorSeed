// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Bitcoin header fetching: public Esplora-compatible header sources (H2) and
//! a user's own Bitcoin Core JSON-RPC node (H3).

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use tensorseed_verify::ots::{BlockHeader, SourceHeaders};

use crate::Result;

use super::url_policy::{SafeUrl, build_http_client, read_capped_body, transport_text};

/// Largest `/block-height/<h>` body accepted (64 hex chars + whitespace).
pub const MAX_HASH_BYTES: usize = 256;
/// Largest `/block/<hash>/header` body accepted (160 hex chars + whitespace).
pub const MAX_HEADER_BYTES: usize = 1024;
/// Minimum per-source request budget per attestation (section 5.3).
pub const BASE_REQUEST_CAP: usize = 14;
/// Largest JSON-RPC response body accepted from Bitcoin Core.
pub const MAX_RPC_BYTES: usize = 4096;

/// Client for Esplora-compatible public Bitcoin header sources (H2).
#[derive(Debug, Clone)]
pub struct HeaderClient {
    http: reqwest::Client,
    sources: Vec<SafeUrl>,
}

impl HeaderClient {
    /// Create a header client for `sources` with no redirects and `timeout`.
    ///
    /// # Errors
    ///
    /// [`crate::CatalogError::Http`] if the HTTP client cannot be built.
    pub fn new(sources: Vec<SafeUrl>, timeout: Duration) -> Result<Self> {
        let http = build_http_client(timeout)?;
        Ok(Self { http, sources })
    }

    /// Fetch every height in `heights` from every configured source.
    ///
    /// Each source is queried sequentially up to `per_source_max_requests`
    /// (at least [`BASE_REQUEST_CAP`]). A non-200 response (including 3xx
    /// redirects), oversized body, malformed hex, or header whose double
    /// SHA-256 does not equal the reported block hash is omitted from that
    /// source's map (counted as unreachable, never a vote).
    pub async fn fetch_heights(
        &self,
        heights: &[u32],
        per_source_max_requests: usize,
    ) -> Vec<SourceHeaders> {
        let mut unique: Vec<u32> = heights.to_vec();
        unique.sort_unstable();
        unique.dedup();
        let cap = per_source_max_requests.max(BASE_REQUEST_CAP);

        let mut out = Vec::with_capacity(self.sources.len());
        for src in &self.sources {
            out.push(self.fetch_from_source(src, &unique, cap).await);
        }
        out
    }

    async fn fetch_from_source(&self, src: &SafeUrl, heights: &[u32], cap: usize) -> SourceHeaders {
        let base = src.base_trimmed();
        let mut headers = BTreeMap::new();
        let mut error: Option<String> = None;
        let mut reqs = 0usize;

        for &h in heights {
            if reqs + 2 > cap {
                error = Some(format!("request cap ({cap}) reached"));
                break;
            }
            reqs += 1;
            let hash_url = format!("{base}/block-height/{h}");
            let hash_hex = match self.get_capped(&hash_url, MAX_HASH_BYTES).await {
                Ok(GetStatus::Ok(bytes)) => match parse_block_hash(&bytes) {
                    Ok(s) => s,
                    Err(e) => {
                        error = Some(e);
                        continue;
                    }
                },
                Ok(GetStatus::NotFound) => {
                    // Block not mined yet; omit height cleanly.
                    continue;
                }
                Ok(GetStatus::BadStatus(code)) => {
                    error = Some(status_note(code));
                    continue;
                }
                Err(e) => {
                    error = Some(e);
                    break;
                }
            };

            reqs += 1;
            let hdr_url = format!("{base}/block/{hash_hex}/header");
            match self.get_capped(&hdr_url, MAX_HEADER_BYTES).await {
                Ok(GetStatus::Ok(bytes)) => {
                    let Ok(text) = std::str::from_utf8(&bytes) else {
                        error = Some("header body is not UTF-8".into());
                        continue;
                    };
                    let Ok(hdr) = BlockHeader::from_hex(text) else {
                        error = Some("header body is not 160 hex characters".into());
                        continue;
                    };
                    if !hdr.hash_hex().eq_ignore_ascii_case(&hash_hex) {
                        error = Some(format!(
                            "header for block {h} does not hash to reported block hash"
                        ));
                        continue;
                    }
                    headers.insert(h, hdr);
                }
                Ok(GetStatus::NotFound) => {}
                Ok(GetStatus::BadStatus(code)) => {
                    error = Some(status_note(code));
                }
                Err(e) => {
                    error = Some(e);
                    break;
                }
            }
        }

        SourceHeaders {
            label: src.label().to_owned(),
            headers,
            error,
        }
    }

    async fn get_capped(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> std::result::Result<GetStatus, String> {
        let mut resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| transport_text(&e))?;
        let code = resp.status().as_u16();
        if code == 404 {
            return Ok(GetStatus::NotFound);
        }
        if !resp.status().is_success() {
            return Ok(GetStatus::BadStatus(code));
        }
        let body = read_capped_body(&mut resp, max_bytes).await?;
        Ok(GetStatus::Ok(body))
    }
}

enum GetStatus {
    Ok(Vec<u8>),
    NotFound,
    BadStatus(u16),
}

fn parse_block_hash(bytes: &[u8]) -> std::result::Result<String, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "block hash body is not UTF-8".to_string())?
        .trim();
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("block hash body is not 64 hex characters".into());
    }
    Ok(text.to_ascii_lowercase())
}

fn status_note(code: u16) -> String {
    if (300..400).contains(&code) {
        format!("HTTP {code}: redirects are refused")
    } else {
        format!("HTTP {code}")
    }
}

/// Read-only Bitcoin Core JSON-RPC methods permitted by [`BitcoinRpcClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BtcMethod {
    GetBlockHash,
    GetBlockHeader,
}

impl BtcMethod {
    #[cfg(test)]
    const ALL: [Self; 2] = [Self::GetBlockHash, Self::GetBlockHeader];

    const fn name(self) -> &'static str {
        match self {
            Self::GetBlockHash => "getblockhash",
            Self::GetBlockHeader => "getblockheader",
        }
    }
}

/// Read-only Bitcoin Core JSON-RPC header client (H3).
///
/// Only calls `getblockhash` and `getblockheader` (with `verbose = false`).
/// Never writes or exposes credentials in errors, logs, or labels.
#[derive(Debug, Clone)]
pub struct BitcoinRpcClient {
    http: reqwest::Client,
    label: String,
    clean_url: reqwest::Url,
    auth: Option<(String, Option<String>)>,
}

impl BitcoinRpcClient {
    /// Build a Bitcoin Core RPC client from a validated [`SafeUrl`].
    ///
    /// # Errors
    ///
    /// [`crate::CatalogError::Http`] if the HTTP client cannot be constructed.
    pub fn new(endpoint: SafeUrl, timeout: Duration) -> Result<Self> {
        let http = build_http_client(timeout)?;
        let label = endpoint.label().to_owned();
        let mut clean_url = endpoint.url().clone();
        let auth = if !clean_url.username().is_empty() || clean_url.password().is_some() {
            let user = clean_url.username().to_owned();
            let pass = clean_url.password().map(str::to_owned);
            let _ = clean_url.set_username("");
            let _ = clean_url.set_password(None);
            Some((user, pass))
        } else {
            None
        };
        Ok(Self {
            http,
            label,
            clean_url,
            auth,
        })
    }

    /// Fetch every height in `heights` from this Bitcoin node.
    pub async fn fetch_heights(&self, heights: &[u32]) -> SourceHeaders {
        let mut unique: Vec<u32> = heights.to_vec();
        unique.sort_unstable();
        unique.dedup();

        let mut headers = BTreeMap::new();
        let mut error: Option<String> = None;

        for h in unique {
            let hash_val = match self.rpc_call(BtcMethod::GetBlockHash, json!([h])).await {
                Ok(v) => v,
                Err(RpcErr::HeightOutOfRange) => continue,
                Err(RpcErr::Other(e)) => {
                    error = Some(e);
                    break;
                }
            };
            let Some(hash_str) = hash_val.as_str() else {
                error = Some("getblockhash did not return a string".into());
                break;
            };
            let Ok(hash_hex) = parse_block_hash(hash_str.as_bytes()) else {
                error = Some("getblockhash returned malformed hash".into());
                break;
            };
            let hdr_val = match self
                .rpc_call(BtcMethod::GetBlockHeader, json!([hash_hex, false]))
                .await
            {
                Ok(v) => v,
                Err(RpcErr::HeightOutOfRange) => continue,
                Err(RpcErr::Other(e)) => {
                    error = Some(e);
                    break;
                }
            };
            let Some(hdr_str) = hdr_val.as_str() else {
                error = Some("getblockheader did not return hex text".into());
                break;
            };
            let Ok(hdr) = BlockHeader::from_hex(hdr_str) else {
                error = Some("getblockheader returned invalid header".into());
                break;
            };
            if !hdr.hash_hex().eq_ignore_ascii_case(&hash_hex) {
                error = Some(format!(
                    "header for block {h} does not hash to reported block hash"
                ));
                break;
            }
            headers.insert(h, hdr);
        }

        SourceHeaders {
            label: self.label.clone(),
            headers,
            error,
        }
    }

    async fn rpc_call(
        &self,
        method: BtcMethod,
        params: Value,
    ) -> std::result::Result<Value, RpcErr> {
        let body = json!({
            "jsonrpc": "1.0",
            "id": "ts",
            "method": method.name(),
            "params": params,
        });
        let mut req = self.http.post(self.clean_url.clone()).json(&body);
        if let Some((user, pass)) = &self.auth {
            req = req.basic_auth(user, pass.as_deref());
        }
        let mut resp = req
            .send()
            .await
            .map_err(|e| RpcErr::Other(transport_text(&e)))?;
        let status = resp.status();
        let bytes = read_capped_body(&mut resp, MAX_RPC_BYTES)
            .await
            .map_err(RpcErr::Other)?;
        // Bitcoin Core returns HTTP 500 with a JSON-RPC error object for code -8.
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes)
            && let Some(err) = v.get("error").filter(|e| !e.is_null())
        {
            let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
            if code == -8 {
                return Err(RpcErr::HeightOutOfRange);
            }
            let msg: String = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect();
            return Err(RpcErr::Other(format!("RPC error ({code}): {msg}")));
        }
        if !status.is_success() {
            return Err(RpcErr::Other(status_note(status.as_u16())));
        }
        let v: Value = serde_json::from_slice(&bytes)
            .map_err(|_| RpcErr::Other("RPC body is not JSON".into()))?;
        v.get("result")
            .filter(|r| !r.is_null())
            .cloned()
            .ok_or_else(|| RpcErr::Other("RPC answer has no result".into()))
    }
}

enum RpcErr {
    HeightOutOfRange,
    Other(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitcoin_rpc_only_allows_read_header_methods() {
        let names: Vec<&str> = BtcMethod::ALL.iter().map(|m| m.name()).collect();
        assert_eq!(names, ["getblockhash", "getblockheader"]);
        for n in &names {
            for banned in ["send", "sign", "wallet", "dump", "import", "create"] {
                assert!(!n.contains(banned), "{n}");
            }
        }
    }
}
