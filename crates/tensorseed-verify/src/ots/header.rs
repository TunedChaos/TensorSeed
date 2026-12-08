// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Bitcoin block headers: parsing, proof of work, the difficulty floor, and
//! links between headers (docs/plans/0.4.4.md, section 5.2).
//!
//! A header is 80 bytes. Its hash is the double SHA-256 of those bytes; it
//! must be at or below the target its `bits` field expands to. On its own
//! that proves nothing, because a forger could pick an easy `bits`. So
//! `bits` must also match the embedded table ([`super::bits`]) for its
//! difficulty period, or, for a period after the table, be easier than the
//! last entry by at most the protocol limit (4 times per period) for at most
//! [`MAX_EXTENSION_PERIODS`] periods.

use sha2::Digest as _;

use super::bits::{PERIOD, PERIOD_BITS};

/// Periods after the embedded table that are still checked (about six
/// weeks); later heights are inconclusive until the table is refreshed.
pub const MAX_EXTENSION_PERIODS: u32 = 3;

/// `bits` of the easiest target Bitcoin allows (the proof of work limit).
pub const POW_LIMIT_BITS: u32 = 0x1d00_ffff;

/// Why a header was refused, or could not be judged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HeaderError {
    /// Not 80 bytes, or not hex.
    #[error("a block header must be 80 bytes")]
    Length,
    /// `bits` does not expand to a valid target.
    #[error("invalid bits 0x{0:08x}")]
    Bits(u32),
    /// The hash is above the target.
    #[error("header hash is above its target (no proof of work)")]
    ProofOfWork,
    /// `bits` differs from the table for a period it covers.
    #[error("bits 0x{found:08x} differ from 0x{expected:08x} for this difficulty period")]
    FloorMismatch {
        /// `bits` in the header.
        found: u32,
        /// `bits` in the table.
        expected: u32,
    },
    /// `bits` is easier than the floor allows after the table.
    #[error("bits 0x{0:08x} are easier than the difficulty floor allows")]
    TooEasy(u32),
    /// The height is too far past the embedded table to judge.
    #[error(
        "height {height} is {periods} difficulty periods past the embedded table; update Tensorseed or use your own node"
    )]
    StaleTable {
        /// The height asked about.
        height: u32,
        /// Periods past the table.
        periods: u32,
    },
    /// A header's `prev_hash` does not match the hash of the preceding block.
    #[error("block header at height {height} does not link to the previous block")]
    BrokenLink {
        /// Height of the header whose `prev_hash` mismatched.
        height: u32,
    },
}

impl HeaderError {
    /// True when the header could not be judged (as opposed to being wrong).
    pub fn is_inconclusive(&self) -> bool {
        matches!(self, Self::StaleTable { .. })
    }
}

/// An 80 byte Bitcoin block header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockHeader([u8; 80]);

impl serde::Serialize for BlockHeader {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex::encode(self.0))
    }
}

impl<'de> serde::Deserialize<'de> for BlockHeader {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::from_hex(&s).map_err(serde::de::Error::custom)
    }
}

impl BlockHeader {
    /// From raw bytes.
    ///
    /// # Errors
    ///
    /// [`HeaderError::Length`] unless `b` is exactly 80 bytes.
    pub fn from_bytes(b: &[u8]) -> Result<Self, HeaderError> {
        Ok(Self(b.try_into().map_err(|_| HeaderError::Length)?))
    }

    /// From 160 hex characters.
    ///
    /// # Errors
    ///
    /// [`HeaderError::Length`] for anything else.
    pub fn from_hex(s: &str) -> Result<Self, HeaderError> {
        let s = s.trim();
        if s.len() != 160 {
            return Err(HeaderError::Length);
        }
        Self::from_bytes(&hex::decode(s).map_err(|_| HeaderError::Length)?)
    }

    /// The raw bytes.
    pub fn as_bytes(&self) -> &[u8; 80] {
        &self.0
    }

    /// Double SHA-256 of the header, in the byte order it is hashed (the
    /// order `prev_hash` uses).
    pub fn hash(&self) -> [u8; 32] {
        sha2::Sha256::digest(sha2::Sha256::digest(self.0)).into()
    }

    /// The block hash as explorers show it (byte reversed hex).
    pub fn hash_hex(&self) -> String {
        let mut h = self.hash();
        h.reverse();
        hex::encode(h)
    }

    /// Hash of the previous block (header byte order).
    pub fn prev_hash(&self) -> [u8; 32] {
        self.0[4..36].try_into().unwrap_or([0; 32])
    }

    /// The Merkle root field (bytes 36 to 67, as stored).
    pub fn merkle_root(&self) -> [u8; 32] {
        self.0[36..68].try_into().unwrap_or([0; 32])
    }

    /// The header's timestamp (Unix seconds; Bitcoin keeps it within about
    /// two hours of real time).
    pub fn time(&self) -> u32 {
        u32::from_le_bytes(self.0[68..72].try_into().unwrap_or([0; 4]))
    }

    /// The compact target.
    pub fn bits(&self) -> u32 {
        u32::from_le_bytes(self.0[72..76].try_into().unwrap_or([0; 4]))
    }

    /// Check the hash against the header's own target.
    ///
    /// # Errors
    ///
    /// [`HeaderError::Bits`] or [`HeaderError::ProofOfWork`].
    pub fn check_pow(&self) -> Result<(), HeaderError> {
        let target = target_from_bits(self.bits()).ok_or(HeaderError::Bits(self.bits()))?;
        let mut h = self.hash();
        h.reverse(); // big endian for comparison
        if h > target {
            return Err(HeaderError::ProofOfWork);
        }
        Ok(())
    }

    /// Proof of work plus the difficulty floor for `height`.
    ///
    /// # Errors
    ///
    /// Any [`HeaderError`]; [`HeaderError::is_inconclusive`] tells a stale
    /// table apart from a bad header.
    pub fn check(&self, height: u32) -> Result<FloorStatus, HeaderError> {
        self.check_pow()?;
        check_floor(height, self.bits())
    }
}

/// How a header met the floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorStatus {
    /// Its period is in the table and `bits` matches exactly.
    InTable,
    /// Its period is this many periods after the table, within the limit.
    Extended(u32),
}

/// Expand compact `bits` into a 256 bit big endian target. `None` for a
/// negative, zero, overflowing, or easier than the proof of work limit
/// target.
pub fn target_from_bits(bits: u32) -> Option<[u8; 32]> {
    let exp = (bits >> 24) as usize;
    let mant = bits & 0x007f_ffff;
    if bits & 0x0080_0000 != 0 || mant == 0 || !(3..=32).contains(&exp) {
        return None;
    }
    let mut t = [0u8; 32];
    let m = mant.to_be_bytes(); // [0, a, b, c]
    for (i, byte) in m[1..].iter().enumerate() {
        let pos = 32 - exp + i;
        if pos >= 32 {
            if *byte != 0 {
                return None;
            }
            continue;
        }
        t[pos] = *byte;
    }
    let limit = pow_limit();
    if t > limit { None } else { Some(t) }
}

fn pow_limit() -> [u8; 32] {
    let mut t = [0u8; 32];
    t[4] = 0xff;
    t[5] = 0xff;
    t
}

/// Shift a big endian 256 bit number left by `n` bits, saturating at all
/// ones on overflow.
fn shl_saturating(v: [u8; 32], n: u32) -> [u8; 32] {
    let mut out = v;
    for _ in 0..n {
        if out[0] & 0x80 != 0 {
            return [0xff; 32];
        }
        let mut carry = 0u8;
        for b in out.iter_mut().rev() {
            let next = *b >> 7;
            *b = (*b << 1) | carry;
            carry = next;
        }
    }
    out
}

/// The difficulty floor for `height`.
///
/// # Errors
///
/// [`HeaderError::FloorMismatch`] inside the table, [`HeaderError::TooEasy`]
/// after it, [`HeaderError::StaleTable`] too far after it, and
/// [`HeaderError::Bits`] for an invalid `bits`.
pub fn check_floor(height: u32, bits: u32) -> Result<FloorStatus, HeaderError> {
    let period = height / PERIOD;
    let len = u32::try_from(PERIOD_BITS.len()).unwrap_or(u32::MAX);
    if period < len {
        let expected = PERIOD_BITS[period as usize];
        if bits != expected {
            return Err(HeaderError::FloorMismatch {
                found: bits,
                expected,
            });
        }
        return Ok(FloorStatus::InTable);
    }
    let past = period - (len - 1);
    if past > MAX_EXTENSION_PERIODS {
        return Err(HeaderError::StaleTable {
            height,
            periods: past,
        });
    }
    let last = PERIOD_BITS[PERIOD_BITS.len() - 1];
    let floor = shl_saturating(
        target_from_bits(last).ok_or(HeaderError::Bits(last))?,
        2 * past,
    );
    let t = target_from_bits(bits).ok_or(HeaderError::Bits(bits))?;
    if t > floor {
        return Err(HeaderError::TooEasy(bits));
    }
    Ok(FloorStatus::Extended(past))
}

/// The last height the table covers exactly.
pub fn table_last_height() -> u32 {
    let len = u32::try_from(PERIOD_BITS.len()).unwrap_or(u32::MAX);
    len * PERIOD - 1
}

/// Verify a consecutive sequence of headers starting at `start_height`:
/// proof of work, difficulty floor, and `prev_hash` linkage.
///
/// Returns the furthest [`FloorStatus`] observed across the chain.
///
/// # Errors
///
/// [`HeaderError::Length`] if `headers` is empty or the height overflows,
/// [`HeaderError::BrokenLink`] if a header does not link to the preceding one,
/// or any error from [`BlockHeader::check`].
pub fn check_chain(start_height: u32, headers: &[BlockHeader]) -> Result<FloorStatus, HeaderError> {
    if headers.is_empty() {
        return Err(HeaderError::Length);
    }
    let mut worst = FloorStatus::InTable;
    for (idx, hdr) in headers.iter().enumerate() {
        let offset = u32::try_from(idx).map_err(|_| HeaderError::Length)?;
        let h = start_height
            .checked_add(offset)
            .ok_or(HeaderError::Length)?;
        let st = hdr.check(h)?;
        worst = match (worst, st) {
            (FloorStatus::Extended(a), FloorStatus::Extended(b)) => FloorStatus::Extended(a.max(b)),
            (FloorStatus::Extended(a), FloorStatus::InTable)
            | (FloorStatus::InTable, FloorStatus::Extended(a)) => FloorStatus::Extended(a),
            (FloorStatus::InTable, FloorStatus::InTable) => FloorStatus::InTable,
        };
        if idx > 0 && hdr.prev_hash() != headers[idx - 1].hash() {
            return Err(HeaderError::BrokenLink { height: h });
        }
    }
    Ok(worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genesis_bits_expand_to_the_limit() {
        assert_eq!(target_from_bits(POW_LIMIT_BITS), Some(pow_limit()));
        assert_eq!(target_from_bits(0x1d01_0000), None); // easier than the limit
        assert_eq!(target_from_bits(0x0480_0001), None); // negative
        assert_eq!(target_from_bits(0x1d00_0000), None); // zero
    }

    #[test]
    fn floor_inside_and_after_the_table() {
        let last_period = u32::try_from(PERIOD_BITS.len()).unwrap() - 1;
        let last = *PERIOD_BITS.last().unwrap();
        let h_last = last_period * PERIOD + 5;
        assert_eq!(check_floor(h_last, last), Ok(FloorStatus::InTable));
        assert!(matches!(
            check_floor(h_last, last - 1),
            Err(HeaderError::FloorMismatch { .. })
        ));

        // One period after: the same bits pass, 4 times easier passes, 8 times easier fails.
        let h1 = (last_period + 1) * PERIOD;
        assert_eq!(check_floor(h1, last), Ok(FloorStatus::Extended(1)));
        let t = target_from_bits(last).unwrap();
        let four = shl_saturating(t, 2);
        let eight = shl_saturating(t, 3);
        assert_eq!(check_floor(h1, compact(four)), Ok(FloorStatus::Extended(1)));
        assert_eq!(
            check_floor(h1, compact(eight)),
            Err(HeaderError::TooEasy(compact(eight)))
        );

        // Four periods after: stale, inconclusive.
        let h4 = (last_period + 4) * PERIOD;
        let e = check_floor(h4, last).unwrap_err();
        assert!(e.is_inconclusive());
    }

    /// Compact form of a target (test helper; exact for the shifts used).
    fn compact(t: [u8; 32]) -> u32 {
        let first = t.iter().position(|b| *b != 0).unwrap();
        let mut exp = 32 - first;
        let mut mant = [0u8; 4];
        for i in 0..3 {
            mant[1 + i] = *t.get(first + i).unwrap_or(&0);
        }
        let mut m = u32::from_be_bytes(mant);
        if m & 0x0080_0000 != 0 {
            m >>= 8;
            exp += 1;
        }
        (u32::try_from(exp).unwrap() << 24) | m
    }

    #[test]
    fn shl_saturates() {
        let mut v = [0u8; 32];
        v[0] = 0x40;
        assert_eq!(shl_saturating(v, 2), [0xff; 32]);
    }

    #[test]
    fn fixture_chains_and_serde_round_trip() {
        let raw = include_str!("../../tests/fixtures/ots/headers.json");
        let map: std::collections::BTreeMap<u32, BlockHeader> = serde_json::from_str(raw).unwrap();
        for start in [100_000u32, 978_000u32] {
            let chain: Vec<BlockHeader> = (start..start + 6).map(|h| map[&h]).collect();
            assert_eq!(check_chain(start, &chain), Ok(FloorStatus::InTable));
            let json = serde_json::to_string(&chain[0]).unwrap();
            let back: BlockHeader = serde_json::from_str(&json).unwrap();
            assert_eq!(back, chain[0]);
        }

        // Flipping prev_hash in block 100002 breaks the link (or PoW first; test
        // BrokenLink directly by replacing chain[2] with chain[0], which has
        // valid PoW and floor for the same period but wrong prev_hash).
        let mut broken: Vec<BlockHeader> = (100_000..100_006).map(|h| map[&h]).collect();
        broken[2] = broken[0];
        assert_eq!(
            check_chain(100_000, &broken),
            Err(HeaderError::BrokenLink { height: 100_002 })
        );

        // Altering a nonce byte breaks PoW.
        let mut bad_pow = *map[&100_000].as_bytes();
        bad_pow[79] ^= 1;
        let bad = BlockHeader::from_bytes(&bad_pow).unwrap();
        assert_eq!(bad.check_pow(), Err(HeaderError::ProofOfWork));
    }
}
