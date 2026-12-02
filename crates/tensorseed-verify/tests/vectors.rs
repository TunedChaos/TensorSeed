// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Committed test vectors in `tests/fixtures/vectors/` (see the README
//! there).
//!
//! Two kinds of file live there:
//!
//! - **Frozen snapshots** (`claims-0.3.2.json`, `eas-schema.json`). They
//!   were written once and are never regenerated from newer code: the
//!   point is that newer code still reads them the same way. The tests
//!   here only read them.
//! - **Generated vectors**. Each is built deterministically by a test in
//!   this file. The test fails when the committed file is out of date, and
//!   `TS_WRITE_VECTORS=1 cargo test -p tensorseed-verify --test vectors`
//!   rewrites it.
//!
//! Every key used here is a throwaway test value derived from a fixed,
//! published seed; none is a real key.

use std::path::PathBuf;

use ed25519_dalek::Signer as _;
use sha3::Digest as _;
use tensorseed_core::commercial::CommercialServing;
use tensorseed_core::hash::sha256_bytes;
use tensorseed_core::keys::RepoType;
use tensorseed_core::manifest::LicenseClass;
use tensorseed_verify::claim::{
    CLAIM_SCHEMA, ClaimSig, Entrypoint, LogprobsMode, ResponseKeyRef, Runtime, ServedCatalog,
    ServedClaim, ServedLicense, VerifiedFile, WalletStatus, parse_claim,
};
use tensorseed_verify::revocation::{Revocation, RevokedBy};

fn vectors_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vectors")
}

fn read_json(name: &str) -> serde_json::Value {
    let path = vectors_dir().join(name);
    let raw = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_slice(&raw).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Compare a generated vector file with the committed one, or rewrite it
/// when `TS_WRITE_VECTORS` is set.
fn write_or_check(name: &str, value: &serde_json::Value) {
    write_or_check_at(&vectors_dir().join(name), value);
}

/// The npm package tests read their own copy of shared vectors.
fn npm_fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../npm/verify/test/fixtures")
}

fn write_or_check_at(path: &std::path::Path, value: &serde_json::Value) {
    let mut want = serde_json::to_string_pretty(value).unwrap();
    want.push('\n');
    if std::env::var_os("TS_WRITE_VECTORS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        have == want,
        "{} is out of date; run TS_WRITE_VECTORS=1 cargo test -p tensorseed-verify --test vectors",
        path.display()
    );
}

/// Acceptance check for 0.4.0: every claim written by 0.3.2 parses,
/// verifies, and keeps the exact `claim_sha256` it was written with.
#[test]
fn claims_from_0_3_2_keep_their_hashes() {
    let v = read_json("claims-0.3.2.json");
    let claims = v["claims"].as_array().unwrap();
    assert!(claims.len() >= 4);
    for entry in claims {
        let name = entry["name"].as_str().unwrap();
        let doc = entry["document"].as_str().unwrap();
        let want = entry["claim_sha256"].as_str().unwrap();
        let c = parse_claim(doc.as_bytes()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(c.claim_sha256, want, "{name}: recorded hash");
        assert_eq!(c.compute_hash().unwrap(), want, "{name}: recomputed hash");
        let check = c.verify().unwrap_or_else(|e| panic!("{name}: {e}"));
        match entry["wallet_verified"].as_str() {
            Some(addr) => assert_eq!(check.wallet, WalletStatus::Verified(addr.into()), "{name}"),
            None => assert_eq!(check.wallet, WalletStatus::NotSigned, "{name}"),
        }
    }
}

/// The EAS schema UID is `keccak256(abi.encodePacked(schema, resolver,
/// revocable))`. The recorded value was computed by independent EAS client
/// libraries (see `scripts/vectors/`); this recomputes it in Rust.
#[test]
fn eas_schema_uid_matches_the_recorded_value() {
    let v = read_json("eas-schema.json");
    let schema = v["schema"].as_str().unwrap();
    let resolver = v["resolver"].as_str().unwrap();
    let revocable = v["revocable"].as_bool().unwrap();
    let uid = v["uid"].as_str().unwrap();
    assert!(
        !schema.contains("expiresAt"),
        "the frozen schema has no expiresAt field"
    );
    let resolver = hex::decode(resolver.strip_prefix("0x").unwrap()).unwrap();
    assert_eq!(resolver.len(), 20);
    let mut packed = schema.as_bytes().to_vec();
    packed.extend_from_slice(&resolver);
    packed.push(u8::from(revocable));
    let got: [u8; 32] = sha3::Keccak256::digest(&packed).into();
    assert_eq!(format!("0x{}", hex::encode(got)), uid);
}

// ---------------------------------------------------------------------------
// Tagged wallet vectors (0.4.0 item 1): `wallet-claims-throwaway.json`.
// ---------------------------------------------------------------------------

const VECTORS_WALLETS: &str = "wallet-claims-throwaway.json";
// Well-known development account 0 (public test key); EIP-191 only.
const DEV_EVM_KEY: &str = "ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const DEV_EVM_ADDR: &str = "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266";
/// Order of the Ed25519 group, little endian.
const ED25519_L: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
];

/// A throwaway seed: SHA-256 of a public label.
fn throwaway_seed(label: &str) -> [u8; 32] {
    let h = sha256_bytes(format!("tensorseed test vector, throwaway key: {label}").as_bytes());
    hex::decode(h).unwrap().try_into().unwrap()
}

fn b58(b: &[u8]) -> String {
    bs58::encode(b).into_string()
}

fn evm_personal_sign(msg: &[u8]) -> String {
    let sk = k256::ecdsa::SigningKey::from_slice(&hex::decode(DEV_EVM_KEY).unwrap()).unwrap();
    let mut p = format!("\x19Ethereum Signed Message:\n{}", msg.len()).into_bytes();
    p.extend_from_slice(msg);
    let h: [u8; 32] = sha3::Keccak256::digest(&p).into();
    let (sig, rid) = sk.sign_prehash_recoverable(&h);
    let mut b = sig.to_bytes().to_vec();
    b.push(27 + rid.to_byte());
    format!("0x{}", hex::encode(b))
}

fn vector_claim(wallet: Option<&str>) -> ServedClaim {
    let response = ed25519_dalek::SigningKey::from_bytes(&throwaway_seed("response key"));
    let mut c = ServedClaim {
        schema: CLAIM_SCHEMA.into(),
        signed: false,
        catalog: ServedCatalog {
            name: "main".into(),
            publisher_key_id: Some("CE1E0E3D543DFFB8".into()),
            manifest_key: "ts/v1/repo/model/org/tiny/rev/0000000000000000000000000000000000000000"
                .into(),
            manifest_sha256: "a".repeat(64),
        },
        repo_type: RepoType::Model,
        repo: "org/tiny".into(),
        revision: "0".repeat(40),
        license: ServedLicense {
            id: Some("apache-2.0".into()),
            class: LicenseClass::Open,
            commercial_serving: CommercialServing::Allowed,
            rights_asserted: false,
        },
        runtime: Runtime::LlamaCpp,
        engine_version: "version: test".into(),
        entrypoint: Entrypoint::Gguf("tiny-q4.gguf".into()),
        served_model_id: "org/tiny".into(),
        base_url: "http://127.0.0.1:8090/v1".into(),
        public_base_url: Some("https://llm.example.com/v1".into()),
        files: vec![VerifiedFile {
            path: "tiny-q4.gguf".into(),
            size: 10,
            sha256: "b".repeat(64),
        }],
        seller_wallet: wallet.map(Into::into),
        response_key: ResponseKeyRef {
            alg: "ed25519".into(),
            pubkey: hex::encode(response.verifying_key().to_bytes()),
        },
        logprobs: LogprobsMode::Required,
        started_at: "2026-12-01T00:00:00Z".into(),
        created_at: "2026-12-01T00:00:00Z".into(),
        expires_at: Some("2026-12-31T00:00:00Z".into()),
        claim_sha256: String::new(),
        sig: None,
    };
    c.seal().unwrap();
    c
}

/// A claim with `wallet`, sealed, carrying `sig` as is (not checked).
fn with_sig(wallet: &str, alg: &str, value: String) -> ServedClaim {
    let mut c = vector_claim(Some(wallet));
    c.sig = Some(ClaimSig {
        alg: alg.into(),
        value,
    });
    c.signed = true;
    c
}

fn doc(c: &ServedClaim) -> String {
    serde_json::to_string_pretty(c).unwrap()
}

fn negative(name: &str, why: &str, c: &ServedClaim, error: &str) -> serde_json::Value {
    serde_json::json!({"name": name, "why": why, "claim": doc(c), "error": error})
}

fn wallet_vectors() -> serde_json::Value {
    let seed = throwaway_seed("ed25519 wallet 1");
    let sk = ed25519_dalek::SigningKey::from_bytes(&seed);
    let pk = sk.verifying_key().to_bytes();
    let wallet = format!("solana:{}", b58(&pk));
    let other = ed25519_dalek::SigningKey::from_bytes(&throwaway_seed("ed25519 wallet 2"));

    // Positive: a tagged-wallet claim signed raw over the claim message.
    let mut good = vector_claim(Some(&wallet));
    let message = good.message();
    let sig = sk.sign(message.as_bytes()).to_bytes();
    good.attach_signature(&hex::encode(sig)).unwrap();
    good.verify().unwrap();

    // Positive: a revocation of that claim signed by the wallet only.
    let mut rev = Revocation {
        claim_sha256: good.claim_sha256.clone(),
        revoked_at: "2026-12-15T00:00:00Z".into(),
        reason: "superseded".into(),
        response_sig: None,
        wallet_sig: None,
    };
    let rev_sig = sk.sign(rev.message().as_bytes()).to_bytes();
    rev.attach_wallet_sig(&wallet, &bs58::encode(rev_sig).into_string())
        .unwrap();
    assert_eq!(rev.verify_for(&good).unwrap(), RevokedBy::Wallet);

    // The same claim with a bare EVM wallet still works unchanged.
    let mut evm = vector_claim(Some(DEV_EVM_ADDR));
    evm.attach_signature(&evm_personal_sign(evm.message().as_bytes()))
        .unwrap();
    evm.verify().unwrap();

    let mut neg = Vec::new();
    let sign_for = |c: &ServedClaim, k: &ed25519_dalek::SigningKey| {
        hex::encode(k.sign(c.message().as_bytes()).to_bytes())
    };
    {
        let c = vector_claim(Some(&wallet));
        let v = sign_for(&c, &other);
        neg.push(negative(
            "wrong-key",
            "signed by another ed25519 key",
            &with_sig(&wallet, "ed25519", v),
            "does not verify",
        ));
    }
    {
        let v = hex::encode(sk.sign(b"tensorseed served-weights/1:\n").to_bytes());
        neg.push(negative(
            "wrong-message",
            "the right key over other bytes",
            &with_sig(&wallet, "ed25519", v),
            "does not verify",
        ));
    }
    {
        let mut c = vector_claim(Some(&wallet));
        c.served_model_id = "org/tiny-2".into();
        c.seal().unwrap();
        c.sig = good.sig.clone();
        c.signed = true;
        neg.push(negative(
            "signature-for-another-claim",
            "a valid signature for a different claim hash",
            &c,
            "does not verify",
        ));
    }
    {
        let c = vector_claim(Some(&wallet));
        neg.push(negative(
            "evm-signature-on-tagged-wallet",
            "an EIP-191 signature offered for an ed25519 wallet",
            &with_sig(&wallet, "eip191", evm_personal_sign(c.message().as_bytes())),
            "is not valid for a solana wallet",
        ));
    }
    {
        let c = vector_claim(Some(DEV_EVM_ADDR));
        neg.push(negative(
            "ed25519-signature-on-evm-wallet",
            "an ed25519 signature offered for a bare EVM wallet",
            &with_sig(DEV_EVM_ADDR, "ed25519", sign_for(&c, &sk)),
            "is not valid for an evm wallet",
        ));
    }
    {
        let c = vector_claim(Some(&wallet));
        neg.push(negative(
            "mixed-alg",
            "an ed25519 signature labeled eip191 on an ed25519 wallet",
            &with_sig(&wallet, "eip191", sign_for(&c, &sk)),
            "is not valid for a solana wallet",
        ));
    }
    for (name, why, w, err) in [
        (
            "base58-31-bytes",
            "the address decodes to 31 bytes",
            format!("solana:{}", b58(&pk[..31])),
            "decodes to 31",
        ),
        (
            "base58-33-bytes",
            "the address decodes to 33 bytes",
            format!("solana:{}", b58(&[&pk[..], &[0u8]].concat())),
            "decodes to 33",
        ),
        (
            "base58-not-canonical",
            "a leading 1 (a zero byte) before the canonical address",
            format!("solana:1{}", b58(&pk)),
            "decodes to 33",
        ),
        (
            "unknown-namespace",
            "a namespace that is not in the registry, same key",
            format!("other:{}", b58(&pk)),
            "unknown seller_wallet namespace",
        ),
        (
            "eip155-prefix",
            "an EVM wallet with an eip155: prefix",
            format!("eip155:{DEV_EVM_ADDR}"),
            "bare 0x address",
        ),
        (
            "uppercase-namespace",
            "the namespace in uppercase",
            format!("SOLANA:{}", b58(&pk)),
            "must be 3 to 8 characters",
        ),
        (
            "uppercase-evm",
            "an EVM wallet with uppercase hex",
            DEV_EVM_ADDR.to_ascii_uppercase().replacen("0X", "0x", 1),
            "40 lowercase hex",
        ),
        (
            "padded-wallet",
            "surrounding whitespace",
            format!(" {wallet}"),
            "must be 3 to 8 characters",
        ),
        (
            "small-order-key",
            "the identity point, which any signature verifies for in lax verifiers",
            {
                let mut id = [0u8; 32];
                id[0] = 1;
                format!("solana:{}", b58(&id))
            },
            "small-order",
        ),
    ] {
        let mut c = vector_claim(Some(&w));
        if w.starts_with("solana:") {
            // Signed by the real key so only the wallet form is wrong.
            c.sig = Some(ClaimSig {
                alg: "ed25519".into(),
                value: sign_for(&c, &sk),
            });
            c.signed = true;
        }
        neg.push(negative(name, why, &c, err));
    }
    {
        // Non-canonical s: s + L. verify_strict rejects it.
        let c = vector_claim(Some(&wallet));
        let mut b = sk.sign(c.message().as_bytes()).to_bytes();
        let mut carry = 0u16;
        for i in 0..32 {
            let v = u16::from(b[32 + i]) + u16::from(ED25519_L[i]) + carry;
            b[32 + i] = (v & 0xff) as u8;
            carry = v >> 8;
        }
        assert_eq!(carry, 0);
        neg.push(negative(
            "non-canonical-s",
            "the signature's s plus the group order",
            &with_sig(&wallet, "ed25519", hex::encode(b)),
            "does not verify",
        ));
    }
    {
        let c = vector_claim(Some(&wallet));
        neg.push(negative(
            "uppercase-signature",
            "the stored signature in uppercase hex",
            &with_sig(&wallet, "ed25519", sign_for(&c, &sk).to_ascii_uppercase()),
            "128 lowercase hex",
        ));
    }

    serde_json::json!({
        "note": "Tagged seller wallet vectors for ts.served-weights/1 (0.4.0). Every key is a throwaway test value: the ed25519 seeds are SHA-256 of the labels below, and the EVM key is the well-known development account 0. Regenerate with TS_WRITE_VECTORS=1 cargo test -p tensorseed-verify --test vectors.",
        "wallet": {
            "kind": "solana",
            "seed_label": "tensorseed test vector, throwaway key: ed25519 wallet 1",
            "seed_hex": hex::encode(seed),
            "pubkey_hex": hex::encode(pk),
            "seller_wallet": wallet,
        },
        "claim_message": message,
        "positive": {
            "claim": doc(&good),
            "claim_sha256": good.claim_sha256,
            "signature_hex": hex::encode(sig),
            "signature_base58": b58(&sig),
            "revocation": rev,
            "revocation_message": rev.message(),
            "evm_claim": doc(&evm),
        },
        "negative": neg,
    })
}

#[test]
fn wallet_vectors_are_current() {
    let v = wallet_vectors();
    assert_eq!(v, wallet_vectors(), "deterministic");
    write_or_check(VECTORS_WALLETS, &v);
    write_or_check_at(&npm_fixtures_dir().join(VECTORS_WALLETS), &v);
}

/// Run the committed tagged-wallet vectors (as any other verifier would).
#[test]
fn wallet_vectors_verify_as_documented() {
    let v = read_json(VECTORS_WALLETS);
    let wallet = v["wallet"]["seller_wallet"].as_str().unwrap();
    let p = &v["positive"];
    let c = parse_claim(p["claim"].as_str().unwrap().as_bytes()).unwrap();
    assert_eq!(c.claim_sha256, p["claim_sha256"].as_str().unwrap());
    assert_eq!(c.message(), v["claim_message"].as_str().unwrap());
    assert_eq!(
        c.verify().unwrap().wallet,
        WalletStatus::Verified(wallet.into())
    );
    let rev: Revocation = serde_json::from_value(p["revocation"].clone()).unwrap();
    assert_eq!(rev.message(), p["revocation_message"].as_str().unwrap());
    assert_eq!(rev.verify_for(&c).unwrap(), RevokedBy::Wallet);
    let evm = parse_claim(p["evm_claim"].as_str().unwrap().as_bytes()).unwrap();
    assert_eq!(
        evm.verify().unwrap().wallet,
        WalletStatus::Verified(DEV_EVM_ADDR.into())
    );
    // The ed25519 check against the raw public key, independent of the
    // wallet parser.
    let pk: [u8; 32] = hex::decode(v["wallet"]["pubkey_hex"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let sig: [u8; 64] = hex::decode(p["signature_hex"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    ed25519_dalek::VerifyingKey::from_bytes(&pk)
        .unwrap()
        .verify_strict(
            c.message().as_bytes(),
            &ed25519_dalek::Signature::from_bytes(&sig),
        )
        .unwrap();

    let negs = v["negative"].as_array().unwrap();
    assert!(negs.len() >= 17);
    for n in negs {
        let name = n["name"].as_str().unwrap();
        let want = n["error"].as_str().unwrap();
        let c = parse_claim(n["claim"].as_str().unwrap().as_bytes())
            .unwrap_or_else(|e| panic!("{name}: the document itself parses: {e}"));
        // The hash is intact: only the wallet or the signature is wrong.
        assert_eq!(c.compute_hash().unwrap(), c.claim_sha256, "{name}");
        let err = c.verify().expect_err(name).to_string();
        assert!(err.contains(want), "{name}: {err:?} lacks {want:?}");
    }
}

/// RFC 8032 section 7.1 test 2 as a sanity check on the Ed25519 path the
/// wallet check uses.
#[test]
fn rfc8032_test_2_verifies_strictly() {
    let pk: [u8; 32] =
        hex::decode("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
            .unwrap()
            .try_into()
            .unwrap();
    let sig: [u8; 64] = hex::decode(
        "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
    )
    .unwrap()
    .try_into()
    .unwrap();
    let wallet = tensorseed_verify::wallet::parse_wallet(&format!("solana:{}", b58(&pk))).unwrap();
    wallet
        .verify_message("ed25519", &[0x72], &hex::encode(sig))
        .unwrap();
    assert!(
        wallet
            .verify_message("ed25519", &[0x73], &hex::encode(sig))
            .is_err()
    );
}

// ---------------------------------------------------------------------------
// Usage receipts (`ts.response-sig/2`) and strict v1 checks
// ---------------------------------------------------------------------------

const VECTORS_RECEIPTS: &str = "receipts-throwaway.json";
const RX_TS: &str = "2026-12-01T00:00:00Z";
const RX_RID: &str = "vec-1";
const RX_PATH: &str = "/v1/chat/completions";
const RX_REQUEST: &str =
    r#"{"model":"org/tiny","messages":[{"role":"user","content":"Hi"}],"max_tokens":4}"#;

fn response_signer() -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&throwaway_seed("response key"))
}

fn pairs(h: &[(&str, String)]) -> Vec<(String, String)> {
    h.iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect()
}

/// One signed response as the proxy writes it in `--receipts both` mode
/// (or `v2` when `v1` is false), from a fixed timestamp.
fn rx_response(
    c: &ServedClaim,
    key: &ed25519_dalek::SigningKey,
    engine_body: &str,
    status: u16,
    stream: bool,
    v1: bool,
) -> (Vec<(String, String)>, String, serde_json::Value) {
    use tensorseed_verify::receipt::{
        H_RECEIPT, RECEIPT_SSE_TRAILER, ReceiptFields, extract_usage,
    };
    use tensorseed_verify::response::{
        H_CLAIM, H_MODEL, H_REQUEST_ID, H_SIGNATURE_MODE, SignedFields, signing_message,
        sse_trailer,
    };
    let mut f = ReceiptFields {
        timestamp: RX_TS.into(),
        method: "POST".into(),
        path: RX_PATH.into(),
        status,
        request_sha256: sha256_bytes(RX_REQUEST.as_bytes()),
        body_sha256: sha256_bytes(engine_body.as_bytes()),
        usage: extract_usage(engine_body.as_bytes(), stream),
        signature: String::new(),
    };
    let receipt_message = f.message(&c.claim_sha256, RX_RID, "org/tiny");
    f.signature = hex::encode(key.sign(receipt_message.as_bytes()).to_bytes());
    let mut body = engine_body.to_string();
    if stream {
        body.push_str(&f.sse_trailer());
    }
    let v1_sig = |b: &str| {
        let m = signing_message(
            &c.claim_sha256,
            RX_RID,
            "org/tiny",
            RX_TS,
            &sha256_bytes(b.as_bytes()),
        );
        let s = hex::encode(key.sign(m.as_bytes()).to_bytes());
        (
            m,
            SignedFields {
                claim_sha256: c.claim_sha256.clone(),
                request_id: RX_RID.into(),
                served_model_id: "org/tiny".into(),
                timestamp: RX_TS.into(),
                body_sha256: sha256_bytes(b.as_bytes()),
                signature: s,
            },
        )
    };
    let mut h = vec![
        (H_CLAIM, c.claim_sha256.clone()),
        (H_REQUEST_ID, RX_RID.to_string()),
        (H_MODEL, "org/tiny".to_string()),
    ];
    let mut v1_message = serde_json::Value::Null;
    let mut v1_signature = serde_json::Value::Null;
    if v1 {
        let (m, sf) = v1_sig(&body);
        v1_message = m.into();
        v1_signature = sf.signature.clone().into();
        if stream {
            body.push_str(&sse_trailer(&sf));
            h.push((H_SIGNATURE_MODE, "sse-trailer".into()));
        } else {
            for (k, v) in sf.headers().iter().skip(3) {
                h.push((k, (*v).to_string()));
            }
        }
    }
    h.push((
        H_RECEIPT,
        if stream {
            RECEIPT_SSE_TRAILER.to_string()
        } else {
            f.line()
        },
    ));
    let meta = serde_json::json!({
        "status": status,
        "stream": stream,
        "v1_message": v1_message,
        "v1_signature": v1_signature,
        "receipt_message": receipt_message,
        "receipt_signature": f.signature,
        "receipt_body_sha256": f.body_sha256,
        "prompt_tokens": f.usage.prompt_tokens,
        "completion_tokens": f.usage.completion_tokens,
    });
    (pairs(&h), body, meta)
}

const STREAM_USAGE: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":1,\"total_tokens\":10}}\n\ndata: [DONE]\n\n";
const STREAM_NO_USAGE: &str =
    "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\ndata: [DONE]\n\n";
const JSON_USAGE: &str = r#"{"id":"c1","choices":[{"message":{"role":"assistant","content":"Hello"}}],"usage":{"prompt_tokens":9,"completion_tokens":1,"total_tokens":10}}"#;
const JSON_NO_USAGE: &str =
    r#"{"id":"c1","choices":[{"message":{"role":"assistant","content":"Hello"}}]}"#;
const JSON_ERROR: &str = r#"{"error":{"message":"bad request","type":"invalid_request_error"}}"#;

fn replace_header(h: &[(String, String)], name: &str, value: String) -> Vec<(String, String)> {
    h.iter()
        .map(|(k, v)| (k.clone(), if k == name { value.clone() } else { v.clone() }))
        .collect()
}

fn add_l(sig_hex: &str) -> String {
    let mut b = hex::decode(sig_hex).unwrap();
    let mut carry = 0u16;
    for i in 0..32 {
        let x = u16::from(b[32 + i]) + u16::from(ED25519_L[i]) + carry;
        b[32 + i] = (x & 0xff) as u8;
        carry = x >> 8;
    }
    assert_eq!(carry, 0);
    hex::encode(b)
}

fn rx_negative(
    name: &str,
    why: &str,
    headers: &[(String, String)],
    body: &str,
    expect: serde_json::Value,
    error: &str,
) -> serde_json::Value {
    serde_json::json!({
        "name": name, "why": why, "headers": headers, "body": body,
        "expect": expect, "error": error,
    })
}

fn receipt_vectors() -> serde_json::Value {
    use tensorseed_verify::receipt::H_RECEIPT;
    use tensorseed_verify::response::H_SIGNATURE;
    let c = vector_claim(None);
    let key = response_signer();
    let cases = [
        ("json-with-usage", JSON_USAGE, 200, false),
        ("json-without-usage", JSON_NO_USAGE, 200, false),
        ("json-error-400", JSON_ERROR, 400, false),
        ("stream-with-usage", STREAM_USAGE, 200, true),
        ("stream-without-usage", STREAM_NO_USAGE, 200, true),
    ];
    let mut positive = Vec::new();
    for (name, body, status, stream) in cases {
        let (h, b, meta) = rx_response(&c, &key, body, status, stream, true);
        let mut v = serde_json::json!({"name": name, "headers": h, "body": b});
        v.as_object_mut()
            .unwrap()
            .extend(meta.as_object().unwrap().clone());
        positive.push(v);
    }
    let (v2_h, v2_b, _) = rx_response(&c, &key, STREAM_USAGE, 200, true, false);
    positive.push(serde_json::json!({
        "name": "stream-receipt-only", "headers": v2_h, "body": v2_b,
        "status": 200, "stream": true,
    }));

    let base = |o: serde_json::Value| {
        let mut e = serde_json::json!({
            "request": RX_REQUEST, "method": "POST", "path": RX_PATH, "status": 200,
            "require_receipt": true,
        });
        e.as_object_mut()
            .unwrap()
            .extend(o.as_object().unwrap().clone());
        e
    };
    let (jh, jb, _) = rx_response(&c, &key, JSON_USAGE, 200, false, true);
    let receipt_line = jh.iter().find(|(k, _)| k == H_RECEIPT).unwrap().1.clone();
    let (sh, sb, _) = rx_response(&c, &key, STREAM_USAGE, 200, true, false);
    let v2_at = sb.find(": ts.response-sig/2 ").unwrap();
    let v2_line = sb[v2_at..].to_string();
    let events = &sb[..v2_at];
    let (dh, db, _) = rx_response(&c, &key, STREAM_USAGE, 200, true, true);
    let v1_at = db.find(": ts.response-sig/1 ").unwrap();
    let swap = |from: &str, to: &str| {
        assert!(receipt_line.contains(from), "{from}");
        replace_header(&jh, H_RECEIPT, receipt_line.replacen(from, to, 1))
    };
    // A genuine signature over usage the body does not show.
    let lying = {
        use tensorseed_verify::receipt::{ReceiptFields, parse_receipt_line};
        let mut f: ReceiptFields = parse_receipt_line(&receipt_line).unwrap();
        f.usage.prompt_tokens = Some(1000);
        let m = f.message(&c.claim_sha256, RX_RID, "org/tiny");
        f.signature = hex::encode(key.sign(m.as_bytes()).to_bytes());
        replace_header(&jh, H_RECEIPT, f.line())
    };
    let v1_sig = jh.iter().find(|(k, _)| k == H_SIGNATURE).unwrap().1.clone();
    let rx_sig = receipt_line
        .rsplit("signature=")
        .next()
        .unwrap()
        .to_string();
    let mut weak_claim = vector_claim(None);
    let mut weak = [0u8; 32];
    weak[0] = 1;
    weak_claim.response_key.pubkey = hex::encode(weak);
    weak_claim.seal().unwrap();
    let mut forged = [0u8; 64];
    forged[0] = 1;
    let forged = hex::encode(forged);
    let weak_line = {
        use tensorseed_verify::receipt::parse_receipt_line;
        let mut f = parse_receipt_line(&receipt_line).unwrap();
        f.signature.clone_from(&forged);
        f.line()
    };
    let weak_h = replace_header(
        &replace_header(
            &replace_header(&jh, H_RECEIPT, weak_line),
            H_SIGNATURE,
            forged.clone(),
        ),
        "x-tensorseed-claim-sha256",
        weak_claim.claim_sha256.clone(),
    );

    let negative = vec![
        rx_negative(
            "altered-request",
            "the buyer sent other bytes than the receipt names",
            &jh,
            &jb,
            base(serde_json::json!({"request": RX_REQUEST.replace("Hi", "Hello")})),
            "request_mismatch",
        ),
        rx_negative(
            "other-path",
            "the request went to another path",
            &jh,
            &jb,
            base(serde_json::json!({"path": "/v1/completions"})),
            "path_mismatch",
        ),
        rx_negative(
            "other-method",
            "the request used another method",
            &jh,
            &jb,
            base(serde_json::json!({"method": "GET"})),
            "method_mismatch",
        ),
        rx_negative(
            "other-status",
            "the buyer saw another status",
            &jh,
            &jb,
            base(serde_json::json!({"status": 201})),
            "status_mismatch",
        ),
        rx_negative(
            "edited-tokens",
            "a token count was edited after signing",
            &swap("prompt_tokens=9", "prompt_tokens=8"),
            &jb,
            base(serde_json::json!({})),
            "bad_signature",
        ),
        rx_negative(
            "edited-status",
            "the status was edited after signing",
            &swap("status=200", "status=201"),
            &jb,
            base(serde_json::json!({"status": 201})),
            "bad_signature",
        ),
        rx_negative(
            "usage-not-in-body",
            "a valid signature over usage the body does not show",
            &lying,
            &jb,
            base(serde_json::json!({})),
            "usage_mismatch",
        ),
        rx_negative(
            "leading-zero-tokens",
            "token counts have one decimal form",
            &swap("prompt_tokens=9", "prompt_tokens=09"),
            &jb,
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "signed-tokens",
            "no sign",
            &swap("prompt_tokens=9", "prompt_tokens=+9"),
            &jb,
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "exponent-tokens",
            "no exponent",
            &swap("prompt_tokens=9", "prompt_tokens=9e0"),
            &jb,
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "tokens-over-2^53",
            "at most 2^53 minus 1",
            &swap("prompt_tokens=9", "prompt_tokens=9007199254740992"),
            &jb,
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "uppercase-hex",
            "hex is lowercase",
            &swap(
                &format!("signature={}", &rx_sig[..8]),
                &format!("signature={}", rx_sig[..8].to_uppercase()),
            ),
            &jb,
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "extra-field",
            "exactly nine fields",
            &replace_header(&jh, H_RECEIPT, format!("{receipt_line} x=1")),
            &jb,
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "reordered-fields",
            "fixed order",
            &swap(
                "method=POST path=/v1/chat/completions",
                "path=/v1/chat/completions method=POST",
            ),
            &jb,
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "v1-signature-as-receipt",
            "a v1 signature never verifies as v2",
            &swap(
                &format!("signature={rx_sig}"),
                &format!("signature={v1_sig}"),
            ),
            &jb,
            base(serde_json::json!({})),
            "bad_signature",
        ),
        rx_negative(
            "receipt-signature-as-v1",
            "a v2 signature never verifies as v1",
            &replace_header(&jh, H_SIGNATURE, rx_sig.clone()),
            &jb,
            base(serde_json::json!({})),
            "bad_signature",
        ),
        rx_negative(
            "non-canonical-s-receipt",
            "s + l is rejected by verify_strict",
            &swap(
                &format!("signature={rx_sig}"),
                &format!("signature={}", add_l(&rx_sig)),
            ),
            &jb,
            base(serde_json::json!({})),
            "bad_signature",
        ),
        rx_negative(
            "non-canonical-s-v1",
            "s + l is rejected by verify_strict",
            &replace_header(&jh, H_SIGNATURE, add_l(&v1_sig)),
            &jb,
            base(serde_json::json!({})),
            "bad_signature",
        ),
        rx_negative(
            "v1-only-receipt-required",
            "no receipt when one is required",
            &jh.iter()
                .filter(|(k, _)| k != H_RECEIPT)
                .cloned()
                .collect::<Vec<_>>(),
            &jb,
            base(serde_json::json!({})),
            "receipt_missing",
        ),
        rx_negative(
            "duplicate-receipt-line",
            "one receipt line per stream",
            &sh,
            &format!("{events}{v2_line}{v2_line}"),
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "receipt-after-v1",
            "the receipt line comes before the v1 line",
            &sh,
            &format!("{events}{}{v2_line}", &db[v1_at..]),
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "receipt-mid-line",
            "the receipt line starts a line",
            &sh,
            &format!("{}x{v2_line}", events.trim_end_matches('\n')),
            base(serde_json::json!({})),
            "receipt_malformed",
        ),
        rx_negative(
            "truncated-stream",
            "a cut stream has no receipt",
            &sh,
            events,
            base(serde_json::json!({})),
            "missing_header",
        ),
        rx_negative(
            "dropped-event",
            "every stream byte is covered",
            &sh,
            &sb.replacen(
                "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\n",
                "",
                1,
            ),
            base(serde_json::json!({})),
            "body_hash_mismatch",
        ),
    ];
    let mut negative = negative;
    negative.push(serde_json::json!({
        "name": "small-order-response-key",
        "why": "R = identity and s = 0 pass a plain Ed25519 check for the identity key; verify_strict rejects both",
        "claim": doc(&weak_claim),
        "headers": weak_h, "body": jb, "expect": base(serde_json::json!({})), "error": "bad_signature",
    }));
    serde_json::json!({
        "about": "Usage receipts (ts.response-sig/2) and ts.response-sig/1 signatures written as the signing proxy writes them, by a throwaway response key, from a fixed time. Check with now = timestamp. Every negative fails with the given error label in verifyResponse and verify-response.",
        "claim": doc(&c),
        "claim_sha256": c.claim_sha256,
        "response_pubkey_hex": c.response_key.pubkey,
        "timestamp": RX_TS,
        "request_id": RX_RID,
        "served_model_id": "org/tiny",
        "request": {"method": "POST", "path": RX_PATH, "body": RX_REQUEST, "sha256": sha256_bytes(RX_REQUEST.as_bytes())},
        "positive": positive,
        "negative": negative,
    })
}

#[test]
fn receipt_vectors_are_current() {
    let v = receipt_vectors();
    assert_eq!(v, receipt_vectors(), "deterministic");
    write_or_check(VECTORS_RECEIPTS, &v);
    write_or_check_at(&npm_fixtures_dir().join(VECTORS_RECEIPTS), &v);
}

fn rx_headers(v: &serde_json::Value) -> Vec<(String, String)> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| (p[0].as_str().unwrap().into(), p[1].as_str().unwrap().into()))
        .collect()
}

fn rx_check(
    claim: &ServedClaim,
    headers: &[(String, String)],
    body: &str,
    expect: &serde_json::Value,
) -> Result<tensorseed_verify::receipt::VerifiedResponse, tensorseed_verify::response::SigError> {
    use tensorseed_verify::receipt::{ReceiptExpect, verify_response};
    use tensorseed_verify::response::{Expect, parse_rfc3339};
    let e = Expect {
        pubkey: hex::decode(&claim.response_key.pubkey)
            .unwrap()
            .try_into()
            .unwrap(),
        claim_sha256: &claim.claim_sha256,
        served_model_id: &claim.served_model_id,
        request_id: Some(RX_RID),
        requested_model: Some("org/tiny"),
        now_unix: parse_rfc3339(RX_TS).unwrap(),
        max_skew_secs: 300,
        claim_expires_unix: claim.expires_unix().unwrap(),
        claim_revoked_unix: None,
    };
    let rx = ReceiptExpect {
        request_body: expect["request"].as_str().map(str::as_bytes),
        method: expect["method"].as_str(),
        path: expect["path"].as_str(),
        status: expect["status"].as_u64().map(|s| u16::try_from(s).unwrap()),
        require: expect["require_receipt"].as_bool().unwrap_or(false),
    };
    verify_response(headers, body.as_bytes(), &e, &rx)
}

/// The `ts.response-sig/1` check exactly as Tensorseed 0.3.2 did it (its
/// SSE split, message, and the non-strict Ed25519 check), so dual-signed
/// output is shown to verify for deployed 0.3 verifiers.
fn verify_as_0_3_2(pubkey: &[u8; 32], headers: &[(String, String)], body: &[u8]) -> bool {
    use ed25519_dalek::Verifier as _;
    let get = |n: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.trim().to_string())
    };
    let (ts, bh, sig, signed): (String, String, String, &[u8]) =
        if get("x-tensorseed-signature-mode").as_deref() == Some("sse-trailer") {
            let m = b": ts.response-sig/1 ";
            let Some(start) = body.windows(m.len()).rposition(|w| w == m) else {
                return false;
            };
            if start > 0 && body[start - 1] != b'\n' && body[start - 1] != b'\r' {
                return false;
            }
            let line = std::str::from_utf8(&body[start + m.len()..]).unwrap();
            let line = line.trim_end_matches(['\r', '\n']);
            if line.contains('\n') {
                return false;
            }
            let mut t = (String::new(), String::new(), String::new());
            for part in line.split(' ') {
                let Some((k, v)) = part.split_once('=') else {
                    return false;
                };
                match k {
                    "timestamp" => t.0 = v.into(),
                    "body_sha256" => t.1 = v.into(),
                    "signature" => t.2 = v.into(),
                    _ => return false,
                }
            }
            (t.0, t.1, t.2, &body[..start])
        } else {
            match (
                get("x-tensorseed-timestamp"),
                get("x-tensorseed-body-sha256"),
                get("x-tensorseed-signature"),
            ) {
                (Some(a), Some(b), Some(c)) => (a, b, c, body),
                _ => return false,
            }
        };
    if sha256_bytes(signed) != bh {
        return false;
    }
    let msg = format!(
        "ts.response-sig/1\nclaim_sha256={}\nrequest_id={}\nserved_model_id={}\ntimestamp={ts}\nbody_sha256={bh}\n",
        get("x-tensorseed-claim-sha256").unwrap_or_default(),
        get("x-tensorseed-request-id").unwrap_or_default(),
        get("x-tensorseed-served-model").unwrap_or_default(),
    );
    let Ok(sig) = hex::decode(sig) else {
        return false;
    };
    let Ok(sig): Result<[u8; 64], _> = sig.try_into() else {
        return false;
    };
    ed25519_dalek::VerifyingKey::from_bytes(pubkey)
        .unwrap()
        .verify(msg.as_bytes(), &ed25519_dalek::Signature::from_bytes(&sig))
        .is_ok()
}

#[test]
fn receipt_vectors_verify_as_documented() {
    let v = read_json(VECTORS_RECEIPTS);
    let c = parse_claim(v["claim"].as_str().unwrap().as_bytes()).unwrap();
    c.verify().unwrap();
    let pk: [u8; 32] = hex::decode(&c.response_key.pubkey)
        .unwrap()
        .try_into()
        .unwrap();
    let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk).unwrap();
    let all = serde_json::json!({
        "request": v["request"]["body"], "method": "POST", "path": RX_PATH, "require_receipt": true,
    });
    for p in v["positive"].as_array().unwrap() {
        let name = p["name"].as_str().unwrap();
        let h = rx_headers(&p["headers"]);
        let body = p["body"].as_str().unwrap();
        let mut e = all.clone();
        e["status"] = p["status"].clone();
        let r = rx_check(&c, &h, body, &e).unwrap_or_else(|err| panic!("{name}: {err}"));
        let rc = r.receipt.expect(name);
        assert!(rc.request_checked, "{name}");
        if let Some(m) = p["receipt_message"].as_str() {
            assert_eq!(
                rc.fields.message(&c.claim_sha256, RX_RID, "org/tiny"),
                m,
                "{name}"
            );
            let sig: [u8; 64] = hex::decode(p["receipt_signature"].as_str().unwrap())
                .unwrap()
                .try_into()
                .unwrap();
            vk.verify_strict(m.as_bytes(), &ed25519_dalek::Signature::from_bytes(&sig))
                .unwrap();
            assert_eq!(
                rc.fields.usage.prompt_tokens,
                p["prompt_tokens"].as_u64(),
                "{name}"
            );
            assert_eq!(
                rc.fields.usage.completion_tokens,
                p["completion_tokens"].as_u64(),
                "{name}"
            );
        }
        // Dual-signed output verifies for a 0.3.2 verifier; receipt only
        // output has no v1 signature for it to read.
        assert_eq!(
            verify_as_0_3_2(&pk, &h, body.as_bytes()),
            r.v1.is_some(),
            "{name}"
        );
    }
    let negs = v["negative"].as_array().unwrap();
    assert!(negs.len() >= 25, "{}", negs.len());
    for n in negs {
        let name = n["name"].as_str().unwrap();
        let claim = n["claim"]
            .as_str()
            .map_or_else(|| c.clone(), |d| parse_claim(d.as_bytes()).unwrap());
        let err = rx_check(
            &claim,
            &rx_headers(&n["headers"]),
            n["body"].as_str().unwrap(),
            &n["expect"],
        )
        .expect_err(name);
        assert_eq!(err.label(), n["error"].as_str().unwrap(), "{name}: {err}");
    }
}
