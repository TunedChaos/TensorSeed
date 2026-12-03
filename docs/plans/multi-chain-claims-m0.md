# 0.4.0 phase M0 notes (prep for multi-chain claims and usage receipts)

Status: **M0 done 2026-12-02.** Companion to
[multi-chain-claims.md](multi-chain-claims.md) (section 7, phase M0). It
records what was measured and chosen before M1 and M2, so later phases do
not have to repeat the work.

Publisher: Tuned Chaos. License: AGPL-3.0-or-later.

---

## 1. Vector tooling and fixtures skeleton

- `crates/tensorseed-verify/tests/vectors.rs` reads and writes the shared
  vectors in `crates/tensorseed-verify/tests/fixtures/vectors/` (see the
  README there). Frozen files are only read; generated files are rebuilt
  with `TS_WRITE_VECTORS=1 cargo test -p tensorseed-verify --test vectors`
  and the test fails when a committed copy is out of date.
- `claims-0.3.2.json` is a frozen snapshot of five claims written by
  0.3.2: a bare EVM wallet unsigned, a bare EVM wallet signed with
  `expires_at`, no wallet with a directory entrypoint and null fields, the
  claim from the npm vectors, and the worked example from
  [INTEGRATE-A-MARKETPLACE.md](../INTEGRATE-A-MARKETPLACE.md). The test
  checks acceptance criterion 1 of section 7.1: each parses, verifies, and
  keeps its recorded `claim_sha256`.
- `scripts/vectors/` holds development-only cross-checks in other
  libraries (pinned in their own pnpm lockfile, never shipped). Node's
  built-in `crypto` covers the Ed25519 cross-check in the npm tests, so no
  second Ed25519 library is added.

## 2. Engine survey: `usage` on streams

Read from source at the versions below; no model was downloaded. The
llama.cpp build is the one used for every measurement in
[verified-serving.md](verified-serving.md) (build 12366, commit
`31953bcf7`). No vLLM version was pinned before, so the latest stable
release at the time of the survey (v0.34.0) was read.

**Pinned for 0.4.0 (decided 2026-12-02).** The manual engine runs before
the 0.4.0 tag use llama.cpp build 12366 (commit `31953bcf7`) and vLLM
v0.34.0, the versions surveyed here. The seller guide lists them as the
tested versions ([SELL-INFERENCE.md](../SELL-INFERENCE.md), section 3).

| Endpoint | llama.cpp build 12366 | vLLM v0.34.0 |
|---|---|---|
| `/v1/chat/completions`, not streamed | `usage` always present | `usage` always present |
| `/v1/chat/completions`, streamed | `usage` only when the request sets `stream_options.include_usage: true`: one extra final chunk with `"choices": []` and `usage` | `usage` only when the request sets `stream_options.include_usage: true` (one extra final chunk with `"choices": []`), or when the server runs with `--enable-force-include-usage` |
| `/v1/completions`, streamed | `usage` always present on the final chunk | Same rule as chat |
| Per-chunk usage | No | With `stream_options.continuous_usage_stats: true` (needs `include_usage`) or `--enable-force-include-usage`: every chunk carries a running `usage` |

Sources: llama.cpp `tools/server/server-task.cpp`
(`to_json_oaicompat_chat_stream`, `to_json_oaicompat`,
`usage_json_oaicompat`) and `tools/server/server-schema.cpp`
(`stream_options.include_usage`, default false); vLLM
`vllm/entrypoints/serve/utils/api_utils.py` (`should_include_usage`),
`vllm/entrypoints/openai/chat_completion/serving.py`, and
`vllm/entrypoints/openai/completion/serving.py`.

**What this means for the receipt rules (section 4.3).**

- A streamed chat completion from either engine has no `usage` unless the
  buyer (or a gateway) asks for it, so its receipt carries `-` for both
  counts. That is the common case, not an edge case.
- When usage is present it is in the **last** data event before `[DONE]`.
  With continuous usage every event has a running total, and the last one
  is the final count. The "last event with a valid `usage` wins" rule in
  section 4.3 gives the right number in every case above.
- The extra usage chunk has an empty `choices` array. Clients written
  against the OpenAI format accept it; a buyer who did not ask for usage
  may not expect it. That is the cost of `--stream-usage inject`.
- vLLM sellers can get stream usage without changing any request by
  starting vLLM with `--enable-force-include-usage`. llama.cpp build
  12366 has no such server flag for chat streams.

**Decision 6 holds.** `--stream-usage inject` stays off by default: it
changes the request the engine sees and the chunks the buyer receives,
and receipts stay honest without it (`-`, not a guess). The seller docs
for M2 should recommend `--enable-force-include-usage` for vLLM and
explain `--stream-usage inject` for llama.cpp chat streams. The manual
runs before the 0.4.0 tag (section 7.2, item 4) should confirm these
findings on the engine versions used for that run.

### Live run: llama.cpp build 12366 (2026-12-02)

`serve-inference --sign` in front of `llama-server` build 12366 (commit
`31953bcf7`, CPU, 4 threads), serving
`bartowski/SmolLM2-135M-Instruct-GGUF` Q4_0 (Apache-2.0, 92 MB), pulled
from a throwaway local catalog and verified before serving. Defaults
(`--receipts both`, `--stream-usage off`).

| Request | Receipt |
|---|---|
| `POST /v1/chat/completions`, not streamed | 31 in, 8 out |
| Chat, streamed, `stream_options.include_usage: true` set by the client | 31 in, 8 out (last event wins) |
| Chat, streamed, no `include_usage` | `-` and `-` (not reported), as surveyed |
| `POST /v1/completions`, not streamed | 2 in, 8 out |
| `POST /v1/completions`, streamed, no options | 2 in, 8 out (usage is always on the final chunk) |
| Chat, streamed, no `include_usage`, proxy with `--stream-usage inject` | 31 in, 8 out |

Each of these passed `verify-response --require-receipt` against the exact
request bytes, method, and path, with the v1 and v2 signatures both
valid. `check-endpoint --require-signatures --require-receipt` passed 6
of 6 logprob challenges with `receipts: 6 of 6 verified responses carried
a usage receipt (required)`, both with the default proxy and with
`--stream-usage inject` (the logprob challenges are not streamed; the
streamed rows come from the requests above). The survey table above held
on this build. vLLM v0.34.0 is not run yet: it needs a GPU and is a manual
step before the tag.

## 3. Dependency review

Every candidate below is MIT or Apache-2.0 (allowed by `deny.toml`).

### 3.1 Base58 (M1, `tensorseed-verify`, so it ships in the wasm bundle)

| Option | Notes |
|---|---|
| **`bs58` 0.5.1** (chosen) | MIT or Apache-2.0. With `default-features = false, features = ["alloc"]` it has **no runtime dependencies**. The most widely used base58 crate (over 200 million downloads), `no_std`, stable API since 2023, no RustSec advisories. Decoding is strict (rejects characters outside the alphabet) |
| `five8` 1.0.0 | MIT only, faster fixed-size API, depends on `five8_core`; newer and less widely reviewed. Speed does not matter for a 32 or 64 byte value |
| A local implementation | No dependency, but new, unreviewed code in a verifier. Rejected |

Strictness is enforced in Tensorseed, not left to the crate: a wallet
address must decode to exactly 32 bytes **and** re-encode to the same
string, which rejects non-canonical forms such as extra leading `1`s.

### 3.2 ABI encoding (M4, new `tensorseed-attest` crate only)

| Option | Notes |
|---|---|
| **A minimal in-crate encoder** (recommended) | The EAS encoder needs four static call shapes (`register`, `attest`, `revoke`, and the schema data tuple): `bytes32`, `address`, `bool`, `uint64`, `uint256`, `string`, and `bytes`, with the standard head and tail layout. About 150 lines, no dependency, pinned byte for byte to golden vectors produced by the EAS SDK and viem (`scripts/vectors/`) |
| `alloy-sol-types` 1.7 | MIT or Apache-2.0, actively maintained, the standard Rust choice. Pulls `alloy-primitives`, `ruint`, and the `alloy-sol-macro` procedural macro stack: a large review surface for four call shapes |
| `ethabi` 18 | Unmaintained since 2022. Rejected |

Either way the encoder stays out of `tensorseed-verify` and the wasm
bundle (acceptance criterion 6 for 0.4.1). If the minimal encoder grows
past the four call shapes, switch to `alloy-sol-types` with default
features off.

## 4. WebAssembly size baseline

`npm/verify/scripts/build.sh` (release build, wasm-bindgen 0.2.130,
`wasm-opt -O`, version 133, Rust 1.100.1):

| Build | `tensorseed_wasm_bg.wasm` | gzip -9 |
|---|---|---|
| 0.3.2 baseline (before M1) | 995,049 bytes | 378,480 bytes |

After M1 (tagged wallets with bs58 and the wallet registry), built the
same way: 1,008,246 bytes, gzip 385,582. That is 13,197 bytes more
(1.33 percent), and 7,102 bytes more gzipped.

After M2 (usage receipts, plus the `ed25519-dalek` 3 and `k256` 0.14
update that cleared the `cargo deny` advisories), built the same way:
1,073,475 bytes, gzip 411,637. That is 65,229 bytes more than after M1
(6.47 percent), and 26,055 bytes more gzipped. Accepted for 0.4.0.

## 5. EAS schema UID

The frozen schema string (verified-serving.md section 4.2, no `expiresAt`
field; a claim's `expires_at` maps to the EAS envelope `expirationTime`):

```text
bytes32 claimSha256,string catalog,string repo,string revision,string servedModelId,string publicBaseUrl,string runtime,string entrypoint,bytes32 responsePubkey,uint64 startedAt
```

With the zero resolver and `revocable = true`, the schema UID
(`keccak256(abi.encodePacked(schema, resolver, revocable))`) is:

```text
0x5759e29ba3c2f6edb2b12cdee3294be341e80d3a5c7d9f9cc840a6dddd11c98c
```

Computed with the EAS SDK 2.10.0 (`SchemaRegistry.getSchemaUID`) and
viem 2.58.8, and recomputed in Rust by
`crates/tensorseed-verify/tests/vectors.rs`. It is recorded in
`crates/tensorseed-verify/tests/fixtures/vectors/eas-schema.json` for the
M4 encoder to embed. Nothing is registered on any chain in M0.
