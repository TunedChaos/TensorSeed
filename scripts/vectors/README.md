# Vector tools

Development-only scripts that cross-check Tensorseed test vectors with
independent implementations. Nothing here is shipped, and nothing here
reads a key or sends a transaction.

```sh
pnpm --dir scripts/vectors install --frozen-lockfile
pnpm --dir scripts/vectors check
```

| Script | Checks |
|---|---|
| `eas-schema-uid.mjs` | The EAS schema UID in `crates/tensorseed-verify/tests/fixtures/vectors/eas-schema.json`, computed with the EAS SDK and with viem |
| `eas-golden.mjs` | The EAS call data and `getAttestation` results in `crates/tensorseed-attest/tests/fixtures/eas-golden.json`, computed with the EAS SDK, viem, and ethers (`--write` regenerates) |

Not part of `check`, because it needs the network and is run by hand before
a release:

```sh
pnpm --dir scripts/vectors check-pins [-- --rpc URL]
```

`check-pins.mjs` fetches the code at each pinned third-party deployment
(`crates/tensorseed-attest/tests/fixtures/pinned-networks.json`) and
compares its keccak-256 with the pin. It only reads. Pass your own node with
`--rpc` if you prefer; the URL is never printed.

The Rust side of every vector lives in
`crates/tensorseed-verify/tests/vectors.rs`; see the README next to the
vector files for what each file is and how it is regenerated.
