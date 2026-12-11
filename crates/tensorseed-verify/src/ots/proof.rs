// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! The `.ots` binary format: parse, execute, and serialize.

// sha1 0.11 builds on digest 0.11, while sha2 0.10 and ripemd 0.1 still use
// digest 0.10, so each hasher needs its own `Digest` trait in scope.
use sha1::Digest as Sha1Digest;
use sha2::Digest as _;

/// Magic bytes every detached proof starts with.
pub const MAGIC: &[u8; 31] = b"\x00OpenTimestamps\x00\x00Proof\x00\xbf\x89\xe2\xe8\x84\xe8\x92\x94";
/// Tag of a Bitcoin block header attestation.
pub const BITCOIN_TAG: [u8; 8] = [0x05, 0x88, 0x96, 0x0d, 0x73, 0xd7, 0x19, 0x01];
/// Tag of a pending (calendar) attestation.
pub const PENDING_TAG: [u8; 8] = [0x83, 0xdf, 0xe3, 0x0d, 0x2e, 0xf9, 0x0c, 0x8e];

/// Largest proof file accepted.
pub const MAX_PROOF_BYTES: usize = 64 * 1024;
/// Largest append or prepend operand (the reference limit).
pub const MAX_OPERAND_BYTES: usize = 4096;
/// Largest message an operation may take or produce (the reference limit).
pub const MAX_MSG_BYTES: usize = 4096;
/// Largest attestation payload.
pub const MAX_PAYLOAD_BYTES: usize = 8192;
/// Longest pending attestation URL.
pub const MAX_URI_BYTES: usize = 1000;
/// Deepest nesting of operations.
pub const MAX_DEPTH: usize = 256;
/// Most nodes (operations plus attestations) in one proof.
pub const MAX_NODES: usize = 4096;
/// Most items under one node.
pub const MAX_FORKS: usize = 64;

pub(super) const VERSION: u64 = 1;
pub(super) const FILE_HASH_SHA256: u8 = 0x08;
const MAX_VARUINT_BYTES: usize = 5;

/// Why a proof was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OtsError {
    /// Not an OpenTimestamps proof.
    #[error("not an OpenTimestamps proof (bad magic)")]
    Magic,
    /// A major version other than 1.
    #[error("unsupported proof version {0}")]
    Version(u64),
    /// The stamped file was hashed with something other than SHA-256.
    #[error("unsupported file hash tag 0x{0:02x} (only SHA-256 proofs are verified)")]
    FileHash(u8),
    /// The data ended early.
    #[error("proof is truncated")]
    Truncated,
    /// Bytes after the end of the proof.
    #[error("trailing bytes after the proof")]
    Trailing,
    /// A variable length integer was too long or too large.
    #[error("variable length integer is too long")]
    Varuint,
    /// A length or size limit was exceeded.
    #[error("{what} is too long ({len} bytes, at most {max})")]
    TooLong {
        /// What was too long.
        what: &'static str,
        /// The length found or claimed.
        len: u64,
        /// The limit.
        max: usize,
    },
    /// Nesting deeper than [`MAX_DEPTH`].
    #[error("proof is nested too deeply")]
    TooDeep,
    /// More than [`MAX_NODES`] nodes.
    #[error("proof has too many nodes")]
    TooManyNodes,
    /// More than [`MAX_FORKS`] items under one node.
    #[error("proof has too many branches at one node")]
    TooManyForks,
    /// The same operation or attestation twice under one node.
    #[error("repeated operation or attestation in one node")]
    Repeated,
    /// An unknown operation tag.
    #[error("unknown operation tag 0x{0:02x}")]
    UnknownOp(u8),
    /// A pending attestation URL with a character outside the allowed set.
    #[error("pending attestation URL has a disallowed character")]
    Uri,
    /// Anything else that is not well formed.
    #[error("malformed proof: {0}")]
    Malformed(&'static str),
}

type Result<T> = std::result::Result<T, OtsError>;

/// An operation on a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// SHA-1.
    Sha1,
    /// RIPEMD-160.
    Ripemd160,
    /// SHA-256.
    Sha256,
    /// Keccak-256.
    Keccak256,
    /// Reverse the bytes.
    Reverse,
    /// Lowercase hex of the bytes.
    Hexlify,
    /// Append bytes.
    Append(Vec<u8>),
    /// Prepend bytes.
    Prepend(Vec<u8>),
}

impl Op {
    pub(super) fn tag(&self) -> u8 {
        match self {
            Self::Sha1 => 0x02,
            Self::Ripemd160 => 0x03,
            Self::Sha256 => 0x08,
            Self::Keccak256 => 0x67,
            Self::Reverse => 0xf2,
            Self::Hexlify => 0xf3,
            Self::Append(_) => 0xf0,
            Self::Prepend(_) => 0xf1,
        }
    }

    /// Apply the operation.
    ///
    /// # Errors
    ///
    /// [`OtsError::TooLong`] when the input or the result exceeds
    /// [`MAX_MSG_BYTES`].
    pub fn apply(&self, msg: &[u8]) -> Result<Vec<u8>> {
        if msg.len() > MAX_MSG_BYTES {
            return Err(too_long("message", msg.len(), MAX_MSG_BYTES));
        }
        let out = match self {
            Self::Sha1 => <sha1::Sha1 as Sha1Digest>::digest(msg).to_vec(),
            Self::Ripemd160 => ripemd::Ripemd160::digest(msg).to_vec(),
            Self::Sha256 => sha2::Sha256::digest(msg).to_vec(),
            Self::Keccak256 => sha3::Keccak256::digest(msg).to_vec(),
            Self::Reverse => msg.iter().rev().copied().collect(),
            Self::Hexlify => hex::encode(msg).into_bytes(),
            Self::Append(a) => [msg, a].concat(),
            Self::Prepend(p) => [p.as_slice(), msg].concat(),
        };
        if out.len() > MAX_MSG_BYTES {
            return Err(too_long("message", out.len(), MAX_MSG_BYTES));
        }
        Ok(out)
    }
}

/// A claim about the message at a leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attestation {
    /// The message equals the Merkle root of the block at this height.
    Bitcoin {
        /// Block height.
        height: u32,
    },
    /// A calendar will serve the rest of the proof.
    Pending {
        /// Calendar URL (restricted character set).
        uri: String,
    },
    /// Any other tag: kept and written back unchanged, never trusted.
    Unknown {
        /// The 8 byte tag.
        tag: [u8; 8],
        /// The raw payload.
        payload: Vec<u8>,
    },
}

/// One item under a node, in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// An attestation ending this branch.
    Attestation(Attestation),
    /// An operation and the subtree that continues from its result.
    Op(Op, Timestamp),
}

/// A node: a message and what follows from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timestamp {
    /// The message at this node.
    pub msg: Vec<u8>,
    /// Items in file order (at least one).
    pub items: Vec<Item>,
}

/// A detached proof: the stamped file's SHA-256 and the tree from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetachedProof {
    /// SHA-256 of the stamped file.
    pub file_digest: [u8; 32],
    /// The tree, rooted at `file_digest`.
    pub timestamp: Timestamp,
}

/// An attestation and the message it is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf<'a> {
    /// Message at the leaf.
    pub msg: &'a [u8],
    /// The attestation.
    pub attestation: &'a Attestation,
}

fn too_long(what: &'static str, len: usize, max: usize) -> OtsError {
    OtsError::TooLong {
        what,
        len: len as u64,
        max,
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    nodes: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8> {
        let b = *self.buf.get(self.pos).ok_or(OtsError::Truncated)?;
        self.pos += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(OtsError::Truncated)?;
        let s = self.buf.get(self.pos..end).ok_or(OtsError::Truncated)?;
        self.pos = end;
        Ok(s)
    }

    fn varuint(&mut self) -> Result<u64> {
        let mut v: u64 = 0;
        for i in 0..MAX_VARUINT_BYTES {
            let b = self.byte()?;
            v |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                if v > u64::from(u32::MAX) {
                    return Err(OtsError::Varuint);
                }
                return Ok(v);
            }
        }
        Err(OtsError::Varuint)
    }

    /// A length prefixed byte string, length checked before anything is read.
    fn varbytes(&mut self, what: &'static str, min: usize, max: usize) -> Result<&'a [u8]> {
        let n = self.varuint()?;
        if n > max as u64 {
            return Err(OtsError::TooLong { what, len: n, max });
        }
        let n = usize::try_from(n).map_err(|_| OtsError::Varuint)?;
        if n < min {
            return Err(OtsError::Malformed("empty operand"));
        }
        self.take(n)
    }

    fn count_node(&mut self) -> Result<()> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(OtsError::TooManyNodes);
        }
        Ok(())
    }

    fn timestamp(&mut self, msg: Vec<u8>, depth: usize) -> Result<Timestamp> {
        if depth > MAX_DEPTH {
            return Err(OtsError::TooDeep);
        }
        let mut items: Vec<Item> = Vec::new();
        loop {
            let tag = self.byte()?;
            let (tag, more) = if tag == 0xff {
                (self.byte()?, true)
            } else {
                (tag, false)
            };
            if items.len() >= MAX_FORKS {
                return Err(OtsError::TooManyForks);
            }
            self.count_node()?;
            let item = if tag == 0x00 {
                Item::Attestation(self.attestation()?)
            } else {
                let op = self.op(tag)?;
                let next = op.apply(&msg)?;
                Item::Op(op, self.timestamp(next, depth + 1)?)
            };
            if items.iter().any(|i| same_key(i, &item)) {
                return Err(OtsError::Repeated);
            }
            items.push(item);
            if !more {
                return Ok(Timestamp { msg, items });
            }
        }
    }

    fn op(&mut self, tag: u8) -> Result<Op> {
        Ok(match tag {
            0x02 => Op::Sha1,
            0x03 => Op::Ripemd160,
            0x08 => Op::Sha256,
            0x67 => Op::Keccak256,
            0xf2 => Op::Reverse,
            0xf3 => Op::Hexlify,
            0xf0 => Op::Append(self.varbytes("operand", 1, MAX_OPERAND_BYTES)?.to_vec()),
            0xf1 => Op::Prepend(self.varbytes("operand", 1, MAX_OPERAND_BYTES)?.to_vec()),
            t => return Err(OtsError::UnknownOp(t)),
        })
    }

    fn attestation(&mut self) -> Result<Attestation> {
        let tag: [u8; 8] = self.take(8)?.try_into().map_err(|_| OtsError::Truncated)?;
        let payload = self.varbytes("attestation payload", 0, MAX_PAYLOAD_BYTES)?;
        let mut inner = Reader {
            buf: payload,
            pos: 0,
            nodes: 0,
        };
        let att = if tag == BITCOIN_TAG {
            let h = inner
                .varuint()
                .map_err(|_| OtsError::Malformed("Bitcoin height"))?;
            Attestation::Bitcoin {
                height: u32::try_from(h).map_err(|_| OtsError::Varuint)?,
            }
        } else if tag == PENDING_TAG {
            let raw = inner.varbytes("pending URL", 0, MAX_URI_BYTES)?;
            if !raw
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/' | b':'))
            {
                return Err(OtsError::Uri);
            }
            Attestation::Pending {
                uri: String::from_utf8(raw.to_vec()).map_err(|_| OtsError::Uri)?,
            }
        } else {
            return Ok(Attestation::Unknown {
                tag,
                payload: payload.to_vec(),
            });
        };
        if inner.pos != payload.len() {
            return Err(OtsError::Malformed(
                "attestation payload length does not match its contents",
            ));
        }
        Ok(att)
    }
}

/// Items that may not appear twice under one node: the same operation (and
/// operand), or the same attestation.
fn same_key(a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Op(x, _), Item::Op(y, _)) => x == y,
        (Item::Attestation(x), Item::Attestation(y)) => x == y,
        _ => false,
    }
}

impl Timestamp {
    /// Parse a serialized timestamp subtree (the body a calendar returns from
    /// `POST /digest` or `GET /timestamp/<hex>`), rooted at `msg`.
    ///
    /// # Errors
    ///
    /// An [`OtsError`] if `msg` or `bytes` exceeds the parser limits, the
    /// subtree is malformed, or trailing bytes follow it.
    pub fn parse_subtree(msg: &[u8], bytes: &[u8]) -> Result<Self> {
        if msg.is_empty() {
            return Err(OtsError::Malformed("empty message"));
        }
        if msg.len() > MAX_MSG_BYTES {
            return Err(too_long("message", msg.len(), MAX_MSG_BYTES));
        }
        if bytes.len() > MAX_PROOF_BYTES {
            return Err(too_long("proof", bytes.len(), MAX_PROOF_BYTES));
        }
        let mut r = Reader {
            buf: bytes,
            pos: 0,
            nodes: 0,
        };
        let ts = r.timestamp(msg.to_vec(), 0)?;
        if r.pos != bytes.len() {
            return Err(OtsError::Trailing);
        }
        Ok(ts)
    }

    /// Serialize this timestamp subtree (without the detached file header).
    pub fn to_subtree_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        super::tree::write_timestamp(&mut out, self);
        out
    }

    /// Every attestation under this node, depth first, in file order.
    pub fn leaves(&self) -> Vec<Leaf<'_>> {
        let mut out = Vec::new();
        super::tree::collect(self, &mut out);
        out
    }

    /// Merge another timestamp subtree rooted at the same message into `self`.
    ///
    /// Duplicate attestations are skipped and identical operations are merged
    /// recursively so the result never violates the no-repeated-item rule.
    ///
    /// # Errors
    ///
    /// [`OtsError::Malformed`] if the messages differ, or the node, fork, or
    /// depth limits would be exceeded.
    pub fn merge(&mut self, other: Self) -> Result<()> {
        if self.msg != other.msg {
            return Err(OtsError::Malformed(
                "cannot merge timestamps for different messages",
            ));
        }
        let mut candidate = self.clone();
        candidate.merge_unchecked(other)?;
        candidate.validate_bounds()?;
        *self = candidate;
        Ok(())
    }

    fn merge_unchecked(&mut self, other: Self) -> Result<()> {
        for item in other.items {
            match item {
                Item::Attestation(att) => {
                    let exists = self
                        .items
                        .iter()
                        .any(|i| matches!(i, Item::Attestation(a) if a == &att));
                    if !exists {
                        if self.items.len() >= MAX_FORKS {
                            return Err(OtsError::TooManyForks);
                        }
                        self.items.push(Item::Attestation(att));
                    }
                }
                Item::Op(op, sub) => {
                    if let Some(Item::Op(_, existing)) = self
                        .items
                        .iter_mut()
                        .find(|i| matches!(i, Item::Op(o, _) if o == &op))
                    {
                        existing.merge_unchecked(sub)?;
                    } else {
                        if self.items.len() >= MAX_FORKS {
                            return Err(OtsError::TooManyForks);
                        }
                        self.items.push(Item::Op(op, sub));
                    }
                }
            }
        }
        Ok(())
    }

    fn validate_bounds(&self) -> Result<()> {
        fn walk(t: &Timestamp, depth: usize, nodes: &mut usize) -> Result<()> {
            if depth > MAX_DEPTH {
                return Err(OtsError::TooDeep);
            }
            if t.items.is_empty() {
                return Err(OtsError::Malformed("timestamp node has no items"));
            }
            if t.items.len() > MAX_FORKS {
                return Err(OtsError::TooManyForks);
            }
            for item in &t.items {
                *nodes += 1;
                if *nodes > MAX_NODES {
                    return Err(OtsError::TooManyNodes);
                }
                if let Item::Op(_, next) = item {
                    walk(next, depth + 1, nodes)?;
                }
            }
            Ok(())
        }
        let mut nodes = 0usize;
        walk(self, 0, &mut nodes)
    }
}

impl DetachedProof {
    /// Parse a `.ots` file.
    ///
    /// # Errors
    ///
    /// An [`OtsError`] for anything that is not a well formed SHA-256
    /// detached proof within the limits in this module.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_PROOF_BYTES {
            return Err(too_long("proof", bytes.len(), MAX_PROOF_BYTES));
        }
        let mut r = Reader {
            buf: bytes,
            pos: 0,
            nodes: 0,
        };
        if r.take(MAGIC.len()).map_err(|_| OtsError::Magic)? != MAGIC {
            return Err(OtsError::Magic);
        }
        let version = r.varuint()?;
        if version != VERSION {
            return Err(OtsError::Version(version));
        }
        let hash = r.byte()?;
        if hash != FILE_HASH_SHA256 {
            return Err(OtsError::FileHash(hash));
        }
        let file_digest: [u8; 32] = r.take(32)?.try_into().map_err(|_| OtsError::Truncated)?;
        let timestamp = r.timestamp(file_digest.to_vec(), 0)?;
        if r.pos != bytes.len() {
            return Err(OtsError::Trailing);
        }
        Ok(Self {
            file_digest,
            timestamp,
        })
    }
}
