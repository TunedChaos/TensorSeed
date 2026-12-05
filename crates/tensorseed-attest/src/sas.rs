// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! The `sas` encoder: the Solana Attestation Service
//! (docs/plans/0.4.3.md; design in docs/plans/0.4.2.md, section 6).
//!
//! A seller whose claim wallet is a `solana:` wallet publishes the same ten
//! fields as the EAS schema through the official SAS program. Every address
//! is derived from the claim:
//!
//! - the **credential** is `["credential", wallet, "tensorseed"]`, owned by
//!   the claim wallet, which is also its only authorized signer;
//! - the **schema** is `["schema", credential, "tensorseed.serving-claim",
//!   1]`, with the frozen layout and field names below;
//! - the **attestation** is `["attestation", credential, schema, nonce]`
//!   with the claim's `claim_sha256` as the nonce, so one claim has exactly
//!   one address and a second attestation of it is refused by the program.
//!
//! A plan is a list of instructions, never a transaction: the wallet adds a
//! recent blockhash, signs, and sends. Revoking closes the attestation
//! account, which leaves no record in account state, so a missing account
//! means "not attested, or revoked".
//!
//! The program is upgradeable. Its deployed code is pinned by hash
//! ([`PROGRAM_CODE_SHA256`]); `check-attestation --rpc` fails when the code
//! on chain differs. See docs/plans/0.4.3.md for what that pin covers and
//! what it does not.
//!
//! Everything here is pure: no network, no key, no clock.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use curve25519_dalek::edwards::CompressedEdwardsY;
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};
use tensorseed_verify::claim_check::{Status, check};
use tensorseed_verify::wallet::{WalletKind, parse_wallet};

use crate::eas::Data;
use crate::plan::{
    AccountMeta, AttestationPlan, ClusterRef, DecodedField, EncodeOptions, Instruction,
    PLAN_SCHEMA, PlanAction, TargetInfo,
};
use crate::{AttestationEncoder, AttestationSummary, Check, Result, ServingRecord, invalid};

/// The official Solana Attestation Service program (the same id on mainnet
/// and devnet).
pub const PROGRAM_ID: &str = "22zoJMtdu4tQc2PzL74ZUT7FrwgB1Udec8DdW4yw4BdG";
/// The system program.
pub const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
/// The upgradeable BPF loader that owns the program.
pub const UPGRADEABLE_LOADER: &str = "BPFLoaderUpgradeab1e11111111111111111111111";
/// The program's program data account (where its code lives), on both
/// clusters.
pub const PROGRAM_DATA: &str = "HqaxR5hg8yYyuM5QPiWMhSAvXGWwfDBbvthvYpqMQ73v";
/// SHA-256 of the program data account's bytes after its 45-byte header:
/// the deployed code, as it is stored (zero padded). Identical on mainnet
/// and devnet. A change means the program was upgraded.
pub const PROGRAM_CODE_SHA256: &str =
    "afacc7215d6ab6759bcf5edb958a1ad1d9de7559d53ac807c6aa4775a1a5a357";
/// The frozen credential name.
pub const CREDENTIAL_NAME: &str = "tensorseed";
/// The frozen schema name.
pub const SCHEMA_NAME: &str = "tensorseed.serving-claim";
/// The frozen schema version.
pub const SCHEMA_VERSION: u8 = 1;
/// The schema description written at registration. It is not checked:
/// the seller can change it, and it changes no address.
pub const SCHEMA_DESCRIPTION: &str =
    "Tensorseed serving claim: the ts.serving-record/1 fields of a ts.served-weights/1 claim";
/// The frozen layout: `VecU8` (13), seven `String` (12), `VecU8`, `U64` (3).
pub const LAYOUT: [u8; 10] = [13, 12, 12, 12, 12, 12, 12, 12, 13, 3];
/// The frozen field names, in order (the same names as the EAS schema).
pub const FIELD_NAMES: [&str; 10] = [
    "claimSha256",
    "catalog",
    "repo",
    "revision",
    "servedModelId",
    "publicBaseUrl",
    "runtime",
    "entrypoint",
    "responsePubkey",
    "startedAt",
];
/// The largest attestation data a plan carries. A Solana transaction is
/// 1,232 bytes; this leaves room for the signature, the six accounts, and a
/// priority fee instruction.
pub const MAX_DATA_BYTES: usize = 800;

const SEED_CREDENTIAL: &[u8] = b"credential";
const SEED_SCHEMA: &[u8] = b"schema";
const SEED_ATTESTATION: &[u8] = b"attestation";
const SEED_EVENT_AUTHORITY: &[u8] = b"__event_authority";

const IX_CREATE_CREDENTIAL: u8 = 0;
const IX_CREATE_SCHEMA: u8 = 1;
const IX_CREATE_ATTESTATION: u8 = 6;
const IX_CLOSE_ATTESTATION: u8 = 7;

const DISC_CREDENTIAL: u8 = 0;
const DISC_SCHEMA: u8 = 1;
const DISC_ATTESTATION: u8 = 2;

/// A Solana cluster Tensorseed knows by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cluster {
    /// The part after `sas:` in a target.
    pub name: &'static str,
    /// The genesis hash (base58). `--rpc` refuses a node on another cluster.
    pub genesis_hash: &'static str,
    /// The program's upgrade authority when it was pinned. A different
    /// authority is reported, not refused (the code pin is what counts).
    pub upgrade_authority: &'static str,
    /// What it is.
    pub note: &'static str,
}

/// The clusters. There is no bare `sas` target: the program id is compiled
/// in, and a plan for another program would be a way to be tricked.
pub const CLUSTERS: [Cluster; 2] = [
    Cluster {
        name: "mainnet",
        genesis_hash: "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
        upgrade_authority: "8b9gfG1UTVxaANPdrC19jnmd5XFeHFYei96eEjjFfiDP",
        note: "the official Solana Attestation Service on Solana mainnet; the program is upgradeable and its code is pinned by hash",
    },
    Cluster {
        name: "devnet",
        genesis_hash: "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG",
        upgrade_authority: "FC2HWzdiw8U5mLu9trXWPDknuhwaVnaeCQu6pQySVSt3",
        note: "the same program on the Solana devnet test cluster; rehearse here first",
    },
];

pub(crate) fn list_targets() -> Vec<TargetInfo> {
    CLUSTERS
        .iter()
        .map(|c| TargetInfo {
            target: format!("sas:{}", c.name),
            encoder: "sas".into(),
            wallet_kinds: vec![WalletKind::Solana.as_str().to_string()],
            note: c.note.into(),
        })
        .collect()
}

/// The cluster for a network name.
///
/// # Errors
///
/// Fails for an unknown name.
pub fn cluster(name: &str) -> Result<&'static Cluster> {
    CLUSTERS.iter().find(|c| c.name == name).ok_or_else(|| {
        invalid(format!(
            "unknown Solana cluster {name:?}; use sas:mainnet or sas:devnet"
        ))
    })
}

// ---------------------------------------------------------------------------
// Addresses.
// ---------------------------------------------------------------------------

/// Decode a base58 address of exactly 32 bytes, in its canonical form.
///
/// # Errors
///
/// Fails on anything else, naming `what`.
pub fn decode_address(s: &str, what: &str) -> Result<[u8; 32]> {
    let b = bs58::decode(s)
        .into_vec()
        .map_err(|_| invalid(format!("{what} is not base58")))?;
    let a: [u8; 32] = b
        .try_into()
        .map_err(|_| invalid(format!("{what} is not 32 bytes")))?;
    if bs58::encode(a).into_string() != s {
        return Err(invalid(format!("{what} is not in canonical base58")));
    }
    Ok(a)
}

/// A 32-byte address as base58.
#[must_use]
pub fn encode_address(a: &[u8; 32]) -> String {
    bs58::encode(a).into_string()
}

fn known(s: &str) -> [u8; 32] {
    // The constants above are tested to decode.
    decode_address(s, "a built-in address").unwrap_or([0; 32])
}

/// The program id as bytes.
#[must_use]
pub fn program_id() -> [u8; 32] {
    known(PROGRAM_ID)
}

/// True when 32 bytes are a valid compressed Ed25519 point. A program
/// derived address must not be one (the same test as the Solana runtime).
#[must_use]
pub fn is_on_curve(b: &[u8; 32]) -> bool {
    CompressedEdwardsY(*b).decompress().is_some()
}

/// `create_program_address`: SHA-256 of the seeds, `program`, and
/// `"ProgramDerivedAddress"`, or `None` when it lands on the curve.
#[must_use]
pub fn create_program_address(seeds: &[&[u8]], program: &[u8; 32]) -> Option<[u8; 32]> {
    if seeds.len() > 16 || seeds.iter().any(|s| s.len() > 32) {
        return None;
    }
    let mut h = Sha256::new();
    for s in seeds {
        h.update(s);
    }
    h.update(program);
    h.update(b"ProgramDerivedAddress");
    let a: [u8; 32] = h.finalize().into();
    (!is_on_curve(&a)).then_some(a)
}

/// `find_program_address`: the first bump from 255 down whose address is
/// off the curve.
///
/// # Panics
///
/// Never in practice (no bump works with probability 2^-256); the seeds
/// used here are short and fixed.
#[must_use]
pub fn find_program_address(seeds: &[&[u8]], program: &[u8; 32]) -> ([u8; 32], u8) {
    for bump in (0..=255u8).rev() {
        let b = [bump];
        let mut s: Vec<&[u8]> = seeds.to_vec();
        s.push(&b);
        if let Some(a) = create_program_address(&s, program) {
            return (a, bump);
        }
    }
    panic!("no program address for these seeds")
}

/// The seller's credential: `["credential", authority, "tensorseed"]`.
#[must_use]
pub fn credential_address(authority: &[u8; 32]) -> [u8; 32] {
    find_program_address(
        &[SEED_CREDENTIAL, authority, CREDENTIAL_NAME.as_bytes()],
        &program_id(),
    )
    .0
}

/// The seller's schema: `["schema", credential, "tensorseed.serving-claim",
/// [1]]`.
#[must_use]
pub fn schema_address(credential: &[u8; 32]) -> [u8; 32] {
    find_program_address(
        &[
            SEED_SCHEMA,
            credential,
            SCHEMA_NAME.as_bytes(),
            &[SCHEMA_VERSION],
        ],
        &program_id(),
    )
    .0
}

/// An attestation: `["attestation", credential, schema, nonce]`.
#[must_use]
pub fn attestation_address(credential: &[u8; 32], schema: &[u8; 32], nonce: &[u8; 32]) -> [u8; 32] {
    find_program_address(
        &[SEED_ATTESTATION, credential, schema, nonce],
        &program_id(),
    )
    .0
}

/// The program's event authority, `["__event_authority"]`.
#[must_use]
pub fn event_authority() -> [u8; 32] {
    find_program_address(&[SEED_EVENT_AUTHORITY], &program_id()).0
}

/// Every address for one seller and, optionally, one claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Addresses {
    /// The claim wallet: credential authority, signer, and payer.
    pub wallet: [u8; 32],
    /// The credential.
    pub credential: [u8; 32],
    /// The schema.
    pub schema: [u8; 32],
    /// The attestation, for a claim.
    pub attestation: Option<[u8; 32]>,
}

/// The Ed25519 key of a `solana:` wallet (canonical or bare base58).
///
/// # Errors
///
/// Fails for any other wallet kind or a malformed key.
pub fn wallet_key(wallet: &str) -> Result<[u8; 32]> {
    let full = if wallet.contains(':') || wallet.starts_with("0x") {
        wallet.to_string()
    } else {
        format!("solana:{wallet}")
    };
    let w = parse_wallet(&full)?;
    if w.kind() != WalletKind::Solana {
        return Err(invalid(format!(
            "the sas encoder needs a solana wallet; {wallet} is a {} wallet. Use an eas target for an evm wallet, or the json target",
            w.kind().as_str()
        )));
    }
    let b58 = w.as_str().trim_start_matches("solana:");
    decode_address(b58, "the wallet")
}

/// The addresses for `wallet`, and for the claim with `claim_sha256` (hex)
/// when given.
///
/// # Errors
///
/// Fails for a wallet that is not a Solana wallet, or a hash that is not
/// 32 bytes of hex.
pub fn addresses(wallet: &str, claim_sha256: Option<&str>) -> Result<Addresses> {
    let w = wallet_key(wallet)?;
    let credential = credential_address(&w);
    let schema = schema_address(&credential);
    let attestation = claim_sha256
        .map(|h| nonce(h).map(|n| attestation_address(&credential, &schema, &n)))
        .transpose()?;
    Ok(Addresses {
        wallet: w,
        credential,
        schema,
        attestation,
    })
}

fn nonce(claim_sha256: &str) -> Result<[u8; 32]> {
    hex::decode(claim_sha256)
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| invalid("claim_sha256 is not 32 bytes of hex"))
}

// ---------------------------------------------------------------------------
// Data and instruction encoding (little endian, u32 length prefixes).
// ---------------------------------------------------------------------------

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    // Every field is bounded far below u32::MAX by the record limits.
    out.extend_from_slice(&u32::try_from(b.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(b);
}

fn put_u32(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes());
}

/// The attestation data for the frozen layout.
#[must_use]
pub fn encode_data(d: &Data) -> Vec<u8> {
    let mut out = Vec::new();
    put_bytes(&mut out, &d.claim_sha256);
    for s in [
        &d.catalog,
        &d.repo,
        &d.revision,
        &d.served_model_id,
        &d.public_base_url,
        &d.runtime,
        &d.entrypoint,
    ] {
        put_bytes(&mut out, s.as_bytes());
    }
    put_bytes(&mut out, &d.response_pubkey);
    out.extend_from_slice(&d.started_at.to_le_bytes());
    out
}

/// A strict little-endian reader.
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    what: &'static str,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8], what: &'static str) -> Self {
        Self { b, at: 0, what }
    }
    fn bad(&self, m: &str) -> crate::Error {
        invalid(format!("{}: {m}", self.what))
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .filter(|e| *e <= self.b.len())
            .ok_or_else(|| self.bad("runs past the end"))?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<usize> {
        let b: [u8; 4] = self.take(4)?.try_into().map_err(|_| self.bad("short"))?;
        usize::try_from(u32::from_le_bytes(b)).map_err(|_| self.bad("a length is too large"))
    }
    fn u64(&mut self) -> Result<u64> {
        let b: [u8; 8] = self.take(8)?.try_into().map_err(|_| self.bad("short"))?;
        Ok(u64::from_le_bytes(b))
    }
    fn i64(&mut self) -> Result<i64> {
        let b: [u8; 8] = self.take(8)?.try_into().map_err(|_| self.bad("short"))?;
        Ok(i64::from_le_bytes(b))
    }
    fn key(&mut self) -> Result<[u8; 32]> {
        self.take(32)?.try_into().map_err(|_| self.bad("short"))
    }
    fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()?;
        self.take(n)
    }
    fn text(&mut self) -> Result<String> {
        let b = self.bytes()?;
        String::from_utf8(b.to_vec()).map_err(|_| self.bad("text that is not UTF-8"))
    }
    fn end(&self) -> Result<()> {
        if self.at == self.b.len() {
            Ok(())
        } else {
            Err(self.bad("has trailing bytes"))
        }
    }
}

/// Decode attestation data under the frozen layout. Both `VecU8` fields
/// must be exactly 32 bytes and nothing may follow the last field.
///
/// # Errors
///
/// Fails on any other shape.
pub fn decode_data(b: &[u8]) -> Result<Data> {
    let mut r = Reader::new(b, "attestation data");
    let b32 = |r: &mut Reader<'_>, n: &str| -> Result<[u8; 32]> {
        let v = r.bytes()?;
        v.try_into()
            .map_err(|_| r.bad(&format!("{n} is {} bytes, not 32", v.len())))
    };
    let d = Data {
        claim_sha256: b32(&mut r, "claimSha256")?,
        catalog: r.text()?,
        repo: r.text()?,
        revision: r.text()?,
        served_model_id: r.text()?,
        public_base_url: r.text()?,
        runtime: r.text()?,
        entrypoint: r.text()?,
        response_pubkey: b32(&mut r, "responsePubkey")?,
        started_at: r.u64()?,
    };
    r.end()?;
    Ok(d)
}

/// `CreateCredential(name, [authority])`.
#[must_use]
pub fn create_credential_data(authority: &[u8; 32]) -> Vec<u8> {
    let mut out = vec![IX_CREATE_CREDENTIAL];
    put_bytes(&mut out, CREDENTIAL_NAME.as_bytes());
    put_u32(&mut out, 1);
    out.extend_from_slice(authority);
    out
}

/// `CreateSchema(name, description, layout, field names)`.
#[must_use]
pub fn create_schema_data() -> Vec<u8> {
    let mut out = vec![IX_CREATE_SCHEMA];
    put_bytes(&mut out, SCHEMA_NAME.as_bytes());
    put_bytes(&mut out, SCHEMA_DESCRIPTION.as_bytes());
    put_bytes(&mut out, &LAYOUT);
    put_u32(&mut out, FIELD_NAMES.len());
    for n in FIELD_NAMES {
        put_bytes(&mut out, n.as_bytes());
    }
    out
}

/// `CreateAttestation(nonce, data, expiry)`.
#[must_use]
pub fn create_attestation_data(nonce: &[u8; 32], data: &[u8], expiry: i64) -> Vec<u8> {
    let mut out = vec![IX_CREATE_ATTESTATION];
    out.extend_from_slice(nonce);
    put_bytes(&mut out, data);
    out.extend_from_slice(&expiry.to_le_bytes());
    out
}

/// `CloseAttestation()`.
#[must_use]
pub fn close_attestation_data() -> Vec<u8> {
    vec![IX_CLOSE_ATTESTATION]
}

fn meta(pubkey: &[u8; 32], signer: bool, writable: bool, name: &str) -> AccountMeta {
    AccountMeta {
        pubkey: encode_address(pubkey),
        signer,
        writable,
        name: name.into(),
    }
}

fn instruction(name: &str, accounts: Vec<AccountMeta>, data: &[u8]) -> Instruction {
    Instruction {
        name: name.into(),
        program_id: PROGRAM_ID.into(),
        accounts,
        data_hex: hex::encode(data),
        data_base64: B64.encode(data),
    }
}

/// The two setup instructions for `wallet` (payer, authority, and only
/// signer).
#[must_use]
pub fn setup_instructions(a: &Addresses) -> Vec<Instruction> {
    let system = known(SYSTEM_PROGRAM);
    vec![
        instruction(
            "CreateCredential",
            vec![
                meta(&a.wallet, true, true, "payer"),
                meta(&a.credential, false, true, "credential"),
                meta(&a.wallet, true, false, "authority"),
                meta(&system, false, false, "system_program"),
            ],
            &create_credential_data(&a.wallet),
        ),
        instruction(
            "CreateSchema",
            vec![
                meta(&a.wallet, true, true, "payer"),
                meta(&a.wallet, true, false, "authority"),
                meta(&a.credential, false, false, "credential"),
                meta(&a.schema, false, true, "schema"),
                meta(&system, false, false, "system_program"),
            ],
            &create_schema_data(),
        ),
    ]
}

/// The `CreateAttestation` instruction.
#[must_use]
pub fn attest_instruction(
    a: &Addresses,
    attestation: &[u8; 32],
    data: &[u8],
    nonce: &[u8; 32],
    expiry: i64,
) -> Instruction {
    instruction(
        "CreateAttestation",
        vec![
            meta(&a.wallet, true, true, "payer"),
            meta(&a.wallet, true, false, "authority"),
            meta(&a.credential, false, false, "credential"),
            meta(&a.schema, false, false, "schema"),
            meta(attestation, false, true, "attestation"),
            meta(&known(SYSTEM_PROGRAM), false, false, "system_program"),
        ],
        &create_attestation_data(nonce, data, expiry),
    )
}

/// The `CloseAttestation` instruction. Rent returns to the wallet.
#[must_use]
pub fn close_instruction(a: &Addresses, attestation: &[u8; 32]) -> Instruction {
    instruction(
        "CloseAttestation",
        vec![
            meta(&a.wallet, true, true, "payer"),
            meta(&a.wallet, true, false, "authority"),
            meta(&a.credential, false, false, "credential"),
            meta(attestation, false, true, "attestation"),
            meta(&event_authority(), false, false, "event_authority"),
            meta(&known(SYSTEM_PROGRAM), false, false, "system_program"),
            meta(&program_id(), false, false, "attestation_program"),
        ],
        &close_attestation_data(),
    )
}

// ---------------------------------------------------------------------------
// Accounts as the program writes them.
// ---------------------------------------------------------------------------

/// A credential account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialAccount {
    /// Its authority.
    pub authority: [u8; 32],
    /// Its name.
    pub name: Vec<u8>,
    /// Its authorized signers.
    pub signers: Vec<[u8; 32]>,
}

impl CredentialAccount {
    /// Parse the account data, exactly.
    ///
    /// # Errors
    ///
    /// Fails on a wrong discriminator, short data, or trailing bytes.
    pub fn parse(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b, "credential account");
        if r.u8()? != DISC_CREDENTIAL {
            return Err(r.bad("not a credential (wrong discriminator)"));
        }
        let authority = r.key()?;
        let name = r.bytes()?.to_vec();
        let n = r.u32()?;
        let mut signers = Vec::new();
        for _ in 0..n {
            signers.push(r.key()?);
        }
        r.end()?;
        Ok(Self {
            authority,
            name,
            signers,
        })
    }
}

/// A schema account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaAccount {
    /// The credential it belongs to.
    pub credential: [u8; 32],
    /// Its name.
    pub name: Vec<u8>,
    /// Its description.
    pub description: Vec<u8>,
    /// One type byte per field.
    pub layout: Vec<u8>,
    /// The field names.
    pub field_names: Vec<String>,
    /// Paused schemas refuse new attestations.
    pub is_paused: bool,
    /// Its version.
    pub version: u8,
}

impl SchemaAccount {
    /// Parse the account data, exactly.
    ///
    /// # Errors
    ///
    /// Fails on a wrong discriminator, short data, or trailing bytes.
    pub fn parse(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b, "schema account");
        if r.u8()? != DISC_SCHEMA {
            return Err(r.bad("not a schema (wrong discriminator)"));
        }
        let credential = r.key()?;
        let name = r.bytes()?.to_vec();
        let description = r.bytes()?.to_vec();
        let layout = r.bytes()?.to_vec();
        let names = r.bytes()?;
        let mut nr = Reader::new(names, "schema field names");
        let mut field_names = Vec::new();
        while nr.at < names.len() {
            field_names.push(nr.text()?);
        }
        let is_paused = match r.u8()? {
            0 => false,
            1 => true,
            _ => return Err(r.bad("is_paused is not 0 or 1")),
        };
        let version = r.u8()?;
        r.end()?;
        Ok(Self {
            credential,
            name,
            description,
            layout,
            field_names,
            is_paused,
            version,
        })
    }
}

/// An attestation account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttestationAccount {
    /// The nonce (the claim's `claim_sha256`).
    pub nonce: [u8; 32],
    /// The credential.
    pub credential: [u8; 32],
    /// The schema.
    pub schema: [u8; 32],
    /// The data, under the schema layout.
    pub data: Vec<u8>,
    /// The authorized signer that made it.
    pub signer: [u8; 32],
    /// Unix seconds, `0` for none.
    pub expiry: i64,
    /// Zero unless tokenized.
    pub token_account: [u8; 32],
}

impl AttestationAccount {
    /// Parse the account data, exactly.
    ///
    /// # Errors
    ///
    /// Fails on a wrong discriminator, short data, or trailing bytes.
    pub fn parse(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b, "attestation account");
        if r.u8()? != DISC_ATTESTATION {
            return Err(r.bad("not an attestation (wrong discriminator)"));
        }
        let a = Self {
            nonce: r.key()?,
            credential: r.key()?,
            schema: r.key()?,
            data: r.bytes()?.to_vec(),
            signer: r.key()?,
            expiry: r.i64()?,
            token_account: r.key()?,
        };
        r.end()?;
        Ok(a)
    }
}

// ---------------------------------------------------------------------------
// A saved copy: the three accounts.
// ---------------------------------------------------------------------------

/// One account of a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedAccount {
    /// Its address, when the copy says.
    pub pubkey: Option<[u8; 32]>,
    /// Its owner program.
    pub owner: String,
    /// Its data.
    pub data: Vec<u8>,
}

/// A copy of the three accounts for one claim:
/// `{"credential": A, "schema": A, "attestation": A or null}`, where each
/// `A` is the JSON of `solana account <address> --output json` or the
/// `value` of a `getAccountInfo` answer (base64 data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SasCopy {
    /// The credential, if it exists.
    pub credential: Option<SavedAccount>,
    /// The schema, if it exists.
    pub schema: Option<SavedAccount>,
    /// The attestation, if it exists.
    pub attestation: Option<SavedAccount>,
}

impl SavedAccount {
    /// Read one account as `solana account --output json` writes it, or as
    /// the `value` of a `getAccountInfo` answer (base64 data); JSON `null`
    /// is a missing account.
    ///
    /// # Errors
    ///
    /// Fails without an owner or base64 data.
    pub fn from_json(v: &Value, what: &str) -> Result<Option<Self>> {
        saved_account(v, what)
    }
}

fn saved_account(v: &Value, what: &str) -> Result<Option<SavedAccount>> {
    if v.is_null() {
        return Ok(None);
    }
    let (inner, pk) = match v.get("account") {
        Some(a) => (a, v.get("pubkey")),
        None => (v, v.get("pubkey")),
    };
    let pubkey = pk
        .map(|p| {
            p.as_str()
                .ok_or_else(|| invalid(format!("{what}.pubkey is not text")))
                .and_then(|s| decode_address(s, &format!("{what}.pubkey")))
        })
        .transpose()?;
    let owner = inner
        .get("owner")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            invalid(format!(
                "{what} has no owner; an account copy without its owner proves nothing"
            ))
        })?
        .to_string();
    let data = match inner.get("data") {
        Some(Value::Array(a))
            if a.len() == 2 && a[1].as_str() == Some("base64") && a[0].is_string() =>
        {
            B64.decode(a[0].as_str().unwrap_or_default())
                .map_err(|_| invalid(format!("{what}.data is not base64")))?
        }
        _ => {
            return Err(invalid(format!(
                "{what}.data must be [\"<base64>\", \"base64\"] (save it with --output json, or read it with base64 encoding)"
            )));
        }
    };
    Ok(Some(SavedAccount {
        pubkey,
        owner,
        data,
    }))
}

impl SasCopy {
    /// Read a copy.
    ///
    /// # Errors
    ///
    /// Fails when it is not the documented JSON.
    pub fn parse(raw: &[u8]) -> Result<Self> {
        let v: Value = serde_json::from_slice(raw)
            .map_err(|e| invalid(format!("the SAS copy is not JSON: {e}")))?;
        let o = v.as_object().ok_or_else(|| {
            invalid("the SAS copy must be an object with credential, schema, and attestation")
        })?;
        for k in o.keys() {
            if !["credential", "schema", "attestation"].contains(&k.as_str()) {
                return Err(invalid(format!(
                    "the SAS copy has an unknown key {k:?}; it holds only credential, schema, and attestation"
                )));
            }
        }
        let get = |k: &str| saved_account(o.get(k).unwrap_or(&Value::Null), k);
        Ok(Self {
            credential: get("credential")?,
            schema: get("schema")?,
            attestation: get("attestation")?,
        })
    }

    /// Write a copy in the documented form (what `--rpc` reads, and what
    /// a user can save by hand).
    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        let one = |a: &Option<SavedAccount>| match a {
            None => Value::Null,
            Some(a) => {
                let mut m = Map::new();
                if let Some(p) = &a.pubkey {
                    m.insert("pubkey".into(), json!(encode_address(p)));
                }
                m.insert(
                    "account".into(),
                    json!({"owner": a.owner, "data": [B64.encode(&a.data), "base64"]}),
                );
                Value::Object(m)
            }
        };
        let v = json!({
            "credential": one(&self.credential),
            "schema": one(&self.schema),
            "attestation": one(&self.attestation),
        });
        serde_json::to_vec_pretty(&v).unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------
// The program account, for `--rpc` (pure; the CLI does the reading).
// ---------------------------------------------------------------------------

/// What the program data account says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramData {
    /// SHA-256 of the code as stored (the bytes after the 45-byte header).
    pub code_sha256: String,
    /// The upgrade authority, or `None` when the program is immutable.
    pub upgrade_authority: Option<String>,
    /// The slot it was last deployed at.
    pub slot: u64,
}

/// The program data address the program account points to.
///
/// # Errors
///
/// Fails when the account is not an upgradeable program.
pub fn program_account(owner: &str, executable: bool, data: &[u8]) -> Result<[u8; 32]> {
    if owner != UPGRADEABLE_LOADER || !executable {
        return Err(invalid(format!(
            "{PROGRAM_ID} is not an executable program of the upgradeable loader"
        )));
    }
    let mut r = Reader::new(data, "program account");
    if r.take(4)? != [2, 0, 0, 0] {
        return Err(r.bad("not an upgradeable program"));
    }
    let pd = r.key()?;
    r.end()?;
    Ok(pd)
}

/// Read a program data account.
///
/// # Errors
///
/// Fails when the account is not program data of the upgradeable loader.
pub fn program_data(owner: &str, data: &[u8]) -> Result<ProgramData> {
    if owner != UPGRADEABLE_LOADER {
        return Err(invalid(
            "the program data is not owned by the upgradeable loader",
        ));
    }
    let mut r = Reader::new(data, "program data");
    if r.take(4)? != [3, 0, 0, 0] {
        return Err(r.bad("not program data"));
    }
    let slot = r.u64()?;
    let upgrade_authority = match r.u8()? {
        0 => {
            r.take(32)?;
            None
        }
        1 => Some(encode_address(&r.key()?)),
        _ => return Err(r.bad("bad authority flag")),
    };
    let code = &data[r.at..];
    Ok(ProgramData {
        code_sha256: hex::encode(Sha256::digest(code)),
        upgrade_authority,
        slot,
    })
}

// ---------------------------------------------------------------------------
// The encoder.
// ---------------------------------------------------------------------------

/// The Solana Attestation Service encoder.
#[derive(Debug, Clone, Copy, Default)]
pub struct SasEncoder;

const NOTE: &str = "An attestation is a statement by the seller wallet. It does not prove which weights are running.";
const UPGRADEABLE: &str = "The Solana Attestation Service program is upgradeable: its upgrade authority can replace the code at any time, and the deployed code is not a verified build of the audited source. Tensorseed pins the code it was tested against by hash; check-attestation --rpc fails if the code changes. A verifier trusts the program and its upgrade authority.";

fn cluster_of(opts: &EncodeOptions) -> Result<&'static Cluster> {
    let n = opts
        .network
        .as_deref()
        .ok_or_else(|| invalid("there is no bare sas target; use sas:mainnet or sas:devnet"))?;
    if opts.chain_id.is_some() || opts.eas.is_some() || opts.schema_registry.is_some() {
        return Err(invalid(
            "--chain-id, --eas, and --schema-registry are for EAS targets, not sas",
        ));
    }
    cluster(n)
}

fn cluster_warnings(c: &Cluster, w: &mut Vec<String>) {
    w.push(UPGRADEABLE.into());
    if c.name != "mainnet" {
        w.push(format!(
            "{} is a test cluster. Nothing there is worth anything, and its upgrade authority is not mainnet's.",
            c.name
        ));
    }
}

fn plan_base(c: &Cluster, opts: &EncodeOptions, action: PlanAction) -> AttestationPlan {
    AttestationPlan {
        schema: PLAN_SCHEMA.into(),
        encoder: "sas".into(),
        target: opts.target.clone(),
        action,
        chain: None,
        cluster: Some(ClusterRef {
            name: c.name.into(),
            genesis_hash: c.genesis_hash.into(),
        }),
        to: Some(PROGRAM_ID.into()),
        from: None,
        value: None,
        calldata: None,
        instructions: None,
        transaction: None,
        payload: None,
        schema_uid: None,
        decoded: Vec::new(),
        record_sha256: None,
        claim_sha256: None,
        warnings: Vec::new(),
        steps: Vec::new(),
    }
}

fn field(n: &str, v: impl Into<String>) -> DecodedField {
    DecodedField {
        name: n.into(),
        value: v.into(),
    }
}

/// With a blockhash in the options, add the unsigned transaction to the
/// plan: the fee payer is the claim wallet, and the signers come from the
/// instructions.
fn with_transaction(mut p: AttestationPlan, opts: &EncodeOptions) -> Result<AttestationPlan> {
    let Some(bh) = opts.blockhash.as_deref() else {
        return Ok(p);
    };
    let payer = p
        .from
        .as_deref()
        .map(|f| f.strip_prefix("solana:").unwrap_or(f).to_string())
        .ok_or_else(|| invalid("the plan has no wallet to pay the fee"))?;
    let ixs = p
        .instructions
        .as_deref()
        .ok_or_else(|| invalid("the plan has no instructions"))?;
    let tx =
        crate::solana_tx::build_unsigned(&payer, bh, ixs).map_err(|e| invalid(e.to_string()))?;
    p.warnings.push("The blockhash is accepted for only about 60 to 90 seconds after the node issued it. Sign and send the transaction promptly; if it expires, fetch a new blockhash and run this command again. Tensorseed checks the blockhash's form only, not whether any node issued it.".into());
    p.steps.push(format!(
        "To sign without a wallet app, sign the message (transaction.message_base64) with the key of {} in a tool you trust. Every signer signs the same message, and each signature goes in its slot at the start of transaction_base64, in signer order. Then send it with sendTransaction. `solana decode-transaction` shows what the unsigned transaction does, to read before you sign.",
        tx.fee_payer
    ));
    p.transaction = Some(tx);
    Ok(p)
}

fn first_step(c: &Cluster) -> String {
    format!(
        "Check that your wallet is on Solana {} (genesis hash {}) and that every instruction goes to the program {PROGRAM_ID}.",
        c.name, c.genesis_hash
    )
}

const SEND_STEP: &str = "Build one transaction with these instructions, in order (accounts as listed, data from data_base64), with the wallet as fee payer and only signer, and send it from your own wallet or a tool you trust. Tensorseed never signs or sends.";

impl AttestationEncoder for SasEncoder {
    fn id(&self) -> &'static str {
        "sas"
    }

    fn attester_kinds(&self) -> &'static [WalletKind] {
        &[WalletKind::Solana]
    }

    fn plan(&self, rec: &ServingRecord, opts: &EncodeOptions) -> Result<AttestationPlan> {
        let c = cluster_of(opts)?;
        let a = addresses(&rec.attester, Some(&rec.claim_sha256))?;
        if rec.compute_hash()? != rec.record_sha256 {
            return Err(invalid(
                "the record's record_sha256 does not match its contents",
            ));
        }
        let att = a
            .attestation
            .ok_or_else(|| invalid("no attestation address"))?;
        let d = Data::from_record(rec)?;
        let data = encode_data(&d);
        if data.len() > MAX_DATA_BYTES {
            return Err(invalid(format!(
                "the attestation data is {} bytes, more than the {MAX_DATA_BYTES} that fit in one Solana transaction; shorten the claim's text fields (catalog, repo, model id, URL, entrypoint)",
                data.len()
            )));
        }
        let expiry =
            i64::try_from(rec.expires_at).map_err(|_| invalid("expires_at is too large"))?;
        let n = nonce(&rec.claim_sha256)?;
        let mut p = plan_base(c, opts, PlanAction::Attest);
        p.from = Some(rec.attester.clone());
        p.instructions = Some(vec![attest_instruction(&a, &att, &data, &n, expiry)]);
        p.decoded = vec![
            field("credential", encode_address(&a.credential)),
            field("schema", encode_address(&a.schema)),
            field("attestation", encode_address(&att)),
            field(
                "nonce",
                format!("{} (the claim's claim_sha256)", rec.claim_sha256),
            ),
            field(
                "expiry",
                if expiry == 0 {
                    "0 (none)".to_string()
                } else {
                    format!("{expiry} (Unix seconds, the claim's expires_at)")
                },
            ),
            field("dataBytes", data.len().to_string()),
        ];
        p.decoded.extend(d_fields(&d));
        p.record_sha256 = Some(rec.record_sha256.clone());
        p.claim_sha256 = Some(rec.claim_sha256.clone());
        p.warnings.push(NOTE.into());
        cluster_warnings(c, &mut p.warnings);
        p.warnings.push(format!(
            "The credential {} and schema {} must exist first: run attest-serving --register-schema -t {} --authority {} once and send that plan.",
            encode_address(&a.credential),
            encode_address(&a.schema),
            opts.target,
            rec.attester
        ));
        p.warnings.push("The attestation account holds rent (about 0.0026 SOL for a typical claim), returned to the wallet when the attestation is closed (revoked).".into());
        if expiry != 0 {
            p.warnings.push("The claim expires, so the attestation carries the same expiry. SAS stores it and does not delete the account; readers compare it with the clock.".into());
        }
        p.steps = vec![
            first_step(c),
            "Read the decoded fields. They are what will be public.".into(),
            SEND_STEP.into(),
            format!(
                "Once it is finalized, run tensorseed check-attestation <claim.json> -t {} --rpc <URL>. The attestation address {} is derived from the claim, so nothing else needs to be kept.",
                opts.target,
                encode_address(&att)
            ),
        ];
        with_transaction(p, opts)
    }

    fn revoke_plan(&self, uid: &str, opts: &EncodeOptions) -> Result<AttestationPlan> {
        let c = cluster_of(opts)?;
        let wallet = opts.attester.as_deref().ok_or_else(|| {
            invalid("a SAS revocation needs the claim: the wallet and the address come from it")
        })?;
        let a = addresses(wallet, None)?;
        let att = decode_address(uid.trim(), "the attestation address")?;
        let mut p = plan_base(c, opts, PlanAction::Revoke);
        p.from = Some(wallet.into());
        p.instructions = Some(vec![close_instruction(&a, &att)]);
        p.decoded = vec![
            field("credential", encode_address(&a.credential)),
            field("attestation", encode_address(&att)),
            field("eventAuthority", encode_address(&event_authority())),
        ];
        p.warnings = vec![
            "Closing removes the attestation account. SAS keeps no revoked record in account state: afterwards readers see the same as if it had never been made. Publish a claim revocation (tensorseed revoke-claim) as well if the reason matters.".into(),
            "Only an authorized signer of the credential (the claim wallet) can close it. The rent goes back to the wallet.".into(),
        ];
        cluster_warnings(c, &mut p.warnings);
        p.steps = vec![
            first_step(c),
            "Check that the attestation address is the one for the claim you mean to revoke."
                .into(),
            SEND_STEP.into(),
            "To serve again, write a new claim and attest that; its address is new.".into(),
        ];
        with_transaction(p, opts)
    }

    fn registration_plan(&self, opts: &EncodeOptions) -> Result<AttestationPlan> {
        let c = cluster_of(opts)?;
        let w = opts.authority.as_deref().ok_or_else(|| {
            invalid("a SAS registration needs --authority: the solana wallet that will sign your claims")
        })?;
        let a = addresses(w, None)?;
        let wallet = format!("solana:{}", encode_address(&a.wallet));
        let mut p = plan_base(c, opts, PlanAction::RegisterSchema);
        p.from = Some(wallet.clone());
        p.instructions = Some(setup_instructions(&a));
        p.decoded = vec![
            field("credential", encode_address(&a.credential)),
            field("credentialName", CREDENTIAL_NAME),
            field("authorizedSigners", encode_address(&a.wallet)),
            field("schema", encode_address(&a.schema)),
            field("schemaName", SCHEMA_NAME),
            field("schemaVersion", SCHEMA_VERSION.to_string()),
            field("description", SCHEMA_DESCRIPTION),
            field(
                "layout",
                LAYOUT
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            field("fieldNames", FIELD_NAMES.join(",")),
        ];
        p.warnings = vec![
            "This is a one-time setup for this wallet. Credential and schema rent (about 0.0033 SOL) stays locked: neither account can be closed.".into(),
            "The names and layout are fixed. Any other name gives other addresses, and check-attestation will not find them.".into(),
            "If either account already exists the transaction fails; check the addresses in an explorer first.".into(),
            "Keep the wallet as the credential's only authorized signer. Any other signer could make or close attestations under your credential, and check-attestation warns about it.".into(),
        ];
        cluster_warnings(c, &mut p.warnings);
        p.steps = vec![
            first_step(c),
            format!(
                "Check that the wallet is {wallet}: the same wallet as your claims' seller_wallet."
            ),
            SEND_STEP.into(),
            "Then attest each claim with attest-serving <claim.json> -t sas:<cluster>.".into(),
        ];
        with_transaction(p, opts)
    }

    fn check(&self, rec: &ServingRecord, onchain: &[u8], now_unix: i64) -> Result<Vec<Check>> {
        let copy = SasCopy::parse(onchain)?;
        let mut out = Vec::new();
        let a = match addresses(&rec.attester, Some(&rec.claim_sha256)) {
            Ok(a) => a,
            Err(e) => {
                out.push(check("attester", Status::Fail, e.to_string()));
                return Ok(out);
            }
        };
        let att_addr = a.attestation.unwrap_or_default();
        let pid = PROGRAM_ID;

        // Owner and address of each account.
        let mut ok_accounts = true;
        for (name, acct, want) in [
            ("credential", &copy.credential, a.credential),
            ("schema", &copy.schema, a.schema),
            ("attestation", &copy.attestation, att_addr),
        ] {
            let Some(acct) = acct else { continue };
            if acct.owner != pid {
                ok_accounts = false;
                out.push(check(
                    "owner",
                    Status::Fail,
                    format!(
                        "the {name} account is owned by {}, not the SAS program {pid}",
                        acct.owner
                    ),
                ));
            }
            if let Some(p) = acct.pubkey {
                if p != want {
                    ok_accounts = false;
                    out.push(check(
                        "address",
                        Status::Fail,
                        format!(
                            "the {name} account is {}, but the claim gives {}",
                            encode_address(&p),
                            encode_address(&want)
                        ),
                    ));
                }
            }
        }
        if ok_accounts {
            out.push(check(
                "owner",
                Status::Pass,
                format!("every account in the copy is owned by the SAS program {pid}"),
            ));
        }

        // Credential.
        match &copy.credential {
            None => out.push(check(
                "credential",
                Status::Fail,
                format!(
                    "no credential account {}: the wallet has not run the SAS setup",
                    encode_address(&a.credential)
                ),
            )),
            Some(acct) => match CredentialAccount::parse(&acct.data) {
                Err(e) => out.push(check("credential", Status::Fail, e.to_string())),
                Ok(cr) => {
                    if cr.authority != a.wallet {
                        out.push(check(
                            "credential",
                            Status::Fail,
                            format!(
                                "the credential's authority is {}, not the claim's wallet",
                                encode_address(&cr.authority)
                            ),
                        ));
                    } else if cr.name != CREDENTIAL_NAME.as_bytes() {
                        out.push(check(
                            "credential",
                            Status::Fail,
                            format!("the credential is not named {CREDENTIAL_NAME:?}"),
                        ));
                    } else {
                        out.push(check(
                            "credential",
                            Status::Pass,
                            format!(
                                "{CREDENTIAL_NAME:?}, owned by the claim's wallet ({})",
                                encode_address(&a.credential)
                            ),
                        ));
                    }
                    let others: Vec<String> = cr
                        .signers
                        .iter()
                        .filter(|s| **s != a.wallet)
                        .map(encode_address)
                        .collect();
                    if !others.is_empty() {
                        out.push(check(
                            "credential_signers",
                            Status::Warn,
                            format!(
                                "the credential also authorizes {}: they can make or close attestations under the seller's credential",
                                others.join(", ")
                            ),
                        ));
                    }
                }
            },
        }

        // Schema.
        match &copy.schema {
            None => out.push(check(
                "schema",
                Status::Fail,
                format!(
                    "no schema account {}: the wallet has not run the SAS setup",
                    encode_address(&a.schema)
                ),
            )),
            Some(acct) => out.push(match SchemaAccount::parse(&acct.data) {
                Err(e) => check("schema", Status::Fail, e.to_string()),
                Ok(s) => {
                    let names: Vec<&str> = s.field_names.iter().map(String::as_str).collect();
                    let why = if s.credential != a.credential {
                        Some("it belongs to another credential".to_string())
                    } else if s.name != SCHEMA_NAME.as_bytes() || s.version != SCHEMA_VERSION {
                        Some(format!("it is not {SCHEMA_NAME:?} version {SCHEMA_VERSION}"))
                    } else if s.layout != LAYOUT {
                        Some(format!("its layout is {:?}, not the frozen {:?}", s.layout, LAYOUT))
                    } else if names != FIELD_NAMES {
                        Some(format!("its field names are {names:?}, not the frozen ones"))
                    } else if s.is_paused {
                        Some("it is paused".to_string())
                    } else {
                        None
                    };
                    match why {
                        Some(w) => check("schema", Status::Fail, w),
                        None => check(
                            "schema",
                            Status::Pass,
                            format!("{SCHEMA_NAME:?} version {SCHEMA_VERSION}, the frozen layout and field names, not paused"),
                        ),
                    }
                }
            }),
        }

        // Attestation.
        let Some(acct) = &copy.attestation else {
            out.push(check(
                "attestation",
                Status::Fail,
                format!(
                    "no attestation account {}: not attested, or revoked (SAS closes the account on revocation, so the two cannot be told apart)",
                    encode_address(&att_addr)
                ),
            ));
            return Ok(out);
        };
        let at = match AttestationAccount::parse(&acct.data) {
            Ok(x) => x,
            Err(e) => {
                out.push(check("attestation", Status::Fail, e.to_string()));
                return Ok(out);
            }
        };
        let want_nonce = nonce(&rec.claim_sha256)?;
        out.push(
            if at.nonce == want_nonce && at.credential == a.credential && at.schema == a.schema {
                check(
                    "attestation",
                    Status::Pass,
                    format!(
                        "{} names this claim (nonce = claim_sha256) under the seller's credential and schema",
                        encode_address(&att_addr)
                    ),
                )
            } else {
                check(
                    "attestation",
                    Status::Fail,
                    "the attestation's nonce, credential, or schema is not the claim's",
                )
            },
        );
        out.push(if at.signer == a.wallet {
            check(
                "attester",
                Status::Pass,
                format!("{} is the claim's seller_wallet", rec.attester),
            )
        } else {
            check(
                "attester",
                Status::Fail,
                format!(
                    "signed by {}, not the claim's seller_wallet",
                    encode_address(&at.signer)
                ),
            )
        });
        let want = Data::from_record(rec)?;
        out.push(match decode_data(&at.data) {
            Err(e) => check("data", Status::Fail, e.to_string()),
            Ok(d) => match diff(&d, &want) {
                None => check(
                    "data",
                    Status::Pass,
                    "all ten fields equal the record derived from the claim",
                ),
                Some(m) => check("data", Status::Fail, m),
            },
        });
        let want_exp = i64::try_from(rec.expires_at).unwrap_or(i64::MAX);
        out.push(if at.expiry == want_exp {
            check(
                "expiry",
                Status::Pass,
                if at.expiry == 0 {
                    "none, as in the claim".to_string()
                } else {
                    format!("{} (the claim's expires_at)", at.expiry)
                },
            )
        } else {
            check(
                "expiry",
                Status::Fail,
                format!(
                    "the attestation expires at {}, the claim at {}",
                    at.expiry, rec.expires_at
                ),
            )
        });
        out.push(if at.expiry != 0 && now_unix > at.expiry {
            check(
                "expired",
                Status::Fail,
                format!("expired at Unix time {}", at.expiry),
            )
        } else {
            check("expired", Status::Pass, "not expired")
        });
        if at.token_account != [0; 32] {
            out.push(check(
                "token_account",
                Status::Warn,
                format!(
                    "the attestation is tokenized ({}); Tensorseed does not make tokenized attestations, but it does not change the claim",
                    encode_address(&at.token_account)
                ),
            ));
        }
        out.push(check(
            "revocation",
            Status::Pass,
            "the account exists in this copy, so it has not been closed",
        ));
        Ok(out)
    }

    fn summarize(&self, onchain: &[u8], now_unix: i64) -> Result<AttestationSummary> {
        let copy = SasCopy::parse(onchain)?;
        let acct = copy
            .attestation
            .ok_or_else(|| invalid("the copy has no attestation"))?;
        let at = AttestationAccount::parse(&acct.data)?;
        let d = decode_data(&at.data)?;
        let addr = acct
            .pubkey
            .unwrap_or_else(|| attestation_address(&at.credential, &at.schema, &at.nonce));
        Ok(AttestationSummary {
            uid: Some(encode_address(&addr)),
            claim_sha256: hex::encode(d.claim_sha256),
            public_base_url: d.public_base_url,
            served_model_id: d.served_model_id,
            live: acct.owner == PROGRAM_ID && !(at.expiry != 0 && now_unix > at.expiry),
        })
    }
}

fn d_fields(d: &Data) -> Vec<DecodedField> {
    vec![
        field("claimSha256", hex::encode(d.claim_sha256)),
        field("catalog", d.catalog.clone()),
        field("repo", d.repo.clone()),
        field("revision", d.revision.clone()),
        field("servedModelId", d.served_model_id.clone()),
        field("publicBaseUrl", d.public_base_url.clone()),
        field("runtime", d.runtime.clone()),
        field("entrypoint", d.entrypoint.clone()),
        field("responsePubkey", hex::encode(d.response_pubkey)),
        field("startedAt", d.started_at.to_string()),
    ]
}

fn diff(got: &Data, want: &Data) -> Option<String> {
    let g = d_fields(got);
    let w = d_fields(want);
    g.iter()
        .zip(&w)
        .find(|(a, b)| a.value != b.value)
        .map(|(a, b)| format!("{} is {:?}, the claim gives {:?}", a.name, a.value, b.value))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 32-byte stand-in for tests, hashed from a published label so it
    /// is not a hard-coded secret or nonce.
    fn test_bytes(label: &str) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        Sha256::digest(format!("tensorseed test vector: {label}").as_bytes()).into()
    }

    #[test]
    fn built_in_addresses_decode() {
        for s in [PROGRAM_ID, SYSTEM_PROGRAM, UPGRADEABLE_LOADER, PROGRAM_DATA] {
            decode_address(s, "x").unwrap();
        }
        for c in CLUSTERS {
            decode_address(c.genesis_hash, "x").unwrap();
            decode_address(c.upgrade_authority, "x").unwrap();
        }
        assert_eq!(decode_address(SYSTEM_PROGRAM, "x").unwrap(), [0; 32]);
    }

    #[test]
    fn canonical_base58_only() {
        // A leading "1" is a zero byte: 33 bytes, not 32.
        assert!(decode_address(&format!("1{PROGRAM_ID}"), "x").is_err());
        assert!(decode_address("0OIl", "x").is_err());
        assert!(decode_address("", "x").is_err());
    }

    #[test]
    fn program_derived_addresses_are_off_curve() {
        let w = [7u8; 32];
        let c = credential_address(&w);
        assert!(!is_on_curve(&c));
        let s = schema_address(&c);
        assert!(!is_on_curve(&s));
        assert!(!is_on_curve(&attestation_address(
            &c,
            &s,
            &test_bytes("pda nonce")
        )));
        assert!(!is_on_curve(&event_authority()));
        // A known on-curve point (the Ed25519 base point) and a seed that
        // is too long.
        let mut base = [0u8; 32];
        base[0] = 0x58;
        base[1..].fill(0x66);
        assert!(is_on_curve(&base));
        assert!(create_program_address(&[&[0u8; 33]], &program_id()).is_none());
    }

    #[test]
    fn instruction_layouts() {
        let a = [1u8; 32];
        let cc = create_credential_data(&a);
        assert_eq!(cc[0], 0);
        assert_eq!(&cc[1..5], &10u32.to_le_bytes());
        assert_eq!(&cc[5..15], b"tensorseed");
        assert_eq!(&cc[15..19], &1u32.to_le_bytes());
        assert_eq!(&cc[19..], &a);
        let nonce = test_bytes("attestation nonce");
        let ca = create_attestation_data(&nonce, &[5, 6], -1);
        assert_eq!(ca[0], 6);
        assert_eq!(&ca[1..33], &nonce);
        assert_eq!(&ca[33..37], &2u32.to_le_bytes());
        assert_eq!(&ca[37..39], &[5, 6]);
        assert_eq!(&ca[39..], &(-1i64).to_le_bytes());
        assert_eq!(close_attestation_data(), [7]);
        let cs = create_schema_data();
        assert_eq!(cs[0], 1);
    }

    #[test]
    fn data_round_trips_and_is_strict() {
        let d = Data {
            claim_sha256: [1; 32],
            catalog: "main".into(),
            repo: "org/x".into(),
            revision: "r".into(),
            served_model_id: "m".into(),
            public_base_url: "https://a.example/v1".into(),
            runtime: "vllm".into(),
            entrypoint: "directory".into(),
            response_pubkey: [2; 32],
            started_at: 1_700_000_000,
        };
        let b = encode_data(&d);
        assert_eq!(decode_data(&b).unwrap(), d);
        let mut t = b.clone();
        t.push(0);
        assert!(decode_data(&t).is_err());
        assert!(decode_data(&b[..b.len() - 1]).is_err());
        // A 31-byte claimSha256 is refused.
        let mut s = Vec::new();
        put_bytes(&mut s, &[1; 31]);
        s.extend_from_slice(&b[36..]);
        assert!(decode_data(&s).is_err());
    }

    #[test]
    fn program_accounts_parse() {
        let pd = known(PROGRAM_DATA);
        let mut p = vec![2, 0, 0, 0];
        p.extend_from_slice(&pd);
        assert_eq!(program_account(UPGRADEABLE_LOADER, true, &p).unwrap(), pd);
        assert!(program_account(UPGRADEABLE_LOADER, false, &p).is_err());
        assert!(program_account(SYSTEM_PROGRAM, true, &p).is_err());
        let mut d = vec![3, 0, 0, 0];
        d.extend_from_slice(&5u64.to_le_bytes());
        d.push(1);
        d.extend_from_slice(&[9; 32]);
        d.extend_from_slice(b"code");
        let r = program_data(UPGRADEABLE_LOADER, &d).unwrap();
        assert_eq!(r.slot, 5);
        assert_eq!(r.upgrade_authority, Some(encode_address(&[9; 32])));
        assert_eq!(r.code_sha256, hex::encode(Sha256::digest(b"code")));
    }
}
