// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! OpenTimestamps (OTS) proofs and their Bitcoin check (docs/plans/0.4.4.md).
//!
//! - [`DetachedProof::parse`] reads a `.ots` file under hard limits (size,
//!   depth, nodes, forks, operand and message length, no repeated items, no
//!   trailing bytes) and executes its operations, so every leaf carries the
//!   message its attestation is about.
//! - [`header`] checks an 80 byte Bitcoin block header: proof of work, the
//!   embedded difficulty floor ([`bits`]), and links between headers.
//! - [`verify`] combines the two into a `ts.ots-check/1` report, given
//!   headers the caller fetched. Nothing here does I/O.
//!
//! A pending proof proves nothing; only a Bitcoin attestation whose message
//! equals the Merkle root of a checked header does.

pub mod bits;
pub mod header;
mod proof;
pub mod verify;

pub use proof::{
    Attestation, BITCOIN_TAG, DetachedProof, Item, Leaf, MAGIC, MAX_DEPTH, MAX_FORKS,
    MAX_MSG_BYTES, MAX_NODES, MAX_OPERAND_BYTES, MAX_PAYLOAD_BYTES, MAX_PROOF_BYTES, MAX_URI_BYTES,
    Op, OtsError, PENDING_TAG, Timestamp,
};
