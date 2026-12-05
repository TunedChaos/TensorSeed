// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! The `eas` encoder: the Ethereum Attestation Service
//! (docs/plans/verified-serving.md, section 4; plan section 5.3).
//!
//! The schema is frozen: the string below, the zero resolver, and
//! `revocable = true`. Its UID is the keccak256 of those packed together
//! (`abi.encodePacked(schema, resolver, revocable)`), so it is known before
//! anything is registered and is embedded as [`SCHEMA_UID`]. There is no
//! `expiresAt` field: a claim's `expires_at` is the envelope's
//! `expirationTime` (Unix seconds, `0` for none), so adding a field never
//! changes the UID.
//!
//! Call data is built with a small ABI encoder (only static words, `bytes`,
//! `string`, and nested tuples), pinned byte for byte by golden vectors
//! generated with independent EAS and ABI libraries
//! (`scripts/vectors/eas-golden.mjs`). The attester is msg.sender, so the
//! plan names the claim's bare EVM `seller_wallet` as the sender; this
//! crate never signs or sends.

use serde_json::Value;
use sha3::{Digest as _, Keccak256};
use tensorseed_verify::claim_check::{Status, check};
use tensorseed_verify::wallet::{WalletKind, parse_wallet};

use crate::plan::TargetInfo;
use crate::plan::{
    AttestationPlan, ChainRef, DecodedField, EncodeOptions, PLAN_SCHEMA, PlanAction,
};
use crate::{AttestationEncoder, AttestationSummary, Check, Result, ServingRecord, invalid};

/// The frozen EAS schema (exact characters).
pub const SCHEMA: &str = "bytes32 claimSha256,string catalog,string repo,string revision,string servedModelId,string publicBaseUrl,string runtime,string entrypoint,bytes32 responsePubkey,uint64 startedAt";
/// The zero address: the schema has no resolver, and attestations have no
/// recipient or reference.
pub const ZERO_ADDRESS: &str = "0x0000000000000000000000000000000000000000";
/// The schema UID, `keccak256(abi.encodePacked(SCHEMA, resolver,
/// revocable))` with the zero resolver and `revocable = true`.
pub const SCHEMA_UID: &str = "0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c";
const ZERO_UID: &str = "0x0000000000000000000000000000000000000000000000000000000000000000";

const SIG_ATTEST: &str = "attest((bytes32,(address,uint64,bool,bytes32,bytes,uint256)))";
const SIG_REVOKE: &str = "revoke((bytes32,(bytes32,uint256)))";
const SIG_REGISTER: &str = "register(string,address,bool)";

/// An EAS deployment Tensorseed knows by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    /// The part after `eas:` in a target.
    pub name: &'static str,
    /// EIP-155 chain id.
    pub chain_id: u64,
    /// EAS contract.
    pub eas: &'static str,
    /// Schema registry contract.
    pub schema_registry: &'static str,
    /// What it is.
    pub note: &'static str,
    /// Keccak-256 of the EAS runtime code on chain, `0x` and 64 hex, when
    /// Tensorseed pins it. `check-attestation --rpc` refuses a contract
    /// whose code hashes to anything else. `None` for the official
    /// predeploys, whose code is fixed by the chain itself.
    pub eas_code_hash: Option<&'static str>,
    /// The same pin for the schema registry.
    pub registry_code_hash: Option<&'static str>,
    /// True for a deployment that is not run by the EAS Foundation or the
    /// chain itself. Every plan for such a target says so.
    pub third_party: bool,
}

/// Deployments Tensorseed knows by name. `base` and `base-sepolia` are the
/// documented official OP Stack predeploys
/// (docs/plans/verified-serving.md, section 4.1; the same addresses appear
/// on the public test network, the place to trial first). `robinhood-3p`
/// is a third-party deployment with pinned code hashes (docs/plans/0.4.2.md,
/// section 2.1). No other chain has a default.
pub const NETWORKS: [Network; 3] = [
    Network {
        name: "base",
        chain_id: 8453,
        eas: "0x4200000000000000000000000000000000000021",
        schema_registry: "0x4200000000000000000000000000000000000020",
        note: "official EAS predeploys on Base mainnet",
        eas_code_hash: None,
        registry_code_hash: None,
        third_party: false,
    },
    Network {
        name: "base-sepolia",
        chain_id: 84532,
        eas: "0x4200000000000000000000000000000000000021",
        schema_registry: "0x4200000000000000000000000000000000000020",
        note: "the same predeploys on the Base public test network; trial here first",
        eas_code_hash: None,
        registry_code_hash: None,
        third_party: false,
    },
    Network {
        name: "robinhood-3p",
        chain_id: 4663,
        eas: "0x7d70441Bb10AcE5d9771dc0b6205D89ddf63205B",
        schema_registry: "0xdd7521Ba10773e556Defa6D6c133cB2F663b5c26",
        note: "third-party deployment of the official EAS 1.4.0 contracts (not an EAS Foundation deployment); code hashes pinned",
        eas_code_hash: Some("0xc06be07735e6b623c2db0a8cec9b0afed270b048e978bed806d112b62f6e0bee"),
        registry_code_hash: Some(
            "0x492735ebe7225ab9b36a21fea31b3802e710edbe3e1db836a2a7d315137a86ec",
        ),
        third_party: true,
    },
];

pub(crate) fn list_targets() -> Vec<TargetInfo> {
    let kinds: Vec<String> = EasEncoder
        .attester_kinds()
        .iter()
        .map(|k| k.as_str().to_string())
        .collect();
    let mut v: Vec<TargetInfo> = NETWORKS
        .iter()
        .map(|n| TargetInfo {
            target: format!("eas:{}", n.name),
            encoder: "eas".into(),
            wallet_kinds: kinds.clone(),
            note: format!("chain id {}; {}", n.chain_id, n.note),
        })
        .collect();
    v.push(TargetInfo {
        target: "eas".into(),
        encoder: "eas".into(),
        wallet_kinds: kinds,
        note: "any EAS deployment you have confirmed; needs --chain-id, --eas, and --schema-registry (no default)"
            .into(),
    });
    v
}

/// The UID of the frozen schema, computed. [`SCHEMA_UID`] must equal it.
#[must_use]
pub fn schema_uid() -> String {
    let mut p = SCHEMA.as_bytes().to_vec();
    p.extend_from_slice(&[0u8; 20]);
    p.push(1);
    format!("0x{}", hex::encode(Keccak256::digest(&p)))
}

// ---------------------------------------------------------------------------
// A small ABI encoder.
// ---------------------------------------------------------------------------

/// An ABI value: a static word, `bytes` or `string`, or a tuple.
enum Abi {
    Word([u8; 32]),
    Dyn(Vec<u8>),
    Tuple(Vec<Abi>),
}

fn word_u64(v: u64) -> Abi {
    let mut w = [0u8; 32];
    w[24..].copy_from_slice(&v.to_be_bytes());
    Abi::Word(w)
}

fn word_bool(v: bool) -> Abi {
    let mut w = [0u8; 32];
    w[31] = u8::from(v);
    Abi::Word(w)
}

fn word_addr(a: [u8; 20]) -> Abi {
    let mut w = [0u8; 32];
    w[12..].copy_from_slice(&a);
    Abi::Word(w)
}

fn word_b32(b: [u8; 32]) -> Abi {
    Abi::Word(b)
}

fn dynamic(a: &Abi) -> bool {
    match a {
        Abi::Word(_) => false,
        Abi::Dyn(_) => true,
        Abi::Tuple(t) => t.iter().any(dynamic),
    }
}

fn head_len(a: &Abi) -> usize {
    match a {
        Abi::Word(_) => 32,
        Abi::Tuple(t) if !dynamic(a) => t.iter().map(head_len).sum(),
        _ => 32,
    }
}

fn pad(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(b);
    out.resize(out.len().next_multiple_of(32), 0);
}

fn tail(a: &Abi) -> Vec<u8> {
    match a {
        Abi::Dyn(b) => {
            let mut out = word_len(b.len());
            pad(&mut out, b);
            out
        }
        Abi::Tuple(t) => encode_tuple(t),
        Abi::Word(_) => Vec::new(),
    }
}

fn word_len(n: usize) -> Vec<u8> {
    let mut w = vec![0u8; 24];
    w.extend_from_slice(&(n as u64).to_be_bytes());
    w
}

fn put_head(a: &Abi, head: &mut Vec<u8>, offset: usize) {
    match a {
        Abi::Word(w) => head.extend_from_slice(w),
        Abi::Tuple(t) if !dynamic(a) => {
            // A static tuple sits inline in the head.
            for x in t {
                put_head(x, head, 0);
            }
        }
        _ => head.extend_from_slice(&word_len(offset)),
    }
}

/// The ABI encoding of a tuple's body (also a function's arguments).
fn encode_tuple(items: &[Abi]) -> Vec<u8> {
    let head_size: usize = items.iter().map(head_len).sum();
    let mut head = Vec::with_capacity(head_size);
    let mut tails = Vec::new();
    for it in items {
        if dynamic(it) {
            put_head(it, &mut head, head_size + tails.len());
            tails.extend(tail(it));
        } else {
            put_head(it, &mut head, 0);
        }
    }
    head.extend(tails);
    head
}

fn selector(sig: &str) -> [u8; 4] {
    let h = Keccak256::digest(sig.as_bytes());
    [h[0], h[1], h[2], h[3]]
}

fn call(sig: &str, args: &[Abi]) -> Vec<u8> {
    let mut out = selector(sig).to_vec();
    out.extend(encode_tuple(args));
    out
}

/// The low 8 bytes of a 32 byte word as a number.
fn low_u64(w: &[u8]) -> Option<u64> {
    <[u8; 8]>::try_from(w.get(24..32)?)
        .ok()
        .map(u64::from_be_bytes)
}

fn hex_prefixed(b: &[u8]) -> String {
    format!("0x{}", hex::encode(b))
}

fn hex32(s: &str, what: &str) -> Result<[u8; 32]> {
    s.strip_prefix("0x")
        .filter(|h| h.len() == 64)
        .and_then(|h| hex::decode(h).ok())
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| invalid(format!("{what} must be 0x and 64 hex digits")))
}

fn address(s: &str, what: &str) -> Result<[u8; 20]> {
    s.strip_prefix("0x")
        .filter(|h| h.len() == 40)
        .and_then(|h| hex::decode(h).ok())
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| invalid(format!("{what} must be 0x and 40 hex digits")))
}

// ---------------------------------------------------------------------------
// The attestation data.
// ---------------------------------------------------------------------------

/// The ten schema fields, as carried in an attestation's `data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Data {
    /// `claimSha256`.
    pub claim_sha256: [u8; 32],
    /// `catalog`.
    pub catalog: String,
    /// `repo`.
    pub repo: String,
    /// `revision`.
    pub revision: String,
    /// `servedModelId`.
    pub served_model_id: String,
    /// `publicBaseUrl`.
    pub public_base_url: String,
    /// `runtime`.
    pub runtime: String,
    /// `entrypoint`.
    pub entrypoint: String,
    /// `responsePubkey`.
    pub response_pubkey: [u8; 32],
    /// `startedAt`.
    pub started_at: u64,
}

impl Data {
    /// The fields of a record.
    ///
    /// # Errors
    ///
    /// Fails when a hash field is not 32 bytes of hex.
    pub fn from_record(r: &ServingRecord) -> Result<Self> {
        let b32 = |s: &str, n: &str| -> Result<[u8; 32]> {
            hex::decode(s)
                .ok()
                .and_then(|b| b.try_into().ok())
                .ok_or_else(|| invalid(format!("record {n} is not 32 bytes of hex")))
        };
        Ok(Self {
            claim_sha256: b32(&r.claim_sha256, "claim_sha256")?,
            catalog: r.catalog.clone(),
            repo: r.repo.clone(),
            revision: r.revision.clone(),
            served_model_id: r.served_model_id.clone(),
            public_base_url: r.public_base_url.clone(),
            runtime: r.runtime.clone(),
            entrypoint: r.entrypoint.clone(),
            response_pubkey: b32(&r.response_pubkey, "response_pubkey")?,
            started_at: r.started_at,
        })
    }

    /// `abi.encode(claimSha256, catalog, ..., startedAt)` for [`SCHEMA`].
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let s = |x: &str| Abi::Dyn(x.as_bytes().to_vec());
        encode_tuple(&[
            word_b32(self.claim_sha256),
            s(&self.catalog),
            s(&self.repo),
            s(&self.revision),
            s(&self.served_model_id),
            s(&self.public_base_url),
            s(&self.runtime),
            s(&self.entrypoint),
            word_b32(self.response_pubkey),
            word_u64(self.started_at),
        ])
    }

    /// Decode attestation data. The input must be exactly the canonical
    /// encoding of its fields (checked by encoding the result again), so a
    /// copy with stray offsets, padding, or trailing bytes is refused.
    ///
    /// # Errors
    ///
    /// Fails on short data, an offset or length outside the data, text that
    /// is not UTF-8, or any non-canonical byte.
    pub fn decode(b: &[u8]) -> Result<Self> {
        const WORDS: usize = 10;
        let bad = |m: &str| invalid(format!("attestation data: {m}"));
        if b.len() < WORDS * 32 {
            return Err(bad("shorter than the ten head words of the schema"));
        }
        let word = |at: usize| -> Result<&[u8]> {
            b.get(at..at + 32)
                .ok_or_else(|| bad("a word runs past the end"))
        };
        let usize_of = |w: &[u8]| -> Result<usize> {
            if w[..24].iter().any(|x| *x != 0) {
                return Err(bad("an offset or length is far too large"));
            }
            usize::try_from(low_u64(w).ok_or_else(|| bad("a short word"))?)
                .map_err(|_| bad("an offset or length is too large"))
        };
        let text = |i: usize| -> Result<String> {
            let off = usize_of(word(i * 32)?)?;
            let len = usize_of(word(off)?)?;
            let start = off.checked_add(32).ok_or_else(|| bad("offset overflow"))?;
            let end = start
                .checked_add(len)
                .ok_or_else(|| bad("length overflow"))?;
            let raw = b
                .get(start..end)
                .ok_or_else(|| bad("a string runs past the end"))?;
            String::from_utf8(raw.to_vec()).map_err(|_| bad("a string is not UTF-8"))
        };
        let b32 = |i: usize| -> Result<[u8; 32]> {
            word(i * 32)?.try_into().map_err(|_| bad("a short word"))
        };
        let started = word(9 * 32)?;
        if started[..24].iter().any(|x| *x != 0) {
            return Err(bad("startedAt does not fit in 64 bits"));
        }
        let d = Self {
            claim_sha256: b32(0)?,
            catalog: text(1)?,
            repo: text(2)?,
            revision: text(3)?,
            served_model_id: text(4)?,
            public_base_url: text(5)?,
            runtime: text(6)?,
            entrypoint: text(7)?,
            response_pubkey: b32(8)?,
            started_at: low_u64(started).ok_or_else(|| bad("a short word"))?,
        };
        if d.encode() != b {
            return Err(bad(
                "not the canonical encoding of its fields (offsets, padding, or trailing bytes differ)",
            ));
        }
        Ok(d)
    }

    fn fields(&self) -> Vec<DecodedField> {
        let f = |n: &str, v: String| DecodedField {
            name: n.into(),
            value: v,
        };
        vec![
            f("claimSha256", hex_prefixed(&self.claim_sha256)),
            f("catalog", self.catalog.clone()),
            f("repo", self.repo.clone()),
            f("revision", self.revision.clone()),
            f("servedModelId", self.served_model_id.clone()),
            f("publicBaseUrl", self.public_base_url.clone()),
            f("runtime", self.runtime.clone()),
            f("entrypoint", self.entrypoint.clone()),
            f("responsePubkey", hex_prefixed(&self.response_pubkey)),
            f("startedAt", self.started_at.to_string()),
        ]
    }
}

// ---------------------------------------------------------------------------
// The encoder.
// ---------------------------------------------------------------------------

struct Resolved {
    name: String,
    chain_id: u64,
    eas: [u8; 20],
    registry: [u8; 20],
    custom: bool,
    third_party: bool,
    eas_code_hash: Option<&'static str>,
}

fn resolve(opts: &EncodeOptions) -> Result<Resolved> {
    if let Some(n) = &opts.network {
        let net = NETWORKS
            .iter()
            .find(|x| x.name == n)
            .ok_or_else(|| invalid(format!("unknown EAS network {n:?}")))?;
        if opts.chain_id.is_some() || opts.eas.is_some() || opts.schema_registry.is_some() {
            return Err(invalid(format!(
                "--chain-id, --eas, and --schema-registry only go with the bare `eas` target; {} already fixes them",
                opts.target
            )));
        }
        return Ok(Resolved {
            name: net.name.into(),
            chain_id: net.chain_id,
            eas: address(net.eas, "EAS address")?,
            registry: address(net.schema_registry, "registry address")?,
            custom: false,
            third_party: net.third_party,
            eas_code_hash: net.eas_code_hash,
        });
    }
    let (Some(id), Some(eas), Some(reg)) = (
        opts.chain_id.filter(|i| *i != 0),
        opts.eas.as_deref(),
        opts.schema_registry.as_deref(),
    ) else {
        return Err(invalid(
            "the bare `eas` target has no default chain: pass --chain-id, --eas, and --schema-registry, or use eas:base or eas:base-sepolia",
        ));
    };
    Ok(Resolved {
        name: format!("chain-{id}"),
        chain_id: id,
        eas: address(eas, "--eas")?,
        registry: address(reg, "--schema-registry")?,
        custom: true,
        third_party: false,
        eas_code_hash: None,
    })
}

/// The EAS encoder.
#[derive(Debug, Clone, Copy, Default)]
pub struct EasEncoder;

const NOTE: &str = "An attestation is a statement by the seller wallet. It does not prove which weights are running.";

fn deployment_warnings(r: &Resolved, w: &mut Vec<String>) {
    if r.custom {
        w.push(format!(
            "Chain {} is not a Tensorseed default. You supplied these addresses; confirm they are a real EAS deployment and that the schema is registered there before sending.",
            r.chain_id
        ));
    }
    if r.third_party {
        w.push(format!(
            "{} (chain {}) is a third-party deployment of the official EAS 1.4.0 contracts. It is not an EAS Foundation deployment and Tensorseed does not operate it. Its code was checked against the official source and is pinned by hash; check-attestation --rpc refuses any other code at that address.",
            r.name, r.chain_id
        ));
    }
}

impl AttestationEncoder for EasEncoder {
    fn id(&self) -> &'static str {
        "eas"
    }

    fn attester_kinds(&self) -> &'static [WalletKind] {
        &[WalletKind::Evm]
    }

    fn plan(&self, rec: &ServingRecord, opts: &EncodeOptions) -> Result<AttestationPlan> {
        let w = parse_wallet(&rec.attester)?;
        if !self.attester_kinds().contains(&w.kind()) {
            return Err(invalid(format!(
                "the eas encoder needs an evm attester (a bare 0x wallet); {} is a {} wallet. Allowed kinds: evm. Use the json target for other wallets.",
                rec.attester,
                w.kind().as_str()
            )));
        }
        if rec.compute_hash()? != rec.record_sha256 {
            return Err(invalid(
                "the record's record_sha256 does not match its contents",
            ));
        }
        let net = resolve(opts)?;
        let data = Data::from_record(rec)?;
        let calldata = call(
            SIG_ATTEST,
            &[Abi::Tuple(vec![
                word_b32(hex32(SCHEMA_UID, "schema uid")?),
                Abi::Tuple(vec![
                    word_addr([0; 20]),
                    word_u64(rec.expires_at),
                    word_bool(true),
                    word_b32([0; 32]),
                    Abi::Dyn(data.encode()),
                    word_u64(0),
                ]),
            ])],
        );
        let f = |n: &str, v: String| DecodedField {
            name: n.into(),
            value: v,
        };
        let mut decoded = vec![
            f("schema", SCHEMA_UID.into()),
            f("recipient", ZERO_ADDRESS.into()),
            f(
                "expirationTime",
                if rec.expires_at == 0 {
                    "0 (none)".into()
                } else {
                    format!("{} (Unix seconds, the claim's expires_at)", rec.expires_at)
                },
            ),
            f("revocable", "true".into()),
            f("refUID", ZERO_UID.into()),
            f("value", "0".into()),
        ];
        decoded.extend(data.fields());
        let mut warnings = vec![NOTE.to_string()];
        deployment_warnings(&net, &mut warnings);
        if rec.expires_at != 0 {
            warnings.push(
                "The claim expires, so the attestation carries the same expirationTime and EAS readers treat it as inactive after that time."
                    .into(),
            );
        }
        let to = hex_prefixed(&net.eas);
        Ok(AttestationPlan {
            schema: PLAN_SCHEMA.into(),
            encoder: "eas".into(),
            target: opts.target.clone(),
            action: PlanAction::Attest,
            chain: Some(ChainRef {
                id: net.chain_id,
                name: net.name.clone(),
            }),
            cluster: None,
            to: Some(to.clone()),
            from: Some(rec.attester.clone()),
            value: Some("0".into()),
            calldata: Some(hex_prefixed(&calldata)),
            instructions: None,
            transaction: None,
            payload: None,
            schema_uid: Some(SCHEMA_UID.into()),
            decoded,
            record_sha256: Some(rec.record_sha256.clone()),
            claim_sha256: Some(rec.claim_sha256.clone()),
            warnings,
            steps: vec![
                format!(
                    "Check that the chain is {} (id {}) and that the call goes to {to}.",
                    net.name, net.chain_id
                ),
                "Read the decoded fields. They are what will be public.".into(),
                format!(
                    "In the wallet {} (it must be the sender, because EAS records the sender as the attester), send a transaction to that address with value 0 and the calldata above.",
                    rec.attester
                ),
                "Keep the attestation UID from the Attested event or from the EAS explorer. It is what you pass to a revocation later.".into(),
                "Save the attestation as JSON (see docs/INTEGRATE-A-MARKETPLACE.md) and run tensorseed check-attestation against your claim.".into(),
            ],
        })
    }

    fn revoke_plan(&self, uid: &str, opts: &EncodeOptions) -> Result<AttestationPlan> {
        let uidb = hex32(&uid.to_ascii_lowercase(), "the attestation uid")?;
        if uidb == [0; 32] {
            return Err(invalid("the attestation uid is all zeros"));
        }
        if let Some(a) = &opts.attester {
            let k = parse_wallet(a)?.kind();
            if !self.attester_kinds().contains(&k) {
                return Err(invalid(format!(
                    "the eas encoder only knows evm attesters; {a} is a {} wallet",
                    k.as_str()
                )));
            }
        }
        let net = resolve(opts)?;
        let calldata = call(
            SIG_REVOKE,
            &[Abi::Tuple(vec![
                word_b32(hex32(SCHEMA_UID, "schema uid")?),
                Abi::Tuple(vec![word_b32(uidb), word_u64(0)]),
            ])],
        );
        let mut warnings = vec![
            "A revocation cannot be taken back. EAS keeps the attestation and adds a revocation time, and readers treat it as inactive at once.".into(),
            "EAS accepts a revocation only from the wallet that made the attestation.".into(),
        ];
        deployment_warnings(&net, &mut warnings);
        let to = hex_prefixed(&net.eas);
        let f = |n: &str, v: String| DecodedField {
            name: n.into(),
            value: v,
        };
        Ok(AttestationPlan {
            schema: PLAN_SCHEMA.into(),
            encoder: "eas".into(),
            target: opts.target.clone(),
            action: PlanAction::Revoke,
            chain: Some(ChainRef {
                id: net.chain_id,
                name: net.name.clone(),
            }),
            cluster: None,
            to: Some(to.clone()),
            from: opts.attester.clone(),
            value: Some("0".into()),
            calldata: Some(hex_prefixed(&calldata)),
            instructions: None,
            transaction: None,
            payload: None,
            schema_uid: Some(SCHEMA_UID.into()),
            decoded: vec![
                f("schema", SCHEMA_UID.into()),
                f("uid", hex_prefixed(&uidb)),
                f("value", "0".into()),
            ],
            record_sha256: None,
            claim_sha256: None,
            warnings,
            steps: vec![
                format!(
                    "Check that the chain is {} (id {}) and that the call goes to {to}.",
                    net.name, net.chain_id
                ),
                "Check that the uid is the attestation you mean to revoke.".into(),
                "In the wallet that made the attestation, send a transaction to that address with value 0 and the calldata above.".into(),
                "To serve again, write a new claim and attest that; a revoked attestation stays revoked.".into(),
            ],
        })
    }

    fn registration_plan(&self, opts: &EncodeOptions) -> Result<AttestationPlan> {
        let net = resolve(opts)?;
        let calldata = call(
            SIG_REGISTER,
            &[
                Abi::Dyn(SCHEMA.as_bytes().to_vec()),
                word_addr([0; 20]),
                word_bool(true),
            ],
        );
        let f = |n: &str, v: String| DecodedField {
            name: n.into(),
            value: v,
        };
        let mut warnings = vec![
            "Registration is permanent and the schema cannot be edited. Any change to the schema string would be a different UID.".into(),
            "Registering a schema that already exists fails. Check the UID in an EAS explorer first.".into(),
        ];
        deployment_warnings(&net, &mut warnings);
        let to = hex_prefixed(&net.registry);
        Ok(AttestationPlan {
            schema: PLAN_SCHEMA.into(),
            encoder: "eas".into(),
            target: opts.target.clone(),
            action: PlanAction::RegisterSchema,
            chain: Some(ChainRef {
                id: net.chain_id,
                name: net.name.clone(),
            }),
            cluster: None,
            to: Some(to.clone()),
            from: None,
            value: Some("0".into()),
            calldata: Some(hex_prefixed(&calldata)),
            instructions: None,
            transaction: None,
            payload: None,
            schema_uid: Some(SCHEMA_UID.into()),
            decoded: vec![
                f("schema", SCHEMA.into()),
                f("resolver", ZERO_ADDRESS.into()),
                f("revocable", "true".into()),
                f("resultingSchemaUid", SCHEMA_UID.into()),
            ],
            record_sha256: None,
            claim_sha256: None,
            warnings,
            steps: vec![
                format!(
                    "Check that the chain is {} (id {}) and that the call goes to the schema registry {to}.",
                    net.name, net.chain_id
                ),
                format!(
                    "Check that no schema with UID {SCHEMA_UID} exists there yet."
                ),
                "Send a transaction from your own wallet to that address with value 0 and the calldata above. Any wallet may register; it pays the gas and does not become the attester of anything.".into(),
                format!(
                    "Confirm the Registered event (or the registry's getSchema) shows UID {SCHEMA_UID}. If the UID differs, stop: the schema string was not the frozen one."
                ),
            ],
        })
    }

    fn check(&self, rec: &ServingRecord, onchain: &[u8], now_unix: i64) -> Result<Vec<Check>> {
        let a = OnChain::parse(onchain)?;
        let mut out = Vec::new();
        if a.time == 0 {
            out.push(check(
                "attestation",
                Status::Fail,
                "the copy has time 0: EAS returns an empty record for a uid that does not exist",
            ));
            return Ok(out);
        }
        out.push(check(
            "attestation",
            Status::Pass,
            match &a.uid {
                Some(u) => format!("{u}, made at Unix time {}", a.time),
                None => format!("made at Unix time {} (the copy has no uid)", a.time),
            },
        ));
        out.push(if a.schema == SCHEMA_UID {
            check(
                "schema",
                Status::Pass,
                format!("{SCHEMA_UID}, the frozen Tensorseed schema"),
            )
        } else {
            check(
                "schema",
                Status::Fail,
                format!("the attestation uses schema {}, not {SCHEMA_UID}", a.schema),
            )
        });
        out.push(if a.attester == rec.attester {
            check(
                "attester",
                Status::Pass,
                format!("{} is the claim's seller_wallet", a.attester),
            )
        } else {
            check(
                "attester",
                Status::Fail,
                format!(
                    "sent by {}, not the claim's seller_wallet {}",
                    a.attester, rec.attester
                ),
            )
        });
        out.push(match Data::decode(&a.data) {
            Err(e) => check("data", Status::Fail, e.to_string()),
            Ok(d) => {
                let want = Data::from_record(rec)?;
                let diffs: Vec<String> = want
                    .fields()
                    .into_iter()
                    .zip(d.fields())
                    .filter(|(w, g)| w.value != g.value)
                    .map(|(w, g)| {
                        format!("{} is {:?}, the claim gives {:?}", w.name, g.value, w.value)
                    })
                    .collect();
                if diffs.is_empty() {
                    check(
                        "data",
                        Status::Pass,
                        "all ten schema fields equal what the claim gives",
                    )
                } else {
                    check("data", Status::Fail, diffs.join("; "))
                }
            }
        });
        out.push(if a.expiration == rec.expires_at {
            check(
                "expiration_time",
                Status::Pass,
                if a.expiration == 0 {
                    "0, and the claim does not expire".into()
                } else {
                    format!("{} equals the claim's expires_at", a.expiration)
                },
            )
        } else {
            check(
                "expiration_time",
                Status::Fail,
                format!(
                    "the attestation says {}, the claim's expires_at is {}",
                    a.expiration, rec.expires_at
                ),
            )
        });
        out.push(if a.revocable {
            check("revocable", Status::Pass, "true")
        } else {
            check(
                "revocable",
                Status::Fail,
                "the attestation cannot be revoked; Tensorseed's schema is revocable and a non-revocable one cannot be withdrawn",
            )
        });
        out.push(if a.recipient == ZERO_ADDRESS {
            check("recipient", Status::Pass, "zero, as Tensorseed writes it")
        } else {
            check(
                "recipient",
                Status::Fail,
                format!(
                    "recipient is {}, Tensorseed writes the zero address",
                    a.recipient
                ),
            )
        });
        out.push(if a.ref_uid == ZERO_UID {
            check("ref_uid", Status::Pass, "zero, as Tensorseed writes it")
        } else {
            check(
                "ref_uid",
                Status::Fail,
                format!(
                    "refUID is {}, a serving attestation references nothing",
                    a.ref_uid
                ),
            )
        });
        out.push(if a.revocation != 0 || a.revoked == Some(true) {
            check(
                "revocation",
                Status::Fail,
                if a.revocation == 0 {
                    "the copy says the attestation is revoked".into()
                } else {
                    format!("revoked on chain at Unix time {}", a.revocation)
                },
            )
        } else {
            check(
                "revocation",
                Status::Pass,
                "not revoked on chain in this copy",
            )
        });
        out.push(match i64::try_from(a.expiration) {
            Ok(x) if a.expiration != 0 && now_unix > x => check(
                "expired",
                Status::Fail,
                format!("expired at Unix time {}", a.expiration),
            ),
            _ => check("expired", Status::Pass, "not expired"),
        });
        Ok(out)
    }

    fn summarize(&self, onchain: &[u8], now_unix: i64) -> Result<AttestationSummary> {
        let a = OnChain::parse(onchain)?;
        let d = Data::decode(&a.data)?;
        let expired = a.expiration != 0 && i64::try_from(a.expiration).is_ok_and(|x| now_unix > x);
        Ok(AttestationSummary {
            uid: a.uid.clone(),
            claim_sha256: hex::encode(d.claim_sha256),
            public_base_url: d.public_base_url,
            served_model_id: d.served_model_id,
            live: a.time != 0
                && a.schema == SCHEMA_UID
                && a.revocation == 0
                && a.revoked != Some(true)
                && !expired,
        })
    }
}

// ---------------------------------------------------------------------------
// Reading an attestation from a node (pure helpers; the CLI does the I/O).
// ---------------------------------------------------------------------------

/// Topic 0 of EAS `Attested(address indexed recipient, address indexed
/// attester, bytes32 uid, bytes32 indexed schemaUID)`.
pub const ATTESTED_TOPIC: &str =
    "0x8bf46bf4cfd674fa735a3d63ec1c9ad4153f033c290341f3a588b75685141b35";

const SIG_GET_ATTESTATION: &str = "getAttestation(bytes32)";

/// What `check-attestation --rpc` needs to know about a target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcTarget {
    /// The EIP-155 chain id the node must report.
    pub chain_id: u64,
    /// The EAS contract, `0x` and 40 lowercase hex.
    pub eas: String,
    /// The pinned keccak-256 of the EAS runtime code, if there is one.
    pub eas_code_hash: Option<String>,
    /// A third-party deployment (named in the report).
    pub third_party: bool,
    /// A short name for reports (`base`, `robinhood-3p`, `chain-1234`).
    pub name: String,
}

/// Resolve a target for reading: a named network, or the bare `eas` target
/// with its chain id and EAS address. Reading needs no schema registry, so
/// the bare target does not ask for one.
///
/// # Errors
///
/// Fails like the encoder does for an unknown network or missing options.
pub fn rpc_target(opts: &EncodeOptions) -> Result<RpcTarget> {
    let mut o = opts.clone();
    if o.network.is_none() && o.schema_registry.is_none() {
        o.schema_registry = Some(ZERO_ADDRESS.into());
    }
    let r = resolve(&o)?;
    Ok(RpcTarget {
        chain_id: r.chain_id,
        eas: hex_prefixed(&r.eas),
        eas_code_hash: r.eas_code_hash.map(str::to_string),
        third_party: r.third_party,
        name: r.name,
    })
}

/// Keccak-256 of contract code, `0x` and 64 hex: the form pins use.
#[must_use]
pub fn code_hash(code: &[u8]) -> String {
    hex_prefixed(&Keccak256::digest(code))
}

/// The call data of `getAttestation(uid)`, `0x` and hex.
///
/// # Errors
///
/// Fails when `uid` is not `0x` and 64 hex digits.
pub fn get_attestation_calldata(uid: &str) -> Result<String> {
    let u = hex32(&uid.to_ascii_lowercase(), "the attestation uid")?;
    Ok(hex_prefixed(&call(SIG_GET_ATTESTATION, &[word_b32(u)])))
}

/// Decode what `getAttestation(uid)` returned into the JSON copy that
/// `check-attestation --attestation` reads (names follow the EAS
/// contracts; numbers are decimal strings).
///
/// The bytes must be exactly the canonical encoding of the record (checked
/// by encoding the result again), so stray offsets, padding, or trailing
/// bytes are refused. An attestation that does not exist comes back from
/// EAS as an all-zero record; it decodes to `time` 0 and the check reports
/// it as missing. A record that exists must carry the uid asked for.
///
/// # Errors
///
/// Fails on a malformed return, or when a record that exists names a
/// different uid than `uid`.
pub fn decode_get_attestation(ret: &[u8], uid: &str) -> Result<Vec<u8>> {
    let bad = |m: &str| invalid(format!("getAttestation returned bad data: {m}"));
    let want = hex32(&uid.to_ascii_lowercase(), "the attestation uid")?;
    if ret.len() < 32 * 11 {
        return Err(bad("too short for an attestation record"));
    }
    let word = |at: usize| -> Result<&[u8]> {
        ret.get(at..at + 32)
            .ok_or_else(|| bad("a word runs past the end"))
    };
    let num = |w: &[u8]| -> Result<u64> {
        if w[..24].iter().any(|x| *x != 0) {
            return Err(bad("a number does not fit in 64 bits"));
        }
        low_u64(w).ok_or_else(|| bad("a short word"))
    };
    if num(word(0)?)? != 32 {
        return Err(bad("the record does not start at offset 32"));
    }
    let tuple = 32usize;
    let w = |i: usize| word(tuple + i * 32);
    let data_off = usize::try_from(num(w(9)?)?).map_err(|_| bad("offset too large"))?;
    let len_at = tuple
        .checked_add(data_off)
        .ok_or_else(|| bad("offset overflow"))?;
    let data_len = usize::try_from(num(word(len_at)?)?).map_err(|_| bad("length too large"))?;
    let start = len_at + 32;
    let end = start
        .checked_add(data_len)
        .ok_or_else(|| bad("length overflow"))?;
    let data = ret
        .get(start..end)
        .ok_or_else(|| bad("the data runs past the end"))?
        .to_vec();
    let b32 = |i: usize| -> Result<[u8; 32]> { w(i)?.try_into().map_err(|_| bad("a short word")) };
    let addr = |i: usize| -> Result<[u8; 20]> {
        let x = w(i)?;
        if x[..12].iter().any(|v| *v != 0) {
            return Err(bad("an address has stray high bytes"));
        }
        x[12..].try_into().map_err(|_| bad("a short word"))
    };
    let (uid_b, schema_b, time, exp, rev) =
        (b32(0)?, b32(1)?, num(w(2)?)?, num(w(3)?)?, num(w(4)?)?);
    let (ref_b, recipient, attester) = (b32(5)?, addr(6)?, addr(7)?);
    let revocable = match w(8)?[..] {
        ref x if x[..31].iter().all(|v| *v == 0) && x[31] <= 1 => x[31] == 1,
        _ => return Err(bad("revocable is not 0 or 1")),
    };
    let again = encode_tuple(&[Abi::Tuple(vec![
        word_b32(uid_b),
        word_b32(schema_b),
        word_u64(time),
        word_u64(exp),
        word_u64(rev),
        word_b32(ref_b),
        word_addr(recipient),
        word_addr(attester),
        word_bool(revocable),
        Abi::Dyn(data.clone()),
    ])]);
    if again != ret {
        return Err(bad(
            "not the canonical encoding (offsets, padding, or trailing bytes differ)",
        ));
    }
    if time != 0 && uid_b != want {
        return Err(invalid(format!(
            "the node returned an attestation with uid {}, not the uid asked for ({}); do not trust this answer",
            hex_prefixed(&uid_b),
            hex_prefixed(&want)
        )));
    }
    let v = serde_json::json!({
        "uid": hex_prefixed(&uid_b),
        "schema": hex_prefixed(&schema_b),
        "time": time.to_string(),
        "expirationTime": exp.to_string(),
        "revocationTime": rev.to_string(),
        "refUID": hex_prefixed(&ref_b),
        "recipient": hex_prefixed(&recipient),
        "attester": hex_prefixed(&attester),
        "revocable": revocable,
        "data": hex_prefixed(&data),
    });
    serde_json::to_vec(&v).map_err(|e| invalid(e.to_string()))
}

/// The attestation a transaction made, read from its receipt (the JSON
/// result of `eth_getTransactionReceipt`): the uid of the one `Attested`
/// event that `eas` emitted for the frozen schema, and the block the
/// transaction is in.
///
/// # Errors
///
/// Fails when the receipt is malformed, the transaction failed, or it does
/// not hold exactly one matching event (a batch transaction needs `--uid`).
pub fn uid_from_receipt(receipt: &Value, eas: &str) -> Result<(String, u64)> {
    let eas = eas.to_ascii_lowercase();
    if receipt.get("status").and_then(Value::as_str) != Some("0x1") {
        return Err(invalid(
            "the transaction did not succeed (its receipt status is not 0x1)",
        ));
    }
    let block = receipt
        .get("blockNumber")
        .and_then(Value::as_str)
        .and_then(|s| s.strip_prefix("0x"))
        .and_then(|h| u64::from_str_radix(h, 16).ok())
        .ok_or_else(|| invalid("the receipt has no blockNumber"))?;
    let logs = receipt
        .get("logs")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("the receipt has no logs"))?;
    let mut found = Vec::new();
    for l in logs {
        let topics: Vec<String> = l
            .get("topics")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_ascii_lowercase)
                    .collect()
            })
            .unwrap_or_default();
        let from = l
            .get("address")
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase);
        if from.as_deref() == Some(&eas)
            && topics.len() == 4
            && topics[0] == ATTESTED_TOPIC
            && topics[3] == SCHEMA_UID
            && l.get("removed").and_then(Value::as_bool) != Some(true)
        {
            let data = l
                .get("data")
                .and_then(Value::as_str)
                .and_then(|s| s.strip_prefix("0x"))
                .and_then(|h| hex::decode(h).ok())
                .filter(|d| d.len() == 32)
                .ok_or_else(|| invalid("an Attested event has data that is not one 32 byte uid"))?;
            found.push(hex_prefixed(&data));
        }
    }
    match found.len() {
        1 => Ok((found.remove(0), block)),
        0 => Err(invalid(format!(
            "the transaction has no Attested event from {eas} for the Tensorseed schema {SCHEMA_UID}"
        ))),
        n => Err(invalid(format!(
            "the transaction has {n} Attested events for the Tensorseed schema; pass the one you mean with --uid"
        ))),
    }
}

// ---------------------------------------------------------------------------
// The copy of an attestation read back from the chain.
// ---------------------------------------------------------------------------

/// An attestation as EAS returns it (`getAttestation`), as JSON. Names
/// follow the EAS contracts, and the common explorer and library spellings
/// are read too (`id` for `uid`, `schemaId`, `refUid`).
struct OnChain {
    uid: Option<String>,
    schema: String,
    attester: String,
    recipient: String,
    ref_uid: String,
    revocable: bool,
    time: u64,
    expiration: u64,
    revocation: u64,
    revoked: Option<bool>,
    data: Vec<u8>,
}

impl OnChain {
    fn parse(raw: &[u8]) -> Result<Self> {
        let mut v: Value = serde_json::from_slice(raw)
            .map_err(|e| invalid(format!("the attestation copy is not JSON: {e}")))?;
        // An explorer API wraps the record; take the record out.
        for k in ["getAttestation", "attestation"] {
            if let Some(inner) = v.get("data").and_then(|d| d.get(k)).cloned() {
                v = inner;
            } else if let Some(inner) = v.get(k).filter(|x| x.is_object()).cloned() {
                v = inner;
            }
        }
        if !v.is_object() {
            return Err(invalid("the attestation copy must be a JSON object"));
        }
        let get = |keys: &[&str]| keys.iter().find_map(|k| v.get(*k));
        let need = |keys: &[&str]| -> Result<&Value> {
            get(keys).ok_or_else(|| invalid(format!("the attestation copy has no {}", keys[0])))
        };
        let text = |keys: &[&str]| -> Result<String> {
            need(keys)?
                .as_str()
                .map(str::to_ascii_lowercase)
                .ok_or_else(|| invalid(format!("{} must be a string", keys[0])))
        };
        let num = |keys: &[&str]| -> Result<u64> {
            match need(keys)? {
                Value::Number(n) => n.as_u64(),
                Value::String(s)
                    if !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    s.parse().ok()
                }
                _ => None,
            }
            .ok_or_else(|| {
                invalid(format!(
                    "{} must be a whole number (a JSON number or a decimal string)",
                    keys[0]
                ))
            })
        };
        let schema = match get(&["schema", "schemaId"]) {
            Some(Value::String(s)) => s.to_ascii_lowercase(),
            Some(o) if o.get("id").and_then(Value::as_str).is_some() => {
                o["id"].as_str().unwrap_or_default().to_ascii_lowercase()
            }
            _ => return Err(invalid("the attestation copy has no schema")),
        };
        let attester = text(&["attester"])?;
        let recipient = text(&["recipient"])?;
        let ref_uid = text(&["refUID", "refUid", "ref_uid"])?;
        address(&attester, "attester")?;
        address(&recipient, "recipient")?;
        hex32(&schema, "schema")?;
        hex32(&ref_uid, "refUID")?;
        let uid = get(&["uid", "id"])
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase);
        if let Some(u) = &uid {
            hex32(u, "uid")?;
        }
        let revocable = need(&["revocable"])?
            .as_bool()
            .ok_or_else(|| invalid("revocable must be true or false"))?;
        let data_hex = text(&["data"])?;
        let data = data_hex
            .strip_prefix("0x")
            .and_then(|h| hex::decode(h).ok())
            .ok_or_else(|| invalid("data must be 0x and hex"))?;
        Ok(Self {
            uid,
            schema,
            attester,
            recipient,
            ref_uid,
            revocable,
            time: num(&["time"])?,
            expiration: num(&["expirationTime", "expiration_time"])?,
            revocation: num(&["revocationTime", "revocation_time"])?,
            revoked: get(&["revoked"]).and_then(Value::as_bool),
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_uid_is_the_computed_one() {
        assert_eq!(schema_uid(), SCHEMA_UID);
    }

    #[test]
    fn selectors_are_the_documented_ones() {
        assert_eq!(hex::encode(selector(SIG_ATTEST)), "f17325e7");
        assert_eq!(hex::encode(selector(SIG_REVOKE)), "46926267");
        assert_eq!(hex::encode(selector(SIG_REGISTER)), "60d7a278");
    }

    #[test]
    fn data_round_trips_and_refuses_non_canonical_bytes() {
        let d = Data {
            claim_sha256: [1; 32],
            catalog: "main".into(),
            repo: "org/tiny".into(),
            revision: "0".repeat(40),
            served_model_id: "org/tiny".into(),
            public_base_url: "https://llm.example.com/v1".into(),
            runtime: "llama-cpp".into(),
            entrypoint: "gguf:tiny-q4.gguf".into(),
            response_pubkey: [2; 32],
            started_at: 1_796_083_200,
        };
        let enc = d.encode();
        assert_eq!(Data::decode(&enc).unwrap(), d);
        let mut trailing = enc.clone();
        trailing.push(0);
        assert!(Data::decode(&trailing).is_err());
        let mut dirty = enc.clone();
        // Padding after the first string's bytes must be zero.
        let off = usize::from(enc[32 * 2 - 1]);
        dirty[off + 32 + 4] = 1;
        assert!(Data::decode(&dirty).is_err());
        assert!(Data::decode(&enc[..enc.len() - 32]).is_err());
        assert!(Data::decode(&[0u8; 100]).is_err());
        let mut huge = enc;
        huge[32 + 8] = 1; // an offset far outside the data
        assert!(Data::decode(&huge).is_err());
    }
}
