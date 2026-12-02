// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Signed usage receipts (`ts.response-sig/2`, added in 0.4.0).
//!
//! A receipt binds one request to one response: the exact request body
//! (`request_sha256`), method, path, HTTP status, the response body hash,
//! and the token counts the body reports. It is signed by the same
//! response key as `ts.response-sig/1` and checked with Ed25519
//! `verify_strict`.
//!
//! Token counts come from [`extract_usage`], which the signer and every
//! verifier share: a verifier recomputes the usage from the body it was
//! given, and a receipt whose numbers the body does not show fails with
//! [`SigError::UsageMismatch`] even when its signature is valid. A receipt
//! states what the seller reported. It does not prove that the numbers
//! are true or which weights produced the response.
//!
//! Non-streaming responses carry the receipt in the `X-Tensorseed-Receipt`
//! header. Streams say `X-Tensorseed-Receipt: sse-trailer` and end with a
//! `: ts.response-sig/2 ...` comment line, followed (when the seller also
//! signs v1) by exactly one `: ts.response-sig/1 ...` line.

use serde::{Deserialize, Serialize};
use tensorseed_core::hash::{is_lower_hex, sha256_bytes};

use crate::response::{
    Expect, H_CLAIM, H_MODEL, H_REQUEST_ID, H_SIGNATURE, H_SIGNATURE_MODE, RESPONSE_SIG_SCHEMA,
    SigError, SignedFields, check_identity, check_time, check_validity, extract_signed,
    verify_fields, verify_strict_hex,
};

/// First line of the receipt signing message.
pub const RECEIPT_SCHEMA: &str = "ts.response-sig/2";
/// Response header that carries the receipt, `sse-trailer`, or `none`.
pub const H_RECEIPT: &str = "x-tensorseed-receipt";
/// Value of [`H_RECEIPT`] when the receipt is in the SSE trailer.
pub const RECEIPT_SSE_TRAILER: &str = "sse-trailer";
/// Value of [`H_RECEIPT`] when the proxy signed the response without a
/// receipt (a path or method a receipt cannot name).
pub const RECEIPT_NONE: &str = "none";
/// Largest token count a receipt can state: 2^53 minus 1, so JavaScript
/// reads it exactly.
pub const MAX_TOKENS: u64 = (1 << 53) - 1;
/// Longest request path a receipt can name (bytes).
pub const MAX_PATH: usize = 256;
/// Longest SSE line the usage scanner reads (bytes). Longer lines are
/// skipped, so the scanner's memory is bounded.
pub const MAX_SCAN_LINE: usize = 1024 * 1024;
/// Longest receipt header or trailer line accepted (bytes).
pub const MAX_RECEIPT_LINE: usize = 1024;

/// Token counts a response reports. Both are present or both absent when
/// produced by [`extract_usage`]; a receipt writes an absent value as `-`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// `usage.prompt_tokens`.
    pub prompt_tokens: Option<u64>,
    /// `usage.completion_tokens`.
    pub completion_tokens: Option<u64>,
}

impl Usage {
    /// True when the body reported usage.
    #[must_use]
    pub fn reported(&self) -> bool {
        self.prompt_tokens.is_some() && self.completion_tokens.is_some()
    }
}

#[derive(Deserialize)]
struct UsageCarrier {
    #[serde(default)]
    usage: Option<serde_json::Value>,
}

/// Usage of one JSON value (a whole body, or one SSE `data:` event):
/// `usage.prompt_tokens` and `usage.completion_tokens`, both non-negative
/// integers in canonical decimal and at most [`MAX_TOKENS`]. Anything else
/// is "not reported".
fn usage_of_json(bytes: &[u8]) -> Option<Usage> {
    let c: UsageCarrier = serde_json::from_slice(bytes).ok()?;
    let u = c.usage?;
    let n = |k: &str| {
        // serde_json reads `1.0`, `1e3`, `-0`, and integers above u64 as
        // floats or signed values, so only a plain decimal integer passes.
        u.get(k)?.as_u64().filter(|x| *x <= MAX_TOKENS)
    };
    let (p, c) = (n("prompt_tokens")?, n("completion_tokens")?);
    Some(Usage {
        prompt_tokens: Some(p),
        completion_tokens: Some(c),
    })
}

/// Incremental scanner for the usage of an SSE stream: feed it the bytes
/// as they arrive, then call [`UsageScanner::finish`]. The last `data:`
/// event whose JSON reports usage wins; `[DONE]` and other events are
/// ignored. Lines are split at `\n` (a trailing `\r` is dropped). A line
/// longer than [`MAX_SCAN_LINE`] is skipped, so memory stays bounded.
#[derive(Debug, Default)]
pub struct UsageScanner {
    line: Vec<u8>,
    skipping: bool,
    last: Option<Usage>,
}

impl UsageScanner {
    /// A new scanner.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed the next bytes of the stream.
    pub fn feed(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let (chunk, rest, ended) = match memchr_nl(data) {
                Some(i) => (&data[..i], &data[i + 1..], true),
                None => (data, &data[data.len()..], false),
            };
            if !self.skipping {
                if self.line.len() + chunk.len() > MAX_SCAN_LINE {
                    self.line.clear();
                    self.skipping = true;
                } else {
                    self.line.extend_from_slice(chunk);
                }
            }
            if ended {
                if !self.skipping {
                    self.take_line();
                }
                self.line.clear();
                self.skipping = false;
            }
            data = rest;
        }
    }

    fn take_line(&mut self) {
        let mut l = self.line.as_slice();
        if let Some(x) = l.strip_suffix(b"\r") {
            l = x;
        }
        let Some(v) = l.strip_prefix(b"data:") else {
            return;
        };
        let v = v.strip_prefix(b" ").unwrap_or(v);
        // Early return for the common case: an event without a usage key.
        if v == b"[DONE]" || memmem(v, b"\"usage\"").is_none() {
            return;
        }
        if let Some(u) = usage_of_json(v) {
            self.last = Some(u);
        }
    }

    /// The usage of the stream so far. A final line without a newline is
    /// not an event and is ignored.
    #[must_use]
    pub fn finish(&self) -> Usage {
        self.last.unwrap_or_default()
    }
}

fn memchr_nl(b: &[u8]) -> Option<usize> {
    b.iter().position(|&c| c == b'\n')
}

fn memmem(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The usage a response body reports (the normative rule shared by the
/// signer and every verifier). `is_stream` selects the SSE scan.
#[must_use]
pub fn extract_usage(body: &[u8], is_stream: bool) -> Usage {
    if is_stream {
        let mut s = UsageScanner::new();
        s.feed(body);
        return s.finish();
    }
    usage_of_json(body).unwrap_or_default()
}

/// True for a path a receipt can name: starts with `/`, at most
/// [`MAX_PATH`] bytes of `A-Z a-z 0-9 / _ . ~ -`, no query.
#[must_use]
pub fn valid_receipt_path(p: &str) -> bool {
    p.starts_with('/')
        && p.len() <= MAX_PATH
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_.~-".contains(&b))
}

/// True for a method a receipt can name (`GET` or `POST`).
#[must_use]
pub fn valid_receipt_method(m: &str) -> bool {
    matches!(m, "GET" | "POST")
}

/// The signed fields of a receipt, in their wire order. Claim hash,
/// request id, and served model travel in the existing response headers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptFields {
    /// Signing time (RFC 3339 UTC).
    pub timestamp: String,
    /// HTTP method of the request.
    pub method: String,
    /// Request path, without the query.
    pub path: String,
    /// HTTP status of the response.
    pub status: u16,
    /// SHA-256 of the exact request body the proxy received.
    pub request_sha256: String,
    /// SHA-256 of the response body (for a stream, every byte before the
    /// receipt line).
    pub body_sha256: String,
    /// Reported usage.
    #[serde(flatten)]
    pub usage: Usage,
    /// Ed25519 signature (128 lowercase hex).
    pub signature: String,
}

fn tokens_str(t: Option<u64>) -> String {
    t.map_or_else(|| "-".to_string(), |n| n.to_string())
}

/// The canonical `ts.response-sig/2` message: fixed field order, a newline
/// after every line including the last.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn receipt_message(
    claim_sha256: &str,
    request_id: &str,
    served_model_id: &str,
    timestamp: &str,
    method: &str,
    path: &str,
    request_sha256: &str,
    status: u16,
    body_sha256: &str,
    usage: Usage,
) -> String {
    format!(
        "{RECEIPT_SCHEMA}\nclaim_sha256={claim_sha256}\nrequest_id={request_id}\nserved_model_id={served_model_id}\ntimestamp={timestamp}\nmethod={method}\npath={path}\nrequest_sha256={request_sha256}\nstatus={status}\nbody_sha256={body_sha256}\nprompt_tokens={}\ncompletion_tokens={}\n",
        tokens_str(usage.prompt_tokens),
        tokens_str(usage.completion_tokens),
    )
}

impl ReceiptFields {
    /// The signing message of this receipt for a response with these
    /// header values.
    #[must_use]
    pub fn message(&self, claim_sha256: &str, request_id: &str, served_model_id: &str) -> String {
        receipt_message(
            claim_sha256,
            request_id,
            served_model_id,
            &self.timestamp,
            &self.method,
            &self.path,
            &self.request_sha256,
            self.status,
            &self.body_sha256,
            self.usage,
        )
    }

    /// The field list, as the [`H_RECEIPT`] header value and the body of
    /// the SSE trailer line.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "timestamp={} method={} path={} status={} request_sha256={} body_sha256={} prompt_tokens={} completion_tokens={} signature={}",
            self.timestamp,
            self.method,
            self.path,
            self.status,
            self.request_sha256,
            self.body_sha256,
            tokens_str(self.usage.prompt_tokens),
            tokens_str(self.usage.completion_tokens),
            self.signature
        )
    }

    /// The SSE trailer line, with the blank line that ends the event.
    #[must_use]
    pub fn sse_trailer(&self) -> String {
        format!(": {RECEIPT_SCHEMA} {}\n\n", self.line())
    }
}

fn parse_tokens(s: &str) -> Option<Option<u64>> {
    if s == "-" {
        return Some(None);
    }
    let canonical = !s.is_empty()
        && s.len() <= 16
        && s.bytes().all(|b| b.is_ascii_digit())
        && (s == "0" || !s.starts_with('0'));
    if !canonical {
        return None;
    }
    s.parse::<u64>().ok().filter(|n| *n <= MAX_TOKENS).map(Some)
}

const FIELD_ORDER: [&str; 9] = [
    "timestamp",
    "method",
    "path",
    "status",
    "request_sha256",
    "body_sha256",
    "prompt_tokens",
    "completion_tokens",
    "signature",
];

/// Parse a receipt field list (the header value or the trailer line after
/// the schema). Exactly the nine fields in their fixed order, separated by
/// single spaces, each in its one canonical form.
///
/// # Errors
///
/// [`SigError::ReceiptMalformed`] naming the first bad field.
pub fn parse_receipt_line(line: &str) -> Result<ReceiptFields, SigError> {
    let bad = SigError::ReceiptMalformed;
    if line.len() > MAX_RECEIPT_LINE {
        return Err(bad("line too long"));
    }
    let mut vals = [""; 9];
    let mut parts = line.split(' ');
    for (i, name) in FIELD_ORDER.iter().enumerate() {
        let part = parts.next().ok_or(bad("missing fields"))?;
        let v = part
            .strip_prefix(name)
            .and_then(|r| r.strip_prefix('='))
            .ok_or(bad("fields out of order or misspelled"))?;
        vals[i] = v;
    }
    if parts.next().is_some() {
        return Err(bad("extra fields"));
    }
    let [
        timestamp,
        method,
        path,
        status,
        request_sha256,
        body_sha256,
        pt,
        ct,
        signature,
    ] = vals;
    if crate::response::parse_rfc3339(timestamp).is_none() {
        return Err(bad("timestamp"));
    }
    if !valid_receipt_method(method) {
        return Err(bad("method"));
    }
    if !valid_receipt_path(path) {
        return Err(bad("path"));
    }
    let status_ok = status.len() == 3
        && status.bytes().all(|b| b.is_ascii_digit())
        && (b'1'..=b'5').contains(&status.as_bytes()[0]);
    if !status_ok {
        return Err(bad("status"));
    }
    if !is_lower_hex(request_sha256, 64) {
        return Err(bad("request_sha256"));
    }
    if !is_lower_hex(body_sha256, 64) {
        return Err(bad("body_sha256"));
    }
    let prompt_tokens = parse_tokens(pt).ok_or(bad("prompt_tokens"))?;
    let completion_tokens = parse_tokens(ct).ok_or(bad("completion_tokens"))?;
    if !is_lower_hex(signature, 128) {
        return Err(bad("signature"));
    }
    Ok(ReceiptFields {
        timestamp: timestamp.into(),
        method: method.into(),
        path: path.into(),
        status: status.parse().map_err(|_| bad("status"))?,
        request_sha256: request_sha256.into(),
        body_sha256: body_sha256.into(),
        usage: Usage {
            prompt_tokens,
            completion_tokens,
        },
        signature: signature.into(),
    })
}

/// True when `raw` has a line starting with `: ts.response-sig/` (either
/// version) anywhere.
fn has_sig_line(raw: &[u8]) -> bool {
    let m = b": ts.response-sig/";
    raw.windows(m.len())
        .enumerate()
        .any(|(i, w)| w == m && (i == 0 || raw[i - 1] == b'\n'))
}

/// Split a stream that carries a receipt trailer into the bytes the
/// receipt covers and its fields. The receipt line must start a line,
/// close its event with a blank line, and be followed by nothing or by
/// exactly one `ts.response-sig/1` trailer line. The covered bytes must
/// not contain another signature line (no duplicate or reordered
/// trailers).
///
/// # Errors
///
/// [`SigError::Missing`] when the stream has no receipt line (for example
/// a cut stream), [`SigError::ReceiptMalformed`] otherwise.
pub fn split_sse_receipt(raw: &[u8]) -> Result<(&[u8], ReceiptFields), SigError> {
    let marker = format!(": {RECEIPT_SCHEMA} ");
    let m = marker.as_bytes();
    let start = raw
        .windows(m.len())
        .rposition(|w| w == m)
        .ok_or(SigError::Missing("sse receipt trailer"))?;
    if start > 0 && raw[start - 1] != b'\n' {
        return Err(SigError::ReceiptMalformed(
            "receipt line does not start a line",
        ));
    }
    let after = &raw[start + m.len()..];
    let nl = after
        .iter()
        .position(|&b| b == b'\n')
        .ok_or(SigError::ReceiptMalformed("receipt line is not complete"))?;
    let line = std::str::from_utf8(&after[..nl])
        .map_err(|_| SigError::ReceiptMalformed("receipt line is not UTF-8"))?;
    let fields = parse_receipt_line(line)?;
    let rest = after[nl + 1..]
        .strip_prefix(b"\n")
        .ok_or(SigError::ReceiptMalformed(
            "receipt line must end its event",
        ))?;
    if !rest.is_empty() {
        let v1 = format!(": {RESPONSE_SIG_SCHEMA} ");
        let ok = rest.starts_with(v1.as_bytes())
            && rest.ends_with(b"\n\n")
            && !rest[..rest.len() - 2].contains(&b'\n');
        if !ok {
            return Err(SigError::ReceiptMalformed(
                "only one ts.response-sig/1 line may follow the receipt",
            ));
        }
    }
    let covered = &raw[..start];
    if has_sig_line(covered) {
        return Err(SigError::ReceiptMalformed(
            "a signature line comes before the receipt",
        ));
    }
    Ok((covered, fields))
}

/// What the verifier knows about the request, for the receipt checks.
/// Each `None` skips that comparison; the receipt's signature and usage
/// are still checked.
#[derive(Debug, Clone, Default)]
pub struct ReceiptExpect<'a> {
    /// The exact request body that was sent.
    pub request_body: Option<&'a [u8]>,
    /// The HTTP method that was used.
    pub method: Option<&'a str>,
    /// The request path the seller's proxy saw (no query).
    pub path: Option<&'a str>,
    /// The HTTP status that was received.
    pub status: Option<u16>,
    /// Fail a response without a valid receipt
    /// ([`SigError::ReceiptMissing`]).
    pub require: bool,
}

/// A verified receipt and what was compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedReceipt {
    /// The receipt fields.
    #[serde(flatten)]
    pub fields: ReceiptFields,
    /// True when `request_sha256` was compared with the request body sent.
    pub request_checked: bool,
}

/// Check a receipt against the response it came with.
///
/// Order: format, claim, model and request id, time window, body hash,
/// signature (`verify_strict`), usage, method, path, status, request
/// body, then expiry and revocation. Everything after the signature is
/// reported only for receipts the key really signed.
///
/// # Errors
///
/// The first check that fails.
#[allow(clippy::too_many_arguments)]
pub fn verify_receipt(
    f: &ReceiptFields,
    claim_sha256: &str,
    request_id: &str,
    served_model_id: &str,
    covered: &[u8],
    is_stream: bool,
    e: &Expect<'_>,
    rx: &ReceiptExpect<'_>,
) -> Result<(), SigError> {
    check_identity(claim_sha256, request_id, served_model_id, e)?;
    let ts = check_time(&f.timestamp, e, SigError::ReceiptMalformed("timestamp"))?;
    if sha256_bytes(covered) != f.body_sha256 {
        return Err(SigError::BodyHash);
    }
    let msg = f.message(claim_sha256, request_id, served_model_id);
    verify_strict_hex(&e.pubkey, msg.as_bytes(), &f.signature)?;
    if extract_usage(covered, is_stream) != f.usage {
        return Err(SigError::UsageMismatch);
    }
    if rx.method.is_some_and(|m| m != f.method) {
        return Err(SigError::MethodMismatch);
    }
    if rx.path.is_some_and(|p| p != f.path) {
        return Err(SigError::PathMismatch);
    }
    if rx.status.is_some_and(|s| s != f.status) {
        return Err(SigError::StatusMismatch);
    }
    if rx
        .request_body
        .is_some_and(|b| sha256_bytes(b) != f.request_sha256)
    {
        return Err(SigError::RequestMismatch);
    }
    check_validity(ts, e)
}

/// The outcome of [`verify_response`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedResponse {
    /// `X-Tensorseed-Request-Id`.
    pub request_id: String,
    /// `X-Tensorseed-Served-Model`.
    pub served_model_id: String,
    /// The verified `ts.response-sig/1` fields, when the response has them.
    pub v1: Option<SignedFields>,
    /// The verified receipt, when the response has one.
    pub receipt: Option<VerifiedReceipt>,
}

impl VerifiedResponse {
    /// Signing time (the receipt's, else the v1 signature's).
    #[must_use]
    pub fn timestamp(&self) -> &str {
        self.receipt.as_ref().map_or_else(
            || self.v1.as_ref().map_or("", |f| f.timestamp.as_str()),
            |r| r.fields.timestamp.as_str(),
        )
    }

    /// Body hash (the receipt's, else the v1 signature's).
    #[must_use]
    pub fn body_sha256(&self) -> &str {
        self.receipt.as_ref().map_or_else(
            || self.v1.as_ref().map_or("", |f| f.body_sha256.as_str()),
            |r| r.fields.body_sha256.as_str(),
        )
    }
}

fn header<'h>(headers: &'h [(String, String)], name: &str) -> Option<&'h str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim())
}

/// Check every signature a response carries: the `ts.response-sig/1`
/// signature when present and the receipt when present. Both must verify
/// when both are present. A response with neither is
/// [`SigError::Absent`]; one without a receipt fails with
/// [`SigError::ReceiptMissing`] when `rx.require` is set.
///
/// # Errors
///
/// The first check that fails.
pub fn verify_response(
    headers: &[(String, String)],
    body: &[u8],
    e: &Expect<'_>,
    rx: &ReceiptExpect<'_>,
) -> Result<VerifiedResponse, SigError> {
    let has_v1 =
        header(headers, H_SIGNATURE).is_some() || header(headers, H_SIGNATURE_MODE).is_some();
    let receipt_hdr = header(headers, H_RECEIPT).filter(|v| *v != RECEIPT_NONE);
    if !has_v1 && receipt_hdr.is_none() {
        return Err(SigError::Absent);
    }
    let v1 = if has_v1 {
        let (f, signed) = extract_signed(headers, body)?;
        verify_fields(&f, signed, e)?;
        Some(f)
    } else {
        None
    };
    let receipt = match receipt_hdr {
        None => None,
        Some(v) => {
            let claim = header(headers, H_CLAIM).ok_or(SigError::Missing(H_CLAIM))?;
            let rid = header(headers, H_REQUEST_ID).ok_or(SigError::Missing(H_REQUEST_ID))?;
            let model = header(headers, H_MODEL).ok_or(SigError::Missing(H_MODEL))?;
            let is_stream = v == RECEIPT_SSE_TRAILER;
            let (covered, f) = if is_stream {
                split_sse_receipt(body)?
            } else {
                (body, parse_receipt_line(v)?)
            };
            verify_receipt(&f, claim, rid, model, covered, is_stream, e, rx)?;
            Some(VerifiedReceipt {
                fields: f,
                request_checked: rx.request_body.is_some(),
            })
        }
    };
    if rx.require && receipt.is_none() {
        return Err(SigError::ReceiptMissing);
    }
    let (request_id, served_model_id) = match &v1 {
        Some(f) => (f.request_id.clone(), f.served_model_id.clone()),
        None => (
            header(headers, H_REQUEST_ID)
                .unwrap_or_default()
                .to_string(),
            header(headers, H_MODEL).unwrap_or_default().to_string(),
        ),
    };
    Ok(VerifiedResponse {
        request_id,
        served_model_id,
        v1,
        receipt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::fixtures::{claim, response_key};
    use crate::response::{
        DEFAULT_MAX_SKEW_SECS, H_BODY, H_TIMESTAMP, signing_message, sse_trailer,
    };
    use ed25519_dalek::Signer;

    const TS: &str = "2026-12-01T00:00:00Z";
    const REQ: &[u8] = br#"{"model":"org/tiny","messages":[]}"#;
    const JSON_BODY: &[u8] =
        br#"{"id":"c1","usage":{"prompt_tokens":12,"completion_tokens":3,"total_tokens":15}}"#;
    const STREAM: &[u8] = b"data: {\"a\":1}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n";

    fn now() -> i64 {
        crate::response::parse_rfc3339(TS).unwrap()
    }

    fn expect(pubkey: [u8; 32], claim_sha256: &str) -> Expect<'_> {
        Expect {
            pubkey,
            claim_sha256,
            served_model_id: "org/tiny",
            request_id: Some("r1"),
            requested_model: None,
            now_unix: now(),
            max_skew_secs: DEFAULT_MAX_SKEW_SECS,
            claim_expires_unix: None,
            claim_revoked_unix: None,
        }
    }

    fn receipt(body: &[u8], is_stream: bool, status: u16) -> ReceiptFields {
        let c = claim();
        let mut f = ReceiptFields {
            timestamp: TS.into(),
            method: "POST".into(),
            path: "/v1/chat/completions".into(),
            status,
            request_sha256: sha256_bytes(REQ),
            body_sha256: sha256_bytes(body),
            usage: extract_usage(body, is_stream),
            signature: String::new(),
        };
        let msg = f.message(&c.claim_sha256, "r1", "org/tiny");
        f.signature = hex::encode(response_key().sign(msg.as_bytes()).to_bytes());
        f
    }

    fn base_headers(c: &str) -> Vec<(String, String)> {
        vec![
            (H_CLAIM.into(), c.into()),
            (H_REQUEST_ID.into(), "r1".into()),
            (H_MODEL.into(), "org/tiny".into()),
        ]
    }

    fn v1_fields(body: &[u8]) -> SignedFields {
        let c = claim();
        let b = sha256_bytes(body);
        let msg = signing_message(&c.claim_sha256, "r1", "org/tiny", TS, &b);
        SignedFields {
            claim_sha256: c.claim_sha256,
            request_id: "r1".into(),
            served_model_id: "org/tiny".into(),
            timestamp: TS.into(),
            body_sha256: b,
            signature: hex::encode(response_key().sign(msg.as_bytes()).to_bytes()),
        }
    }

    /// A dual-signed JSON response: v1 headers plus the receipt header.
    fn json_response(body: &[u8]) -> Vec<(String, String)> {
        let mut h: Vec<(String, String)> = v1_fields(body)
            .headers()
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        h.push((H_RECEIPT.into(), receipt(body, false, 200).line()));
        h
    }

    /// A dual-signed stream: the receipt line, then the v1 line.
    fn stream_response(events: &[u8]) -> (Vec<(String, String)>, Vec<u8>) {
        let c = claim();
        let mut raw = events.to_vec();
        raw.extend_from_slice(receipt(events, true, 200).sse_trailer().as_bytes());
        raw.extend_from_slice(sse_trailer(&v1_fields(&raw)).as_bytes());
        let mut h = base_headers(&c.claim_sha256);
        h.push((H_SIGNATURE_MODE.into(), "sse-trailer".into()));
        h.push((H_RECEIPT.into(), RECEIPT_SSE_TRAILER.into()));
        (h, raw)
    }

    fn rx() -> ReceiptExpect<'static> {
        ReceiptExpect {
            request_body: Some(REQ),
            method: Some("POST"),
            path: Some("/v1/chat/completions"),
            status: Some(200),
            require: true,
        }
    }

    #[test]
    fn usage_is_read_only_in_its_canonical_form() {
        let u = |s: &str| extract_usage(s.as_bytes(), false);
        let some = |p, c| Usage {
            prompt_tokens: Some(p),
            completion_tokens: Some(c),
        };
        assert_eq!(
            u(r#"{"usage":{"prompt_tokens":1,"completion_tokens":0}}"#),
            some(1, 0)
        );
        assert_eq!(
            u(r#"{"usage":{"prompt_tokens":9007199254740991,"completion_tokens":2}}"#),
            some(MAX_TOKENS, 2)
        );
        for bad in [
            r#"{"usage":{"prompt_tokens":9007199254740992,"completion_tokens":2}}"#,
            r#"{"usage":{"prompt_tokens":1.0,"completion_tokens":2}}"#,
            r#"{"usage":{"prompt_tokens":1e3,"completion_tokens":2}}"#,
            r#"{"usage":{"prompt_tokens":-0,"completion_tokens":2}}"#,
            r#"{"usage":{"prompt_tokens":-1,"completion_tokens":2}}"#,
            r#"{"usage":{"prompt_tokens":"1","completion_tokens":2}}"#,
            r#"{"usage":{"prompt_tokens":1}}"#,
            r#"{"usage":null}"#,
            r#"{"usage":{"prompt_tokens":1,"completion_tokens":2},"usage":{"prompt_tokens":1,"completion_tokens":2}}"#,
            r#"[{"usage":{"prompt_tokens":1,"completion_tokens":2}}]"#,
            "not json",
        ] {
            assert!(!u(bad).reported(), "{bad}");
        }
    }

    #[test]
    fn the_stream_scanner_keeps_the_last_usage_and_bounded_memory() {
        let some = |p, c| Usage {
            prompt_tokens: Some(p),
            completion_tokens: Some(c),
        };
        // Split at every byte: same result as one pass.
        let mut s = UsageScanner::new();
        for b in STREAM {
            s.feed(std::slice::from_ref(b));
        }
        assert_eq!(s.finish(), some(7, 2));
        assert_eq!(extract_usage(STREAM, true), some(7, 2));
        // Two usage events: the last wins, even if an event without usage
        // follows it.
        let two = b"data: {\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":1}}\n\ndata: {\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":6}}\n\ndata: {\"a\":1}\n\ndata: [DONE]\n\n";
        assert_eq!(extract_usage(two, true), some(5, 6));
        // Usage only in an earlier event still counts; none at all is "-".
        assert_eq!(
            extract_usage(b"data: {\"a\":1}\n\ndata: [DONE]\n\n", true),
            Usage::default()
        );
        // CRLF and "data:" without a space.
        assert_eq!(
            extract_usage(
                b"data:{\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":4}}\r\n\r\n",
                true
            ),
            some(3, 4)
        );
        // A line over the limit is skipped, the next one is read.
        let mut long =
            b"data: {\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":9},\"x\":\"".to_vec();
        long.extend(std::iter::repeat_n(b'a', MAX_SCAN_LINE));
        long.extend_from_slice(b"\"}\n\n");
        let mut s = UsageScanner::new();
        s.feed(&long);
        assert_eq!(s.finish(), Usage::default());
        assert!(s.line.capacity() <= 2 * MAX_SCAN_LINE);
        s.feed(b"data: {\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":1}}\n");
        assert_eq!(s.finish(), some(2, 1));
        // An unterminated last line is not an event.
        assert_eq!(
            extract_usage(
                b"data: {\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":1}}",
                true
            ),
            Usage::default()
        );
    }

    #[test]
    fn receipt_lines_have_one_form() {
        let f = receipt(JSON_BODY, false, 200);
        let line = f.line();
        assert_eq!(parse_receipt_line(&line).unwrap(), f);
        let swap = |from: &str, to: &str| {
            assert!(line.contains(from), "{from}");
            line.replacen(from, to, 1)
        };
        let bad = [
            swap("prompt_tokens=12", "prompt_tokens=012"),
            swap("prompt_tokens=12", "prompt_tokens=+12"),
            swap("prompt_tokens=12", "prompt_tokens=1e1"),
            swap("prompt_tokens=12", "prompt_tokens=9007199254740992"),
            swap("prompt_tokens=12", "prompt_tokens="),
            swap("status=200", "status=600"),
            swap("status=200", "status=20"),
            swap("method=POST", "method=PUT"),
            swap("method=POST", "method=post"),
            swap("path=/v1/chat/completions", "path=/v1/chat/completions?x=1"),
            swap("path=/v1/chat/completions", "path=v1/chat"),
            swap(
                &format!("signature={}", &f.signature[..4]),
                &format!("signature={}", f.signature[..4].to_uppercase()),
            ),
            swap("request_sha256=", "request_sha256=A"),
            swap(" method=", "  method="),
            format!("{line} extra=1"),
            line.replacen(
                "method=POST path=/v1/chat/completions",
                "path=/v1/chat/completions method=POST",
                1,
            ),
            line.replacen(" status=200", "", 1),
        ];
        for b in bad {
            assert!(
                matches!(parse_receipt_line(&b), Err(SigError::ReceiptMalformed(_))),
                "{b}"
            );
        }
        assert!(parse_receipt_line(&"x".repeat(MAX_RECEIPT_LINE + 1)).is_err());
        let none = ReceiptFields {
            usage: Usage::default(),
            ..f
        };
        assert!(none.line().contains("prompt_tokens=- completion_tokens=-"));
        assert_eq!(parse_receipt_line(&none.line()).unwrap(), none);
    }

    #[test]
    fn json_receipts_verify_and_bind_the_request() {
        let c = claim();
        let pk = c.response_pubkey().unwrap();
        let e = expect(pk, &c.claim_sha256);
        let h = json_response(JSON_BODY);
        let v = verify_response(&h, JSON_BODY, &e, &rx()).unwrap();
        let r = v.receipt.unwrap();
        assert!(v.v1.is_some() && r.request_checked);
        assert_eq!(r.fields.usage.prompt_tokens, Some(12));
        assert_eq!(r.fields.usage.completion_tokens, Some(3));

        let check = |rx: ReceiptExpect<'_>| verify_response(&h, JSON_BODY, &e, &rx).map(|_| ());
        assert_eq!(
            check(ReceiptExpect {
                request_body: Some(b"{}"),
                ..rx()
            }),
            Err(SigError::RequestMismatch)
        );
        assert_eq!(
            check(ReceiptExpect {
                path: Some("/v1/completions"),
                ..rx()
            }),
            Err(SigError::PathMismatch)
        );
        assert_eq!(
            check(ReceiptExpect {
                method: Some("GET"),
                ..rx()
            }),
            Err(SigError::MethodMismatch)
        );
        assert_eq!(
            check(ReceiptExpect {
                status: Some(400),
                ..rx()
            }),
            Err(SigError::StatusMismatch)
        );
        // Nothing to compare against: the signature and usage still count.
        check(ReceiptExpect::default()).unwrap();
    }

    #[test]
    fn tampered_receipts_fail() {
        let c = claim();
        let pk = c.response_pubkey().unwrap();
        let e = expect(pk, &c.claim_sha256);
        let h = json_response(JSON_BODY);
        let set_receipt = |line: String| {
            let mut h = h.clone();
            h.retain(|(k, _)| k != H_RECEIPT);
            h.push((H_RECEIPT.into(), line));
            h
        };
        let line = receipt(JSON_BODY, false, 200).line();
        // An edited token count, status, or path breaks the signature.
        for (from, to) in [
            ("prompt_tokens=12", "prompt_tokens=13"),
            ("status=200", "status=201"),
            ("path=/v1/chat/completions", "path=/v1/completions"),
        ] {
            let h = set_receipt(line.replacen(from, to, 1));
            assert_eq!(
                verify_response(&h, JSON_BODY, &e, &rx()),
                Err(SigError::BadSignature),
                "{from}"
            );
        }
        // A genuine signature over usage the body does not show.
        let other = br#"{"id":"c1","usage":{"prompt_tokens":99,"completion_tokens":3}}"#;
        let mut f = receipt(other, false, 200);
        f.body_sha256 = sha256_bytes(JSON_BODY);
        let msg = f.message(&c.claim_sha256, "r1", "org/tiny");
        f.signature = hex::encode(response_key().sign(msg.as_bytes()).to_bytes());
        assert_eq!(
            verify_response(&set_receipt(f.line()), JSON_BODY, &e, &rx()),
            Err(SigError::UsageMismatch)
        );
        // A v1 signature presented as a receipt, and the reverse.
        let v1 = v1_fields(JSON_BODY);
        let mut f = receipt(JSON_BODY, false, 200);
        f.signature = v1.signature.clone();
        assert_eq!(
            verify_response(&set_receipt(f.line()), JSON_BODY, &e, &rx()),
            Err(SigError::BadSignature)
        );
        let mut h2 = h.clone();
        for (k, v) in &mut h2 {
            if k == H_SIGNATURE {
                *v = receipt(JSON_BODY, false, 200).signature;
            }
        }
        assert_eq!(
            verify_response(&h2, JSON_BODY, &e, &rx()),
            Err(SigError::BadSignature)
        );
        // A changed body fails both.
        assert_eq!(
            verify_response(&h, b"{}", &e, &rx()),
            Err(SigError::BodyHash)
        );
    }

    #[test]
    fn receipts_can_be_required() {
        let c = claim();
        let pk = c.response_pubkey().unwrap();
        let e = expect(pk, &c.claim_sha256);
        let mut v1_only = json_response(JSON_BODY);
        v1_only.retain(|(k, _)| k != H_RECEIPT);
        assert_eq!(
            verify_response(&v1_only, JSON_BODY, &e, &rx()),
            Err(SigError::ReceiptMissing)
        );
        let lax = ReceiptExpect {
            require: false,
            ..rx()
        };
        let v = verify_response(&v1_only, JSON_BODY, &e, &lax).unwrap();
        assert!(v.receipt.is_none() && v.v1.is_some());
        v1_only.push((H_RECEIPT.into(), RECEIPT_NONE.into()));
        assert_eq!(
            verify_response(&v1_only, JSON_BODY, &e, &rx()),
            Err(SigError::ReceiptMissing)
        );
        // A receipt alone (`--receipts v2`) verifies without v1 headers.
        let mut v2_only = base_headers(&c.claim_sha256);
        v2_only.push((H_RECEIPT.into(), receipt(JSON_BODY, false, 200).line()));
        let v = verify_response(&v2_only, JSON_BODY, &e, &rx()).unwrap();
        assert!(v.v1.is_none() && v.receipt.is_some());
        assert_eq!(v.timestamp(), TS);
        // Neither form: unsigned.
        assert_eq!(
            verify_response(&base_headers(&c.claim_sha256), JSON_BODY, &e, &lax),
            Err(SigError::Absent)
        );
        // A receipt without the claim header.
        let mut no_claim = v2_only.clone();
        no_claim.retain(|(k, _)| k != H_CLAIM);
        assert_eq!(
            verify_response(&no_claim, JSON_BODY, &e, &rx()),
            Err(SigError::Missing(H_CLAIM))
        );
        let _ = (H_BODY, H_TIMESTAMP);
    }

    #[test]
    fn streams_carry_both_trailers() {
        let c = claim();
        let pk = c.response_pubkey().unwrap();
        let e = expect(pk, &c.claim_sha256);
        let (h, raw) = stream_response(STREAM);
        let v = verify_response(&h, &raw, &e, &rx()).unwrap();
        let r = v.receipt.unwrap();
        assert_eq!(r.fields.usage.prompt_tokens, Some(7));
        assert!(v.v1.is_some());
        // The v1 signature alone still verifies (what a 0.3 verifier reads).
        let (f, signed) = extract_signed(&h, &raw).unwrap();
        verify_fields(&f, signed, &e).unwrap();

        let text = String::from_utf8(raw.clone()).unwrap();
        let v2_at = text.find(": ts.response-sig/2 ").unwrap();
        let v1_at = text.find(": ts.response-sig/1 ").unwrap();
        let v2_line = &text[v2_at..v1_at];
        let v1_line = &text[v1_at..];
        let receipt_only = |raw: &str| {
            let mut h = h.clone();
            h.retain(|(k, _)| k != H_SIGNATURE_MODE);
            verify_response(&h, raw.as_bytes(), &e, &rx()).map(|_| ())
        };
        // Duplicate receipt lines, receipt after v1, two v1 lines after it.
        let dup = format!("{}{v2_line}{v2_line}", &text[..v2_at]);
        assert!(matches!(
            receipt_only(&dup),
            Err(SigError::ReceiptMalformed(_))
        ));
        let after = format!("{}{v1_line}{v2_line}", &text[..v2_at]);
        assert!(matches!(
            receipt_only(&after),
            Err(SigError::ReceiptMalformed(_))
        ));
        let two_v1 = format!("{text}{v1_line}");
        assert!(matches!(
            receipt_only(&two_v1),
            Err(SigError::ReceiptMalformed(_))
        ));
        // Not at the start of a line.
        let glued = format!("{}x{}", &text[..v2_at], &text[v2_at..]);
        assert!(matches!(
            receipt_only(&glued),
            Err(SigError::ReceiptMalformed(_))
        ));
        // A cut stream has no receipt.
        let cut = &text[..v2_at];
        assert_eq!(
            receipt_only(cut),
            Err(SigError::Missing("sse receipt trailer"))
        );
        // Dropping an event breaks the receipt.
        let dropped = text.replacen("data: {\"a\":1}\n\n", "", 1);
        assert_eq!(receipt_only(&dropped), Err(SigError::BodyHash));
        // Receipt alone (v2 mode) verifies.
        receipt_only(&text[..v1_at]).unwrap();
        // A stream without usage says "-" and verifies.
        let (h2, raw2) = stream_response(b"data: {\"a\":1}\n\ndata: [DONE]\n\n");
        let v = verify_response(&h2, &raw2, &e, &rx()).unwrap();
        assert!(!v.receipt.unwrap().fields.usage.reported());
    }

    #[test]
    fn strict_checks_reject_small_order_keys_and_non_canonical_s() {
        let c = claim();
        // The identity point is a small-order key: with R = identity and
        // s = 0, the plain Ed25519 equation holds for every message.
        let mut weak = [0u8; 32];
        weak[0] = 1;
        let mut forged = [0u8; 64];
        forged[0] = 1;
        let forged = hex::encode(forged);
        let vk = ed25519_dalek::VerifyingKey::from_bytes(&weak).unwrap();
        let sig = ed25519_dalek::Signature::from_bytes(
            &hex::decode(&forged).unwrap().try_into().unwrap(),
        );
        // The non-strict check accepts it; the strict one does not.
        assert!(ed25519_dalek::Verifier::verify(&vk, b"anything", &sig).is_ok());

        let e = expect(weak, &c.claim_sha256);
        let mut f = receipt(JSON_BODY, false, 200);
        f.signature = forged.clone();
        let mut h = base_headers(&c.claim_sha256);
        h.push((H_RECEIPT.into(), f.line()));
        assert_eq!(
            verify_response(&h, JSON_BODY, &e, &rx()),
            Err(SigError::BadSignature)
        );
        let mut v1 = v1_fields(JSON_BODY);
        v1.signature = forged;
        assert_eq!(
            verify_fields(&v1, JSON_BODY, &e),
            Err(SigError::BadSignature)
        );

        // s + l is the same signature with a non-canonical s.
        let pk = c.response_pubkey().unwrap();
        let e = expect(pk, &c.claim_sha256);
        let add_l = |sig_hex: &str| {
            const L: [u8; 32] = [
                0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9,
                0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
            ];
            let mut b = hex::decode(sig_hex).unwrap();
            let mut carry = 0u16;
            for i in 0..32 {
                let x = u16::from(b[32 + i]) + u16::from(L[i]) + carry;
                b[32 + i] = (x & 0xff) as u8;
                carry = x >> 8;
            }
            assert_eq!(carry, 0);
            hex::encode(b)
        };
        let mut f = receipt(JSON_BODY, false, 200);
        f.signature = add_l(&f.signature);
        let mut h = base_headers(&c.claim_sha256);
        h.push((H_RECEIPT.into(), f.line()));
        assert_eq!(
            verify_response(&h, JSON_BODY, &e, &rx()),
            Err(SigError::BadSignature)
        );
        let mut v1 = v1_fields(JSON_BODY);
        v1.signature = add_l(&v1.signature);
        assert_eq!(
            verify_fields(&v1, JSON_BODY, &e),
            Err(SigError::BadSignature)
        );
    }

    #[test]
    fn labels_are_stable() {
        for (e, l) in [
            (SigError::ReceiptMissing, "receipt_missing"),
            (SigError::ReceiptMalformed("x"), "receipt_malformed"),
            (SigError::RequestMismatch, "request_mismatch"),
            (SigError::MethodMismatch, "method_mismatch"),
            (SigError::PathMismatch, "path_mismatch"),
            (SigError::StatusMismatch, "status_mismatch"),
            (SigError::UsageMismatch, "usage_mismatch"),
        ] {
            assert_eq!(e.label(), l);
        }
    }
}
