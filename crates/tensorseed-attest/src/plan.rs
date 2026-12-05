// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! `ts.attestation-plan/1` and the options encoders share.

use serde::{Deserialize, Serialize};

/// Schema of a plan.
pub const PLAN_SCHEMA: &str = "ts.attestation-plan/1";

/// What a plan does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlanAction {
    /// Publish the record.
    Attest,
    /// Revoke an existing attestation.
    Revoke,
    /// Register what the encoder needs on chain once.
    RegisterSchema,
}

impl PlanAction {
    /// `attest`, `revoke`, or `register-schema`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Attest => "attest",
            Self::Revoke => "revoke",
            Self::RegisterSchema => "register-schema",
        }
    }
}

/// The chain a plan is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainRef {
    /// EIP-155 chain id.
    pub id: u64,
    /// A short name, for example `base`.
    pub name: String,
}

/// The Solana cluster a plan is for, named by its genesis hash so a wallet
/// on the wrong cluster is caught (an additive field of
/// `ts.attestation-plan/1`, present only for Solana targets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterRef {
    /// A short name, for example `mainnet`.
    pub name: String,
    /// The cluster's genesis hash (base58).
    pub genesis_hash: String,
}

/// One account an [`Instruction`] uses, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountMeta {
    /// The account address (base58).
    pub pubkey: String,
    /// The transaction must carry this account's signature.
    pub signer: bool,
    /// The instruction writes to this account.
    pub writable: bool,
    /// What the account is, as the program names it.
    pub name: String,
}

/// One instruction for a Solana wallet to put in a transaction. It is not
/// a transaction: a transaction needs a recent blockhash, which needs the
/// network, and a signature, which needs the wallet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instruction {
    /// The instruction's name in the program.
    pub name: String,
    /// The program it calls (base58).
    pub program_id: String,
    /// Its accounts, in order.
    pub accounts: Vec<AccountMeta>,
    /// The instruction data as lowercase hex.
    pub data_hex: String,
    /// The same bytes as standard base64.
    pub data_base64: String,
}

/// An unsigned Solana transaction built from a plan's instructions and a
/// recent blockhash the owner supplied (an additive field of
/// `ts.attestation-plan/1`, present only with `--blockhash`). Every
/// signature slot is zero: a wallet or tool signs it, and Tensorseed never
/// does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedTransaction {
    /// The message version: `legacy`.
    pub version: String,
    /// The fee payer, which signs first (base58).
    pub fee_payer: String,
    /// The recent blockhash in the message (base58).
    pub recent_blockhash: String,
    /// Every account that must sign, in signature order (base58).
    pub signers: Vec<String>,
    /// The message alone, standard base64: the exact bytes each signer signs.
    pub message_base64: String,
    /// The unsigned transaction (signature count, zero signatures, message),
    /// standard base64.
    pub transaction_base64: String,
    /// The same transaction as base58.
    pub transaction_base58: String,
    /// The transaction's size in bytes (a node accepts up to 1232).
    pub bytes: usize,
}

/// One field of the data, decoded for a person to read before signing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodedField {
    /// Field name as in the schema or the call.
    pub name: String,
    /// Its value as text.
    pub value: String,
}

/// `ts.attestation-plan/1`: data an external wallet submits. It is never a
/// transaction, and it holds no key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttestationPlan {
    /// [`PLAN_SCHEMA`].
    pub schema: String,
    /// Encoder id (`eas`, `json`).
    pub encoder: String,
    /// The target as given (`eas:base`).
    pub target: String,
    /// What the plan does.
    pub action: PlanAction,
    /// The chain, for chain encoders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chain: Option<ChainRef>,
    /// The Solana cluster, for Solana encoders (additive; absent otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<ClusterRef>,
    /// The contract (or program) the wallet calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The wallet that must send it. For an attestation this is the
    /// claim's `seller_wallet`; EAS accepts a revocation only from the
    /// wallet that attested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Native currency to send with the call, in the chain's smallest unit
    /// (always `0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// The exact call data as `0x` hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calldata: Option<String>,
    /// The instructions, in order, for Solana encoders (additive; absent
    /// otherwise). They may go in one transaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<Vec<Instruction>>,
    /// The unsigned transaction, for Solana encoders given a recent
    /// blockhash (additive; absent otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction: Option<UnsignedTransaction>,
    /// For encoders without call data: the payload to wrap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
    /// The schema UID the call refers to (EAS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_uid: Option<String>,
    /// A readable decode of every field in the data.
    pub decoded: Vec<DecodedField>,
    /// `record_sha256` of the record, for an attest plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_sha256: Option<String>,
    /// `claim_sha256` of the claim, for an attest plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_sha256: Option<String>,
    /// Things to know before sending.
    pub warnings: Vec<String>,
    /// Plain steps for the wallet owner.
    pub steps: Vec<String>,
}

/// Options an encoder reads. Every field has a safe default: nothing here
/// can name a key or switch anything on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EncodeOptions {
    /// The network part of the target (`base`, `base-sepolia`, `mainnet`
    /// for `sas:mainnet`); `None` for
    /// the bare `eas` target, which needs the three options below.
    pub network: Option<String>,
    /// Chain id, for the bare `eas` target only.
    pub chain_id: Option<u64>,
    /// EAS contract address, for the bare `eas` target only.
    pub eas: Option<String>,
    /// Schema registry address, for the bare `eas` target only.
    pub schema_registry: Option<String>,
    /// The target as the user wrote it, echoed into the plan.
    pub target: String,
    /// For a revoke plan: the wallet that attested (the claim's
    /// `seller_wallet`), named in the plan as the sender.
    pub attester: Option<String>,
    /// For a Solana registration plan: the wallet that will own the
    /// credential (the seller's claim wallet).
    pub authority: Option<String>,
    /// For a Solana plan: a recent blockhash (base58) the owner fetched.
    /// With it the plan also carries an unsigned transaction.
    pub blockhash: Option<String>,
}

/// One row of `attest-serving --list-targets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetInfo {
    /// The string to pass to `--target`.
    pub target: String,
    /// Encoder id.
    pub encoder: String,
    /// Wallet kinds that may attest (`evm`, `solana`).
    pub wallet_kinds: Vec<String>,
    /// One line on what it is and what it needs.
    pub note: String,
}
