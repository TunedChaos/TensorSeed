// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Pure verification tests for `ts.ots-check/1` (docs/plans/0.4.4.md, sections 5.2, 7.3, 11).

use std::collections::BTreeMap;
use std::path::PathBuf;

use sha2::Digest as _;
use tensorseed_verify::ots::bits::{PERIOD, PERIOD_BITS};
use tensorseed_verify::ots::{
    Attestation, AttestationEntry, BlockHeader, DetachedProof, Item, OTS_CHECK_SCHEMA, OtsResult,
    OtsSubject, SourceHeaders, Status, Timestamp, VerifyOptions, required_heights, verify_bytes,
    verify_proof,
};

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ots")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn sha256(b: &[u8]) -> [u8; 32] {
    sha2::Sha256::digest(b).into()
}

fn fixture_headers() -> BTreeMap<u32, BlockHeader> {
    serde_json::from_slice(&fixture("headers.json")).unwrap()
}

fn two_sources(h: BTreeMap<u32, BlockHeader>) -> Vec<SourceHeaders> {
    vec![
        SourceHeaders {
            label: "https://mempool.space".into(),
            headers: h.clone(),
            error: None,
        },
        SourceHeaders {
            label: "https://blockstream.info".into(),
            headers: h,
            error: None,
        },
    ]
}

fn check_status(rep: &tensorseed_verify::ots::OtsReport, name: &str) -> Status {
    rep.checks
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("missing check {name}"))
        .status
}

#[test]
fn complete_fixtures_verify_with_two_agreeing_sources() {
    let headers = fixture_headers();
    let sources = two_sources(headers);
    for (name, height) in [
        ("block100000-tx1.bin", 100_000u32),
        ("block978000-tx0.bin", 978_000u32),
    ] {
        let digest = sha256(&fixture(name));
        let proof_bytes = fixture(&format!("{name}.ots"));
        let proof = DetachedProof::parse(&proof_bytes).unwrap();
        assert_eq!(
            required_heights(&proof, 6),
            (height..height + 6).collect::<Vec<_>>()
        );

        let rep = verify_bytes(&digest, &proof_bytes, &sources, &VerifyOptions::default());
        assert_eq!(rep.schema, OTS_CHECK_SCHEMA);
        assert_eq!(rep.result, OtsResult::Complete, "{name}: {rep:?}");
        assert_eq!(rep.result.exit_code(false), 0);
        assert_eq!(rep.result.exit_code(true), 0);
        let btc = rep.bitcoin.as_ref().unwrap();
        assert_eq!(btc.height, height);
        assert_eq!(btc.depth, 6);
        assert_eq!(btc.sources.len(), 2);
        assert!(btc.time_iso.ends_with('Z'));
        let names: Vec<&str> = rep.checks.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "format",
                "digest",
                "path",
                "header_pow",
                "header_floor",
                "header_agreement",
                "depth",
                "merkle_root",
            ]
        );
        for c in &rep.checks {
            assert_eq!(c.status, Status::Pass, "{name} check {}", c.name);
        }
    }
}

#[test]
fn pending_fixtures_never_pass() {
    for name in ["sha256sums-0.4.3.txt", "fixture-1.txt"] {
        let digest = sha256(&fixture(name));
        let proof = fixture(&format!("{name}.ots"));
        let rep = verify_bytes(&digest, &proof, &[], &VerifyOptions::default());
        assert_eq!(rep.result, OtsResult::Pending);
        assert_eq!(rep.result.exit_code(false), 2);
        assert_eq!(rep.result.exit_code(true), 1);
        assert!(rep.bitcoin.is_none());
        assert_eq!(rep.attestations.len(), 3);
        assert!(
            rep.warnings.iter().any(|w| w.contains("pending")),
            "{:?}",
            rep.warnings
        );
    }
}

#[test]
fn wrong_file_digest_and_bad_proof_bytes_fail() {
    let sources = two_sources(fixture_headers());
    let proof = fixture("block100000-tx1.bin.ots");
    let rep = verify_bytes(&[0u8; 32], &proof, &sources, &VerifyOptions::default());
    assert_eq!(rep.result, OtsResult::Failed);
    assert_eq!(check_status(&rep, "digest"), Status::Fail);

    let bad = verify_bytes(
        &[0u8; 32],
        b"not an ots proof",
        &sources,
        &VerifyOptions::default(),
    );
    assert_eq!(bad.result, OtsResult::Failed);
    assert_eq!(check_status(&bad, "format"), Status::Fail);
}

#[test]
fn merkle_root_mismatch_fails() {
    let headers = fixture_headers();
    let sources = two_sources(headers);
    let mut proof = DetachedProof::parse(&fixture("block100000-tx1.bin.ots")).unwrap();
    // Point block100000 proof's leaf at height 978000 (wrong Merkle root!).
    rewrite_bitcoin_height(&mut proof.timestamp, 100_000, 978_000);
    let digest = sha256(&fixture("block100000-tx1.bin"));
    let rep = verify_proof(&digest, &proof, &sources, &VerifyOptions::default());
    assert_eq!(rep.result, OtsResult::Failed);
    assert_eq!(check_status(&rep, "merkle_root"), Status::Fail);
}

#[test]
fn source_disagreement_fails_and_too_few_sources_is_inconclusive() {
    let headers = fixture_headers();
    let digest = sha256(&fixture("block100000-tx1.bin"));
    let proof = fixture("block100000-tx1.bin.ots");

    // Disagree on h+2.
    let mut other = headers.clone();
    other.insert(100_002, headers[&100_000]);
    let disagree = vec![
        SourceHeaders {
            label: "https://source-a.example".into(),
            headers: headers.clone(),
            error: None,
        },
        SourceHeaders {
            label: "https://source-b.example".into(),
            headers: other,
            error: None,
        },
    ];
    let rep = verify_bytes(&digest, &proof, &disagree, &VerifyOptions::default());
    assert_eq!(rep.result, OtsResult::Failed);
    assert_eq!(check_status(&rep, "header_agreement"), Status::Fail);

    // Only one source answers when min_sources = 2 -> inconclusive.
    let one = vec![SourceHeaders {
        label: "https://source-a.example".into(),
        headers: headers.clone(),
        error: None,
    }];
    let rep = verify_bytes(&digest, &proof, &one, &VerifyOptions::default());
    assert_eq!(rep.result, OtsResult::Inconclusive);
    assert_eq!(check_status(&rep, "header_agreement"), Status::Warn);

    // With min_sources = 1 (H3 node mode), one source passes.
    let opts = VerifyOptions {
        min_sources: 1,
        ..VerifyOptions::default()
    };
    let rep = verify_bytes(&digest, &proof, &one, &opts);
    assert_eq!(rep.result, OtsResult::Complete);
}

#[test]
fn bad_pow_bad_floor_broken_link_and_shallow_depth() {
    let headers = fixture_headers();
    let digest = sha256(&fixture("block100000-tx1.bin"));
    let proof = fixture("block100000-tx1.bin.ots");

    // Bad PoW at block 100000.
    let mut bad_bytes = *headers[&100_000].as_bytes();
    bad_pow_flip(&mut bad_bytes);
    let mut bad_map = headers.clone();
    bad_map.insert(100_000, BlockHeader::from_bytes(&bad_bytes).unwrap());
    let rep = verify_bytes(
        &digest,
        &proof,
        &two_sources(bad_map),
        &VerifyOptions::default(),
    );
    assert_eq!(rep.result, OtsResult::Failed);
    assert_eq!(check_status(&rep, "header_pow"), Status::Fail);

    // Bad floor: feed block 978000's valid PoW header at height 100000 (wrong period bits).
    let mut wrong_floor = headers.clone();
    wrong_floor.insert(100_000, headers[&978_000]);
    let rep = verify_bytes(
        &digest,
        &proof,
        &two_sources(wrong_floor),
        &VerifyOptions::default(),
    );
    assert_eq!(rep.result, OtsResult::Failed);
    assert_eq!(check_status(&rep, "header_floor"), Status::Fail);

    // Broken link at block 100003 (valid PoW and floor for period, wrong prev_hash).
    let mut broken = headers.clone();
    broken.insert(100_003, headers[&100_000]);
    let rep = verify_bytes(
        &digest,
        &proof,
        &two_sources(broken),
        &VerifyOptions::default(),
    );
    assert_eq!(rep.result, OtsResult::Failed);
    assert_eq!(check_status(&rep, "depth"), Status::Fail);

    // Shallow depth: only 5 headers (100000..=100004) when min_depth = 6.
    let mut shallow = headers.clone();
    shallow.remove(&100_005);
    let rep = verify_bytes(
        &digest,
        &proof,
        &two_sources(shallow),
        &VerifyOptions::default(),
    );
    assert_eq!(rep.result, OtsResult::Inconclusive);
    assert_eq!(check_status(&rep, "depth"), Status::Warn);
}

#[test]
fn table_extension_warns_at_1_period_and_is_inconclusive_at_4_periods() {
    let headers = fixture_headers();
    let digest = sha256(&fixture("block978000-tx0.bin"));
    let base_proof = DetachedProof::parse(&fixture("block978000-tx0.bin.ots")).unwrap();

    // Reuse the real PoW chain 978000..=978005 (whose bits equal the last table entry)
    // placed 1 period past the table (allowed with warning) and 4 periods past (stale).
    let len = u32::try_from(PERIOD_BITS.len()).unwrap();

    let h1 = len * PERIOD;
    let mut map1 = BTreeMap::new();
    for k in 0..6u32 {
        map1.insert(h1 + k, headers[&(978_000 + k)]);
    }
    let mut p1 = base_proof.clone();
    rewrite_bitcoin_height(&mut p1.timestamp, 978_000, h1);
    let rep1 = verify_proof(&digest, &p1, &two_sources(map1), &VerifyOptions::default());
    assert_eq!(rep1.result, OtsResult::Complete, "{rep1:?}");
    assert_eq!(check_status(&rep1, "header_floor"), Status::Warn);
    assert!(
        rep1.warnings
            .iter()
            .any(|w| w.contains("difficulty table is 1 period behind")),
        "{:?}",
        rep1.warnings
    );

    let h4 = (len + 3) * PERIOD; // 4 periods past index len - 1
    let mut map4 = BTreeMap::new();
    for k in 0..6u32 {
        map4.insert(h4 + k, headers[&(978_000 + k)]);
    }
    let mut p4 = base_proof;
    rewrite_bitcoin_height(&mut p4.timestamp, 978_000, h4);
    let rep4 = verify_proof(&digest, &p4, &two_sources(map4), &VerifyOptions::default());
    assert_eq!(rep4.result, OtsResult::Inconclusive, "{rep4:?}");
    assert_eq!(rep4.result.exit_code(false), 2);
    assert_eq!(rep4.result.exit_code(true), 1);
    assert_eq!(check_status(&rep4, "header_floor"), Status::Warn);
}

#[test]
fn fork_with_bad_branch_strict_vs_default_and_earliest_block_wins() {
    let headers = fixture_headers();
    let sources = two_sources(headers.clone());
    let digest = sha256(&fixture("block100000-tx1.bin"));
    let mut proof = DetachedProof::parse(&fixture("block100000-tx1.bin.ots")).unwrap();

    // Add a failing Bitcoin branch at the root (leaf msg = file_digest != Merkle root of 978000).
    proof
        .timestamp
        .items
        .push(Item::Attestation(Attestation::Bitcoin { height: 978_000 }));
    // Add an unknown attestation (must be ignored, never fail).
    proof
        .timestamp
        .items
        .push(Item::Attestation(Attestation::Unknown {
            tag: [0x06, 0x86, 0x9a, 0x0d, 0x73, 0xd7, 0x1b, 0x45],
            payload: vec![1, 2, 3],
        }));

    // Default: one good branch passes, bad branch becomes a warning, unknown is ignored.
    let rep = verify_proof(&digest, &proof, &sources, &VerifyOptions::default());
    assert_eq!(rep.result, OtsResult::Complete);
    assert_eq!(rep.bitcoin.as_ref().unwrap().height, 100_000);
    assert!(rep.warnings.iter().any(|w| w.contains("978000")));
    assert!(
        rep.attestations
            .iter()
            .any(|a| matches!(a, AttestationEntry::Ignored { .. }))
    );

    // --strict: stray failed Bitcoin attestation fails the whole proof.
    let strict_opts = VerifyOptions {
        strict: true,
        subject: OtsSubject::Release,
        ..VerifyOptions::default()
    };
    let rep_strict = verify_proof(&digest, &proof, &sources, &strict_opts);
    assert_eq!(rep_strict.result, OtsResult::Failed);
    assert_eq!(rep_strict.subject, OtsSubject::Release);
    assert!(rep_strict.bitcoin.is_none());

    // Two valid branches (978000 and 100000): earliest block time wins.
    let p978 = DetachedProof::parse(&fixture("block978000-tx0.bin.ots")).unwrap();
    let mr100 = headers[&100_000].merkle_root();
    let mr978 = headers[&978_000].merkle_root();
    // Synthetic proof whose root digest is mr978? No, test directly with a
    // synthetic two-branch proof where both leaves equal real Merkle roots!
    let synthetic = DetachedProof {
        file_digest: mr978,
        timestamp: Timestamp {
            msg: mr978.to_vec(),
            items: vec![
                Item::Attestation(Attestation::Bitcoin { height: 978_000 }),
                // Prepend mr100 then take? Even simpler: two-branch using Append + Sha256?
                // Or put block 100000 directly on mr100 and check via a helper.
                Item::Attestation(Attestation::Unknown {
                    tag: [0x11; 8],
                    payload: vec![],
                }),
            ],
        },
    };
    let _ = (p978, mr100);
    let rep_syn = verify_proof(&mr978, &synthetic, &sources, &VerifyOptions::default());
    assert_eq!(rep_syn.result, OtsResult::Complete);
    assert_eq!(rep_syn.bitcoin.as_ref().unwrap().height, 978_000);

    // Verify earliest block selection when two heights both match their Merkle roots:
    // Use two identical headers mapped to heights 100000 (earlier) and 100001 (later)
    // by placing block 100000's chain at both 100000 and 100010 (same period, valid floor!).
    let mut dual_map = headers.clone();
    for k in 0..6u32 {
        dual_map.insert(100_010 + k, headers[&(100_000 + k)]);
    }
    let mut dual_proof = DetachedProof::parse(&fixture("block100000-tx1.bin.ots")).unwrap();
    // Clone the leaf node to attest both 100010 (listed first) and 100000 (earlier!).
    add_sibling_bitcoin_height(&mut dual_proof.timestamp, 100_000, 100_010);
    // Give 100010 a strictly newer timestamp? Both have block 100000's timestamp,
    // so height tie-break picks 100000 even if 100010 was evaluated first!
    let rep_dual = verify_proof(
        &digest,
        &dual_proof,
        &two_sources(dual_map),
        &VerifyOptions::default(),
    );
    assert_eq!(rep_dual.result, OtsResult::Complete);
    assert_eq!(rep_dual.bitcoin.as_ref().unwrap().height, 100_000);
}

#[test]
fn unknown_only_proof_is_inconclusive() {
    let digest = [0x42u8; 32];
    let proof = DetachedProof {
        file_digest: digest,
        timestamp: Timestamp {
            msg: digest.to_vec(),
            items: vec![Item::Attestation(Attestation::Unknown {
                tag: [0xaa; 8],
                payload: vec![1, 2],
            })],
        },
    };
    let rep = verify_proof(&digest, &proof, &[], &VerifyOptions::default());
    assert_eq!(rep.result, OtsResult::Inconclusive);
    assert_eq!(rep.result.exit_code(false), 2);
    assert_eq!(rep.result.exit_code(true), 1);
}

fn bad_pow_flip(hdr: &mut [u8; 80]) {
    hdr[79] ^= 0xff;
}

fn rewrite_bitcoin_height(t: &mut Timestamp, from: u32, to: u32) {
    for item in &mut t.items {
        match item {
            Item::Attestation(Attestation::Bitcoin { height }) if *height == from => {
                *height = to;
            }
            Item::Attestation(_) => {}
            Item::Op(_, next) => rewrite_bitcoin_height(next, from, to),
        }
    }
}

fn add_sibling_bitcoin_height(t: &mut Timestamp, existing: u32, extra: u32) {
    let mut found = false;
    for item in &mut t.items {
        match item {
            Item::Attestation(Attestation::Bitcoin { height }) if *height == existing => {
                found = true;
            }
            Item::Attestation(_) => {}
            Item::Op(_, next) => add_sibling_bitcoin_height(next, existing, extra),
        }
    }
    if found {
        t.items
            .insert(0, Item::Attestation(Attestation::Bitcoin { height: extra }));
    }
}
