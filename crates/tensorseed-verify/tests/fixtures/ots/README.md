# OpenTimestamps fixtures

Test data for `tensorseed ots` (docs/plans/0.4.4.md, section 11). All of it is
public data; nothing here is a key.

| File | What it is | Made by |
|---|---|---|
| `block100000-tx1.bin`, `.bin.ots` | A transaction of Bitcoin block 100000 (legacy serialization) and a complete proof that ends in a Bitcoin attestation for that block | `scripts/vectors/ots_fixtures.py --write` |
| `block978000-tx0.bin`, `.bin.ots` | The same for block 978000 (a segwit era block; the witness is stripped, as the txid requires) | same |
| `headers.json` | 80 byte headers (hex) for each block above and the 5 after it, read from two public sources that agreed byte for byte | same |
| `sha256sums-0.4.3.txt`, `.txt.ots` | The public `SHA256SUMS` of Tensorseed 0.4.3 and a pending proof at three public calendars, stamped on 2026-12-07 | the 0.4.4 spike (M0) |
| `fixture-1.txt`, `.txt.ots` | A fixed one line text file and a pending proof made at the same time | the 0.4.4 spike (M0) |
| `expected.json` | What each proof must classify as | by hand |

The transaction fixtures are genuine proofs, not synthetic ones: SHA-256 of the
file, one more SHA-256 gives the txid, and the block's Merkle path gives the
Merkle root in the block header. They prove the transaction existed before the
block, which is true.

The pending proofs were stamped for testing only; they are not a claim about
when 0.4.3 was released. Once their calendars commit them to Bitcoin, the
upgraded copies are added beside them (`*.ots` stays pending on purpose).

`scripts/vectors/ots_crosscheck.py` checks every proof here with the Python
reference library (pinned) and compares the result with `expected.json` and
`headers.json`.
