// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Pure OpenTimestamps verification and `ts.ots-check/1` report assembly
//! (docs/plans/0.4.4.md, sections 5.2 and 7.3).
//!
//! Nothing in this module performs I/O or reads the clock. Callers fetch the
//! headers listed by [`required_heights`] from header sources or a Bitcoin
//! node and hand them to [`verify_proof`] or [`verify_bytes`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tensorseed_core::time::rfc3339;

pub use crate::claim_check::{Check, Status, check};

use super::header::{BlockHeader, FloorStatus, check_floor};
use super::proof::{Attestation, DetachedProof};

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

/// Block heights a verifier needs to fetch for `proof` at `min_depth`.
#[must_use]
pub fn required_heights(proof: &DetachedProof, min_depth: u32) -> Vec<u32> {
    let depth = min_depth.max(1);
    let mut out = Vec::new();
    for h in proof.bitcoin_heights() {
        for k in 0..depth {
            if let Some(target) = h.checked_add(k) {
                out.push(target);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Parse `proof_bytes` and run [`verify_proof`].
#[must_use]
pub fn verify_bytes(
    expected_digest: &[u8; 32],
    proof_bytes: &[u8],
    sources: &[SourceHeaders],
    opts: &VerifyOptions,
) -> OtsReport {
    match DetachedProof::parse(proof_bytes) {
        Ok(proof) => verify_proof(expected_digest, &proof, sources, opts),
        Err(e) => OtsReport {
            schema: OTS_CHECK_SCHEMA.into(),
            subject: opts.subject,
            digest: fmt_digest(expected_digest),
            result: OtsResult::Failed,
            bitcoin: None,
            attestations: Vec::new(),
            checks: vec![
                check("format", Status::Fail, e.to_string()),
                check("digest", Status::Skip, "proof could not be parsed"),
                check("path", Status::Skip, "proof could not be parsed"),
                check("header_pow", Status::Skip, "proof could not be parsed"),
                check("header_floor", Status::Skip, "proof could not be parsed"),
                check(
                    "header_agreement",
                    Status::Skip,
                    "proof could not be parsed",
                ),
                check("depth", Status::Skip, "proof could not be parsed"),
                check("merkle_root", Status::Skip, "proof could not be parsed"),
            ],
            warnings: Vec::new(),
        },
    }
}

/// Verify a parsed `proof` against `expected_digest` and fetched `sources`.
#[must_use]
pub fn verify_proof(
    expected_digest: &[u8; 32],
    proof: &DetachedProof,
    sources: &[SourceHeaders],
    opts: &VerifyOptions,
) -> OtsReport {
    let digest_str = fmt_digest(expected_digest);
    let min_sources = opts.min_sources.max(1);
    let min_depth = opts.min_depth.max(1);

    if &proof.file_digest != expected_digest {
        return OtsReport {
            schema: OTS_CHECK_SCHEMA.into(),
            subject: opts.subject,
            digest: digest_str,
            result: OtsResult::Failed,
            bitcoin: None,
            attestations: Vec::new(),
            checks: vec![
                check("format", Status::Pass, "valid SHA-256 detached OTS proof"),
                check(
                    "digest",
                    Status::Fail,
                    format!(
                        "proof is for {}, not {}",
                        fmt_digest(&proof.file_digest),
                        fmt_digest(expected_digest)
                    ),
                ),
                check("path", Status::Skip, "file digest mismatch"),
                check("header_pow", Status::Skip, "file digest mismatch"),
                check("header_floor", Status::Skip, "file digest mismatch"),
                check("header_agreement", Status::Skip, "file digest mismatch"),
                check("depth", Status::Skip, "file digest mismatch"),
                check("merkle_root", Status::Skip, "file digest mismatch"),
            ],
            warnings: Vec::new(),
        };
    }

    let mut attestations = Vec::new();
    let mut warnings = Vec::new();
    let mut pending_count = 0usize;
    let mut evals = Vec::new();

    for leaf in proof.leaves() {
        match leaf.attestation {
            Attestation::Bitcoin { height } => {
                let ev = eval_bitcoin(*height, leaf.msg, sources, min_sources, min_depth);
                attestations.push(AttestationEntry::Bitcoin {
                    height: *height,
                    status: ev.status_label().into(),
                    detail: ev.summary.clone(),
                });
                evals.push(ev);
            }
            Attestation::Pending { uri } => {
                pending_count += 1;
                attestations.push(AttestationEntry::Pending {
                    host: safe_host(uri),
                    status: "pending".into(),
                    detail: "calendar commitment not yet upgraded to Bitcoin".into(),
                });
            }
            Attestation::Unknown { tag, payload } => {
                attestations.push(AttestationEntry::Ignored {
                    tag: hex::encode(tag),
                    status: "ignored".into(),
                    detail: format!(
                        "unrecognized attestation tag ({} byte payload), ignored",
                        payload.len()
                    ),
                });
            }
        }
    }

    if evals.is_empty() {
        let (result, reason) = if pending_count > 0 {
            warnings.push(format!(
                "pending at {pending_count} {}",
                plural(pending_count, "calendar", "calendars")
            ));
            (OtsResult::Pending, "proof is pending")
        } else {
            warnings.push("proof has no Bitcoin or pending attestations".into());
            (OtsResult::Inconclusive, "proof has no Bitcoin attestations")
        };
        return OtsReport {
            schema: OTS_CHECK_SCHEMA.into(),
            subject: opts.subject,
            digest: digest_str,
            result,
            bitcoin: None,
            attestations,
            checks: vec![
                check("format", Status::Pass, "valid SHA-256 detached OTS proof"),
                check("digest", Status::Pass, "proof matches expected SHA-256"),
                check(
                    "path",
                    Status::Pass,
                    "all operations executed within limits",
                ),
                check("header_pow", Status::Skip, reason),
                check("header_floor", Status::Skip, reason),
                check("header_agreement", Status::Skip, reason),
                check("depth", Status::Skip, reason),
                check("merkle_root", Status::Skip, reason),
            ],
            warnings,
        };
    }

    let mut best_complete: Option<&BitcoinEval> = None;
    let mut failed_evals: Vec<&BitcoinEval> = Vec::new();
    let mut inconclusive_evals: Vec<&BitcoinEval> = Vec::new();

    for ev in &evals {
        match &ev.outcome {
            EvalOutcome::Complete(m) => {
                let replace = match best_complete {
                    None => true,
                    Some(cur) => {
                        let EvalOutcome::Complete(cm) = &cur.outcome else {
                            unreachable!()
                        };
                        (m.time_unix, m.height) < (cm.time_unix, cm.height)
                    }
                };
                if replace {
                    best_complete = Some(ev);
                }
            }
            EvalOutcome::Failed => failed_evals.push(ev),
            EvalOutcome::Inconclusive => inconclusive_evals.push(ev),
        }
    }

    if let Some(winner) = best_complete {
        let EvalOutcome::Complete(matched) = &winner.outcome else {
            unreachable!()
        };
        warnings.extend(winner.warnings.iter().cloned());
        if pending_count > 0 {
            warnings.push(format!(
                "also pending at {pending_count} {}",
                plural(pending_count, "calendar", "calendars")
            ));
        }
        for bad in &failed_evals {
            warnings.push(format!(
                "Bitcoin attestation for block {} failed: {}",
                bad.height, bad.summary
            ));
        }
        if !failed_evals.is_empty() && opts.strict {
            let first_bad = failed_evals[0];
            return OtsReport {
                schema: OTS_CHECK_SCHEMA.into(),
                subject: opts.subject,
                digest: digest_str,
                result: OtsResult::Failed,
                bitcoin: None,
                attestations,
                checks: build_checks(first_bad),
                warnings,
            };
        }
        return OtsReport {
            schema: OTS_CHECK_SCHEMA.into(),
            subject: opts.subject,
            digest: digest_str,
            result: OtsResult::Complete,
            bitcoin: Some(matched.clone()),
            attestations,
            checks: build_checks(winner),
            warnings,
        };
    }

    // No Bitcoin attestation passed.
    if let Some(first_bad) = failed_evals.first() {
        warnings.extend(first_bad.warnings.iter().cloned());
        if pending_count > 0 {
            warnings.push(format!(
                "pending at {pending_count} {}",
                plural(pending_count, "calendar", "calendars")
            ));
        }
        return OtsReport {
            schema: OTS_CHECK_SCHEMA.into(),
            subject: opts.subject,
            digest: digest_str,
            result: OtsResult::Failed,
            bitcoin: None,
            attestations,
            checks: build_checks(first_bad),
            warnings,
        };
    }

    let first_inc = inconclusive_evals[0];
    warnings.extend(first_inc.warnings.iter().cloned());
    if pending_count > 0 {
        warnings.push(format!(
            "pending at {pending_count} {}",
            plural(pending_count, "calendar", "calendars")
        ));
    }
    OtsReport {
        schema: OTS_CHECK_SCHEMA.into(),
        subject: opts.subject,
        digest: digest_str,
        result: OtsResult::Inconclusive,
        bitcoin: None,
        attestations,
        checks: build_checks(first_inc),
        warnings,
    }
}

enum EvalOutcome {
    Complete(BitcoinMatch),
    Failed,
    Inconclusive,
}

struct BitcoinEval {
    height: u32,
    outcome: EvalOutcome,
    summary: String,
    warnings: Vec<String>,
    header_pow: Check,
    header_floor: Check,
    header_agreement: Check,
    depth: Check,
    merkle_root: Check,
}

impl BitcoinEval {
    fn status_label(&self) -> &'static str {
        match self.outcome {
            EvalOutcome::Complete(_) => "complete",
            EvalOutcome::Failed => "failed",
            EvalOutcome::Inconclusive => "inconclusive",
        }
    }
}

fn build_checks(ev: &BitcoinEval) -> Vec<Check> {
    vec![
        check("format", Status::Pass, "valid SHA-256 detached OTS proof"),
        check("digest", Status::Pass, "proof matches expected SHA-256"),
        check(
            "path",
            Status::Pass,
            "all operations executed within limits",
        ),
        ev.header_pow.clone(),
        ev.header_floor.clone(),
        ev.header_agreement.clone(),
        ev.depth.clone(),
        ev.merkle_root.clone(),
    ]
}

fn agreed_at<'a>(
    height: u32,
    sources: &'a [SourceHeaders],
    min_sources: usize,
) -> std::result::Result<(BlockHeader, Vec<&'a str>), AgreeError> {
    let mut found: Vec<(&'a str, BlockHeader)> = Vec::new();
    for s in sources {
        if let Some(hdr) = s.headers.get(&height) {
            found.push((s.label.as_str(), *hdr));
        }
    }
    if found.len() > 1 {
        let first = found[0].1;
        if found.iter().any(|(_, h)| *h != first) {
            return Err(AgreeError::Disagree { height });
        }
    }
    if found.len() < min_sources {
        return Err(AgreeError::TooFew {
            height,
            got: found.len(),
            need: min_sources,
        });
    }
    let hdr = found[0].1;
    let labels = found.into_iter().map(|(l, _)| l).collect();
    Ok((hdr, labels))
}

enum AgreeError {
    Disagree {
        height: u32,
    },
    TooFew {
        height: u32,
        got: usize,
        need: usize,
    },
}

fn eval_bitcoin(
    height: u32,
    leaf_msg: &[u8],
    sources: &[SourceHeaders],
    min_sources: usize,
    min_depth: u32,
) -> BitcoinEval {
    let mut ev = BitcoinEval {
        height,
        outcome: EvalOutcome::Inconclusive,
        summary: String::new(),
        warnings: Vec::new(),
        header_pow: check("header_pow", Status::Skip, "not checked"),
        header_floor: check("header_floor", Status::Skip, "not checked"),
        header_agreement: check("header_agreement", Status::Skip, "not checked"),
        depth: check("depth", Status::Skip, "not checked"),
        merkle_root: check("merkle_root", Status::Skip, "not checked"),
    };

    let (hdr0, labels0) = match agreed_at(height, sources, min_sources) {
        Ok(v) => v,
        Err(AgreeError::Disagree { height: h }) => {
            let msg = format!("header sources disagree on block {h}");
            ev.header_agreement = check("header_agreement", Status::Fail, msg.clone());
            ev.summary = msg;
            ev.outcome = EvalOutcome::Failed;
            return ev;
        }
        Err(AgreeError::TooFew {
            height: h,
            got,
            need,
        }) => {
            let msg =
                format!("only {got} of {need} required header sources answered for block {h}");
            ev.header_agreement = check("header_agreement", Status::Warn, msg.clone());
            ev.summary = msg;
            ev.outcome = EvalOutcome::Inconclusive;
            return ev;
        }
    };

    if let Err(e) = hdr0.check_pow() {
        let msg = format!("block {height}: {e}");
        ev.header_pow = check("header_pow", Status::Fail, msg.clone());
        ev.summary = msg;
        ev.outcome = EvalOutcome::Failed;
        return ev;
    }

    let mut max_extended: u32 = 0;
    let mut stale_msg: Option<String> = None;
    match check_floor(height, hdr0.bits()) {
        Ok(FloorStatus::InTable) => {}
        Ok(FloorStatus::Extended(p)) => max_extended = max_extended.max(p),
        Err(e) if e.is_inconclusive() => stale_msg = Some(e.to_string()),
        Err(e) => {
            let msg = format!("block {height}: {e}");
            ev.header_pow = check("header_pow", Status::Pass, "block header meets target");
            ev.header_floor = check("header_floor", Status::Fail, msg.clone());
            ev.summary = msg;
            ev.outcome = EvalOutcome::Failed;
            return ev;
        }
    }

    // Check Merkle root early: a mismatch is a definite failure even if the
    // block is young or the difficulty table is stale.
    if leaf_msg.len() != 32 || leaf_msg != &hdr0.merkle_root()[..] {
        let msg = format!("proof message does not match Merkle root of block {height}");
        ev.header_pow = check("header_pow", Status::Pass, "block header meets target");
        ev.header_floor = if let Some(sm) = &stale_msg {
            check("header_floor", Status::Warn, sm.clone())
        } else {
            check("header_floor", Status::Pass, "bits meet difficulty floor")
        };
        ev.header_agreement = check(
            "header_agreement",
            Status::Pass,
            format!("{} source(s) agreed on block {height}", labels0.len()),
        );
        ev.merkle_root = check("merkle_root", Status::Fail, msg.clone());
        ev.summary = msg;
        ev.outcome = EvalOutcome::Failed;
        return ev;
    }

    if let Some(sm) = stale_msg {
        ev.header_pow = check("header_pow", Status::Pass, "block header meets target");
        ev.header_floor = check("header_floor", Status::Warn, sm.clone());
        ev.header_agreement = check(
            "header_agreement",
            Status::Pass,
            format!("{} source(s) agreed on block {height}", labels0.len()),
        );
        ev.merkle_root = check(
            "merkle_root",
            Status::Pass,
            format!("matches Merkle root of block {height}"),
        );
        ev.warnings.push(sm.clone());
        ev.summary = sm;
        ev.outcome = EvalOutcome::Inconclusive;
        return ev;
    }

    // Walk the depth chain: blocks height + 1 .. height + min_depth.
    let mut prev = hdr0;
    for k in 1..min_depth {
        let Some(h_k) = height.checked_add(k) else {
            let msg = "block height overflow while checking depth".to_string();
            ev.depth = check("depth", Status::Fail, msg.clone());
            ev.summary = msg;
            ev.outcome = EvalOutcome::Failed;
            return ev;
        };
        let (hdr_k, _) = match agreed_at(h_k, sources, min_sources) {
            Ok(v) => v,
            Err(AgreeError::Disagree { height: bad_h }) => {
                let msg = format!("header sources disagree on block {bad_h}");
                ev.header_pow = check("header_pow", Status::Pass, "checked headers meet target");
                ev.header_floor = check("header_floor", Status::Pass, "checked headers meet floor");
                ev.header_agreement = check("header_agreement", Status::Fail, msg.clone());
                ev.merkle_root = check(
                    "merkle_root",
                    Status::Pass,
                    format!("matches Merkle root of block {height}"),
                );
                ev.summary = msg;
                ev.outcome = EvalOutcome::Failed;
                return ev;
            }
            Err(AgreeError::TooFew { .. }) => {
                let msg = format!("block {height} has depth {k}, need {min_depth}");
                ev.header_pow = check("header_pow", Status::Pass, "checked headers meet target");
                ev.header_floor = floor_check(max_extended);
                ev.header_agreement = check(
                    "header_agreement",
                    Status::Pass,
                    format!("{} source(s) agreed on available headers", labels0.len()),
                );
                ev.depth = check("depth", Status::Warn, msg.clone());
                ev.merkle_root = check(
                    "merkle_root",
                    Status::Pass,
                    format!("matches Merkle root of block {height}"),
                );
                if max_extended > 0 {
                    ev.warnings.push(format!(
                        "difficulty table is {max_extended} {} behind block {height}",
                        plural(max_extended as usize, "period", "periods")
                    ));
                }
                ev.summary = msg;
                ev.outcome = EvalOutcome::Inconclusive;
                return ev;
            }
        };

        if let Err(e) = hdr_k.check_pow() {
            let msg = format!("block {h_k}: {e}");
            ev.header_pow = check("header_pow", Status::Fail, msg.clone());
            ev.summary = msg;
            ev.outcome = EvalOutcome::Failed;
            return ev;
        }
        match check_floor(h_k, hdr_k.bits()) {
            Ok(FloorStatus::InTable) => {}
            Ok(FloorStatus::Extended(p)) => max_extended = max_extended.max(p),
            Err(e) if e.is_inconclusive() => {
                let sm = e.to_string();
                ev.header_pow = check("header_pow", Status::Pass, "checked headers meet target");
                ev.header_floor = check("header_floor", Status::Warn, sm.clone());
                ev.header_agreement = check(
                    "header_agreement",
                    Status::Pass,
                    format!("{} source(s) agreed", labels0.len()),
                );
                ev.merkle_root = check(
                    "merkle_root",
                    Status::Pass,
                    format!("matches Merkle root of block {height}"),
                );
                ev.warnings.push(sm.clone());
                ev.summary = sm;
                ev.outcome = EvalOutcome::Inconclusive;
                return ev;
            }
            Err(e) => {
                let msg = format!("block {h_k}: {e}");
                ev.header_pow = check("header_pow", Status::Pass, "checked headers meet target");
                ev.header_floor = check("header_floor", Status::Fail, msg.clone());
                ev.summary = msg;
                ev.outcome = EvalOutcome::Failed;
                return ev;
            }
        }
        if hdr_k.prev_hash() != prev.hash() {
            let msg = format!(
                "block header at height {h_k} does not link to block {}",
                h_k - 1
            );
            ev.header_pow = check("header_pow", Status::Pass, "checked headers meet target");
            ev.header_floor = floor_check(max_extended);
            ev.header_agreement = check(
                "header_agreement",
                Status::Pass,
                format!("{} source(s) agreed", labels0.len()),
            );
            ev.depth = check("depth", Status::Fail, msg.clone());
            ev.merkle_root = check(
                "merkle_root",
                Status::Pass,
                format!("matches Merkle root of block {height}"),
            );
            ev.summary = msg;
            ev.outcome = EvalOutcome::Failed;
            return ev;
        }
        prev = hdr_k;
    }

    let time_unix = u64::from(hdr0.time());
    let time_iso = rfc3339(time_unix);
    let mut agreed_sources: Vec<String> = labels0.into_iter().map(str::to_owned).collect();
    agreed_sources.sort();
    agreed_sources.dedup();

    if max_extended > 0 {
        ev.warnings.push(format!(
            "difficulty table is {max_extended} {} behind block {height}",
            plural(max_extended as usize, "period", "periods")
        ));
    }

    ev.header_pow = check(
        "header_pow",
        Status::Pass,
        format!("all {min_depth} headers meet proof of work"),
    );
    ev.header_floor = floor_check(max_extended);
    ev.header_agreement = check(
        "header_agreement",
        Status::Pass,
        format!(
            "{} {} agreed on blocks {height}..={}",
            agreed_sources.len(),
            plural(agreed_sources.len(), "source", "sources"),
            height + min_depth - 1
        ),
    );
    ev.depth = check(
        "depth",
        Status::Pass,
        format!("block {height} verified to depth {min_depth}"),
    );
    ev.merkle_root = check(
        "merkle_root",
        Status::Pass,
        format!("matches Merkle root of block {height}"),
    );
    ev.summary = format!("verified in Bitcoin block {height} (before about {time_iso})");
    ev.outcome = EvalOutcome::Complete(BitcoinMatch {
        height,
        block_hash: hdr0.hash_hex(),
        time_unix,
        time_iso,
        depth: min_depth,
        sources: agreed_sources,
    });
    ev
}

fn floor_check(max_extended: u32) -> Check {
    if max_extended == 0 {
        check(
            "header_floor",
            Status::Pass,
            "every header matches the embedded difficulty table",
        )
    } else {
        check(
            "header_floor",
            Status::Warn,
            format!(
                "difficulty table is {max_extended} {} behind; within allowed extension",
                plural(max_extended as usize, "period", "periods")
            ),
        )
    }
}

fn fmt_digest(d: &[u8; 32]) -> String {
    format!("sha256:{}", hex::encode(d))
}

fn safe_host(uri: &str) -> String {
    if let Ok(u) = url::Url::parse(uri)
        && let Some(host) = u.host_str()
    {
        return match u.port() {
            Some(p) => format!("{}://{host}:{p}", u.scheme()),
            None => format!("{}://{host}", u.scheme()),
        };
    }
    uri.chars()
        .filter(|c| c.is_ascii_graphic())
        .take(120)
        .collect()
}

fn plural<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 { one } else { many }
}
