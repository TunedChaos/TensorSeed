// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! The neutral serving record, `ts.serving-record/1`
//! (docs/plans/multi-chain-claims.md, section 5.3).
//!
//! A record is derived from a verified claim, never typed by hand. It holds
//! every field an index needs to find and recognize a claim: the claim's
//! hash, the catalog entry, the weights, the endpoint, the response key,
//! the start and expiry times, and the wallet that vouches for it
//! (`attester`). The full claim stays off chain and is fetched from its
//! well-known path, then checked against `claim_sha256`.
//!
//! `record_sha256` is the SHA-256 of the canonical JSON (SPEC 6.4) of the
//! record without `record_sha256`. Everything here is a pure function of
//! its input: no clock, no network, no key. Encoders for particular chains
//! live in `tensorseed-attest`; this crate carries no chain or ABI code.

use serde::{Deserialize, Serialize};
use tensorseed_core::canonical::to_canonical_vec;
use tensorseed_core::hash::{is_lower_hex, sha256_bytes};

use crate::claim::{Entrypoint, Runtime, ServedClaim};
use crate::response::parse_rfc3339;
use crate::wallet::parse_wallet;
use crate::{Error, Result};

/// Schema of the record.
pub const SERVING_RECORD_SCHEMA: &str = "ts.serving-record/1";

/// Longest text field a record carries, in bytes. A record is meant to
/// travel in a transaction, so every string is bounded.
pub const MAX_RECORD_FIELD_BYTES: usize = 1024;

fn bad(msg: impl Into<String>) -> Error {
    Error::Claim(msg.into())
}

/// `ts.serving-record/1`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServingRecord {
    /// [`SERVING_RECORD_SCHEMA`].
    pub schema: String,
    /// `claim_sha256` of the claim (64 lowercase hex).
    pub claim_sha256: String,
    /// `catalog.name`.
    pub catalog: String,
    /// `catalog.manifest_sha256`.
    pub manifest_sha256: String,
    /// Repo id.
    pub repo: String,
    /// Commit.
    pub revision: String,
    /// Model id on the endpoint.
    pub served_model_id: String,
    /// Public base URL buyers call.
    pub public_base_url: String,
    /// `llama-cpp` or `vllm`, as in the claim.
    pub runtime: String,
    /// `gguf:<file>` or `directory`.
    pub entrypoint: String,
    /// The response signing key (64 lowercase hex).
    pub response_pubkey: String,
    /// `started_at` as Unix seconds.
    pub started_at: u64,
    /// `expires_at` as Unix seconds; 0 means the claim does not expire.
    pub expires_at: u64,
    /// `seller_wallet`, in its canonical form. The wallet that vouches for
    /// this record, and the one that must send an attestation of it.
    pub attester: String,
    /// SHA-256 of the canonical record without this field.
    pub record_sha256: String,
}

fn runtime_name(r: Runtime) -> &'static str {
    match r {
        Runtime::LlamaCpp => "llama-cpp",
        Runtime::Vllm => "vllm",
    }
}

fn entrypoint_text(e: &Entrypoint) -> String {
    match e {
        Entrypoint::Gguf(p) => format!("gguf:{p}"),
        Entrypoint::Directory => "directory".into(),
    }
}

fn unix(field: &str, s: &str) -> Result<u64> {
    parse_rfc3339(s)
        .and_then(|t| u64::try_from(t).ok())
        .filter(|t| *t > 0)
        .ok_or_else(|| bad(format!("{field} {s:?} is not an RFC 3339 time after 1970")))
}

impl ServingRecord {
    /// Derive the record for `c`. Only the fields of the claim are read;
    /// whether the claim is current, signed, or revoked is for the caller
    /// to decide first.
    ///
    /// # Errors
    ///
    /// Fails when the claim has no `public_base_url` or no `seller_wallet`
    /// (a record without an endpoint or an attester is of no use), when a
    /// time is not RFC 3339, or when a text field is longer than
    /// [`MAX_RECORD_FIELD_BYTES`].
    pub fn from_claim(c: &ServedClaim) -> Result<Self> {
        let public_base_url = c.public_base_url.clone().ok_or_else(|| {
            bad("the claim has no public_base_url, so there is no endpoint to attest")
        })?;
        let attester = c
            .seller_wallet
            .clone()
            .ok_or_else(|| bad("the claim has no seller_wallet, so no wallet can attest it"))?;
        let mut r = Self {
            schema: SERVING_RECORD_SCHEMA.into(),
            claim_sha256: c.claim_sha256.clone(),
            catalog: c.catalog.name.clone(),
            manifest_sha256: c.catalog.manifest_sha256.clone(),
            repo: c.repo.clone(),
            revision: c.revision.clone(),
            served_model_id: c.served_model_id.clone(),
            public_base_url,
            runtime: runtime_name(c.runtime).into(),
            entrypoint: entrypoint_text(&c.entrypoint),
            response_pubkey: c.response_key.pubkey.clone(),
            started_at: unix("started_at", &c.started_at)?,
            expires_at: c
                .expires_at
                .as_deref()
                .map(|s| unix("expires_at", s))
                .transpose()?
                .unwrap_or(0),
            attester,
            record_sha256: String::new(),
        };
        r.validate_fields()?;
        r.seal()?;
        Ok(r)
    }

    /// `record_sha256` for the current contents.
    ///
    /// # Errors
    ///
    /// Fails only if the record cannot be serialized.
    pub fn compute_hash(&self) -> Result<String> {
        let mut v = serde_json::to_value(self)?;
        if let Some(o) = v.as_object_mut() {
            o.remove("record_sha256");
        }
        Ok(sha256_bytes(&to_canonical_vec(&v)?))
    }

    fn seal(&mut self) -> Result<()> {
        self.record_sha256 = self.compute_hash()?;
        Ok(())
    }

    /// The canonical JSON the record is stored and hashed as.
    ///
    /// # Errors
    ///
    /// Fails only if the record cannot be serialized.
    pub fn canonical_json(&self) -> Result<Vec<u8>> {
        to_canonical_vec(self).map_err(Into::into)
    }

    /// Field formats, without the hash.
    fn validate_fields(&self) -> Result<()> {
        if self.schema != SERVING_RECORD_SCHEMA {
            return Err(bad(format!(
                "record schema is {:?}, expected {SERVING_RECORD_SCHEMA}",
                self.schema
            )));
        }
        for (name, v) in [
            ("claim_sha256", &self.claim_sha256),
            ("manifest_sha256", &self.manifest_sha256),
            ("response_pubkey", &self.response_pubkey),
        ] {
            if !is_lower_hex(v, 64) {
                return Err(bad(format!("record {name} must be 64 lowercase hex")));
            }
        }
        for (name, v) in [
            ("catalog", &self.catalog),
            ("repo", &self.repo),
            ("revision", &self.revision),
            ("served_model_id", &self.served_model_id),
            ("public_base_url", &self.public_base_url),
            ("runtime", &self.runtime),
            ("entrypoint", &self.entrypoint),
            ("attester", &self.attester),
        ] {
            if v.is_empty() {
                return Err(bad(format!("record {name} is empty")));
            }
            if v.len() > MAX_RECORD_FIELD_BYTES {
                return Err(bad(format!(
                    "record {name} is {} bytes; at most {MAX_RECORD_FIELD_BYTES} are carried",
                    v.len()
                )));
            }
        }
        if !matches!(self.runtime.as_str(), "llama-cpp" | "vllm") {
            return Err(bad(format!(
                "record runtime {:?} is not known",
                self.runtime
            )));
        }
        if self.started_at == 0 {
            return Err(bad("record started_at must be a Unix time after 1970"));
        }
        // Unix seconds above i64::MAX cannot be a real time and would not
        // round trip through signed readers.
        if i64::try_from(self.started_at).is_err() || i64::try_from(self.expires_at).is_err() {
            return Err(bad("record times must fit in a signed 64 bit integer"));
        }
        if parse_wallet(&self.attester).is_err() {
            return Err(bad(
                "record attester is not a canonical seller wallet string",
            ));
        }
        Ok(())
    }

    /// Parse a record from JSON, checking its fields and `record_sha256`.
    ///
    /// # Errors
    ///
    /// Fails on bad JSON, an unknown field, a malformed field, or a hash
    /// that does not match the contents.
    pub fn parse(raw: &[u8]) -> Result<Self> {
        let r: Self = serde_json::from_slice(raw)
            .map_err(|e| bad(format!("malformed {SERVING_RECORD_SCHEMA}: {e}")))?;
        r.validate_fields()?;
        let want = r.compute_hash()?;
        if want != r.record_sha256 {
            return Err(bad(format!(
                "record_sha256 is {} but the contents hash to {want}",
                r.record_sha256
            )));
        }
        Ok(r)
    }

    /// Check that this record says exactly what `c` says: the record
    /// derived from the claim must equal it, field by field.
    ///
    /// # Errors
    ///
    /// Names the first field that differs, or why the claim has no record.
    pub fn check_against_claim(&self, c: &ServedClaim) -> Result<()> {
        let want = Self::from_claim(c)?;
        macro_rules! same {
            ($($f:ident),+ $(,)?) => {$(
                if self.$f != want.$f {
                    return Err(bad(format!(
                        "record {} is {:?} but the claim gives {:?}",
                        stringify!($f), self.$f, want.$f
                    )));
                }
            )+};
        }
        same!(
            schema,
            claim_sha256,
            catalog,
            manifest_sha256,
            repo,
            revision,
            served_model_id,
            public_base_url,
            runtime,
            entrypoint,
            response_pubkey,
            started_at,
            expires_at,
            attester,
            record_sha256,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::fixtures::claim;

    fn c() -> ServedClaim {
        let mut c = claim();
        c.public_base_url = Some("https://llm.example.com/v1".into());
        c.seller_wallet = Some("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266".into());
        c.expires_at = Some("2026-12-31T00:00:00Z".into());
        c.seal().unwrap();
        c
    }

    #[test]
    fn derives_every_field_and_round_trips() {
        let c = c();
        let r = ServingRecord::from_claim(&c).unwrap();
        assert_eq!(r.claim_sha256, c.claim_sha256);
        assert_eq!(r.expires_at, 1_798_675_200);
        assert_eq!(r.attester, "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266");
        assert_eq!(r.compute_hash().unwrap(), r.record_sha256);
        let raw = r.canonical_json().unwrap();
        let back = ServingRecord::parse(&raw).unwrap();
        assert_eq!(back, r);
        r.check_against_claim(&c).unwrap();
    }

    #[test]
    fn no_expiry_is_zero() {
        let mut c = c();
        c.expires_at = None;
        c.seal().unwrap();
        assert_eq!(ServingRecord::from_claim(&c).unwrap().expires_at, 0);
    }

    #[test]
    fn refuses_a_claim_without_endpoint_or_wallet() {
        let mut a = c();
        a.public_base_url = None;
        a.seal().unwrap();
        assert!(
            ServingRecord::from_claim(&a)
                .unwrap_err()
                .to_string()
                .contains("public_base_url")
        );
        let mut b = c();
        b.seller_wallet = None;
        b.seal().unwrap();
        assert!(
            ServingRecord::from_claim(&b)
                .unwrap_err()
                .to_string()
                .contains("seller_wallet")
        );
    }

    #[test]
    fn long_fields_are_refused() {
        let mut a = c();
        a.served_model_id = "m".repeat(MAX_RECORD_FIELD_BYTES + 1);
        a.seal().unwrap();
        assert!(
            ServingRecord::from_claim(&a)
                .unwrap_err()
                .to_string()
                .contains("served_model_id")
        );
    }

    #[test]
    fn tampering_is_found_in_every_position() {
        let c = c();
        let r = ServingRecord::from_claim(&c).unwrap();
        let v = serde_json::to_value(&r).unwrap();
        for (k, val) in v.as_object().unwrap() {
            if k == "schema" {
                continue;
            }
            let mut t = v.clone();
            t[k] = match val {
                serde_json::Value::String(s) if is_lower_hex(s, 64) => "e".repeat(64).into(),
                serde_json::Value::String(s) if k == "runtime" => {
                    (if s == "vllm" { "llama-cpp" } else { "vllm" }).into()
                }
                serde_json::Value::String(s) if k == "attester" => {
                    "0x70997970c51812dc3a010c7d01b50e0d17dc79c8".into()
                }
                serde_json::Value::String(s) => format!("{s}x").into(),
                serde_json::Value::Number(n) => (n.as_u64().unwrap() + 1).into(),
                _ => unreachable!(),
            };
            let raw = serde_json::to_vec(&t).unwrap();
            assert!(ServingRecord::parse(&raw).is_err(), "{k}: hash must differ");
            // Even re-sealed, the claim comparison catches it.
            let mut forged: ServingRecord = serde_json::from_value(t).unwrap();
            if k != "record_sha256" {
                forged.record_sha256 = forged.compute_hash().unwrap();
                assert!(forged.check_against_claim(&c).is_err(), "{k}");
            }
        }
    }

    #[test]
    fn unknown_fields_and_other_schemas_are_refused() {
        let r = ServingRecord::from_claim(&c()).unwrap();
        let mut v = serde_json::to_value(&r).unwrap();
        v["extra"] = 1.into();
        assert!(ServingRecord::parse(&serde_json::to_vec(&v).unwrap()).is_err());
        let mut v = serde_json::to_value(&r).unwrap();
        v["schema"] = "ts.serving-record/2".into();
        assert!(ServingRecord::parse(&serde_json::to_vec(&v).unwrap()).is_err());
    }
}
