// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

#![no_main]

use libfuzzer_sys::fuzz_target;
use tensorseed_verify::ots::{DetachedProof, Timestamp};

fuzz_target!(|data: &[u8]| {
    if let Ok(proof) = DetachedProof::parse(data) {
        let round_trip = proof.to_bytes();
        let reparsed = DetachedProof::parse(&round_trip)
            .expect("serialized DetachedProof must parse back cleanly");
        assert_eq!(reparsed, proof);
        let _ = proof.leaves();
        let _ = proof.bitcoin_heights();
        let _ = proof.pending_to_upgrade();
    }

    if let Ok(ts) = Timestamp::parse_subtree(&[0u8; 32], data) {
        let round_trip = ts.to_subtree_bytes();
        let reparsed = Timestamp::parse_subtree(&[0u8; 32], &round_trip)
            .expect("serialized Timestamp subtree must parse back cleanly");
        assert_eq!(reparsed, ts);
        let _ = ts.leaves();
    }
});
