// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! OpenTimestamps calendar client: submitting commitments (`POST /digest`) and
//! upgrading pending proofs (`GET /timestamp/<hex>`).
//!
//! No keys or credentials are ever sent. Redirects are disabled, response
//! bodies are capped at [`MAX_PROOF_BYTES`], and every pending calendar URI is
//! checked against the allowlist before any network request is made.

use std::time::Duration;

use tensorseed_verify::ots::{Attestation, MAX_PROOF_BYTES, Timestamp};

use crate::{CatalogError, Result};

use super::url_policy::{
    SafeUrl, build_http_client, calendar_uri_allowed, read_capped_body, transport_text,
};

const OTS_ACCEPT: &str = "application/vnd.opentimestamps.v1";

/// HTTPS client for OpenTimestamps calendars.
#[derive(Debug, Clone)]
pub struct CalendarClient {
    http: reqwest::Client,
    configured: Vec<SafeUrl>,
}

impl CalendarClient {
    /// Build a calendar client with no redirects and `timeout`.
    ///
    /// `configured` lists the explicitly configured calendars (always
    /// allowlisted alongside the built-in public calendar suffixes).
    ///
    /// # Errors
    ///
    /// [`CatalogError::Http`] if the HTTP client cannot be constructed.
    pub fn new(configured: Vec<SafeUrl>, timeout: Duration) -> Result<Self> {
        let http = build_http_client(timeout)?;
        Ok(Self { http, configured })
    }

    /// Submit a 32-byte `commitment` to `calendar` (`POST <base>/digest`) and
    /// return the parsed, validated [`Timestamp`] subtree.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::Backend`] on HTTP, transport, size, parse, or
    /// allowlist violations in the returned subtree.
    pub async fn submit(&self, calendar: &SafeUrl, commitment: &[u8; 32]) -> Result<Timestamp> {
        let url = format!("{}/digest", calendar.base_trimmed());
        let mut resp = self
            .http
            .post(&url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", OTS_ACCEPT)
            .body(commitment.to_vec())
            .send()
            .await
            .map_err(|e| {
                CatalogError::Backend(format!("{}: {}", calendar.label(), transport_text(&e)))
            })?;
        let status = resp.status();
        if !status.is_success() {
            let code = status.as_u16();
            let note = if (300..400).contains(&code) {
                format!("HTTP {code}: redirects are refused")
            } else {
                format!("HTTP {code}")
            };
            return Err(CatalogError::Backend(format!(
                "{}: {note}",
                calendar.label()
            )));
        }
        let body = read_capped_body(&mut resp, MAX_PROOF_BYTES)
            .await
            .map_err(|e| CatalogError::Backend(format!("{}: {e}", calendar.label())))?;
        let ts = Timestamp::parse_subtree(commitment, &body)
            .map_err(|e| CatalogError::Backend(format!("{}: {e}", calendar.label())))?;
        let leaves = ts.leaves();
        if leaves.is_empty() {
            return Err(CatalogError::Backend(format!(
                "{}: calendar returned no attestations",
                calendar.label()
            )));
        }
        // Refuse a calendar response whose pending URI tries to point outside
        // the allowlist (prevents SSRF poisoning of generated proofs).
        let mut allowed_with_self = self.configured.clone();
        if !allowed_with_self.contains(calendar) {
            allowed_with_self.push(calendar.clone());
        }
        for leaf in leaves {
            if let Attestation::Pending { uri } = leaf.attestation {
                calendar_uri_allowed(uri, &allowed_with_self).map_err(|_| {
                    CatalogError::Backend(format!(
                        "{}: calendar returned a disallowed pending URI",
                        calendar.label()
                    ))
                })?;
            }
        }
        Ok(ts)
    }

    /// Ask the calendar named by `pending_uri` for a completed subtree for
    /// `commitment` (`GET <base>/timestamp/<hex>`).
    ///
    /// Returns `Ok(None)` when the calendar answers HTTP 404 (still pending).
    ///
    /// # Errors
    ///
    /// [`CatalogError::Config`] if `pending_uri` is not on the allowlist (no
    /// network request is sent), or [`CatalogError::Backend`] on transport,
    /// HTTP, size, or parse errors, or if the response has no Bitcoin leaf.
    pub async fn upgrade(&self, pending_uri: &str, commitment: &[u8]) -> Result<Option<Timestamp>> {
        let cal = calendar_uri_allowed(pending_uri, &self.configured)?;
        if commitment.is_empty() || commitment.len() > 64 {
            return Err(CatalogError::Config(
                "calendar commitment must be 1 to 64 bytes".into(),
            ));
        }
        let url = format!(
            "{}/timestamp/{}",
            cal.base_trimmed(),
            hex::encode(commitment)
        );
        let mut resp = self
            .http
            .get(&url)
            .header("Accept", OTS_ACCEPT)
            .send()
            .await
            .map_err(|e| {
                CatalogError::Backend(format!("{}: {}", cal.label(), transport_text(&e)))
            })?;
        let code = resp.status().as_u16();
        if code == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            let note = if (300..400).contains(&code) {
                format!("HTTP {code}: redirects are refused")
            } else {
                format!("HTTP {code}")
            };
            return Err(CatalogError::Backend(format!("{}: {note}", cal.label())));
        }
        let body = read_capped_body(&mut resp, MAX_PROOF_BYTES)
            .await
            .map_err(|e| CatalogError::Backend(format!("{}: {e}", cal.label())))?;
        let ts = Timestamp::parse_subtree(commitment, &body)
            .map_err(|e| CatalogError::Backend(format!("{}: {e}", cal.label())))?;
        let has_btc = ts
            .leaves()
            .iter()
            .any(|l| matches!(l.attestation, Attestation::Bitcoin { .. }));
        if !has_btc {
            return Err(CatalogError::Backend(format!(
                "{}: upgrade response contained no Bitcoin attestation",
                cal.label()
            )));
        }
        Ok(Some(ts))
    }
}
