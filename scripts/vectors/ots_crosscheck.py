#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Tuned Chaos
"""Cross-check the OpenTimestamps fixtures with the Python reference library.

Development only; offline. Needs the reference library, pinned:

    python3 -m venv /tmp/ots-venv
    /tmp/ots-venv/bin/pip install opentimestamps==0.5.0
    /tmp/ots-venv/bin/python scripts/vectors/ots_crosscheck.py

For every proof in crates/tensorseed-verify/tests/fixtures/ots: the file
digest must match the file, the Bitcoin heights and pending calendars must
equal expected.json, and every Bitcoin attestation's message must equal the
Merkle root field of the recorded header (bytes 36 to 67).
"""

import hashlib
import io
import json
import pathlib
import sys

from opentimestamps.core.notary import BitcoinBlockHeaderAttestation, PendingAttestation
from opentimestamps.core.serialize import StreamDeserializationContext
from opentimestamps.core.timestamp import DetachedTimestampFile

DIR = pathlib.Path(__file__).resolve().parents[2] / "crates/tensorseed-verify/tests/fixtures/ots"


def main():
    expected = json.loads((DIR / "expected.json").read_text())
    headers = json.loads((DIR / "headers.json").read_text())
    bad = 0
    for name, want in expected.items():
        proof = (DIR / (name + ".ots")).read_bytes()
        d = DetachedTimestampFile.deserialize(StreamDeserializationContext(io.BytesIO(proof)))
        problems = []
        if d.file_digest != hashlib.sha256((DIR / name).read_bytes()).digest():
            problems.append("file digest")
        heights, pending = [], []
        for msg, att in d.timestamp.all_attestations():
            if isinstance(att, BitcoinBlockHeaderAttestation):
                heights.append(att.height)
                hdr = headers.get(str(att.height))
                if hdr is None or bytes.fromhex(hdr)[36:68] != msg:
                    problems.append(f"merkle root at {att.height}")
            elif isinstance(att, PendingAttestation):
                pending.append(att.uri)
        if sorted(heights) != sorted(want["bitcoin"]):
            problems.append(f"bitcoin {heights}")
        if sorted(pending) != sorted(want["pending"]):
            problems.append(f"pending {pending}")
        result = "complete" if heights else "pending"
        if result != want["result"]:
            problems.append(f"result {result}")
        print(f"{'ok  ' if not problems else 'FAIL'} {name}: {result} {problems or ''}")
        bad += bool(problems)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
