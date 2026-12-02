// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Seller wallets: a small, closed registry of wallet kinds
//! (docs/plans/multi-chain-claims.md, section 3).
//!
//! A `seller_wallet` is either a bare EVM address or a tagged wallet,
//! `namespace:address`:
//!
//! ```text
//! seller_wallet = evm_wallet | tagged_wallet
//! evm_wallet    = "0x" 40*LOWERHEX            ; kind "evm"
//! tagged_wallet = namespace ":" address
//! namespace     = 3 to 8 chars of [a-z0-9-]   ; a registry key
//! ```
//!
//! Each kind fixes how its address is written, the one signature
//! algorithm it accepts, and the exact bytes that are signed:
//!
//! | Kind | Wallet form | `sig.alg` | Signed bytes | Stored `sig.value` |
//! |---|---|---|---|---|
//! | `evm` | `0x` and 40 lowercase hex | `eip191` | EIP-191 `personal_sign` over the message | `0x` and 65 bytes as hex |
//! | `solana` (an ed25519 wallet family) | `solana:` and the base58 of the 32 byte public key | `ed25519` | The message bytes, signed raw | 128 lowercase hex |
//!
//! Every wallet has exactly one accepted spelling, so two readers cannot
//! hash a claim differently: [`parse_wallet`] rejects anything that is not
//! already canonical (uppercase hex, `0X`, surrounding whitespace, an
//! `eip155:` prefix, an unknown namespace, base58 that does not re-encode
//! to the same string, and Ed25519 keys that are small order or not
//! canonically encoded). Lenient spellings are accepted only at the input
//! boundary by [`parse_wallet_input`].
//!
//! The registry is code, not data: a claim cannot make a verifier trust an
//! algorithm it does not know. Ed25519 wallet signatures are checked with
//! `verify_strict`, so a malleable signature or a weak key cannot produce a
//! second valid signature. Tensorseed never holds a wallet key; the seller
//! signs outside Tensorseed and Tensorseed checks the result.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tensorseed_core::hash::is_lower_hex;

use crate::claim::{ClaimSig, recover_eip191};
use crate::{Error, Result};

/// `sig.alg` for EVM wallets: EIP-191 `personal_sign`.
pub const ALG_EIP191: &str = "eip191";
/// `sig.alg` for Ed25519 wallets: a raw Ed25519 signature over the
/// message bytes.
pub const ALG_ED25519: &str = "ed25519";
/// Namespace of the ed25519 wallet family whose addresses are the base58
/// public key.
pub const NS_SOLANA: &str = "solana";

/// Longest wallet string read (longer input is rejected before parsing).
const MAX_WALLET_LEN: usize = 128;
/// Longest signature string read.
const MAX_SIG_LEN: usize = 256;

fn bad(msg: impl Into<String>) -> Error {
    Error::Claim(msg.into())
}

/// A short, printable rendering of untrusted input for error messages.
fn shown(s: &str) -> String {
    let mut out: String = s.chars().take(48).collect();
    if s.chars().count() > 48 {
        out.push_str("...");
    }
    format!("{out:?}")
}

/// A wallet kind in the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalletKind {
    /// Bare `0x` address (secp256k1, keccak address), signed with EIP-191.
    Evm,
    /// `solana:` and a base58 Ed25519 public key, signed raw with Ed25519.
    Solana,
}

impl WalletKind {
    /// Every kind in the registry.
    pub const ALL: [Self; 2] = [Self::Evm, Self::Solana];

    /// Name used in reports (`wallet_kind`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Evm => "evm",
            Self::Solana => NS_SOLANA,
        }
    }

    /// The namespace written before `:`, or `None` for the bare EVM form.
    #[must_use]
    pub fn namespace(self) -> Option<&'static str> {
        match self {
            Self::Evm => None,
            Self::Solana => Some(NS_SOLANA),
        }
    }

    /// The one `sig.alg` this kind accepts.
    #[must_use]
    pub fn alg(self) -> &'static str {
        match self {
            Self::Evm => ALG_EIP191,
            Self::Solana => ALG_ED25519,
        }
    }

    /// The kind for a namespace, if it is in the registry.
    #[must_use]
    pub fn from_namespace(ns: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.namespace() == Some(ns))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    /// `0x` and 40 lowercase hex.
    Evm,
    /// The 32 byte Ed25519 public key.
    Ed25519([u8; 32]),
}

/// A parsed seller wallet in its one canonical form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wallet {
    kind: WalletKind,
    canonical: String,
    key: Key,
}

impl std::fmt::Display for Wallet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.canonical)
    }
}

impl Wallet {
    /// The wallet kind.
    #[must_use]
    pub fn kind(&self) -> WalletKind {
        self.kind
    }

    /// The canonical string, exactly as it is written into a claim.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.canonical
    }

    /// Check a wallet signature over `message`.
    ///
    /// `alg` must be the one algorithm of this wallet's kind. For EVM
    /// wallets `sig` is the 65 byte EIP-191 signature as hex (read as in
    /// 0.3); for Ed25519 wallets it must be the stored form, 128 lowercase
    /// hex, and is checked with `verify_strict`.
    ///
    /// # Errors
    ///
    /// Fails on an algorithm that does not belong to this kind, a malformed
    /// signature, or a signature that does not verify for this wallet.
    pub fn verify_message(&self, alg: &str, message: &[u8], sig: &str) -> Result<()> {
        if alg != self.kind.alg() {
            return Err(bad(format!(
                "sig.alg {} is not valid for {} wallet {} (it uses {})",
                shown(alg),
                article_kind(self.kind),
                self.canonical,
                self.kind.alg()
            )));
        }
        if sig.len() > MAX_SIG_LEN {
            return Err(bad("the wallet signature is too long"));
        }
        match &self.key {
            Key::Evm => {
                let got = recover_eip191(message, sig)?;
                if got != self.canonical {
                    return Err(bad(format!(
                        "the wallet signature recovers to {got}, not seller_wallet {}",
                        self.canonical
                    )));
                }
                Ok(())
            }
            Key::Ed25519(pk) => {
                let sig: [u8; 64] = is_lower_hex(sig, 128)
                    .then(|| hex::decode(sig).ok())
                    .flatten()
                    .and_then(|b| b.try_into().ok())
                    .ok_or_else(|| bad("an ed25519 wallet signature is 128 lowercase hex"))?;
                ed25519_verify_strict(pk, message, &sig).map_err(|()| {
                    bad(format!(
                        "the ed25519 wallet signature does not verify for seller_wallet {}",
                        self.canonical
                    ))
                })
            }
        }
    }

    /// Read a signature typed or pasted by a person, check it over
    /// `message`, and return it in the stored form.
    ///
    /// EVM: hex with or without `0x`, any case. Ed25519: 128 hex digits
    /// (optional `0x`, any case), padded standard base64, or base58, each
    /// decoding to exactly 64 bytes.
    ///
    /// # Errors
    ///
    /// Fails when the input is not one of those forms or the signature does
    /// not verify for this wallet.
    pub fn signature_from_input(&self, message: &[u8], input: &str) -> Result<ClaimSig> {
        let t = input.trim();
        if t.len() > MAX_SIG_LEN {
            return Err(bad("the wallet signature is too long"));
        }
        let value = match self.key {
            Key::Evm => {
                let v = t.to_ascii_lowercase();
                if v.starts_with("0x") {
                    v
                } else {
                    format!("0x{v}")
                }
            }
            Key::Ed25519(_) => hex::encode(decode_ed25519_sig_input(t)?),
        };
        self.verify_message(self.kind.alg(), message, &value)?;
        Ok(ClaimSig {
            alg: self.kind.alg().into(),
            value,
        })
    }
}

fn article_kind(k: WalletKind) -> String {
    match k {
        WalletKind::Evm => "an evm".into(),
        other => format!("a {}", other.as_str()),
    }
}

/// `verify_strict` over a raw public key: rejects small-order keys and
/// `R`, and non-canonical `s`.
fn ed25519_verify_strict(
    pk: &[u8; 32],
    message: &[u8],
    sig: &[u8; 64],
) -> std::result::Result<(), ()> {
    let vk = ed25519_dalek::VerifyingKey::from_bytes(pk).map_err(|_| ())?;
    vk.verify_strict(message, &ed25519_dalek::Signature::from_bytes(sig))
        .map_err(|_| ())
}

/// Decode a pasted Ed25519 signature to its 64 bytes. The three accepted
/// forms cannot be confused: hex is 128 characters, padded base64 of 64
/// bytes is 88 characters ending in `==`, and base58 has no `=` and is at
/// most 88 characters.
fn decode_ed25519_sig_input(t: &str) -> Result<[u8; 64]> {
    let h = t.strip_prefix("0x").unwrap_or(t);
    let bytes = if h.len() == 128 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        hex::decode(h).map_err(|_| bad("the signature is not hex"))?
    } else if t.contains('=') || t.contains('+') || t.contains('/') {
        base64::engine::general_purpose::STANDARD
            .decode(t)
            .map_err(|_| bad("the signature is not valid padded base64"))?
    } else {
        let b = bs58::decode(t)
            .into_vec()
            .map_err(|_| bad("the signature is not hex, base64, or base58"))?;
        if bs58::encode(&b).into_string() != t {
            return Err(bad("the base58 signature is not canonically encoded"));
        }
        b
    };
    bytes.try_into().map_err(|b: Vec<u8>| {
        bad(format!(
            "an ed25519 signature is 64 bytes, this one decodes to {}",
            b.len()
        ))
    })
}

/// Parse a wallet that must already be in canonical form (as in a claim
/// or a revocation).
///
/// # Errors
///
/// Fails on any form other than the canonical one: see the module notes.
pub fn parse_wallet(s: &str) -> Result<Wallet> {
    if s.len() > MAX_WALLET_LEN {
        return Err(bad("seller_wallet is too long"));
    }
    if s.starts_with("0x") || s.starts_with("0X") {
        let h = &s[2..];
        if !s.starts_with("0x") || !is_lower_hex(h, 40) {
            return Err(bad(format!(
                "seller_wallet {} must be 0x and 40 lowercase hex",
                shown(s)
            )));
        }
        return Ok(Wallet {
            kind: WalletKind::Evm,
            canonical: s.to_string(),
            key: Key::Evm,
        });
    }
    let Some((ns, addr)) = s.split_once(':') else {
        return Err(bad(format!(
            "seller_wallet {} is neither a 0x address nor namespace:address",
            shown(s)
        )));
    };
    if !(3..=8).contains(&ns.len())
        || !ns
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(bad(format!(
            "seller_wallet namespace {} must be 3 to 8 characters of a-z, 0-9, and -",
            shown(ns)
        )));
    }
    if ns == "eip155" {
        return Err(bad(
            "write an EVM seller_wallet as a bare 0x address, without eip155:",
        ));
    }
    let Some(kind) = WalletKind::from_namespace(ns) else {
        let known: Vec<&str> = WalletKind::ALL
            .iter()
            .filter_map(|k| k.namespace())
            .collect();
        return Err(bad(format!(
            "unknown seller_wallet namespace {} (known: bare 0x for EVM, {})",
            shown(ns),
            known.join(", ")
        )));
    };
    match kind {
        WalletKind::Solana => {
            let pk = parse_ed25519_base58(addr)?;
            Ok(Wallet {
                kind,
                canonical: s.to_string(),
                key: Key::Ed25519(pk),
            })
        }
        WalletKind::Evm => unreachable!("the EVM kind has no namespace"),
    }
}

/// A base58 Ed25519 public key: exactly 32 bytes, canonical base58, a
/// canonically encoded curve point, and not of small order.
fn parse_ed25519_base58(addr: &str) -> Result<[u8; 32]> {
    let b = bs58::decode(addr)
        .into_vec()
        .map_err(|_| bad(format!("wallet address {} is not base58", shown(addr))))?;
    let pk: [u8; 32] = b.try_into().map_err(|b: Vec<u8>| {
        bad(format!(
            "an ed25519 wallet address is the base58 of 32 bytes, {} decodes to {}",
            shown(addr),
            b.len()
        ))
    })?;
    if bs58::encode(pk).into_string() != addr {
        return Err(bad(format!(
            "wallet address {} is not canonical base58",
            shown(addr)
        )));
    }
    let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk)
        .map_err(|_| bad("the wallet address is not a valid Ed25519 public key"))?;
    if vk.to_edwards().compress().to_bytes() != pk {
        return Err(bad(
            "the wallet address is not a canonically encoded Ed25519 public key",
        ));
    }
    if vk.is_weak() {
        return Err(bad(
            "the wallet address is a small-order Ed25519 key, which anyone can sign for",
        ));
    }
    Ok(pk)
}

/// Parse a wallet typed or pasted by a person (`--wallet`,
/// `--expect-wallet`): surrounding whitespace is dropped and an EVM address
/// may use `0X` and any case. Everything else must already be canonical
/// (base58 is case sensitive).
///
/// # Errors
///
/// Same as [`parse_wallet`] after that normalization.
pub fn parse_wallet_input(s: &str) -> Result<Wallet> {
    let t = s.trim();
    if t.len() > MAX_WALLET_LEN {
        return Err(bad("the wallet is too long"));
    }
    let lower;
    let t = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        if h.len() != 40 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad("a wallet address is 0x and 40 hex digits"));
        }
        lower = format!("0x{}", h.to_ascii_lowercase());
        lower.as_str()
    } else {
        t
    };
    parse_wallet(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Signer as _;

    // Throwaway test seed; never a real key.
    const SEED: [u8; 32] = [0x42; 32];

    fn key() -> ed25519_dalek::SigningKey {
        ed25519_dalek::SigningKey::from_bytes(&SEED)
    }

    fn wallet_str(sk: &ed25519_dalek::SigningKey) -> String {
        format!(
            "solana:{}",
            bs58::encode(sk.verifying_key().to_bytes()).into_string()
        )
    }

    #[test]
    fn evm_wallets_have_one_spelling() {
        let w = parse_wallet("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap();
        assert_eq!(w.kind(), WalletKind::Evm);
        for bad_form in [
            "0xF39FD6E51AAD88F6F4CE6AB8827279CFFFB92266",
            "0Xf39fd6e51aad88f6f4ce6ab8827279cfffb92266",
            " 0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266",
            "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266 ",
            "0xf39f",
            "eip155:0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266",
            "eip155:1:0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266",
            "f39fd6e51aad88f6f4ce6ab8827279cfffb92266",
        ] {
            assert!(parse_wallet(bad_form).is_err(), "{bad_form}");
        }
        assert_eq!(
            parse_wallet_input(" 0XF39FD6E51AAD88F6F4CE6AB8827279CFFFB92266 ")
                .unwrap()
                .as_str(),
            "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266"
        );
        assert!(parse_wallet_input("eip155:0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").is_err());
    }

    #[test]
    fn ed25519_wallets_are_strict() {
        let sk = key();
        let s = wallet_str(&sk);
        let w = parse_wallet(&s).unwrap();
        assert_eq!(w.kind(), WalletKind::Solana);
        assert_eq!(w.as_str(), s);
        // Unknown and malformed namespaces.
        let addr = s.strip_prefix("solana:").unwrap();
        for ns in ["sol", "SOLANA", "Solana", "solanaaaa", "so", "x_y"] {
            assert!(parse_wallet(&format!("{ns}:{addr}")).is_err(), "{ns}");
        }
        assert!(
            parse_wallet(&format!("other:{addr}"))
                .unwrap_err()
                .to_string()
                .contains("unknown seller_wallet namespace")
        );
        // Whitespace and case.
        assert!(parse_wallet(&format!(" {s}")).is_err());
        assert!(parse_wallet(&format!("{s}\n")).is_err());
        // 31 and 33 bytes.
        for n in [31usize, 33] {
            let b = vec![7u8; n];
            let a = bs58::encode(&b).into_string();
            assert!(
                parse_wallet(&format!("solana:{a}"))
                    .unwrap_err()
                    .to_string()
                    .contains(&format!("decodes to {n}")),
                "{n}"
            );
        }
        // Not canonical base58: an extra leading 1 adds a zero byte, so it
        // is caught by the length; a character outside the alphabet fails.
        assert!(parse_wallet(&format!("solana:1{addr}")).is_err());
        assert!(parse_wallet(&format!("solana:0{addr}")).is_err());
        assert!(
            parse_wallet(&format!(
                "solana:{}",
                addr.replace(addr.chars().next().unwrap(), "l")
            ))
            .is_err()
        );
        // Small-order key (the identity point).
        let mut ident = [0u8; 32];
        ident[0] = 1;
        let a = bs58::encode(ident).into_string();
        assert!(
            parse_wallet(&format!("solana:{a}"))
                .unwrap_err()
                .to_string()
                .contains("small-order")
        );
        // A non-canonical point encoding (y = p + 1, the identity again).
        let mut nc = [0xffu8; 32];
        nc[0] = 0xee;
        nc[31] = 0x7f;
        let a = bs58::encode(nc).into_string();
        assert!(parse_wallet(&format!("solana:{a}")).is_err());
    }

    #[test]
    fn ed25519_signatures_verify_strictly() {
        let sk = key();
        let w = parse_wallet(&wallet_str(&sk)).unwrap();
        let msg = b"tensorseed served-weights/1:\nabc";
        let sig = sk.sign(msg).to_bytes();
        let hexsig = hex::encode(sig);
        w.verify_message(ALG_ED25519, msg, &hexsig).unwrap();
        // Wrong alg, wrong message, uppercase hex.
        assert!(w.verify_message(ALG_EIP191, msg, &hexsig).is_err());
        assert!(w.verify_message(ALG_ED25519, b"other", &hexsig).is_err());
        assert!(
            w.verify_message(ALG_ED25519, msg, &hexsig.to_ascii_uppercase())
                .is_err()
        );
        // Non-canonical s: s + L still passes the cofactorless equation in
        // lax verifiers; verify_strict and the canonical s check reject it.
        let l: [u8; 32] = [
            0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9,
            0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
        ];
        let mut bumped = sig;
        let mut carry = 0u16;
        for i in 0..32 {
            let v = u16::from(bumped[32 + i]) + u16::from(l[i]) + carry;
            bumped[32 + i] = (v & 0xff) as u8;
            carry = v >> 8;
        }
        assert_eq!(carry, 0);
        assert!(
            w.verify_message(ALG_ED25519, msg, &hex::encode(bumped))
                .is_err()
        );
        // Input forms all normalize to the stored hex.
        let b64 = base64::engine::general_purpose::STANDARD.encode(sig);
        let b58 = bs58::encode(sig).into_string();
        for input in [
            hexsig.clone(),
            hexsig.to_ascii_uppercase(),
            format!("0x{hexsig}"),
            format!("  {b64}\n"),
            b58.clone(),
        ] {
            let got = w.signature_from_input(msg, &input).unwrap();
            assert_eq!(got.alg, ALG_ED25519);
            assert_eq!(got.value, hexsig, "{input}");
        }
        // Unpadded base64 and non-canonical base58 are refused.
        assert!(
            w.signature_from_input(msg, b64.trim_end_matches('='))
                .is_err()
        );
        assert!(w.signature_from_input(msg, &format!("1{b58}")).is_err());
        // A signature by another key.
        let other = ed25519_dalek::SigningKey::from_bytes(&[0x43; 32]);
        assert!(
            w.signature_from_input(msg, &hex::encode(other.sign(msg).to_bytes()))
                .is_err()
        );
    }

    #[test]
    fn evm_wallet_rejects_ed25519_and_the_reverse() {
        let sk = key();
        let ed = parse_wallet(&wallet_str(&sk)).unwrap();
        let evm = parse_wallet("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap();
        let msg = b"m";
        let edsig = hex::encode(sk.sign(msg).to_bytes());
        assert!(evm.verify_message(ALG_ED25519, msg, &edsig).is_err());
        assert!(evm.verify_message(ALG_EIP191, msg, &edsig).is_err());
        let evm_shaped = format!("0x{}", "11".repeat(65));
        assert!(ed.verify_message(ALG_EIP191, msg, &evm_shaped).is_err());
        assert!(ed.verify_message(ALG_ED25519, msg, &evm_shaped).is_err());
    }
}
