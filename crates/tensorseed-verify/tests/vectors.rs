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

use sha3::Digest as _;
use tensorseed_verify::claim::{WalletStatus, parse_claim};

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
#[allow(dead_code)]
fn write_or_check(name: &str, value: &serde_json::Value) {
    let path = vectors_dir().join(name);
    let mut want = serde_json::to_string_pretty(value).unwrap();
    want.push('\n');
    if std::env::var_os("TS_WRITE_VECTORS").is_some() {
        std::fs::create_dir_all(vectors_dir()).unwrap();
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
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
