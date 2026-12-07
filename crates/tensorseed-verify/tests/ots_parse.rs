// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! OpenTimestamps proof parsing (docs/plans/0.4.4.md, section 6).
//!
//! The first group reproduces, against Tensorseed's own parser, the hostile
//! inputs found by reading the `opentimestamps` 0.2.0 crate (section 6.1)
//! and the checks the Python reference library added in October 2026. Each
//! must be refused cleanly, quickly, and without a large allocation. The
//! second group parses the committed fixtures in `tests/fixtures/ots/`.

use std::path::PathBuf;

use sha2::Digest as _;
use tensorseed_verify::ots::{
    Attestation, BITCOIN_TAG, DetachedProof, MAGIC, MAX_PROOF_BYTES, OtsError, PENDING_TAG,
};

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ots")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Header for a SHA-256 detached proof with an all zero digest.
fn head() -> Vec<u8> {
    let mut v = MAGIC.to_vec();
    v.push(1); // version
    v.push(0x08); // sha256
    v.extend([0u8; 32]);
    v
}

fn varuint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

fn varbytes(b: &[u8]) -> Vec<u8> {
    let mut v = varuint(b.len() as u64);
    v.extend_from_slice(b);
    v
}

fn bitcoin_leaf(height: u64) -> Vec<u8> {
    let mut v = vec![0x00];
    v.extend(BITCOIN_TAG);
    v.extend(varbytes(&varuint(height)));
    v
}

fn pending_leaf(uri: &str) -> Vec<u8> {
    let mut v = vec![0x00];
    v.extend(PENDING_TAG);
    v.extend(varbytes(&varbytes(uri.as_bytes())));
    v
}

fn parse(bytes: &[u8]) -> Result<DetachedProof, OtsError> {
    DetachedProof::parse(bytes)
}

// ---------------------------------------------------------------------
// Findings in the opentimestamps 0.2.0 crate, reproduced as refusals.
// ---------------------------------------------------------------------

/// The crate allocates `vec![0; len]` for an unknown attestation, with no
/// bound on `len`. A ten byte tail must not ask for gigabytes.
#[test]
fn unknown_attestation_with_huge_length_is_refused_without_allocating() {
    let mut v = head();
    v.push(0x00);
    v.extend([0xaa; 8]); // an unknown tag
    v.extend(varuint(0xffff_ffff)); // claims about 4 GiB of payload
    let started = std::time::Instant::now();
    let err = parse(&v).unwrap_err();
    assert!(matches!(err, OtsError::TooLong { .. }), "{err:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
}

/// The crate reads a Bitcoin attestation's length prefix and then ignores
/// it. A payload longer or shorter than declared must be refused.
#[test]
fn bitcoin_attestation_length_must_match_its_payload() {
    // Declared 3 bytes, the height uses 1, and 2 stray bytes follow inside.
    let mut v = head();
    v.push(0x00);
    v.extend(BITCOIN_TAG);
    v.extend(varbytes(&[0x05, 0x01, 0x02]));
    assert!(matches!(parse(&v).unwrap_err(), OtsError::Malformed(_)));

    // Declared 1 byte, but the height needs 3: the height runs past the payload.
    let mut v = head();
    v.push(0x00);
    v.extend(BITCOIN_TAG);
    v.push(0x01);
    v.extend(varuint(100_000));
    assert!(parse(&v).is_err());
}

/// The crate's variable integer reader shifts by 7 per continuation byte
/// with no limit. A long run must be refused, not overflow.
#[test]
fn overlong_varuint_is_refused() {
    let mut v = head();
    v.push(0xf0); // append
    v.extend([0xff; 20]);
    v.push(0x01);
    assert!(matches!(parse(&v).unwrap_err(), OtsError::Varuint));
}

/// A height that does not fit 32 bits is refused (the reference bound).
#[test]
fn height_above_u32_is_refused() {
    let mut v = head();
    v.extend(bitcoin_leaf(1 << 33));
    assert!(parse(&v).is_err());
}

/// The same operation twice in one node is refused (reference fix,
/// October 2026), as is the same attestation twice.
#[test]
fn repeated_op_or_attestation_in_one_node_is_refused() {
    let mut v = head();
    v.push(0xff);
    v.push(0x08);
    v.extend(bitcoin_leaf(1));
    v.push(0x08);
    v.extend(bitcoin_leaf(2));
    assert!(matches!(parse(&v).unwrap_err(), OtsError::Repeated));

    let mut v = head();
    v.push(0xff);
    v.extend(bitcoin_leaf(7));
    v.extend(bitcoin_leaf(7));
    assert!(matches!(parse(&v).unwrap_err(), OtsError::Repeated));
}

/// Only SHA-256 file digests are accepted. Keccak-256 is refused by the
/// reference library as a file hash; SHA-1 would let a collision forge a
/// stamp.
#[test]
fn non_sha256_file_digests_are_refused() {
    for (tag, len) in [(0x02u8, 20usize), (0x03, 20), (0x67, 32), (0x99, 32)] {
        let mut v = MAGIC.to_vec();
        v.push(1);
        v.push(tag);
        v.extend(vec![0u8; len]);
        v.extend(bitcoin_leaf(1));
        assert!(matches!(parse(&v).unwrap_err(), OtsError::FileHash(t) if t == tag));
    }
}

#[test]
fn bad_magic_version_trailing_and_empty_are_refused() {
    assert!(matches!(parse(b"").unwrap_err(), OtsError::Magic));
    let mut v = head();
    v[0] ^= 1;
    v.extend(bitcoin_leaf(1));
    assert!(matches!(parse(&v).unwrap_err(), OtsError::Magic));

    let mut v = MAGIC.to_vec();
    v.push(2);
    v.push(0x08);
    v.extend([0u8; 32]);
    v.extend(bitcoin_leaf(1));
    assert!(matches!(parse(&v).unwrap_err(), OtsError::Version(2)));

    let mut v = head();
    v.extend(bitcoin_leaf(1));
    v.push(0);
    assert!(matches!(parse(&v).unwrap_err(), OtsError::Trailing));

    // A node with no items at all (the file ends after the digest).
    assert!(matches!(parse(&head()).unwrap_err(), OtsError::Truncated));
}

#[test]
fn oversized_files_and_operands_are_refused() {
    let mut v = head();
    v.resize(MAX_PROOF_BYTES + 1, 0);
    assert!(matches!(parse(&v).unwrap_err(), OtsError::TooLong { .. }));

    let mut v = head();
    v.push(0xf0);
    v.extend(varbytes(&[1u8; 4097]));
    v.extend(bitcoin_leaf(1));
    assert!(matches!(parse(&v).unwrap_err(), OtsError::TooLong { .. }));

    // An empty operand is refused too (the reference minimum is 1).
    let mut v = head();
    v.push(0xf1);
    v.push(0x00);
    v.extend(bitcoin_leaf(1));
    assert!(parse(&v).is_err());
}

/// Messages are capped at 4096 bytes, as in the reference library, so a
/// chain of appends cannot grow memory.
#[test]
fn message_growth_is_capped() {
    let mut v = head();
    for _ in 0..3 {
        v.push(0xf0);
        v.extend(varbytes(&[7u8; 2000]));
    }
    v.extend(bitcoin_leaf(1));
    assert!(matches!(parse(&v).unwrap_err(), OtsError::TooLong { .. }));
}

#[test]
fn depth_nodes_and_forks_are_bounded() {
    // 300 nested sha256 operations.
    let mut v = head();
    v.extend(std::iter::repeat_n(0x08u8, 300));
    v.extend(bitcoin_leaf(1));
    assert!(matches!(parse(&v).unwrap_err(), OtsError::TooDeep));

    // 65 attestations forked from one node.
    let mut v = head();
    for h in 0..65u64 {
        if h < 64 {
            v.push(0xff);
        }
        v.extend(bitcoin_leaf(h + 1));
    }
    assert!(matches!(parse(&v).unwrap_err(), OtsError::TooManyForks));
}

#[test]
fn pending_uri_is_checked() {
    let mut ok = head();
    ok.extend(pending_leaf(
        "https://alice.btc.calendar.opentimestamps.org",
    ));
    assert!(parse(&ok).is_ok());

    for bad in [
        "https://user@evil.example/",
        "https://evil.example/?x=1",
        "https://evil.example/#x",
        "https://evil.example/%2e",
        "https://ev il.example",
    ] {
        let mut v = head();
        v.extend(pending_leaf(bad));
        assert!(matches!(parse(&v).unwrap_err(), OtsError::Uri), "{bad}");
    }
    let long = format!("https://{}.example", "a".repeat(1000));
    let mut v = head();
    v.extend(pending_leaf(&long));
    assert!(parse(&v).is_err());
}

/// An unknown tag with a small payload is kept, untrusted, and round trips.
#[test]
fn unknown_attestation_is_kept() {
    let mut v = head();
    v.push(0x00);
    v.extend([0x06, 0x86, 0x9a, 0x0d, 0x73, 0xd7, 0x1b, 0x45]);
    v.extend(varbytes(&[1, 2, 3]));
    let p = parse(&v).unwrap();
    let leaves = p.leaves();
    assert_eq!(leaves.len(), 1);
    assert!(matches!(leaves[0].attestation, Attestation::Unknown { .. }));
    assert_eq!(p.to_bytes(), v);
}

// ---------------------------------------------------------------------
// Robustness: every truncation and every single bit flip of real proofs.
// ---------------------------------------------------------------------

#[test]
fn every_truncation_is_refused_and_nothing_panics() {
    for name in ["block978000-tx0.bin.ots", "sha256sums-0.4.3.txt.ots"] {
        let bytes = fixture(name);
        for cut in 0..bytes.len() {
            assert!(parse(&bytes[..cut]).is_err(), "{name} cut at {cut}");
        }
    }
}

#[test]
fn bit_flips_never_panic() {
    for name in ["block100000-tx1.bin.ots", "fixture-1.txt.ots"] {
        let bytes = fixture(name);
        for i in 0..bytes.len() {
            for bit in 0..8 {
                let mut b = bytes.clone();
                b[i] ^= 1 << bit;
                let _ = parse(&b);
            }
        }
    }
}

// ---------------------------------------------------------------------
// The committed fixtures.
// ---------------------------------------------------------------------

#[test]
fn fixtures_parse_round_trip_and_match_their_files() {
    let expected: serde_json::Value = serde_json::from_slice(&fixture("expected.json")).unwrap();
    for (name, want) in expected.as_object().unwrap() {
        let bytes = fixture(&format!("{name}.ots"));
        let p = parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(p.to_bytes(), bytes, "{name} round trip");
        let digest: [u8; 32] = sha2::Sha256::digest(fixture(name)).into();
        assert_eq!(p.file_digest, digest, "{name} digest");

        let mut heights = Vec::new();
        let mut pending = Vec::new();
        for leaf in p.leaves() {
            match leaf.attestation {
                Attestation::Bitcoin { height } => heights.push(u64::from(*height)),
                Attestation::Pending { uri } => pending.push(uri.clone()),
                Attestation::Unknown { .. } => {}
            }
        }
        let want_h: Vec<u64> = want["bitcoin"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        let mut want_p: Vec<String> = want["pending"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        pending.sort();
        want_p.sort();
        assert_eq!(heights, want_h, "{name}");
        assert_eq!(pending, want_p, "{name}");
    }
}

/// The message at a Bitcoin leaf equals the Merkle root field of the
/// recorded header, bytes 36 to 67.
#[test]
fn bitcoin_leaf_messages_equal_recorded_merkle_roots() {
    let headers: serde_json::Value = serde_json::from_slice(&fixture("headers.json")).unwrap();
    for name in ["block100000-tx1.bin.ots", "block978000-tx0.bin.ots"] {
        let p = parse(&fixture(name)).unwrap();
        let leaves = p.leaves();
        assert_eq!(leaves.len(), 1);
        let Attestation::Bitcoin { height } = leaves[0].attestation else {
            panic!("{name}: not a Bitcoin leaf");
        };
        let hdr = hex::decode(headers[height.to_string()].as_str().unwrap()).unwrap();
        assert_eq!(leaves[0].msg, &hdr[36..68], "{name}");
    }
}

/// A pending proof's leaves sit at the commitment each calendar must be
/// asked about; those messages are what `ots upgrade` sends.
#[test]
fn pending_leaves_carry_commitments() {
    let p = parse(&fixture("sha256sums-0.4.3.txt.ots")).unwrap();
    let leaves = p.leaves();
    assert_eq!(leaves.len(), 3);
    for l in &leaves {
        assert!(matches!(l.attestation, Attestation::Pending { .. }));
        assert!(!l.msg.is_empty() && l.msg.len() <= 64);
    }
}
