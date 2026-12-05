// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! An unsigned Solana transaction from a plan's instructions.
//!
//! Given a recent blockhash the owner fetched, this compiles the plan's
//! instructions into one legacy transaction message and an unsigned
//! transaction (every signature slot zero) for a wallet or tool to sign.
//! It signs nothing, sends nothing, and holds no key.
//!
//! The layout is the one every Solana client writes: the message header,
//! the account keys (fee payer first, then writable signers, read-only
//! signers, writable non-signers, read-only non-signers, each in order of
//! first use), the blockhash, and the instructions as indexes into the
//! keys; a transaction is the signature count, one 64 byte slot per
//! signer, then the message.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;

use crate::{AccountMeta, Instruction, UnsignedTransaction};

/// The largest serialized transaction a node accepts.
pub const MAX_TRANSACTION_BYTES: usize = 1232;

/// Why a transaction could not be built.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct TxError(String);

fn bad(m: impl Into<String>) -> TxError {
    TxError(m.into())
}

/// Parse a recent blockhash: 32 bytes as base58, the way every node and
/// the Solana CLI print it.
///
/// # Errors
///
/// Text that is not base58, not 32 bytes long, or all zero bytes.
pub fn parse_blockhash(s: &str) -> Result<[u8; 32], TxError> {
    let t = s.trim();
    if t.len() < 32 || t.len() > 44 {
        return Err(bad(
            "a blockhash is 32 to 44 base58 characters, as printed by a node's getLatestBlockhash",
        ));
    }
    let v = bs58::decode(t)
        .into_vec()
        .map_err(|_| bad("the blockhash is not base58"))?;
    let h: [u8; 32] = v
        .try_into()
        .map_err(|_| bad("the blockhash does not decode to 32 bytes"))?;
    if h == [0; 32] {
        return Err(bad("the blockhash is all zero, which no node ever issues"));
    }
    Ok(h)
}

fn key(s: &str) -> Result<[u8; 32], TxError> {
    let v = bs58::decode(s)
        .into_vec()
        .map_err(|_| bad(format!("{s} is not a base58 address")))?;
    v.try_into()
        .map_err(|_| bad(format!("{s} is not a 32 byte address")))
}

/// Append a Solana compact-u16 (1 to 3 bytes, 7 bits at a time).
fn compact_u16(out: &mut Vec<u8>, n: usize) -> Result<(), TxError> {
    let mut n = u16::try_from(n).map_err(|_| bad("a count is too large for a transaction"))?;
    loop {
        let low = u8::try_from(n & 0x7f).unwrap_or(0);
        n >>= 7;
        if n == 0 {
            out.push(low);
            return Ok(());
        }
        out.push(low | 0x80);
    }
}

#[derive(Clone, Copy)]
struct Entry {
    key: [u8; 32],
    signer: bool,
    writable: bool,
}

fn merge(entries: &mut Vec<Entry>, key: [u8; 32], signer: bool, writable: bool) {
    if let Some(e) = entries.iter_mut().find(|e| e.key == key) {
        e.signer |= signer;
        e.writable |= writable;
    } else {
        entries.push(Entry {
            key,
            signer,
            writable,
        });
    }
}

fn metas(i: &Instruction) -> impl Iterator<Item = &AccountMeta> {
    i.accounts.iter()
}

/// Compile `instructions` into an unsigned legacy transaction.
///
/// `fee_payer` pays and signs first. Every account an instruction marks as
/// a signer is a signer of the transaction.
///
/// # Errors
///
/// A bad address or blockhash, an instruction data field that is not
/// base64, more than 64 accounts or 255 keys, or a transaction over the
/// size a node accepts.
pub fn build_unsigned(
    fee_payer: &str,
    blockhash: &str,
    instructions: &[Instruction],
) -> Result<UnsignedTransaction, TxError> {
    let blockhash_bytes = parse_blockhash(blockhash)?;
    let payer = key(fee_payer)?;
    if instructions.is_empty() {
        return Err(bad("there are no instructions to put in a transaction"));
    }

    // The fee payer is a writable signer. Then, for each instruction, its
    // program (read-only, not a signer) and its accounts, in order of first
    // use.
    let mut entries = Vec::new();
    merge(&mut entries, payer, true, true);
    for i in instructions {
        merge(&mut entries, key(&i.program_id)?, false, false);
        for m in metas(i) {
            merge(&mut entries, key(&m.pubkey)?, m.signer, m.writable);
        }
    }
    let class = |e: &Entry| match (e.signer, e.writable) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    };
    // A stable sort keeps first use order inside each class, and the fee
    // payer (a writable signer, first in `entries`) stays first.
    entries.sort_by_key(class);
    if entries.len() > 255 {
        return Err(bad("a transaction cannot name more than 255 accounts"));
    }
    let signers: Vec<&Entry> = entries.iter().filter(|e| e.signer).collect();
    let n_signers = u8::try_from(signers.len()).map_err(|_| bad("too many signers"))?;
    let n_ro_signed = u8::try_from(signers.iter().filter(|e| !e.writable).count())
        .map_err(|_| bad("too many signers"))?;
    let n_ro_unsigned = u8::try_from(entries.iter().filter(|e| !e.signer && !e.writable).count())
        .map_err(|_| bad("too many accounts"))?;

    let index_of = |k: &[u8; 32]| -> Result<u8, TxError> {
        let p = entries
            .iter()
            .position(|e| &e.key == k)
            .ok_or_else(|| bad("an account is missing from the key list"))?;
        u8::try_from(p).map_err(|_| bad("too many accounts"))
    };

    let mut msg = vec![n_signers, n_ro_signed, n_ro_unsigned];
    compact_u16(&mut msg, entries.len())?;
    for e in &entries {
        msg.extend_from_slice(&e.key);
    }
    msg.extend_from_slice(&blockhash_bytes);
    compact_u16(&mut msg, instructions.len())?;
    for i in instructions {
        msg.push(index_of(&key(&i.program_id)?)?);
        compact_u16(&mut msg, i.accounts.len())?;
        for m in &i.accounts {
            msg.push(index_of(&key(&m.pubkey)?)?);
        }
        let data = B64
            .decode(&i.data_base64)
            .map_err(|_| bad("an instruction's data_base64 is not base64"))?;
        compact_u16(&mut msg, data.len())?;
        msg.extend_from_slice(&data);
    }

    let mut tx = Vec::new();
    compact_u16(&mut tx, signers.len())?;
    tx.extend(std::iter::repeat_n(0u8, 64 * signers.len()));
    tx.extend_from_slice(&msg);
    if tx.len() > MAX_TRANSACTION_BYTES {
        return Err(bad(format!(
            "the transaction would be {} bytes, more than the {MAX_TRANSACTION_BYTES} a node accepts",
            tx.len()
        )));
    }

    Ok(UnsignedTransaction {
        version: "legacy".into(),
        fee_payer: fee_payer.into(),
        recent_blockhash: bs58::encode(blockhash_bytes).into_string(),
        signers: signers
            .iter()
            .map(|e| bs58::encode(e.key).into_string())
            .collect(),
        message_base64: B64.encode(&msg),
        transaction_base64: B64.encode(&tx),
        transaction_base58: bs58::encode(&tx).into_string(),
        bytes: tx.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_u16_matches_the_wire_form() {
        let enc = |n| {
            let mut v = Vec::new();
            compact_u16(&mut v, n).unwrap();
            v
        };
        assert_eq!(enc(0), [0]);
        assert_eq!(enc(0x7f), [0x7f]);
        assert_eq!(enc(0x80), [0x80, 0x01]);
        assert_eq!(enc(0x3fff), [0xff, 0x7f]);
        assert_eq!(enc(0x4000), [0x80, 0x80, 0x01]);
    }

    #[test]
    fn blockhashes_are_checked() {
        let good = bs58::encode([7u8; 32]).into_string();
        assert_eq!(parse_blockhash(&good).unwrap(), [7; 32]);
        assert_eq!(parse_blockhash(&format!(" {good}\n")).unwrap(), [7; 32]);
        for bad in [
            "",
            "short",
            "0OIl0OIl0OIl0OIl0OIl0OIl0OIl0OIl0OIl",
            &bs58::encode([7u8; 31]).into_string(),
            &bs58::encode([7u8; 33]).into_string(),
            "11111111111111111111111111111111",
            &"z".repeat(60),
        ] {
            assert!(parse_blockhash(bad).is_err(), "{bad}");
        }
    }

    fn k(n: u8) -> String {
        bs58::encode([n; 32]).into_string()
    }

    fn ix(program: u8, accounts: &[(u8, bool, bool)], data: &[u8]) -> Instruction {
        Instruction {
            name: "x".into(),
            program_id: k(program),
            accounts: accounts
                .iter()
                .map(|(n, signer, writable)| AccountMeta {
                    pubkey: k(*n),
                    signer: *signer,
                    writable: *writable,
                    name: "a".into(),
                })
                .collect(),
            data_hex: hex::encode(data),
            data_base64: B64.encode(data),
        }
    }

    #[test]
    fn keys_are_grouped_by_role_with_the_payer_first() {
        let bh = k(9);
        // Payer 1 (also listed read-only: it stays a writable signer), a
        // read-only signer 2, writable 3, read-only 4, program 5.
        let t = build_unsigned(
            &k(1),
            &bh,
            &[ix(
                5,
                &[
                    (4, false, false),
                    (3, false, true),
                    (2, true, false),
                    (1, false, false),
                ],
                &[1, 2, 3],
            )],
        )
        .unwrap();
        assert_eq!(t.signers, [k(1), k(2)]);
        let m = B64.decode(&t.message_base64).unwrap();
        // header: 2 signers, 1 read-only signer, 2 read-only non-signers
        // (4 and the program).
        assert_eq!(&m[..3], &[2, 1, 2]);
        assert_eq!(m[3], 5);
        let keys: Vec<u8> = (0..5).map(|i| m[4 + 32 * i]).collect();
        assert_eq!(keys, [1, 2, 3, 5, 4]);
        // The blockhash follows the keys, then one instruction: program
        // index 3, four accounts (4, 3, 2, 1 -> indexes 4, 2, 1, 0), data.
        let rest = &m[4 + 32 * 5 + 32..];
        assert_eq!(rest, &[1, 3, 4, 4, 2, 1, 0, 3, 1, 2, 3]);
        // Two signature slots, all zero.
        let raw = B64.decode(&t.transaction_base64).unwrap();
        assert_eq!(raw[0], 2);
        assert!(raw[1..129].iter().all(|b| *b == 0));
        assert_eq!(&raw[129..], &m[..]);
    }

    #[test]
    fn bad_inputs_and_oversize_transactions_are_refused() {
        let bh = k(9);
        let one = ix(5, &[(2, false, true)], &[0]);
        assert!(build_unsigned("not base58!", &bh, std::slice::from_ref(&one)).is_err());
        assert!(build_unsigned(&k(1), "short", std::slice::from_ref(&one)).is_err());
        assert!(build_unsigned(&k(1), &bh, &[]).is_err());
        let mut bad = one.clone();
        bad.data_base64 = "***".into();
        assert!(build_unsigned(&k(1), &bh, &[bad]).is_err());
        let big = ix(5, &[(2, false, true)], &vec![0; 1300]);
        let e = build_unsigned(&k(1), &bh, &[big]).unwrap_err().to_string();
        assert!(e.contains("1232"), "{e}");
        assert!(build_unsigned(&k(1), &bh, &[one]).is_ok());
    }
}
