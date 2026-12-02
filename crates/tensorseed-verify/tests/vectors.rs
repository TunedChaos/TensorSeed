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
    let (sig, rid) = sk.sign_prehash_recoverable(&h).unwrap();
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
