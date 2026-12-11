#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Tuned Chaos
"""Build the complete OpenTimestamps fixtures from public Bitcoin data.

Development only; needs the network. Standard library only.

For each chosen block, the "stamped file" is one of its transactions,
serialized without witness data. Its proof is genuine and complete: SHA-256
of the file, one more SHA-256 (the txid), then the block's Merkle path, ending
in a Bitcoin block header attestation. So the proof says that transaction
existed before that block, which is true. The script also records the 80 byte
headers of each block and the 5 blocks after it, read from two independent
sources that must agree byte for byte.

    python3 scripts/vectors/ots_fixtures.py          compare with the files
    python3 scripts/vectors/ots_fixtures.py --write  rewrite them

Output: crates/tensorseed-verify/tests/fixtures/ots/
"""

import hashlib
import json
import pathlib
import sys
import time
import urllib.request

OUT = pathlib.Path(__file__).resolve().parents[2] / "crates/tensorseed-verify/tests/fixtures/ots"
SOURCES = ["https://mempool.space/api", "https://blockstream.info/api"]
MAGIC = b"\x00OpenTimestamps\x00\x00Proof\x00\xbf\x89\xe2\xe8\x84\xe8\x92\x94"
BITCOIN_TAG = bytes.fromhex("0588960d73d71901")
# (height, index of the transaction in the block)
BLOCKS = [(100000, 1), (978000, 0)]
DEPTH = 5


def get(url):
    for attempt in range(6):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "tensorseed-vectors"})
            with urllib.request.urlopen(req, timeout=30) as r:
                return r.read()
        except Exception:  # noqa: BLE001 (retry any transport error)
            time.sleep(1 + attempt)
    raise SystemExit(f"gave up on {url.split('/')[2]}")


def agreed(path):
    answers = [get(s + path) for s in SOURCES]
    if any(a != answers[0] for a in answers):
        raise SystemExit(f"sources disagree on {path}")
    return answers[0]


def varint(b, i):
    n = b[i]
    if n < 0xFD:
        return n, i + 1
    size = {0xFD: 2, 0xFE: 4, 0xFF: 8}[n]
    return int.from_bytes(b[i + 1:i + 1 + size], "little"), i + 1 + size


def strip_witness(raw):
    """Legacy serialization of a transaction (what its txid hashes)."""
    if raw[4] != 0 or raw[5] != 1:
        return raw
    out = bytearray(raw[:4])
    i = 6
    start = i
    n_in, i = varint(raw, i)
    for _ in range(n_in):
        i += 36
        n, i = varint(raw, i)
        i += n + 4
    n_out, i = varint(raw, i)
    for _ in range(n_out):
        i += 8
        n, i = varint(raw, i)
        i += n
    out += raw[start:i]
    for _ in range(n_in):
        items, i = varint(raw, i)
        for _ in range(items):
            n, i = varint(raw, i)
            i += n
    out += raw[i:i + 4]
    if i + 4 != len(raw):
        raise SystemExit("trailing bytes in a transaction")
    return bytes(out)


def dsha(b):
    return hashlib.sha256(hashlib.sha256(b).digest()).digest()


def vbytes(b):
    n, out = len(b), b""
    while True:
        x = n & 0x7F
        n >>= 7
        if n:
            out += bytes([x | 0x80])
        else:
            return out + bytes([x]) + b


def vuint(n):
    out = b""
    while True:
        x = n & 0x7F
        n >>= 7
        if n:
            out += bytes([x | 0x80])
        else:
            return out + bytes([x])


def build(height, index):
    block_hash = agreed(f"/block-height/{height}").decode().strip()
    txids = json.loads(agreed(f"/block/{block_hash}/txids"))
    leaves = [bytes.fromhex(t)[::-1] for t in txids]
    raw = bytes.fromhex(agreed(f"/tx/{txids[index]}/hex").decode().strip())
    tx = strip_witness(raw)
    if dsha(tx) != leaves[index]:
        raise SystemExit("stripped transaction does not hash to its txid")
    ops = b"\x08"  # sha256: the file digest becomes the txid after one more
    level, pos = leaves, index
    while len(level) > 1:
        if len(level) % 2:
            level = level + [level[-1]]
        sib = level[pos ^ 1]
        ops += (b"\xf0" if pos % 2 == 0 else b"\xf1") + vbytes(sib) + b"\x08\x08"
        level = [dsha(level[k] + level[k + 1]) for k in range(0, len(level), 2)]
        pos //= 2
    payload = vuint(height)
    ots = MAGIC + b"\x01" + b"\x08" + hashlib.sha256(tx).digest() + ops + b"\x00" + BITCOIN_TAG + vbytes(payload)
    headers = {}
    for h in range(height, height + DEPTH + 1):
        bh = agreed(f"/block-height/{h}").decode().strip()
        hdr = agreed(f"/block/{bh}/header").decode().strip()
        if dsha(bytes.fromhex(hdr))[::-1].hex() != bh:
            raise SystemExit(f"header {h} does not hash to its block hash")
        headers[str(h)] = hdr
    if bytes.fromhex(headers[str(height)])[36:68] != level[0]:
        raise SystemExit("Merkle root mismatch")
    return tx, ots, headers


def main():
    write = "--write" in sys.argv
    all_headers = {}
    ok = True
    for height, index in BLOCKS:
        tx, ots, headers = build(height, index)
        all_headers.update(headers)
        name = f"block{height}-tx{index}"
        for suffix, data in ((".bin", tx), (".bin.ots", ots)):
            path = OUT / (name + suffix)
            if write:
                path.write_bytes(data)
            elif not path.exists() or path.read_bytes() != data:
                print(f"differs: {path.name}")
                ok = False
        print(f"{name}: tx {len(tx)} bytes, proof {len(ots)} bytes")
    hpath = OUT / "headers.json"
    text = json.dumps(dict(sorted(all_headers.items(), key=lambda kv: int(kv[0]))), indent=1) + "\n"
    if write:
        OUT.mkdir(parents=True, exist_ok=True)
        hpath.write_text(text)
    elif not hpath.exists() or hpath.read_text() != text:
        print("differs: headers.json")
        ok = False
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
