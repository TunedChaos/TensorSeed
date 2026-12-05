// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! The `json` encoder: a stable, hashed payload for chains and services
//! where the sender wraps the data with their own tooling (a program that
//! takes opaque bytes, a data field, or a memo).
//!
//! It encodes nothing chain specific. The payload is the canonical JSON of
//! the [`ServingRecord`], its SHA-256 is `record_sha256`, and the same
//! checks confirm a copy read back from wherever it was stored. This is the
//! only non-EVM path in 0.4.1; a chain specific encoder is written when a
//! real integrator names the schema or program it needs.

use tensorseed_verify::claim_check::{Status, check};
use tensorseed_verify::wallet::WalletKind;

use crate::plan::{
    AttestationPlan, DecodedField, EncodeOptions, PLAN_SCHEMA, PlanAction, TargetInfo,
};
use crate::{AttestationEncoder, Check, Result, ServingRecord, invalid};

pub(crate) fn list_targets() -> Vec<TargetInfo> {
    vec![TargetInfo {
        target: "json".into(),
        encoder: "json".into(),
        wallet_kinds: JsonEncoder
            .attester_kinds()
            .iter()
            .map(|k| k.as_str().to_string())
            .collect(),
        note:
            "the hashed record as canonical JSON, for any chain or service you wrap it for yourself"
                .into(),
    }]
}

/// The generic JSON encoder.
#[derive(Debug, Clone, Copy, Default)]
pub struct JsonEncoder;

impl AttestationEncoder for JsonEncoder {
    fn id(&self) -> &'static str {
        "json"
    }

    fn attester_kinds(&self) -> &'static [WalletKind] {
        &WalletKind::ALL
    }

    fn plan(&self, rec: &ServingRecord, opts: &EncodeOptions) -> Result<AttestationPlan> {
        if rec.compute_hash()? != rec.record_sha256 {
            return Err(invalid(
                "the record's record_sha256 does not match its contents",
            ));
        }
        let payload: serde_json::Value =
            serde_json::from_slice(&rec.canonical_json()?).map_err(|e| invalid(e.to_string()))?;
        let f = |n: &str, v: String| DecodedField {
            name: n.into(),
            value: v,
        };
        let mut decoded = vec![f("record_sha256", rec.record_sha256.clone())];
        decoded.extend([
            f("claim_sha256", rec.claim_sha256.clone()),
            f("catalog", rec.catalog.clone()),
            f("manifest_sha256", rec.manifest_sha256.clone()),
            f("repo", rec.repo.clone()),
            f("revision", rec.revision.clone()),
            f("served_model_id", rec.served_model_id.clone()),
            f("public_base_url", rec.public_base_url.clone()),
            f("runtime", rec.runtime.clone()),
            f("entrypoint", rec.entrypoint.clone()),
            f("response_pubkey", rec.response_pubkey.clone()),
            f("started_at", rec.started_at.to_string()),
            f(
                "expires_at",
                if rec.expires_at == 0 {
                    "0 (none)".into()
                } else {
                    rec.expires_at.to_string()
                },
            ),
            f("attester", rec.attester.clone()),
        ]);
        Ok(AttestationPlan {
            schema: PLAN_SCHEMA.into(),
            encoder: "json".into(),
            target: opts.target.clone(),
            action: PlanAction::Attest,
            chain: None,
            cluster: None,
            to: None,
            from: Some(rec.attester.clone()),
            value: None,
            calldata: None,
            instructions: None,
            transaction: None,
            payload: Some(payload),
            schema_uid: None,
            decoded,
            record_sha256: Some(rec.record_sha256.clone()),
            claim_sha256: Some(rec.claim_sha256.clone()),
            warnings: vec![
                "An attestation is a statement by the seller wallet. It does not prove which weights are running.".into(),
                "Tensorseed encodes nothing chain specific here. How the payload is wrapped, sent, and later read back is up to your own tooling.".into(),
            ],
            steps: vec![
                "Take the payload exactly as printed (its canonical JSON bytes). Do not reformat it: record_sha256 covers those bytes.".into(),
                format!(
                    "Send it from the wallet {} using your own tooling (a data field, a memo, or an attestation program that takes opaque bytes).",
                    rec.attester
                ),
                "Anyone can then hash the JSON they read back and compare it with record_sha256, and run tensorseed check-attestation with --target json against the claim.".into(),
            ],
        })
    }

    fn revoke_plan(&self, _uid: &str, _opts: &EncodeOptions) -> Result<AttestationPlan> {
        Err(invalid(
            "the json target has no chain object to revoke. Revoke the claim with tensorseed revoke-claim, and withdraw the payload with the tooling you sent it with",
        ))
    }

    fn check(&self, rec: &ServingRecord, onchain: &[u8], now_unix: i64) -> Result<Vec<Check>> {
        let mut out = Vec::new();
        let copy = match ServingRecord::parse(onchain) {
            Ok(c) => c,
            Err(e) => {
                out.push(check("record", Status::Fail, e.to_string()));
                return Ok(out);
            }
        };
        out.push(check(
            "record",
            Status::Pass,
            format!(
                "a well formed {} with a matching record_sha256",
                crate::SERVING_RECORD_SCHEMA
            ),
        ));
        let same = serde_json::to_value(&copy).ok() == serde_json::to_value(rec).ok();
        out.push(if same {
            check(
                "data",
                Status::Pass,
                format!(
                    "equals the record derived from the claim ({})",
                    rec.record_sha256
                ),
            )
        } else {
            let diff = serde_json::to_value(&copy)
                .ok()
                .zip(serde_json::to_value(rec).ok())
                .and_then(|(a, b)| {
                    a.as_object()?.iter().find_map(|(k, v)| {
                        (b.get(k) != Some(v))
                            .then(|| format!("{k} is {v}, the claim gives {}", b[k]))
                    })
                })
                .unwrap_or_else(|| "it differs".into());
            check("data", Status::Fail, diff)
        });
        out.push(if copy.attester == rec.attester {
            check(
                "attester",
                Status::Pass,
                format!("{} is the claim's seller_wallet", copy.attester),
            )
        } else {
            check(
                "attester",
                Status::Fail,
                format!("names {}, not {}", copy.attester, rec.attester),
            )
        });
        out.push(match i64::try_from(rec.expires_at) {
            Ok(x) if rec.expires_at != 0 && now_unix > x => check(
                "expired",
                Status::Fail,
                format!("expired at Unix time {}", rec.expires_at),
            ),
            _ => check("expired", Status::Pass, "not expired"),
        });
        out.push(check(
            "revocation",
            Status::Skip,
            "a json payload carries no revocation state; check wherever you published it",
        ));
        Ok(out)
    }
}
