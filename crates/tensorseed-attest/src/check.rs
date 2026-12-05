// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Checking an attestation against a claim, and the claim checks that come
//! first. Everything here is offline and pure: the caller supplies the
//! claim, the revocation lists it read, the attestation copies, and the
//! time.

use serde::{Deserialize, Serialize};
use tensorseed_verify::claim::ServedClaim;
use tensorseed_verify::claim_check::{
    Check, ClaimCheckOptions, RevocationInput, Status, check, check_document, check_revocation,
    revocations_unreadable,
};

pub use tensorseed_verify::claim_check::ClaimVerdict as Verdict;

use crate::{AttestationEncoder, Result, ServingRecord};

/// Schema of `check-attestation --json`.
pub const ATTESTATION_CHECK_SCHEMA: &str = "ts.attestation-check/1";

/// What a copy of an attestation says about itself, for conflict
/// detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttestationSummary {
    /// The attestation's own id, if the copy has one.
    pub uid: Option<String>,
    /// `claim_sha256` it carries.
    pub claim_sha256: String,
    /// `public_base_url` it carries.
    pub public_base_url: String,
    /// `served_model_id` it carries.
    pub served_model_id: String,
    /// Not revoked and not expired at the time given.
    pub live: bool,
}

/// One node that answered a `--rpc` read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointRead {
    /// Scheme and host only. The path and query of an endpoint URL can hold
    /// a provider key, so they are never recorded.
    pub endpoint: String,
    /// The block number the tag named on this node.
    pub block: u64,
}

/// Where the attestation copy of a `--rpc` run came from (an optional,
/// additive part of `ts.attestation-check/1`; absent for a saved copy).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainRead {
    /// The chain id every node reported (EVM). Absent for Solana, which
    /// names its cluster by genesis hash instead.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub chain_id: u64,
    /// The Solana cluster (`mainnet` or `devnet`), for a `sas` target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<String>,
    /// The genesis hash every node reported, for a `sas` target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genesis_hash: Option<String>,
    /// The contract that was read.
    pub contract: String,
    /// The block tag asked for (`finalized`, `safe`, or `latest`).
    pub block_tag: String,
    /// True when the tag is `finalized` and the attestation was made
    /// before that block, so its creation is final on the chain.
    pub finalized: bool,
    /// Every node that answered, with the block its tag named. State
    /// (revocation, expiry) is read at the latest block.
    pub endpoints: Vec<EndpointRead>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference
const fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// `ts.attestation-check/1`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttestationReport {
    /// [`ATTESTATION_CHECK_SCHEMA`].
    pub schema: String,
    /// The target the copies were checked as.
    pub target: String,
    /// `claim_sha256` of the claim.
    pub claim_sha256: String,
    /// `record_sha256` derived from the claim, when one could be.
    pub record_sha256: Option<String>,
    /// Every check, in order.
    pub checks: Vec<Check>,
    /// Overall result.
    pub verdict: Verdict,
    /// Present when the copy was read from a node (`--rpc`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<ChainRead>,
}

impl AttestationReport {
    /// Record how the copy was read from a node and add the chain checks
    /// (chain id, contract code, agreement between nodes). Any failed
    /// chain check makes the verdict `fail`; otherwise the verdict stays
    /// what the claim and attestation checks gave.
    pub fn add_chain_read(&mut self, read: ChainRead, checks: Vec<Check>) {
        if checks.iter().any(|c| c.status == Status::Fail) {
            self.verdict = Verdict::Fail;
        }
        self.checks.extend(checks);
        self.read = Some(read);
    }
}

/// The claim side of planning and checking: the claim's own hash, fields,
/// expiry, and wallet signature, and its revocation status. Offline.
///
/// A claim that is not signed by its `seller_wallet` fails, with the
/// `claim-serving --sig` command named so the seller can sign it. A
/// revocation list that was not read is still a `skip` or `warn`.
#[must_use]
pub fn gate_claim(c: &ServedClaim, rev: &RevocationInput, now_unix: i64) -> Vec<Check> {
    let opts = ClaimCheckOptions {
        now_unix,
        require_wallet_sig: true,
        ..ClaimCheckOptions::default()
    };
    let mut out = check_document(c, &opts);
    for k in &mut out {
        if k.name == "wallet_signature"
            && k.status == Status::Fail
            && k.detail.starts_with("not signed")
        {
            k.detail = if c.seller_wallet.is_some() {
                "the claim is not signed by its seller_wallet; sign it with `tensorseed claim-serving <claim.json> --sig <signature>` (that command prints the message to sign)".into()
            } else {
                "the claim has no seller_wallet and is not signed; write it with --wallet and sign it with `tensorseed claim-serving <claim.json> --sig <signature>`".into()
            };
        }
    }
    out.push(check_revocation(c, rev, &opts));
    out
}

fn norm_url(s: &str) -> String {
    s.trim().trim_end_matches('/').to_ascii_lowercase()
}

/// Check one or more attestation copies against `claim`.
///
/// The claim must pass its own checks, including a wallet signature, and
/// not be revoked by any list in `rev`. The record derived from it must
/// match the attestation that names
/// its `claim_sha256`; the encoder checks that attestation field by field.
/// A claim revocation or an on-chain revocation each make the claim
/// revoked. With more than one copy, any other live attestation for the
/// same endpoint and model id with a different `claim_sha256` is a warning.
///
/// # Errors
///
/// Fails when a copy cannot be read at all; everything else is a check.
pub fn check_attestation(
    enc: &dyn AttestationEncoder,
    target: &str,
    claim: &ServedClaim,
    rev: &RevocationInput,
    copies: &[Vec<u8>],
    now_unix: i64,
) -> Result<AttestationReport> {
    let mut checks = gate_claim(claim, rev, now_unix);
    let record = ServingRecord::from_claim(claim);
    let mut record_sha256 = None;
    match &record {
        Ok(r) => {
            record_sha256 = Some(r.record_sha256.clone());
            checks.push(check(
                "record",
                Status::Pass,
                format!("derived {} from the claim", r.record_sha256),
            ));
        }
        Err(e) => checks.push(check("record", Status::Fail, e.to_string())),
    }
    if let Ok(rec) = &record {
        checks.extend(compare(enc, rec, claim, copies, now_unix)?);
    } else {
        checks.push(check(
            "attestation",
            Status::Skip,
            "not checked: the claim gives no record",
        ));
    }
    let unreadable = checks
        .iter()
        .find(|c| c.name == "revocation")
        .is_some_and(|r| revocations_unreadable(rev, r));
    let fail = checks.iter().any(|c| c.status == Status::Fail);
    let verdict = if fail {
        Verdict::Fail
    } else if unreadable {
        Verdict::Inconclusive
    } else {
        Verdict::Pass
    };
    Ok(AttestationReport {
        schema: ATTESTATION_CHECK_SCHEMA.into(),
        target: target.into(),
        claim_sha256: claim.claim_sha256.clone(),
        record_sha256,
        checks,
        verdict,
        read: None,
    })
}

fn compare(
    enc: &dyn AttestationEncoder,
    rec: &ServingRecord,
    claim: &ServedClaim,
    copies: &[Vec<u8>],
    now_unix: i64,
) -> Result<Vec<Check>> {
    let mut out = Vec::new();
    if copies.is_empty() {
        out.push(check(
            "attestation",
            Status::Fail,
            "no attestation copy was given",
        ));
        return Ok(out);
    }
    // Which copy names this claim? Encoders that can summarize say; the
    // others take the one copy there is.
    let sums: Vec<Option<AttestationSummary>> = copies
        .iter()
        .map(|c| enc.summarize(c, now_unix).ok())
        .collect();
    let subject = if sums.iter().all(Option::is_none) {
        if copies.len() > 1 {
            out.push(check(
                "attestation",
                Status::Fail,
                format!(
                    "the {} encoder takes one attestation copy, {} were given",
                    enc.id(),
                    copies.len()
                ),
            ));
            return Ok(out);
        }
        0
    } else {
        let named = |i: &usize| {
            sums[*i]
                .as_ref()
                .is_some_and(|s| s.claim_sha256 == claim.claim_sha256)
        };
        let idx: Vec<usize> = (0..copies.len()).filter(named).collect();
        let pick = idx
            .iter()
            .copied()
            .find(|i| sums[*i].as_ref().is_some_and(|s| s.live))
            .or_else(|| idx.first().copied());
        let Some(pick) = pick else {
            out.push(check(
                "attestation",
                Status::Fail,
                format!(
                    "none of the {} copies names claim_sha256 {}",
                    copies.len(),
                    claim.claim_sha256
                ),
            ));
            return Ok(out);
        };
        pick
    };
    out.extend(enc.check(rec, &copies[subject], now_unix)?);
    for (i, s) in sums.iter().enumerate() {
        let Some(s) = s else { continue };
        if i == subject
            || !s.live
            || s.claim_sha256 == claim.claim_sha256
            || norm_url(&s.public_base_url) != norm_url(&rec.public_base_url)
            || s.served_model_id != rec.served_model_id
        {
            continue;
        }
        out.push(check(
            "conflict",
            Status::Warn,
            format!(
                "another live attestation{} names the same endpoint and model id for claim {}; a seller should revoke the older one",
                s.uid.as_deref().map(|u| format!(" ({u})")).unwrap_or_default(),
                s.claim_sha256
            ),
        ));
    }
    Ok(out)
}
