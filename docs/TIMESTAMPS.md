# Bitcoin timestamps (OpenTimestamps)

Tensorseed supports detached [OpenTimestamps](https://opentimestamps.org/)
(`.ots`) proofs verified against Bitcoin block headers without running a
Bitcoin node, wallet, key, or token.

In 0.4.4 this covers the `tensorseed ots` CLI and the release `SHA256SUMS.ots`
proof. Catalog anchors, WebAssembly exports, explorer, site, and Desktop UI
integration are scheduled for 0.4.5.

## What a timestamp proves, and what it does not

A verified Bitcoin timestamp proves that the exact stamped bytes **existed
before about** the block header's timestamp. Bitcoin only keeps header
timestamps within roughly two hours of wall-clock time, so Tensorseed always
reports "existed before about" and never an exact instant.

A timestamp does **not** prove:

- **Who made the bytes.** Minisign signatures (the release key or catalog
  publisher key) prove authorship; a timestamp only dates an already signed
  file such as `SHA256SUMS`.
- **That the bytes are unique.** Two conflicting documents can both be stamped.
  If a signing key is compromised later, an attacker cannot make a forged
  `SHA256SUMS` older than the real one.
- **That the document is current (freshness).** The Chia DataLayer anchor
  proves freshness because the store coin is unspent; a Bitcoin timestamp
  cannot.
- **Anything while pending.** A pending proof only holds calendar promises and
  is never reported as a pass.

OpenTimestamps adds an independent check. It does not replace minisign release
signatures, the Chia catalog anchor, EAS, or the Solana Attestation Service.

## Commands

```sh
# Inspect a proof offline (no network, no config required)
tensorseed ots info SHA256SUMS.ots [--json]

# Verify a file (looks for <FILE>.ots unless --proof is given)
tensorseed ots verify SHA256SUMS [--proof SHA256SUMS.ots] [--strict] [--json]

# Verify a raw SHA-256 digest without the original file
tensorseed ots verify --digest <64-hex> --proof SHA256SUMS.ots

# Try upgrading a pending proof in memory before verifying (never edits the file)
tensorseed ots verify SHA256SUMS --upgrade

# Use your own Bitcoin Core JSON-RPC node instead of public header sources
tensorseed ots verify SHA256SUMS --bitcoin-rpc http://user:pass@127.0.0.1:8332

# Upgrade a pending proof on disk after calendars commit it to Bitcoin (~1 day)
tensorseed ots upgrade SHA256SUMS.ots --in-place

# Stamp a file at the configured public calendars (keyless, writes pending .ots)
tensorseed ots stamp SHA256SUMS [--out SHA256SUMS.ots]
```

### Exit codes

`tensorseed ots verify` uses the same exit-code shape as `check-attestation`:

- **0**: complete and verified.
- **1**: failed (malformed proof, file digest mismatch, Merkle root mismatch,
  bad proof of work or difficulty floor, broken block link, disagreeing header
  sources, or a stray failing Bitcoin attestation under `--strict`), or
  pending/inconclusive when `--strict` is set.
- **2**: pending or inconclusive without `--strict` (block not deep enough yet,
  too few reachable header sources, or embedded difficulty table too far behind
  the chain tip), or an I/O / usage error.

`--json` prints a `ts.ots-check/1` report with `schema`, `subject`, `digest`,
`result`, `bitcoin`, `attestations`, the 8 ordered `checks` (`format`,
`digest`, `path`, `header_pow`, `header_floor`, `header_agreement`, `depth`,
`merkle_root`), and `warnings`.

## How verification works without a Bitcoin node

1. **Bounded parsing (offline).** Tensorseed uses its own pure-Rust parser in
   `tensorseed-verify` with hard limits: file size at most 64 KiB, SHA-256 file
   digests only (SHA-1, RIPEMD-160, and Keccak-256 file digests are refused),
   operand and intermediate message size at most 4096 bytes, variable-length
   integers at most 5 bytes, nesting depth at most 256, total nodes at most
   4096, forks at most 64, no repeated items in a node, and no trailing bytes.
2. **Header agreement (H2 default).** By default, Tensorseed queries at least
   two independent Esplora-compatible header sources (`mempool.space` and
   `blockstream.info`) for the attested block height `h` and the 5 following
   blocks (`h+1` through `h+5`, 6 confirmations total). Every answering source
   must return byte-for-byte identical 80-byte headers whose double SHA-256
   matches the block hash it reported. Redirects are refused, responses are
   size-capped, and unreachable or malformed sources do not count as votes.
3. **Proof of work and embedded difficulty floor.** Every header is checked
   locally for proof of work against its `bits` target, linked to the previous
   block via `prev_hash`, and checked against an embedded table of every
   2016-block Bitcoin difficulty period. Headers up to 3 periods (about six
   weeks) past the table are checked against the protocol's 4x per-period
   relaxation floor and emit a warning; anything further past the table is
   reported as **inconclusive** with a prompt to update Tensorseed or point at
   your own Bitcoin node.
4. **Own Bitcoin node (H3).** Passing `--bitcoin-rpc <url>` or configuring
   `ots.bitcoin_rpc_env` replaces the public header sources with your own
   Bitcoin Core JSON-RPC endpoint. The client only ever sends read-only
   `getblockhash` and `getblockheader` calls. Credentials are never logged,
   printed, or written to reports.
5. **Local cache.** The first complete verification at the required depth is
   cached by proof SHA-256 in `ots-cache.json` next to `general.state_db`, so
   later runs skip the network. Pass `--no-cache` to re-check against header
   sources.

## Configuration

Defaults are built in; add an `[ots]` table in `tensorseed.toml` only to
override them:

```toml
[ots]
header_sources = ["https://mempool.space/api", "https://blockstream.info/api"]
min_sources = 2
min_depth = 6
bitcoin_rpc_env = ""                 # env var holding your Bitcoin Core RPC URL
calendars = [
    "https://alice.btc.calendar.opentimestamps.org",
    "https://bob.btc.calendar.opentimestamps.org",
    "https://finney.calendar.eternitywall.com",
]
min_calendars = 2
timeout_secs = 10
```

## Security notes

- **Keyless and anonymous.** No key, wallet, token, or account is read or
  needed. `ots stamp` appends a 16-byte random nonce and hashes with SHA-256
  before submitting to calendars, so calendars never see the raw file hash.
- **Calendar allowlist and SSRF protection.** When upgrading pending proofs,
  Tensorseed only contacts calendars matching `ots.calendars`, `--calendar`, or
  the built-in public calendar suffixes (`*.calendar.opentimestamps.org`,
  `*.calendar.eternitywall.com`, `*.calendar.catallaxy.com`) over HTTPS on port
  443 with no redirects. Private IPs, non-HTTPS remote URLs, and unlisted hosts
  named inside a hostile `.ots` file are skipped and never contacted.
- **URL redaction.** Paths, queries, and credentials in `--header-source` or
  `--bitcoin-rpc` URLs are stripped to `scheme://host[:port]` in logs, errors,
  and JSON reports.
- **Residual H2 threat model.** H2 requires an attacker to control all queried
  header sources and mine 6 consecutive real proof-of-work blocks at or above
  the difficulty floor on a stale fork. Users who want full-chain consensus or
  to hide queried block heights from public explorers can point `--bitcoin-rpc`
  at their own node.

## See also

- [RELEASE-KEY.md](../RELEASE-KEY.md) for verifying `SHA256SUMS` with minisign
  and `SHA256SUMS.ots`
- [RELEASING.md](RELEASING.md) for how releases are stamped and upgraded
