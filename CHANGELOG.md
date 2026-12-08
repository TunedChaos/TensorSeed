# Changelog

## Unreleased (0.4.4)

0.4.4 adds keyless Bitcoin timestamps via OpenTimestamps (`.ots`), verified
without running a Bitcoin node, wallet, key, or token, along with the
`tensorseed ots` CLI, the release `SHA256SUMS.ots` workflow, and a weekly
read-only release verification workflow. Catalog anchors, WebAssembly exports,
explorer, site, and Desktop UI integration are deferred to 0.4.5.

**Compatibility first.**

- No existing format changes. Claims, `claim_sha256`, response signatures,
  receipts, revocation lists, serving records, EAS/SAS plans and reports,
  signed catalogs, and release minisign signatures are unchanged.
- Existing commands make no OTS network calls and behave identically to 0.4.3.
- `tensorseed-verify` stays pure and `wasm32`-compatible (no I/O, no clock, no
  wallet or signing dependencies). The release `tensorseed_wasm.wasm` grew by
  2,455 bytes (+2.4 KB, well within the 40 KB budget).

### Added

- In-house bounded OpenTimestamps parser and verifier in
  `tensorseed_verify::ots` (using `ripemd` 0.1 for RIPEMD-160 operations inside
  real proofs): enforces hard limits on proof size (64 KiB), SHA-256 file
  digests only, operand and message length (4096 bytes), 5-byte varuints,
  nesting depth (256), node count (4096), fork count (64), no repeated items
  in one node, exact attestation payload lengths, and no trailing bytes.
- Bitcoin block header authentication (`tensorseed_verify::ots::header`,
  `bits`, `verify`): double-SHA-256 proof-of-work verification, `prev_hash`
  chain linkage across 6 confirmations (attested block plus 5 following
  blocks), an embedded difficulty floor table covering 486 periods (generated
  and checked by `scripts/vectors/ots-table.mjs`), multi-source byte-for-byte
  agreement, and `ts.ots-check/1` report assembly.
- OpenTimestamps network clients in `tensorseed_catalog::ots`: Esplora header
  client (defaulting to `mempool.space` and `blockstream.info`), read-only
  Bitcoin Core JSON-RPC client (`getblockhash` and `getblockheader` only), and
  calendar submit/upgrade client with strict allowlisting, no redirects, and
  bounded streaming reads.
- `[ots]` configuration section (`header_sources`, `min_sources`, `min_depth`,
  `bitcoin_rpc_env`, `calendars`, `min_calendars`, `timeout_secs`), local
  complete-verification cache (`ots-cache.json`), and CLI commands:
  - `tensorseed ots info <proof.ots> [--json]` (offline)
  - `tensorseed ots verify [FILE] [--proof ...] [--digest ...] [--header-source ...] [--min-sources N] [--bitcoin-rpc ...] [--min-depth N] [--upgrade] [--no-cache] [--strict] [--json]`
  - `tensorseed ots upgrade <proof.ots> [--calendar ...] [--in-place | --out ...]`
  - `tensorseed ots stamp <file> [--calendar ...] [--min-calendars N] [--out ...]`
- Release stamping and next-day upgrade steps plus the difficulty-table
  freshness gate (`pnpm --dir scripts/vectors ots-table --check`) in
  `docs/RELEASING.md`, a scheduled weekly verification workflow
  (`.github/workflows/verify-release-ots.yml`), `docs/TIMESTAMPS.md`, a
  `cargo-fuzz` target under `fuzz/`, and committed mainnet fixtures cross-checked
  against the Python reference library (`scripts/vectors/ots_crosscheck.py`).

### Security notes

- A Bitcoin timestamp only proves that exact bytes existed before about the
  attested block's header time (within roughly two hours). It does not prove
  authorship, uniqueness, or freshness, and pending proofs never pass
  (exiting 2 by default and 1 under `--strict`).
- Calendar upgrades only contact explicitly configured calendars or the
  built-in public calendar suffixes over HTTPS on port 443 with redirects
  disabled; private IPs, remote HTTP URLs, and unlisted hosts in untrusted
  `.ots` proofs are never contacted.
- Paths, queries, and credentials in `--header-source` and `--bitcoin-rpc`
  URLs are redacted to `scheme://host[:port]` in logs, errors, and reports.

### Fixed

- `catalog resign-head --allow-expired-head` recovers a catalog whose
  published head already expired. The publisher accepts that head only when
  it verifies against the pinned key and has exactly the local revision and
  root, ignoring just its expiry; a bad signature, rollback, fork, or an
  expired head ahead of local state still fails. Clients still refuse
  expired heads. Without the flag, behavior is unchanged.

## 0.4.3 (2026-12-05)

0.4.3 adds the Solana Attestation Service as an attestation target for
claims signed by a `solana:` wallet, and fixes the site deploy script for
pnpm 12.

**Compatibility first.**

- No existing format changes. Claims, `claim_sha256`, response signatures,
  receipts, revocation lists, the serving record, the EAS schema (and its
  UID), and EAS plans and reports are exactly as in 0.4.2.
- `ts.attestation-plan/1` gains three optional fields (`cluster`,
  `instructions`, and, only with `--blockhash`, `transaction`) and the
  `read` section of `ts.attestation-check/1` gains two (`cluster`,
  `genesis_hash`). All are present only for a `sas` target.
- The one new frozen format is the Solana credential and schema: credential
  `tensorseed`, schema `tensorseed.serving-claim` version 1, the same ten
  fields as the EAS schema, and the claim's `claim_sha256` as the nonce.
- The offline path stays the default. `tensorseed-attest`,
  `tensorseed-verify`, and the WebAssembly bundle gain no network, wallet,
  or signing dependency. Tensorseed still holds no key and sends nothing.

### Added

- `sas:mainnet` and `sas:devnet`: the Solana Attestation Service (program
  `22zoJMtdu4tQc2PzL74ZUT7FrwgB1Udec8DdW4yw4BdG`). Each seller has their
  own credential and schema, owned by the claim wallet, so every address is
  derived from the claim. `attest-serving --register-schema -t sas:<cluster>
  --authority <wallet>` prints the one-time setup, `attest-serving
  <claim> -t sas:<cluster>` the attestation, and `--revoke` (no value
  needed) the close. Plans list the instructions with every account, its
  role, and the data in hex and base64; the wallet builds, signs, and sends
  the transaction. Attestation data is capped at 800 bytes so it fits in one
  transaction.
- `check-attestation -t sas:<cluster>` checks a saved copy of the three
  accounts (as `solana account --output json` prints them) or, with
  `--rpc` and no UID, reads them from Solana nodes: the genesis hash must
  match, one `getMultipleAccounts` call per node at the `finalized`
  commitment, nodes must agree, and the program must still hold the pinned
  code (SHA-256 of its program data) or `program_code` fails and nothing is
  read. The upgrade authority is reported. The read-only client gains
  exactly two methods (`getGenesisHash`, `getMultipleAccounts`).
- `attest-serving --blockhash <hash>` (sas targets): with a recent
  blockhash you fetched, the plan also carries a complete unsigned
  transaction (legacy message, base64 and base58, the message to sign, the
  signers, and the size) that a wallet or signing tool can sign. It works
  for the registration, the attestation, and the revocation. The hash is
  checked for form only, a blockhash lives about a minute, and Tensorseed
  never signs or sends. The tests decode every transaction with
  `@solana/kit`, compile the same instructions with it, require kit to
  re-encode it to the same bytes, and have kit sign it and verify the
  signature (`scripts/vectors/sas-tx-golden.mjs`); `sas-fixtures.mjs` also
  signs them with throwaway keys and runs them on the deployed program in
  LiteSVM, where they leave exactly the accounts the planned instructions
  do.
- `check-attestation --strict-authority` (sas, with `--rpc`): an upgrade
  authority other than the pinned one fails `program_authority` (exit 1)
  instead of warning. The default is unchanged.
- Golden vectors from two independent SAS client libraries that agree on
  every byte (`scripts/vectors/sas-golden.mjs`), account fixtures written
  by the deployed program run locally from its pinned bytes
  (`sas-fixtures.mjs`), and SAS in `check-pins.mjs`.

### Security notes

- The SAS program is upgradeable. When pinned, its mainnet upgrade
  authority was a multisig needing one approval of two members, with no
  time lock, and the deployed code is not a verified build of the audited
  source. Tensorseed pins the code by hash, says so in every plan, and
  fails an `--rpc` check if the code changes. See "Trusting the SAS
  program" in `docs/INTEGRATE-A-MARKETPLACE.md`.
- SAS keeps no record of a closed attestation: a missing one means "not
  attested, or revoked", and both fail.
- A remote (non-loopback) Chia RPC now requires `chia.ca_cert`. Without a
  CA certificate, only a loopback RPC is accepted, so a catalog check
  cannot talk to a remote node with server certificate checks turned off.
- Control-plane request bodies are capped at 4 KiB.
- CI workflows use least-privilege token permissions, and GitHub Actions
  are pinned to commit SHAs. The Windows ARM64 job is required and no
  longer continues on error.

### Fixed

- `site/deploy.sh` works with pnpm 12: `pnpm dlx` may run exactly the
  esbuild and workerd install scripts wrangler needs, and nothing else. It
  now checks every build prerequisite, including wasm-bindgen-cli at the
  version in `Cargo.lock`, before anything is built or uploaded, so a
  missing tool cannot leave one site deployed and the next not. The
  explorer's wasm build names the same version.

### Devnet rehearsal

A rehearsal against the live Solana devnet SAS program passed on
2026-12-05: register, attest, check (including `--strict-authority`),
revoke, and check again. Tensorseed never held the wallet key. The
baseline check failed as expected. After attest, two independent public
nodes agreed the attestation matched the claim and the program held the
pinned code. After revoke, the attestation was gone and the credential
and schema remained. The three transactions finalized:

- Register: `htoLWTBsi47XvW4JqdAWrry6TpbSCWDbTDE52qLvfNiXhxhPUSpf4GaP3vovtkMKnvwoBEd9FnHMXMa5oM8deDF`
- Attest: `3vbzkFTR1x8gY8VVh3Z6ukBhqCwP6RKNZ2M536H8GKnEwbat5qG84yptmjvwJLk2tkGRN1erWpcvR4KBoVXScUVV`
- Revoke: `3ry9ZfuKXLnVAEQdvwktyVToEMjQFHwYpaszYAK9F1f5Cpejg9sf6jwTM2zybEV34NPc6PtGuB1osLz5cNRE4qdX`

## 0.4.2 (2026-12-04)

0.4.2 reads attestations straight from a node, checks a claim's model id
against the endpoint's model list, lists Windows ARM64 installers in the
update feed, and adds a labeled preset for a third-party deployment on
Robinhood Chain. The Solana attestation encoder is planned for 0.4.3.

**Compatibility first.**

- No existing format changes. Claims, `claim_sha256`, response signatures,
  receipts, revocation lists, the serving record, the EAS schema (and its
  UID), and the attestation plan are exactly as in 0.4.1.
- `ts.claim-check/1` and `ts.attestation-check/1` each gain one optional
  field (`models`, `read`) that is absent unless you ask for the new
  behavior, so a 0.4.1 reader sees the same documents as before.
- The offline path stays the default. `check-attestation` makes no network
  call without `--rpc`, and `check-claim` makes none beyond what it did
  without `--check-models`. `tensorseed-attest`, `tensorseed-verify`, and
  the WebAssembly bundle gain no network, wallet, or signing dependency.

### Added

- `tensorseed check-attestation --rpc <url> --uid <uid>` (or `--tx <hash>`):
  read an EAS attestation from a JSON-RPC node you choose instead of a saved
  copy, then run the same checks. The nodes (repeat `--rpc`) must agree; the
  chain id must match the target; the contract must have code, and the code
  must equal the pinned hash for a pinned target. State is read at the latest
  block and finality is proved from block time: the attestation must have
  been made before the `finalized` block (`--rpc-block safe` or `latest` to
  relax it, and `latest` is reported as not final). The client can only read
  (five fixed methods), accepts `https` or loopback `http`, caps answers at
  1 MiB, refuses redirects to another origin, and never prints the URL (it
  may hold a provider key). A problem with the chain read is exit 2 with an
  error; a missing, revoked, or expired attestation, no contract, or a pin
  mismatch is exit 1. The report gains a `read` section.
- `eas:robinhood-3p`: the Ethereum Attestation Service on Robinhood Chain
  (4663), **a third-party deployment** of the official EAS 1.4.0 contracts.
  Every plan for it says so, and its two code hashes are pinned. The frozen
  schema is registered there at the embedded UID (see On-chain registration
  below). Use the bare `eas` target for any other chain.
- `tensorseed check-claim --check-models` (and `--models-file <path>`,
  `--require-models`, `--api-key-env <VAR>`): compare the claim's
  `served_model_id` with the endpoint's model list in a separate `models`
  section that never changes the claim verdict. A mismatch exits 1; an
  endpoint that cannot be read is `inconclusive` and exits 2 only with
  `--require-models`. The fetch refuses loopback, private, and other
  non-public addresses at connect time, redirects to another origin, and
  proxies, and sends a key only over `https` and only to an endpoint the
  claim is proven to belong to.
- `scripts/make-latest-json --nsis-arm64 --msi-arm64`: Windows ARM64
  installers get `windows-aarch64-nsis` and `windows-aarch64-msi` entries in
  `latest.json` (both flags or neither; an x64 file name given as ARM64 is
  refused). Desktop needs no change. A 0.4.1 ARM64 install sees the update
  once a release lists these entries.
- `scripts/vectors/check-pins.mjs`: compares the pinned third-party code
  hashes with the chain (read only, run by hand before a release), and
  golden vectors for `getAttestation` from independent libraries.

### Changed

- `docs/RELEASING.md`: sign five Desktop files, check five platform keys in
  `latest.json`, re-verify the pins, and test an ARM64 in-place update
  before including the ARM64 entries.
- The offline commands' error for a URL now says they are offline unless
  `--rpc` is passed.

### Not in this release

- The Solana Attestation Service encoder (`sas:*`). The research and design
  are in `docs/plans/0.4.2.md` for 0.4.3.


### On-chain registration

The frozen Ethereum Attestation Service schema is registered on Robinhood
Chain (4663) at UID
`0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c`,
with the zero resolver and `revocable = true`. This is the same UID as on
Base. A read-only `getSchema` call returns that UID and the frozen schema
string. The contracts are **a third-party deployment** of official EAS
1.4.0. Registration transaction:
[0x1db0be41dbc0d94c4b860430a7c32d557bbd72c25a276222145dc6e23ae23f8b](https://robinhoodchain.blockscout.com/tx/0x1db0be41dbc0d94c4b860430a7c32d557bbd72c25a276222145dc6e23ae23f8b),
from the dedicated project wallet
`0x0fa22c35c4dda5a0b14b641c972bfc20db0aa99b`.

A sample attestation, made from the printed `attest-serving` plan for
`eas:robinhood-3p`, is in transaction
[0xfac55851aae3e7112c51e366269c79ac5c2abf73dcfc3f774a608152dd70f63c](https://robinhoodchain.blockscout.com/tx/0xfac55851aae3e7112c51e366269c79ac5c2abf73dcfc3f774a608152dd70f63c)
(attestation UID
`0xfd77d017038493e5b1c891f79d7107eca2a23292721a6a0079be3de5cc617d40`).
`check-attestation --rpc` against two independent nodes returned pass.
The same attestation was then revoked in transaction
[0x443f8ee11088dd16a8f2db37f2b8325ddc17433ff0f5691074b7304146c4f423](https://robinhoodchain.blockscout.com/tx/0x443f8ee11088dd16a8f2db37f2b8325ddc17433ff0f5691074b7304146c4f423);
`check-attestation --rpc` then failed as revoked.

## 0.4.1 (2026-12-03)

0.4.1 adds optional on-chain attestations for serving claims: a command
that builds the data for the seller's wallet to send, and a command that
checks a saved copy of the result. Nothing about claims, receipts, or
signatures changes.

**Compatibility first.**

- No existing format changes. Claims, `claim_sha256`, response signatures,
  receipts, and revocation lists are exactly as in 0.4.0, and 0.4.0
  verifiers read everything 0.4.1 writes. The new formats
  (`ts.serving-record/1`, `ts.attestation-plan/1`, and
  `ts.attestation-check/1`) are new, so nothing older reads or rejects
  them.
- An attestation is optional. A claim is listed, checked, and trusted
  without one, and no chain is needed for `check-claim`.
- `tensorseed-verify` and the WebAssembly bundle gain no chain or ABI
  dependency, and `@tensorseed/verify` is unchanged.

### Added

- `tensorseed attest-serving <claim.json> --target <target>`: checks the
  claim offline (the `check-claim` document, expiry, revocation, and a
  required wallet signature; an unsigned claim is refused, with the
  `tensorseed claim-serving <claim.json> --sig <signature>` command to
  sign it). A claim that fails those checks gets no plan. Then it derives
  a `ts.serving-record/1`, and prints or writes (`--out`, never
  overwriting) a
  `ts.attestation-plan/1`: the exact call data, a readable decode of every
  field, and plain steps for the wallet owner. The sender is the claim's
  `seller_wallet`. Tensorseed holds no key, reads no key file, sends
  nothing, and needs no token. `--list-targets` shows the encoders,
  `--revoke <uid>` prints the revocation plan (also for an expired or
  revoked claim), and `--register-schema` prints the one-time schema
  registration.
- `tensorseed check-attestation <claim.json> --target <target>
  --attestation <copy.json>`: compares a saved copy of an attestation with
  the claim, offline. The claim must be signed by its `seller_wallet` (the
  same rule as `attest-serving`, on every target). The attester must be
  that wallet; all ten schema fields, the expiration time, revocable, the
  zero recipient,
  and the zero reference must match; and it must exist, not be revoked, and
  not be expired. A claim revocation (`--revocations`) or an on-chain one
  each count as revoked, and a second live attestation for the same
  endpoint and model id with a different claim is a warning. Exit status is
  0 pass, 1 fail, 2 inconclusive or error.
- The `eas` target for the Ethereum Attestation Service, with the schema
  frozen (no expiry field: a claim's `expires_at` is the attestation's
  `expirationTime`, and none means `0`), the zero resolver, and
  `revocable = true`. Its UID,
  `0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c`,
  is embedded. `eas:base` and `eas:base-sepolia` use the documented
  deployments; any other deployment needs `--chain-id`, `--eas`, and
  `--schema-registry`, and there is no default for any other chain. Only a
  bare `0x` wallet can attest with EAS; a tagged wallet is refused with the
  allowed kinds named.
- The `json` target: the record as canonical JSON with its SHA-256, for
  chains and services where the sender wraps the data with their own
  tooling. It is the only non-EVM path, and it accepts every wallet kind.
- The `tensorseed-attest` crate (a workspace member, not published to
  crates.io yet): the `AttestationEncoder` trait, the plan and check types,
  and the two encoders, with no signing, wallet, or network dependency (a
  test keeps it that way). `tensorseed_verify::serving_record` has the
  record.
- Golden vectors for the EAS call data and attestation data, computed
  with the EAS SDK, viem, and ethers by `scripts/vectors/eas-golden.mjs`
  and compared byte for byte by the Rust tests, plus a pinned hash for the
  `json` payload.

### Documentation

- A section on attestations in the marketplace guide (what to check, what
  not to infer, the copy format, exit codes, limits) and an appendix on
  writing an encoder; an optional "Publish an attestation" step in the
  seller guide.

### On-chain registration

The frozen Ethereum Attestation Service schema is registered on Base at
UID
`0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c`,
with the zero resolver and `revocable = true`. A read-only `getSchema`
call returns that UID and the frozen schema string. Registration
transaction:
[0x51374ef9b6431e8e0a67ab74689e1d12859f795a25e839d9f8529d6eb6939b77](https://basescan.org/tx/0x51374ef9b6431e8e0a67ab74689e1d12859f795a25e839d9f8529d6eb6939b77),
from the dedicated project wallet
`0x0fa22c35c4dda5a0b14b641c972bfc20db0aa99b`. Schema page:
[base.easscan.org](https://base.easscan.org/schema/view/0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c).

A test attestation on Base Sepolia, made from the printed
`attest-serving` plan, is at
[base-sepolia.easscan.org](https://base-sepolia.easscan.org/attestation/view/0x4a986a4c047c4dfc8693579534cf3cdff21cafa483ae98c5de800320a458efdf)
(transaction
[0xe4d5b8e041e219a179ca73aa06a28078326b66d87d8a23d970339c8d4ea0c7d7](https://sepolia.basescan.org/tx/0xe4d5b8e041e219a179ca73aa06a28078326b66d87d8a23d970339c8d4ea0c7d7),
attestation UID
`0x4a986a4c047c4dfc8693579534cf3cdff21cafa483ae98c5de800320a458efdf`).
`check-attestation` against a saved copy returned pass. The same schema
is registered on Base Sepolia in transaction
[0xa9a7eb5cf33228517e01fe604f9523cfce6a1697ed78040847635bf930bac933](https://sepolia.basescan.org/tx/0xa9a7eb5cf33228517e01fe604f9523cfce6a1697ed78040847635bf930bac933);
the Registered event names the same dedicated project wallet as the
registerer.

## 0.4.0 (2026-12-03)

0.4.0 adds tagged seller wallets and signed usage receipts, makes response
signature checks stricter, and updates the cryptography dependencies.

**Compatibility first.**

- Verifiers before 0.4.0 (Tensorseed 0.3.x and `@tensorseed/verify`
  0.3.x) reject a claim whose `seller_wallet` is not a bare `0x` address.
  Claims with a `0x` wallet, or with no wallet, are unchanged: same
  bytes, same `claim_sha256`, and they verify everywhere.
- Verifiers before 0.4.0 ignore usage receipts. The proxy keeps writing
  the `ts.response-sig/1` signature by default, so they keep verifying
  0.4.0 responses, streams included.
- `ts.response-sig/1` is deprecated. It stays the default next to the
  receipt for the whole 0.4 series, and is dropped only in a future major
  release, announced in this changelog in advance.
- Response signatures, v1 and v2, are now checked with Ed25519
  `verify_strict`, as are revocation response key signatures: a
  small-order public key or a non-canonical `s` is refused. Signatures
  made by Tensorseed are unaffected.

### Added

- Signed usage receipts (`ts.response-sig/2`). The signing proxy adds an
  `X-Tensorseed-Receipt` header to JSON responses, and one more SSE
  comment line before the v1 line on streams. A receipt binds the SHA-256
  of the exact request body, the method, path, and status, the response
  body hash, and the engine's reported `prompt_tokens` and
  `completion_tokens` (`-` when not reported), signed by the claim's
  response key. `serve-inference --sign` and `sign-responses` take
  `--receipts both|v1|v2` (default `both`) and `--stream-usage off|inject`
  (default `off`; `inject` asks the engine for usage on streaming
  completions), with defaults in `[inference]` as `receipts` and
  `stream_usage`.
- Receipt checks everywhere. `verify-response` checks and prints the
  receipt and takes `--request`, `--method`, `--path`, and
  `--require-receipt`; `check-endpoint` checks the receipt on every
  challenge against the exact request it sent, takes `--require-receipt`,
  and reports `signatures.receipts` and a per-challenge `receipt`.
  `tensorseed_verify::receipt` has the Rust API, and `verifyResponse` in
  `@tensorseed/verify` takes `request`, `method`, `path`, `status`, and
  `requireReceipt` and returns `signatures` and `receipt`. New error
  labels: `receipt_missing`, `receipt_malformed`, `request_mismatch`,
  `method_mismatch`, `path_mismatch`, `status_mismatch`,
  `usage_mismatch`.
- Receipt test vectors with throwaway keys
  (`receipts-throwaway.json`), checked by the Rust tests and by Node's
  own Ed25519.

- Tagged seller wallets. A claim's `seller_wallet` may be
  `solana:<base58 Ed25519 public key>` (an ed25519 wallet family) next to
  the bare `0x` form. The wallet signs the same claim message raw with
  Ed25519 (`sig.alg` `ed25519`, `sig.value` 128 lowercase hex), checked
  with `verify_strict`. Revocations accept the same wallets in
  `wallet_sig`. Claims stay `ts.served-weights/1`.
- Wallet kinds are a closed registry: an unknown namespace, an `eip155:`
  prefix, uppercase or padded wallets, base58 that is not exactly 32 bytes
  or not canonical, small-order or non-canonically encoded keys, and a
  mismatched wallet kind and `sig.alg` are errors.
- `claim-serving --wallet`, `serve-inference --wallet`,
  `revoke-claim --print-message`, and `--expect-wallet` take either form.
  The printed instructions name the signing call for each kind and, for
  raw signing, the exact message bytes in hex. `--sig` and `--wallet-sig`
  take an Ed25519 signature as hex, padded base64, or base58.
- `ts.claim-check/1` and the `check-endpoint` signature summary gain
  `wallet_kind`. `@tensorseed/verify` gains `verifyWalletSignature`, and
  its results gain `wallet_kind`.
- Shared test vectors in `crates/tensorseed-verify/tests/fixtures/vectors/`,
  including a frozen set of claims written by 0.3.2 that must keep their
  hashes.

### Changed

- Dependencies: `ed25519-dalek` 3, `k256` 0.14, `url` 2.5.9, and
  `pin-project-lite` 0.2.19, which clears the open `cargo deny`
  advisories. Two advisories for unmaintained crates with no fixed
  version that other dependencies still need (`chrono` and `humantime`)
  are recorded as accepted in `deny.toml`, with the reason. No format changes.
- The seller guide lists the engine versions signing and receipts are
  tested against: llama.cpp build 12366 and vLLM v0.34.0.

### Tested

- llama.cpp build 12366 behind the signing proxy (CPU, a 135M parameter
  Apache-2.0 model): `check-endpoint --require-signatures
  --require-receipt` passed, and streamed and non-streamed chat and
  `/v1/completions` responses all carried verifying receipts. A streamed
  chat completion reports usage only when the request sets
  `stream_options.include_usage` (or the seller turns on
  `--stream-usage inject`); otherwise the receipt says `-`.
- vLLM v0.34.0 (ROCm 10.0 wheel, an AMD Radeon RX 7900 XTX, a 0.5B
  parameter Apache-2.0 model) behind the signing proxy:
  `check-endpoint --require-signatures --require-receipt` passed 6 of 6
  challenges with 6 of 6 receipts through both the default proxy and the
  `--stream-usage inject` proxy. Non-streamed chat and `/v1/completions`
  and chat streamed with `include_usage` carried token counts and verified
  both `ts.response-sig/1` and `ts.response-sig/2`. Chat and completions
  streamed without `include_usage` verified with a receipt that says `-`
  for the counts, and the same streamed chat through the inject proxy
  carried counts. vLLM v0.34.0 behaves like llama.cpp build 12366 here.

## 0.3.2 (2026-11-15)

0.3.2 makes a fresh install work without hand editing, renames the
Flatpak app id for Flathub, and builds every release asset in CI,
including Windows ARM64 installers for Desktop.

### Fixed

- A fresh install follows the official Tensorseed catalog. With no config
  file, or a config that names no catalog of its own (for example one that
  only has the `[torrent]` settings Desktop writes), the CLI and Desktop use
  the official catalog: name `tensorseed`, publisher key
  `RWS4/z1UPQ4ezmjrcpKqDYpqyn5h1WUS2oDs1B73Dh91kVzzNIZd03xd` (key id
  `CE1E0E3D543DFFB8`), `https://catalog.tensorseed.dev/`, and the mainnet
  Chia store with strict chain checking. Desktop's Catalogs view no longer
  stops at "catalog.publisher_pubkey must be set". A `[catalog]` table,
  `[[catalogs]]`, `[[follow_lists]]`, `file.base_url`, or
  `chia.catalog_store_id` in your file (or a `TENSORSEED_CATALOG__*`,
  `TENSORSEED_FILE__BASE_URL`, or `TENSORSEED_CHIA__CATALOG_STORE_ID`
  variable) replaces the default, exactly as before.
- `catalog add` and `catalog follow-list follow` on such a config first
  write the official catalog into the file, so adding a catalog does not
  stop following the official one.
- `tensorseed doctor` reports a missing config file that follows the
  built-in official catalog as ok rather than a warning.

### Changed

- The Flatpak app id is now `dev.tensorseed.Tensorseed` (it was
  `dev.tensorseed.desktop`), because Flathub does not accept ids that end
  in `.desktop`. The metainfo, desktop file, and icons are renamed to
  match, the metainfo gains screenshots, branding colors, and release
  links, and a scalable icon is installed. The Flatpak build sets the
  Tauri identifier to the app id, so the single instance name stays under
  it; other builds keep `dev.tensorseed.desktop`.
- Upgrading from a 0.3.x Flatpak: the new id installs side by side with
  the old one. Config, keys, catalogs, and pulled models are shared,
  because both use the same `tensorseed` folders, but Desktop's own
  preferences (`desktop.json`) start fresh. Remove the old one with
  `flatpak uninstall dev.tensorseed.desktop` once the new one runs.
- `tensorseed gui` finds the Flatpak under either id.

### Added

- Windows ARM64 Desktop installers (NSIS and MSI) and a Windows ARM64 CI
  job for the CLI and Desktop. The in-app updater does not offer ARM64
  updates yet; install them by hand.
- Release builds in CI: a `v*` tag builds every unsigned release asset
  (CLI archives and packages, Desktop AppImage, `.deb`, `.rpm`, Flatpak,
  and the Windows installers), writes `SHA256SUMS`, and attests build
  provenance for each file. Signing and publishing stay on your signing
  machine (docs/RELEASING.md).
- A CI status badge in the README.

### Docs

- `@tensorseed/verify` 0.3.1 is on npm at
  <https://www.npmjs.com/package/@tensorseed/verify> (AGPL-3.0-or-later).
  Install with `pnpm add @tensorseed/verify` (or
  `npm install @tensorseed/verify`).
- docs/RELEASING.md describes the release steps.

## 0.3.1 (2026-11-14)

0.3.1 is a verified serving and catalog release. It adds signed follow
lists, claim expiry and revocation, a `check-claim` command, a verify-only
crate with a WebAssembly build and a JavaScript package, and an endpoint
check that no longer fails honest sellers. Tensorseed Desktop is 0.3.1
too; it gets the library changes and is the first version offered to
0.3.0 installs through the in app updater. Formats and commands may still
change before 1.0.

### Fixed

- `check-endpoint` no longer fails honest sellers. On one CPU host,
  0.3.0 passed an honest llama.cpp seller 1 run in 11 against its own
  reference set. llama.cpp logprobs change from run to run and with
  server state, a single-sample reference could leave one challenge over
  tolerance for every honest run, low-bit quantizations amplify the
  drift, and one failing challenge failed the run. With the changes
  below, 55 of 55 honest runs passed, and other quantizations, a smaller
  model under the claimed name, and tampered responses failed every run
  (docs/plans/verified-serving.md section 5.7.1).
- Release archives now ship every guide (SELL-INFERENCE.md,
  INTEGRATE-A-MARKETPLACE.md, and the references they link to, not only
  RUN-A-MIRROR.md and PUBLISH-A-CATALOG.md), plus CHANGELOG.md,
  CONTRIBUTING.md, and SECURITY.md. `just dist` fails when a shipped
  guide links to a file that was left out.
- `catalog info` no longer prints an empty publisher contact as
  `<>`: it shows the publisher name, contact, and policy URL on their own
  lines and says "none published" for an empty one. `catalog create` and
  `catalog update-info` warn when `publisher_name`, `publisher_contact`,
  or `publisher_policy_url` is empty.
- The claim hash is unambiguous: `ts.served-weights/1` claims must have
  their hashed fields in the one form Tensorseed writes, so hashing the
  received JSON (minus `claim_sha256`, `sig`, `signed`) always equals
  `claim_sha256`. An explicit `null` for `public_base_url`,
  `seller_wallet`, or `expires_at`, a missing `catalog.publisher_key_id`
  or `license.id`, and unknown fields inside `catalog`, `license`,
  `entrypoint`, or `files` (which 0.3.0 dropped without hashing) are now
  rejected with a message naming the field.
- The response skew window is configurable and bounded: `[verify]
  max_skew_secs` (default 300) sets it for `verify-response` and
  `check-endpoint`, `--max-skew` overrides it, and both take 1 to 604800
  seconds (7 days); anything else is an error (exit 2).
  `verify-response --at <RFC 3339>` checks a stored response as of the
  time it was received (JSON `checked_at`). The JavaScript package's
  `maxSkewSecs` has the same bounds.
- `verify-response` checks URLs, consistent with `check-claim`: a claim
  given as a URL must be the one published at its own `public_base_url`,
  and `--response-url <URL>` (the URL the request went to) must be under
  `public_base_url`. Either failure is the new error label
  `url_mismatch`. The WebAssembly build and `verifyResponse` take the
  same checks as `origin_url` / `originUrl` and `response_url` /
  `responseUrl`.
- `catalog export --catalog <name>` exports a catalog added with
  `catalog add` (by name or label), with its publisher's signatures, and
  `catalog export` without it uses the default subscription when
  `[[catalogs]]` is set, as `catalog info` does. 0.3.0 exported only the
  top-level `[catalog]` block.

### Added

- Signed follow lists (`ts.follow-list/1`, SPEC section 6.16): a
  publisher signed list of catalogs that a marketplace, a community, or
  one user can follow instead of adding each catalog by hand.
  `catalog follow-list create` writes one from the catalogs you follow,
  `sign` signs it with any minisign key (detached `.minisig`, trusted
  comment `ts.follow-list/1 name=<name> rev=<rev> sha256=<hex>`, and a
  new `rev` for every change), `verify` checks one from a URL or file,
  `follow` shows the `[[catalogs]]` changes and writes them with `--yes`,
  and `unfollow` drops a list and its catalogs. Followers pin the list
  key and the accepted `rev` and hash in `[[follow_lists]]`, so older or
  swapped lists are refused; a list only touches the entries it added,
  never your own, and key changes need `--allow-key-change`. The verify
  crate, the WebAssembly build, and `@tensorseed/verify`
  (`verifyFollowList`, `fetchFollowList`) check lists too.
- `reference-logprobs --samples N` (default 5): expected values are
  per-token medians over N passes (`generator.samples`).
- Set decision for `check-endpoint` (`ts.set-decision/1`): the run
  fails on any bad signature under a claim, on more than
  `--max-fail-fraction` failing challenges (default 0.25), or on a
  median deviation above `--max-median` (default 0.35 nats). Fewer than
  half scored is inconclusive. `--max-fail-fraction 0` keeps the 0.3.0
  rule. Reports gain `decision` and `tolerance_source`.
- `tensorseed calibrate-reference`: run a set repeatedly against your
  own server and write the observed spread and derived tolerances into
  the reference file (sealed by `set_hash`; the commitment gains
  `tolerance`). `check-endpoint` uses flags, then the calibration, then
  the defaults.
- `tensorseed check-claim <url-or-file>`: fetch a seller's
  `ts.served-weights/1` claim (from the well-known path, a URL, or a
  file) and check `claim_sha256`, the fields, the wallet signature, that
  `public_base_url` is where it was fetched, that its catalog is one you
  trust (default or added with `catalog add`) with the same publisher
  key, manifest, and files, no takedown, catalog freshness, and the
  commercial serving mark recomputed from the catalog's license. Text or
  `--json` (`ts.claim-check/1`); exit 0 pass, 1 fail, 2 inconclusive.
- Claim expiry: an optional `expires_at` in `ts.served-weights/1`,
  covered by `claim_sha256` and the wallet signature, set with
  `--expires-in` (1 hour to 400 days) on `claim-serving` and
  `serve-inference --sign`. `check-claim` fails an expired claim and warns
  on a claim without one (`--require-expiry` fails it). A response signed
  after `expires_at` fails with `claim_expired`. An expired claim is not
  reused, and the signing proxy refuses to start with one.
- Claim revocation (`ts.claim-revocations/1`): `tensorseed revoke-claim`
  signs an entry naming a claim, a time, and a reason with the claim's
  response key and/or the seller wallet (`--print-message`,
  `--wallet-sig`, `--no-response-key`), and adds it to `revocations.json`
  next to the claim. The signing proxy serves it at
  `/.well-known/tensorseed/revocations.json`. `check-claim` and
  `verify-response` fetch the list next to a claim read from a URL and
  take more with `--revocations`; a revocation in effect fails the claim
  and responses signed at or after it (`claim_revoked`), a future one
  warns, and `key_compromised` fails every response under the claim. A
  seller list that cannot be fetched or does not parse makes a passing
  `check-claim` run inconclusive (exit 2, a `revocation` warning), as in
  `check-endpoint`; `verify-response` stops with an error.
  Entries verify on their own, so lists can be merged and mirrored.
- `check-endpoint` honors revocations too: under a claim it fetches the
  seller's list (next to a claim read from its well-known path, else at
  the endpoint) plus `--revocations`, fails the run on a revocation in
  effect, warns on a future one, and makes a passing run inconclusive
  when the list cannot be read or does not parse. `--no-revocations`
  (also on `check-claim` and `verify-response`) skips the seller's list.
- `tensorseed-verify` is now the verify-only crate for verified serving
  as well as catalogs: claims, revocations, signed responses, manifest
  entries and file pages, and the pure `check-claim` logic, with no
  networking, torrent, or serving dependencies. With default features off
  (no minisign key generation) it builds for `wasm32-unknown-unknown`
  on its own. The CLI, Desktop, and the
  WebAssembly build share it; `tensorseed_app::signing` re-exports its
  types.
- WebAssembly: `tensorseed-wasm` exports `check_claim`, `verify_response`,
  `claim_signing_message`, `revocation_signing_message`,
  `recover_wallet`, and `CatalogVerifier.check_claim`.
- `npm/verify`: the `@tensorseed/verify` package (ES module for Node and
  browsers, typed) wrapping that build, with `checkClaim`,
  `checkClaimWithCatalog`, `openCatalog`, `checkEndpoint`, and
  `verifyResponse`. `checkEndpoint` merges the seller's list with yours
  and makes a passing verdict inconclusive when it cannot be fetched or
  does not parse (`noRevocations` skips it). Node tests run against
  vectors generated by the Rust crate. Built and tested with pnpm.
- CI checks the verify crate for wasm32 on its own and runs the npm
  package's Node tests.

### Compatibility

- New config keys `[[follow_lists]]` and `follow_list` in `[[catalogs]]`.
  0.3.0 refuses a config that has them, so remove them before going
  back to 0.3.0.
- `verify-response --claim <URL>` now fails with `url_mismatch` when the
  claim is not served at its own `public_base_url` (for example, a
  claim fetched from a local proxy). Pass the claim file instead.
- `--max-skew` above 604800 (7 days) or 0 is now refused. Use
  `verify-response --at` for stored responses instead of a huge window.
- No claim hash changes. Every claim Tensorseed has written already
  uses the one allowed form; a hand-written claim that used `null` for
  an optional field, left out `publisher_key_id` or `license.id`, or
  carried extra nested fields loaded in 0.3.0 and is rejected in 0.3.1.
- 0.3.0 reference files, commitments, and reports load unchanged; new
  fields are optional. Reference files written with `--samples` above 1
  or calibrated are rejected by 0.3.0 binaries.
- Claims without `expires_at` hash and verify exactly as in 0.3.0, so
  0.3.0 claims load unchanged and 0.3.0 binaries read new claims written
  without an expiry. A claim with `expires_at` is rejected by 0.3.0
  binaries (unknown field). There is no default expiry.
- `ts.claim-check/1` reports gain the `expiry` and `revocation` checks
  and the `expires_at` and `revoked` fields; `verify-response --json`
  gains `claim_expires_at` and `revocation_lists`, and the error labels
  `claim_expired` and `claim_revoked`. `ts.check-endpoint/1` reports
  gain an optional `revocation` object; 0.3.0 reports still load.
- In `ts.claim-check/1` an unreadable seller revocation list gives the
  existing `inconclusive` verdict with a `revocation` warning; no field
  is added, so 0.3.0 reports still load. `--no-revocations` accepts such
  a list.

### Docs

- docs/INTEGRATE-A-MARKETPLACE.md: `check-claim` (section 4),
  calibration and the set decision (section 6), checklist, exit codes,
  and gaps; expiry and revocation (section 4.8), `tensorseed-verify` in
  Rust (5.5), and `@tensorseed/verify` (5.6).
- docs/plans/verified-serving.md: expiry and revocation (section 3.4),
  the verifier crate and npm package (section 5.9).
- docs/SELL-INFERENCE.md: `--expires-in` and `revoke-claim`.

## 0.3.0

0.3.0 adds Tensorseed Desktop, an app for Linux and Windows that browses
the followed catalogs, checks every entry signature and the Chia anchor
natively, pulls models and datasets with visible progress, and seeds them
back. It shares one config, one job database, one library, and one seeder
with the `tensorseed` CLI on the same machine. The CLI is 0.3.0 too.
Formats and commands may still change before 1.0.

### Highlights

- Tensorseed Desktop: catalogs and entry pages with signature and anchor
  status, pull with progress, pause, resume, and cancel, a Downloads view
  shared with the CLI, a Library with verify, open, and delete, a
  Seeding view, a tray icon, settings for every `[torrent]` option, and
  Hugging Face sign in.
- One seeder per machine: `serve`, `tensorseed seed`, and Desktop share a
  lock, and Desktop attaches to a running `serve` to pause and resume its
  revisions.
- In app updates for the AppImage, MSI, and NSIS builds, signed with a
  separate updater key and installed only after you confirm.
- Default `download_dir` is a `tensorseed` folder in your Downloads
  folder.

### Download targets

The CLI archives and packages as in 0.2.0, plus Tensorseed Desktop as a
Linux .deb, .rpm, AppImage, and Flatpak bundle
(`Tensorseed.Desktop_0.3.0_x86_64.flatpak`; not on Flathub yet) and a
Windows MSI and NSIS installer. All are listed in `SHA256SUMS`, signed
with the release key (minisign, key id F5D2D3C4C27D459D). The Windows
installers are not Authenticode signed yet, so Microsoft Defender
SmartScreen shows "Windows protected your PC" on first run: choose
**More info**, then **Run anyway**, after checking the download against
`SHA256SUMS`. There is no macOS build. The Flatpak bundle needs the
GNOME 51 runtime from Flathub. Add the remote if you do not already
have it, then install the bundle:

```sh
flatpak remote-add --if-not-exists --user flathub https://flathub.org/remote-repo.flatpakrepo
flatpak install --user ./Tensorseed.Desktop_0.3.0_x86_64.flatpak
```

### Added and changed

- Tensorseed Desktop pull (M3.3): pulls run in process through the
  pipeline the CLI now shares (`tensorseed_app::pull_job`), with a
  progress bar (files, bytes, rate, the files in flight, and during the
  swarm step its bytes, peers, and rate), Pause, Resume, and Cancel
  (deletes partial downloads, keeps finished files), and file selection
  on the entry page. Each pull holds `.tensorseed/pull.lock` and keeps
  `.tensorseed/pull-pending.json` until it completes, so the CLI and
  Desktop never write one folder at once and either can resume the
  other's job. A Downloads view lists every job in the shared database,
  including ones running elsewhere and interrupted ones, with Resume and
  Discard. The local copies view is now the Library, with Verify, Open
  folder, and Delete (confirmed; refused while seeding or pulling). A
  pull stopped during the swarm step is recorded as paused, and cancel
  removes the swarm's unverified files.
- One seeder per machine (M3.4): `serve`, `tensorseed seed`, and Desktop
  take one lock next to the job database and refuse to start next to
  another seeder, naming it. `serve` has a control endpoint on
  `127.0.0.1` (random port, a random token in an owner only file) with
  status and per revision pause and resume; a pause from it survives
  restarts and shows as `paused: by the user` in `serve` status. Desktop
  has a Seeding view (its own copies with Pause, Resume, and Stop, or the
  attached `serve`'s revisions with Pause and Resume each and for all),
  and Pause all and Resume all in the tray and status bar include the
  attached `serve`. See "One seeder per machine, and Desktop" in
  `docs/RUN-A-MIRROR.md`.
- Hugging Face sign in for Desktop (M3.5): Settings shows the Hub user and
  where the token comes from, and Sign in checks a pasted token with the
  Hub before saving it in the same owner only file as `tensorseed hf
  login` (a rejected token leaves the saved login alone). Sign out
  removes that file only. The token is never logged or shown again.
- Windows Firewall rule for seeding, opt in and off by default: a checkbox
  in the NSIS installer's welcome page and a "Windows Firewall" page in
  the MSI add an inbound allow rule for the installed Tensorseed Desktop
  program, so peers can connect while it seeds. Uninstalling removes it;
  updates keep it. Without it, Windows asks the first time Desktop
  seeds.

- Tensorseed Desktop Flatpak (`desktop/flatpak/`): a manifest for
  `dev.tensorseed.desktop` on the GNOME 51 runtime that builds Desktop and
  the `tensorseed` CLI offline from vendored Cargo and pnpm sources
  (`update-sources.sh` regenerates them), with AppStream metadata, icons,
  a desktop file that handles `tensorseed://`, and the tray library from
  Flathub's shared modules (git submodule). Permissions are network,
  Wayland with X11 fallback, GPU, the tray watcher, and only Tensorseed's
  config, data, and downloads folders. Inside a Flatpak, Tensorseed reads
  the host's config directory (so Desktop and a host CLI share one
  config), pulls default to `tensorseed` under the download directory,
  Desktop skips its runtime scheme registration, and the tray icon is
  written where the host can read it. The 0.3.0 GitHub release includes
  the x86_64 bundle; it is not on Flathub yet.
- New tagline, "Download, seed, and serve AI models you can verify.", with
  "Get the exact model. Prove you're serving it." as the second line: in
  the README, on the website (title, description, hero), and in the CLI
  package description. Desktop, which does not serve yet, uses "Download,
  seed, and verify AI models" as its AppStream summary, desktop file
  comment, and package description until its serve control ships. The
  README and website intros now say that Tensorseed distributes verified
  weights and can optionally launch and vouch for an OpenAI compatible
  engine installed separately.
- Inference engines are documented as a separate install: the README
  (new Install section), the website, `docs/SELL-INFERENCE.md` (section 3,
  "Install an inference engine"), `docs/RUN-A-MIRROR.md`, the Desktop
  README (serving is CLI only; how to serve next to the Flatpak), the
  example config, and `serve-inference --help` and `sign-responses --help`
  say that Tensorseed does not bundle llama.cpp or vLLM, what each is
  for, how to install it per OS, and how Tensorseed finds it (`PATH`,
  `inference.llama_server` or `inference.vllm`, or
  `TENSORSEED_INFERENCE__LLAMA_SERVER` and `TENSORSEED_INFERENCE__VLLM`
  for one run). The missing engine error in `serve-inference`,
  `reference-logprobs`, and `claim-serving` now says the engine is not
  installed, how to install it, and links the guide; `doctor` mentions
  the guide too.
- Tensorseed Desktop copy status: local copies and the entry page label
  each copy as complete, partial, unsigned, or at another revision, with
  a one line reason and the copy's own commit, file count, and size on
  disk, instead of reporting a partial or unsigned copy as a failed
  verification. Verify checks such a copy against its own pull record by
  default, with **Verify against catalog** and **Complete this copy**
  (pull the missing files from the signed catalog) next to it. The
  catalog entry's signature and anchor status are never affected by a
  local copy.
- Tensorseed Desktop NSIS uninstaller: removes the
  `HKCU\Software\Tuned Chaos\Tensorseed Desktop` key it leaves behind
  (only its own values, so an installed MSI keeps its), which stops a
  later MSI install from reusing the old NSIS folder, and deletes the
  WebView2 profile when "Delete the application data" is ticked. Updates
  keep both. Config, data, pulled copies, and mirrors are never touched.
- Tensorseed Desktop updates: the AppImage, MSI, and NSIS builds check
  `latest.json` on the latest GitHub release at start (can be turned off
  in Settings) and from **Check for updates**, show the new version and
  its notes, and install only after you confirm, once the installer's
  signature verifies against the updater key (id `B81047C9B22BB400`,
  `keys/tensorseed-desktop-updater.pub`) and is bound to the announced
  version. The check fetches that one file and sends no telemetry. .deb,
  .rpm, and Flatpak installs never self update; Settings points to the
  package manager or Flathub instead. `scripts/make-latest-json` builds
  and verifies the feed from the signed installers. Updates are signed on
  the release machine (`TAURI_SIGNING_PRIVATE_KEY` and
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`), never in CI;
  `pnpm --dir desktop build:unsigned` builds without a key.
- Default `general.download_dir` is now a `tensorseed` folder in your
  Downloads folder instead of `.`, so a pull no longer lands wherever the
  command happened to run: `~/Downloads/tensorseed` on Linux (the XDG
  download directory, the folder the Flatpak can already see, so a
  Flatpak and a host CLI sharing one config use the same copies),
  `%USERPROFILE%\Downloads\tensorseed` on Windows (the Downloads known
  folder, so a moved Downloads folder is followed), and
  `~/Downloads/tensorseed` on macOS. A `download_dir` set in the config is
  used as written. `tensorseed doctor` warns when it is `.` or another
  relative path, and copies pulled under the old default stay where they
  are (move them, or reach them with `--dir` and `--out`). The example
  config no longer sets it.
- Workspace: `tensorseed-core` and `tensorseed-verify` declare
  `default-features = false` in `[workspace.dependencies]` and members
  that want the defaults ask for them, which Cargo 1.98 requires.

- Tensorseed Desktop (M3.2, `desktop/`): a tray icon (show or hide the
  window, live seeding and downloading counts and rates, pause all,
  resume all, quit); a settings view for every `[torrent]` option (caps,
  per torrent caps, peer and connection limits, uTP, SOCKS5, bind
  interface, ratio and time stop rules, scheduled limits) that validates
  with the CLI's loader and edits only `[torrent]` in the CLI's config
  file, keeping comments, other sections, and unknown keys; entry pages
  with the manifest, signature and chain anchor status, license and
  commercial mark, files and sizes, and pull, verify, and seed actions;
  a local copies view; and `tensorseed://` deep links (`catalogs`,
  `settings`, `entry/[model|dataset/]<org>/<name>?revision=&catalog=`)
  that only navigate, with single instance forwarding to the running
  window. Pull runs the `tensorseed` CLI for now; verify and seed run in
  process, one seeder per machine (Desktop will not start a second one
  next to a running `serve`). Linux packages get a desktop file with
  `%u` and `MimeType=x-scheme-handler/tensorseed`. See
  `desktop/README.md`.
- Tensorseed Desktop on Windows: `pnpm --dir desktop tauri build
  --bundles msi,nsis` makes unsigned MSI (per machine) and NSIS (per
  user) installers, tested on Windows 11 (install, deep links, single
  instance, close to tray, pull without a console window, verify, seed,
  settings, `tensorseed gui`, uninstall). The MSI gets a numeric version
  (`bundle.windows.wix.version`) and a pinned upgrade code. An installed
  Desktop no longer writes its own per user `tensorseed://` registration
  over the installer's, which an MSI uninstall left behind pointing at the
  removed program. Settings edits keep CRLF line endings. Desktop looks
  for the CLI in `~/.cargo/bin` on Windows too, and only in `/usr/bin` and
  similar on Unix.
- `tensorseed-app`: fix a Windows only clippy lint in the executable
  check.
- `tensorseed gui [TARGET] [--type] [--print-command]` opens Tensorseed
  Desktop, optionally at an entry or a `tensorseed://` link. It looks in
  `TENSORSEED_DESKTOP`, next to the CLI, on `PATH`, and in the standard
  install places for Linux (including AppImage and Flatpak), Windows,
  and macOS, and passes the config path along. If Desktop is not
  installed it says where it looked and where to get it, and exits 1.
  The CLI links no GUI code.
- Config: `TENSORSEED_CLI` and `TENSORSEED_DESKTOP` (binary locations
  for Desktop and `tensorseed gui`) are no longer read as config keys,
  so setting them does not break config loading.
- Response signing (`docs/plans/verified-serving.md` sections 3, 5.1,
  and 5.8). `tensorseed response-key create|show` makes an Ed25519
  response key in an owner-only `response-key.json` next to the config
  and prints only the public key; the secret is never printed, logged,
  or taken as an argument. `tensorseed claim-serving <dir|org/name>`
  verifies the copy and writes the `ts.served-weights/1` claim (response
  public key, manifest hash, repo, revision, file, engine and version,
  endpoint, optional `--wallet` as plain data, `claim_sha256`) and prints
  the exact EIP-191 message; `--sig 0x...` checks that a signature made
  in the seller's own wallet recovers to that wallet and attaches it.
  Tensorseed holds no wallet keys. `tensorseed sign-responses` (and
  `serve-inference --sign`, which moves the runtime to a private loopback
  port) runs a signing proxy on `127.0.0.1:8090` that forwards requests
  and buyer headers unchanged, uses or mints `X-Tensorseed-Request-Id`,
  signs every JSON response with the `X-Tensorseed-*` headers over the
  canonical `ts.response-sig/1` digest, ends event streams with a signed
  SSE comment line, and serves the claim at
  `/.well-known/tensorseed/served-weights.json`.
  `tensorseed verify-response` checks a saved response (headers and body,
  or a stream) against a claim: signature, body hash, model, request id,
  claim hash, and timestamp skew. `check-endpoint` verifies signatures
  when the endpoint serves a claim or `--claim` is given (an unsigned or
  badly signed answer fails its challenge), takes
  `--require-signatures` and `--max-skew`, and reports per-challenge
  signature status and a summary. `serve-inference` without `--sign`
  still writes `ts.served-weights/0`.
- `tensorseed reference-logprobs <dir|org/name>` generates a
  `ts.reference-logprobs/1` file for logprob challenges (the first two
  commands of `docs/plans/verified-serving.md`). It verifies the copy
  against the signed manifest first, then runs the same llama.cpp or vLLM
  launch as `serve-inference` on a private loopback port (or uses
  `--endpoint` for a running server), asks each challenge with fixed
  decoding, and records the expected chosen token and top-k logprobs.
  The file is bound to the manifest hash, revision, entrypoint file and
  its SHA-256, runtime, and engine version, and sealed by `set_hash`
  (SHA-256 of the canonical JSON without `set_hash`, with a random salt).
  Prompts come from `--prompts` (chat or completions) or the published
  generator `ts.challenge-gen/1` with a random or given seed.
  `--commitment` writes the public `ts.reference-logprobs-commitment/1`
  without prompts; the secret file is written owner-only. llama.cpp
  reference runs send `cache_prompt: false` so values come from a full
  prefill.
- `tensorseed check-endpoint <base_url> --reference <file>` sends a
  sampled subset of challenges (`--sample`, reproducible with
  `--sample-seed`) with bounded `--concurrency`, a per-request `--timeout`,
  and an optional API key read from `--api-key-env`. It parses both the
  chat (`logprobs.content[].top_logprobs`) and legacy completions logprob
  shapes, compares within `--max-mean-abs` (0.5 nats) and
  `--max-token-abs` (2 nats), repeats failing challenges (`--repeats`, 3),
  and reports pass, fail, inconclusive, or unsupported per challenge and
  overall. Exit 0 pass, 1 fail, 2 inconclusive or unsupported. `--json`
  prints `ts.check-endpoint/1`. No signing, attestation, or marketplace
  code is included.
- Commercial serving marks: every catalog entry gets a derived
  `commercial_serving` value (`allowed`, `restricted`, `forbidden`, or
  `unknown`) with a short note, computed on the client from the license id
  and class already in the catalog. Nothing in the signed catalog format
  changes. One mapping table (`tensorseed-core` `commercial`) feeds the
  CLI, the explorer (through the wasm bindings), and Desktop. `list` shows
  the mark on every row and takes `--commercial` (allowed or restricted),
  `--commercial-serving <mark>`, and `--json` (`ts.list/1`); `show` prints
  the mark on stderr; the explorer and the shared `EntryList` show a badge
  and a filter. Every surface says the marks are not legal advice.
- `tensorseed serve-inference <dir|org/name>` serves a verified local copy
  through an OpenAI compatible runtime: llama.cpp (`llama-server`) for
  GGUF, vLLM for safetensors. It re-hashes the copy against the signed
  manifest and refuses to serve on any mismatch, an unsigned manifest, or a
  takedown; refuses `forbidden` licenses unless `--i-have-rights`, and warns
  on `restricted` and `unknown`; waits for `/v1/models`; prints the base URL
  and model id; and writes an unsigned, versioned
  `.tensorseed/served-weights.json` (`ts.served-weights/0`), a placeholder
  for a signed weights statement whose format is not decided yet. New
  `[inference]` section (binary paths, host, port, extra arguments, an API
  key variable passed as `LLAMA_API_KEY` or `VLLM_API_KEY`, ready timeout);
  `--print-command` prints the exact command. No runtime is bundled. The
  logic is in `tensorseed-app` for Desktop. `doctor` checks `[inference]`
  when it is present. Guide: `docs/SELL-INFERENCE.md`.
- `pull --include` no longer leaves empty placeholder files for unselected
  paths (the torrent engine created them), and `verify` reports such
  placeholders left by older pulls as skipped instead of failing.
- `tensorseed doctor` is implemented. It checks the config, each followed
  catalog (reachable, head signature, Chia anchor), the published mirror
  list and whether the mirrors answer, where the Hugging Face token comes
  from (never the token itself), storage credentials by variable name, the
  torrent and `serve` ports, free disk space, and that the download, DHT,
  and state paths are writable. Each check reports ok, warn, or fail; exit
  code 1 when any check fails. `--json` prints a `ts.doctor/1` report,
  `--offline` skips network checks, and every network check has a timeout
  (`--timeout`, default 15 seconds). The checks live in `tensorseed-app` so
  Desktop can show them.
- Windows: paths are built per component and config paths are normalized
  to native separators, so `pull` and other commands no longer print mixed
  paths like `C:/Users/x/downloads\datasets\openai/gsm8k`. Linux and macOS
  paths and on-disk layout are unchanged. On Windows, an interrupted `pull`
  started by an older build into such a mixed path restarts its job record
  instead of resuming (files already downloaded are still reused).
- Standard torrent options in `[torrent]` (documented in SPEC 7.1 and
  the example config). Defaults keep today's behavior.
  `download_limit_kbps` (pull and seed; it was always unlimited before),
  `max_peers_per_torrent`, `torrent_upload_limit_kbps` and
  `torrent_download_limit_kbps` per torrent, `utp` for pull and seed,
  `proxy_url` (SOCKS5), `bind_interface` (Linux and macOS),
  `concurrent_init_limit`, seeding stop rules `seed_ratio_limit`,
  `seed_time_limit`, and `seed_limit_action` (`pause` or `remove`; files
  are never deleted), and `[torrent.alt_speed]` with day of week and
  local time windows, applied live. `pull` and `seed` take
  `--download-limit`, `--upload-limit`, and `--max-peers`; `seed` also
  takes `--ratio-limit` and `--seed-time` and exits once every torrent
  reached a limit. `serve` applies the stop rules per revision across
  restarts (`seed_stats` in `serve-state.json`, overridable in
  `[serve]`), follows the schedule unless `serve.alt_speed = false`, and
  applies `serve.download_limit_kbps` to background fetches too. There is
  no global connection cap and no protocol encryption setting, because
  librqbit 9.1 implements neither.
- `tensorseed catalog update-info` rewrites the signed catalog info
  (`ts/v1/catalog`) from the config, so a publisher can set or change
  `publisher_contact`, `publisher_policy_url`, webseed bases, and trackers
  after `catalog create`. `--dry-run` shows the current and proposed values
  without signing.
- mirror.tensorseed.dev landing and not found pages (`site/mirror/`).
- New `tensorseed-app` library crate (groundwork for Tensorseed Desktop in
  0.3.0): config, catalog access and chain check, mirror ranking, torrent
  helpers, manifest resolution, and Hugging Face login state moved out of
  the CLI. No change to CLI commands, flags, or output.
- New `ui/` package (`@tensorseed/ui`): the explorer's entry list, status
  banner, command box, theme toggle, types, formatting helpers, and theme,
  shared with Tensorseed Desktop. The explorer looks and behaves the same.
- Tensorseed Desktop scaffold (`desktop/`, Tauri 2, not released yet): a
  window that lists the followed catalogs from the shared config and shows
  a catalog's entries, synced through the same chain check as
  `tensorseed list`, with each entry signature verified natively. Built
  outside the root Cargo workspace, so CLI builds are unaffected. No
  updater and no telemetry.

## 0.2.0

Tensorseed mirrors open Hugging Face models and datasets for preservation.
0.2.0 lets one client follow several signed catalogs at once and adds a
browser explorer at [explore.tensorseed.dev](https://explore.tensorseed.dev)
that verifies the catalog signature and its Chia anchor without installing
anything. Formats and commands may still change before 1.0.

### Highlights

- Multi-catalog: follow several signed, chain-anchored catalogs with
  `[[catalogs]]` or `tensorseed catalog add`. Revisions that agree across
  catalogs share one swarm, and `list` shows how many catalogs agree.
- Catalog explorer at explore.tensorseed.dev: browse and search the
  official catalog, open an entry, and check the minisign signature and
  the Chia DataLayer anchor in the browser (WebAssembly built from the
  same Rust verification code as the CLI). Add another catalog by URL,
  key, and store id to compare.
- Default download order is the BitTorrent swarm, then Hugging Face, then
  HTTP mirrors, configurable with `[fetch] source_order`.
- `tensorseed hf login`, `logout`, and `status`, and automatic reuse of an
  existing Hugging Face CLI token.
- `pull --include` and `--exclude` globs for partial pulls.
- `.deb` and `.rpm` packages, shell completions, and man pages.

### Download targets

The same five archives as 0.1.0 (Linux x86_64 and ARM64 static musl,
Linux x86_64 glibc 2.17, Windows x86_64, Windows ARM64), signed source
archives (`tensorseed-0.2.0-src.tar.gz` and `.zip`), and new `.deb` and
`.rpm` packages for x86_64 and aarch64. All are listed in `SHA256SUMS`,
signed with the release key (minisign, key id F5D2D3C4C27D459D).

### Added

- Read-only catalog explorer (`explorer/`, Svelte 5, TailwindCSS,
  DaisyUI, built with pnpm, no third party scripts) deployed at
  explore.tensorseed.dev. It verifies the catalog with a WebAssembly
  build of `tensorseed-verify` (`tensorseed-wasm`), shows chain status,
  per-entry files, hashes, licenses, and torrent details, and has a
  "use another catalog" form with agreement across catalogs.
  Catalog signature and chain checks moved into the `tensorseed-verify`
  crate so the CLI and the explorer share one implementation.
- `tensorseed pull --include GLOB` and `--exclude GLOB` (repeatable) select
  files by path. Globs use the same rules as `serve` (`*` matches any
  run of characters, including `/`). `--exclude` wins when both match.
  The swarm uses librqbit `only_files`; HTTP mirrors and the Hub use the
  same filter. `pull.json` records the full file list plus `skipped` and
  `unselected`. `verify` on a partial pull passes when selected files
  match; missing unselected files fail only with `--strict`. `serve` and
  `--seed-after` seed the selected subset with `only_files`, and do not
  announce missing files as a complete torrent.
- Default download order is the BitTorrent swarm, then Hugging Face,
  then HTTP mirrors. `[fetch] source_order` is a list of `"swarm"`,
  `"hub"`, and `"mirrors"` (validated, no duplicates) and applies to
  `pull` and `serve` auto-fetch. `--no-swarm`, `--swarm-only`, and
  dead-mirror memory are unchanged. A 401, 403, or 404 from the Hub
  falls through to the mirrors without marking the host dead.
- Hugging Face tokens are also loaded from `tensorseed hf login` and from
  the Hugging Face CLI (`HF_TOKEN_PATH`, `$HF_HOME/token`, or
  `~/.cache/huggingface/token`). Resolution order: `token_env`, then
  `token_file`, then the tensorseed login file, then the CLI token.
  `tensorseed hf login` reads a token from a hidden prompt or stdin and
  writes `~/.config/tensorseed/hf_token` (0600 on Unix, a user-only ACL
  on Windows). `hf logout` removes that file. `hf status` calls
  whoami-v2 and prints the username and token source, never the token.
- `just dist-packages` builds `.deb` and `.rpm` packages (x86_64 and
  aarch64) from the static musl binaries with nfpm. Each package
  installs `/usr/bin/tensorseed`, a disabled `tensorseed-serve` systemd
  unit running as the `tensorseed` system user, and
  `/etc/tensorseed/tensorseed.toml.example` (copied to `tensorseed.toml`
  on first install). `just dist` includes the packages in SHA256SUMS.
- `tensorseed completions <shell>` prints a bash, zsh, fish, or PowerShell
  completion script. `just generate-docs` also writes man pages
  (`tensorseed.1` and one page per subcommand). Linux packages install
  bash, zsh, and fish completions (fish to
  `/usr/share/fish/vendor_completions.d`) and the man pages to
  `/usr/share/man/man1`. Release tarballs and zip archives include
  `completions/` and `man/`.
- Follow several catalogs at once with `[[catalogs]]` (name, label,
  publisher key, store id, base URL, chain check, optional priority).
  A config with no `[[catalogs]]` still uses the top-level `[catalog]`,
  `[file]`, and `[chia]` block as the sole subscription. Revisions are
  keyed by Hugging Face repo and commit; agreeing hashes share one swarm
  and can use every agreeing catalog's HTTP sources. `list` prints
  "N of M catalogs agree". The same repo and commit with different
  hashes is a hard error unless `--catalog` is given. Tombstones are per
  catalog: a revision remains pullable and seedable if another
  subscription still lists it. `serve` seeds a revision that is on disk
  and still valid in at least one non-tombstoned subscription.
  `tensorseed catalog list`, `catalog add`, and `catalog remove` manage
  subscriptions; `catalog info` and `catalog chain-status` accept
  `--catalog`.

### Fixed

- The BitTorrent DHT binds IPv4-only when the configured listen address is
  IPv4, and stores its routing table under Tensorseed's data directory
  (`%LOCALAPPDATA%\tensorseed\dht.json` on Windows). A previous default
  used librqbit's dual-stack `[::]` bind and its own cache path, which
  failed to start the engine on Windows and aborted `pull` before HTTP
  sources could run. If the engine still fails to start, `pull` now
  falls back to HTTP unless `--swarm-only` is set.

## 0.1.0

Tensorseed mirrors open Hugging Face models and datasets for preservation.
A signed catalog lists each mirrored revision (files, sizes, SHA-256
hashes, license, and the Hugging Face commit). The catalog is anchored on
Chia DataLayer, and clients check the signed file catalog against the
chain. Downloads use the BitTorrent swarm first; HTTP mirrors and Hugging
Face are failover.

This is an early release. The software works today for pulling, verifying,
and seeding, and we are looking for volunteer seeders. Formats and
commands may still change before 1.0.

### Highlights

- Strict chain checking is the default once a store id is set:
  `tensorseed catalog chain-status` reports whether the file catalog
  matches the on-chain head.
- `tensorseed pull` uses the BitTorrent swarm first. HTTP mirrors and
  Hugging Face fill only what the swarm cannot deliver. If no peer
  connects within about 30 seconds, or the download stalls for a minute,
  the client switches to HTTP. Pulls are outbound only and do not keep
  seeding unless you pass `--seed-after`.
- Dead HTTP mirrors are remembered. A connect failure or repeated
  transient failures marks an origin dead for later files and later runs,
  with a one hour cooldown by default (`[fetch] dead_mirror_cooldown_secs`).
  After the cooldown it is retried automatically. `--retry-dead-mirrors`
  retries immediately. A 404 for one file does not mark the host dead.
  If every HTTP source for a file is marked dead, the client tries them
  anyway.
- Seeding is opt in per item. Pull the repos you care about, then run
  `tensorseed serve` to share them. The daemon does not download the rest
  of the catalog unless you turn on auto-follow.
- Windows uses standard directories (`%APPDATA%\tensorseed` for config,
  `%LOCALAPPDATA%\tensorseed` for data).
- Anyone can run an independent catalog (own publisher key, own Chia
  store, own host). See [docs/PUBLISH-A-CATALOG.md](docs/PUBLISH-A-CATALOG.md).
  Nobody but the official publisher can write to the official
  tensorseed.dev catalog. Following several catalogs in one process is
  planned for 0.2.0. To request a repo in the official catalog, open a
  "Request a catalog mirror" issue (gated and restricted-license repos
  are refused).

### Download targets

Prebuilt archives:

- Linux x86_64, static (`x86_64-unknown-linux-musl`)
- Linux ARM64, static (`aarch64-unknown-linux-musl`)
- Linux x86_64, glibc 2.17 (`x86_64-unknown-linux-gnu`)
- Windows x86_64 (`x86_64-pc-windows-gnu`)
- Windows ARM64 (`aarch64-pc-windows-gnullvm`); the file format is
  confirmed, but this build has not been run on ARM Windows hardware

There is no macOS build. macOS users can build from a checkout with
`cargo build --release` or `cargo install --locked --path crates/tensorseed-cli`
(Rust 1.87 or newer), or from GitHub with
`cargo install --locked --git https://github.com/TunedChaos/TensorSeed`.

Signed source archives (`tensorseed-0.1.0-src.tar.gz` and
`tensorseed-0.1.0-src.zip`) were added to this release after the initial
publication. They contain the tracked files from tag `v0.1.0`, are listed
in `SHA256SUMS`, and are signed with the same release key.

### Verify a release

Release archives ship with `SHA256SUMS` and `SHA256SUMS.minisig`, signed
by the release key (minisign, key id F5D2D3C4C27D459D). This is not the
catalog publisher key. Do not verify binaries with the catalog key.

```text
RWSdRX3CxNPS9Vl1JNjDnZ04OmM/3xrfp9vqG5FO8TNpK8Sbg6ENAI4P
```

```sh
minisign -Vm SHA256SUMS -P RWSdRX3CxNPS9Vl1JNjDnZ04OmM/3xrfp9vqG5FO8TNpK8Sbg6ENAI4P
sha256sum -c --ignore-missing SHA256SUMS
```

The public key file is also published as `tensorseed-release.pub` (and in
`keys/tensorseed-release.pub` in the repository).

### Known limitations

- `pull` downloads whole revisions. A file the swarm left partial is
  currently fetched again in full over HTTP.
- A client follows one catalog per config file. To follow a third party
  catalog, use a separate config and `--config`.
- Catalog and on-disk formats may change before 1.0.
- `takedown` and `doctor` still print "not implemented yet".
