# Draft: multi-chain claims, usage receipts, and attestation (0.4.0 plan)

Status: **decisions recorded 2026-12-02**. Nothing in this plan is built.
Field names, command names, header names, and schema strings below are
proposals, not released formats, except where a decision in [section
9](#9-decisions-2026-12-02) freezes one. Items 1 and 3 change wire
formats that today are versioned `/1`; the compatibility rules in
section 2 decide how.

Publisher: Tuned Chaos. License: AGPL-3.0-or-later.
Written against Tensorseed 0.3.2 (release branch `release-0.3.2`,
`3027fe2`). Decisions in section 9 were recorded on 2026-12-02.

This plan extends [verified-serving.md](verified-serving.md) and the
shipped guides [SELL-INFERENCE.md](../SELL-INFERENCE.md) and
[INTEGRATE-A-MARKETPLACE.md](../INTEGRATE-A-MARKETPLACE.md). It keeps
Tensorseed's rules: no marketplace code, no wallet keys, no dependency on
any payment rail or token, offline-verifiable formats, and no chain
required to check a claim. Chains and standards are named only as generic
examples of a class (for example ed25519 wallets, EIP-191 wallets, EAS).

---

## 1. Summary

Four changes, in the order they should land:

| # | Change | Release | Effort | Breaks old verifiers? |
|---|---|---|---|---|
| 1 | Chain-tagged seller wallets and ed25519 message signing in claims | 0.4.0 | 3 to 5 days | Only for claims that use a new wallet form; every existing claim keeps its exact bytes and hash |
| 3 | Signed usage receipt, `ts.response-sig/2`, sent next to the existing v1 signature | 0.4.0 | 5 to 8 days | No (v1 signature stays, v2 is additive) |
| 2 | Chain-neutral attestation record with per-chain encoders; `attest-serving` built on it, EAS first | 0.4.1 | 7 to 10 days (includes building `attest-serving`, which does not exist yet; the neutral layer is about 3 of those days) | No (new command, no format change) |
| 4 | Hardware attestation tier | Later, not scheduled | Weeks, and needs hardware | Not designed here |

Numbering follows the request that asked for this plan, not the build
order. The build order is 1, 3, 2, 4.

Decided design (2026-12-02; full record in [section 9](#9-decisions-2026-12-02)):

- **Claims stay `ts.served-weights/1`.** Extend the grammar of
  `seller_wallet` and `sig.alg` additively. Do not introduce `/2` now.
  Section 2 states the rule for when `/2` becomes necessary.
- **The 0.4.0 wallet registry is bare EVM plus one ed25519 family.**
  Other families are added later on request, as a list entry plus test
  vectors, with no format change (decision 2). Message signing in 0.4.0
  is raw only; a wrapped off-chain format is a planned follow-up after a
  real device test (decision 3).
- **Receipts are dual-signed by default.** The proxy emits the v1
  signature unchanged and a v2 receipt beside it, so every deployed
  verifier keeps working. v1 is deprecated in 0.4.0 and is dropped only
  in a future major release, with advance notice in the changelog
  (decision 4). `--receipts v2` remains available for sellers who know
  all their integrators are on 0.4.
- **Response signatures use `verify_strict` for both v1 and v2** in
  0.4.0, with test vectors for the rejected cases and a changelog note
  (decision 9).
- **Receipts attest what the seller says it served, not that it is true.**
  Usage numbers are checked against the response body, never taken on
  faith, but a seller can still lie about what its engine counted. A
  later optional `check-usage` recount tool is not in 0.4.0 (decision 7).
- **Attestation is a neutral record plus encoders.** The record is derived
  from the claim. EAS on Base stays first class. The `json` encoder is
  the only non-EVM path at first; a chain-specific encoder is built when
  the first real integrator asks (decision 8). Encoders live in a new
  workspace crate, `tensorseed-attest`, published to crates.io only once
  the trait settles after 0.4.1 has seen real use (decision 10).
- **The EAS schema is registered on Base by the maintainers** from a
  dedicated project wallet, signed on their own machine, before 0.4.1 is
  tagged. The schema UID is deterministic and is computed and embedded
  as a constant when the encoder is built. A claim's `expires_at` maps
  to EAS `expirationTime` (none means none); the schema itself has no
  `expiresAt` field (decisions 1 and 5).
- **Hardware attestation stays a later phase** with explicit
  preconditions (section 6). There is no spike in this plan; the work is
  revisited when a buyer or marketplace asks (decision 12). It does not
  delay 0.4.0 or 0.4.1.

- **No plugin system in 0.4.0 or 0.4.1.** Wallet signatures, claim
  hashes, and attestation encoding stay compiled in, pinned to test
  vectors, and audited. After 0.4.1, two later options are recorded in
  [section 10](#10-future-extension-points): restricted Rhai policy hooks,
  linked to editors only through a versioned `ts.policy-host/1`
  contract, and sandboxed WebAssembly encoder plugins once the trait
  has settled (decision 10). Cryptography and verification always stay
  native.

Ship 0.4.0 with items 1 and 3 together, plus strict verification (one
verifier upgrade for integrators), then 0.4.1 with item 2 (decision 11).

---

## 2. Versioning and compatibility rules

### 2.1 What "old verifier" means

Tensorseed 0.3.0 to 0.3.2 and `@tensorseed/verify` 0.3.x (and any
reimplementation of the documented format). Facts about them, from the
code:

- `ServedClaim` is `#[serde(deny_unknown_fields)]`
  (`crates/tensorseed-verify/src/claim.rs`), so any new field in a claim
  is rejected.
- `ServedClaim::verify` requires `seller_wallet` to be `0x` and 40
  lowercase hex, and `sig.alg` to be exactly `eip191`.
- `ts.response-sig/1` verification (`response.rs`) reads six fixed
  headers; an SSE stream is split at the last `: ts.response-sig/1 `
  marker (`split_sse_trailer`). Unknown extra headers are ignored. An
  extra SSE comment line before the v1 trailer line is part of the bytes
  the v1 trailer hashes, which is valid.

So: **old verifiers fail closed** on anything new in a claim, and
**ignore** anything new in response headers. That asymmetry drives the
design.

### 2.2 Claim format: extend `/1` or introduce `/2`

| | Extend `/1` (additive grammar) | New `ts.served-weights/2` |
|---|---|---|
| Existing claims | Unchanged bytes, unchanged `claim_sha256`, still verify everywhere | Still valid as `/1`; sellers rewrite only when they want new features |
| New wallet forms | Old verifiers reject with a clear error (`seller_wallet must be 0x ...`); never silently treated as unsigned | Old verifiers reject on the schema string; same fail-closed result |
| Verifier code | One parser, a wider wallet grammar | Two parsers kept for the life of 1.x (hash rules, message prefix, revocation matching) |
| Response signatures and revocation lists | Unchanged (they name a claim by `claim_sha256`) | Unchanged in shape, but integrators must accept both schemas in every code path |
| Docs and test vectors | One format with a registry of wallet kinds | Two formats to document, plus migration prose |
| Use of the "may still change before 1.0" notice | Consistent with it; no promise broken | Not needed |

**Recommendation: extend `/1`.** The change adds grammar values that old
verifiers already reject safely, and it never changes how an existing
claim is hashed. A `/2` would be correct only if we needed to change what
an existing field means or how existing claims hash.

**Rule to record in the spec (new, applies from 0.4.0):** a change needs
`/2` when it (a) alters the canonical hash of a claim that old verifiers
accept today, (b) changes the meaning of an existing field, or (c) adds a
field that old verifiers would silently ignore but that a relying party
must not ignore. Adding a value to an existing field that old verifiers
already reject is not a version change. Nothing in this plan hits (a) to
(c).

### 2.3 Response signature format: dual-sign

`ts.response-sig/2` is a new signed message with its own schema line, so a
v2 signature can never verify as v1 or the reverse. The proxy emits both
by default (section 4.5; decision 4). Old verifiers read the v1 headers
and trailer exactly as before. New verifiers may require v2. v1 is
deprecated in 0.4.0 and is dropped only in a future major release, with
advance notice in the changelog. Both v1 and v2 signature checks use
`verify_strict` in 0.4.0 (decision 9).

### 2.4 Release numbering

0.4.0 for items 1 and 3 plus strict verification (they extend formats),
0.4.1 for item 2 (a new command that adds no format) (decision 11).
`@tensorseed/verify` moves to 0.4.0 with the same Rust code. The tool is
0.x, so a minor bump may carry format extensions, and the changelog says
plainly which old verifiers still work, that v1 signatures are deprecated,
and that `verify_strict` is now required.

### 2.5 Compatibility matrix

| Seller output | 0.3.x verifier | 0.4.x verifier |
|---|---|---|
| EVM-wallet claim, v1 responses | Works | Works, hash identical |
| EVM-wallet claim, v1 plus v2 responses | Works (ignores v2) | Works, can require v2 |
| Claim with a chain-tagged wallet | Rejected with an explicit wallet error | Works |
| Claim without a wallet, v1 plus v2 | Works | Works |
| Stream with v2 trailer line before the v1 trailer line | Works (v2 line is inside the v1 hashed bytes) | Works |

---

## 3. Item 1: chain-tagged seller wallets and ed25519 message signing

### 3.1 Goal

A seller whose wallet is not an EVM account (for example an ed25519
wallet) can bind a claim to that wallet, and a verifier can check it,
without Tensorseed ever holding a wallet key and without changing how any
existing claim hashes.

### 3.2 Current state

- `seller_wallet`: `Option<String>`, `0x` plus 40 lowercase hex, enforced
  by `normalize_wallet` and a check in `ServedClaim::verify`
  (`crates/tensorseed-verify/src/claim.rs`, around lines 219 and 363).
- Signature: `ClaimSig { alg, value }` with `alg == "eip191"` only;
  `recover_eip191` recovers an address and compares (lines 150, 398 to
  411, 596).
- Message signed: `claim_message(claim_sha256)` =
  `"tensorseed served-weights/1:\n" + claim_sha256` (line 46, 581).
- `seller_wallet` is inside the hash, `sig` and `signed` are outside it.
  That matters below: the wallet string (including any chain tag) is
  hashed, so a signature made for one wallet identity cannot be replayed
  as another.
- Revocations use the same wallet and alg rules (`revocation.rs` lines 77
  to 212: `wallet_sig`, `attach_wallet_sig`, alg must be `eip191`).
- Consumers: `claim-serving`, `serve-inference --wallet`,
  `revoke-claim` (`crates/tensorseed-cli/src/signing.rs`,
  `crates/tensorseed-app/src/signing.rs`), `check-claim`
  (`--require-wallet-sig`, `--expect-wallet`), the wasm exports
  `claim_signing_message`, `revocation_signing_message`, `recover_wallet`
  (`crates/tensorseed-wasm/src/serving.rs`), and the npm package
  (`npm/verify/index.d.ts`).
- Tensorseed Desktop depends on `tensorseed-app` but has no claim or
  wallet UI (no matches under `desktop/src` or `desktop/src-tauri/src`).
  No Desktop change is needed beyond rebuilding.

### 3.3 Design

**Wallet grammar (one canonical form per wallet).**

```
seller_wallet = evm_wallet | tagged_wallet
evm_wallet    = "0x" 40*LOWERHEX                 ; unchanged, implies kind "evm"
tagged_wallet = namespace ":" address
namespace     = 3 to 8 chars of [a-z0-9-]        ; a registry key, section 3.4
```

The EVM form stays bare. `eip155:0x...` is **not** accepted as an
alternate spelling: the 0.3.1 rule that every hashed field has one allowed
form (so two readers cannot disagree about a hash) applies here too. An
unknown namespace is a parse error, not a warning, so old and new
verifiers cannot be made to disagree silently.

**Wallet kinds are a small closed registry in the verify crate**, each
entry fixing: how the address is written and validated, which signature
algorithms it accepts, and exactly what bytes are signed. First entries:

| Namespace | Address form | `sig.alg` | Signed bytes | `sig.value` form |
|---|---|---|---|---|
| (bare `0x`) | `0x` and 40 lowercase hex (secp256k1, keccak address) | `eip191` | EIP-191 `personal_sign` over `claim_message` (unchanged) | `0x` plus 65 bytes as hex (unchanged) |
| `solana` (an ed25519 wallet family; used as a generic example) | Base58 of the 32 byte ed25519 public key. Must decode to exactly 32 bytes and re-encode to the same string | `ed25519` | The UTF-8 bytes of `claim_message(claim_sha256)`, signed raw (what a browser wallet's "sign message" call returns) | 128 lowercase hex (64 bytes). The CLI also accepts base58 or base64 on input and normalizes |

Those two entries are the 0.4.0 registry (decision 2). Further namespaces
(other ed25519 or non-EVM wallet families) are added later on request, by
a registry entry, a test vector set, and a doc row, with no format change.
The registry is code, not configuration, so a claim cannot make a verifier
trust an algorithm it does not know.

**Raw versus wrapped messages.** Some hardware wallets only sign messages
inside a chain-specific off-chain wrapper. 0.4.0 supports raw signing
only (decision 3). A second alg in the same registry entry (for example
`ed25519-offchain`) is a planned follow-up, added only after a
conformance check against that wallet family's published format and a
test on a real device.

**Verification.** `ServedClaim::verify` dispatches on
`(wallet kind, sig.alg)`. For ed25519 it uses `verify_strict` in
`ed25519-dalek` (rejects small-order public keys and non-canonical `s`),
so signature malleability and weak keys cannot produce a second valid
signature. Unlike EIP-191 there is no recovery step: the wallet string
carries the public key.

**What the signature binds.** The signed message is
`claim_message(claim_sha256)`; `claim_sha256` covers `seller_wallet`
including its namespace, and the message prefix is unchanged. So a
signature by key K for wallet `solana:K` does not verify for `0x...` or
for `othernamespace:K`.

**No new claim field.** Considered and rejected: a separate
`wallet_chain` field. It would be an unknown field for old verifiers
(still fail closed), but it splits one identity across two hashed fields
and invites mismatches. The tagged string is one value.

**Revocations** reuse the identical wallet grammar and `wallet_sig`
(`ts.claim-revocations/1`), with the revocation message already defined in
`revocation.rs`. Same dispatch function, no new revocation fields.

**Reports.** `ts.claim-check/1` and `ts.check-endpoint/1` reports gain an
additive `wallet_kind` string next to the existing wallet fields.
Consumers that ignore unknown output keys are unaffected.

### 3.4 Exact format changes

- `seller_wallet`: the grammar above. `normalize_wallet` is replaced by
  `parse_wallet(s) -> Wallet` returning a canonical string and kind;
  the hashed form is the canonical string. Uppercase `0X`, mixed-case hex,
  surrounding whitespace, and `eip155:` prefixes are rejected in
  `parse_claim` (as today for malformed forms), and normalized only at the
  CLI input boundary (`--wallet`).
- `sig.alg`: `eip191` or a registry alg valid for the wallet's kind.
  Mismatched pairs (for example `ed25519` with a bare `0x` wallet) are
  errors.
- `sig.value`: per-alg form in the table above, stored in one canonical
  encoding.
- `ts.served-weights/1` schema string, `CLAIM_MESSAGE_PREFIX`, and
  `claim_sha256` rules: unchanged.
- `ts.claim-revocations/1`: `wallet_sig.alg` follows the same pairing
  rule. Schema string unchanged.

### 3.5 Code touch points

| Area | Files | Change |
|---|---|---|
| Wallet registry and dispatch | `tensorseed-verify/src/claim.rs` (new `wallet.rs` module recommended) | `parse_wallet`, `verify_wallet_sig(wallet, alg, message, sig)`, kind enum, `ed25519` path with `verify_strict`; keep `recover_eip191` public |
| Base58 | `tensorseed-verify/Cargo.toml` | Add a small base58 crate (or a 30 line audited implementation) with `default-features = false`; check `cargo deny` licenses and wasm size before choosing |
| Claim verify and attach | `claim.rs` (`verify`, `attach_signature`) | Dispatch instead of `eip191`-only; error messages name the kind |
| Revocations | `tensorseed-verify/src/revocation.rs` | Same dispatch for `wallet_sig` and `attach_wallet_sig` |
| Claim check policy | `tensorseed-verify/src/claim_check.rs` | `--expect-wallet` compares canonical strings (any kind); add `wallet_kind` to the report |
| App writer | `tensorseed-app/src/signing.rs` (`normalize_wallet` use at line 331, attach paths) | Accept tagged wallets; no key handling |
| CLI | `tensorseed-cli/src/cli.rs` (`--wallet`, `--sig`, `--wallet-sig` help text at lines 956, 1027, 1056, 1092), `signing.rs` (instructions printed by `print_wallet_instructions`, line 128, and `revoke-claim` text at line 194) | Print per-kind instructions: which exact bytes to sign and which signing call to use; accept hex, base58, or base64 signature input |
| WASM | `tensorseed-wasm/src/serving.rs` | New export `verify_wallet_signature(wallet, alg, message, signature)`; `recover_wallet` unchanged (EVM only) |
| npm | `npm/verify/index.d.ts`, `api.js`, `README.md`, `package.json`, tests | `verifyWalletSignature`, updated types, version 0.4.0 |
| Desktop | none | Rebuild only |

### 3.6 Tests and test vectors

Vectors live with the other fixtures (`tensorseed-verify/tests/fixtures/`,
`npm/verify/test/fixtures/`) and are generated by a script committed next
to them. They use throwaway seeds only, marked in the file names.

- **Regression:** every existing sealed claim fixture keeps the identical
  `claim_sha256` (assert against recorded hashes). This is the main
  back-compat test.
- **Positive:** a claim with `solana:<base58>` (throwaway ed25519 seed)
  signed over `claim_message`; the same for a revocation; an EVM claim
  unchanged.
- **Cross-implementation:** verify the ed25519 positive vector with
  Node's built-in `crypto.verify` in an npm test, and keep the RFC 8032
  test vectors as sanity checks on the Rust path. No second signing
  library is added to the repo.
- **Negative:** wrong key; wrong message; signature over a different
  claim; an EVM signature offered for a tagged wallet and the reverse;
  mixed alg and wallet kind; base58 that decodes to 31 or 33 bytes; base58
  with a non-canonical encoding; unknown namespace; `eip155:0x...`;
  uppercase or padded wallet strings; a small-order public key; a
  non-canonical `s`; a wallet string with a different chain tag but the
  same key (must not verify the first claim's signature).
- **Old-verifier behavior:** a test that documents (with the 0.3 error
  text) that a tagged-wallet claim is rejected, kept as a doc example, not
  a runtime test of old code.
- **CLI:** `claim-serving --wallet solana:...` prints the message and
  instructions, `--sig` attaches and writes `signed: true`, `check-claim`
  reports `wallet_kind`, `revoke-claim --wallet-sig` works.
- **wasm and npm:** the same positive and negative vectors through
  `@tensorseed/verify`.

### 3.7 Docs

`INTEGRATE-A-MARKETPLACE.md`: 4.2 fields table (`seller_wallet`, `sig`),
4.3 and 4.4 (wallet signature, with a per-kind table of exactly what is
signed), 4.8 (revocations), 7 (wallet bound tier), 10 (security: wallet
kinds are a closed registry), 12 (limits). `SELL-INFERENCE.md`: the wallet
binding section (around line 482) gets a per-kind walk-through.
`SPEC.md` 19.1 and the claim format note. `verified-serving.md` section
3.1 status line. `CHANGELOG.md`. npm README.

### 3.8 Effort

3 to 5 working days: registry and dispatch 1, CLI and app 1, wasm and npm
1, vectors and tests 1, docs 0.5 to 1.

### 3.9 Risks and tradeoffs

- Integrators on 0.3.x reject tagged-wallet claims until they upgrade.
  This is the intended fail-closed behavior, but the changelog must say
  so first.
- A closed registry means each new wallet family needs a Tensorseed
  release. The alternative (self-describing algorithms in the claim) would
  let a claim pick its own verifier, which is worse.
- Raw message signing is what most software wallets expose, but a wallet
  may show the user opaque bytes. The signed text is human readable
  ASCII, and the CLI prints it so the user can compare.
- Response signature checks (v1 and v2) move to `verify_strict` in 0.4.0
  (decision 9). A hand-made or non-canonical key that passed before can
  fail; standard library keys are unaffected. Test vectors cover the
  rejected cases, and the changelog states the change first.
- Base58 adds a dependency and a little wasm size; measure before merging.

---

## 4. Item 3: signed usage receipt (`ts.response-sig/2`)

### 4.1 Goal

Give a buyer, a gateway, or a payment layer a response record that binds
**this request** to **this response** and states the metered usage in
machine readable form, verifiable offline from the seller's response key,
without breaking any deployed v1 verifier.

### 4.2 Current state

- v1 signs six lines: `ts.response-sig/1`, `claim_sha256`, `request_id`,
  `served_model_id`, `timestamp`, `body_sha256`
  (`tensorseed-verify/src/response.rs`, `signing_message`, line 64).
- The request body is not bound: only the buyer-chosen request id is.
  Nothing in the signed message states usage; for a non-streaming
  response the engine's `usage` object is inside the signed body, but a
  consumer must parse the body to read it.
- Streams: the proxy passes SSE through and appends one comment line
  `: ts.response-sig/1 timestamp=... body_sha256=... signature=...`
  (`sse_trailer`, `split_sse_trailer`, lines 370 to 430). `body_sha256`
  covers every byte before that line. Headers carry claim, request id and
  model, plus `X-Tensorseed-Signature-Mode: sse-trailer`.
- Proxy: `tensorseed-app/src/sign_proxy.rs` (`proxy_handler`, line 259;
  streaming branch around lines 319 to 347; JSON branch around 356).
  Bodies are capped at 64 MiB (`read_capped`).
- Verifier call sites: `tensorseed-cli/src/signing.rs` (line 593,
  `verify-response`), `tensorseed-wasm/src/serving.rs` (line 288), and
  the `check-endpoint` challenge path in `tensorseed-cli/src/challenge.rs`
  and `tensorseed-app/src/challenge.rs`.
- Engines: llama.cpp and vLLM return OpenAI shaped `usage` on non-stream
  responses. Whether and how each reports usage on streams (the
  `stream_options.include_usage` behavior) must be measured on the pinned
  engine versions before the stream rules below are final (phase M0).

### 4.3 Design

**What v2 adds over v1:**

1. `request_sha256`: SHA-256 of the exact request body bytes the proxy
   received. A seller cannot reuse one response for a different request,
   and a buyer can show a third party the request, the receipt, and the
   response and have all three checked offline.
2. `method`, `path`, `status`: replay across endpoints and across error
   versus success is detectable.
3. `prompt_tokens`, `completion_tokens`: explicit numbers in the signed
   message, so a payment layer need not parse the body.

**What it deliberately does not add:** price (a marketplace concern),
latency (self reported timing from the seller is weak evidence; a buyer
measures its own), and any claim that the numbers are true.

**Usage extraction is normative and shared.** One function,
`extract_usage(body, is_stream) -> (Option<u64>, Option<u64>)`, is used by
the signer and by every verifier:

- Non-stream: the body is a JSON object whose `usage.prompt_tokens` and
  `usage.completion_tokens` are both non-negative integers written in
  canonical decimal (no sign, no leading zeros, no exponent) and at most
  2^53 minus 1 (so JavaScript is exact). Otherwise both are absent.
- Stream: scan SSE `data:` events (ignoring `[DONE]`); the **last** event
  whose JSON has a `usage` object meeting the rule above wins. Lines over
  1 MiB are skipped so the scanner uses bounded memory.
- Absent values are written `-`.

A verifier recomputes usage from the body it was given and compares. A
valid signature over numbers the body does not show is a hard failure
(`usage_mismatch`), because the signature then proves only that the seller
signed a different story than the bytes it sent.

**Signed message.** Domain separated by its first line; each line ends in
`\n`, the last included:

```text
ts.response-sig/2
claim_sha256=<64 lowercase hex>
request_id=<id>
served_model_id=<id>
timestamp=<RFC 3339 UTC>
method=<POST or GET>
path=<request path, no query>
request_sha256=<64 lowercase hex>
status=<3 digits>
body_sha256=<64 lowercase hex>
prompt_tokens=<decimal or ->
completion_tokens=<decimal or ->
```

`path` is limited to `A-Z a-z 0-9 / _ . ~ -`, must start with `/`, and
excludes the query string. A request whose path falls outside that set
still gets the v1 signature and no v2 receipt (the response notes this
with `X-Tensorseed-Receipt: none`). Ed25519 over the UTF-8 bytes, by the
same `response_key` as v1, checked with `verify_strict` for both v1 and
v2 (decision 9). No new key.

**Headers (non-streaming).** One new header, same single line shape as the
SSE trailer so one parser serves both:

```text
X-Tensorseed-Receipt: timestamp=<..> method=<..> path=<..> status=<..> request_sha256=<..> body_sha256=<..> prompt_tokens=<..> completion_tokens=<..> signature=<128 hex>
```

Claim hash, request id, and served model come from the existing
`X-Tensorseed-Claim-SHA256`, `X-Tensorseed-Request-Id`, and
`X-Tensorseed-Served-Model` headers. Fields appear in the fixed order
above, separated by single spaces, with no quoting.

**Streaming.** `X-Tensorseed-Receipt: sse-trailer` on the response. After
the engine ends the stream the proxy appends, in this order:

1. the v2 trailer line
   `: ts.response-sig/2 timestamp=.. method=.. path=.. status=.. request_sha256=.. body_sha256=.. prompt_tokens=.. completion_tokens=.. signature=..`
   followed by a blank line, where the v2 `body_sha256` covers every
   stream byte before this line;
2. the existing v1 trailer line, whose `body_sha256` covers every byte
   before **it**, which now includes the v2 line.

Both stay valid and independent. A 0.3.x verifier finds the last v1 marker
and hashes everything before it, exactly as today. A 0.4 verifier locates
the last v2 marker, requires that what follows is empty or exactly one v1
trailer line, and hashes the bytes before the v2 line. A cut stream has no
trailer and is unsigned, as in v1.

**Streams without usage.** If the engine does not emit usage on streams,
the receipt carries `-` for both token counts (usage not reported),
rather than guessing. Sellers (or the gateway calling them) can ask the
engine for usage by setting `stream_options.include_usage` in the
request. Optional proxy flag `--stream-usage inject` adds that option
when the buyer did not; it changes the request the engine sees, so it is
**off by default** (seller opt-in, decision 6). When inject is on, the
receipt's `request_sha256` still covers the bytes the buyer sent. This
default stays provisional until the M0 survey of how the pinned
llama.cpp and vLLM versions report usage on streams.

**Responses that are not signed today** (non-JSON, proxy generated errors
with `"type": "tensorseed_proxy"`) stay unsigned and unreceipted.

**Seller modes.** `--receipts both` (the 0.4.x default, decision 4),
`v1`, `v2`. In `v2` mode the v1 signature is omitted; this is for
sellers who know all their integrators are on 0.4 and want smaller
headers. v1 is deprecated in 0.4.0 and is dropped only in a future major
release, with advance notice in the changelog. Config key
`[serve] receipts`.

**Verifier policy.** `--require-receipt` on `verify-response` and
`check-endpoint` (and `requireReceipt` in `@tensorseed/verify`) fails a
response with no valid v2 receipt. Default: verify a receipt when present,
do not require it.

**New errors.** `ReceiptMissing`, `ReceiptMalformed`, `RequestMismatch`,
`PathMismatch`, `StatusMismatch`, `UsageMismatch`, each with a stable
label like the existing `SigError` labels.

### 4.4 Exact format changes

| Item | Change |
|---|---|
| Message schema | New `ts.response-sig/2` (section 4.3). `ts.response-sig/1` unchanged |
| Response header | New `X-Tensorseed-Receipt` (value is the field list, `sse-trailer`, or `none`) |
| SSE | New trailer line `: ts.response-sig/2 ...` placed immediately before the v1 line |
| Claim | **No change.** A claim does not advertise receipts: a buyer decides whether to require one, and a seller cannot downgrade a buyer that requires v2 |
| Limits | Token counts up to 2^53 minus 1; trailer and header lines under 1 KiB |
| Reports | `ts.check-endpoint/1` gains an additive `receipt` object (present, valid, usage); `verify-response` output gains the same |

### 4.5 Code touch points

| Area | Files | Change |
|---|---|---|
| Message, parse, verify | `tensorseed-verify/src/response.rs` | `signing_message_v2`, `ReceiptFields`, `parse_receipt_header`, `sse_trailer_v2`, `split_sse_trailers`, `extract_usage`, `verify_receipt(fields, body, request, expect)`; extend `Expect` with expected path, request hash, `require_receipt`; switch v1 and v2 checks to `verify_strict` |
| Proxy | `tensorseed-app/src/sign_proxy.rs` | Hash the request body while reading it; in the JSON branch compute usage and add the header; in the stream branch feed a bounded line scanner and append the v2 line, then the v1 line; honor `--receipts` |
| Serve config | `tensorseed-app/src/serve_config.rs`, `config.rs`; `tensorseed-cli/src/cli.rs` (`ServeInferenceArgs` line 900, `SignResponsesArgs` line 1143) | `--receipts`, `--stream-usage`; defaults in config |
| CLI verify | `tensorseed-cli/src/signing.rs` (line 593) | `verify-response --request <file> --require-receipt`; print usage |
| check-endpoint | `tensorseed-cli/src/challenge.rs`, `tensorseed-app/src/challenge.rs` | Verify the receipt on every challenge response, cross-check `request_sha256` against the exact bytes sent, and report usage; `--require-receipt` |
| WASM | `tensorseed-wasm/src/serving.rs` (`verify_response`, line 267) | Accept the receipt header or trailer, an optional request body, `requireReceipt`; return the parsed receipt |
| npm | `npm/verify/index.d.ts`, `api.js`, tests | `VerifyResponseInput.request?`, `requireReceipt?`, result `.receipt`; 0.4.0 |
| Desktop | none | Desktop does not serve inference or verify responses |

### 4.6 Tests and test vectors

- **Vectors:** a fixed claim and response seed (throwaway), a fixed request
  body, and fixed responses for: a JSON response with usage, a JSON
  response without usage, an error response (status 400), a stream with
  usage in the last data event, a stream without usage. Each has the v1
  and v2 headers or trailers, the expected signed message text, and the
  expected signature. Generated once by the Rust test (like
  `tensorseed-wasm/tests/npm_fixtures.rs`) and checked in Node with
  `crypto.verify` as an independent Ed25519 check.
- **Positive:** v2 verifies on all of the above; dual-signed output
  verifies as v1 with the unchanged 0.3 code path (keep a copy of the
  0.3.2 verifier logic in a test to prove it); `--receipts v1` output has
  no receipt and `--require-receipt` fails it; `--receipts v2` has no v1
  signature.
- **Negative:** altered request bytes; changed path, method, or status;
  token numbers in the header that differ from the body; numbers with
  leading zeros, signs, exponents, or above 2^53 minus 1; a v1 signature
  presented as v2 and the reverse; uppercase hex; duplicate v2 trailer
  lines; v2 line after the v1 line; truncated stream; trailer with extra
  or reordered fields; a v2 line not at the start of a line; a
  small-order response public key; a non-canonical signature `s` (both
  must fail `verify_strict`).
- **Streaming scanner:** events split across chunks; very long lines;
  usage in an earlier event only; two usage events (last wins);
  `[DONE]` handling.
- **Proxy integration:** extend the harness in `sign_proxy.rs` tests
  (`streams_end_with_a_signed_trailer`, `signs_json_and_echoes_request_id`)
  and the CLI `serve.rs`/`cli.rs` integration tests with a llama.cpp
  compatible stub; one manual run against a real llama.cpp and a real vLLM
  before release, results recorded in the changelog.

### 4.7 Docs

`INTEGRATE-A-MARKETPLACE.md`: section 5 (5.1 headers, 5.2 message, 5.3
streams, 5.4 CLI, 5.5 Rust, 5.6 JavaScript, 5.7 rules for a gateway on the
request path: forward the receipt header and the trailer untouched, hash
the seller body before adding any field), section 6 (check-endpoint),
section 7 (optional "Receipted" tier note), section 10 (what a receipt does
not prove), section 12 (limits). `SELL-INFERENCE.md`: the proxy flags and
what buyers see. `verified-serving.md` section 5.8 status. `CHANGELOG.md`.

### 4.8 Effort

5 to 8 working days: verify crate 1.5, proxy including the streaming
scanner 1.5 to 2, CLI and check-endpoint 1, wasm and npm 1, tests and
vectors 1 to 1.5, docs 1, engine survey (phase M0) 0.5 to 1.

### 4.9 Risks and tradeoffs

- **Self reported usage can be wrong.** A seller can over count. A buyer or
  gateway can tokenize the request and response with the model's tokenizer
  (files the claim already names) and compare. A later optional
  `check-usage` command, behind a cargo feature or in a separate binary,
  may do that recount; it is not in 0.4.0 (decision 7).
- **Request hash and low entropy prompts.** A hash of a short, guessable
  prompt can be confirmed by anyone who holds the receipt. Receipts go to
  the buyer; sharing them is the buyer's choice. The docs say so.
- **Header size and proxies.** About 500 bytes more per response. Some
  intermediaries limit header size; the SSE form avoids headers.
- **Two trailer lines on streams.** Slightly unusual, but SSE comments are
  ignored by clients, and a 0.3 verifier was checked in section 2.1 to cope.
  The fixture test above is the guard.
- **Mutating requests** (`--stream-usage inject`) breaks the "proxy
  forwards the body unchanged" property in the existing docs; hence off by
  default.
- **Dual signing doubles signing work per response.** Ed25519 signing is
  microseconds against model latency; not a concern.

---

## 5. Item 2: chain-neutral attestation payload for `attest-serving`

### 5.1 Goal

Let a seller publish a compact, revocable, public record that a claim
exists, on whichever chain their buyers and marketplaces already use,
without Tensorseed holding a key, calling a chain with a signer, or
depending on a token. EAS on Base stays the first fully specified target;
other chains plug in through one interface.

### 5.2 Current state

- `attest-serving` is planned only (`verified-serving.md` section 4 and
  11.1; `INTEGRATE-A-MARKETPLACE.md` section 13). It does not exist.
- The draft EAS schema string, contract addresses on Base, revocation
  rules, and the "attester must be `seller_wallet`" rule are in
  `verified-serving.md` sections 4.1 to 4.5.
- The claim already holds every field the schema needs:
  `catalog.manifest_sha256`, `repo`, `revision`, `served_model_id`,
  `public_base_url`, `runtime`, `entrypoint`, `response_key.pubkey`,
  `started_at`, and (since 0.3.1) `expires_at`
  (`tensorseed-verify/src/claim.rs`).
- Claim revocation lists (`ts.claim-revocations/1`, 0.3.1) are separate
  from any on-chain revocation.
- Tensorseed already does read-only HTTP to public chain endpoints for the
  catalog anchor (`tensorseed-catalog`, coin lookups), so a read-only
  chain read is not a new class of dependency.

### 5.3 Design

**1. A neutral record, `ts.serving-record/1`.** Derived from a verified
claim, never typed by hand:

| Field | Source |
|---|---|
| `claim_sha256` | claim |
| `catalog` | `catalog.name` |
| `manifest_sha256` | `catalog.manifest_sha256` |
| `repo`, `revision` | claim |
| `served_model_id`, `public_base_url` | claim (a claim without `public_base_url` is refused) |
| `runtime`, `entrypoint` | `entrypoint` as `gguf:<file>` or `directory` |
| `response_pubkey` | `response_key.pubkey` |
| `started_at` | Unix seconds |
| `expires_at` | Unix seconds, `0` for none |
| `attester` | `seller_wallet` (canonical string from item 1) |

`record_sha256` is the SHA-256 of its canonical JSON (SPEC 6.4 rules).
Everything an index needs is in the record; the full claim stays off chain
and is fetched from the well-known path, then checked against
`claim_sha256`.

**2. An encoder interface** in a new crate `tensorseed-attest`
(depends on `tensorseed-verify`, not the other way, so the verify-only,
no-network crate and the wasm build stay free of ABI and chain libraries):

```rust
pub trait AttestationEncoder {
    /// Short id, for example "eas".
    fn id(&self) -> &'static str;
    /// Wallet kinds that may be the attester for this encoder.
    fn attester_kinds(&self) -> &'static [WalletKind];
    /// Build a plan an external wallet submits. Never signs, never sends.
    fn plan(&self, rec: &ServingRecord, opts: &EncodeOptions) -> Result<AttestationPlan>;
    /// Build the matching revocation plan for an existing attestation.
    fn revoke_plan(&self, uid: &str, opts: &EncodeOptions) -> Result<AttestationPlan>;
    /// Check a record decoded from the chain against a claim.
    fn check(&self, rec: &ServingRecord, onchain: &[u8]) -> Result<()>;
}
```

`AttestationPlan` serializes as `ts.attestation-plan/1`: encoder id, chain
identifier, target address or program, the exact call data as hex, a human
readable decode of every field, the `record_sha256`, warnings, and plain
steps for the wallet owner. It is data, never a transaction.

**3. Encoders.**

- `eas` (first class). Implements `verified-serving.md` section 4: the
  schema string exactly as in that document (no `expiresAt` field,
  decision 5), `revocable = true`, resolver zero address, `refUID` zero.
  Targets Base by default using the official EAS predeploy addresses
  listed in that document. Other EAS deployments are reachable only by
  explicit `--chain-id`, `--eas` and `--schema-registry` options; the
  tool ships no default for a chain whose official EAS deployment is not
  documented. A claim's `expires_at` maps to the EAS envelope field
  `expirationTime` (Unix seconds); a claim with no expiry produces
  `expirationTime = 0` (none). The schema UID is the keccak256 of the
  packed schema string, resolver, and revocable flag, so it can be
  computed and embedded as a constant when the encoder is built, before
  anything is registered on chain (decision 1). The tool also prints
  `SchemaRegistry.register` calldata. The maintainers register the
  schema on Base from a dedicated project wallet, signed on their own
  machine, and the 0.4.1 release checklist confirms the schema exists
  on Base before the tag. Requires a bare EVM `seller_wallet` as
  attester.
- `json` (generic). Emits the record, its hash, and a short instruction
  block for chains or services where the sender wraps the payload with
  their own tooling (an attestation program that takes opaque bytes, a
  data field, or a memo). It encodes nothing chain specific, but gives such
  tools a stable, hashed payload, and lets the same `check` logic confirm
  a decoded copy. This is the only non-EVM path in 0.4.1 (decision 8).
- Additional encoders are contributed as crates or modules implementing the
  trait, with their own test vectors, and add one registry line to
  `--list-targets`. Each declares which wallet kinds may attest. A
  chain-specific encoder is built when the first real integrator asks
  (decision 8).

**4. Commands.**

| Command | Role |
|---|---|
| `tensorseed attest-serving <claim.json> --target eas:base [--out plan.json]` | Verify the claim (same checks as `check-claim`, offline), derive the record, print or write the plan |
| `tensorseed attest-serving --list-targets` | Encoders and their wallet kinds |
| `tensorseed attest-serving <claim.json> --target <t> --revoke <uid>` | Print the revoke plan |
| `tensorseed check-attestation <claim.json> --target <t> --attestation <file>` | Offline: compare a decoded on-chain attestation (saved from an explorer API or a read-only call) to the claim: attester equals `seller_wallet`, fields equal, not revoked, not expired |
| (optional, later) `check-attestation ... --rpc <url>` | The same, fetching with a read-only call; no signer, same pattern as the coin lookup |

Rules carried over from the draft: Tensorseed holds no key, never
broadcasts, never needs a token, and the attestation is not required to
list or check a claim. A verifier treats **either** a claim revocation or
an on-chain revoke as revoked. Two live attestations for one
`public_base_url` and `served_model_id` with different `claim_sha256` is a
warning.

### 5.4 Exact format changes

- New `ts.serving-record/1` and `ts.attestation-plan/1` (both new, so no
  compatibility issue).
- EAS schema string as in `verified-serving.md` section 4.2, with no
  `expiresAt` field (decision 5). Expiry is carried only in the EAS
  envelope `expirationTime`, mapped from the claim's `expires_at` (none
  means none). That mapping is fixed before schema registration, because
  adding a schema field would change the UID. The schema UID is computed
  from the frozen schema string, the zero resolver, and `revocable =
  true`, and is embedded as a constant when the encoder is built
  (decision 1).
- Claim format: **no change**. This item reads claims; it does not write
  new fields into them.

### 5.5 Code touch points

| Area | Files | Change |
|---|---|---|
| Record and check logic | `tensorseed-verify` (new `serving_record.rs`) | `ServingRecord::from_claim`, canonical hash, `check_against_claim`; pure functions, wasm friendly |
| Encoders | new crate `crates/tensorseed-attest` (workspace member; publish to crates.io only once the trait settles after 0.4.1 has seen real use, decision 10) | Trait, `eas` and `json` encoders, plan type; ABI encoding via a vetted crate behind a feature, or a minimal encoder checked against vectors |
| CLI | `tensorseed-cli/src/cli.rs`, new `attest.rs` | `attest-serving`, `check-attestation` |
| wasm/npm | `tensorseed-wasm`, `npm/verify` (optional, phase 2) | `checkAttestation` for a decoded record only |
| Workspace | root `Cargo.toml`, `deny.toml` | New crate; license and dependency review |
| Desktop | none | |

### 5.6 Tests and test vectors

- **EAS golden vectors:** for a fixed claim, the exact `attest` call data
  and the `register` call data, generated by an independent EAS client
  library once (script and library versions recorded next to the
  vectors) and compared byte for byte in Rust tests.
- **Round trip:** plan, then decode, then `check` equals the claim;
  tampered fields in each position fail.
- **Attester rules:** `seller_wallet` bare EVM passes the EAS encoder; a
  tagged wallet is refused with an explanation naming the encoder's
  allowed kinds; no wallet is refused for attestation.
- **Claim edge cases:** no `public_base_url`, expired claim, revoked claim
  (refuse to plan); `expires_at` maps to `expirationTime`, and a missing
  `expires_at` maps to `expirationTime = 0`.
- **Schema UID:** the embedded constant equals an independently computed
  keccak256 of the packed schema string, zero resolver, and `revocable =
  true`, and matches the UID returned after registration on the test
  network.
- **JSON encoder:** stable canonical output (hash fixed in a test).
- **No-key invariant:** a test that the crate has no signing dependency
  and the CLI never reads a key file for these commands.
- **Manual acceptance:** register the schema and make one attestation on a
  public test network with a throwaway wallet using only the printed
  plan; record the transaction link in the release notes.

### 5.7 Docs

`INTEGRATE-A-MARKETPLACE.md`: new section on attestations (what a
marketplace checks, what it must not infer), updates to 4.5 to 4.6
(listing checks may include an attestation), 7 (tier note), 13 (remove
from Planned). `SELL-INFERENCE.md`: an optional "publish an attestation"
step. `verified-serving.md` section 4 and 11.1 status lines. A short
"Writing an encoder" appendix. `CHANGELOG.md`.

### 5.8 Effort

7 to 10 working days: record and checks 1.5, trait and plan type 1, EAS
encoder and vectors 2 to 3, JSON encoder 0.5, CLI 1.5, tests and manual
network trial 1, docs 1 to 1.5. The neutral layer itself (record, trait,
JSON encoder, tagged attesters) is about 3 of those days; the rest is
building `attest-serving` for EAS, which would be needed anyway.

### 5.9 Risks and tradeoffs

- **The schema must be registered once.** The UID is deterministic and is
  embedded when the encoder is built, so the code does not wait on the
  transaction. The maintainers register it on Base from a dedicated
  project wallet, signed on their own machine, before 0.4.1 is tagged
  (decision 1). The release checklist confirms the schema exists on
  Base; if it does not, the tag waits.
- **A new crate and an ABI dependency** add review surface. Keeping them
  out of `tensorseed-verify` protects the wasm bundle and the "verify
  only" promise.
- **Attestation proves what the seller asserts, not what runs.** It adds a
  public, revocable timestamped statement and a tie to a wallet. The docs
  must not let it read as a stronger tier than "Wallet bound".
- **Chain specific edge cases** (finality, reorgs, indexer lag) belong to
  the integrator; `check-attestation --rpc` reports what it read and when,
  nothing more.
- **Scope creep.** The `json` encoder is the answer to "support chain X"
  in 0.4.1 (decision 8): Tensorseed ships the payload and checks, not
  per-chain transaction builders. A chain-specific encoder is built when
  the first real integrator asks, with their schema or program as the
  target, and comes with its own vectors.

---

## 6. Item 4: hardware attestation tier (later phase; scope and preconditions only)

No design is committed here, and no spike is scheduled (decision 12).
This section records what must be true before design starts, so the
work can be picked up when a buyer or marketplace asks, and so it does
not block 0.4.x.

### 6.1 Scope when it is picked up

Goal: show, at connection or session setup, that a measured guest on a
confidential GPU and CPU TEE loaded the weights whose hash appears in the
claim, and that the response key belongs to that guest. This is the only
tier that can close the gap named in `INTEGRATE-A-MARKETPLACE.md` section 1
(a seller serving a different model than it claimed). It also is the only
route to any privacy property for prompts. Background and the proposed
binding are in `verified-serving.md` section 8.

Likely deliverables, not decided: a hardware evidence envelope format that
carries opaque vendor evidence plus a binding statement naming
`claim_sha256` and the response public key; a verifier (new crate or a
feature) that checks vendor evidence against a pinned policy of accepted
measurements and revocation data; a command to check it; a reference
measured guest recipe for sellers; an optional on-chain digest through the
item 2 encoders.

### 6.2 Preconditions

1. Items 1 and 3 are shipped, so the claim hash and the response key are
   the stable things the guest binds.
2. Access to real confidential computing hardware for development and
   test: a CPU TEE plus a supported GPU in the required mode, for a few
   weeks, with a measured guest image.
3. A decision on how evidence is checked: locally with vendor libraries
   and published certificate chains, or through a vendor verification
   service. The second adds a network trust dependency and a policy about
   which service is trusted.
4. A reproducible guest build so reference measurements can be published
   and audited by others.
5. A policy source for accepted measurements and revoked components, with a
   clear owner and update path.
6. A dependency review for the evidence parsing stack (certificate chains,
   signed token or quote formats), and a decision whether it may enter the
   wasm build or stays native only.
7. A decision on how a seller without such hardware is treated: this tier
   stays optional and never a listing requirement in Tensorseed itself.

### 6.3 Effort and risks (rough)

If the work is later scheduled, a spike of 1 to 2 weeks would prove one
end to end binding on one hardware stack, then 4 to 8 weeks to build,
document, and test a verifier. Risks: vendor format churn, attestation
covering the machine but not the exact loaded weights unless the guest
binds them, hardware cost, and the fact that attestation still does not
cover side channels or the vendor's own trust root. Not scheduled for
0.4.x. Revisit when a buyer or marketplace asks, and only after the
preconditions in section 6.2 hold (decision 12).

---

## 7. Phasing, order, and release plan

| Phase | Content | Estimate | Output |
|---|---|---|---|
| M0 prep | Build the vector generation tooling; survey stream `usage` behavior on the pinned llama.cpp and vLLM versions (decision 6 stays provisional until this survey); dependency review (base58, ABI); measure wasm size baseline; compute the deterministic EAS schema UID from the frozen schema string (no `expiresAt` field) and record it for the encoder | 2 to 3 days | Fixtures skeleton, engine survey notes, computed schema UID |
| M1 wallets | Item 1 (bare EVM plus one ed25519 family, raw signing only) | 3 to 5 days | Tagged wallets verified in Rust, wasm, npm, CLI |
| M2 receipts | Item 3, plus `verify_strict` for v1 and v2 | 5 to 8 days | Dual-signed proxy, v2 verification everywhere, strict checks |
| M3 release 0.4.0 | Docs, changelog (compatibility, v1 deprecation, `verify_strict`), npm 0.4.0, full test and lint pass, manual engine runs | 2 days | Release candidate for the maintainers to tag and publish |
| M4 attestation | Item 2: embed the computed schema UID, `attest-serving`, `check-attestation`, EAS and JSON encoders | 7 to 10 days | Commands and encoders; `tensorseed-attest` as a workspace member |
| M5 release 0.4.1 | Docs, changelog; maintainers register the EAS schema on Base from the dedicated project wallet (signed on their machine) using the printed calldata; checklist confirms the schema exists on Base before the tag | 1 day, plus the maintainers' registration step | Release candidate |
| M6 hardware | Item 4, only if a buyer or marketplace asks and the preconditions in section 6.2 hold | Not scheduled | Go or no go note, if revisited |

Total for 0.4.0: about 12 to 18 working days. For 0.4.1: about 8 to 11
more. M1 and M2 touch different files except the wasm and npm packages and
the docs, so they can overlap if two people work, but ship together.

Release mechanics follow the existing rules: CI holds no signing keys, the
maintainers create tags and releases and publish the npm package
themselves, and this plan makes no change to key handling.

Plugin work (section 10) is not a phase in this plan. Revisit restricted
Rhai policy hooks after 0.4.1, including the `ts.policy-host/1` contract
that editors use to validate and export compatible scripts. WebAssembly
encoder plugins wait until two or three external encoders exist and the
`tensorseed-attest` trait has settled (decision 10).

### 7.1 Acceptance criteria

**0.4.0 (items 1 and 3, plus strict verification):**

1. All claim fixtures from 0.3.2 produce identical `claim_sha256` values.
2. A claim with a tagged wallet signed outside Tensorseed verifies in the
   CLI, wasm, and npm, and the negative vectors in section 3.6 all fail
   for the right reason. Only the bare EVM form and the one ed25519
   family are accepted; an unknown namespace is a parse error.
3. `serve-inference --sign` output verifies with a 0.3.2 `verify-response`
   (v1) and with 0.4 (v1 and v2), for JSON and for streams. The default
   is dual-sign (`--receipts both`).
4. A tampered request, path, status, or token count fails v2 verification;
   a valid signature over usage the body does not show fails with
   `usage_mismatch`.
5. `check-endpoint --require-receipt` passes against a real llama.cpp and a
   real vLLM seller behind the proxy, and the engine behaviors found in
   M0 are written in the docs. `--stream-usage inject` is off by default.
6. `cargo test --workspace`, `cargo clippy`, `cargo deny`, the wasm build,
   and the npm tests pass; no new dependency without a license review.
7. Docs listed in sections 3.7 and 4.7 are updated, and every example
   command and output in them was run against the code.
8. The changelog states, before anything else, that 0.3.x verifiers reject
   claims with non-EVM wallets and ignore receipts; that v1 signatures
   are deprecated and will be dropped only in a future major release,
   with advance notice; and that v1 and v2 response signature checks now
   use `verify_strict`.
9. A small-order response public key and a non-canonical signature `s`
   fail verification for both v1 and v2. Standard library keys still
   pass.

**0.4.1 (item 2):**

1. For fixed claims the `eas` encoder output equals the independent golden
   vectors byte for byte, and `check-attestation` accepts a decoded copy
   and rejects each tampered field.
2. The embedded schema UID equals an independently computed keccak256 of
   the packed schema string (no `expiresAt` field), the zero resolver,
   and `revocable = true`.
3. A claim with `expires_at` produces an EAS plan whose `expirationTime`
   matches it; a claim with no expiry produces `expirationTime = 0`.
4. One attestation made on a public test network with a throwaway wallet
   from the printed plan only, with the link in the release notes.
5. The `json` encoder output is stable and its hash is pinned by a test.
   No chain-specific non-EVM encoder ships in 0.4.1.
6. `tensorseed-verify` and the wasm bundle gain no chain or ABI
   dependency. `tensorseed-attest` is a workspace member and is not
   published to crates.io in this release.
7. No command in this plan reads a private key, broadcasts, or requires a
   token.
8. The EAS schema exists on Base at the embedded UID, confirmed by the
   release checklist, before 0.4.1 is tagged. The registration
   transaction was signed by the maintainers on their own machine from
   the dedicated project wallet, using calldata printed by Tensorseed.

### 7.2 Release checklist

The maintainers create tags and releases and publish the npm package
themselves. CI holds no signing keys, and this plan makes no change to
key handling.

**Before tagging 0.4.0:**

1. All 0.4.0 acceptance criteria in section 7.1 pass.
2. The changelog leads with: 0.3.x verifiers reject claims with non-EVM
   wallets and ignore receipts; v1 signatures are deprecated and will be
   dropped only in a future major release, with advance notice;
   `verify_strict` now applies to v1 and v2 response signatures.
3. npm `@tensorseed/verify` is ready at 0.4.0 (the maintainers publish
   it).
4. Manual runs against the pinned llama.cpp and vLLM versions are
   recorded, including stream usage behavior.

**Before tagging 0.4.1:**

1. All 0.4.1 acceptance criteria in section 7.1 pass.
2. The schema UID embedded in the encoder is the keccak256 of the packed
   frozen schema string (as in `verified-serving.md` section 4.2, no
   `expiresAt` field), the zero resolver, and `revocable = true`.
3. The maintainers register that schema on Base from the dedicated
   project wallet, signed on their own machine, using the
   `SchemaRegistry.register` calldata printed by Tensorseed. Tensorseed
   does not hold the wallet key and does not broadcast the transaction.
4. A checklist step confirms, with a read-only chain query or an
   explorer check, that the schema exists on Base at the embedded UID.
   If it does not, the 0.4.1 tag waits.
5. A test-network attestation from the printed plan is linked in the
   release notes.

**Recorded for 0.4.1 (2026-12-03).** Items 1 through 5 above are done.

- Acceptance criteria 1, 2, 3, 5, 6, and 7 in section 7.1 are covered by
  the encoder tests, the commands, and the crate layout on this branch.
- Acceptance 8 and checklist items 2 through 4: a read-only `getSchema`
  call on Base returns UID
  `0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c`,
  the zero resolver, `revocable = true`, and the frozen schema string
  (no expiry field). Registration transaction
  `0x51374ef9b6431e8e0a67ab74689e1d12859f795a25e839d9f8529d6eb6939b77`,
  signed from the dedicated project wallet
  `0x0fa22c35c4dda5a0b14b641c972bfc20db0aa99b` using calldata printed by
  `tensorseed attest-serving --target eas:base --register-schema`.
  Explorer:
  https://base.easscan.org/schema/view/0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c
- Acceptance 4 and checklist item 5: a Base Sepolia attestation from the
  printed plan,
  https://base-sepolia.easscan.org/attestation/view/0x4a986a4c047c4dfc8693579534cf3cdff21cafa483ae98c5de800320a458efdf
  (transaction
  `0xe4d5b8e041e219a179ca73aa06a28078326b66d87d8a23d970339c8d4ea0c7d7`,
  UID
  `0x4a986a4c047c4dfc8693579534cf3cdff21cafa483ae98c5de800320a458efdf`).
  `check-attestation` against a saved copy returned pass. The same
  schema is registered on Base Sepolia in transaction
  `0xa9a7eb5cf33228517e01fe604f9523cfce6a1697ed78040847635bf930bac933`.

---

## 8. Cross-cutting concerns

- **Public text.** Docs describe wallet kinds, receipts, and attestation
  targets as generic options. They name no marketplace and promote no
  token or chain.
- **Security notes to add.** Wallet kinds are a closed registry; a claim
  cannot choose its verifier. Receipts do not prove usage or weights.
  Attestations are statements by the seller. Request hashes of short
  prompts can be confirmed by guessing.
- **Performance.** Request hashing and dual signing add negligible
  per-request cost; the stream scanner is bounded in memory.
- **Out of scope:** any marketplace, gateway, ledger, or payment code;
  payment channels or escrow; reputation scoring; price or latency in
  receipts; routing; changes to the Chia catalog anchor; non-Hugging Face
  catalogs; a plugin system, a policy engine, or encoder plugins in
  0.4.0 or 0.4.1 (see [section 10](#10-future-extension-points)).

---

## 9. Decisions (2026-12-02)

The questions that were open in the first draft of this plan were
settled on 2026-12-02. The body of the plan follows these decisions.
They are recorded here so a later reader does not have to reconstruct
them.

1. **EAS schema registration.** The maintainers register the EAS schema
   on Base from a dedicated project wallet before 0.4.1 ships. The
   transaction is signed on their own machine. Tensorseed prints the
   `SchemaRegistry.register` calldata and never holds the key or
   broadcasts. The schema UID is deterministic (keccak256 of the packed
   schema string, resolver, and revocable flag), so it is computed and
   embedded as a constant when the encoder is built. The 0.4.1 release
   checklist confirms the schema exists on Base at that UID before the
   tag.
2. **Wallet registry.** 0.4.0 ships bare EVM plus one ed25519 family.
   Other families are added later on request, as a list entry plus test
   vectors, with no format change.
3. **Message signing.** 0.4.0 supports raw message signing only. A
   wrapped off-chain format (for example `ed25519-offchain`) is a
   planned follow-up and needs a conformance check against the wallet
   family's published format and a test on a real device.
4. **Response signing default.** Dual-sign (v1 and v2) is the default.
   v1 is deprecated in 0.4.0 and is dropped only in a future major
   release, with advance notice in the changelog. `--receipts v2`
   remains available for sellers who know all their integrators are on
   0.4.
5. **Attestation expiry.** A claim's `expires_at` maps to the EAS
   envelope field `expirationTime` (none means none). The schema has no
   `expiresAt` field. This mapping is fixed before schema registration,
   because adding a schema field would change the UID.
6. **Streaming usage.** `--stream-usage inject` is off by default
   (seller opt-in). Without usage, the receipt marks token counts as not
   reported (`-`), rather than guessing. The default stays provisional
   until the M0 survey of the pinned llama.cpp and vLLM versions.
7. **Usage recount.** A later optional `check-usage` command, behind a
   cargo feature or in a separate binary, may recount tokens with the
   model's tokenizer. It is not in 0.4.0.
8. **Non-EVM attestation path.** The `json` encoder is the only non-EVM
   path at first. A chain-specific encoder is built when the first real
   integrator asks, with their schema or program as the target.
9. **Strict signature checks.** `verify_strict` applies to both v1 and
   v2 response signatures in 0.4.0. Test vectors cover the rejected
   cases (small-order public keys and non-canonical `s`). The changelog
   notes the change. A hand-made key that passed before can fail;
   standard library keys are unaffected.
10. **`tensorseed-attest` crate.** It is a workspace member now.
    Publish it to crates.io once the trait settles after 0.4.1 has seen
    real use.
11. **Release grouping.** 0.4.0 is items 1 and 3 plus strict
    verification. 0.4.1 is item 2. The receipt is not split out as a
    0.3.3 patch.
12. **Hardware attestation tier.** No spike is scheduled now. Section 6
    keeps the documented preconditions. Revisit when a buyer or
    marketplace asks.
13. **Policy editors.** Tensorseed and any visual or text editor stay
    separate. They are linked only by the versioned `ts.policy-host/1`
    contract defined in section 10.1. An optional embedded editor view
    in Tensorseed Desktop is a later step, once a suitable editor is
    stable and public, and it reuses the same contract.

---


## 10. Future extension points

Nothing in this section is in 0.4.0 or 0.4.1. It records two later
options so chain neutrality does not have to wait on a plugin system,
and so a plugin system, if one is built, cannot take over verification.

**Hard rule.** Cryptography and verification always stay native. Wallet
signatures, claim hashes, response signatures, logprob checks, and
attestation encoding are compiled in, pinned to test vectors, and
audited. A script or a plugin may be given a verification result as
an input. It never computes one.

The encoder trait in item 2 already lets a new chain be added as a
reviewed module, without a runtime plugin loader. That remains the
path for 0.4.x and for the first chain-specific encoders (decision 8).

### 10.1 Restricted Rhai policy hooks (after 0.4.1)

A later optional policy layer could let a user or a marketplace author
rules in Rhai, for example: which catalogs and sellers to trust, when a
claim check counts as accepted, routing or badge logic, and how to
format a JSON attestation for an unusual chain. The script decides. Rust
performs every signature and hash check, then passes the results in.

Tensorseed would own its own restricted Rhai engine, built with
`Engine::new_raw()` plus only the arithmetic, logic, string, array, map,
and iterator packages. It would not load file, network, or time
packages. `eval`, `print`, and `import` would be disabled. The module
resolver would deny imports. The engine would enforce limits on
operations, call depth, string and array size, and expression depth, and
a wall-clock budget through `on_progress`. The `rhai` crate version
would be pinned exactly, and that version is published in the host
profile below.

Host functions exposed to a policy would be read-only and registered in
Rust. Verification results are inputs to the policy, never computed by
it.

Policies would be plain `.rhai` files. They can be written by hand or
exported from any editor, visual or text, that understands the host
profile. Tensorseed takes no dependency on an editor, does not vendor
one, and loads only the script files.

Tensorseed and editors stay separate. They are linked only by the
versioned, machine-readable contract in 10.1.1. An optional embedded
editor view in Tensorseed Desktop is a later step (10.1.3) and reuses
that same contract.

An external security review of the policy engine is a precondition
before it may be enabled by default. Until that review lands, any
implementation stays off by default (opt-in, documented as experimental).

#### 10.1.1 The host profile (`ts.policy-host/1`)

Tensorseed is the source of truth for what a policy may do. It
publishes a JSON document with schema `ts.policy-host/1`. The CLI
prints the profile for the running version:

```text
tensorseed policy host-profile
```

`--out <file>` writes it. The document is also shipped in the docs and
in the verify crate so an editor can pin a copy. Field names, types,
and the example limits below are a proposal; the first implementation
freezes them and records the exact values in the printed profile and
in a fixture.

Proposed shape (canonical JSON, SPEC 6.4 rules, unknown fields
rejected by Tensorseed when it reads a profile back in):

```json
{
  "schema": "ts.policy-host/1",
  "rhai_version": "1.27.0",
  "packages": ["arithmetic", "logic", "string", "array", "map", "iterator"],
  "disabled": ["eval", "print", "import"],
  "limits": {
    "operations": 100000,
    "call_depth": 64,
    "string_bytes": 65536,
    "array_elements": 4096,
    "map_elements": 4096,
    "expression_depth": 64,
    "wall_clock_ms": 250
  },
  "files": {
    "directory": ".tensorseed/policies",
    "entry": "policy.rhai"
  },
  "entries": [],
  "host_functions": [],
  "inputs": {}
}
```

`rhai_version` is the exact crate version Tensorseed pins (the string
above is an example). `packages` and `disabled` match the restricted
engine in 10.1. `limits` are what the engine enforces; an editor may
use them in preview, but Tensorseed's values at run time are
authoritative.

`files.directory` is the default policy directory, relative to the
Tensorseed data directory. A user may point `--policy` or `[policy]
path` at another directory. `files.entry` is the required script name
in that directory. Tensorseed loads only that file. Extra files in the
directory are ignored (imports stay denied).

**Entry functions** (`entries` in the profile). Each item has `name`,
`params` (an array of `{ "name", "type" }`), `returns`, and
`required`. Types are `bool`, `int`, `string`, or a named input map
from `inputs`. Proposed entries:

| Name | Params | Returns | Required | Default if missing |
|---|---|---|---|---|
| `trust_catalog` | `catalog` (`catalog`) | `bool` | no | `true` |
| `trust_seller` | `seller` (`seller`) | `bool` | no | `true` |
| `accept_claim` | `claim_check`, `catalog`, `seller` | `bool` | no | `true` |
| `badge` | `claim_check`, `catalog`, `seller` | `string` | no | empty string |
| `format_json_attestation` | `record` (`record`) | `string` | no | Tensorseed's built-in JSON encoder output |

A script may define any subset. Missing entries use the default. A
defined entry must match the signature in the profile, or Tensorseed
refuses to load the policy.

**Input fields** (`inputs` in the profile). Each named map lists its
fields and types. These are the arguments passed into entry functions
after Rust has already verified the claim, the catalog, and the
response. Proposed maps:

- `claim_check`: `status` (`string`: `pass`, `fail`, `warn`,
  `skip`, or `inconclusive`), `claim_sha256` (`string`),
  `served_model_id` (`string`), `wallet_kind` (`string` or `()`),
  `wallet` (`string` or `()`), `expired` (`bool`), `revoked`
  (`bool`), `catalog_match` (`bool`), `license_id` (`string` or
  `()`), `commercial_serving` (`string`), `logprobs` (`string`),
  `receipt_valid` (`bool`), `warnings` (array of `string`).
  Values come from a `ts.claim-check/1` report and, when present, a
  v2 receipt check. They are results, not raw signatures.
- `catalog`: `name` (`string`), `publisher_key_id` (`string` or
  `()`), `manifest_sha256` (`string`), `chain_check` (`string`).
- `seller`: `wallet` (`string` or `()`), `public_base_url`
  (`string` or `()`), `served_model_id` (`string`),
  `response_pubkey` (`string`).
- `record`: the `ts.serving-record/1` fields as a map, used only by
  `format_json_attestation`.

**Host functions** (`host_functions` in the profile). Each item has
`name`, `params`, `returns`, and `readonly` (always `true`). They are
registered in Rust. Proposed starting set, all read-only:

| Name | Params | Returns | Role |
|---|---|---|---|
| `config_get` | `key` (`string`) | `string` or `()` | Read an operator-supplied constant (a threshold or a label). Never a secret or a key. |
| `in_list` | `value` (`string`), `list` (`string`) | `bool` | Membership in a named allow or deny list the operator configured. The list is local data, never fetched over the network by the script. |

No host function verifies a signature, hashes a body, talks to a
chain, or reads a file other than the configured constants and lists.
If a policy needs a new capability, it is added to the profile and
implemented in Rust, not granted ad hoc.

Any editor, visual or text, can load this profile to populate its
palette, validate a script against the allowed entries, host
functions, types, and limits, and export a `policy.rhai` in the
layout above. Tensorseed does not need to know which editor produced
the file.

#### 10.1.2 Versioning and compatibility

- The schema string is `ts.policy-host/1`. Editors must refuse a
  profile whose schema they do not recognize, rather than guess.
- Tensorseed prints one profile per release. A policy written against
  that profile is compatible if it only calls listed host functions,
  only uses listed packages, and every defined entry matches its
  signature.
- Adding an optional entry, an optional input field, or a new host
  function is an additive change within `/1`, as long as existing
  names keep their types and meaning, and a script that does not use
  the new item still loads. Tensorseed applies the documented default
  for a missing optional entry.
- Changing the type or meaning of an existing entry, input field, or
  host function, removing one, or making a previously optional entry
  required, needs `ts.policy-host/2`. Tensorseed would then document
  whether it still loads `/1` policies.
- Changing `rhai_version` needs a changelog note. If the language
  change would make an existing script mean something different, that
  is a `/2`.
- Tightening `limits` is allowed in a `/1` revision (a script that
  passed may then hit the budget and fail closed). Loosening limits is
  also allowed and cannot make a previously accepted script invalid.
- `files.entry` and the required layout do not change within `/1`.
- A printed profile is itself versioned by `schema`. Tensorseed
  rejects unknown fields if it is asked to read a profile file back
  (so a typo fails closed). Editors that pin a profile copy should
  pin the Tensorseed version it came from.

#### 10.1.3 Optional embedded editor later

An optional editor view inside Tensorseed Desktop is a later step, not
part of the first policy work. It waits until a suitable editor is
stable and public. If it is added, it loads the same
`ts.policy-host/1` profile, writes the same `policy.rhai` files, and
does not change the security boundary: Desktop would still hand the
exported script to Tensorseed's restricted engine. Until then, users
edit scripts by hand or in any external editor that understands the
profile, and Desktop has no editor dependency.

### 10.2 Sandboxed WebAssembly encoder plugins (later still)

If third parties want to ship an attestation encoder without a pull
request, a sandboxed WebAssembly component (for example the Component
Model) could be the plugin format. This adds a host runtime and a
versioned interface, so it is not a first step.

Build this only after two or three external encoders exist, the
`tensorseed-attest` trait has settled, and the crate is ready to
publish (decision 10). Even then, a plugin may encode a plan or a
payload. It may not replace native verification of claims, responses,
or catalog signatures.

---

## 11. Sources

- Existing formats and behavior: `docs/INTEGRATE-A-MARKETPLACE.md`
  sections 4 to 6 and 13, `docs/SELL-INFERENCE.md`,
  `docs/plans/verified-serving.md` sections 3, 4, 5, 8, 11.
- Code: `crates/tensorseed-verify/src/{claim,response,revocation,claim_check}.rs`,
  `crates/tensorseed-app/src/{signing,sign_proxy,challenge}.rs`,
  `crates/tensorseed-cli/src/{cli,signing,challenge}.rs`,
  `crates/tensorseed-wasm/src/serving.rs`, `npm/verify/`.
- EAS contract and schema references are those already cited in
  `verified-serving.md` section 4. Vendor references for hardware
  attestation are those cited in `verified-serving.md` section 8.
