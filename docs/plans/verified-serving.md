# Draft: verified serving

Status: **draft for discussion**. Built for 0.3.0: logprob challenges
(`tensorseed reference-logprobs` and `tensorseed check-endpoint`, section
5.7) and response signing (`tensorseed response-key`, `claim-serving`,
`sign-responses`, `serve-inference --sign`, `verify-response`, and
signature checks in `check-endpoint`, section 5.8). On-chain
registration (section 4, `attest-serving` and `check-attestation`) is
built in 0.4.1 (unreleased) for EAS and a generic JSON payload; the dispute
tools and the evidence bundle are not implemented. Field names, command names, header
names, and the EAS schema string below are proposals. They are not a
released schema; the built file formats are versioned `/1` and may
still change before release.

Publisher: Tuned Chaos. License: AGPL-3.0-or-later.
Date: 2026-11-13. Revised the same day: the primary live check is signed
responses plus rare logprob challenges (section 5). Full-generation
spot checks are a dispute tool (section 6).

This draft is meant to be read with a marketplace partner. Tensorseed's
part is deliberately small: a signed claim, response signing on the
seller's machine, helpers that never hold wallet or marketplace keys,
offline reference generation, and a check client. Stake custody,
adjudication, offer routing, and buyer-facing badges belong on the
marketplace side. Tensorseed is token-neutral: it has no dependency on
any marketplace token, does not hold or promote one, and does not
require one to write, register, or check a claim.

---

## 1. Goal

A buyer or a marketplace should be able to answer, with increasing
strength:

1. What does the seller *claim* to be serving (which catalog, which
   revision, which file or quantization, which endpoint)?
2. Is that claim public, permanent, and revocable on a chain the
   marketplace already uses, and does the named manifest hash really
   appear in a signed Tensorseed catalog for that model?
3. Can a given answer be attributed to that seller (signed responses)?
4. Do rare, precomputed logprob challenges show that the live endpoint
   behaves like those hashed weights?
5. (Dispute only.) Do longer, full-generation checks still agree, if a
   challenge is contested?
6. (Optional, premium.) Does a hardware handshake at connection setup
   show that a measured guest, on a confidential GPU, loaded those
   weights?

A catalog hash match is necessary and cheap. It proves the seller
pointed at a real, signed revision. It does not prove those bytes are
what answers the buyer: a seller could hold the real weights, pass a
hash check, and still route traffic to a cheaper model.

A chain cannot see inside a seller's server, so it cannot close that
gap by itself. Signed responses make misrepresentation attributable.
Rare logprob challenges, whose expected values are computed once
offline and reused, test what is actually answering without a second
live model running in parallel. Hardware attestation is the only true
handshake: the check happens when the connection opens, not on every
request.

Even a signed claim proves what the seller asserts, not what actually
runs. That limit is already stated in SPEC 19.1. Layers 5 and 8 are
how the gap is narrowed.

## 2. What exists today (unreleased 0.3.0)

`tensorseed serve-inference` (SPEC 19.1, `tensorseed_app::inference`)
verifies a local copy against the signed catalog, gates on the commercial
serving mark (SPEC 11.1), starts llama.cpp or vLLM, waits for `/v1/models`,
and writes `.tensorseed/served-weights.json` with schema
`ts.served-weights/0`. Version 0 is unsigned and provisional. The file
records the catalog name, the manifest key, the SHA-256 of the signed
manifest value, the repo, the revision, the license and mark, the runtime,
the entrypoint (a GGUF path or the safetensors directory), the served
model id, the local and public base URLs, every verified file hash, and
`created_at`. Readers must not treat that file as proof.

The guide in [SELL-INFERENCE.md](../SELL-INFERENCE.md) shows how to put a
TLS reverse proxy in front of the runtime and list the endpoint on an
OpenAI compatible marketplace. A typical marketplace works like this: a
seller lists a model id, a public `base_url`, and a price; the
marketplace health-checks the seller's `/models` endpoint and, when
several sellers list the same id, routes to a healthy offer. Buyers get
one base URL. Prepaid funds may sit in on-chain escrow (for example USDC
on Base, or a separate rail on another chain such as Robinhood Chain);
agents may also pay per call with x402 on Base. Tensorseed has no marketplace code, no
wallet, and no token in that flow, and this draft keeps it that way.

Version 1, defined below, replaces the placeholder. Version 0 remains
readable so existing `serve-inference` output does not break. Anything
that needs a claim as evidence must require `schema` equal to
`ts.served-weights/1` and a valid signature.

## 3. Layer 1: the signed served-weights claim (`ts.served-weights/1`)

### 3.1 Fields

The document lives at `.tensorseed/served-weights.json` (same path as
version 0) or is copied next to a listing. Proposed fields, extending the
version 0 record:

```json
{
  "schema": "ts.served-weights/1",
  "signed": true,
  "catalog": {
    "name": "tensorseed",
    "publisher_key_id": "CE1E0E3D543DFFB8",
    "manifest_key": "ts/v1/repo/model/<org>/<name>/rev/<commit>",
    "manifest_sha256": "<sha256 of the signed manifest value>"
  },
  "type": "model",
  "repo": "<org>/<name>",
  "revision": "<hf commit, 40 lowercase hex>",
  "license": {
    "id": "apache-2.0",
    "class": "open",
    "commercial_serving": "allowed",
    "rights_asserted": false
  },
  "runtime": "llama-cpp",
  "engine_version": "<runtime-reported version string>",
  "entrypoint": { "kind": "gguf", "path": "<file>.gguf" },
  "served_model_id": "<id listed on /v1/models>",
  "base_url": "http://127.0.0.1:8090/v1",
  "public_base_url": "https://llm.example.com/v1",
  "files": [ { "path": "...", "size": 0, "sha256": "..." } ],
  "seller_wallet": "0x<40 lowercase hex>",
  "response_key": { "alg": "ed25519", "pubkey": "<32-byte public key, 64 lowercase hex>" },
  "logprobs": "required",
  "started_at": "2026-11-13T21:01:42Z",
  "created_at": "2026-11-13T21:01:42Z",
  "expires_at": "2026-12-13T21:01:42Z",
  "claim_sha256": "<sha256 of the canonical unsigned body, 64 lowercase hex>",
  "sig": { "alg": "eip191", "value": "0x<65-byte signature, hex>" }
}
```

Notes on names, so this stays aligned with 19.1:

- `catalog.manifest_sha256` is the manifest hash: the SHA-256 of the
  signed manifest value already stored in version 0. A marketplace
  should check that this hash is the signed catalog entry for `repo`
  and `revision` before treating the claim as verified.
- `entrypoint` is the quantization or file: `kind` is `gguf` with a
  relative `path`, or `kind` is `directory` for a safetensors checkpoint
  (same tagged enum `serve-inference` already writes).
- `runtime` is `llama-cpp` or `vllm`. `engine_version` is new in version 1
  and should be the version string the binary reports, not a Tensorseed
  version.
- `public_base_url` is the endpoint buyers and the marketplace call. It
  must be an `https` URL ending in `/v1` (or the exact public base the
  seller listed). `base_url` may stay loopback, as in version 0.
- `seller_wallet` is an Ethereum address, stored lowercase (no checksum
  mixed in) so the canonical bytes are unique. Verifiers accept an EIP-55
  checksum and normalize. **Status (0.4.0, built):** a tagged
  `solana:<base58 Ed25519 public key>` wallet, signed raw with Ed25519,
  is also accepted; the bare `0x` form is unchanged
  ([multi-chain-claims.md](https://github.com/TunedChaos/TensorSeed/blob/main/docs/plans/multi-chain-claims.md) section 3).
- `response_key` is a dedicated Ed25519 public key used only to sign
  responses (section 5.1). It is named in the claim so it is bound to
  `seller_wallet`. It is not the catalog publisher key and not a
  marketplace key. The matching secret stays on the seller's machine.
- `logprobs` is `required` for the logprob-verified tier, or `none` if
  the engine cannot return logprobs. A `none` offer may still carry a
  signed claim and signed responses, but it is not in the verifiable
  tier (section 5.6).
- `started_at` is when this serving period began. `created_at` is when
  this document was written. They are often the same instant.
- `expires_at` (added in 0.3.1, optional) is when the claim stops being
  valid. It must be later than `created_at`. Section 3.4 has the rules.
- The catalog publisher key does not sign this document. The seller's
  wallet does, so the claim binds to the same address the marketplace
  already uses as the seller identity.

### 3.2 Canonical form

The unsigned body is the JSON object with every field above except
`claim_sha256` and `sig`. Canonicalization is the same rule as SPEC 6.4:
UTF-8, object keys sorted at every nesting level, no insignificant
whitespace. Tensorseed already implements this in `tensorseed_core`
(`to_canonical_vec`). Timestamps are RFC 3339 UTC. Hex hashes, the
wallet address, and `response_key.pubkey` are lowercase.

```
unsigned          = canonical JSON of the object without claim_sha256 or sig
claim_sha256      = SHA-256(unsigned), 32 bytes, stored as 64 lowercase hex
eip191_message    = "tensorseed served-weights/1:\n" || claim_sha256
sig.value         = Ethereum personal_sign (EIP-191) of eip191_message
                    by seller_wallet
```

Verification:

1. Reject any document whose `schema` is not `ts.served-weights/1`.
2. Rebuild the unsigned body, canonicalize it, and check `claim_sha256`.
3. Recover the signer of `sig.value` over `eip191_message` and require it
   to equal `seller_wallet` (after lowercase normalization).
4. Re-check `catalog.manifest_sha256` against a locally verified catalog
   manifest for the same `repo` and `revision`, and check that `files`
   match that manifest.
5. Require `public_base_url` to use `https` when the claim will be
   published.
6. Require `response_key.alg` to be `ed25519` and the public key to be
   32 bytes.

As built (section 5.8), `signed` is also left out of the unsigned body,
so attaching `sig` and setting `signed` to true does not change
`claim_sha256`.

Since 0.3.1 the hashed fields also have exactly one allowed form, so
hashing the received bytes and hashing the parsed claim cannot differ:
optional fields (`public_base_url`, `seller_wallet`, `expires_at`) are
present with a value or left out, never `null`;
`catalog.publisher_key_id` and `license.id` are always present (`null`
when unknown); and no object at any level has unknown fields (0.3.0
ignored unknown fields inside `catalog`, `license`, `entrypoint`, and
`files`, so they could be shown without being hashed). Claims in any
other form are rejected. Every claim Tensorseed wrote already had this
form, so no hash changed (INTEGRATE-A-MARKETPLACE.md section 4.3).

EIP-191 is the proposed default because Tensorseed can print the exact
message and an external wallet can sign it, with no Tensorseed-held key.
EIP-712 (a typed "ServedWeights" struct the wallet can display) is an
open alternative; if it is chosen, `sig.alg` becomes `eip712` and the
domain and types will be written down here before anyone ships a signer.
Do not accept both algorithms in one schema revision.

### 3.3 What the claim does not prove

The signature binds the seller wallet to a statement about a catalog
revision, a file, an endpoint, and a response-signing key. A catalog
lookup can confirm that `manifest_sha256` is genuine. None of that
proves that the process listening on the endpoint loaded those bytes,
that it still does so an hour later, or that every request is served
by the same weights. Changing the weights, the file, the endpoint,
the served model id, or the response key requires a new claim. The
previous claim should be revoked in the seller's revocation list
(section 3.4) and, when it was attested, on chain (section 4.3).

### 3.4 Expiry and revocation (built in 0.3.1)

Code: `tensorseed_verify::claim` (`expires_at`),
`tensorseed_verify::revocation`, and the `expiry` and `revocation` checks
in `tensorseed_verify::claim_check`.

**Expiry.** `expires_at` is an optional RFC 3339 UTC time inside the
signed body, so it is covered by `claim_sha256` and the wallet
signature. It is written only when set: a claim without it hashes
exactly as it did in 0.3.0, and every 0.3.0 claim still loads and
verifies. A claim that has it cannot be read by a 0.3.0 binary (the
claim reader rejects unknown fields), so sellers who must stay readable
by 0.3.0 tools leave it out. Rules:

- A claim whose `expires_at` is malformed, or not later than
  `created_at`, does not verify.
- Verifying the claim itself never reads the clock. Callers compare
  `expires_at` with their own time: `check-claim` fails a claim when
  `now > expires_at`, and warns when the claim has no `expires_at`
  (`--require-expiry` makes that a fail).
- A signed response is checked against the claim's expiry only after its
  signature verifies: a response whose signed `timestamp` is later than
  `expires_at` fails with `claim_expired`. A response signed before the
  expiry stays verifiable afterwards, so saved evidence does not rot.
- `claim-serving --expires-in 30d` and `serve-inference --sign
  --expires-in 30d` set it (1 hour to 400 days; default: no expiry).
  When an existing claim says the same thing, it is kept only while more
  than half of the requested lifetime remains; otherwise a fresh claim is
  written and needs a fresh wallet signature. An expired or revoked
  claim is never reused, and the signing proxy refuses to start with
  one.

**Revocation.** A revocation names one claim and is signed by a key that
the claim itself names, so it needs no trusted host:

```json
{
  "schema": "ts.claim-revocations/1",
  "revocations": [
    {
      "claim_sha256": "<64 lowercase hex>",
      "revoked_at": "2026-11-25T00:00:00Z",
      "reason": "superseded",
      "response_sig": "<Ed25519 signature by the claim's response key, 128 lowercase hex>",
      "wallet_sig": { "alg": "eip191", "value": "0x<65-byte signature, hex>" }
    }
  ]
}
```

Both signatures cover the same message, with a newline after every line
including the last:

```
ts.claim-revocation/1
claim_sha256=<claim_sha256>
revoked_at=<revoked_at, exactly as written in the entry>
reason=<reason>
```

`response_sig` is a plain Ed25519 signature over those bytes with the
claim's `response_key`. `wallet_sig` is EIP-191 (`personal_sign`) over
the same bytes by the claim's `seller_wallet`. An entry needs at least
one of them, and every signature present must verify, or the entry is
ignored (and reported). Either key alone can revoke; nothing can undo a
revocation. The worst a leaked response key can do with this format is
revoke the seller's own claim.

`reason` is 1 to 32 characters of `a-z`, `0-9`, `_`. Tensorseed writes
`superseded`, `stopped`, `key_compromised`, and `other`, and reads any
value in that alphabet. A revocation takes effect at `revoked_at`:
responses signed at or after that time fail with `claim_revoked`, and
`check-claim` fails the claim once the time has passed (a future time is
a warning). `key_compromised` is different: it makes every response under
the claim untrusted, whenever it was signed, because the signer may not
have been the seller.

The list itself is not signed. Each entry is checked against the claim
it names, so a list can be merged, copied, and mirrored by anyone, and a
marketplace can keep its own list next to the seller's. A list holds at
most 10,000 entries, and the CLI and the npm package fetch at most 4 MiB.

**Publishing.** `tensorseed revoke-claim <claim>` signs an entry with the
local response key and adds it to `revocations.json` next to the claim
(`--out` for another file; an entry for the same claim signed by the
same keys replaces the earlier one). `--print-message` prints the exact wallet
message; `--wallet-sig 0x...` attaches the wallet signature, and
`--no-response-key --wallet-sig 0x...` revokes with the wallet alone
when the response key is lost. Pass the same `--at` to both steps. The
signing proxy serves the file at
`/.well-known/tensorseed/revocations.json`, re-reading it on every
request (404 when the seller has none, 503 when it does not parse).
`check-claim`, `verify-response`, and `check-endpoint` fetch that path
next to a claim read from a URL (`check-endpoint` otherwise fetches it
from the endpoint it checks), take more lists with
`--revocations <file|URL>`, and skip the seller's list with
`--no-revocations`. In `check-claim` and `check-endpoint` a revocation in
effect fails the run, a future one is a warning, a 404 changes nothing,
and a seller list that cannot be read or does not parse makes a passing
run inconclusive (the claim may be revoked); a list passed with
`--revocations` that cannot be read is an error. `verify-response` stops
with an error on an unreadable list. The `ts.check-endpoint/1` report
gains an optional `revocation` object.

This is the off-chain counterpart of section 4.3, and needs no chain. A
seller who also attested the claim should revoke both.

---

## 4. Layer 2: on-chain registration on Base (EAS)

The [Ethereum Attestation Service](https://docs.attest.org/) is a pair of
contracts (a schema registry and an attestation contract) that already
exist on Base as OP Stack predeploys. A seller posts a compact record
that points at the off-chain claim. Anyone can read it, and the seller
can revoke it.

### 4.1 Contracts on Base mainnet

These addresses are the official EAS deployments on Base, also listed in
the Base contract reference:

| Contract | Address | Sources |
|---|---|---|
| EAS (attest, revoke, getAttestation) | `0x4200000000000000000000000000000000000021` | [EAS contracts](https://github.com/ethereum-attestation-service/eas-docs-site/blob/main/docs/quick--start/contracts.md), [Base contracts](https://docs.base.org/specifications/reference/base-contracts), [Basescan](https://basescan.org/address/0x4200000000000000000000000000000000000021) |
| SchemaRegistry | `0x4200000000000000000000000000000000000020` | same sources, [Basescan](https://basescan.org/address/0x4200000000000000000000000000000000000020) |

Official EAS documents this as Version 1.0.1 on Base. The same
predeploy addresses also appear on Base Sepolia, which is the suggested
place to trial a schema before mainnet. EAS also documents later
Version 1.2.0 helper contracts on Base (`EIP712Proxy`, `Indexer`); this
draft uses only the predeployed EAS and SchemaRegistry.

Schemas already registered on Base can be browsed at
[base.easscan.org/schemas](https://base.easscan.org/schemas).

### 4.2 Proposed schema string

EAS schemas are Solidity ABI type lists
([Create a Schema](https://github.com/ethereum-attestation-service/eas-docs-site/blob/main/docs/tutorials/create-a-schema.md)).
The on-chain payload should stay small. The full claim stays off chain;
the attestation carries a hash and the fields a marketplace index needs.

Proposed schema string (exact characters, including spaces after commas):

```
bytes32 claimSha256,string catalog,string repo,string revision,string servedModelId,string publicBaseUrl,string runtime,string entrypoint,bytes32 responsePubkey,uint64 startedAt
```

Proposed registration flags:

- resolver: the zero address (no on-chain hook in this draft)
- revocable: `true`

`claimSha256` is the 32-byte SHA-256 of the canonical unsigned claim
(the same value as `claim_sha256`). `entrypoint` is a short string such
as `gguf:qwen2.5-1.5b-instruct-q4_k_m.gguf` or `directory`.
`responsePubkey` is the 32-byte Ed25519 public key from `response_key`.
`startedAt` is a Unix timestamp in UTC, equal to `started_at`.

The attester of the EAS attestation must be `seller_wallet`. A reader
rejects the pair if they differ. `refUID` is zero for a bare serving
claim. A later hardware attestation (section 8) may point at this
attestation's UID through `refUID`.

The schema UID depends only on the schema string, the resolver, and the
revocable flag, so it is known before registration. For the string above,
with no `expiresAt` field, the zero resolver, and `revocable = true`, it is
`0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c`
(computed with two independent libraries; see
`crates/tensorseed-verify/tests/fixtures/vectors/eas-schema.json`).
Tensorseed 0.4.1 embeds it as a constant. The schema still has to be
registered once on each chain it will be used on, by a wallet its owner
controls; `tensorseed attest-serving --register-schema` prints the
call data and Tensorseed never sends it. A claim's `expires_at` is carried
in the attestation's own `expirationTime`, not in a schema field.

How EAS records and revokes attestations is described in
[How EAS Works](https://github.com/ethereum-attestation-service/eas-docs-site/blob/main/docs/core--concepts/how-eas-works.md):
the attestation is stored on chain; a revocation changes its status
without deleting the original record.

### 4.3 Revocation and replacement

The schema is registered as revocable so a seller can call `revoke` when:

- they stop serving the endpoint;
- they change weights, quantization, runtime, model id, public URL, or
  the response-signing key (those changes need a new claim and a new
  attestation);
- they rotate the serving host but keep the same weights (new claim,
  new attestation, old one revoked).

Marketplaces should treat a revoked attestation as inactive immediately
after the revoke transaction confirms, and should not route buyers to
that offer. An expired attestation (`expirationTime` set at attest time)
should be treated the same way. This draft recommends `expirationTime = 0`
(no automatic expiry) plus an operational habit of revoking promptly,
rather than silent expiry, so a forgotten claim does not vanish without
a trace. That choice is open (section 13).

A seller must not leave two unrevoked attestations for the same
`publicBaseUrl` and `servedModelId` with different `claimSha256` values.
The marketplace may refuse to list the newer offer until the older
attestation is revoked.

### 4.4 Robinhood Chain

Base is the default chain for this design. Several OpenAI compatible
marketplaces already settle prepaid USDC and x402 on Base, so a Base
attestation sits next to the money rail most agents already use.

Whether EAS is deployed on Robinhood Chain is not established by the
official EAS or official Robinhood Chain documentation:

- The official EAS deployment list
  ([contracts.md](https://github.com/ethereum-attestation-service/eas-docs-site/blob/main/docs/quick--start/contracts.md))
  names Ethereum, Optimism, Base, Arbitrum One, Arbitrum Nova, Polygon,
  Scroll, zkSync, Celo, Blast, and Linea (plus testnets). It does not
  name Robinhood Chain.
- Official Robinhood Chain network documentation
  ([Connecting to Robinhood Chain](https://docs.robinhood.com/chain/connecting/))
  gives chain id 4663 for mainnet and 46630 for testnet, and does not
  mention EAS.

A third-party project, Sherwood, documents an EAS and SchemaRegistry
deployment *it* made on Robinhood Chain mainnet (4663), and notes that
easscan does not index that chain
([Sherwood EAS page](https://docs.sherwood.sh/reference/integrations/eas),
[Sherwood deployments](https://docs.sherwood.sh/reference/deployments)).
Those addresses are not an official EAS predeploy, and this draft has
not independently verified the bytecode against the official EAS
contracts. They are therefore **not** adopted as a Tensorseed default.

If the marketplace later wants the same claim on Robinhood Chain, it
should first confirm a canonical EAS deployment (official, or a
bytecode-verified copy whose operator is agreed), then register the
same schema string there. Until that is done, treat EAS-on-Robinhood as
unknown and keep registration on Base.

### 4.5 What Tensorseed will and will not send

`tensorseed attest-serving` (section 11) prints the EAS `attest` calldata
(to, data, and a human decode of the fields) for an external wallet or
a marketplace helper to submit. Tensorseed does not hold a private key,
does not talk to a wallet service, and does not depend on any token to
build that calldata. Gas is paid by the seller's own wallet.

---

## 5. Primary live check: signed responses and rare logprob challenges

This is the main approach. It has two parts that work together.

- **Signed responses** prove which seller answered a given request, and
  make a false claim a public, attributable offence. They do not prove
  which model produced the answer.
- **Rare logprob challenges** test whether the live endpoint matches
  the claimed weights. Expected token logprobs are computed once,
  offline, from a verified copy of that exact manifest revision and
  entrypoint, then reused by every marketplace. There is no second
  model running in parallel with production traffic.

Together they are much cheaper than running a shadow copy of the model
on every (or even many) buyer requests. Cost arithmetic is in section 7.
Full-generation comparisons are reserved for disputes (section 6).

### 5.1 Signed responses

`serve-inference` starts llama.cpp or vLLM and is not, today, on the
request path after the runtime is up. The proposed place to sign is a
small signing proxy that Tensorseed can start in front of the runtime,
on loopback, with the TLS reverse proxy in front of that:

```
client or marketplace
  -> TLS reverse proxy
  -> tensorseed signing proxy (loopback)
  -> llama.cpp or vLLM (loopback)
```

The signing key never leaves the seller's machine. Tensorseed does not
hold marketplace keys, and the marketplace does not hold the seller's
response key. Rotating the key means a new claim and a new attestation.

#### Headers

Proposed request header, set by the buyer or by the marketplace before
it forwards the call:

| Header | Value |
|---|---|
| `X-Tensorseed-Request-Id` | Opaque id unique to this call (a UUID, or 32 random bytes as 64 lowercase hex) |

Proposed response headers, set by the signing proxy:

| Header | Value |
|---|---|
| `X-Tensorseed-Claim-SHA256` | `claim_sha256` (64 lowercase hex) |
| `X-Tensorseed-Request-Id` | Echo of the request id |
| `X-Tensorseed-Served-Model` | `served_model_id` from the claim |
| `X-Tensorseed-Timestamp` | RFC 3339 UTC when the signature was made |
| `X-Tensorseed-Body-SHA256` | SHA-256 of the exact response body bytes the runtime returned, 64 lowercase hex |
| `X-Tensorseed-Signature` | Ed25519 signature over the canonical digest, 64 bytes as 128 lowercase hex |

If the request had no `X-Tensorseed-Request-Id`, the proxy mints one and
echoes it. Verifiers that sent an id must require a byte-for-byte echo.

#### Canonical digest

The proxy signs the UTF-8 bytes of this exact message (field order is
fixed, no extra whitespace, hex lowercase, a newline after each line
including the last):

```
ts.response-sig/1
claim_sha256=<64 hex>
request_id=<echoed id>
served_model_id=<id>
timestamp=<RFC 3339 UTC>
body_sha256=<64 hex>
```

The signature is raw Ed25519 (the algorithm already used inside
Tensorseed's minisign implementation) over those message bytes, with
`response_key`.

`body_sha256` covers the runtime body only: the OpenAI-compatible JSON
as returned by llama.cpp or vLLM, before any marketplace annotation.
A gateway that adds its own fields (for example a billing object) must
hash and verify the seller body first, then add fields. Verifying after
mutation would break honest signatures.

#### Who verifies, and how

A buyer or a marketplace:

1. Loads the `ts.served-weights/1` claim for `X-Tensorseed-Claim-SHA256`
   (from the listing, or by fetching a published copy) and verifies it
   as in section 3.2, including the catalog hash match.
2. Checks that `X-Tensorseed-Served-Model` equals the claimed
   `served_model_id` and the model id that was requested.
3. Checks that `X-Tensorseed-Request-Id` equals the id that was sent.
4. Checks that the timestamp is within a skew window (proposed: 5
   minutes) and not unreasonably in the future.
5. Recomputes SHA-256 of the seller response body and checks
   `X-Tensorseed-Body-SHA256`.
6. Rebuilds the canonical digest and verifies `X-Tensorseed-Signature`
   with `response_key.pubkey`.
7. Rejects a repeated `X-Tensorseed-Request-Id` for the same claim
   (replay). Marketplaces should record recent ids.

A missing or invalid signature on an offer that advertised signing is a
hard failure. Signed responses are cheap (one Ed25519 signature per
reply, on the CPU) and should be on by default for any verified listing.

What this does not prove: a seller can still run a different model and
sign that output. The value is attribution. Once logprob challenges
(or a dispute check) show a mismatch, the signed replies are evidence
tied to that seller's key and wallet, not an anonymous host.

### 5.2 Logprob challenges

The marketplace (or another checker it trusts) occasionally sends the
seller a challenge that looks like an ordinary `chat/completions`
request, but whose expected next-token logprobs are already known.

Properties:

- The expected values are generated once per catalog revision and
  entrypoint, offline, from a verified copy of the weights, with
  `tensorseed reference-logprobs` (section 11). They are reused by
  every marketplace and for the life of that set. There is no live
  parallel runner sitting beside production traffic.
- Each challenge asks for a short completion (`max_tokens` 1, or a
  few) with `temperature` 0, a fixed `seed`, `logprobs` true, and
  `top_logprobs` set (proposed: 5). That is one forward pass, on the
  order of a prefill plus one or a few output tokens, not a long
  generation.
- Challenges are sent as additional requests in the seller's stream,
  not by replacing a buyer's prompt. The buyer always gets their own
  answer.
- At a rate such as 1 in 1000 seller requests, the added inference
  cost is well under 1% (section 7).

Proposed expectation file, `ts.reference-logprobs/1`:

```json
{
  "schema": "ts.reference-logprobs/1",
  "manifest_sha256": "<same as the claim>",
  "repo": "<org>/<name>",
  "revision": "<commit>",
  "entrypoint": { "kind": "gguf", "path": "<file>.gguf" },
  "sampling": {
    "temperature": 0,
    "seed": 1,
    "max_tokens": 1,
    "logprobs": true,
    "top_logprobs": 5
  },
  "generator": {
    "tool": "tensorseed reference-logprobs",
    "runtime": "llama-cpp",
    "engine_version": "<string>",
    "note": "A reference run, not a bit-identical guarantee."
  },
  "set_hash": "<sha256 of the canonical prompts and expected values>",
  "prompts": [
    {
      "id": "lp-0001",
      "messages": [ { "role": "user", "content": "..." } ],
      "expected": [
        {
          "token": "...",
          "logprob": 0.0,
          "top_logprobs": [ { "token": "...", "logprob": 0.0 } ]
        }
      ]
    }
  ]
}
```

Reference values are per entrypoint. Two GGUF quantizations of the same
repo are two files, two `set_hash` values, and must not be compared to
each other. A safetensors directory is its own entrypoint.

#### Keeping the set secret, then revealing it

A public, fixed prompt set can be special-cased. The live challenge set
is therefore held by the marketplace (or by a shared checker the
marketplace names), not published with the mirror.

To keep the checker honest, use commit-reveal:

1. When a set is created, publish only `set_hash` (the SHA-256 of the
   canonical `ts.reference-logprobs/1` object, or a Merkle root of the
   prompt records) and the manifest hash it is bound to. The prompts
   and expected logprobs stay secret.
2. Use that set for a limited period, then retire it and switch to a
   new set with a new published hash.
3. After retirement, or when a dispute needs it, reveal the file.
4. Anyone can then run `tensorseed reference-logprobs` against a
   verified copy of the same revision and entrypoint and check that
   the revealed expectations match what the published tool produces
   (and that `set_hash` matches). The tool is part of Tensorseed, so
   the method is auditable after reveal.

Rotation should happen often enough that a revealed set is no longer
the live set. Who holds the secret copy, and whether several
marketplaces share one checker, is an open question (section 13).

#### Indistinguishability from normal traffic

If every challenge were the only request that set `logprobs: true` and
`max_tokens: 1`, a cheating seller could detect the pattern and run the
real weights only then. Challenges should therefore:

- use the same `served_model_id`, the same URL, and the same upstream
  credential as ordinary traffic;
- vary message shape and length, and not always use `max_tokens: 1`;
- carry no checker-only header the seller can see (the request id is
  fine, because honest clients send one too);
- be mixed with cover: the marketplace may also request `logprobs` on
  a small fraction of real buyer calls, so logprobs are not a signal
  by themselves. Asking an engine for logprobs on a request it is
  already serving does not take a second forward pass; it may only
  enlarge the response.

Perfect indistinguishability is not realistic. The practical bar is
that a seller cannot cheaply filter challenges out of the stream.

#### Tolerances and engines that cannot return logprobs

The same numeric caveats as any temperature 0 comparison still apply.
Thinking Machines' September 2025 note
([Defeating Nondeterminism in LLM Inference](https://thinkingmachines.ai/blog/defeating-nondeterminism-in-llm-inference/))
shows that temperature 0 APIs, and even self-hosted stacks such as
vLLM, still vary in practice, mainly because kernels are not
batch-invariant. Different engines, GPU models, and driver versions
will not be bit-identical even on the same unquantized checkpoint.

So a challenge compares logprobs with a stated tolerance, and a failure
has to be repeatable:

1. Look up the expected logprob of each reference token (and the
   top-k list when present) in the seller's `logprobs` payload.
2. Proposed starting threshold: a mean absolute deviation of 0.5 nats
   or less on the reference-token logprobs for that challenge, with a
   cap on per-token spikes. This is a starting point for calibration,
   not a claim about any one model.
3. Repeat a failing challenge a small number of times (proposed:
   three) before it counts as evidence.
4. Hard failures, no tolerance: wrong model id, HTTP error, missing
   `logprobs` on a listing that claimed `logprobs: "required"`, or a
   distribution that is clearly a different model (for example a 1B
   stand-in for a 70B).

An engine or listing that cannot return logprobs cannot be in the
logprob-verified tier. It may still be listed with a signed claim and
signed responses (`logprobs: "none"`). Buyers should see that as a
weaker, "unverified" (or "claim only") mark. There is no honest way to
run this primary check without logprobs.

A swapped model, a different quantization, or a much smaller stand-in
is expected to fail the logprob distance quickly. An honest seller on a
different GPU than the reference machine should usually pass after
calibration. That last sentence needs real measurements before any
deposit is at risk.

### 5.3 Challenge flow

1. At a low rate, the marketplace picks a secret prompt from the
   current committed set for that `manifest_sha256` and entrypoint,
   and sends it to the seller's `base_url` as an ordinary
   `chat/completions` call, with the request id and sampling above.
2. It verifies the signed response (section 5.1), then compares
   logprobs (section 5.2).
3. On a repeatable failure it stores evidence (section 5.4), may
   pause the offer, and starts whatever adjudication it has defined.
4. On a formal dispute it may also run a full-generation check
   (section 6) and, after the set is retired, reveal the challenge
   file so others can audit the expectations.

Health checks (liveness of `/models`) and logprob challenges (weight
identity) are different. A live endpoint can still be serving the
wrong weights.

### 5.4 Evidence format

Proposed bundle, `ts.challenge-evidence/1`, as canonical JSON:

- the claim (`ts.served-weights/1`) and its EAS UID and transaction;
- the `set_hash` and prompt ids (not necessarily the secret prompts
  until reveal);
- each request (URL, headers with secrets removed, body) and each
  response (status, headers, body, time), including the signature
  headers;
- the comparison results, including repeat counts;
- the challenger identity and a UTC timestamp;
- a signature over the canonical bundle by the challenger.

API keys and upstream keys never appear in evidence.

### 5.5 Stake custody and adjudication

Tensorseed does not hold deposits, does not slash, and does not decide
disputes. If a marketplace wants a financial backstop, it defines that
separately from its existing buyer prepaid escrow and seller settlement
of earnings. Marketplaces that publish their rails today typically
describe those buyer and settlement rails, not a seller listing bond. A seller deposit for
verified serving would be new marketplace work, not a change to those
rails, and not something Tensorseed can do on its own.

This draft does not require any particular token. A stable prepaid rail
the marketplace already uses is the obvious choice if a bond is added.

### 5.6 Tiers, in short

| Tier | What is required | What a buyer can believe |
|---|---|---|
| Claim only | Valid `ts.served-weights/1` and catalog hash match; optional signed responses | The seller claimed these weights. The catalog hash is real. |
| Logprob-verified | The above, `logprobs: "required"`, signed responses, and passing rare challenges | In addition, the live endpoint has been matching precomputed logprobs of those weights, statistically. |
| Hardware-attested | The above (or at least the claim), plus section 8 | A measured confidential guest reported loading those weights at handshake time. |

### 5.7 As built in 0.3.0 (`reference-logprobs`, `check-endpoint`)

Code: `tensorseed_app::challenge` (shared with Desktop) and
`crates/tensorseed-cli/src/challenge.rs`. Choices made where the draft
was open:

**Reference file.** `ts.reference-logprobs/1` has the fields shown in
5.2 plus: `manifest_key`; `entrypoint_sha256` (the GGUF file hash from
the signed manifest, absent for a directory); `generator.tensorseed_version`;
`generator.request_extra` (engine specific request fields, see below);
`generation` (`method` is `ts.challenge-gen/1` or `file`, the generator
`seed` when generated, and `count`); a random 32-byte `salt`; and
`created_at`. A prompt has either `messages` (sent to
`/chat/completions`) or `prompt` (sent to the legacy `/completions`), and
`expected` holds one entry per generated position. Logprobs are rounded
to 6 decimals. The copy is verified against the signed manifest before
any request, with the same `verify_copy` that `serve-inference` uses,
and the runtime is started with the same `LaunchPlan` on a private
loopback port (or `--endpoint` names a running server).

**`set_hash`.** SHA-256 of the canonical JSON (SPEC 6.4) of the whole
reference object with the `set_hash` field removed. That covers the
bindings, decoding, prompts, expected values, and the salt. The salt
makes the hash a hiding commitment even for guessable prompts. A
verifier re-serializes with the same canonical rule; float formatting is
serde_json's shortest round trip, so a verifier in another language
should parse and re-serialize the same way or use Tensorseed. No Merkle
root is used yet (open question 16).

**Secret and public parts.** `--out` writes the whole file, owner-only on
Unix. `--commitment` writes `ts.reference-logprobs-commitment/1`:
`set_hash`, manifest hash and key, repo, revision, entrypoint and its
hash, decoding, generator, generation method, prompt count, and
`created_at`. It has no prompts, expected values, salt, or generator
seed. `check-endpoint --expect-set-hash` refuses a file whose hash does
not match a published commitment, and every load rejects a file whose
contents no longer match its own `set_hash`.

**Prompt generator `ts.challenge-gen/1`.** For prompt `i` (0 based), the
byte stream is `SHA-256("tensorseed challenge-gen/1\n" || seed || be32(i) || be32(block))`
for `block = 0, 1, ...`. Byte 0 picks one of 8 templates, byte 1 adds a
fixed system message when odd, byte 2 sets the word count (`3 + b % 18`),
and one byte per word indexes a fixed 256-word list. Ids are `lp-0001`
onward. The templates and word list are constants in
`tensorseed_app::challenge`, pinned by a test vector. A secret set uses
a random seed, stored only in the secret file.

**llama.cpp prompt cache.** A live run showed that llama.cpp's prompt
cache changes logprobs between identical requests (the first request
and its repeats differ by tenths of a nat). Reference runs on llama.cpp
therefore send `cache_prompt: false` and record it in
`generator.request_extra`, so every value comes from a full prefill.
`check-endpoint` does not send it by default, so challenges stay
ordinary requests; `--no-prompt-cache` sends it for self-checks.

**Tolerance math.** At each position, each reference token (the chosen
token plus its top-k) is looked up in the endpoint's chosen token plus
top-k. A present token contributes `|actual - expected|`. An absent
token's logprob can be no higher than the smallest value the endpoint
listed (the floor), so it contributes the lower bound
`max(0, expected - floor)`. Comparison stops after the first position
whose chosen token differs, because later positions follow different
text. A challenge passes when the mean deviation is at most
`--max-mean-abs` (default 0.5 nats) and no single deviation exceeds
`--max-token-abs` (default 2 nats). Both are uncalibrated starting points
(0.3.1 adds calibration and a set decision, section 5.7.1).

**Verdicts and repeats.** A challenge outside tolerance is re-sent up to
`--repeats` attempts in total (default 3) and is `fail` only when every
attempt fails. A pass after a failed or errored attempt is
`inconclusive`. Transport errors, timeouts, and HTTP errors are
`inconclusive`; a response without logprobs is `unsupported`. Overall:
any `fail` is `fail`; all `pass` is `pass`; all `unsupported` is
`unsupported`; anything else is `inconclusive`. Exit codes are 0, 1, and 2
(2 also for setup errors such as a changed reference file). The model id
defaults to the reference file's `repo`. `--sample N` picks challenges
by `SHA-256(sample_seed || id)` order, so a run is reproducible from the
printed seed.

**Report.** `--json` prints `ts.check-endpoint/1`: the base URL, model
id, the reference bindings and `set_hash` (no prompts or expected
values), decoding, tolerances, repeats, concurrency, timeout, the
sample request and seed, the overall verdict and counts, and per
challenge the verdict, attempts, comparison (compared tokens, positions,
mean and max deviation, missing tokens, whether the first token
matched, divergence position), per-attempt means, reason, and elapsed
time. API keys are read from the variable named by `--api-key-env` and
never appear in arguments, output, or reports. This is not yet the
`ts.challenge-evidence/1` bundle of 5.4.

**First measurements (one CPU host, llama.cpp build 12366, not a
calibration).** Reference: 32 generated prompts from
`Qwen/Qwen2.5-1.5B-Instruct-GGUF` q2_k, one token, top 5. Against the
same file served by `serve-inference`: all challenges passed, with
per-challenge mean deviations up to about 0.36 nats from batching and
KV layout, even with the prompt cache off. Against q3_k_m of the same
revision: overall fail, 19 of 32 challenges failed, mean deviation about
0.81 nats. Against Qwen2.5-0.5B-Instruct q4_k_m served under the 1.5B
model id: overall fail, 23 of 32 failed, mean deviation about 0.83 nats.
Individual challenges of a wrong model can still pass, which is why a
verdict needs several challenges. The gap between honest noise and a
different file is narrower for low-bit quantizations, so open question 7
still stands.

### 5.7.1 Changed in 0.3.1 (false fails, set decision, calibration)

0.3.0 failed honest sellers. Against the same q2_k file it was referenced
from, `check-endpoint` with the default tolerances passed 1 run in 11 on
the 0.3.0 reference set. Measured causes, in order of weight:

1. **Logprobs are not a function of the request.** On CPU, llama.cpp
   with several threads returns different logprobs for the same request
   from run to run and with server state (prompt cache, KV slots, batch
   neighbors). With one thread (`-t 1 -tb 1`) the values were stable and
   equal to the most common multi thread value; one slot (`-np 1`) alone
   was not enough. Decoding parameters were identical on both sides.
2. **A single sample reference.** 0.3.0 recorded one response per
   challenge. When that one response was an unlucky draw, the challenge
   sat near or over tolerance for every honest run (one 0.3.0 challenge
   averaged 0.435 nats against the stable value). In a simulation of
   single sample references, 2 of 10 had such a permanent outlier.
3. **Low bit quantizations.** q2_k has flat next-token distributions:
   tail tokens move by more than a nat, and the floor bound for a
   missing token adds large deviations.
4. **Repeats do not help** because the drift is correlated (repeats often
   return identical values), and **one failing challenge failed the run**.

Tokenization and top-k alignment were checked and are not a cause: the
comparison is by token string over the reference top-k, and the floor
bound is a lower bound, not a guess.

**Fixes.**

- `reference-logprobs --samples N` (default 5) makes N whole passes over
  the set and records the per-token median at each position
  (`generator.samples`, absent for one sample). A token listed by fewer
  than half the samples is dropped; later positions use only samples that
  agree on the earlier tokens.
- **Set decision `ts.set-decision/1`.** The per-challenge verdict is
  unchanged (mean over the reference top-k with the floor bound, and the
  per-token cap). The run is then decided over the set: any unsigned or
  badly signed response under a claim fails; fewer than half the sampled
  challenges scored is `inconclusive`; the run fails when more than
  `--max-fail-fraction` of the scored challenges fail (default 0.25) or
  when the median per-challenge mean deviation exceeds `--max-median`
  (default 0.35 nats); otherwise it passes. `--max-fail-fraction 0`
  restores the 0.3.0 rule. The report gains `decision` (rule, scored,
  failed, fail fraction, median, signature failures, reason) and
  `tolerance_source`; `tolerance` gains `max_fail_fraction` and
  `max_median_mean_abs`, which default when absent, so 0.3.0 reports and
  commitments still parse.
- **`calibrate-reference`** runs the whole set N times (default 10)
  against the reference engine and writes a `calibration` block into the
  reference file: method `ts.calibrate/1`, runs, engine, margin (default
  1.5), the observed spread (per-challenge mean p50, p90, p99, max; token
  max; largest run median; first token match rate), and the derived
  tolerance. `max_mean_abs` is `max(p99 + 0.1, p90 x margin)`,
  `max_token_abs` is `max(token max + 0.25, 0.5)`, `max_median_mean_abs`
  is `max(run median x margin, run median + 0.15)`, each rounded up to
  0.05; the fail fraction is kept. The block is covered by `set_hash`, so
  calibrating changes the hash and the commitment (which gains
  `tolerance`). `check-endpoint` uses flags first, then the calibration,
  then the defaults.
- **Compatibility.** 0.3.0 reference files load unchanged and keep their
  `set_hash`. Files written by 0.3.1 with `--samples` above 1 or a
  calibration are rejected by 0.3.0 binaries, which deny unknown fields.

**Validation (one CPU host, 8 threads, llama.cpp build 12366, real
endpoints).** Honest seller: the q2_k file behind `serve-inference
--sign`. Dishonest sellers: other files served under the claimed model id
behind a valid signing proxy and claim.

| Setup | Runs | Result |
| --- | --- | --- |
| Honest, calibrated q2_k set (32), `--sample 8` | 25 | 25 pass; worst run 1 of 8 outside tolerance, median 0.27 |
| Honest, calibrated set, all 32 | 10 | 10 pass; worst run 1 of 32 outside |
| Honest, uncalibrated 5 sample set, defaults, all 32 | 10 | 10 pass |
| Honest, the 0.3.0 reference set (16), defaults | 10 | 10 pass (0.3.0: 1 pass in 11) |
| q3_k_m, q4_k_m, Qwen2.5-0.5B q8_0, calibrated set, `--sample 8` | 10 each | 30 fail; failing fraction 0.38 to 1.00 |
| The same three, all 32 | 3 each | 9 fail; 69 to 84% of challenges fail, medians 0.64 to 0.80 |
| The same three, the 0.3.0 set, `--sample 8` | 3 each | 9 fail |
| Honest responses with logprobs shifted 0.3 to 0.9 nats, signatures kept | 5 | 5 fail (8 of 8 signatures invalid) |
| The same shift, signatures stripped and the claim hidden | 5 | 5 fail on the logprobs (medians 0.48 to 0.55) |

**Per quantization.** The honest spread depends on the file; calibrate
each set rather than relying on the defaults. Observed on the same host:

| File | p50 | p90 | p99 | Token max | Largest run median | Calibrated tolerance (mean, token, median) |
| --- | --- | --- | --- | --- | --- | --- |
| q2_k | 0.167 | 0.278 | 0.384 | 0.892 | 0.198 | 0.5, 1.15, 0.35 |
| q4_k_m | 0.105 | 0.187 | 0.272 | 1.051 | 0.138 | 0.4, 1.35, 0.3 |

Against the calibrated q4_k_m set with `--sample 8`: honest 15 of 15
pass (no challenge outside tolerance); q2_k, q3_k_m, and the 0.5B model
5 of 5 fail each. The neighboring quantization is the closest case
(q3_k_m: 38 to 50% failing, medians 0.36 to 0.50 against limits of 25%
and 0.3), so use `--sample 16` or more when a seller could swap in an
adjacent quantization. The defaults (0.5, 2.0, 0.35, 25%) suit q2_k to
q8_0 sets without calibration; tighter calibrated limits catch more.
These are one host's numbers, not a GPU calibration; open question 7
narrows but stands.

### 5.8 As built in 0.3.0 (response signing)

Code: `tensorseed_app::signing` (key, claim, digest, verification),
`tensorseed_app::sign_proxy` (the proxy), `check_signature` in
`tensorseed_app::challenge`, and `crates/tensorseed-cli/src/signing.rs`.
Choices made where the draft was open:

**Response key.** `tensorseed response-key create` writes
`response-key.json` (`ts.response-key/1`: `alg` `ed25519`, the 32-byte
`secret` seed and `pubkey` as hex, `created_at`) next to the config
file, owner-only (mode 0600 on Unix, written to a temporary file and
renamed). Loading refuses a key file that group or others can read. The
secret is never printed, logged, or accepted on the command line; only
the public key is shown, and `Debug` output shows only the public key.
An existing key is not replaced without `--force`. `--out` and
`--response-key` take another path.

**Claim.** `ts.served-weights/1` has the fields of 3.1. `seller_wallet`,
`public_base_url`, and `sig` are optional. `claim_sha256` is the SHA-256
of the canonical JSON without `claim_sha256`, `sig`, **and `signed`**
(a deviation from 3.2, so adding the wallet signature does not change
the hash the wallet signed). The EIP-191 message is exactly
`"tensorseed served-weights/1:\n" || claim_sha256`. Tensorseed prints it
and never holds a wallet key; `claim-serving --sig 0x...` recovers the
signer (secp256k1, `v` of 27, 28, 0, or 1, low-s only) and attaches the
signature only when it equals `seller_wallet`. Wallets are stored as
`0x` and 40 lowercase hex; EIP-55 input is accepted and normalized.
Verification does steps 1, 2, 3, and 6 of 3.2, and step 5 as a warning.
Step 4 (catalog match) is done when the claim is written, because
`claim-serving` and `serve-inference --sign` verify the copy against
the signed manifest first; `check-endpoint` additionally requires the
claim's `manifest_sha256` and entrypoint to equal the reference file's.
`verify-response` does not re-check the catalog. Version 0 records stay
readable.

**Writers.** `tensorseed claim-serving <dir|org/name>` is for sellers who
run their own engine: it verifies the copy, applies the license gate,
reads the engine version from the runtime's `--version` (or
`--engine-version`), and writes the claim to
`.tensorseed/served-weights.json` (or `--out`). `--base-url` is the
signing proxy URL (default `http://127.0.0.1:8090/v1`).
`serve-inference --sign` moves the runtime to a free loopback port, puts
the proxy on the configured host and port, and writes the claim with the
proxy as `base_url`. Without `--sign`, version 0 stays the default. When
an existing claim says the same thing apart from `started_at` and
`created_at`, it is kept, so a wallet signature survives a restart.

**Proxy.** `tensorseed sign-responses --upstream <root> --claim <file>`
(standalone) or `serve-inference --sign`. It binds `127.0.0.1:8090` by
default, refuses a claim that names another response key, and refuses
an upstream ending in `/v1` (give the root). Every path is forwarded
with the method, body, and buyer headers unchanged (including
`Authorization`), except hop-by-hop headers and `Accept-Encoding`, so the
engine returns the identity encoding that the body hash covers. Bodies
are capped at 64 MiB. A valid `X-Tensorseed-Request-Id` (1 to 128
characters of `A-Z a-z 0-9 . _ ~ : -`) is forwarded and echoed; an
invalid one gets 400; a missing one is minted (32 random bytes, 64 hex).
JSON responses (any status) get the six headers of 5.1, with the digest
exactly as in 5.1. Other content types pass through unsigned with the
request id echoed. The claim is served at
`/.well-known/tensorseed/served-weights.json`, read from disk on each
request so an attached wallet signature appears without a restart; if
the file no longer hashes to the claim the proxy signs under, that path
returns 503.

**Streaming.** A `text/event-stream` response is passed through chunk by
chunk as it arrives. Its headers carry the request id, claim hash,
served model, and `X-Tensorseed-Signature-Mode: sse-trailer`. After the
engine ends the stream, the proxy appends one SSE comment line:

```
: ts.response-sig/1 timestamp=<RFC 3339> body_sha256=<64 hex> signature=<128 hex>
```

`body_sha256` covers every streamed byte before that line, and the
signature is over the same 5.1 digest. SSE parsers ignore comment lines,
so clients need no change. A verifier keeps the raw stream (for example
`curl -N -o`), splits off the final trailer, and checks it like a
header signature. A stream cut short, or one whose upstream fails, has
no trailer and is unsigned. This keeps latency unchanged and needs no
buffering; HTTP trailers were not used because browsers, many clients,
and reverse proxies drop them.

**Verification.** `tensorseed verify-response --claim <file|URL>
--headers <curl -D file> --body <file>` checks, in order: header
presence and format, the claim hash, the served model (claim and
`--model-id`), the echoed `--request-id`, the timestamp within
`--max-skew` (300 s), the body hash, and the Ed25519 signature with the
claim's key. A base URL as `--claim` fetches the well-known path. Exit 0
valid, 1 invalid or unsigned, 2 error. Replay detection (step 7) needs
state and is left to the marketplace.

**check-endpoint.** With `--claim`, or when the endpoint serves a claim
at its well-known path, every challenge carries a fresh request id and
every answer must verify. An unsigned or badly signed answer fails the
challenge outright (no repeats). The model id defaults to the claim's
`served_model_id`. `--require-signatures` makes a missing claim an
error (exit 2). The report gains a per-challenge `signature` (`status`
`verified`, `invalid`, `absent`, or `unverifiable`, and a `detail`) and
a `signatures` summary (claim source and hash, response key, the
wallet when its signature verified, and counts).

**Live smoke (one CPU host, llama.cpp build 12366).**
`Qwen/Qwen2.5-1.5B-Instruct-GGUF` q2_k from the official catalog behind
`serve-inference --sign`: a signed chat response verified; the same
response with one body byte changed, the served model header changed,
or the timestamp moved by one second failed; a streamed response with
its trailer verified and failed with one event removed; `check-endpoint`
through the proxy passed all 32 challenges with 32 signatures verified,
and straight at the runtime with the claim it failed every challenge as
unsigned. A restart kept the wallet-signed claim unchanged.

**0.4.0: usage receipts.** The proxy now also signs a
`ts.response-sig/2` receipt by default (`--receipts both`), which binds
the request body hash, method, path, status, and the engine's reported
token usage; v1 is unchanged and deprecated, and both are checked with
`verify_strict`. Code: `tensorseed_verify::receipt`. Format, rules, and
verification: [INTEGRATE-A-MARKETPLACE.md](../INTEGRATE-A-MARKETPLACE.md)
section 5, design in [multi-chain-claims.md](https://github.com/TunedChaos/TensorSeed/blob/main/docs/plans/multi-chain-claims.md)
section 4.

### 5.9 Verifier library and npm package (0.3.1)

Everything a buyer or marketplace needs to check a claim, a revocation,
a signed response, a catalog head, or a manifest entry now lives in the
verify-only crate `tensorseed-verify`: no networking, no torrent, no
serving, and no key files. The CLI, the desktop app, and the WebAssembly
build reuse it, so all three give the same answer. With
`default-features = false` (which drops minisign key generation) it
builds for `wasm32-unknown-unknown` on its own.

`crates/tensorseed-wasm` wraps it for JavaScript, and `npm/verify` is the
`@tensorseed/verify` package (ES module, Node and browsers):
`checkClaim`, `checkClaimWithCatalog` (with a `CatalogVerifier` that has
verified a snapshot and head), `checkEndpoint` (fetches the claim and the
seller's revocation list with the caller's `fetch`), `verifyResponse`,
and the signing messages. The claim report is the same
`ts.claim-check/1` JSON that `check-claim --json` prints. Node tests run
against vectors generated by the Rust crate
(`crates/tensorseed-wasm/tests/npm_fixtures.rs`), so the two cannot drift
apart unnoticed.

---

## 6. Secondary tool: full-generation checks for disputes

Longer reference-answer comparisons (many output tokens, token
agreement plus logprobs over a full completion) are useful, but they
are the wrong default for live traffic. They cost more per check, and
they are easy to mistake for "a second model running all the time."

They are not that, even when used. A `ts.reference-answers/1` file is
also generated once, offline, from the verified copy, and reused. The
cost is amortized. A live shadow model that answers every buyer prompt
in parallel would roughly double inference cost; this design does not
do that.

Use full-generation checks:

- when a logprob challenge is contested and needs a richer comparison;
- when calibrating tolerances for a new engine or GPU;
- optionally, as a rare audit, far less often than the 1-in-1000
  logprob probes.

The file shape is `ts.reference-answers/1`, bound to `manifest_sha256`
and the entrypoint, with fixed sampling (`temperature` 0, a fixed seed,
`logprobs` true, a larger `max_tokens`). `tensorseed reference-answers`
generates it. `tensorseed check-endpoint` can run this mode with a
flag, defaulting to logprob challenges.

Comparison rules (token agreement, logprob distance, required repeats,
hard failures) are the same idea as section 5.2, applied to a longer
sequence. The same numeric caveats apply. These files may be published
with the mirror, because they are not the secret live challenge set;
the secret set stays in `ts.reference-logprobs/1` until reveal.

---

## 7. Cost

This section is arithmetic under stated assumptions. It is not a
benchmark. No measured tokens-per-second or dollar figures are claimed.

Let:

- `C` be the average billed cost of one ordinary buyer request (input
  tokens plus output tokens, at the offer price);
- `C_ch` be the cost of one logprob challenge (a short prefill plus
  `max_tokens` of 1 or a few);
- `p` be the fraction of seller requests that are challenges;
- `N` be the number of prompts in a challenge set;
- `C_pre` be the one-time cost to generate that set offline
  (`N * C_ch`, once per revision and entrypoint);
- `C_sign` be the cost of one Ed25519 signature over a short message.

Then:

- Added inference cost on the live path is `p * C_ch` per ordinary
  request, or `(p * C_ch) / C` as a fraction of buyer inference.
- If we take a conservative upper bound `C_ch = C` (a challenge costs
  as much as an average buyer request, which will usually be an
  overestimate, because challenges are short), then `p = 1/1000`
  adds 0.1% to inference cost.
- If a typical buyer request is much longer than a one-token
  challenge, `C_ch` is a fraction of `C`, and the overhead is
  correspondingly lower (for example 0.01% if `C_ch` is `C/10`).
- Cover traffic that asks for logprobs on a real buyer request does
  not add a second forward pass. It may add some response bytes. That
  is not counted as `p * C_ch`.
- Precomputation `C_pre` is paid once per revision and entrypoint,
  then shared by every marketplace and every seller of that
  quantization for the life of the set. It is not a per-request cost.
- `C_sign` is a CPU signature per response. Relative to a GPU forward
  pass it is treated as negligible.
- A full-generation dispute check costs more than `C_ch` (it may be
  on the order of `C` or several times `C`, depending on
  `max_tokens`). It is incurred only when a dispute or rare audit
  needs it, not at rate `p`.
- A live parallel runner that generated a reference for every buyer
  prompt would add about 100% to inference cost. That is the path
  this design avoids.
- Hardware attestation (section 8) is paid at connection setup, not
  per request.

The 1-in-1000 rate is a starting policy, not a measured optimum. If
challenges are cheap relative to `C`, a marketplace can raise `p`
and still stay well under 1%.

---

## 8. Hardware attestation (premium tier)

This is the only true handshake in the design: the relying party
checks a hardware-signed report when the connection (or session)
opens, and does not need a per-request inference challenge to
establish what was loaded. It is optional. It needs specific hardware
and a measured software stack that most sellers will not have.

### 8.1 What the hardware actually provides

NVIDIA Confidential Computing runs the GPU in a trusted execution
environment with a hardware root of trust. When the GPU boots in
confidential computing mode it produces a cryptographically signed
attestation report. The relying party is expected to check that report
before trusting the device.

Sources:

- NVIDIA describes confidential computing on H100, including the signed
  attestation report, CC-On mode, and the need for a CPU confidential
  VM, in
  [Confidential Computing on NVIDIA H100 GPUs](https://developer.nvidia.com/blog/confidential-computing-on-h100-gpus-for-secure-and-trustworthy-ai/).
- Protected PCIe (PPCIE) for multi-GPU HGX H100 and H200, generally
  available with CUDA 12.8, and the requirement for a CPU TEE (AMD
  SEV-SNP or Intel TDX), are described in
  [Announcing NVIDIA Secure AI General Availability](https://developer.nvidia.com/blog/announcing-nvidia-secure-ai-general-availability/).
- NVIDIA's current platform list for confidential containers includes
  H100, H200, Blackwell B200, HGX B300, and RTX Pro 6000 BSE, with
  Intel TDX and AMD SEV-SNP host CPUs, in
  [Supported Platforms](https://docs.nvidia.com/confidential-computing/containers/supported-platforms).
- NVIDIA's own threat model says a successful GPU attestation does not
  validate the CPU TEE or the workload, and a CPU attestation does not
  establish the state of the GPUs. Both must be checked before secrets
  are released
  ([Trust and Threat Model](https://docs.nvidia.com/confidential-computing/virtual-machines/threat-model),
  [NVIDIA Confidential Computing overview](https://docs.nvidia.com/confidential-computing/overview)).

So a complete report for this tier is: CPU TEE evidence (TDX or
SEV-SNP) plus GPU evidence (H100, H200, or Blackwell in CC or PPCIE
mode), appraised against current reference values and certificate
revocation, plus a binding to the weights.

### 8.2 Binding the weights hash

NVIDIA's report measures the GPU identity, firmware, driver, and
confidential computing mode. It does not, by itself, name a Tensorseed
manifest hash. The binding has to be built in the measured guest:

1. The guest image and inference stack are measured (CPU RTMRs or
   equivalent, plus GPU evidence).
2. At start, the stack verifies the weights against the signed
   Tensorseed manifest (the same check `serve-inference` already does)
   and refuses to serve on mismatch.
3. The guest includes `catalog.manifest_sha256` and the entrypoint in a
   guest-issued statement that is bound to the attestation (for
   example, a hash of those values placed in a measured register, a
   nonce, or a report extension the appraiser checks).
4. Only then is the endpoint advertised under the layer-1 claim.

Without step 3, a seller could attest a genuine confidential GPU and
still load different weights inside it. With it, hash matching is
real: the protected machine hashes the weights it actually loaded,
and that hash is compared to the catalog.

### 8.3 Posting a digest on chain

The full CPU and GPU reports are too large and too sensitive to put in
an EAS payload. Proposed second schema, also revocable, registered on
the same Base contracts:

```
bytes32 claimSha256,bytes32 reportDigest,string cpuTee,string gpuModel,string ccMode,bytes32 measuredWeightsHash,uint64 createdAt
```

`reportDigest` is the SHA-256 of the concatenated, canonicalized CPU
and GPU evidence the seller published off chain. `measuredWeightsHash`
is the manifest hash the guest bound in step 3, and must equal
`claimSha256`'s underlying `catalog.manifest_sha256` (or a clearly
documented derivative). The attestation's `refUID` is the UID of the
layer-2 serving claim. Verifiers fetch the full evidence from a URL
the seller publishes, recompute the digest, and only then trust the
row.

### 8.4 Who does this today

This draft only names operators when a public source confirms the
relevant piece.

Phala Cloud documents GPU TEE instances (H200 and B300) with
`nvidia-smi conf-compute` showing `CC State: ON` and Intel TDX, and
NVIDIA local verification tools for the GPU report
([Deploy and Verify GPU TEE](https://docs.phala.com/phala-cloud/confidential-ai/confidential-gpu/deploy-and-verify)).
Phala's Trust Center documents automated verification of Intel TDX and
NVIDIA Confidential Computing evidence, and a comparison of application
measurements against on-chain records
([Trust Center Verification](https://docs.phala.com/phala-cloud/attestation/trust-center-verification)).

That is evidence that confidential GPU plus CPU TEE attestation is in
production use, and that at least one platform already checks
measurements against a chain. It is not a recipe for posting a
Tensorseed weights digest on Base, and this draft does not claim any
inference marketplace already does that for listed offers.

---

## 9. Weight fingerprinting (not used for mirrors)

A publisher who trains a model themselves can, in principle, embed a
hidden trigger so the model gives a known odd reply, or otherwise
watermark the weights, and later use that as a fingerprint. That only
applies to models the publisher trains and releases (for example a
first-party fine-tune). It does not help for ordinary Hugging Face
mirrors, which is most of a Tensorseed catalog, and it is not part of
the primary check. This draft does not rely on it.

---

## 10. zkML is not a path for this design today

Zero-knowledge proofs of inference (often called zkML) would, in
principle, prove that a given output came from a named model without a
trusted GPU. The costs are still too high to use per request for
LLM-sized models in a marketplace.

The 2024 ACM CCS paper zkLLM (Sun, Li, and Zhang) reports a correctness
proof for a 13-billion-parameter model in under 15 minutes, with a
proof under 200 kB, on a data-center GPU
([arXiv:2404.16109](https://arxiv.org/abs/2404.16109),
[ACM CCS 2024](https://dl.acm.org/doi/10.1145/3658644.3670334)).
That is a real result, and later systems have improved throughput, but
even optimistic recent figures remain many times slower than native
inference and cover only some model families. A marketplace that
charges per chat completion cannot wait minutes (or spend a large
multiple of GPU time) to prove each answer.

This design therefore does not depend on zkML. If proving becomes cheap
enough later, a proof digest could hang off the same claim through
another EAS `refUID`, the same way hardware reports would.

---

## 11. What Tensorseed implements, and what the marketplace implements

Tensorseed stays small, offline-verifiable, and token-neutral. It never
holds a seller or marketplace private key. Response-signing secrets
stay on the seller's machine.

### 11.1 Tensorseed (proposed commands; most built in 0.3.0, `attest-serving` in 0.4.1)

| Command | Role |
|---|---|
| `tensorseed response-key create\|show` | **Built in 0.3.0** (section 5.8). Create the Ed25519 response key in an owner-only file and print only the public key. |
| `tensorseed claim-serving <dir\|repo_id>` | **Built in 0.3.0** (section 5.8). After a verified copy exists, write the unsigned `ts.served-weights/1` body (including `response_key`), compute `claim_sha256`, and print the exact EIP-191 message. `--wallet` sets `seller_wallet`. `--sig 0x...` verifies the signature and writes the signed file. `--response-key` names a local public key; Tensorseed can also generate a key pair on the seller's machine and refuse to print or upload the secret. |
| `tensorseed attest-serving <claim.json>` | **Built in 0.4.1** (unreleased). Check the claim offline (a wallet signature is required), then print a `ts.attestation-plan/1`: for `eas:base` and `eas:base-sepolia` the EAS `attest` call data (contract `0x4200...0021`) and a human decode of every field, and for `json` the hashed record. `--revoke` and `--register-schema` print those plans. There is no broadcast; an external wallet submits the transaction. See [INTEGRATE-A-MARKETPLACE.md](../INTEGRATE-A-MARKETPLACE.md#49-on-chain-attestations-041-optional). |
| `tensorseed check-attestation <claim.json>` | **Built in 0.4.1** (unreleased). Offline: compare a saved copy of an on-chain attestation with the claim. The claim must be signed by its seller wallet. |
| `tensorseed reference-logprobs <dir>` | **Built in 0.3.0** (section 5.7). From a verified local copy, generate `ts.reference-logprobs/1` for that entrypoint: the secret (or later revealed) challenge expectations. Prints `set_hash` so a marketplace can commit to the set without publishing the prompts yet. |
| `tensorseed reference-answers <dir>` | Generate the longer `ts.reference-answers/1` file used for disputes and calibration, also offline and amortized. |
| `tensorseed check-endpoint` | **Built in 0.3.0** for logprob challenges (section 5.7) with signed response checks (section 5.8); the dispute mode and evidence bundles are not built. Default: verify signed responses and run logprob challenges against a claim and a `ts.reference-logprobs/1` file (or a revealed set). A flag runs the full-generation dispute mode instead. Writes an optional `ts.challenge-evidence/1` bundle. No stake is moved. |
| `tensorseed verify-response` | **Built in 0.3.0** (section 5.8). Verify one saved response (headers and body, or a stream with its trailer) against a claim. Honors expiry and revocations since 0.3.1 (section 3.4). |
| `tensorseed revoke-claim <claim.json>` | **Built in 0.3.1** (section 3.4). Sign a `ts.claim-revocations/1` entry with the response key or the seller wallet and add it to the list the signing proxy serves. |
| `tensorseed check-claim` | **Built in 0.3.0**; expiry and revocation checks in 0.3.1 (section 3.4). Also in JavaScript as `@tensorseed/verify` (section 5.9). |
| `tensorseed serve-inference --sign` or `tensorseed sign-responses` | **Built in 0.3.0** (section 5.8). Start (or run standalone) the loopback signing proxy in front of the runtime, using the local response key. The secret key never leaves the seller host and is never sent to Tensorseed developers or to a marketplace. |

`serve-inference --sign` writes a version 1 claim and prints the wallet
message; it does not pause, and the signature is attached later with
`claim-serving --sig`. Version 0 stays the default until this schema is
accepted.

All of these use only the local catalog, the local copy, local keys,
and public HTTP. None of them take a marketplace private key, talk to
a chain RPC with a signer, or mention a token.

### 11.2 Marketplace

The marketplace, not Tensorseed, would:

- register the EAS schema on Base and publish the UID;
- accept a claim and an attestation UID when a seller lists an offer,
  and check that the attester, model id, and `public_base_url` match
  the listing, and that `manifest_sha256` is in the signed catalog;
- verify signed responses on the proxy path (hash the seller body
  before adding any marketplace fields);
- hold the secret logprob set, publish `set_hash`, rotate and reveal,
  and inject rare challenge requests into the seller's stream without
  altering buyer prompts or the existing billing ledger;
- show the tier (claim only, logprob-verified, hardware-attested) on
  offers, and hide or down-rank revoked or failing ones;
- decide whether routing may prefer, or require, a verified tier when
  several sellers list the same model id;
- store evidence and adjudicate; run section 6 checks on dispute;
- if it wants a financial backstop, design seller deposits without
  reworking existing buyer escrow or settlement rails;
- optionally, accept a section 8 hardware attestation as a higher tier.

The product shape this draft assumes is a common one for OpenAI
compatible marketplaces: sellers list model id, `base_url`, and price;
offers are health-checked at `/models`; the router picks a healthy offer;
buyers call one marketplace base URL. Source-level hook points are out of
scope for this public document and are left to each marketplace's
developers.

---

## 12. Threat model

| Threat | What stops it | What remains |
|---|---|---|
| Seller lists a model id that does not match the weights they run | Catalog hash match, plus rare logprob challenges; hardware handshake if present | Challenges are statistical; a seller who cheats only on rare requests may be missed, which is why the rate `p` is a policy choice |
| Seller holds the real weights but serves a cheaper model | Logprob challenges (and dispute checks). Hash match alone does not catch this | Same statistical limit |
| Seller signs a claim for weights they never loaded | Same as above. The claim alone does not catch this | Buyers who trust only layer 2 are exposed |
| Seller changes weights after attesting | Revoke-and-replace rule; ongoing challenges; hardware re-attestation on guest restart | A window between the change and the next challenge |
| Seller special-cases the live challenge set | Secret sets, rotation, commit-reveal, and cover logprobs on real traffic (section 5.2) | Perfect indistinguishability is not claimed |
| Seller runs the real model only when `logprobs` is set | Cover: some real buyer requests also ask for logprobs; challenges vary in shape | A sophisticated filter may still exist; dispute checks and hardware help |
| False failure from GPU or batch nondeterminism | Fixed sampling, median of several reference samples, calibrated tolerances, and a decision over the set (5.7.1) | Tolerances that are too loose miss cheats; too tight punish honest sellers |
| Different quantization served than claimed | Per-entrypoint reference files; logprob distance | None, if the set is present and logprobs are required |
| Engine cannot return logprobs | Offer is claim-only / unverifiable tier, not logprob-verified | Buyers must see the weaker mark |
| Stolen response key or stolen seller wallet | Key lives only on the seller host; rotation is a new claim; a `key_compromised` revocation (section 3.4) voids every response under the old claim; marketplace binds offers to the signed-in wallet | A stolen key is still a stolen identity until buyers see the revocation; wallet and host hygiene are out of band |
| A claim outlives the serving period it describes | `expires_at` and signed revocations (section 3.4), checked by `check-claim` and `verify-response` | Claims without `expires_at` stay valid until revoked; buyers must fetch revocation lists |
| Replay of a signed good response on a later request | Unique `X-Tensorseed-Request-Id` bound in the digest; verifiers reject reuse | Callers must actually send unique ids and check the echo |
| Marketplace annotates the response and breaks the signature | Verify and hash the seller body before adding fields | Implementations that hash too late will false-fail |
| Replay of an old attestation after the seller moved | `public_base_url` is inside the signed claim and the EAS payload; revoke on move | A forgotten unrevoked attestation can linger until noticed |
| Marketplace as a dishonest adjudicator | Commit-reveal of `set_hash`; evidence bundles; anyone can regenerate expectations with `reference-logprobs` after reveal | A marketplace that never runs checks cannot be fixed by Tensorseed |
| Griefing challenges | Challenger bond; required repeats; marketplace reproduction | Policy has to be written and enforced |
| Upstream key or buyer key leaks into evidence | Evidence format forbids secrets | Operator error is still possible |
| Forged hardware report or stale TCB | Appraise against NVIDIA / CPU vendor roots and current revocation; require both CPU and GPU evidence | Side channels and unmeasured guest software remain, per NVIDIA's threat model |
| Claim registered on the wrong chain or a fake EAS | Tensorseed defaults to the official Base predeploys in section 4.1 | A copy of EAS on another chain is only useful after a bytecode and operator check |

---

## 13. Open questions for the marketplace discussion

1. Who registers the EAS schema on Base, and which wallet owns that
   transaction? Tensorseed can print the `register` calldata either way.
2. Is Base the only attestation chain for v1, given that official EAS
   documentation does not list Robinhood Chain (section 4.4)?
3. Should routing prefer logprob-verified offers, require them for some
   model ids, or only display a badge and leave price-first routing as
   it is?
4. Does a listing have to include a claim up front, or can a seller add
   one later?
5. Who holds the secret `ts.reference-logprobs/1` set, who publishes
   `set_hash`, and do several marketplaces share one checker?
6. What rotation and reveal cadence is enough, and who may request an
   early reveal in a dispute?
7. What logprob tolerances survive a calibration run across llama.cpp
   and vLLM on at least two GPU models, for both one-token challenges
   and full-generation dispute checks?
8. What fraction of real buyer requests should also ask for logprobs,
   as cover, and is `p = 1/1000` a good starting challenge rate?
9. Is Ed25519 as a dedicated `response_key` acceptable, or is signing
   with the seller wallet (EIP-191 or EIP-712) preferred even on the
   per-response path?
10. Are the proposed `X-Tensorseed-*` header names acceptable, and
    should the body digest cover raw bytes or canonical JSON?
11. How should offers whose engines cannot return logprobs be labeled
    and ranked?
12. Is a seller deposit in scope for a first version, and if so, in
    what amount and with what quiet period after a revoke, without
    changing existing buyer escrow or settlement? Tensorseed will not
    custody it.
13. How should `expirationTime` be used, if at all?
14. Is EIP-191 acceptable for the claim signature, or is EIP-712
    preferred for wallet display?
15. For the hardware tier, is a digest-plus-off-chain-evidence URL
    enough, and which appraisers (NVIDIA NRAS, a local verifier, a
    third party) are acceptable?
16. Should `set_hash` stay a hash of the whole canonical file, or become a
    Merkle root of prompt records so single challenges can be revealed
    in a dispute without revealing the rest of the set?
17. Should generated sets vary `max_tokens` per prompt (the built
    generator uses one value per set), and should the generator gain
    more templates or a larger word list to make challenges harder to
    filter?
18. Should a mean deviation threshold depend on the quantization (low-bit
    files are noisier), and should the overall verdict tolerate a small
    fraction of failing challenges instead of failing on any one?
19. Should a checker that knows the engine (llama.cpp) send
    `cache_prompt: false` on challenges, given that it reduces honest
    noise but is a field ordinary clients rarely send?
20. Is the SSE comment trailer (section 5.8) acceptable for streamed
    responses, or should streams be signed per event, or not at all?
    Gateways that rewrite or re-chunk streams must keep the raw bytes for
    verification.
21. Should `signed` stay outside `claim_sha256` (as built), and should
    the claim gain an explicit expiry?
22. Should the proxy sign error responses (it signs any JSON body
    today), and should it refuse unsigned content types instead of
    passing them through?
23. Is the request id charset (1 to 128 of `A-Z a-z 0-9 . _ ~ : -`) wide
    enough for marketplace ids, and how long should a marketplace keep
    ids for replay checks?
24. A TLS reverse proxy that compresses responses changes the bytes the
    buyer sees. Should verifiers hash the decoded body (as built, the
    signature covers the identity body), and should the guide require
    compression off for these paths?

---

## 14. Sources

- Tensorseed SPEC sections 6.4 (canonical JSON), 6.9 (signatures), 11.1
  (commercial serving marks), 19.1 (`serve-inference` and
  `ts.served-weights/0`).
- [SELL-INFERENCE.md](../SELL-INFERENCE.md).
- EAS contracts and concepts:
  [contracts.md](https://github.com/ethereum-attestation-service/eas-docs-site/blob/main/docs/quick--start/contracts.md),
  [How EAS Works](https://github.com/ethereum-attestation-service/eas-docs-site/blob/main/docs/core--concepts/how-eas-works.md),
  [Create a Schema](https://github.com/ethereum-attestation-service/eas-docs-site/blob/main/docs/tutorials/create-a-schema.md).
- [Base contract addresses](https://docs.base.org/specifications/reference/base-contracts).
- [Robinhood Chain network configuration](https://docs.robinhood.com/chain/connecting/).
- Third-party EAS-on-Robinhood claim (not adopted here):
  [Sherwood EAS](https://docs.sherwood.sh/reference/integrations/eas).
- NVIDIA Confidential Computing:
  [H100 blog](https://developer.nvidia.com/blog/confidential-computing-on-h100-gpus-for-secure-and-trustworthy-ai/),
  [Secure AI GA](https://developer.nvidia.com/blog/announcing-nvidia-secure-ai-general-availability/),
  [overview](https://docs.nvidia.com/confidential-computing/overview),
  [supported platforms](https://docs.nvidia.com/confidential-computing/containers/supported-platforms),
  [threat model](https://docs.nvidia.com/confidential-computing/virtual-machines/threat-model).
- Phala:
  [Deploy and Verify GPU TEE](https://docs.phala.com/phala-cloud/confidential-ai/confidential-gpu/deploy-and-verify),
  [Trust Center](https://docs.phala.com/phala-cloud/attestation/trust-center-verification).
- [zkLLM, arXiv:2404.16109](https://arxiv.org/abs/2404.16109)
  ([ACM CCS 2024](https://dl.acm.org/doi/10.1145/3658644.3670334)).
- [Defeating Nondeterminism in LLM Inference](https://thinkingmachines.ai/blog/defeating-nondeterminism-in-llm-inference/),
  Thinking Machines Lab, September 2025.

---

Copyright 2026 Tuned Chaos. Licensed under AGPL-3.0-or-later.
