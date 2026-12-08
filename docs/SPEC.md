# Tensorseed: Project Specification (Revision 16)

> Name: **Tensorseed** (binary and crate prefix `tensorseed`).
> Website: https://tensorseed.dev (primary). tensorseed.org and tensorseed.garden are reserved as redirects to tensorseed.dev.
> Publisher: Tuned Chaos. License: AGPL-3.0-or-later.
> Status: 0.3.2, an early release. Design approved in principle on 2026-11-12. Working today: `pull`, `verify`, `list`, `show`, `jobs`, `harvest`, `mirror`, and the `catalog` commands on the file backend; `seed`, `pull` (swarm first by default), and `--seed-after` over BitTorrent (hybrid v1+v2 torrents built in pure Rust, swarm through librqbit); Tensorseed Desktop (AppImage, .deb, .rpm, Flatpak, and Windows x64 and ARM64 installers); `serve-inference` with signed `ts.served-weights/1` claims; `@tensorseed/verify` on npm; the Chia backend has run end to end on testnet11 (section 6.13); the file catalog is checked against the Chia store, which is the source of truth (6.14); the official catalog is anchored on Chia mainnet (store `3dcd43dced47a32f8e38e8ec77f583d8d1bafe1ab24e381538e50a36034b7a76`) and is followed by default on a fresh install, with clients checking it strictly.

Revision 16 changes: public status is 0.3.2 (an early release). 0.3.0 shipped Tensorseed Desktop (section 19), signed `ts.served-weights/1` claims, and signed responses. 0.3.1 added claim expiry and revocation, `check-claim`, signed follow lists (6.16), the verify-only `tensorseed-verify` crate, and `@tensorseed/verify` on npm. 0.3.2 follows the official catalog on a fresh install with no config file, renames the Flatpak app id to `dev.tensorseed.Tensorseed` (0.3.0 and 0.3.1 used `dev.tensorseed.desktop`), adds Windows ARM64 Desktop installers, and builds every unsigned release asset in CI with SLSA provenance; signing stays on your signing machine.

Revision 15 changes: commercial serving marks (11.1): a client side value (`allowed`, `restricted`, `forbidden`, `unknown`) derived from the license id and class already in index entries and manifests; the signed catalog format does not change. `serve-inference` (19.1) serves a verified local copy through llama.cpp or vLLM, configured in `[inference]`, and writes the unsigned, provisional `ts.served-weights/0` record. `list --json` prints `ts.list/1`.

Revision 14 changes: public status is 0.2.0 (an early release). Everything in the 0.2.0 plan (section 18) ships: multi-catalog subscription, the explorer at explore.tensorseed.dev, `pull --include` / `--exclude`, the torrent, then Hugging Face, then HTTP mirrors default order, `tensorseed hf login` / `logout` / `status`, .deb and .rpm packages, shell completions, and man pages.

Revision 13 changes: public status is 0.1.0 (an early release). The official seeder and the first additional official catalog entries are live (catalog revision 4, nine entries; 18.5). tensorseed.org and tensorseed.garden are reserved as redirects to tensorseed.dev. On main (to ship in 0.2.0): `[fetch] source_order` defaults to torrent, then Hugging Face, then HTTP mirrors; `tensorseed hf login` / `logout` / `status` and automatic reuse of an existing `hf auth login` token are implemented (18, 9).

Revision 12 changes: 0.2.0 plan in section 18 (and 6.15, 16): multi-catalog subscription, a read-only explorer at explore.tensorseed.dev, `pull --include` / `--exclude`, .deb and .rpm packages from the static musl binaries, and an official seeder with a first set of additional official entries. The explorer UI is Svelte 5 with TailwindCSS and DaisyUI (build-time, self-hosted, pnpm); the verification core is a WASM module from the existing Rust crates, not a TypeScript reimplementation (8.4). 0.3.0 (section 19) is Tensorseed Desktop, a separate Tauri tray app that reuses that UI and calls the crates natively; Flatpak and AppImage wait for that, and project apt/dnf repos are deferred.

Revision 11 changes: design for a browser catalog explorer (8.4, not built): a static Pages app that verifies the catalog and its Chia anchor in the browser by compiling the existing verification code to WebAssembly, with the same strict, warn, and off modes and trust model as 6.14; views for models, revisions, distribution, chain status, and best effort seed health; optional in browser downloads (phase 2) and deferred wallet, registry, and voting ideas (phase 3).

Revision 10 changes: Chia is the source of truth for the file catalog (6.14). Each Chia generation carries a signed `ts/v1/file-head` anchor naming the file catalog revision and root; the publisher writes to Chia first and only uploads the file catalog, with a `chain-proof.json` proof of inclusion, after the generation confirmed. Clients verify the proof offline, look the store singleton coin up read only on full node RPC compatible endpoints (no wallet or full node needed), and only accept a file head the chain anchors. New `catalog.chain_check = "strict" | "warn" | "off"` (strict by default once `chia.catalog_store_id` is set, off otherwise), `chia.chain_source`, `chia.coin_api_urls`, and `chia.chain_grace_blocks`; new commands `catalog anchor` and `catalog chain-status`. Head re-signs and snapshots need no chain transaction (4, 6.3, 6.13, 6.14, 8.1, 9, 10).

Revision 9 changes: `tensorseed serve`, the long running seeder (8.3): catalog driven loop with selection rules, disk budget, takedowns, auto fetch through the pull pipeline, upload and download caps, uTP, opt in NAT-PMP and UPnP IGD port mapping, HTTP webseed serving with ranges, `--serve-catalog` (also on `seed`), a localhost JSON health endpoint, state file resume, graceful SIGTERM, and a hardened systemd unit. New crate `tensorseed-serve`; the `[serve]` config block replaces `[seed]` (9, 10, 12.1).

Revision 8 changes: the Hugging Face token can also come from `huggingface.token_file` (must not be readable by group or others); an inline `token =` in the config is rejected with a clear error. License overrides: `--allow-license <id>` on `pull`, `harvest`, and `publish`, and a per-repo `allow_license` in watchlist entries, let a publisher mirror their own `license: other` repos while the default allowlist stays strict; overridden repos keep their honest license class in the manifest. `publish <repo>` now runs the harvest pipeline for one repo (5, 9, 10, 11, 13).

Revision 7 changes: M0 BitTorrent spike done (results in [M0-TORRENT-SPIKE.md](M0-TORRENT-SPIKE.md)). librqbit 9.1 cannot create v2 torrents, open v2 only torrents, resolve `btmh` only magnets, or use BEP 19 webseeds, but it seeds and downloads the v1 side of hybrid torrents and interoperates with libtorrent 2.x in the same swarm. Decisions: Tensorseed builds BEP 52 v2 and hybrid torrents itself in pure Rust (byte identical to libtorrent), hybrid is the default, librqbit is the swarm engine, webseed bytes come from Tensorseed's own HTTP fetcher while torrents still list webseeds for other clients, and the default piece length is automatic (4 MiB up to 64 MiB, at most 16,384 pieces). `harvest` writes torrents and manifest `torrent` blocks; `seed`, `pull --swarm`, `pull --seed-after`, and `provider = "torrent"` storage targets work (7.1, 8.2, 8.3, 9, 10, 10.1, 12).

Revision 6 changes: storage targets and mirrors are named, repeatable provider blocks (`[[storage.target]]` with `provider = "r2" | "b2" | "vultr" | "wasabi" | "minio" | "aws" | "s3" | "http" | "torrent" | "local"` and derived endpoints; `[[mirror]]` in `mirrors.toml`), several per provider; publish writes to every enabled target and pull tries sources by priority (10.1); publishers can sign and serve a mirror list for the file backend (6.12).

Revision 5 changes: object storage is optional and provider neutral (local disk by default; any S3 compatible service, several at once; section 10.1); torrents are optional in manifests until the BitTorrent spike lands, so HTTP webseeds and the Hub are the byte sources for now; Hugging Face API facts confirmed against live responses (section 5); crate decisions made (`reqwest` instead of `hf-hub`, `rusqlite`, `object_store`; section 12); consumer side (`pull`, `verify`), publisher keys (`catalog keygen`), file backend transport, and the Chia RPC calls implemented; new automatic harvest mode (section 13).

Revision 4 changes: added a second, chain-free catalog backend (signed static files, section 6.8) next to Chia DataLayer, made every catalog entry a publisher-signed envelope in every backend (6.9), and defined `catalog export` / `catalog import` for moving a catalog between backends with signatures intact (6.10).

Revision 3 changes: renamed the project to Tensorseed, switched key and schema prefixes to `ts`, and made the catalog layer explicitly pluggable through a `CatalogBackend` trait with Chia DataLayer as the first implementation (section 6.0).

---

## 1. Summary

A Rust CLI and daemon that keeps open AI models and datasets from Hugging Face (HF) available even if HF goes away. It does this in two layers:

1. **Catalog layer (pluggable; Chia DataLayer first, signed static files second):** a small, signed, versioned index behind a `CatalogBackend` trait so other chains can be added later without changing the manifest format. Every entry is signed with one publisher key in every backend, so the catalog can move between backends. The `file` backend (6.8) needs no chain at all. In the first backend, one DataLayer store maps each HF repository to its mirrored revisions. Each revision has a manifest: file list, sizes, SHA-256 hashes, license, the HF commit it came from, and how to fetch the bytes. Only the Merkle root of this store goes on chain. Values are kilobytes, not gigabytes.
2. **Content layer (BitTorrent v2 plus HTTP webseeds):** the actual model bytes travel as BitTorrent v2 torrents (BEP 52) with BEP 19 webseeds. Publishers keep files on local disk by default and seed from there; an always-on HTTP webseed is optional and can be any static web server or one or more S3 compatible buckets from any provider (section 10.1). Sia is an optional cold backup. Volunteers seed whatever subset they choose.

A user who knows only the catalog store ID (for the Chia backend) can find any mirrored model, download it from the swarm or the webseed, and verify every byte against hashes that are anchored on Chia and traceable to the original HF commit.

This directly answers the question in the tweet that started this project: models "cryptographically signed, then hosted any arbitrary place if the sigs matched" (https://x.com/ErikVoorhees/status/2120707384071143510).

### 1.1 What changed from Revision 1 and why

| Revision 1 idea | Revision 2 | Reason |
|---|---|---|
| Store model bytes as 4 to 8 MB hex chunks in DataLayer | Store only manifests in DataLayer; bytes go over BitTorrent v2 and HTTP | Subscribers reject any per-generation delta file over `max_delta_file_size: 250` MiB by default, so 1 TiB would need at least 4,195 sequential on-chain generations. Every subscriber also keeps roughly 3 copies (key/value blobs, all delta `.dat` files, latest full `.dat`), and new subscribers replay the whole history. Sources in section 14. |
| "Mirrored across the chain and in multiple plots" | Plots are not involved at all | Chia plots contain no user data (https://www.chia.net/blog/why-chia-plots-dont-contain-real-user-data/). Only the root hash is on chain. |
| One DataLayer store per model plus a master catalog | One catalog store (optionally sharded later) | Manifests are KB-sized, so per-repo stores add on-chain transactions and mirror coins without benefit. |
| `https://huggingface.co<repo_id>` | `/api/models/{repo_id}`, `/api/datasets/{repo_id}`, tree endpoint | Original path was malformed. |
| Poll `get_root` | `get_root` for owned stores; `get_local_root` / `get_sync_status` for subscribed stores | `get_root` returns an invalid hash for subscribed stores (DataLayer RPC reference). |
| Each `batch_update` is visible immediately | Stage with `submit_on_chain=false`, publish with `submit_pending_root` | Gives one atomic generation per publish, so subscribers never see a half-written revision. |
| Built-in DataLayer HTTP server fronted by Nginx/Caddy for model bytes | HTTP webseeds (static host or object storage) for bytes; DataLayer mirror only for the small catalog `.dat` files | Chia subscribers fetch whole `.dat` files from one server at a time; they do not use byte ranges or swarm. |

---

## 2. Goals and non-goals

### 2.1 Goals

- G1. Mirror selected HF model and dataset revisions with byte-exact fidelity, identified by HF commit SHA.
- G2. Publish a tamper-evident, versioned catalog that anyone can subscribe to and re-serve: anchored on Chia, and also available as signed static files with no chain dependence.
- G3. Let anyone download a mirrored revision without HF and without trusting any single host, verifying SHA-256 per file.
- G4. Distribute bandwidth across volunteer seeders, with an always-on HTTP webseed so downloads work with zero peers.
- G5. Be idempotent and resumable: re-running does nothing if the HF commit is already published; interrupted work resumes.
- G6. Respect licenses: record each repo's license, default to an open-license allowlist, support takedowns.
- G7. Single static Rust binary for publish, pull, and seed.
- G8. Stay chain agnostic: manifests and key layout do not depend on Chia, and every chain specific operation goes through the `CatalogBackend` trait so a different or additional chain can be adopted later. Entry signatures are backend independent (6.9).

### 2.2 Non-goals

- N1. Storing model bytes on chain or inside DataLayer values.
- N2. Paying seeders or running an incentive token. (Possible future work, see DIG Network in section 15.)
- N3. Hosting gated or restricted-license weights without the license allowing it.
- N4. Replacing HF features (model cards UI, inference, Spaces, discussions).
- N5. Format conversion or quantization (no GGUF/MLX/NVFP4 conversion). We mirror what upstream publishes. Pre-quantized repos can be added as separate targets.
- N6. Anonymity guarantees for seeders. BitTorrent exposes peer IPs.

---

## 3. Architecture

```
              Hugging Face Hub
                    |
                    | (1) model info + tree (sha, sizes, LFS sha256, license)
                    | (2) file download (resolve URLs, streaming hash check)
                    v
 +-------------------------------------------------------------+
 | tensorseed publish (publisher node)                         |
 |  staging dir -> verify sha256 -> build BEP 52 torrent       |
 |   -> keep on local disk; optional upload to S3 targets      |
 |   -> start seeding                                          |
 |   -> write manifest + pointers to DataLayer (staged batch)  |
 |   -> submit_pending_root -> wait for confirmation           |
 +-------------------------------------------------------------+
        |                         |                     |
        | DataLayer RPC (mTLS,    | HTTPS (BEP 19)      | BitTorrent v2 swarm
        | localhost:8562)         |                     | (DHT + trackers)
        v                         v                     v
  Chia DataLayer             HTTP webseeds         Volunteer seeders
  catalog store              (local web server or  (tensorseed seed)
  (root hash on chain;        any S3 provider)
   .dat files served on
   :8575 by any mirror)
        ^                         ^                     ^
        |_________________________|_____________________|
                                  |
                       tensorseed pull
         subscribe catalog -> read manifest -> torrent + webseed
         -> verify sha256 per file -> write to output dir
```

Key property: the catalog says *what* the correct bytes are (hashes) and *where* they may be found (infohash, webseed URLs). Any source can serve bytes, because the client checks them against the catalog.

---

## 4. Threat model

| Threat | Impact | Mitigation |
|---|---|---|
| Malicious or buggy webseed / peer serves wrong bytes | Corrupt or poisoned weights | Piece checks in transit (SHA-1 pieces in the built-in librqbit engine, which uses the v1 side of hybrid torrents; v2 clients such as libtorrent check 16 KiB blocks with SHA-256 Merkle proofs), plus a full-file SHA-256 check against the signed manifest before a file counts as present. HTTP downloads go through a temp file and an atomic rename. Failing sources are dropped. |
| Malicious DataLayer mirror serves forged catalog `.dat` | Fake manifests | Chia DataLayer validates downloaded data against the on-chain root before accepting it. Clients pin the catalog store ID. Every entry is also verified against the pinned publisher key (6.9). |
| Malicious file-catalog host or mirror forges, rolls back, or forks the catalog | Fake or outdated manifests | Head, deltas, and snapshots are minisign-signed with the pinned publisher key; every entry is verified again; the revision and `prev_root` hash chain plus the local trust anchor reject rollback, replay, gaps, and forks (6.8). |
| File-catalog host freezes the catalog (serves an old, validly signed head forever) | Users miss new revisions and tombstones | `head.json` carries `expires_unix`; clients refuse expired heads. Publisher re-signs the head before `file.head_ttl_secs` lapses. |
| Publisher shows different file-catalog chains to different users (split view) | Targeted users get different manifests | Not preventable by the file backend alone. Prevented by the chain check (6.14): clients only accept a file head anchored in the Chia store, which has one public history. |
| A cache (Pages, R2, mirror, seeder) serves a validly signed head the chain never anchored, or holds clients on an old one | Unanchored or outdated manifests | Strict clients refuse heads the Chia store does not anchor and refuse proofs whose store coin was spent longer ago than `chia.chain_grace_blocks` (6.14). The coin lookup trusts the configured endpoints for existence and spent status only; list several, or your own node. |
| Publisher signing key compromise (any backend) | Attacker signs valid looking entries | With a Chia store configured, signed entries only reach strict clients through a generation written by the store owner wallet (6.14), so the attacker needs both keys. Keep the key offline; rotation and revocation design is an open question (section 17). Rollback and fork checks still stop rewriting history already seen by clients. |
| Catalog owner key compromise | Attacker publishes manifests pointing to malicious weights (pickle `.bin`/`.pt` can execute code on load) | Keep the owner key in a cold or Vault-style setup; publish from a CHIP-0035 delegated writer key that the owner can revoke (optional, see 6.6). Manifests record `hf_commit` and HF-reported hashes so anyone can audit against HF while it exists. `pull` warns loudly on pickle-based formats and prefers `safetensors`/`gguf`. `pull` shows the publishing generation and timestamp and supports `--expect-sha256` / pinned revisions. |
| Upstream HF repo itself is malicious or later altered | We mirror bad content, or a force-push rewrites history | We mirror by immutable commit SHA; new commits become new revisions and never overwrite old manifests. Record HF security-scan status if exposed by the API (unverified, M0). |
| Publisher host compromise | Same as key compromise; also object storage credentials | Least-privilege S3 keys (write to one bucket each, read from env only), DataLayer RPC never exposed beyond localhost (RPC reference warns port 8562 must not be public). |
| Takedown request (license or legal) | Must stop distributing | See section 11. Honest limit: the DataLayer delta history is permanent for anyone who already synced, and the swarm cannot be recalled. We can tombstone the catalog entry and delete webseed objects. |
| Catalog spam / bloat | Only relevant if write access is delegated | Single writer by default; delegated writers are explicit and revocable. |
| Seeder privacy | Seeder IPs visible in swarm | Documented; seeders may use a VPN or seed only via webseed-style HTTP hosting. |
| Hash algorithm confusion | v2 `pieces root` is not a plain SHA-256 of the file | Manifest stores both: `sha256` (plain, matches HF LFS oid) and `bt_v2_pieces_root` (BEP 52). Both are checked. |

---

## 5. Hugging Face integration

Confirmed against live responses on 2026-11-12 (code: `tensorseed-hf`):

- Model info: `GET {endpoint}/api/models/{repo_id}` (datasets: `/api/datasets/{repo_id}`), optionally `/revision/{rev}`. Fields used: `sha` (40-hex commit), `gated` (`false`, `"auto"`, or `"manual"`), `private`, `disabled`, `lastModified`, `cardData.license` (a string or a list), and `tags` (which include `license:<id>`). A missing or private repo returns 401 without a token.
- File tree: `GET {endpoint}/api/models/{repo_id}/tree/{commit}?recursive=true`. Every entry has `type`, `path`, `size`, and `oid` (the git blob SHA-1). LFS entries add `lfs.oid` (SHA-256) and `lfs.size`; Xet backed files also carry `xetHash`. Pages of 1000 entries, continued through a `Link: <...>; rel="next"` header, which is only followed on the endpoint's own origin.
- Listing (harvest discovery): `GET {endpoint}/api/models?author=..&filter=<tag>&sort=downloads&direction=-1&limit=N`, same pagination; entries carry `id`, `downloads`, `tags`, `gated`.
- Downloads: `GET {endpoint}/{repo_id}/resolve/{commit}/{path}` (datasets under `/datasets/`), usually redirected to a CDN; Xet stored files are served there too. Always by commit SHA, never by branch.
- Verification: LFS files against `lfs.oid` (SHA-256); small non-LFS files against their git blob id (SHA-1 of `"blob <size>\0" || content`), then hashed with SHA-256 for the manifest.
- Auth: optional token, resolved in this order: the env var named by `huggingface.token_env` (default `HF_TOKEN`); else `huggingface.token_file` (refused if readable by group or others; chmod 600); else the file written by `tensorseed hf login` (`~/.config/tensorseed/hf_token` on Unix, `%APPDATA%\tensorseed\hf_token` on Windows, mode 0600 or a user-only ACL); else the Hugging Face CLI token (`HF_TOKEN_PATH`, else `$HF_HOME/token`, else `~/.cache/huggingface/token` or `%USERPROFILE%\.cache\huggingface\token`). The token is never written in the config file: an inline `token =` is a config error. It is sent only to the endpoint origin (the HTTP client drops it on cross-origin redirects). `tensorseed hf status` calls `GET /api/whoami-v2` and prints the username and token source, never the token. Gated repos are refused unless explicitly allowed (`--allow-gated` for personal pulls, `harvest.allow_gated` for mirroring).
- Rate limits: HTTP 429 and 5xx are retried with exponential backoff, honoring `Retry-After` (capped at 5 minutes). Downloads use bounded concurrency (default 2 files) and HTTP range resume.

The `hf-hub` crate is not used: version 1.0 pulls in `hf-xet` (over 550 crates) and is built around the Hugging Face cache layout, while Tensorseed needs the raw tree hashes, its own output layout, streaming verification, and resumable jobs (section 12).

---

## 6. Catalog layer

### 6.0 Catalog backend abstraction (pluggable)

The catalog is defined by its key layout (6.3) and JSON schemas (6.4), not by any one chain. All chain specific work sits behind one Rust trait in the `tensorseed-catalog` crate:

```rust
#[async_trait]
pub trait CatalogBackend: Send + Sync {
    /// Short stable identifier, for example "chia-datalayer".
    fn kind(&self) -> &'static str;
    /// Create a new catalog and return its identifier (Chia: store ID).
    async fn create_catalog(&self) -> Result<CatalogId>;
    /// Read one value by key from the latest synced generation.
    async fn get(&self, catalog: &CatalogId, key: &str) -> Result<Option<Vec<u8>>>;
    /// Read the signed envelope for a key (used by export, 6.10).
    async fn get_signed(&self, catalog: &CatalogId, key: &str) -> Result<Option<SignedEntry>>;
    /// List keys under a prefix.
    async fn keys(&self, catalog: &CatalogId, prefix: &str) -> Result<Vec<String>>;
    /// Stage a batch of upserts and deletes without publishing.
    async fn stage(&self, catalog: &CatalogId, batch: &[CatalogOp]) -> Result<()>;
    /// Publish everything staged as one atomic generation.
    async fn commit(&self, catalog: &CatalogId) -> Result<PendingCommit>;
    /// Wait until a commit is confirmed by the backend.
    async fn wait_confirmed(&self, pending: &PendingCommit) -> Result<Generation>;
    /// Subscribe to a catalog published by someone else.
    async fn subscribe(&self, catalog: &CatalogId, mirror_urls: &[String]) -> Result<()>;
    /// Local versus remote sync state for a subscribed catalog.
    async fn sync_status(&self, catalog: &CatalogId) -> Result<SyncStatus>;
    /// Advertise a mirror for this catalog where the backend supports it.
    async fn add_mirror(&self, catalog: &CatalogId, urls: &[String]) -> Result<()>;
}
```

Rules:
- Two implementations in M1: `chia` (Chia DataLayer over its local RPC with mTLS, the first and canonical backend, sections 6.1 to 6.7) and `file` (signed static files, no chain, section 6.8).
- Backends must provide: an owner controlled writer, atomic multi key generations, a verifiable history (each generation anchored by a root hash or equivalent), and third party subscription or replication.
- Every stored value is a `SignedEntry` (6.9) signed by the one publisher key pinned in `catalog.publisher_pubkey`, whatever the backend. Backends add history and distribution on top; they are never the only source of authenticity.
- Manifests, key names, and canonical JSON are backend independent, so the same manifest bytes can be published to several backends at once. A future migration means publishing the same keys into a new backend and announcing its catalog ID in `ts/v1/catalog` of the old one.
- Config selects the backend with `catalog.backend = "chia" | "file"`. Unknown backends are a config error.
- Candidate future backends (not planned for M1 to M4, only on demand): other chains with a key value store or an anchored Merkle root, for example an EVM layer 2. Migration uses export and import (6.10).


### 6.1 Chia DataLayer backend: facts this design relies on (verified 2026-11-12)

| Fact | Source |
|---|---|
| RPC on `localhost:8562`, mTLS with `config/ssl/data_layer/private_data_layer.crt` / `.key`; must not be exposed publicly | https://docs.chia.net/datalayer-rpc/ and `chia/util/initial-config.yaml` |
| `rpc_server_max_request_body_size: 26214400` (25 MiB of hex JSON, so about 12.5 MiB raw per call) | https://github.com/Chia-Network/chia-blockchain/blob/main/chia/util/initial-config.yaml |
| `max_delta_file_size: 250` MiB per generation on subscribers | same config; enforced in `chia/data_layer/download_data.py` |
| One pending root per store; next write fails with "Already have a pending root waiting for confirmation." | https://docs.chia.net/datalayer-rpc/ |
| `batch_update` has `submit_on_chain` (since 2.3.0); `submit_pending_root` publishes staged batches | https://docs.chia.net/datalayer-rpc/ |
| `get_root` invalid for subscribed stores; use `get_local_root`. On 2.7.5 `get_root` reads the wallet's tracked singleton and returned the right confirmed root on a subscriber once `subscribe` had run; Tensorseed reads generations from `get_sync_status` and history from `get_root_history` | https://docs.chia.net/datalayer-rpc/; testnet11 run (6.13) |
| `add_mirror` takes `id`, `urls`, `amount` (min 0, refunded on delete), `fee`; works for owned or subscribed stores | https://docs.chia.net/datalayer-rpc/ and https://docs.chia.net/guides/datalayer-user-guide/ |
| Subscribers find mirrors from on-chain mirror coins plus subscribe `urls`, shuffle them, and fetch whole `.dat` files from one server at a time | `chia/data_layer/data_layer.py` (`fetch_and_validate`) |
| Default fee from config is 1,000,000,000 mojos (0.001 XCH) if none is passed | https://docs.chia.net/datalayer-rpc/ |
| Transaction blocks average about 52 seconds | https://docs.chia.net/chia-blockchain/coin-set-model/costs/ |

### 6.2 Store topology

- **One catalog store** (`catalog_store_id`), owned by the publisher.
- Optional later: shard by first letter of org or by repo type if the catalog grows large enough that full replay becomes slow for new subscribers. Not needed at launch.

### 6.3 Key naming

All keys are UTF-8 strings, hex-encoded on the wire (DataLayer requires hex keys and values). `{type}` is `model` or `dataset`. `{org}/{name}` is the HF repo id. `{commit}` is the full 40-hex HF commit SHA.

| Key | Value | Notes |
|---|---|---|
| `ts/v1/catalog` | `CatalogInfo` JSON | Schema version, publisher info, webseed base URLs, policy URL. |
| `ts/v1/repo/{type}/{org}/{name}/latest` | `LatestPointer` JSON | Points at the newest mirrored commit. |
| `ts/v1/repo/{type}/{org}/{name}/rev/{commit}` | `Manifest` JSON | Immutable once written. |
| `ts/v1/repo/{type}/{org}/{name}/rev/{commit}/files/{page:06}` | `FilePage` JSON | Only when the file list is too large for one value (see 6.5). |
| `ts/v1/repo/{type}/{org}/{name}/tombstone` | `Tombstone` JSON | Present only if taken down. |
| `ts/v1/index/{type}/{org}/{name}` | `IndexEntry` JSON | Small summary for listing without reading manifests. |
| `ts/v1/file-head` | `FileAnchor` JSON | Chia only, reserved: the file catalog revision and root this generation anchors (6.14). Never in the file catalog or exports. |

The `ts/v1/` prefix (short for Tensorseed, schema v1) leaves room for a schema v2 to coexist.

### 6.4 JSON schemas

All JSON is UTF-8, keys sorted, no insignificant whitespace (canonical form) so the same content always produces the same bytes and leaf hash. Timestamps are RFC 3339 UTC.

**CatalogInfo**
```json
{
  "schema": "ts.catalog/1",
  "name": "Tensorseed catalog",
  "publisher": { "display_name": "string", "contact": "string", "policy_url": "https://..." },
  "webseed_bases": ["https://models.example.org/t/"],
  "trackers": ["udp://tracker.example:1337/announce"],
  "created_at": "2026-11-12T00:00:00Z"
}
```

**LatestPointer**
```json
{
  "schema": "ts.latest/1",
  "commit": "40-hex HF commit sha",
  "manifest_key": "ts/v1/repo/model/org/name/rev/<commit>",
  "updated_at": "2026-11-12T00:00:00Z"
}
```

**Manifest**
```json
{
  "schema": "ts.manifest/1",
  "repo": { "type": "model", "id": "org/name", "hf_url": "https://huggingface.co/org/name" },
  "hf_commit": "40-hex",
  "hf_last_modified": "2026-11-01T00:00:00Z",
  "license": {
    "spdx": "apache-2.0",
    "hf_tag": "apache-2.0",
    "class": "open",
    "license_files": ["LICENSE"],
    "attribution": null,
    "gated_upstream": false
  },
  "totals": { "files": 12, "bytes": 16000000000 },
  "files": [
    {
      "path": "model-00001-of-00004.safetensors",
      "size": 4000000000,
      "sha256": "64-hex",
      "hf_lfs_oid": "64-hex or null",
      "bt_v2_pieces_root": "64-hex or null",
      "format": "safetensors",
      "pickle_risk": false
    }
  ],
  "file_pages": 0,
  "torrent": {
    "infohash_v2": "64-hex",
    "infohash_v1": "40-hex or null",
    "magnet": "magnet:?xt=urn:btmh:1220<64-hex>&dn=...",
    "name": "org__name@<commit12>",
    "piece_length": 4194304,
    "torrent_file_urls": ["https://models.example.org/t/org__name@<commit12>.torrent"]
  },
  "webseeds": ["https://models.example.org/t/"],
  "backups": [ { "kind": "sia", "locator": "sia://bucket/prefix/" } ],
  "published_at": "2026-11-12T00:00:00Z",
  "publisher_tool": "tensorseed 0.1.0"
}
```

Field rules:
- `sha256` is the plain SHA-256 of the whole file and is always present. `hf_lfs_oid` must equal it when present; a mismatch aborts publish.
- `bt_v2_pieces_root` is the BEP 52 per-file Merkle root (empty files have none).
- `piece_length` is a power of two, at least 16 KiB (BEP 52). The default is automatic (`torrent.piece_length = 0`, section 10): 4 MiB, doubled until the revision has at most 16,384 pieces, capped at 64 MiB.
- `pickle_risk` is true for `.bin`, `.pt`, `.pth`, `.pkl`, `.ckpt` and similar formats.
- `files` is empty and `file_pages > 0` when paging is used (harvest pages above 2000 files, 1000 per page).
- `torrent` is optional (`null` for revisions published before torrents existed or with `torrent.create = false`); when present, `torrent.name` must equal the content name `{org}__{name}@{commit[0:12]}`, `magnet` carries both `btih` and `btmh` for hybrids, and `torrent_file_urls` lists `<webseed base><content name>.torrent` for every webseed base.
- Each `webseeds` entry is an http(s) base ending in `/`; a file's URL is `<base><content name>/<path>` with each path segment percent encoded (BEP 19 multi-file rule).

**FilePage**: `{ "schema": "ts.filepage/1", "page": 0, "files": [ ...same objects as above... ] }`

**Tombstone**: `{ "schema": "ts.tombstone/1", "reason": "license|legal|publisher|security", "detail": "string", "effective_at": "RFC3339", "revisions": ["<commit>", "..."] }`

**IndexEntry**: `{ "schema": "ts.index/1", "latest_commit": "40-hex", "license_spdx": "apache-2.0", "total_bytes": 16000000000, "updated_at": "RFC3339", "taken_down": false }`

### 6.5 Value size budget

- Target: each value under 1 MiB raw; hard cap 4 MiB raw (well under the about 12.5 MiB raw per RPC call implied by the 25 MiB hex body default).
- If a manifest's `files` would exceed the target (large datasets with many files), split into `FilePage` values of at most 1 MiB each.
- The `SignedEntry` envelope adds about 350 bytes of signature plus JSON string escaping of the value (roughly 10 to 20 percent for manifests); budgets above apply to the envelope. Confirm in M0.
- One publish (all keys for one revision plus index and latest pointer) must stay far below the 250 MiB per-generation delta cap. In practice it is kilobytes to a few MiB.

### 6.6 Write path rules

1. All DataLayer writes go through a single in-process **write queue** per store. No concurrent writers.
2. A publish stages its keys with one or more `batch_update` calls using `submit_on_chain=false`, then calls `submit_pending_root` once. This produces one generation containing the whole revision (manifest, pages, index, latest pointer) atomically.
3. After submitting, poll until confirmed (owned store: `get_root`, checking that the returned hash matches the expected root and that it is confirmed; confirm exact response fields in M0). Timeout and retry policy in config.
4. Optional: `multistore_batch_update` / `submit_all_pending_roots` if the catalog is sharded across several stores, to publish all shards in one transaction.
5. Optional: CHIP-0035 delegated writers (supported by `chia-sdk-driver` with feature `chip-0035`; https://github.com/xch-dev/chia-wallet-sdk) so co-maintainers or a hot publishing key can write while a cold owner key can revoke. Not in M1.
6. Fees: configurable `fee_mojos`; default 0, relying on Chia's config default only if the user leaves it unset. Document the 0.001 XCH config default.

### 6.7 Catalog mirroring

- The publisher runs the DataLayer HTTP server (port 8575) and calls `add_mirror` once for the catalog store with its public URL(s). `amount` default 0 (refundable, minimum 0 per docs).
- Volunteers who `seed` with `--serve-catalog` subscribe to the catalog (their Chia node then serves the `.dat` files automatically) and may optionally call `add_mirror` themselves to advertise. That costs a transaction fee and requires a reachable port 8575.
- Optionally also publish each catalog generation's full `.dat` file as a small torrent, so the catalog survives even if all DataLayer mirrors vanish (same idea as The Hugging Bay's catalog torrent).

### 6.8 Signed static-file backend (`file`, no chain)

A second backend with zero chain dependence. It carries the same keys (6.3) and the same canonical JSON documents (6.4), wrapped in the same `SignedEntry` envelopes (6.9) as the Chia backend, but publishes them as plain files. Config: `catalog.backend = "file"` and the `[file]` table (section 10). Code: `tensorseed-catalog::file`.

**Layout** under `file.base_url` (for example `https://catalog.tensorseed.dev/`; any static host, or the public URL of a storage target), one directory per logical catalog name:

```
<base_url>/<catalog>/head.json                       (+ head.json.minisig)    rewritten each revision
<base_url>/<catalog>/deltas/<revision:010>.json      (+ .minisig)             one per revision, never rewritten
<base_url>/<catalog>/snapshots/<revision:010>.json   (+ .minisig)             full state, every file.snapshot_every revisions
```

Everything except `head.json` is append-only: a published delta or snapshot is never modified or deleted, so any static host, mirror, or archive can carry the full history. Each snapshot is also published as a small BitTorrent v2 torrent (magnet listed in `head.json` in M1), so the catalog survives if every HTTPS host vanishes. Extra read mirrors come from mirror lists (6.12) and `file.mirror_urls`.

**Documents** (canonical JSON, schemas `ts.filehead/1`, `ts.filedelta/1`, `ts.filesnapshot/1`):

- `Delta { catalog, revision, prev_root, state_hash, root, ops: [ {"op":"upsert","entry":SignedEntry} | {"op":"delete","key":...} ] }`
- `Snapshot { catalog, revision, prev_root, state_hash, root, entries: [SignedEntry sorted by key] }`
- `Head { catalog, revision, root, prev_root, snapshot: {revision, path, sha256} | null, expires_unix }`

**Hash chain:**

- `state_hash` = SHA-256 of the canonical JSON array of `[key, sha256(canonical SignedEntry bytes)]` pairs, sorted by key.
- `root(n)` = SHA-256 of canonical `{"schema":"ts.fileroot/1","catalog","revision":n,"prev_root":root(n-1),"state_hash"}`; `root(0)` is 64 zeros.
- Revisions increase by exactly 1. Each delta names the root it builds on, so the chain is a linked list from revision 1 to the head.

**Signatures:** every head, delta, and snapshot has a detached minisign signature (6.9) whose trusted comment is exactly `ts.file/1 kind=<head|delta|snapshot> catalog=<name> rev=<n> root=<hex>`. Every entry inside a delta or snapshot is verified again on its own, so a correctly signed delta cannot smuggle in an entry signed by another key.

**Client rules** (implemented in `ChainState`, unit tested):

| Situation | Result |
|---|---|
| Head revision lower than the highest accepted revision | `Rollback` error |
| Same revision, different root | `Fork` error |
| Delta revision lower than next | `Rollback` (replay) error |
| Delta revision higher than next | `Chain` error (gap): fetch the missing deltas or a newer snapshot |
| Delta `prev_root` differs from the local root | `Fork` error |
| Recomputed `state_hash` or `root` differs | `Chain` error |
| `expires_unix` in the past | `Chain` error (stale head, freeze attack) |
| Wrong key, tampered body, or wrong trusted comment | `Signature` error |

Clients keep a trust anchor `(revision, root)` and the verified entries in `file.state_dir/<catalog>/state.json` (re-verified on load) and never go below it. Sync tries `base_url`, then each mirror; rollback, stale, or tampered sources are skipped, while a fork aborts. The publisher writes to the configured storage (section 10.1) in the order delta, snapshot (at revision 1 and every `snapshot_every`), head, and advances its local state only after every upload succeeded; when no source serves a head yet (for example local only storage), it continues from its verified local state. A new client bootstraps from the newest snapshot, then applies later deltas. The publisher re-signs `head.json` (same revision, new `expires_unix`) before `file.head_ttl_secs` lapses.

**Expired-head recovery.** The publisher syncs the published head before it writes, and the sync refuses an expired head like any client. When a re-sign was missed, `catalog resign-head --allow-expired-head` runs a second sync pass, only after the strict pass found no usable source: it accepts an expired head if and only if the signature verifies against the pinned key, the catalog name matches, and its revision and root equal the publisher's local state (`HeadStatus::UpToDate`). Only `expires_unix` is ignored. A bad signature, a rollback, a fork (same revision, different root), or an expired head ahead of local state is still an error, and no state is adopted from an expired head. A valid unexpired head from any source wins over an expired one. The publisher logs a warning naming the revision and the expiry. No other command takes the flag, and clients never accept an expired head.

**What it does not give you:** the file backend proves *who* published each revision and that history was not rewritten for clients that already saw it. It cannot prove to a brand new client that the publisher never showed a different chain to someone else (a split view); only cross-checking with other mirrors or a public ledger can. That is what Chia adds (6.11), and with a store id configured clients check every file head against the chain (6.14).

### 6.9 Signed entries and the signature format

Every value stored under a `ts/v1/` key, in every backend, is a `SignedEntry` envelope:

```json
{ "schema": "ts.signed/1", "key": "ts/v1/...", "value": "<canonical JSON document as a string>", "sig": "<minisign signature over the UTF-8 bytes of value>" }
```

The signature's trusted comment is exactly `ts.entry/1 catalog=<name> key=<key> sha256=<sha256 of value>`, which binds the document to its key and to the logical catalog name (`catalog.name`, independent of backend ids such as a Chia store id). One publisher Ed25519 key signs every entry, and its public key is pinned in config as `catalog.publisher_pubkey`. Verification rejects non-canonical values, unknown schemas, and any context mismatch. On Chia the stored value is the canonical JSON of the envelope (hex encoded on the wire as before).

**Format choice: minisign** (https://jedisct1.github.io/minisign/), Ed25519 over a BLAKE2b-512 prehash (`ED` mode).

- *Why minisign:* a single fixed algorithm, so no algorithm negotiation or downgrade surface. Keys are one short base64 line that fits in TOML. The trusted comment is covered by a second signature, which gives us a signed, human readable context line (catalog, key, revision, root) for free. Anyone can check any Tensorseed signature with the stock `minisign -V` tool or `rsign2`, without trusting Tensorseed code; our implementation is checked both ways against the `minisign` tool. The implementation is small (about 200 lines over `ed25519-dalek` and `blake2`, both permissively licensed and accepted by `deny.toml`).
- *Why not ssh-sig (`ssh-keygen -Y sign`):* it accepts many key types (RSA, ECDSA, security keys), needs an allowed_signers file and namespace handling, has no signed comment field for context, and pulls in a much larger parser. Its advantage (reusing an existing SSH key, keys discoverable on GitHub) matters less for a single project key. It could be added later as a second accepted signature type (open question).
- Not yet done: loading minisign's scrypt encrypted secret key file and a `catalog keygen` command (M0). Until then only in-memory keys exist (tests).

### 6.10 Export, import, and migration

Because signatures live in the entries and not in a backend, a catalog can move between backends with signatures intact:

```
tensorseed catalog export --out catalog.ts-export.json [--backend chia|file] [--catalog NAME]
tensorseed catalog import catalog.ts-export.json [--backend chia|file] [--dry-run]
```

- `export` reads every `ts/` key through `CatalogBackend::get_signed`, verifies each entry against the pinned key (with `--catalog`, the key of that `[[catalogs]]` subscription, read from its file catalog), and writes an `ExportBundle` (`ts.export/1`: `catalog`, informational `publisher_pubkey`, `source_kind`, `source_id`, `entries` sorted by key). The bundle is not signed as a whole; every entry already is.
- `import` verifies every entry against the key pinned in the *destination* config (never the key inside the bundle), then stages all entries unchanged and publishes them as one new generation (Chia) or one new revision (file). No re-signing, so the destination holds byte-identical signed entries. `--dry-run` only verifies; this mode works today.
- Migration (for example Chia to file, or file to a future chain): export, import into the new backend, then publish a `ts/v1/catalog` update in the old backend announcing the new location. Running both backends side by side from the same publisher key is supported and recommended during a transition.

### 6.11 Backend comparison

| | `chia` (DataLayer) | `file` (signed static files) |
|---|---|---|
| Entry authenticity | publisher signature (6.9) plus store owner key | publisher signature (6.9) |
| History | public, tamper-evident, on-chain root per generation; split views are impossible | hash chain; rollback and forks detected for clients that saw a newer state; split views detectable only by cross-checking mirrors |
| Mirror discovery | permissionless, on-chain `add_mirror` coins | publisher signed `mirrors.toml` served with the catalog, plus local `[[mirror]]` blocks and `file.mirror_urls` (6.12) |
| Dependencies | Chia full node, wallet, XCH for fees | none beyond HTTPS or BitTorrent |
| Cost per update | one transaction fee (often 0) | a few object writes (local disk or any S3 provider) |
| Best for | the canonical, publicly auditable catalog | offline use, simple mirrors, and insurance against Chia becoming unavailable |

Sia stays an optional cold store for *bytes* (7.3); it has no catalog or signature features and is not a catalog backend. Other chains (for example an EVM layer 2) can be added later as further `CatalogBackend` implementations only if users ask for them; the entry format and export bundles already make that a migration, not a redesign.


### 6.12 Mirror lists (`mirrors.toml`)

Mirrors use the same named, repeatable block style as storage targets. A mirror list (`ts.mirrors/1`) is TOML with `[[mirror]]` blocks: `name` (unique), `provider` (`http`, `s3`, `r2`, `b2`, `vultr`, `wasabi`, `minio`, `aws`, informational for HTTPS hosts; or `torrent` with a `magnet`, reserved for catalog snapshot torrents, not used yet), `url` (public base of a published tree: catalog files under `<url><catalog>/`, webseed objects under `<url>t/`), `priority` (default 100, lower first), `enabled` (default true), optional `label`, and optional `publisher_pubkey` (use this mirror only for catalogs signed by that key). Example: `config/mirrors.example.toml`.

Two lists exist:

- **Local** (`mirrors.file`, default `~/.config/tensorseed/mirrors.toml`): the user's own list, edited by hand or with `tensorseed mirror add|remove`.
- **Published**: the publisher signs a list with `tensorseed mirror publish` and it is written through storage (6.8 layout) as `<catalog>/mirrors.toml` plus `mirrors.toml.minisig`. The signature's trusted comment is `ts.mirrors/1 catalog=<name> sha256=<hex of the body>`, so a list cannot be replayed for another catalog. With `mirrors.fetch_published = true` (default), sync and pull fetch it from `file.base_url` or any known mirror, verify it against `catalog.publisher_pubkey`, and cache it under `file.state_dir`; a missing, tampered, or unreachable list falls back to the last verified copy. This gives the file backend the mirror discovery that Chia gets from `add_mirror` coins.

The effective ranking merges the local list, the published list, `file.mirror_urls` (priority 100), and storage targets' public URLs, keeps enabled HTTP mirrors whose pin (if any) matches, deduplicates by URL keeping the lowest priority, and sorts by priority. Catalog reads try `file.base_url` first and then this ranking; pulls use it for webseeds (10.1). `tensorseed mirror list` prints it. Mirrors are untrusted by design: catalog files are signature and hash chain checked and every downloaded byte is hash checked, so a hostile mirror can only be slow, stale (detected by the head expiry and rollback checks), or absent.

---

### 6.13 DataLayer on testnet11: observed behavior and client anchor

Run on 2026-11-12 with the reference client 2.7.5 (wallet, `data_layer`, `data_layer_http`; no full node, light wallet sync). Measurements and the mainnet runbook are in [CHIA-RUNBOOK.md](CHIA-RUNBOOK.md).

Behavior the backend now relies on, confirmed live:

- `create_data_store` returns `id` at once, but `get_root` fails ("Failed to get root") and `get_sync_status` fails ("No store id stored in the local database") until the launcher confirms; writes before that fail with "Already have a pending root waiting for confirmation." `catalog create` waits for confirmation (`--no-wait` to skip).
- `get_value` for a missing key fails with "Key not found: <hex>", or with "unknown key: KeyId(n)" when the key bytes exist in the node's shared key/value blob table (another store, or a staged batch) but not in this store's tree. Both mean absent.
- A changelist that leaves the tree unchanged fails ("Changelist resulted in no change to tree data"), and `submit_pending_root` with nothing staged fails ("Latest root is already confirmed."). Writers therefore diff against stored bytes and skip identical upserts and deletes of absent keys, so re-running an import or publish is a free no-op.
- `submit_pending_root` on an already submitted root fails ("Pending root is already submitted."); `batch_update` while a submitted root is unconfirmed fails as above. Writers resume: they wait for the earlier root and then continue.
- `get_root_history` is oldest first, includes an unconfirmed entry while a root is pending, and collapses consecutive equal roots, so its length is not a generation number. Generations come from `get_sync_status` (`generation`, `target_generation`).
- The owner's `.dat` files are only served when the separate `data_layer_http` service runs; subscribers stay at generation 0 otherwise.

Client anchor (implemented): every read through the Chia backend checks the store against `<file.state_dir>/<catalog>/chia-<store>.json` (`store_id`, `generation`, `root`). A lower on-chain generation is a `Rollback`; a different root at the anchored generation, or a confirmed history that no longer contains the anchored root, is a `Fork`. The anchor advances after each successful check. Because the chain itself cannot be rolled back past a reorg, this mainly protects against a client being pointed at a different or stale node.

Chia as the source of truth for every client is implemented; see 6.14.

### 6.14 Chia as the source of truth for the file catalog (implemented)

Design decision: the on-chain DataLayer root is authoritative, and the file catalog on Cloudflare Pages, R2, other mirrors, and seeders is a cache. Scope is unchanged: the catalog mirrors Hugging Face. Code: `tensorseed_catalog::anchor` (proofs, puzzle hashes, coin lookups) and `crates/tensorseed-cli/src/chain.rs` (publish path and client policy).

**Anchor key.** Every Chia generation the publisher writes carries the reserved key `ts/v1/file-head`. Its value is a `SignedEntry` (6.9) whose document is a `FileAnchor`:

```json
{ "catalog": "tensorseed", "revision": 12, "root": "<file catalog root, 64 hex>", "schema": "ts.fileanchor/1" }
```

The file catalog `root` (6.8) commits to `state_hash` (every entry) and `prev_root` (the whole history), so `(revision, root)` binds the complete file catalog. The key is never stored in the file catalog, is left out of exports, and is skipped on import.

Why not the sha256 of `head.json`: the head also carries `expires_unix` and the snapshot pointer, which change with every weekly re-sign and every `catalog snapshot`. Binding them would cost a chain transaction each week for no gain, since the expiry exists to stop freeze attacks by HTTP hosts and the chain check covers freshness on its own (see the grace window below). So `catalog resign-head` and `catalog snapshot` never touch the chain.

**Chain proof.** After the generation confirms, the publisher asks its DataLayer for `get_proof` of the anchor key and publishes `<catalog>/chain-proof.json` (`ts.chainproof/1`): `store_id`, `coin_id` (the store singleton coin for that root), `inner_puzzle_hash` (the owner's inner puzzle hash at that coin), `node_hash`, `layers` (the Merkle path exactly as `get_proof` returns it, `other_hash_side` 0 for left and 1 for right), and the signed anchor `entry`, whose canonical bytes are the stored DataLayer value. It is uploaded with the short cache policy after the delta and snapshot and before `head.json`. It needs no signature of its own: every field is checked as described below. Seeders running `serve --serve-catalog` copy it next to the head they mirror when it anchors that head.

**Publish order: Chia first.** With `catalog.backend = "file"` and `chia.catalog_store_id` set, every file catalog write (`catalog create`, `catalog import`, `publish`, `harvest`) runs:

1. Sync the file catalog and compute the next revision and root without uploading anything.
2. Check that the Chia store anchors the current file revision; if not, stop and ask for `catalog anchor`.
3. Stage the changed entries (byte identical signed entries) plus the new anchor in one changelist, submit one root, and wait for confirmation (one fee per revision).
4. Read the proof back, verify it, and check it against the confirmed root.
5. Only then upload the delta, snapshot, `chain-proof.json`, and head to every storage target.

If the chain write fails, nothing is uploaded. If an upload fails after the chain confirmed, rerunning the same publish finds the store already anchoring that revision, writes nothing to the chain, and finishes the uploads. `catalog anchor` makes the store hold exactly the current file catalog plus its anchor (bootstrap of a new store, or recovery); when the store already matches, it only refreshes `chain-proof.json` and costs nothing. Without a store id the publisher writes the file catalog alone, as before.

**Client check.** Before a file catalog sync, the client:

1. Gets a proof. `chia.chain_source = "light"` (default) fetches `chain-proof.json` from `file.base_url` and every mirror; `"datalayer"` asks the client's own DataLayer node at `chia.rpc_url` (`get_value` and `get_proof`).
2. Verifies it offline: the anchor's signature against the pinned publisher key and catalog name; the leaf hash `sha256(2 || sha256(1 || key) || sha256(1 || value))`; every Merkle layer up to the DataLayer root R; and the puzzle hash P the store singleton must have for `(store id, R, inner puzzle hash)`. P is the curried tree hash of `singleton_top_layer_v1_1` (with the store id as launcher id) around `nft_state_layer` with metadata `(R . ())` and metadata updater `11`, as built by the reference client's `create_host_fullpuz`. Unit tests check the computation against coins of the real testnet11 store and a real `get_proof` path from it.
3. Looks the coin up, read only, on every `chia.coin_api_urls` endpoint (default `https://api.coinset.org`, a public full node RPC compatible API; your own full node works too) with `get_coin_record_by_name`. The coin id must hash from the returned parent, puzzle hash, and amount; the puzzle hash must equal P; the amount must be odd. Unspent means the proof shows the store's current root. Spent within `chia.chain_grace_blocks` (default 192 blocks, about an hour) is accepted with a warning: the chain moved on and the caches have not caught up. Spent longer ago means a newer chain state exists and the proof is stale.
4. Syncs the file catalog accepting only a head whose `(revision, root)` equals the anchor. Sources serving any other head are skipped, so the local trust anchor never moves to a head the chain did not anchor.

The reference wallet's own `verify_proof` does steps 2 and 3 the same way, with a peer connection instead of an HTTP API.

**Policy, `catalog.chain_check`:**

| Mode | Behavior |
|---|---|
| `strict` | Any failure stops the command and leaves the local catalog copy unchanged: no verifiable proof, a mismatch, a stale proof, unreachable chain endpoints, or no source serving the anchored head. |
| `warn` | Same checks; failures are logged and the plain file catalog sync is used. |
| `off` | No check. |

Default: `strict` when `chia.catalog_store_id` is set, and `off` with an info notice when it is empty, so a file only catalog without a store keeps working. The shipped example configs set the official mainnet store, so they check strictly. Commands run with `--no-wait` use the local copy and do not check. `serve` checks on every catalog sync. `catalog chain-status` runs the check whatever the mode and prints every value; `catalog info` shows the mode and the last successful check (kept in `<file.state_dir>/<catalog>/chain-check.json`).

**Trust model: what is and is not verified.**

- Verified locally, trusting nobody: the anchor is signed by the pinned publisher key; it is included in a DataLayer tree with root R; and R, the store id, and the owner inner puzzle hash produce puzzle hash P. Because P commits to the store id, a proof from another store does not verify.
- Trusted: the coin endpoints, for two facts only: that a coin with that id exists on chain, and whether it is spent. A lying endpoint cannot make a forged root pass (it would need a real coin whose id hashes from a matching puzzle hash), but it can hide a newer state by reporting a spent coin as unspent (holding clients on an old but genuine revision) or refuse to answer (denial of service). Mitigations: list several independent endpoints (any endpoint that reports a mismatch or a missing coin fails the check, and the most conservative spent status wins); list your own full node; or use `chain_source = "datalayer"` with your own wallet and DataLayer, which do their own light sync. The file catalog's local trust anchor still blocks any rollback below what the client already accepted.
- Not verified: the singleton lineage back to the launcher. The client does not walk the coin's ancestry. It relies on Chia consensus that a coin with the store's singleton puzzle hash can only be created by that singleton (the singleton top layer enforces this), and on the endpoint for the coin's existence. With `chain_source = "datalayer"` and no coin endpoints configured, the local node's confirmed root is trusted instead.
- Freshness: inside the grace window a client may accept the previous anchored revision; after it, strict clients refuse until a cache serves the new head.

What this adds over the file backend alone: a host, mirror, or seeder can no longer get a validly signed head accepted unless the chain anchors it, which closes split views and blocks use of a stolen publisher signing key without the Chia store owner wallet. A cache cannot hold strict clients back for longer than the grace window. Publishing now needs both the publisher signing key and the store owner wallet.

### 6.15 Independent catalogs (decentralization path)

Anyone can run a separate catalog with their own publisher key, their own Chia DataLayer store, and their own signed file catalog on any static host or S3 target. The commands already exist (`catalog keygen`, `catalog create`, `catalog anchor`, `publish`, `harvest`, `catalog resign-head`, `mirror publish`). The operator guide is [PUBLISH-A-CATALOG.md](PUBLISH-A-CATALOG.md). Nobody but the official publisher can write to the official tensorseed.dev catalog: its store only accepts updates from its owner wallet, and every entry must verify against its pinned key.

Chia proves integrity and latest state of *that publisher's* catalog, not publisher honesty. File trust comes from each entry's `hf_commit` and per-file hashes, which anyone can audit against Hugging Face while the repo is still up. Torrents are deterministic, so two catalogs that publish the same HF commit share one info hash and one swarm.

In 0.1.0 a client follows one catalog per config file: pin the third party's `catalog.name`, `catalog.publisher_pubkey`, `chia.catalog_store_id`, and `file.base_url` in a separate file and pass `--config`. 0.2.0 is the multi-catalog milestone. The design, plus the explorer, selective pulls, packaging, download source order, and Hugging Face token login, is in section 18. The official seeder and the first additional official entries are already live (18.5).

Delegated writers on the official catalog (CHIP-0035) remain optional and separate; they are not the decentralization path.

### 6.16 Signed follow lists (`ts.follow-list/1`, 0.3.1)

A follow list is a signed list of catalogs that anyone (a marketplace, a community, one person) can publish and others can follow instead of collecting `[[catalogs]]` entries by hand. It only says which catalogs to follow: every catalog is still verified against its own publisher key, so a list can add or drop catalogs but cannot forge an entry. Code: `tensorseed_verify::follow_list` (also in WebAssembly and `@tensorseed/verify`).

```json
{
  "schema": "ts.follow-list/1",
  "name": "example-list",
  "rev": 3,
  "issued_at": "2026-11-14T00:00:00Z",
  "catalogs": [
    {
      "name": "example-catalog",
      "label": "Example publisher",
      "publisher_pubkey": "RW...",
      "base_url": "https://catalog.example.org/",
      "store_id": "<64 hex, optional>",
      "note": "optional, at most 280 bytes"
    }
  ]
}
```

- **Fields.** `name` follows the catalog name rule (1 to 64 of `[a-z0-9-]`); `rev` starts at 1 and rises with every published change; `issued_at` is RFC 3339. Catalog names are unique within a list; `label` is at most 64 bytes, `note` at most 280, neither with control characters; `store_id` is empty or 64 lowercase hex. Unknown fields are refused at every level. A list is at most 1 MiB and 1000 catalogs. Chain check mode and priority are not in the list: they stay the follower's choice.
- **Signature.** The file is published next to a detached minisign signature `<file>.minisig` over the exact bytes. The trusted comment is `ts.follow-list/1 name=<name> rev=<rev> sha256=<hex of the bytes>`, so any minisign tool can check it and a signature cannot be moved to another list, revision, or document type. Readers verify the bytes they received; Tensorseed writes pretty JSON with a final newline, but the form is not otherwise fixed.
- **Keys.** The follower pins the list signer's key when first following; a list never carries its own key. Any minisign key can sign a list (`catalog keygen` makes one).
- **Rollback and forks.** The follower stores the highest accepted `rev` and the SHA-256 of its bytes (`[[follow_lists]]` in config). A lower `rev` is refused as a rollback, and different bytes under the accepted `rev` as a fork. There is no expiry: a list that stops updating keeps its last accepted state.
- **Applying.** `catalog follow-list follow` adds, changes, and removes only `[[catalogs]]` entries tagged `follow_list = "<list>"`. A listed catalog the follower already has with the same name and key is kept as the follower's own entry; with another key it is a conflict and is not changed. A listed catalog whose key changed is not applied without `--allow-key-change`. Updating an entry keeps the follower's own `chain_check`, `priority`, `state_dir`, `mirror_urls`, and `coin_api_urls`. Without `--yes` the command only prints the changes.

```toml
[[follow_lists]]
name = "example-list"
source = "https://lists.example.org/example-list.json"
publisher_pubkey = "RW..."      # the list signer, pinned on first follow
rev = 3                         # highest accepted
sha256 = "<64 hex>"             # of the bytes accepted at rev

[[catalogs]]
name = "example-catalog"
publisher_pubkey = "RW..."
base_url = "https://catalog.example.org/"
follow_list = "example-list"    # written by follow; updated or removed by it
```

## 7. Content layer

### 7.1 BitTorrent v2

Decided in the M0 spike ([M0-TORRENT-SPIKE.md](M0-TORRENT-SPIKE.md)).

- One torrent per (repo, commit). Multi-file torrent; `name` = `{org}__{name}@{commit[0:12]}`; files keep their HF relative paths.
- **v2 required** for per-file SHA-256 Merkle trees and `btmh` magnets (BEP 52, https://www.bittorrent.org/beps/bep_0052.html). Each manifest file records its `bt_v2_pieces_root`.
- **Hybrid v1+v2 by default** (`torrent.hybrid = true`): v1 only clients can join, and the built-in engine needs the v1 side. Layout matches libtorrent 2.x: files in canonical path order, each followed by a BEP 47 pad file (`.pad/<n>`, attribute `p`) up to the next piece boundary, including the last file. Pads are never written to disk. `torrent.hybrid = false` builds v2 only torrents for other clients; the built-in engine refuses to seed those.
- **Creation is ours, in pure Rust** (`tensorseed-torrent`: `bencode`, `merkle`, `metainfo`): one read per file yields the BEP 52 leaves, piece layer and root, the aligned v1 SHA-1 pieces, and the plain SHA-256 (compared with the verified download). Output is deterministic (no creation date), so anyone can rebuild the info hashes from the files. Tests pin info hashes computed by libtorrent 2.0.11.
- **Engine: librqbit** (Apache-2.0) for seeding and swarm downloads. It joins the v1 side of a hybrid swarm (SHA-1 pieces) and interoperates with v2 capable peers. It cannot open v2 only torrents, resolve `btmh` only magnets, or use webseeds; Tensorseed works around all three (hybrid torrents, hybrid magnets, its own webseed fetcher). libtorrent-rasterbar 2.x stays a possible later engine (sidecar first); switching does not change torrents or manifests.
- **Integrity does not depend on the engine.** Swarm bytes land in place, then every file is hashed with SHA-256 against the signed manifest before it counts as present; `Metainfo::verify_file` can also recheck the BEP 52 root.
- Trackers: a short configurable list (`torrent.trackers`, http, https, or udp) plus DHT. Private trackers are not used. Static peers (`torrent.peers`, `pull --peer`) help reach known seed boxes.
- The `.torrent` file sits next to the content in storage, at `t/<content name>.torrent` beside `t/<content name>/` (10.1), so every webseed base also serves it; its URLs are stored in the manifest. A later catalog revision of the same commit may rewrite that file (for example to add webseeds or trackers) while the info dict stays the same, so `t/<content name>.torrent` must not be uploaded or served with a long-lived immutable Cache-Control. The payload under `t/<content name>/` is immutable.
- **Swarm options** (`[torrent]`, used by `pull` and `seed`; `serve` takes the same ones and keeps its own caps and uTP switch in `[serve]`). Defaults keep the earlier behavior. `upload_limit_kbps` and `download_limit_kbps` cap the whole session (0 = unlimited; `--upload-limit` and `--download-limit` override them on `pull` and `seed`); `torrent_upload_limit_kbps` and `torrent_download_limit_kbps` cap each torrent on top. `max_peers_per_torrent` (0 = librqbit's 128; `--max-peers`) limits peer connections per torrent; librqbit 9.1 has no session wide connection cap, so there is no global limit setting. `utp` turns on uTP for `pull` and `seed`. `proxy_url` sends outgoing peer connections through a SOCKS5 proxy (`socks5://` or `socks5h://`, optional `user:pass@`; listening, DHT, and uTP traffic do not go through it, so pair it with `dht = false` and `utp = false` when everything must go through the proxy). `bind_interface` binds the sockets to one network device (Linux and macOS; rejected on Windows, where `listen_addr` set to the interface's address is the alternative). `concurrent_init_limit` (0 = 3) is how many torrents are checked at once on start. Seeding stop rules: `seed_ratio_limit` (uploaded bytes over torrent size, 0 = none) and `seed_time_limit` (active seeding time, `30m`, `12h`, `7d`; empty = none), with `seed_limit_action = "pause"` (default) or `"remove"`; files are never deleted. `seed` exits once every torrent reached a rule; `serve` applies them per revision across restarts (8.3). `[torrent.alt_speed]` holds scheduled alternative caps: `enabled`, `upload_limit_kbps`, `download_limit_kbps` (0 = unlimited while active), and `[[torrent.alt_speed.window]]` entries with `days` (`mon`..`sun`, `weekdays`, `weekends`, `all`; empty = every day), `start`, and `end` (`HH:MM` local time, end exclusive, `24:00` for midnight; an end before the start runs overnight and belongs to the start day). Windows follow the wall clock, so on DST days a window inside the skipped hour does not run and one inside the repeated hour runs twice; the schedule is re-checked every 30 seconds and applied live to the session caps. Protocol encryption (MSE/PE) is not offered: librqbit 9.1 does not implement it, so all peer traffic is plain BitTorrent.

### 7.2 Webseeds (BEP 19)

- Webseeds are optional. A manifest's `webseeds` lists `<public_base_url>t/` for every storage location that has a public URL: `storage.local_public_base_url` when a web server exposes the local directory, and every enabled `[[storage.target]]` `public_base_url`, in priority order. Pull adds mirror list entries (6.12) by priority. Per BEP 19, when the URL ends in `/`, clients append the torrent name and file path, so objects live at `t/<content name>/<relative path>` (https://bittorrent.org/beps/bep_0019.html). The content name includes the commit, so every revision has its own immutable prefix.
- Any host works as long as it serves those paths with HTTP range support: a static web server over the local directory, or a public bucket from any S3 compatible provider (custom endpoint, path style or virtual hosted). Uploads stream large files as S3 multipart uploads. Several targets can be written at once for redundancy across providers.
- `pull` tries webseeds first and falls back to the Hub's resolve URL (unless `--no-hf-fallback`), dropping any source that serves wrong bytes. Tensorseed's own fetcher is the BEP 19 client (librqbit has none); torrents still carry every base in `url-list`, so other clients (libtorrent, qBittorrent, Transmission) use the webseeds directly. Verified with libtorrent: a Tensorseed hybrid torrent downloads from the webseed alone with no peers.

### 7.3 Cold backups (optional)

- Sia stays optional cold storage for bytes only; it is not a catalog backend (6.11).
- An S3 compatible target without a `public_base_url` is an upload only cold copy with the same object layout. Sia (via `renterd`) is recorded under `backups` in the manifest so a future operator can restore a webseed. Not used by `pull` unless `--allow-backup-sources` is set (not implemented).

---

## 8. State machines

### 8.1 Publish (per target repo)

```
START
 -> RESOLVE        fetch HF model info + tree at commit; read license, gated status
 -> POLICY_CHECK   license allowlist / attribution rules / gated rules (section 11)
                   fail -> SKIPPED(policy) [logged, no writes]
 -> DIFF           read ts/v1/repo/.../latest via get_value
                   latest.commit == remote commit -> DONE(up_to_date)
 -> DOWNLOAD       resolve URLs by commit into <storage.local_dir>/t/<name>/
                   bounded concurrency; resumable; record per-file state in sqlite
 -> VERIFY         sha256 every file; compare to hf lfs oid where present
                   mismatch -> FAILED(integrity)
 -> BUILD_TORRENT  compute BEP 52 piece layers (+v1 if hybrid); write .torrent
 -> UPLOAD         to every enabled [[storage.target]] with upload = true (multipart for S3)
                   HEAD-check size; resumable via sqlite part tracking
 -> SEED_START     add torrent to local seeding session (data from staging or seed dir)
 -> STAGE_CATALOG  batch_update(submit_on_chain=false): manifest, pages, index, latest
 -> SUBMIT         submit_pending_root (through the write queue)
 -> CONFIRM        poll until confirmed root == expected; timeout -> RETRY or FAILED(chain)
 -> CLEANUP        if keep_local_seed=false: delete local files after every upload confirmed
                   else move to seed_dir
 -> DONE(published)
```

Resumability: every transition is recorded in sqlite (`jobs`, `files`, `upload_parts`, `chain_ops`). On restart, a job resumes at its last completed state. CONFIRM is idempotent: if the expected root is already on chain, it advances.

Failure after STAGE_CATALOG but before SUBMIT: use `clear_pending_roots` and restage, or submit if the staged root matches the expected one.

File backend with a Chia store (6.14): STAGE_CATALOG computes the next file revision locally, SUBMIT and CONFIRM write the changed entries plus the `ts/v1/file-head` anchor to Chia, and only after confirmation are the delta, snapshot, `chain-proof.json`, and head uploaded. A rerun after a failed upload finds the revision already anchored and only finishes the uploads.

### 8.2 Pull

```
START (args: <repo_id>[@commit] [--revision] | --manifest-file | --manifest-url | --from-hf)
 -> ENSURE_SUB     subscribe(catalog, urls from config) if not subscribed
 -> WAIT_SYNC      get_sync_status / get_local_root until local generation == chain generation
                   (or --no-wait to use the current local copy)
 -> READ           get_value latest or rev/<commit>; read pages; check tombstone
                   tombstoned -> STOP with explanation unless --ignore-tombstone
 -> PLAN           compare with existing files in output dir (sha256); skip verified ones
 -> FETCH          swarm first (when the manifest has a torrent), then the Hub, then HTTP webseeds and mirrors (fetch.source_order)
 -> VERIFY         full-file sha256 vs manifest (torrent checked against the manifest first)
 -> FINALIZE       atomic rename into output dir; write license files + NOTICE
 -> optional SEED  keep seeding for --seed-after <duration>
 -> DONE
```

`pull` also works without a local Chia node via `--manifest-file` or `--manifest-url` (a signed entry is verified against the pinned key; a plain manifest is accepted with a warning), or with `--from-hf`, which verifies against the Hub's own hashes and says the source was unsigned.

Implemented today: the catalog is synced (`--no-wait` uses the local copy), revisions must be full commit SHAs (otherwise `latest` is followed), tombstones stop the pull unless `--ignore-tombstone`, pickle formats are skipped unless `--allow-pickle`, and files download through `tensorseed-fetch`: up to `--jobs` files at once, the Hub then webseeds and mirrors in priority order (10.1, 6.12), or the order in `[fetch] source_order` (`swarm`, `hub`, `mirrors`; no duplicates; default swarm, hub, mirrors), streaming SHA-256 (or git blob SHA-1 for small Hub files), resume from `.tensorseed/partial/` with HTTP ranges, job records in the SQLite state DB, and an atomic rename into place. The output directory gets `.tensorseed/pull.json` (`ts.pull/1`, the full expected file list), `.tensorseed/manifest.json` (the signed entry, when there is one), and `.tensorseed/NOTICE` (license and attribution). When the manifest has a torrent and `torrent.pull_swarm` is on (the default), pull first downloads that torrent (`torrent_file_urls`, then `<base><content name>.torrent` on every webseed and mirror base), parses it, and checks that its name, files, sizes, roots, and info hashes match the manifest. It then lets librqbit download from peers (DHT, trackers, `torrent.peers`, `--peer`) into the output directory. The swarm session is outbound only: pull does not open a listen port and does not seed unless `--seed-after` is set. If no peer connects within `torrent.swarm_no_peer_secs` (default 30) or verified bytes do not increase for `torrent.swarm_stall_secs` (default 60), or when `torrent.swarm_timeout_secs` (default 600) is reached, the swarm pass stops and HTTP fills the rest. `--no-swarm` skips the swarm; `--swarm` is a no-op alias that also forces the swarm on if `pull_swarm` is off; `--swarm-only` never uses HTTP or the Hub and waits the full timeout. `--from-hf` and revisions with no torrent skip the swarm silently. The HTTP pass that follows hashes every file, keeps those that match, and downloads the rest (a partly fetched file is currently fetched again in full). A connect failure or repeated transient failures (attempts exhausted on one file, or 5xx/network errors on two files) marks that HTTP origin dead in the job database for `fetch.dead_mirror_cooldown_secs` (default 3600). Later files and later runs skip it immediately; a 404, 401, or 403 only drops the origin for that file (gated or missing Hub files fall through to mirrors quickly). Hugging Face is tracked the same way. If every HTTP source for a file is marked dead, the fetcher tries them anyway. `pull --retry-dead-mirrors` ignores cooldown marks and clears them on success. `tensorseed jobs` lists any current marks. The torrent is kept as `.tensorseed/torrent`. `--seed-after <duration>` (`30s`, `10m`, `2h`, `1d`, `forever`) seeds the verified result, leaving out skipped pickle files. `verify` re-hashes a directory against `pull.json` (re-checking the stored manifest signature), the catalog (`verify org/name` or `--repo`), a manifest file, or the Hub (`--hf`), prints a PASS or FAIL line per file, and exits with code 3 on any mismatch. Missing pickle files count as skipped unless `--strict`.

### 8.3 Seed daemon (`tensorseed serve`)

```
START   load <data_dir>/serve-state.json; seed last run's revisions (resume)
LOOP every serve.sync_interval_secs:
  sync catalog (file: head, deltas, snapshot; chia: sync status)
  read head.json expiry; with serve_catalog, mirror the signed catalog files
  desired = rules(select/exclude globs, watchlist, types, license classes,
                  latest_only, max_revision_bytes, max_bytes budget) minus tombstoned
  for seeded items not desired: stop seeding, stop HTTP serving; delete if owned and prune
  for desired items on disk: check torrent against the signed manifest, librqbit piece check, seed
  for desired items missing: if fetch, pull (one at a time, in the background) then seed
  update the health document; persist state
SIGTERM / SIGINT: delete port mappings, persist state, stop
```

Implemented (Revision 9). `tensorseed serve [--for DURATION] [--serve-catalog] [--http ADDR:PORT] [--health ADDR:PORT|off] [--fetch|--no-fetch] [--dir DIR]... [--sync-interval SECS]` runs the loop above; flags override `[serve]` keys.

- **Where revisions come from.** Selected revisions are looked up as `t/<content name>/` (with `t/<content name>.torrent`) under `serve.data_dir` (downloaded by the daemon, "owned"), `storage.local_dir`, every enabled `provider = "torrent"` target, and `serve.dirs`. The local torrent must match the signed manifest (`Metainfo::check_manifest`: name, files, sizes, BEP 52 roots, info hashes), then librqbit checks every piece before the revision is announced, so a revision is only seeded and served when it matches the catalog. If no torrent file is on disk, it is fetched from the manifest's `torrent_file_urls`. With `fetch = true`, missing revisions are downloaded into `<data_dir>/t/<content name>/` with the pull pipeline (8.2: swarm first when `fetch_swarm`, using the same no-peer and stall failover as pull, then webseeds, mirrors, the Hub; every file SHA-256 checked), one at a time in the background so takedowns stay prompt; a failed download is retried after an hour. An incomplete owned copy (crash mid download) is resumed rather than seeded.
- **Selection.** `select` globs (`*` matches across `/`) with `exclude`, plus the `[harvest]` watchlist with `select_watchlist`; `types`, `license_classes`, `latest_only`, `max_revision_bytes`, and the `max_bytes` disk budget (sum of all seeded revisions). Priority for the budget: first matching `select` pattern, then latest before older revisions, then newer `published_at`. The default `select = ["*"]` with `fetch = false` seeds everything of the catalog that is already on disk and downloads nothing.
- **Takedowns.** A tombstone covering a revision (or an index entry marked `taken_down`) stops seeding and HTTP serving at the next sync (default every 300 s). Owned copies are deleted with `prune = true` (default), also when a revision is deselected; published trees (`storage.local_dir`, `serve.dirs`) are never deleted by `serve`. An in-flight download of a revision that is taken down is cancelled.
- **Limits.** Upload cap from `serve.upload_limit_kbps` (falls back to `torrent.upload_limit_kbps`), swarm download cap `serve.download_limit_kbps` (also applied to background fetches), HTTP upload cap `serve.http_upload_limit_kbps` shared by all connections. The `[torrent.alt_speed]` schedule replaces the swarm caps while a window is active unless `serve.alt_speed = false`. Peer limits, proxy, bind interface, per torrent caps, and `concurrent_init_limit` come from `[torrent]` (see 7.1, swarm options). Seeding stop rules (`seed_ratio_limit`, `seed_time_limit`, `seed_limit_action`, each overridable in `[serve]`) apply per revision: upload and active seeding time are counted per revision and kept across restarts in `serve-state.json` (`seed_stats`). A revision that reaches a limit is paused (it stays in the session, HTTP serving continues) or removed from the swarm and from HTTP; its files are never deleted for a limit, and it is not started again while the limit holds. Health shows paused revisions as `paused: <reason>` and removed ones under skipped.
- **NAT traversal.** uTP (BEP 29) is on by default in `serve` (`serve.utp`): librqbit 9.1 accepts and dials uTP on the UDP side of `torrent.listen_port` next to TCP (librqbit itself still defaults to TCP only, so `pull` and `seed` keep TCP only). Port mapping is off by default because it opens a port on the router; `serve.port_mapping = true` tries NAT-PMP (RFC 6886, which PCP routers also answer) on the default gateway, then UPnP IGD (`WANIPConnection` / `WANPPPConnection` `AddPortMapping`), for TCP and UDP, with one hour leases renewed at half time and deleted on shutdown. If the router grants a different external port, the daemon warns (peers learn the local port). uTP is not hole punching: two peers that are both behind NAT without a mapping still cannot connect.
- **HTTP serving** (`serve.http_listen`, off by default): `GET /t/<content name>.torrent` and `GET /t/<content name>/<path>` for every seeded revision, which is the BEP 19 layout, so `http://host:port/` works as a `mirrors.toml` entry or a webseed base (`.../t/`). Single `Range` requests get 206 with `Content-Range`, unsatisfiable ones 416, `HEAD` works, only files listed in the torrent are reachable (no `.tensorseed/` state, no traversal), files whose size changed on disk are refused, and a revision disappears from HTTP the moment it stops seeding.
- **`--serve-catalog`** (`serve.serve_catalog`, needs `http_listen`): after each sync the daemon copies `head.json`, every `deltas/*.json`, the head's snapshot, and `mirrors.toml`, each with its `.minisig`, from the sync source into `<data_dir>/catalog/<catalog>/`, checking every signature against the pinned key, and serves them at `/<catalog>/`, so the daemon is a valid `file.mirror_urls` entry. `seed --serve-catalog` serves the publisher's own `<storage.local_dir>/<catalog>/` on `serve.http_listen`.
- **Health** (`serve.health_listen`, default `127.0.0.1:6880`; keep it on localhost): `GET /health` returns `ts.serve.health/1` JSON: status, uptime, catalog (name, backend, revision, root, `head_expires_unix`, source, last sync times, `last_sync_error`, serving), swarm (listen address, uTP, DHT, bytes up and down for this run and in total, speeds, live and connecting peers, limits), every seeded torrent (name, repo, commit, dir, bytes, info hash, uploaded bytes, peers, state, owned), seeded bytes and budget, downloads in progress, skipped revisions with reasons, takedowns applied, HTTP counters, and port mapping state. It answers 503 when the last sync failed and the head is expired (or no sync ever worked); `GET /healthz` is the plain text version.
- **State and shutdown.** `<data_dir>/serve-state.json` (`ts.servestate/1`) records the seeded revisions and lifetime byte counters; torrents are kept in `<data_dir>/torrents/`. On restart the daemon seeds those revisions again right away (librqbit rechecks pieces), then the first sync applies any takedown. SIGTERM and SIGINT remove port mappings, save state, and exit 0. A hardened unit is in `contrib/systemd/tensorseed-serve.service` (DynamicUser, ProtectSystem=strict, empty capability set, syscall filter) with a minimal config next to it.
- **Field test (two real hosts, 2026-11-12).** A home seeder behind NAT and a hosted server: the home router answered neither NAT-PMP nor UPnP (a host firewall can also drop SSDP replies), and the server's firewall dropped the swarm and HTTP ports, so no direct connection was possible without opening a port. Over SSH port forwards instead, `pull --swarm-only` moved the 5.36 GB GGUF revision from the server's `serve` to the home host entirely over the swarm in 455 s (about 11.8 MB/s, limited by the SSH tunnel), and `verify` passed; the home seeder uploaded at about 3 MB/s (its upstream). HTTP range requests and the catalog mirror on the server returned the expected bytes. Seeders need `torrent.listen_port` open for TCP and UDP (and `serve.http_listen`'s port for HTTP).
- **Not yet:** a free disk space check before fetching (only the byte budget applies), BitTorrent seeding of catalog snapshots, announcing a different external port than the local one, and Chia head expiry (the Chia backend reports its generation only).

`tensorseed seed` stays the simple one shot seeder: it seeds every revision under `storage.local_dir`, every enabled `provider = "torrent"` storage target `dir`, or the directories passed with `--dir`, in place, honors the `[torrent]` swarm options (7.1), `dht`, and `lsd`, and runs until `--for <duration>`, Ctrl-C, or every torrent reached a seeding stop rule. `--upload-limit`, `--download-limit` (KiB/s), `--max-peers`, `--ratio-limit`, and `--seed-time` override the matching keys for one run; its stop rule counters start at zero each run. The `[seed]` config block is superseded by `[serve]` and ignored.

---

### 8.4 Browser catalog explorer

Status: shipped as the static app in `explorer/`, served at https://explore.tensorseed.dev. The verification core is `tensorseed-wasm` on top of `tensorseed-verify`.

Status: design only. Nothing in this section is implemented, and nothing here changes the formats or the CLI.

**Goal.** A static web app that lets anyone browse the catalog and check it in the browser, with no wallet, no Chia software, and no trust in the host that serves the page. It is the browser equivalent of a strict `tensorseed list` / `show` / `catalog chain-status`.

**Hosting.** Cloudflare Pages on the free tier (static files only: HTML, JS, CSS, one `.wasm` module), next to the existing `tensorseed` and `tensorseed-catalog` projects, for example at `explore.tensorseed.dev`. The host is just a cache like every other catalog mirror (6.14): every signature and chain check runs client side, so a compromised host can serve a broken page but cannot make a forged catalog verify (see Security below for the bootstrap limit). Anyone can serve the same build from any static host or open it from a local file.

**Verification core in WebAssembly.** The checks reuse the Rust code that clients already run, compiled to `wasm32-unknown-unknown` with `wasm-bindgen`:

- minisign entry verification (`tensorseed_catalog::minisign`, `signed`): Ed25519 with BLAKE2b prehash, trusted comment context checks.
- File catalog chain (`tensorseed_catalog::file::ChainState`): head checks, delta application, snapshot loading, state hash and root recomputation, rollback and fork detection, head expiry.
- Chain proof (`tensorseed_catalog::anchor`): `ts/v1/file-head` anchor verification, DataLayer Merkle path folding to the root, store singleton puzzle hash and coin id computation, and the grace window logic.
- Manifest validation and canonical JSON (`tensorseed-core`).

Crate split needed first. `tensorseed-core` is already almost portable (serde, sha1, sha2, hex), but its `verify` module uses the filesystem and threads; it moves behind a default `fs` feature. `tensorseed-catalog` mixes pure logic with I/O (`reqwest`, `tokio`, `object_store`, `scrypt`, `getrandom`); the pure parts (`minisign` verify only, `signed`, the `ChainState` part of `file`, the proof and puzzle parts of `anchor`, `mirrors` parsing) move into a new `tensorseed-verify` crate with no async runtime, no network, and no OS randomness (verification needs none; `getrandom` with the `wasm_js` backend only if key generation is ever wanted in the browser, which it is not). `tensorseed-catalog` then re-exports from it, so the CLI is unchanged. A thin `tensorseed-wasm` crate (`cdylib`, `wasm-bindgen`) exposes a small API: `verify_head`, `apply_delta`, `load_snapshot`, `verify_chain_proof`, `coin_id`, `check_coin_record`, `parse_manifest`. Builds use `wasm-pack` or `wasm-bindgen-cli` with `wasm-opt`; a CI job builds the module so portability regressions are caught early. `tensorseed-torrent` (bencode and metainfo parsing, no `engine` feature) can follow later to show info hashes and check `.torrent` files against manifests.

**Coin lookup from the browser.** The only network trust is the same as 6.14: read only full node RPC compatible endpoints answer whether the store coin exists and whether it is spent (`get_coin_record_by_name`). The explorer calls them with `fetch`.

- CORS: an endpoint must answer cross origin `POST` with `Content-Type: application/json`, which needs a preflight. Endpoints that do not send `Access-Control-Allow-Origin` cannot be used directly; the fallback is a tiny stateless relay (a Cloudflare Worker on the free tier) that forwards only `get_coin_record_by_name` and `get_blockchain_state` to a fixed allowlist. A relay is trusted no more than the endpoint behind it, and the UI shows which path was used.
- Endpoints: a configurable list, defaulting to the same values as `chia.coin_api_urls` (today `https://api.coinset.org`), with room for more public endpoints and a user supplied URL (for example a personal full node behind an HTTPS proxy with CORS enabled). Testnet endpoints (for example `https://testnet11.api.coinset.org`) are only used for testnet stores.
- Modes: `strict` (default), `warn`, and `off`, with exactly the CLI semantics. Strict refuses to show a head the chain does not anchor; warn shows it with a banner; off skips the coin lookup and says so. All endpoints that answer must agree; unreachable endpoints are skipped, and none answering is reported as "chain unreachable" (strict then shows the last verified state from local storage, clearly marked as such).
- The highest accepted revision and root are kept in `localStorage` (or IndexedDB), so the browser refuses rollbacks across visits like the CLI does.

**Pinned values.** The publisher key and store id are compiled into the page and shown on every view; a "use another catalog" form accepts a different key, store id, and base URL for third party catalogs. The form shipped in 0.2.0, together with multi-catalog subscription in the client (6.15).

**Views.**

- Catalog: name, revision, root, head expiry, publisher key, store id, chain status (anchored revision, coin id, spent or unspent, which endpoints answered, grace window state).
- Model list: repos with latest revision, license, size, and takedown state; search and filters by org, type, and license class.
- Revision: the manifest with every file (path, size, SHA-256, pickle flag), license and attribution text, the `hf_commit` with a link to that commit on the Hub, the publication time, and the signature status.
- Distribution: torrent file links, magnet links, info hashes (v1 and v2), webseeds from the manifest, and mirrors from the signed `mirrors.toml`, each with a reachability probe (HEAD request) where CORS allows.
- Seed health, where available, labeled as unverified and best effort: optional public health summaries that volunteers choose to expose (a reduced `ts.serve.health/1` behind their own HTTPS proxy, opted in through `mirrors.toml`), and tracker scrape counts through an HTTPS tracker or the relay. Browsers cannot speak UDP or the DHT, so swarm size seen from the browser is a lower bound, and health numbers are self reported.

**Phase 2 (optional): download in the browser.** WebTorrent plus HTTP webseeds and mirrors, verifying every file against the manifest SHA-256 before offering it for saving.

- Browser peers only speak WebRTC; native clients (librqbit, libtorrent) speak TCP and uTP. Unless enough hybrid clients join the WebRTC swarm, HTTP webseeds and the R2 or volunteer mirrors carry most bytes, and the explorer must work with zero WebRTC peers.
- Large files: streaming to disk with the File System Access API (`showSaveFilePicker`, writable streams) works in Chromium based browsers; Firefox and Safari lack it, so the fallback is the origin private file system or a Service Worker streamed download, both with quota and size limits that rule out multi gigabyte files on some browsers. Hashing runs in a Web Worker in chunks (SHA-256 from the WASM module) so the page stays responsive; a file is only marked good when its hash matches.
- Resume needs persisted partial state per file; the first version may restart failed files.

**Phase 3 ideas (explicitly deferred).**

- WalletConnect with Sage for optional tips to seeders. Risks: wallet connection phishing look alikes, tip addresses that must themselves be signed (for example in `mirrors.toml`), tax and money transmission questions, and incentives that reward claimed rather than measured seeding.
- A volunteer mirror registry as per volunteer DataLayer stores, aggregated by the explorer. Risks: spam and sybil entries, cost and complexity for volunteers (an XCH balance and a wallet), and liveness claims nobody verifies; the signed publisher `mirrors.toml` stays authoritative.
- Curation voting (what to mirror next). Risks: sybil voting, brigading, and legal exposure for content picked by vote; the publisher remains responsible for what the catalog lists.

**Non goals.** Storing model bytes on chain; paid downloads or any paywall; accounts or tracking; publishing from the browser (publisher keys never enter a web page).

**Security notes.**

- Strict Content Security Policy: `default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; connect-src` limited to the catalog base URLs, mirrors, configured coin endpoints, and the relay; `frame-ancestors 'none'`; `base-uri 'none'`; `form-action 'none'`. No inline scripts.
- No third party scripts, fonts, analytics, or CDNs; all JS and WASM is served from the same origin with Subresource Integrity hashes in the HTML, and the build is reproducible so anyone can compare hashes with a local build.
- Bootstrap limit: whoever serves the page controls the code that runs. SRI and reproducible builds let users check a deployment, and the page can be run from a local copy or any other host. The catalog data itself never needs to be trusted from the host.
- Everything fetched (catalog files, `mirrors.toml`, torrents, coin records, health) is treated as untrusted input: size limits as in the CLI, verified before display, and rendered as text (no HTML from data).

**Milestones.**

1. Crate split: `tensorseed-verify` without I/O, `fs` feature in `tensorseed-core`, CLI unchanged, CI builds `wasm32-unknown-unknown`.
2. `tensorseed-wasm` bindings and test vectors shared with the native tests (same fixtures, same results).
3. Read only explorer: catalog, model list, revision, and distribution views with strict chain checking; CSP, SRI, reproducible build; deploy to Pages.
4. Endpoint list UI, relay Worker if needed, rollback memory, seed health (opt in).
5. Phase 2 prototype: verified browser download from webseeds and mirrors, WebTorrent as an extra source.

**Tooling.** The explorer UI is Svelte 5 with TailwindCSS and DaisyUI, built with Vite and pnpm (`pnpm dlx wrangler pages deploy` for Pages). All three UI tools are compile-time only: the published site is static HTML, JS, and CSS, with no runtime loaded from another origin and no CDN for scripts, styles, or fonts. Prefer extracted stylesheets so the CSP can stay `style-src 'self'` without `'unsafe-inline'`. Use system fonts, or a self-hosted font in the same build. The verification core is a WASM module compiled from the existing Rust crates (`tensorseed-verify` / `tensorseed-wasm` as above), not a TypeScript reimplementation. The UI calls into that module; the two layers are not alternatives.

**Open questions, resolved for 0.2.0 (see section 18).**

1. `https://api.coinset.org` sends `Access-Control-Allow-Origin: *`, allows `GET, POST, DELETE, OPTIONS`, and allows the `Content-Type` request header (checked with a browser-style OPTIONS preflight and a POST on 2026-11-13). The MVP talks to it directly from the page. A tiny relay Worker remains a fallback only for endpoints that do not send CORS headers, not the default path.
2. The UI is Svelte 5 with TailwindCSS and DaisyUI, all build-time and self-hosted, built with pnpm. The verification core is the WASM module from the existing Rust crates (18.2). No third party scripts, fonts, analytics, or CDNs at runtime.
3. Seed health stays opt in through the signed `mirrors.toml`. No separate volunteer list in 0.2.0.
4. The 0.2.0 explorer is read only. Browser downloads, if added later, start with webseeds and mirrors only. WebTorrent is deferred: browsers cannot speak TCP or uTP, so it would be a second swarm with little overlap.
5. The explorer is its own Cloudflare Pages project at `explore.tensorseed.dev`, not a path on tensorseed.dev, so its CSP `connect-src` can stay limited to catalog bases, mirrors, and coin endpoints.

## 9. CLI

Single binary `tensorseed`.

| Command | Purpose | Status |
|---|---|---|
| `doctor [--json] [--offline] [--timeout SECS] [--min-free-gib N] [--no-whoami]` | Check config, pinned publisher key, each followed catalog (reachable, head signature, Chia anchor), the published mirror list and mirror reachability, the Hugging Face token source (never the token), storage credentials (variable names only), torrent and `serve` ports, disk space, and writable download, DHT, and state paths. Each check is ok, warn, or fail; `--json` prints a `ts.doctor/1` report; exit 1 when any check fails. | done |
| `catalog keygen [--out-dir] [--name] [--no-password] [--force]` | Write a minisign compatible key pair; the secret key is scrypt encrypted with a password from `TENSORSEED_KEY_PASSWORD` or a prompt. | done |
| `catalog create` | File: write `ts/v1/catalog` as revision 1. Chia: `create_data_store` and print the store id. | done |
| `catalog info [--no-wait]` | Revision or generation, root, entries, sources, publisher. | done |
| `catalog add-mirror --url ... [--amount] [--fee]` | Advertise a DataLayer mirror (Chia only; the file backend uses `mirror publish`). | done (mocked RPC) |
| `mirror add [URL] [--name] [--provider] [--priority] [--magnet] [--label] [--pubkey] [--disabled]`, `mirror remove NAME\|URL` | Edit the local `mirrors.toml` (6.12). | done |
| `mirror list [--offline]` | Refresh the published list and print the merged mirror ranking. | done |
| `mirror publish [--file]` | Sign a mirror list and write `<catalog>/mirrors.toml` (+ `.minisig`) to every storage target. | done |
| `catalog export --out FILE [--backend chia\|file] [--catalog NAME]` | Write every signed entry to a backend neutral `ts.export/1` bundle (6.10), for the default catalog or a subscribed one. | done |
| `catalog follow-list create --name NAME --out FILE [--catalog NAME]...`, `catalog follow-list sign FILE [--rev N] [--key FILE]` | Write a `ts.follow-list/1` list from catalogs you follow; sign it (sets `issued_at`, raises `rev` past the last signature, writes `FILE.minisig`) (6.16). | done |
| `catalog follow-list verify SOURCE --pubkey KEY [--sig] [--json]`, `catalog follow-list follow SOURCE\|NAME [--pubkey KEY] [--sig] [--yes] [--allow-key-change]`, `catalog follow-list unfollow NAME [--keep-catalogs]` | Verify a list from a URL or file; follow it (show the `[[catalogs]]` changes, write them with `--yes`, refuse rollbacks and forks); stop following it (6.16). | done |
| `catalog import FILE [--backend chia\|file] [--dry-run]` | Verify a bundle against the pinned key and publish its entries unchanged as one generation (6.10). | done |
| `catalog resign-head`, `catalog snapshot` | File backend: re-sign `head.json` with a fresh expiry; write a snapshot now. Neither needs a chain transaction. `resign-head --allow-expired-head` recovers after the published head expired (section 6.8, expired-head recovery). | done |
| `catalog anchor` | Publisher: make the Chia store anchor the current file catalog revision (all entries plus `ts/v1/file-head` in one generation, only if anything changed) and upload `chain-proof.json` (6.14). | done (mocked RPC) |
| `catalog chain-status [--no-wait]` | Check the file catalog against the Chia store and print proof, root, coin, and endpoints; exit 1 on a mismatch (6.14). | done |
| `publish <repo_id> [--type] [--revision <commit>] [--allow-license ID]...` | Run the harvest pipeline for exactly one repo (policy, verified download, torrent, signed entry, uploads), on the watchlist or not. | done |
| `sync` | Publish every target in config. | stub |
| `harvest [--watch] [--dry-run] [--only ...] [--status] [--allow-license ID]...` | Watchlist driven mirroring from the Hub (section 13). | done |
| `pull <repo_id>[@commit] [--out DIR] [--from-hf\|--manifest-file\|--manifest-url] [--jobs N] [--allow-pickle] [--allow-gated] [--allow-license ID]... [--no-hf-fallback] [--retry-dead-mirrors] [--no-wait] [--ignore-tombstone] [--swarm\|--no-swarm\|--swarm-only] [--peer HOST:PORT] [--seed-after DURATION]` | Download and verify (8.2). Swarm first by default; HTTP mirrors and the Hub are failover. `--no-swarm` skips the swarm; `--swarm` is a compatibility alias; `--swarm-only` never uses HTTP or the Hub (exit 3 if the swarm does not deliver a file). `--retry-dead-mirrors` ignores cooldown marks on HTTP origins and clears them on success. | done |
| `verify <dir\|repo_id[@commit]> [--repo] [--dir] [--hf] [--manifest-file] [--strict] [--threads N]` | Re-hash a local copy; exit 3 on mismatch. | done |
| `list [--filter] [--commercial] [--commercial-serving MARK]... [--json] [--no-wait] [--catalog NAME]` | List catalog entries (from `index` keys) with their commercial serving mark (11.1). `--commercial` keeps `allowed` and `restricted`; `--json` prints `ts.list/1`. | done |
| `show <repo_id>[@commit] [--revision]` | Print a manifest; the commercial serving mark goes to stderr. | done |
| `serve-inference <dir\|repo_id[@commit]> [--dir] [--runtime auto\|llama-cpp\|vllm] [--file GGUF] [--model-id ID] [--host] [--port] [--public-url URL] [--i-have-rights] [--print-command] [--ready-timeout SECS] [-- ARGS]` | Verify a local copy against the signed manifest, gate on the license, start an OpenAI compatible runtime, wait for `/v1/models`, and write `ts.served-weights/0` or, with `--sign`, a `ts.served-weights/1` claim (19.1). | done (0.3.0) |
| `jobs [--show ID] [--clear ID]` | Inspect resumable download jobs. | done |
| `seed [--dir DIR]... [--for DURATION] [--serve-catalog]` | Seed published revisions or pulled directories in place; `--serve-catalog` also serves the local catalog files on `serve.http_listen` (8.3). | done |
| `serve [--for DURATION] [--serve-catalog] [--http ADDR] [--health ADDR\|off] [--fetch\|--no-fetch] [--dir DIR]... [--sync-interval SECS]` | Long running seeder: catalog loop, selection rules, takedowns, budget, auto fetch, HTTP webseed, catalog mirror, health endpoint, port mapping (8.3). | done |
| `takedown <repo_id> --reason ... [--revisions ...] [--delete-webseed]` | Write a tombstone, optionally delete webseed objects on every storage target. | stub |
| `gui [TARGET] [--type model\|dataset] [--print-command]` | Open Tensorseed Desktop, optionally at an entry (`org/name`) or a `tensorseed://` link; exit 1 with where it looked and the download link if it is not installed (19). | done (0.3.0) |
| `hf login` / `hf logout` / `hf status` | Save, forget, or check a Hugging Face token without printing it. Also reuse a token already saved by `hf auth login`. | done (0.2.0) |

Exit codes: 0 success, 1 error, 2 not implemented yet, 3 verification or download failure.

Additional scaffold command: `config show` prints the effective merged configuration (secrets are never stored in it).

Global flags: `--config`, `--log-format json|pretty`, `-v`.

---

## 10. Configuration (TOML, loaded with figment; env overrides `TENSORSEED_*`, nested keys split on `__`)

```toml
[general]
state_db = "~/.local/share/tensorseed/state.sqlite"
download_dir = "~/Downloads/tensorseed"  # pull default: <download_dir>/<org>/<name>; unset: tensorseed under the user's Downloads folder
staging_dir = "/srv/tensorseed/staging"
seed_dir = "/srv/tensorseed/seed"
keep_local_seed = true
max_concurrent_downloads = 2

[catalog]
backend = "chia"                 # "chia" | "file"; see sections 6.0 and 6.8
name = "tensorseed"              # logical catalog name, bound into every entry signature
publisher_pubkey = ""            # pinned minisign public key ("RW..."), same for every backend
# publisher_seckey_file = "~/.config/tensorseed/publisher.key"   # only needed to publish
# chain_check = "strict"         # "strict" | "warn" | "off"; unset: strict with a chia.catalog_store_id, else off (6.14)

[chia]
rpc_url = "https://localhost:8562"
ssl_cert = "~/.chia/mainnet/config/ssl/data_layer/private_data_layer.crt"
ssl_key = "~/.chia/mainnet/config/ssl/data_layer/private_data_layer.key"
catalog_store_id = ""            # set by `catalog create`
fee_mojos = 0
confirm_poll_secs = 20
confirm_timeout_secs = 1800
catalog_mirror_urls = []         # public URLs of DataLayer HTTP server (port 8575)
mirror_amount_mojos = 0
chain_source = "light"           # chain check proof source: "light" (chain-proof.json) | "datalayer" (own node)
coin_api_urls = ["https://api.coinset.org"]   # read only full node RPC compatible endpoints (6.14)
chain_grace_blocks = 192         # accept the previous anchored revision this long after the store moved on

[file]
base_url = "https://catalog.tensorseed.dev/"   # head.json, deltas/, snapshots/ (+ .minisig)
mirror_urls = []                 # any static host carrying the same files
state_dir = "~/.local/share/tensorseed/catalog"
snapshot_every = 64              # full snapshot every N revisions
head_ttl_secs = 604800           # head expires after 7 days unless re-signed
torrent = true                   # also publish each snapshot as a torrent

[huggingface]
endpoint = "https://huggingface.co"
token_env = "HF_TOKEN"              # name of the env var, never the token
token_file = ""                     # or a chmod 600 file; inline `token =` is rejected
# Then: tensorseed hf login file, then the Hugging Face CLI stored token

[torrent]                        # section 7.1
create = true                    # build a torrent for every harvested revision
hybrid = true                    # v1+v2; the built-in engine needs hybrids
piece_length = 0                 # 0 = auto: 4 MiB, doubled to at most 16384 pieces, max 64 MiB
trackers = []                    # http(s):// or udp:// announce URLs
listen_addr = "0.0.0.0"
listen_port = 6881
upload_limit_kbps = 0            # 0 = unlimited
dht = true
lsd = false                      # BEP 14 local discovery
peers = []                       # "host:port" peers to dial (your seed boxes)
pull_swarm = true                # pull uses the swarm when the manifest has a torrent
swarm_no_peer_secs = 30          # fall back to HTTP if no peer connects (0 = disable)
swarm_stall_secs = 60            # fall back to HTTP if no byte progress (0 = disable)
swarm_timeout_secs = 600         # overall cap on the swarm pass, then HTTP fills the rest
download_limit_kbps = 0          # pull and seed; 0 = unlimited
max_peers_per_torrent = 0        # 0 = 128 (librqbit default); no global connection cap
utp = false                      # uTP for pull and seed (serve: serve.utp)
proxy_url = ""                   # socks5:// or socks5h:// for outgoing peer connections
bind_interface = ""              # e.g. "wg0"; Linux and macOS only
concurrent_init_limit = 0        # 0 = 3
torrent_upload_limit_kbps = 0    # per torrent; 0 = unlimited
torrent_download_limit_kbps = 0
seed_ratio_limit = 0.0           # 0 = no limit
seed_time_limit = ""             # "" = no limit; 30m, 12h, 7d
seed_limit_action = "pause"      # or "remove"; files are never deleted

[torrent.alt_speed]              # scheduled caps, local wall clock time
enabled = false
upload_limit_kbps = 0
download_limit_kbps = 0
# [[torrent.alt_speed.window]]   # days: mon..sun, weekdays, weekends, all
# days = ["weekdays"]
# start = "09:00"
# end = "17:00"                  # before start: overnight; "24:00" ends at midnight

[fetch]
dead_mirror_cooldown_secs = 3600 # skip a dead HTTP origin this long; 0 disables persistence
source_order = ["swarm", "hub", "mirrors"]  # no duplicates; --no-swarm / --swarm-only still apply

[verify]                         # checking signed seller responses (0.3.1)
max_skew_secs = 300              # timestamp window either way, 1 to 604800; --max-skew overrides

[storage]
local_dir = "~/.local/share/tensorseed/publish"   # always written; the seeder serves it
local_public_base_url = ""       # set if a web server exposes local_dir (makes it a webseed)
local_priority = 100
# [[storage.target]]             # optional, repeatable: name + provider + fields (10.1)

[mirrors]                        # 6.12
file = "~/.config/tensorseed/mirrors.toml"
fetch_published = true

[backup.sia]
enabled = false
renterd_url = "http://localhost:9980"
password_env = "RENTERD_PASSWORD"

[policy]
license_allowlist = ["apache-2.0", "mit", "bsd-3-clause", "bsd-2-clause", "cc-by-4.0", "cc0-1.0", "openrail", "openrail++"]
attribution_licenses = ["llama3", "llama3.1", "llama3.2", "llama3.3", "gemma"]   # allowed only with attribution handling
allow_gated = false
allow_pickle_formats = false

[[targets]]
repo = "org/name"
type = "model"
include = ["*.safetensors", "*.json", "LICENSE*", "README.md"]
exclude = []

[serve]                          # section 8.3; [seed] is superseded and ignored
data_dir = "~/.local/share/tensorseed/serve"
dirs = []
sync_interval_secs = 300
select = ["*"]
exclude = []
select_watchlist = false
types = []
license_classes = []
latest_only = true
max_bytes = 0                    # disk budget (0 = unlimited)
max_revision_bytes = 0
fetch = false
fetch_swarm = true
prune = true
upload_limit_kbps = 0            # 0 = torrent.upload_limit_kbps
download_limit_kbps = 0
utp = true
port_mapping = false             # NAT-PMP / UPnP IGD; opens a router port
port_mapping_lease_secs = 3600
http_listen = ""                 # e.g. "0.0.0.0:8080" (webseed layout)
http_upload_limit_kbps = 0
serve_catalog = false
health_listen = "127.0.0.1:6880"
check_timeout_secs = 3600
alt_speed = true                 # follow [torrent.alt_speed]
# seed_ratio_limit = 2.0         # unset: torrent.seed_ratio_limit
# seed_time_limit = "30d"        # unset: torrent.seed_time_limit
# seed_limit_action = "pause"    # unset: torrent.seed_limit_action

# [inference]                    # serve-inference (19.1); absent: defaults, and doctor skips it
# llama_server = ""              # "" = llama-server on PATH
# vllm = ""                      # "" = vllm on PATH
# host = "127.0.0.1"             # an IP address; keep loopback behind a TLS proxy
# port = 8090
# llama_server_args = []
# vllm_args = []
# api_key_env = ""               # env var with an upstream key, passed as LLAMA_API_KEY / VLLM_API_KEY
# ready_timeout_secs = 600
# receipts = "both"              # "both", "v1", or "v2" (0.4.0)
# stream_usage = "off"           # "off" or "inject" (0.4.0)

[harvest]                        # section 13
repos = []                       # ids or { id = "org/name", allow_license = ["other"] }
authors = []
tags = ["safetensors"]
min_downloads = 1000
max_repo_bytes = 0
disk_budget_bytes = 0
allow_gated = false
takedown = []
```

Secrets are only read from environment variables or a file outside the repo; never stored in the TOML. The publisher key password comes from `TENSORSEED_KEY_PASSWORD` or an interactive prompt. Default config path: `~/.config/tensorseed/tensorseed.toml` on Unix, or `%APPDATA%\tensorseed\tensorseed.toml` on Windows (override with `--config` or `TENSORSEED_CONFIG`). Default data directories are `~/.local/share/tensorseed/` on Unix and `%LOCALAPPDATA%\tensorseed\` on Windows. An example lives at `config/tensorseed.example.toml` in the repository.

---

### 10.1 Storage

Object storage is optional. Everything the publisher writes (signed catalog files under `<catalog name>/`, harvested model files under `t/<content name>/`, signed manifests under `manifests/`, the published mirror list) always goes to `storage.local_dir`, seeding works from those local files, and nothing needs an account anywhere. Exposing that directory with any static web server and setting `local_public_base_url` turns it into a webseed and a catalog source.

Remote copies are named, repeatable `[[storage.target]]` blocks. Each has a unique `name` and a `provider`, one of `r2`, `b2`, `vultr`, `wasabi`, `minio`, `aws`, `s3`, `http`, `torrent`, `local`. Several blocks may use the same provider, so one operator can run several buckets, regions, or accounts. Common fields, with defaults:

| Field | Default | Meaning |
|---|---|---|
| `enabled` | `true` | Disabled blocks are ignored entirely (kept for later). |
| `priority` | `100` | Webseed and mirror order; lower is tried first. Manifest webseeds count as 100, `local_public_base_url` uses `local_priority`. |
| `upload` | `true` | Publish writes to this target. `false`: only advertise `public_base_url` (a bucket filled by replication or another process). |
| `public_base_url` | empty | Public URL serving the target's root: `<url>t/` becomes a webseed, `<url>` a catalog mirror. Empty: upload only (cold copy). |
| `bucket`, `prefix` | empty | S3 family: bucket (required) and key prefix. |
| `path_style` | per provider | `true` for everything except `aws`. |
| `access_key_env`, `secret_key_env` | `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | The names of the environment variables holding credentials, e.g. `access_key_env = "TS_R2_KEY"`. Secrets never go in the file; a value that does not look like a variable name is rejected at load time. |
| `endpoint` | derived | Overrides the derived endpoint for any S3 provider. |

Provider fields and derived endpoints (checked against each provider's documented S3 endpoint format). Prices change; the notes are qualitative on purpose, check current terms:

| `provider` | Fields | Derived endpoint and region | Notes |
|---|---|---|---|
| `r2` | `account_id` or `account_id_env` | `https://<account>.r2.cloudflarestorage.com`, region `auto` | No egress fees. |
| `b2` | `region` (required, e.g. `us-west-004`) | `https://s3.<region>.backblazeb2.com` | Low storage price; free egress up to 3x average stored data, unlimited through partner CDNs such as Cloudflare (Bandwidth Alliance). https://www.backblaze.com/cloud-storage/pricing |
| `vultr` | `region` (location id, default `ewr1`) or `hostname` | `https://<region>.vultrobjects.com` | Flat monthly plans that bundle storage and transfer. https://docs.vultr.com/products/storage/object-storage/faq.md |
| `wasabi` | `region` (default `us-east-1`) | `https://s3.<region>.wasabisys.com` | No egress fees while monthly egress stays at or below stored volume; 90 day minimum storage duration on pay as you go. https://wasabi.com/product-terms |
| `minio` | `endpoint` (default `http://localhost:9000`) | as given, region `us-east-1` | Your own hardware; plain HTTP allowed. |
| `aws` | `region` (required) | AWS default endpoint, virtual hosted addressing | Egress is billed. |
| `s3` | `endpoint` (required), `region` (default `us-east-1`) | as given, path style unless `path_style = false` | Any other S3 compatible service (Garage, Ceph, Storj gateway, ...). |
| `local` | `dir` (required) | none | A second directory: another disk, an NFS or SMB mount. |
| `http` | `public_base_url` (required) | none | A host something else fills (rsync, a CDN pull zone); advertised, never uploaded. |
| `torrent` | none | none | A seeding root: `tensorseed seed` serves every revision under `<dir>/t/` (default `storage.local_dir`). Takes only `dir`, `enabled`, and `priority`. Publishing does not write to it; point `dir` at a copy kept by another target (for example a `local` target on a NAS). |

**Publish** writes every object to `local_dir` and then to every target with `enabled = true` and `upload = true`; a write counts only when every target accepted it, so a failed target fails the publish and a rerun retries (writes are idempotent). **Pull** builds one source list per file: manifest webseeds, `local_public_base_url`, every enabled target's `public_base_url`, `file.mirror_urls`, and the mirror lists of 6.12, sorted by `priority` (stable, deduplicated by URL), with the Hub last unless `--no-hf-fallback`. A failing source moves on to the next one; every byte is still hash checked.

Multi-provider example (the full commented version, with every block disabled so the default stays local only, is in `config/tensorseed.example.toml`):

```toml
[storage]
local_dir = "/srv/tensorseed"
local_public_base_url = "https://seed.example.org/"
local_priority = 50

[[storage.target]]                 # primary: R2, zero egress
name = "r2-primary"
provider = "r2"
account_id_env = "TS_R2_ACCOUNT_ID"
bucket = "tensorseed"
priority = 10
public_base_url = "https://models.example.org/"
access_key_env = "TS_R2_KEY"
secret_key_env = "TS_R2_SECRET"

[[storage.target]]                 # second R2 account, cold copy (no public URL)
name = "r2-backup"
provider = "r2"
account_id = "0123456789abcdef0123456789abcdef"
bucket = "tensorseed-backup"
access_key_env = "TS_R2B_KEY"
secret_key_env = "TS_R2B_SECRET"

[[storage.target]]                 # B2 in the US
name = "b2-us"
provider = "b2"
region = "us-west-004"
bucket = "tensorseed"
priority = 20
public_base_url = "https://f004.backblazeb2.com/file/tensorseed/"
access_key_env = "TS_B2_KEY_ID"
secret_key_env = "TS_B2_APP_KEY"

[[storage.target]]                 # B2 in the EU, filled by bucket replication
name = "b2-eu"
provider = "b2"
region = "eu-central-003"
bucket = "tensorseed-eu"
upload = false
priority = 30
public_base_url = "https://f003.backblazeb2.com/file/tensorseed-eu/"

[[storage.target]]
name = "vultr-sjc"
provider = "vultr"
region = "sjc1"
bucket = "tensorseed"
public_base_url = "https://tensorseed.sjc1.vultrobjects.com/"
access_key_env = "TS_VULTR_KEY"
secret_key_env = "TS_VULTR_SECRET"
```

The S3 client is `object_store` (section 12): custom endpoints, path style or virtual hosted addressing, and multipart uploads (files of 32 MiB and up go in 16 MiB parts).

---

## 11. Licensing policy

1. **Record:** every manifest stores the HF license tag, a normalized SPDX id where one exists, the license class (`open`, `attribution`, `restricted`, `unknown`), whether the repo was gated upstream, and the repo's license files (which are always mirrored).
2. **Default allowlist:** only `open` licenses are published by default (see `policy.license_allowlist`). Unknown or missing license means skip.
3. **Attribution-style licenses (Llama-style):** the Llama 3.1 Community License allows redistribution if you include a copy of the agreement, keep the required "Notice" text file, and prominently display "Built with Llama" (https://github.com/meta-llama/llama-models/blob/main/models/llama3_1/LICENSE). These are allowed only when listed in `attribution_licenses`; the publisher then (a) mirrors the license and notice files, (b) sets `license.attribution` in the manifest to the required text, and (c) `pull` writes the license and NOTICE into the output directory and prints the attribution. The catalog explorer displays "Built with Llama" for those entries.
4. **Gated repos:** "gated" is an HF access setting, not a license term. Gated repos are skipped unless `allow_gated = true` and the license class is `open` or `attribution`. Prior art (LLM Torrents) chooses never to rehost gated weights; we default to the same.
5. **Restricted / non-commercial / no-redistribution licenses:** never published by default.
5a. **Explicit overrides:** a publisher who holds the rights (typically their own repo tagged `license: other`) can accept one license id for one run with `--allow-license <id>` on `harvest` or `publish`, or for one repo with a watchlist entry `{ id = "org/name", allow_license = ["other"] }`. Overrides lift only the license refusal: gated, private, disabled, takedown, and tombstone rules still apply, the default allowlist is unchanged, and the manifest keeps the honest class (an overridden `other` is recorded as `unknown`, never `open`). On `pull` the flag only silences the "would not be published" warning, since personal downloads are never refused for license.
6. **Takedown process:** a published contact address in `CatalogInfo.publisher.contact` and a policy URL. On a valid request: write a `Tombstone` (one generation), delete webseed objects on every storage target, stop seeding on publisher nodes. `harvest` never fetches repos on its takedown list (`harvest.takedown`, `harvest.takedown_file`) or tombstoned in the catalog. Seed daemons honor tombstones by default and stop seeding. Limits are stated publicly: past DataLayer history and existing swarm copies cannot be recalled.


### 11.1 Commercial serving marks

Separate from the publishing policy above (which is about redistribution), clients derive whether a model may be served to paying users. The value is computed from fields the catalog already signs: `license_spdx` in index entries, and `license.spdx`, `license.hf_tag`, and `license.class` in manifests. It is never stored in the catalog, so no schema, signature, or older client is affected, and an improved table needs only a client update.

- Values: `allowed` (permissive, no field of use limits), `restricted` (commercial use with conditions; a note names the main ones, for example the Llama licenses' 700M monthly active user clause and Acceptable Use Policy, the Gemma Prohibited Use Policy, OpenRAIL use restrictions, AGPL network source duties), `forbidden` (non-commercial or research only), `unknown` (missing, `other`, custom, or not in the table).
- One table, `LICENSE_TABLE` in `tensorseed-core` (`commercial.rs`), keyed by lowercase Hugging Face license id. Ids not in it fall through to a non-commercial rule (an `nc` part, or naming non-commercial or research use: `forbidden`) and then to `unknown`. The license class only adds context to an `unknown` note.
- Surfaces: `list` (text, `--commercial`, `--commercial-serving`, and `ts.list/1` JSON with `commercial_serving` and `commercial_note`), `show` (stderr), the explorer and the shared `EntryList` (badge and filter, through the wasm `commercial_serving` binding), Desktop (`EntryView.commercial`), and the `serve-inference` license gate.
- Every surface states that the marks are derived from the license id only and are not legal advice.

---

## 12. Rust crates

| Need | Crate | Notes |
|---|---|---|
| Async runtime | `tokio` | multi-thread |
| HTTP + DataLayer RPC | `reqwest` with `rustls-tls` | client cert (mTLS) for port 8562 |
| HF Hub | plain `reqwest` (decided) | `hf-hub` 1.0 was rejected: it pulls `hf-xet` (over 550 crates) and is built around the HF cache layout; we need raw tree hashes, our own layout, streaming verification, and resumable jobs. Xet files still download through resolve URLs. |
| Serialization | `serde`, `serde_json` | canonical JSON helper (sorted keys) |
| Hashing / hex | `sha2`, `hex` | streaming SHA-256 |
| Signatures | `ed25519-dalek` 3.x, `blake2`, `base64` | minisign compatible format (6.9); BSD-3-Clause and MIT/Apache-2.0, pass `deny.toml` |
| CLI / config | `clap` (derive), `figment` + `toml` | |
| Errors / logs | `thiserror`, `anyhow`, `tracing`, `tracing-subscriber` | |
| State | `rusqlite` with bundled SQLite (decided) | synchronous, small, no async pool needed for a CLI; jobs, files, and harvest records in `general.state_db` |
| S3 compatible upload (any provider) | `object_store` 0.14, `aws` feature (decided) | Apache Arrow project, MIT/Apache-2.0; custom endpoints, path style, multipart; shares `reqwest` 0.13. `aws-sdk-s3` rejected as much heavier; `rust-s3` pulls an older `reqwest` (0.12). |
| Key encryption / prompts | `scrypt`, `getrandom`, `rpassword` | minisign compatible encrypted secret keys (libsodium scrypt parameters) |
| Test HTTP mocks | `wiremock` (dev only) | every network test runs against local mock servers |
| BitTorrent engine | `librqbit` 9.1 (decided in M0), feature `engine` of `tensorseed-torrent` | Apache-2.0, passes `deny.toml`, about 110 extra crates. Seeds and downloads the v1 side of hybrid torrents; no v2 only torrents, `btmh` only magnets, or webseeds (spike results). One advisory ignored with a reason (RUSTSEC-2026-0293, `ringbuf` via `librqbit-utp`, unreachable for `u8`). Retest when https://github.com/ikatson/rqbit/issues/546 closes. |
| Torrent creation and parsing | our own (`tensorseed-torrent`: `bencode`, `merkle`, `metainfo`) | BEP 52 v2 and hybrid, deterministic, byte identical to libtorrent 2.x; only `sha1`, `sha2`, `hex`. |
| BitTorrent fallback engine | libtorrent-rasterbar 2.x (BSD-3-Clause) via a sidecar or bindings (`libtorrent-sys`, `lt-rs`, MIT) | Not used now: a native C++ and Boost dependency breaks the single static binary. Revisit if v2 only swarms or `btmh` only magnets matter. |
| Chia (optional, direct chain work) | `chia-wallet-sdk` / `chia-sdk-driver` with `chip-0035` | For delegated writers or reading the store without a full Python node. M1 uses the official DataLayer RPC instead. |

There is no official Rust DataLayer daemon; M1 talks to the Python `chia data` service over RPC.

### 12.1 Workspace layout

| Crate | Role |
|---|---|
| `tensorseed-core` | Manifest and catalog JSON types, key builders (`ts/v1/...`), canonical JSON, streaming SHA-256, shared errors. No network code. |
| `tensorseed-hf` | Hugging Face API client (repo info, paginated tree, listings, resolve URLs, backoff) and the license and gated policy. |
| `tensorseed-fetch` | Verified, resumable, parallel HTTP downloads with source fallback and SQLite job state. |
| `tensorseed-catalog` | `CatalogBackend` trait and backends. `minisign` (signature format and key files), `signed` (`SignedEntry`), `chia` (DataLayer RPC over mTLS with `reqwest` + rustls), `file` (signed static files, hash chain, HTTPS sync), `sink` (local directory and S3 targets), `export` (bundles). |
| `tensorseed-torrent` | BEP 52 v2 and hybrid torrent creation and parsing in pure Rust (BEP 19 `url-list`, magnets, Merkle verification), and the librqbit swarm engine (seed in place, download with peers). |
| `tensorseed-serve` | Building blocks of `serve`: BEP 19 HTTP file serving with ranges and the catalog mirror route, the health document and endpoint, NAT-PMP and UPnP IGD port mapping, selection rules, a shared rate limiter. |
| `tensorseed-cli` | The `tensorseed` binary: clap commands, figment config, tracing setup, pull, verify, harvest, seed, and the `serve` loop. |

MSRV is Rust 1.87 (needed by a patched dependency for RUSTSEC-2026-0385).

---

## 13. Harvest mode

`tensorseed harvest` mirrors repos from the Hub automatically while it is available. One pass by default; `--watch` repeats every `harvest.poll_interval_secs` (daemon mode); `--dry-run` prints the plan without downloading; `--only <ids>` limits a run; `--status` lists finished and failed revisions.

**Watchlist** (`[harvest]`): explicit `repos` (models) and `datasets` (with `include_datasets`), plus discovery rules: `authors` (users or orgs, listed by downloads, at most `max_per_author` each), `tags` (all required), and `min_downloads`. Explicit repos skip the discovery rules, but every candidate passes the same gates.

**Per candidate, in order:**

1. Takedown list (`takedown`, `takedown_file`): never fetched.
2. Repo info at the default branch gives the current commit. Gated repos are skipped unless `allow_gated` (and a token with accepted terms); private or disabled repos are skipped.
3. Already harvested (state DB says `done` for this commit): nothing to do. This makes passes idempotent and restart safe.
4. Tombstoned in the catalog: skipped.
5. License: the policy (section 11) with `harvest.license_allowlist` (or `[policy] license_allowlist` when empty), plus per-repo `allow_license` and `--allow-license` overrides (11.5a); refusals skip the repo. Pickle formats are excluded unless `[policy] allow_pickle_formats`.
6. Size cap (`max_repo_bytes`) and disk budget (`disk_budget_bytes`, counting finished harvests).
7. Download through `tensorseed-fetch` into `<storage.local_dir>/t/<content name>/` with hash verification, HTTP resume, and job records; files stay there for seeding.
8. Build the manifest (SHA-256 for every file, `hf_lfs_oid` for LFS files, license, file pages above 2000 files, `torrent: null`, `webseeds` from storage), upload files to every enabled `[[storage.target]]` with `upload = true` first (when `harvest.upload = true`), then stage and commit `rev/<commit>` (plus pages), `latest`, and `index` as one catalog revision (file backend, or Chia), and write the signed manifest to `manifests/<type>/<org>/<name>/<commit>.json` in storage. With `publish = false`, an unsigned manifest is written there instead and the catalog is untouched.
9. Record the outcome (`done` with bytes, or `failed` with the error and attempt count) in `harvest_revisions` in the state DB. Failed revisions are retried on the next pass.

**Politeness:** Hub API calls are spaced by `request_delay_ms`; 429 and 5xx responses back off (`max_retries`, `retry_base_ms`, `Retry-After` honored); repos are processed one at a time with `general.max_concurrent_downloads` files in flight. `HF_TOKEN` is optional.

**Not yet:** seeding of harvested revisions waits for the torrent layer (M0 spike), and watching specific branches other than the default is not supported. All harvest tests use local mock servers.

---

## 14. Cost notes (list prices as of 2026-11-12; recheck before committing)

| Item | Figure | Source |
|---|---|---|
| Cloudflare R2 Standard storage | $0.015 per GB-month, first 10 GB-month free | https://developers.cloudflare.com/r2/pricing/ |
| R2 egress | $0 | same |
| R2 Class A / Class B operations | $4.50 / $0.36 per million | same |
| Cloudflare Project Alexandria | credits for qualifying open source projects | https://blog.cloudflare.com/expanding-our-support-for-oss-projects-with-project-alexandria/ |
| Backblaze B2 | $6.95 per TB-month; egress free up to 3x stored, then $0.01/GB; unlimited free egress through partner CDNs | https://www.backblaze.com/cloud-storage/pricing |
| Wasabi | no egress fees while monthly egress is at most stored volume; 90 day minimum storage duration (pay as you go) | https://wasabi.com/product-terms |
| Sia (renterd) | median about $1 per TB-month storage (market price, varies) | https://sia.tech/provide-storage |
| DataLayer fee | config default 0.001 XCH per on-chain update if no fee is set | https://docs.chia.net/datalayer-rpc/ |
| DataLayer mirror coin | `amount` minimum 0, refunded on delete | https://docs.chia.net/guides/datalayer-user-guide/ |
| Chia transaction block interval | about 52 s average | https://docs.chia.net/chia-blockchain/coin-set-model/costs/ |

Implications:
- One publish is one catalog generation, so chain cost is at most one fee per published revision (or per `sync` run if several repos are batched into one pending root; decision below).
- Object storage is optional (local disk costs nothing extra). If used, it dominates cost; for example on R2, 1 TB (1,000 GB) is 990 billable GB x $0.015 = $14.85 per month with zero egress, matching Cloudflare's own worked example on the pricing page. Other providers trade storage price against egress terms (10.1).
- Rejected design for comparison: putting 1 TiB inside DataLayer needs at least 4,195 generations under the 250 MiB per-generation subscriber default (1 TiB / 250 MiB), with each subscriber storing roughly 3 copies (inferred from `chia/data_layer/data_store.py` and `download_data.py`; not measured).

---

## 15. Prior art

- **The Hugging Bay**: community index of magnet links for openly licensed models with per-file SHA-256 manifests, webseeds, and a catalog distributed as a torrent (https://thehuggingbay.io/llms.txt).
- **LLM Torrents**: 119 models cataloged, SHA-256 checked against pinned HF revisions, signed manifests, HTTPS webseeds, no gated rehosting (https://llmtorrents.com/).
- **Academic Torrents LLM Weights collection** (https://academictorrents.com/collection/llm-weights).
- **DIG Network**: Chia-anchored Layer 2 that plans to pay mirrors for proven availability; whitepaper (May 2026) says "late prototype, pre-public-testnet" (https://dig.net/whitepapers/DIG-Network-Part1-Consensus.pdf). A possible future incentive layer, not usable today.

What this project adds: a Chia-anchored, versioned, publicly mirrorable catalog with Merkle proofs, so the index itself has no single point of failure and its history is auditable, plus a chain-free signed-file copy of the same signed entries. Interoperating with the two indexes above (for example, exporting our manifests in their format) is an open question.

---

## 16. Milestones

**M0: Spikes (scaffold only, no product logic)**
- Verify librqbit: v2 download, v2 seeding, v2 and hybrid torrent creation, BEP 19 webseeds against an HTTP host with range requests. If any fail, prototype the fallback (section 12). Done: see [M0-TORRENT-SPIKE.md](M0-TORRENT-SPIKE.md); own pure Rust builder plus librqbit on hybrid torrents.
- DataLayer RPC from Rust over mTLS: `create_data_store` on testnet, `batch_update(submit_on_chain=false)`, `submit_pending_root`, confirmation polling, `get_value`, `subscribe` and `get_sync_status` from a second node, `add_mirror`.
- Confirm HF API field names (tree `lfs.oid`, `gated`, license tag). Done (section 5); `hf-hub` dropped.
- Pick sqlite crate and S3 crate (done: `rusqlite`, `object_store`). Pick default `piece_length` (done: automatic, 7.1).
- Check the `CatalogBackend` trait (section 6.0) against the real DataLayer call sequence and adjust it before M1 depends on it.
- Signed-file backend core (done): minisign compatible signing, `SignedEntry`, hash chain with rollback, fork, gap, and stale head checks, export bundles. Encrypted key files, `catalog keygen`, and trust anchor persistence are done too.
- DataLayer testnet11 run (done, 6.13): the live signed catalog was imported into a testnet store with signatures intact and read back from a second, subscriber-only node; `publish` wrote through the Chia backend; the bugs it found in the real RPC path were fixed. Mainnet steps are in [CHIA-RUNBOOK.md](CHIA-RUNBOOK.md).

**M1: Publish**
- `publish`, `sync` (`doctor` is done). Storage upload of torrents is done in `harvest`; atomic catalog writes through one queue. Testnet first, then mainnet. (`catalog create/info/add-mirror`, `jobs`, resumable state, and S3 upload are done.)
- File backend: snapshot torrent (HTTPS sync, publishing to storage, head re-signing, and export/import are done).

**M2: Pull**
- Done over HTTP: `pull`, `verify`, `list`, `show`, tombstones, NOTICE, `--manifest-file`/`--manifest-url`/`--from-hf`. Swarm-first pulling and `--seed-after` are done too. Remaining: HTTP resume of files the swarm left partial.

**M3: Seeding daemon**
- `seed` with selection rules, disk budget, tombstone honoring, optional `--serve-catalog` and catalog torrent. (Seeding published trees and pulled directories in place, upload caps, and DHT, trackers, and LSD are done.)

**M4: Catalog explorer**
- Done in 0.2.0 at explore.tensorseed.dev: a static, read-only explorer listing repos, licenses, sizes, magnets, and webseeds, with no privileged role (8.4). tensorseed.dev is the product site, not a catalog-generated listing. Optional follow-up: in-browser downloads (8.4 phase 2).

**0.2.0** (section 18)
- Multi-catalog subscription (`[[catalogs]]`), independent verification, and cross-catalog hash agreement.
- Read-only catalog explorer at explore.tensorseed.dev (8.4, 18.2): Svelte 5 + TailwindCSS + DaisyUI, WASM verification core, including a "use another catalog" form.
- `pull --include` / `--exclude` globs, using librqbit `only_files` on the swarm pass.
- Default download order becomes torrent, then Hugging Face, then HTTP mirrors, with a `[fetch] source_order` setting.
- Reuse an existing `hf auth login` token, and add `tensorseed hf login`, `logout`, and `status`.
- .deb and .rpm packages for x86_64 and aarch64, built from the static musl binaries (CLI only).
- Done: an always-on official seeder and a first set of additional official catalog entries (HF models and datasets only; 18.5).
- Operator guide for running a catalog remains [PUBLISH-A-CATALOG.md](PUBLISH-A-CATALOG.md).

**0.3.0: Tensorseed Desktop** (section 19)
- A separate desktop product (Tauri, system tray) that reuses the explorer UI and calls the Rust crates natively.
- The CLI stays a static, GUI-free binary. Desktop bundles or depends on it, and shares config, data directories, and `serve` daemon state.
- `tensorseed gui` launches Desktop if it is installed, or prints a download link if it is not.
- Desktop packaging: Windows installer (MSI or NSIS); Linux .deb, .rpm, AppImage, and Flatpak.

---

**0.3.1**
- Claim expiry and revocation, `check-claim`, signed follow lists (6.16), the `tensorseed-verify` crate, and `@tensorseed/verify` on npm.

**0.3.2**
- A fresh install follows the official catalog with no config file.
- Flatpak app id `dev.tensorseed.Tensorseed`. Windows ARM64 Desktop installers. CI builds every unsigned release asset on a `v*` tag, with SLSA provenance; signing stays on your signing machine.

## 17. Open questions

1. Which models and datasets first, and how many TB in year one (for example, widely used models in GGUF Q4 / MLX 4-bit / NVFP4 variants)?
2. ~~Chia node and XCH budget?~~ Resolved: a light wallet without a full node publishes; 0.01 XCH covers the store and thousands of updates (CHIA-RUNBOOK.md section 8). Still open: whether to run an own full node for the coin lookups.
3. Publisher hosting: hardware, uplink speed, and whether port 8575 (DataLayer) and a torrent port can be opened.
4. ~~R2 as primary webseed?~~ Resolved: storage is optional and provider neutral (10.1). Still open: which provider(s), if any, for the public webseed, and whether to apply for Cloudflare Project Alexandria credits.
5. Single owner key, or CHIP-0035 delegated writers for co-maintainers?
6. License policy: open licenses only at launch, or also Llama-style attribution licenses?
7. Build standalone, or build on / interoperate with The Hugging Bay or LLM Torrents?
8. ~~Final project name.~~ Resolved: Tensorseed, primary domain tensorseed.dev.
9. ~~Second, chain-free catalog backend?~~ Resolved: yes, signed static files (6.8) next to Chia.
10. Publisher key rotation and revocation: a signed `ts/v1/keys` entry with successor keys, a threshold of maintainer keys, or both? Where does the offline key live?
11. ~~Should both backends run in parallel from launch?~~ Resolved: Chia is canonical and the file catalog is a checked cache (6.14).
12. Accept ssh-sig as a second signature type later (6.9), or stay minisign only?
13. Head expiry (`file.head_ttl_secs`, default 7 days): shorter is safer against freeze attacks but needs a reliable re-signing job.
14. Harvest watchlist for launch: which authors, tags, download floor, and disk budget?

## 18. 0.2.0 plan

This section shipped in 0.2.0. 0.2.0 stays Hugging Face models and datasets only. The cost of entry stays low: a laptop and one repo the user cares about should still be enough to pull, verify, and seed, with no extra configuration. The default download order is torrent, then Hugging Face, then HTTP mirrors, overridable with `[fetch] source_order`. Chia DataLayer remains the source of truth for each catalog (6.14, 6.15).

The official seeder and the first additional official entries are live (18.5). The product items, plus Linux packages and Hugging Face token login, are below.

### 18.1 Multi-catalog subscription

**Config.** A client may list several catalogs. Each entry is verified on its own (own publisher key, own store, own file catalog, own chain check). A suggested shape:

```toml
# Backward compatible: a single [catalog] plus [file] / [chia] is still
# "the" catalog when [[catalogs]] is absent or empty, including every
# existing 0.1.0 config.

[[catalogs]]
name = "tensorseed"
label = "Official"
publisher_pubkey = "RW........................................"
store_id = "<64 hex store id>"
base_url = "https://catalog.example.org/"
chain_check = "strict"          # default: inherit catalog.chain_check, else strict when store_id is set
# priority = 0                  # lower is preferred when two catalogs agree; optional
```

`name` is the catalog name bound into signatures (6.8, 6.9). `label` is a local display name and is not signed. `store_id` is that catalog's Chia DataLayer store. `base_url` is its file catalog host. Optional `priority` breaks ties when hashes agree (lower first). Additional fields may follow the existing `[file]` and `[chia]` settings per catalog where they must differ (state directory, extra mirror URLs, coin endpoints).

**Backward compatibility.** If `[[catalogs]]` is missing or empty, the existing `[catalog]`, `[file]`, and `[chia]` block is the sole subscription. If `[[catalogs]]` is present, those top-level fields may still describe the first (or default) catalog, or be omitted when every catalog is listed in the array. A config that mixes them must have a single obvious default for commands that take no catalog flag (the official one if present, else the lowest priority, else the first entry). Two catalogs with the same `name` and the same `publisher_pubkey` are one subscription; the same name with a different key is an error.

**Verification and state.** Each catalog has its own file-backend state and trust anchor under `file.state_dir/<catalog name>/`, or a distinct directory when two subscriptions could otherwise collide. Sync, head expiry, rollback memory, and the chain check (strict / warn / off) run independently. A failure in one catalog does not block the others. `catalog chain-status` reports every subscription, or one when `--catalog <name>` is given.

**How `list`, `pull`, and `serve` choose.** Revisions are keyed by Hugging Face repo id plus commit. When two subscriptions list the same repo and commit, the client compares the manifest file lists, sizes, and SHA-256 hashes (and the torrent info hashes, which are determined by those files). If they match, it is one revision: torrents already share one info hash and one swarm (6.15), and HTTP sources from every agreeing catalog can be used as failover. `list` shows each unique revision once, with an agreement line such as `2 of 3 catalogs agree`. `pull org/name` uses any agreeing catalog as the hash authority (the default catalog if it agrees, otherwise the lowest priority agreeing one) and may take webseeds and mirrors from all of them. `serve` seeds a revision that is present on disk and still valid in at least one non-tombstoned subscription.

**Conflicts.** If the same HF repo and commit appear in two catalogs with different file hashes or different info hashes, the client prints a loud warning, does not silently pick a winner, and `pull` of that revision fails unless the user names a catalog (`--catalog <name>`). This is evidence that at least one publisher is wrong or malicious; it is not resolved by majority vote in 0.2.0.

**Takedowns.** Tombstones are per catalog. A revision taken down in catalog A remains pullable and seedable if catalog B still lists it and the user is subscribed to B. `serve` stops seeding a revision only when every subscribed catalog that ever listed it has tombstoned it, or when the user drops those subscriptions. The UI must say which catalog issued a takedown.

**CLI.** New commands (names can be bikesheded, behavior is fixed):

- `tensorseed catalog list` (subscriptions: name, label, head revision, chain status, last error)
- `tensorseed catalog add` (write a `[[catalogs]]` entry from flags or a snippet: name, key, store id, base URL)
- `tensorseed catalog remove <name>` (drop a subscription; does not delete verified file catalogs on disk unless asked)

Existing `catalog info`, `chain-status`, `pull`, `list`, and `show` gain `--catalog <name>` where a single catalog must be named.

### 18.2 Browser catalog explorer

The read-only explorer designed in 8.4 ships in 0.2.0 at `explore.tensorseed.dev`, as its own Cloudflare Pages project, built with pnpm. It must work with no wallet, no Chia software, and no trust in the host that serves the page. The UI toolkit and the verification core are complementary, not a choice of one or the other.

**Verification core.** Reuse the Rust checks already in the CLI, compiled to `wasm32-unknown-unknown` (`tensorseed-verify` crate split, then a thin `tensorseed-wasm` `wasm-bindgen` crate), with test vectors shared with the native tests. Do not reimplement minisign, the file catalog chain, or the chain proof in TypeScript; a second implementation would drift from the CLI.

**Coin lookup.** The default endpoint is `https://api.coinset.org`. On 2026-11-13 it answered a browser-style CORS preflight (`OPTIONS` 204) and a `POST` with `Content-Type: application/json` and `Origin: https://explore.tensorseed.dev`, returning `Access-Control-Allow-Origin: *` and `Access-Control-Allow-Methods: GET, POST, DELETE, OPTIONS`. The MVP calls it directly. A relay Worker is only a fallback for endpoints that lack CORS, and the UI shows which path was used.

**UI.** Svelte 5, TailwindCSS, and DaisyUI, compiled at build time into static HTML, JS, and CSS. No framework runtime is loaded from another origin, and there are no third party scripts, fonts, analytics, or CDNs. Generated `wasm-bindgen` glue and the `.wasm` module are first-party build output, served from the same origin with SRI. Extract stylesheets so CSP can remain `style-src 'self'` (8.4). The page calls the WASM verification module; do not treat WASM as a substitute for the UI toolkit.

**MVP features.**

- Catalog view: name, revision, root, head expiry, publisher key, store id, chain status.
- Model list: repo, license, size, takedown state; search and simple filters.
- Revision view: files, hashes, `hf_commit`, signature status, magnets, webseeds, signed mirrors.
- "Use another catalog" form: key, store id, base URL (8.4, 6.15).
- When the page is given more than one catalog, show the same agreement line the CLI uses (`2 of 3 catalogs agree`) and the same loud warning on a hash conflict.
- Modes `strict` (default), `warn`, and `off`, matching the CLI.

**Out of scope for the 0.2.0 explorer.** Browser downloads (phase 2 in 8.4), WebTorrent, wallet tips, and a volunteer mirror registry.

### 18.3 Selective pulls (`--include` / `--exclude`)

`tensorseed pull` has repeatable `--include GLOB` and `--exclude GLOB` arguments. Globs use the same rules `serve` already uses for repo selection (`*` matches any run of characters, including `/`; `?` matches one character; matching is case sensitive). Default remains "every file in the revision" except pickle files, which stay skipped unless `--allow-pickle`.

**Matching.** Globs are matched against the manifest paths (HF relative paths). `--exclude` wins over `--include` when both match. If `--include` is present, only included paths are fetched. The signed manifest is still fetched in full; selection never changes hashes or the torrent info hash.

**Swarm.** librqbit 9.1, the engine already in use, supports selective download through `AddTorrentOptions.only_files` (file indices) and `only_files_regex`. `tensorseed-torrent` already maps a path list to `only_files`. 0.2.0 is the CLI and HTTP-pass wiring: compute the selected paths, pass that list into the swarm session, and have the HTTP failover fetch only those files. `--swarm-only` with a selection still waits for those files only, not the rest of the torrent.

**Verify and state.** `pull.json` records the full expected list, a `skipped` list (pickle files and unselected paths), and an `unselected` list for the include/exclude set. `verify` on a partial pull passes when every selected file matches and does not fail merely because unselected files are absent, unless `--strict` is also passed. Unselected files are never added to the HTTP job list (skipped, not failed).

**Seeding a partial revision.** `serve` and `--seed-after` seed the selected subset with librqbit `only_files`, the same way skipped pickle files already work. They do not announce missing files as a complete torrent, so peers are not asked for pieces the seeder cannot provide.

### 18.4 Linux packages (.deb and .rpm)

0.2.0 ships installable packages so most Linux distributions can install Tensorseed without unpacking a tarball.

**How they are built.** Packages are built from the static musl binaries already produced by `just dist` (`x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`), not from a per-distro compile. One .deb and one .rpm per architecture then run on Debian, Ubuntu, Fedora, openSUSE, and their derivatives (and on CachyOS or Arch with `rpm` if someone prefers that over AUR). The recommended tool is [nfpm](https://github.com/goreleaser/nfpm): one YAML config, both package formats, designed to wrap pre-built binaries. `cargo-deb` and `cargo-generate-rpm` are a poorer fit because they expect to package a cargo-built (usually glibc) artifact. `just dist-packages` writes the four packages into `dist/` from the musl binaries (and builds those binaries if they are missing). `just dist` runs that recipe before writing `SHA256SUMS`, so a release signs the packages with the other archives.

**Package contents.**

- `/usr/bin/tensorseed` (the static musl binary).
- A systemd unit for `tensorseed serve` (`contrib/nfpm/tensorseed-serve.service`), installed but disabled by default, running as a dedicated system user (`tensorseed`), with a conservative hardening set in the same spirit as `contrib/systemd/`. The packaged unit uses `User=tensorseed` and `ExecStart=/usr/bin/tensorseed`.
- An example config at `/etc/tensorseed/tensorseed.toml.example`. The post-install script copies it to `/etc/tensorseed/tensorseed.toml` only when that file does not already exist. The service sets `HOME=/var/lib/tensorseed`, so default `~/...` paths resolve under that directory.
- Shell completions for bash (`/usr/share/bash-completion/completions/tensorseed`), zsh (`/usr/share/zsh/site-functions/_tensorseed`), and fish (`/usr/share/fish/vendor_completions.d/tensorseed.fish`).
- Man pages for `tensorseed` and each visible subcommand, installed to `/usr/share/man/man1`.
- The same completion scripts and man pages are included in the release tarballs and zip archives (under `completions/` and `man/`), including a PowerShell script. `tensorseed completions <shell>` prints a script to stdout; `just generate-docs` writes the files used by packages and archives.

**Follow-ups, not 0.2.0.**

- An Arch AUR PKGBUILD is a natural optional follow-up (the project already documents Arch-family use). It is not required to ship 0.2.0.
- Hosting a project apt or dnf repository so clients upgrade with `apt` or `dnf` is deferred.
- Flatpak and AppImage are out of scope for 0.2.0. The static musl CLI is already portable, and a Flatpak sandbox is a poor fit for a long-running seeder that needs a listen port, DHT, and a large data directory. They are packaging options for Tensorseed Desktop in 0.3.0 (section 19), not for the CLI.

### 18.5 Official seeder and more catalog entries

Done. The always-on official seeder is running, and the first additional official entries were published in catalog revision 4 (nine official entries in total, including `TunedChaos/ChaosNexus_Tuned_v1-GGUF`). Published sizes can be smaller than the Hub `usedStorage` figures in the table below, because the Hub also counts extra export formats.

An always-on official seeder gives `pull` peers from the first seconds, which is what torrent-first needs in practice. It runs `tensorseed serve` under systemd, `fetch` off unless the operator explicitly auto-follows a list, and seeds what has been pulled onto a dedicated data volume. The same machine may also serve an HTTPS webseed (`--http` behind an existing TLS reverse proxy) and `--serve-catalog`.

**Host requirements (no change to published layout).** A modest x86_64 Linux host is enough: a few CPU cores, tens of GiB of RAM (the official seeder host already in use has this margin), and well over 100 GiB free for the first additional entries. The daemon itself is light compared with storing model files.

**Ports.** The seeder must accept inbound BitTorrent on `torrent.listen_port` (default **6881/tcp and 6881/udp**, the UDP side for uTP). That port is not useful until it is allowed in the host firewall and, if the host is behind NAT, forwarded. An HTTP webseed is optional; if offered, it should sit behind TLS on the usual HTTPS port rather than opening a new public port. DataLayer HTTP (8575) is only needed if this host also serves the catalog `.dat` files; it is not required for a byte seeder.

**Ops.** Use the packaged (or `contrib/systemd`) unit, a dedicated system user, and a data directory on the large volume. Upload caps and `serve.max_bytes` should be set. Enable the unit only after the listen port is reachable from the internet. No new secret material belongs on this host beyond an optional HF token if gated work is ever allowed (it is not in this plan).

**First additional official entries (published in catalog revision 4).** Sizes below are Hugging Face `usedStorage` for the whole repo (all export formats), collected from the Hub API on 2026-11-13, before publish. Every entry is ungated, not private, and on the default open license allowlist (`apache-2.0` or `mit`). Together the Hub figures were about 49 GB, under a 100 GB budget. Some "small" models are large on disk because the Hub copy includes many frameworks (ONNX, TensorFlow, and so on).

| Repo | Kind | Why | License | Size |
|---|---|---|---|---|
| `google-bert/bert-base-uncased` | model | Historically important encoder, still widely used | apache-2.0 | 6.72 GB |
| `openai-community/gpt2` | model | Historically important small GPT; widely cited | mit | 11.98 GB |
| `sentence-transformers/all-MiniLM-L6-v2` | model | Very widely used small embedding model | apache-2.0 | 1.85 GB |
| `BAAI/bge-small-en-v1.5` | model | Popular small embedding model, second lineage | mit | 0.90 GB |
| `TinyLlama/TinyLlama-1.1B-Chat-v1.0` | model | Small open chat model, easy to run | apache-2.0 | 6.60 GB |
| `Qwen/Qwen2.5-1.5B-Instruct-GGUF` | model | Popular small GGUF quant, local-inference friendly | apache-2.0 | 14.44 GB |
| `openai/whisper-small` | model | Widely used open speech model | apache-2.0 | 6.21 GB |
| `openai/gsm8k` | dataset | Small, well known reasoning set (MIT) | mit | 0.01 GB |

Not recommended in this first batch: EleutherAI Pythia repos as a whole (the Hub copies include many checkpoints and are hundreds of GB to more than 1 TB), and CC-BY-SA datasets such as SQuAD, Dolly, or WikiText, which need an explicit license allow because `cc-by-sa-*` is not on the default allowlist. Those can be a later policy decision.

### 18.6 Download source order

In 0.1.0, `pull` uses the BitTorrent swarm first, then HTTP mirrors, then the Hugging Face Hub. 0.2.0 changes the default to torrent, then Hugging Face, then HTTP mirrors, so official mirror bandwidth is used only when a file is missing from the swarm and from the Hub. A `[fetch] source_order` setting (and a matching CLI flag if needed) lets a catalog operator or user pick a different order. Hash checks against the signed catalog do not change. If the Hub is missing, gated, or rate-limited, the client falls through to the remaining sources.

### 18.7 Hugging Face tokens

A Hugging Face token is already optional in 0.1.0 (`HF_TOKEN` or `[huggingface] token_file`; an inline `token =` in the config file is rejected). 0.2.0 should also reuse a token already saved by `hf auth login` (the usual Hugging Face CLI cache, or `HF_TOKEN_PATH`) so most people need no extra setup, and should add `tensorseed hf login`, `logout`, and `status`. `login` saves a pasted token with private file permissions (including on Windows). `status` confirms that the token works and never prints it. The token is sent only to Hugging Face and is dropped on any redirect to another site. Gated models still need `--allow-gated`.

### 18.8 Effort, order, and risks

Suggested order, so each step is useful on its own and early work stays cheap to try:

1. **`pull --include` / `--exclude`.** Smallest user-facing change; the engine already has `only_files`. Unblocks trying one file of a large repo. The new default `source_order` and Hugging Face token login can proceed with this work.
2. **.deb and .rpm packages.** Independent of the other items; can proceed in parallel with (1). Needs nfpm in the release justfile and package contents as in 18.4.
3. **Multi-catalog subscription.** Core 0.2.0 feature. Config, state, `list` / `pull` / `serve` / `catalog add|remove|list`, agreement and conflict behavior.
4. **Explorer.** Depends on the `tensorseed-verify` crate split and benefits from (3) for the agreement UI. Read-only MVP as in 18.2.
5. **Official seeder and the additional official entries.** Done (18.5).

Rough effort (one experienced implementer, after this design is approved): (1) about a week including tests, plus the source-order and token-login work; (2) several days to a week; (3) two to three weeks; (4) three to five weeks including the wasm crate split, CSP, and Pages deploy. These overlap.

**Risks.**

- The wasm crate split is the most likely schedule risk for the explorer.
- A second coin endpoint may lack CORS; the default path is fine, but the fallback Worker should be designed, even if it is not the default.
- Hash conflicts between catalogs must stay noisy; a quiet default pick would hide a dishonest publisher.
- Seeding a partial `--include` tree by accident would hurt the swarm; the default "do not announce incomplete revisions" rule is the mitigation.
- Hub `usedStorage` can surprise (many export formats, or every training checkpoint). Measure before publish, as in the table above.
- Packaging must wrap the musl binary as-is; do not rebuild with a distro toolchain for the .deb/.rpm if that would change the artifact the checksums cover.

### 18.9 After 0.2.0

The desktop GUI is not part of 0.2.0. It is 0.3.0: a separate product, Tensorseed Desktop, described in section 19.

## 19. 0.3.0 plan: Tensorseed Desktop

This section shipped in 0.3.0 (Desktop, signed claims, and signed responses), with 0.3.1 and 0.3.2 additions noted below. Hugging Face models and datasets only. The cost of entry stays low: the CLI remains enough on its own, including on a headless host.

**Product.** Tensorseed Desktop is a separate product from the CLI, not a second mode of the same binary. It is a [Tauri](https://tauri.app) app with a system tray, using the same Svelte 5 + TailwindCSS + DaisyUI UI as the 0.2.0 explorer. In the desktop build that UI talks to the existing Rust crates natively (no WASM), for seeding status, disk use, pause and resume, and the catalog views already in the explorer. The official always-on seeder remains a systemd service, not a tray app.

**Why a separate product, not `--gui` on the CLI.** Folding the GUI into the CLI (a `--gui` flag, or one binary that always links a webview) would pull GUI libraries into every install, including servers, containers, and the static musl packages of 0.2.0. That hurts the people who only want a small CLI. Shipping a GUI that does not share state with the CLI would hurt the people who use both: two configs, two data directories, and two views of the same seeder. The better UX is both: a static, GUI-free `tensorseed` binary, plus a Desktop app that bundles or depends on that CLI and shares its config, data directories, and `serve` daemon state. One library of models, one seeder, two fronts.

**`tensorseed gui`.** The CLI gains a `gui` subcommand that does not link a GUI. If Tensorseed Desktop is installed, it opens it (via a well-known desktop entry or a documented install path). If it is not, the command prints a short message and the download URL. This is the bridge for people who already have the CLI and later want a tray.

**Shared state.** Desktop must use the same default config path, data directory, catalog state, and serve state as the CLI on that machine (XDG on Unix, `%APPDATA%` / `%LOCALAPPDATA%` on Windows). Starting, pausing, or changing what is seeded in the tray is visible to `tensorseed serve` / `list` / `jobs`, and the other way around. Do not invent a second layout for the GUI.

**Packaging (Desktop, 0.3.0).**

- Windows: both an MSI and an NSIS installer, for x64 (0.3.0) and ARM64 (0.3.2). They ship without Authenticode signing, so SmartScreen warns on first run; integrity comes from the minisign signed `SHA256SUMS` as for every artifact. The in-app updater does not yet have a Windows ARM64 channel; install those by hand.
- Linux: .deb, .rpm, AppImage, and Flatpak. (These formats were deferred in 0.2.0 because they add little on top of the static CLI; they are the right fit once there is a GUI to bundle.) The Flatpak app id is `dev.tensorseed.Tensorseed` (0.3.2 and later; 0.3.0 and 0.3.1 used `dev.tensorseed.desktop`). The bundle is not published to Flathub.
- The 0.2.0 CLI .deb and .rpm stay CLI-only: they must not start pulling in a webview or a tray. A Desktop package may depend on the CLI package, or bundle the CLI binary, but the CLI artifact itself stays GUI-free.
- There is no macOS CLI build yet; a macOS Desktop build is not part of this plan until that changes.
- The Desktop code stays portable (platform specifics behind `cfg` gates) so macOS can be added later, but macOS is not a release target.
- Updates: Desktop includes the Tauri in-app updater, verifying update signatures with a dedicated updater key (separate from the release key) against a static `latest.json` attached to the latest GitHub release. Only the AppImage, MSI, and NSIS x64 builds self update; .deb, .rpm, and Flatpak installs update through their package manager, or by installing the next Flatpak bundle. The app sends no telemetry.

**Order.** 0.3.0 started after the 0.2.0 explorer UI existed, so Desktop could reuse it.

### 19.1 Serving inference from a verified copy

`tensorseed serve-inference` lets anyone with a verified copy run it behind an OpenAI compatible server and list it on any OpenAI compatible marketplace or gateway (guide: [SELL-INFERENCE.md](SELL-INFERENCE.md)). It is generic: no marketplace code, no wallet, no token. The logic is in `tensorseed_app::inference` so Desktop can reuse it.

1. **Verify.** Re-hash the directory against the signed manifest: the stored `.tensorseed/manifest.json` signed entry, else the catalog. Files the pull deliberately skipped may be absent; any other missing or different file, an unsigned manifest, a dataset, or a covering tombstone refuses to serve.
2. **License gate.** `forbidden` (11.1) refuses unless `--i-have-rights`; `restricted` and `unknown` warn with the note.
3. **Runtime.** GGUF goes to llama.cpp `llama-server` (`--model <file> --alias <id> --host --port`), safetensors checkpoints (`config.json` plus `.safetensors`) to vLLM (`vllm serve <dir> --served-model-name <id> --host --port`), then `[inference]` extra arguments, then arguments after `--`. Several GGUF candidates (projector files and later shards excluded) need `--file`. vLLM is refused while the directory holds files outside the manifest, because it loads from the whole directory. Binaries come from `[inference]` or PATH; nothing is bundled. `--print-command` prints the command (the API key referenced by variable name) and exits.
4. **Ready.** Poll `<base_url>/models` until it lists a model, the runtime exits, or `ready_timeout_secs` passes. With `inference.api_key_env`, the key is handed to the runtime in `LLAMA_API_KEY` or `VLLM_API_KEY` (never on the command line) and sent as a bearer token when polling.
5. **Record.** Write `.tensorseed/served-weights.json`:

```json
{
  "schema": "ts.served-weights/0",
  "signed": false,
  "note": "Unsigned placeholder. The signed weights statement format is not decided yet; do not rely on this file as proof.",
  "catalog": { "name": "tensorseed", "publisher_key_id": "CE1E0E3D543DFFB8",
               "manifest_key": "ts/v1/repo/model/<org>/<name>/rev/<commit>",
               "manifest_sha256": "<sha256 of the signed manifest value>" },
  "type": "model", "repo": "<org>/<name>", "revision": "<commit>",
  "license": { "id": "apache-2.0", "class": "open", "commercial_serving": "allowed", "rights_asserted": false },
  "runtime": "llama-cpp", "entrypoint": { "kind": "gguf", "path": "<file>.gguf" },
  "served_model_id": "<id>", "base_url": "http://127.0.0.1:8090/v1",
  "public_base_url": "https://llm.example.com/v1",
  "files": [ { "path": "...", "size": 0, "sha256": "..." } ],
  "created_at": "2026-11-13T21:01:42Z"
}
```

Without `--sign`, `serve-inference` writes that unsigned `ts.served-weights/0` record for local bookkeeping. It is not evidence. With `--sign` or `claim-serving`, the same path holds a `ts.served-weights/1` claim: the same facts plus the engine version, the response signing public key, an optional seller wallet, expiry (0.3.1), and `claim_sha256`. The signed format shipped in 0.3.0. Since 0.4.0 the seller wallet is a bare `0x` EVM address (signed with EIP-191) or a tagged `solana:<base58 Ed25519 public key>` wallet (signed raw with Ed25519, checked with `verify_strict`), from a closed registry of wallet kinds; the claim stays `ts.served-weights/1`, and every earlier claim keeps its bytes and `claim_sha256`. A change needs `ts.served-weights/2` only when it alters the hash of a claim old verifiers accept, changes the meaning of a field, or adds a field old verifiers would silently ignore but a relying party must not; adding a value that old verifiers already reject is not a version change. See [SELL-INFERENCE.md](SELL-INFERENCE.md) and [INTEGRATE-A-MARKETPLACE.md](INTEGRATE-A-MARKETPLACE.md). Even a signed claim attests what the seller claims to serve, not what actually runs.

`doctor` adds `inference.llama_server`, `inference.vllm`, `port.inference`, and `inference.api_key` checks when `[inference]` is present (an explicitly configured binary that is missing fails; a missing key variable fails; a non loopback host without a key warns).

### 19.2 Bitcoin timestamps (OpenTimestamps, 0.4.4)

Since 0.4.4, Tensorseed includes keyless OpenTimestamps (`.ots`) support for dating signed release checksums (`SHA256SUMS.ots`) and arbitrary files without a Bitcoin node, wallet, key, or token (guide: [TIMESTAMPS.md](TIMESTAMPS.md)).

- **Pure verifier (`tensorseed_verify::ots`):** bounded `.ots` parser (64 KiB file cap, SHA-256 file digests only, 4096-byte operand and message caps, depth/node/fork limits, no repeated items, no trailing bytes), 80-byte Bitcoin block header proof-of-work and `prev_hash` chain checker against an embedded 2016-block difficulty period table, and `ts.ots-check/1` report assembly. Compiles for `wasm32-unknown-unknown` with no I/O.
- **CLI (`tensorseed ots info|verify|upgrade|stamp`):** `info` is offline; `verify` checks two agreeing Esplora-compatible header sources by default (or a user's Bitcoin Core JSON-RPC node via `--bitcoin-rpc` / `ots.bitcoin_rpc_env`, read-only `getblockhash` and `getblockheader`), requires 6 confirmations by default, caches complete verifications in `ots-cache.json`, and exits 0 pass, 1 fail (or pending/inconclusive with `--strict`), 2 pending/inconclusive/error; `stamp` submits a 16-byte nonced SHA-256 commitment to public calendars; `upgrade` fetches completed subtrees from allowlisted calendars over HTTPS with redirects disabled.
- **Config (`[ots]`):** `header_sources`, `min_sources`, `min_depth`, `bitcoin_rpc_env`, `calendars`, `min_calendars`, `timeout_secs`. All defaults are built in; existing commands do not touch the network for OTS.
- **What it does not prove:** a timestamp proves the bytes existed before about the block header time (within ~2 hours). It does not prove authorship, uniqueness, or freshness, and does not replace minisign signatures, the Chia anchor, EAS, or SAS.

