// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! OpenTimestamps tree construction, upgrading, and binary serialization.

use super::proof::{
    Attestation, BITCOIN_TAG, DetachedProof, FILE_HASH_SHA256, Item, Leaf, MAGIC, Op, OtsError,
    PENDING_TAG, Timestamp, VERSION,
};

type Result<T> = std::result::Result<T, OtsError>;

impl DetachedProof {
    /// Build a detached proof from `file_digest`, a random 16 byte `nonce`
    /// (`Append(nonce) -> Sha256 -> commitment`), and one or more calendar
    /// subtrees rooted at that commitment.
    ///
    /// # Errors
    ///
    /// An [`OtsError`] if `subtrees` is empty, any subtree has the wrong
    /// commitment message, or the combined proof exceeds the parser limits.
    pub fn new_stamped(
        file_digest: [u8; 32],
        nonce: [u8; 16],
        subtrees: Vec<Timestamp>,
    ) -> Result<Self> {
        if subtrees.is_empty() {
            return Err(OtsError::Malformed("no calendar responses"));
        }
        let append = Op::Append(nonce.to_vec());
        let step1 = append.apply(&file_digest)?;
        let commitment = Op::Sha256.apply(&step1)?;
        let mut merged = Timestamp {
            msg: commitment,
            items: Vec::new(),
        };
        for sub in subtrees {
            merged.merge(sub)?;
        }
        let proof = Self {
            file_digest,
            timestamp: Timestamp {
                msg: file_digest.to_vec(),
                items: vec![Item::Op(
                    append,
                    Timestamp {
                        msg: step1,
                        items: vec![Item::Op(Op::Sha256, merged)],
                    },
                )],
            },
        };
        Self::parse(&proof.to_bytes())
    }

    /// Serialize; `parse(p.to_bytes()) == p`, and for a parsed file the
    /// bytes are identical to the input.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        put_varuint(&mut out, VERSION);
        out.push(FILE_HASH_SHA256);
        out.extend_from_slice(&self.file_digest);
        write_timestamp(&mut out, &self.timestamp);
        out
    }

    /// Every attestation with the message it is about, depth first, in file
    /// order.
    pub fn leaves(&self) -> Vec<Leaf<'_>> {
        self.timestamp.leaves()
    }

    /// Sorted, deduplicated Bitcoin block heights attested in this proof.
    pub fn bitcoin_heights(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for leaf in self.leaves() {
            if let Attestation::Bitcoin { height } = leaf.attestation {
                out.push(*height);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Pending `(commitment, calendar_uri)` leaves whose enclosing node does
    /// not already have a Bitcoin attestation in its subtree.
    pub fn pending_to_upgrade(&self) -> Vec<(Vec<u8>, String)> {
        let mut out = Vec::new();
        collect_pending_to_upgrade(&self.timestamp, &mut out);
        out
    }

    /// Merge a calendar's upgrade subtree for `pending_uri` at `commitment`.
    ///
    /// Replaces that pending attestation with `upgraded` (merged into the same
    /// node) and verifies that the resulting proof parses cleanly under all
    /// limits. Returns `Ok(true)` if the proof changed.
    ///
    /// # Errors
    ///
    /// [`OtsError::Malformed`] if `upgraded` does not match `commitment` or
    /// contains no Bitcoin attestation, or any parser limit error.
    pub fn merge_upgrade(
        &mut self,
        commitment: &[u8],
        pending_uri: &str,
        upgraded: Timestamp,
    ) -> Result<bool> {
        if upgraded.msg != commitment {
            return Err(OtsError::Malformed(
                "calendar upgrade message does not match commitment",
            ));
        }
        if !has_bitcoin(&upgraded) {
            return Err(OtsError::Malformed(
                "calendar upgrade contained no Bitcoin attestation",
            ));
        }
        let mut candidate = self.clone();
        let changed = apply_upgrade(&mut candidate.timestamp, commitment, pending_uri, &upgraded)?;
        if changed {
            Self::parse(&candidate.to_bytes())?;
            *self = candidate;
        }
        Ok(changed)
    }
}

pub(super) fn collect<'a>(t: &'a Timestamp, out: &mut Vec<Leaf<'a>>) {
    for item in &t.items {
        match item {
            Item::Attestation(a) => out.push(Leaf {
                msg: &t.msg,
                attestation: a,
            }),
            Item::Op(_, next) => collect(next, out),
        }
    }
}

fn has_bitcoin(t: &Timestamp) -> bool {
    t.items.iter().any(|item| match item {
        Item::Attestation(Attestation::Bitcoin { .. }) => true,
        Item::Attestation(_) => false,
        Item::Op(_, next) => has_bitcoin(next),
    })
}

fn collect_pending_to_upgrade(t: &Timestamp, out: &mut Vec<(Vec<u8>, String)>) {
    let already_complete_here = has_bitcoin(t);
    for item in &t.items {
        match item {
            Item::Attestation(Attestation::Pending { uri }) if !already_complete_here => {
                let pair = (t.msg.clone(), uri.clone());
                if !out.contains(&pair) {
                    out.push(pair);
                }
            }
            Item::Attestation(_) => {}
            Item::Op(_, next) => collect_pending_to_upgrade(next, out),
        }
    }
}

fn apply_upgrade(
    t: &mut Timestamp,
    commitment: &[u8],
    pending_uri: &str,
    upgraded: &Timestamp,
) -> Result<bool> {
    let mut changed = false;
    for item in &mut t.items {
        if let Item::Op(_, next) = item
            && apply_upgrade(next, commitment, pending_uri, upgraded)?
        {
            changed = true;
        }
    }
    if t.msg == commitment {
        let before = t.items.len();
        t.items.retain(|i| {
            !matches!(
                i,
                Item::Attestation(Attestation::Pending { uri }) if uri == pending_uri
            )
        });
        if t.items.len() != before {
            t.merge(upgraded.clone())?;
            changed = true;
        }
    }
    Ok(changed)
}

fn put_varuint(out: &mut Vec<u8>, mut n: u64) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn put_varbytes(out: &mut Vec<u8>, b: &[u8]) {
    put_varuint(out, b.len() as u64);
    out.extend_from_slice(b);
}

pub(super) fn write_timestamp(out: &mut Vec<u8>, t: &Timestamp) {
    let last = t.items.len().saturating_sub(1);
    for (i, item) in t.items.iter().enumerate() {
        if i < last {
            out.push(0xff);
        }
        match item {
            Item::Attestation(a) => {
                out.push(0x00);
                match a {
                    Attestation::Bitcoin { height } => {
                        out.extend_from_slice(&BITCOIN_TAG);
                        let mut p = Vec::new();
                        put_varuint(&mut p, u64::from(*height));
                        put_varbytes(out, &p);
                    }
                    Attestation::Pending { uri } => {
                        out.extend_from_slice(&PENDING_TAG);
                        let mut p = Vec::new();
                        put_varbytes(&mut p, uri.as_bytes());
                        put_varbytes(out, &p);
                    }
                    Attestation::Unknown { tag, payload } => {
                        out.extend_from_slice(tag);
                        put_varbytes(out, payload);
                    }
                }
            }
            Item::Op(op, next) => {
                out.push(op.tag());
                if let Op::Append(b) | Op::Prepend(b) = op {
                    put_varbytes(out, b);
                }
                write_timestamp(out, next);
            }
        }
    }
}
