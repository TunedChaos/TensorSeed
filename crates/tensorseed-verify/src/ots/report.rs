// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! `ts.ots-check/1` report types and verification options.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use crate::claim_check::{Check, Status, check};

use super::header::BlockHeader;

/// Schema identifier for `tensorseed ots verify --json`.
pub const OTS_CHECK_SCHEMA: &str = "ts.ots-check/1";
/// Default minimum agreeing header sources.
pub const DEFAULT_MIN_SOURCES: usize = 2;
/// Default minimum confirmations (attested block plus 5 following blocks).
pub const DEFAULT_MIN_DEPTH: u32 = 6;

/// What kind of document the timestamp covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OtsSubject {
    /// A release `SHA256SUMS` file.
    Release,
    /// A signed catalog `FileAnchor` entry.
    CatalogAnchor,
    /// Any other file or raw digest.
    File,
}

/// Overall classification of a proof verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OtsResult {
    /// At least one Bitcoin attestation verified (and under `--strict`, no
    /// Bitcoin attestation failed).
    Complete,
    /// Only pending calendar attestations; proves nothing until upgraded.
    Pending,
    /// Proof malformed, digest mismatch, Merkle root mismatch, bad proof of
    /// work or difficulty floor, broken link, or disagreeing header sources.
    Failed,
    /// Could not be settled (insufficient depth, too few header sources,
    /// stale difficulty table, or only unknown attestations).
    Inconclusive,
}

impl OtsResult {
    /// CLI exit status (section 7.2): 0 pass, 1 fail (or pending/inconclusive
    /// with `strict`), 2 pending/inconclusive without `strict`.
    #[must_use]
    pub fn exit_code(self, strict: bool) -> u8 {
        match self {
            Self::Complete => 0,
            Self::Failed => 1,
            Self::Pending | Self::Inconclusive => {
                if strict {
                    1
                } else {
                    2
                }
            }
        }
    }

    /// Lowercase text label.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Pending => "pending",
            Self::Failed => "failed",
            Self::Inconclusive => "inconclusive",
        }
    }
}

/// Block headers returned by one header source (explorer or local node).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceHeaders {
    /// Safe display label (`scheme://host[:port]`, never path/query/userinfo).
    pub label: String,
    /// Block headers keyed by height.
    pub headers: BTreeMap<u32, BlockHeader>,
    /// Short error text if this source could not be reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Options controlling proof verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyOptions {
    /// Document subject (`release`, `catalog-anchor`, or `file`).
    pub subject: OtsSubject,
    /// Minimum agreeing header sources required (default 2; 1 for a local node).
    pub min_sources: usize,
    /// Minimum confirmations: attested block `h` plus `min_depth - 1` following blocks.
    pub min_depth: u32,
    /// Fail when any Bitcoin attestation fails, and exit 1 on pending/inconclusive.
    pub strict: bool,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            subject: OtsSubject::File,
            min_sources: DEFAULT_MIN_SOURCES,
            min_depth: DEFAULT_MIN_DEPTH,
            strict: false,
        }
    }
}

/// Earliest verified Bitcoin block that vouches for the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BitcoinMatch {
    /// Block height.
    pub height: u32,
    /// Block hash in display byte order (64 lowercase hex).
    pub block_hash: String,
    /// Header timestamp in Unix seconds (approximate within about two hours).
    pub time_unix: u64,
    /// Header timestamp formatted as RFC 3339 UTC.
    pub time_iso: String,
    /// Consecutive verified blocks starting at `height` (confirmations).
    pub depth: u32,
    /// Safe labels of the header sources that agreed on the chain.
    pub sources: Vec<String>,
}

/// Per-attestation outcome recorded in [`OtsReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AttestationEntry {
    /// A Bitcoin block header attestation.
    Bitcoin {
        /// Attested block height.
        height: u32,
        /// `complete`, `failed`, or `inconclusive`.
        status: String,
        /// Short explanation.
        detail: String,
    },
    /// A pending calendar attestation.
    Pending {
        /// Safe calendar host/origin.
        host: String,
        /// Always `"pending"`.
        status: String,
        /// Short explanation.
        detail: String,
    },
    /// An attestation with an unrecognized tag (kept, never trusted).
    Ignored {
        /// 8-byte tag as 16 lowercase hex characters.
        tag: String,
        /// Always `"ignored"`.
        status: String,
        /// Short explanation.
        detail: String,
    },
}

/// Full `ts.ots-check/1` report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtsReport {
    /// Always [`OTS_CHECK_SCHEMA`] (`"ts.ots-check/1"`).
    pub schema: String,
    /// Subject (`release`, `catalog-anchor`, or `file`).
    pub subject: OtsSubject,
    /// Expected document digest (`sha256:<64 hex>`).
    pub digest: String,
    /// Overall result.
    pub result: OtsResult,
    /// Earliest verified Bitcoin attestation, when `result == Complete`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitcoin: Option<BitcoinMatch>,
    /// Every attestation present in the proof.
    pub attestations: Vec<AttestationEntry>,
    /// Ordered checks: `format`, `digest`, `path`, `header_pow`, `header_floor`,
    /// `header_agreement`, `depth`, `merkle_root`.
    pub checks: Vec<Check>,
    /// Warnings (pending calendars, stale table periods, stray failed branches).
    pub warnings: Vec<String>,
}
