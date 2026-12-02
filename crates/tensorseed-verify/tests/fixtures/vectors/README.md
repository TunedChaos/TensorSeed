# Test vectors

Vectors shared by the Rust tests (`tests/vectors.rs`), the npm package
tests, and anyone writing another verifier. Every key behind them is a
throwaway test value derived from a fixed, published seed (or the
well-known development account 0 for EIP-191). None of them is a real key,
and none has signed anything outside these tests. File names that contain
signatures by such keys say `throwaway`.

| File | Kind | What it pins |
|---|---|---|
| `claims-0.3.2.json` | Frozen | Claims written by Tensorseed 0.3.2 and their `claim_sha256`. Newer code must read each one with the same hash. Never regenerated |
| `eas-schema.json` | Frozen | The EAS schema string for serving attestations, the zero resolver, `revocable = true`, and the schema UID computed from them |
| `wallet-claims-throwaway.json` | Generated | A claim and a revocation bound to an ed25519 tagged wallet (`solana:` and the base58 public key), signed raw over the claim message; the same claim with a bare EVM wallet; and negative cases (wrong key or message, a signature for another claim, mixed algorithms and wallet kinds, 31 and 33 byte or non-canonical base58, an unknown namespace, `eip155:`, uppercase or padded wallets, a small-order key, a non-canonical `s`, uppercase signature hex), each with the error text it must fail with |
| `receipts-throwaway.json` | Generated | Responses signed with a throwaway response key under a claim with a throwaway wallet: JSON with and without usage, a JSON error status, and streams with and without a usage event, dual signed (`ts.response-sig/1` and `ts.response-sig/2`) plus a stream carrying only the receipt; each positive carries its exact v1 and v2 signed messages. Negative cases (tampered fields, usage, method, path, status or request, a malformed or misplaced receipt line, a small-order key, a non-canonical `s`, a required receipt that is missing), each with the error label it must fail with. A copy lives in `npm/verify/test/fixtures/` |

**Frozen** files were written once and are only read by the tests.
**Generated** files are rebuilt deterministically by a test in
`tests/vectors.rs`; that test fails when the committed copy is out of
date, and this rewrites them:

```sh
TS_WRITE_VECTORS=1 cargo test -p tensorseed-verify --test vectors
```

Independent cross-checks (other libraries, other languages) live in
`scripts/vectors/` and in the npm package tests.

Line endings and bytes must stay exactly as committed, because hashes and
signatures cover the raw bytes.
