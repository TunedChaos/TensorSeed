// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Attestation plans for Tensorseed serving claims
//! (docs/plans/multi-chain-claims.md, section 5).
//!
//! A seller can publish a compact, revocable, public record that a claim
//! exists, on a chain their buyers already use. This crate builds the data
//! for that, and nothing more:
//!
//! - It turns a verified claim into a neutral
//!   [`ServingRecord`] (`ts.serving-record/1`, defined in
//!   `tensorseed-verify`).
//! - An [`AttestationEncoder`] turns the record into an
//!   [`AttestationPlan`] (`ts.attestation-plan/1`): the exact call data an
//!   external wallet sends, a readable decode of every field, and plain
//!   steps. A plan is data, never a transaction.
//! - An encoder also checks a copy of an attestation read back from the
//!   chain against the claim.
//!
//! **No key, no network, no token.** This crate has no signing, wallet, or
//! HTTP dependency. It never reads a key file, never sends anything, and
//! no encoder needs a token to build its data. The wallet that must send
//! the transaction is named in the plan (`from`), and it is always the
//! claim's `seller_wallet`.
//!
//! Encoders in this release:
//!
//! - [`eas`]: the Ethereum Attestation Service. The first fully specified
//!   target, with the frozen schema and its UID embedded.
//! - [`sas`]: the Solana Attestation Service, with per-seller credential
//!   and schema accounts and addresses derived from the claim (0.4.3).
//! - [`json`]: a stable, hashed payload for chains and services where the
//!   sender wraps the data with their own tooling.
//!
//! To add an encoder, implement [`AttestationEncoder`], add one line to
//! [`targets`], and ship test vectors for it. See
//! `docs/INTEGRATE-A-MARKETPLACE.md`, appendix "Writing an encoder".

#![warn(missing_docs)]
#![warn(rustdoc::broken_intra_doc_links)]

pub mod check;
pub mod eas;
pub mod json;
mod plan;
pub mod sas;
pub mod solana_tx;

pub use check::{
    ATTESTATION_CHECK_SCHEMA, AttestationReport, AttestationSummary, ChainRead, EndpointRead,
    Verdict, check_attestation, gate_claim,
};
pub use plan::{
    AccountMeta, AttestationPlan, ChainRef, ClusterRef, DecodedField, EncodeOptions, Instruction,
    PLAN_SCHEMA, PlanAction, TargetInfo, UnsignedTransaction,
};
pub use tensorseed_verify::claim_check::Check;
pub use tensorseed_verify::serving_record::{SERVING_RECORD_SCHEMA, ServingRecord};
pub use tensorseed_verify::wallet::WalletKind;

/// Why an attestation could not be planned or checked. The message is
/// complete on its own.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Anything wrong with the input, the target, or the data.
    #[error("{0}")]
    Invalid(String),
    /// The claim or record could not be read.
    #[error(transparent)]
    Verify(#[from] tensorseed_verify::Error),
}

/// Result alias.
pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) fn invalid(msg: impl Into<String>) -> Error {
    Error::Invalid(msg.into())
}

/// One way to publish a [`ServingRecord`]. An encoder never signs and never
/// sends: it builds data for an external wallet and checks data read back.
pub trait AttestationEncoder {
    /// Short id, for example `eas`.
    fn id(&self) -> &'static str;

    /// Wallet kinds that may be the attester for this encoder.
    fn attester_kinds(&self) -> &'static [WalletKind];

    /// Build a plan an external wallet submits. Never signs, never sends.
    ///
    /// # Errors
    ///
    /// Fails when the attester's wallet kind is not allowed, the target or
    /// its options are incomplete, or a field cannot be encoded.
    fn plan(&self, rec: &ServingRecord, opts: &EncodeOptions) -> Result<AttestationPlan>;

    /// Build the matching revocation plan for an existing attestation.
    ///
    /// # Errors
    ///
    /// Fails when `uid` is malformed or the target is incomplete.
    fn revoke_plan(&self, uid: &str, opts: &EncodeOptions) -> Result<AttestationPlan>;

    /// A plan that registers whatever the encoder needs on chain once (for
    /// EAS, the schema), if anything. The default is an error: most
    /// encoders need nothing registered.
    ///
    /// # Errors
    ///
    /// The default always fails with "nothing to register".
    fn registration_plan(&self, _opts: &EncodeOptions) -> Result<AttestationPlan> {
        Err(invalid(format!(
            "the {} encoder has nothing to register on chain",
            self.id()
        )))
    }

    /// Check a copy of an attestation decoded from the chain (`onchain`,
    /// in the encoder's own documented form) against the record the claim
    /// gives. `now_unix` decides expiry. Returns one [`Check`] per thing
    /// looked at; any `fail` means the attestation does not vouch for the
    /// claim.
    ///
    /// # Errors
    ///
    /// Fails only when `onchain` cannot be read at all.
    fn check(&self, rec: &ServingRecord, onchain: &[u8], now_unix: i64) -> Result<Vec<Check>>;

    /// Summarize a copy for conflict detection (two live attestations for
    /// one endpoint and model id). Encoders whose copies carry no
    /// liveness return an error, and conflicts are not checked for them.
    ///
    /// # Errors
    ///
    /// Fails when the copy cannot be read or has no liveness.
    fn summarize(&self, _onchain: &[u8], _now_unix: i64) -> Result<AttestationSummary> {
        Err(invalid(format!(
            "the {} encoder cannot summarize attestations",
            self.id()
        )))
    }
}

/// Every encoder this build knows, with what each target needs. The CLI
/// prints this for `attest-serving --list-targets`.
#[must_use]
pub fn targets() -> Vec<TargetInfo> {
    let mut out = eas::list_targets();
    out.extend(sas::list_targets());
    out.extend(json::list_targets());
    out
}

/// The encoder for a target string (`eas:base`, `eas:base-sepolia`, `eas`,
/// `sas:mainnet`, `sas:devnet`, or `json`), and the network part left over
/// for [`EncodeOptions`].
///
/// # Errors
///
/// Fails for an unknown encoder or network, naming the known targets.
pub fn encoder_for(target: &str) -> Result<(Box<dyn AttestationEncoder>, EncodeOptions)> {
    let (id, net) = match target.split_once(':') {
        Some((i, n)) => (i, Some(n)),
        None => (target, None),
    };
    let known = || {
        targets()
            .iter()
            .map(|t| t.target.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match id {
        "eas" => {
            let enc = eas::EasEncoder;
            if let Some(n) = net {
                if !eas::NETWORKS.iter().any(|x| x.name == n) {
                    return Err(invalid(format!(
                        "unknown EAS network {n:?}; known targets: {}",
                        known()
                    )));
                }
            }
            Ok((
                Box::new(enc),
                EncodeOptions {
                    network: net.map(Into::into),
                    target: target.into(),
                    ..EncodeOptions::default()
                },
            ))
        }
        "sas" => {
            let Some(n) = net else {
                return Err(invalid(format!(
                    "there is no bare sas target (the program id is built in); known targets: {}",
                    known()
                )));
            };
            sas::cluster(n)?;
            Ok((
                Box::new(sas::SasEncoder),
                EncodeOptions {
                    network: Some(n.into()),
                    target: target.into(),
                    ..EncodeOptions::default()
                },
            ))
        }
        "json" if net.is_none() => Ok((
            Box::new(json::JsonEncoder),
            EncodeOptions {
                target: target.into(),
                ..EncodeOptions::default()
            },
        )),
        _ => Err(invalid(format!(
            "unknown target {target:?}; known targets: {}",
            known()
        ))),
    }
}
