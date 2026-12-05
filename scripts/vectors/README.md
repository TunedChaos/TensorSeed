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
| `sas-golden.mjs` | The Solana Attestation Service addresses, attestation data, and instructions in `crates/tensorseed-attest/tests/fixtures/sas-golden.json`, computed with `@solana/attestation` and `sas-lib`, which must agree on every byte (`--write` regenerates) |
| `sas-tx-golden.mjs` | The unsigned transactions `attest-serving --blockhash` prints (`sas-tx-vectors.json`, written by the Rust tests): decoded and recompiled with `@solana/kit`, which must give the same message apart from key order inside a role, re-encode it to the same bytes, and sign it with a throwaway key whose signature verifies (check only) |

Not part of `check`, because they need the network:

```sh
pnpm --dir scripts/vectors sas-fixtures [-- --rpc URL | --program FILE]
pnpm --dir scripts/vectors check-pins [-- --rpc URL] [-- --solana-rpc URL]
```

`sas-fixtures.mjs` reads the Solana Attestation Service program data
account once (one `getAccountInfo` call), refuses unless its code hashes to
the pin in `crates/tensorseed-attest/tests/fixtures/sas-pins.json`, and runs
that exact code locally in LiteSVM. There it sends the instructions from
`sas-golden.json` from throwaway test wallets (seeds published in
`sas-golden-inputs.json`) and saves the accounts the program wrote to
`sas-fixtures.json` (`--write` regenerates). It also signs the transactions in
`sas-tx-vectors.json` with the same throwaway keys and runs them on the same
code, requiring the accounts they leave to equal the saved ones. Nothing is
sent to any cluster.
`--program FILE` reads the program data from a file instead.

`check-pins.mjs` fetches the code at each pinned third-party deployment
(`crates/tensorseed-attest/tests/fixtures/pinned-networks.json` and
`sas-pins.json`) and compares its hash with the pin: keccak-256 of the EAS
contracts, and for the Solana Attestation Service the program data address,
the SHA-256 of the code, and the upgrade authority. It only reads. Pass your
own nodes with `--rpc` (EVM) or `--solana-rpc` if you prefer; a URL is
never printed.

The Rust side of the claim vectors lives in
`crates/tensorseed-verify/tests/vectors.rs`, and of the attestation vectors
in `crates/tensorseed-attest/tests/eas_vectors.rs` and `sas_vectors.rs`; see the README next to the
vector files for what each file is and how it is regenerated.
