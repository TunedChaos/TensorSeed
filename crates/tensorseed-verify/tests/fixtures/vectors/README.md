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
