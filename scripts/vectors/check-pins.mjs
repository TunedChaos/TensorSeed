// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos
//
// Compares the code Tensorseed pins for each third-party deployment with
// the code on chain. Run by hand before each release (docs/RELEASING.md);
// it needs the network, so it is not part of `pnpm check`.
//
//   node check-pins.mjs [--rpc URL]
//
// It only reads (eth_chainId, eth_getCode). Pass --rpc to use your own
// node instead of the public one in the fixture. The URL is never printed.
import { readFileSync } from "node:fs";
import { keccak256 } from "viem";

const fixture = JSON.parse(
  readFileSync(new URL("../../crates/tensorseed-attest/tests/fixtures/pinned-networks.json", import.meta.url), "utf8"),
);
const i = process.argv.indexOf("--rpc");
const override = i > 0 ? process.argv[i + 1] : undefined;

async function rpc(url, method, params) {
  const r = await fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
    redirect: "error",
    signal: AbortSignal.timeout(15000),
  });
  if (!r.ok) throw new Error(`${method}: HTTP ${r.status}`);
  const j = await r.json();
  if (j.error) throw new Error(`${method}: ${j.error.message}`);
  return j.result;
}

let bad = 0;
for (const n of fixture.networks) {
  const url = override ?? n.public_rpc;
  try {
    const id = Number(BigInt(await rpc(url, "eth_chainId", [])));
    if (id !== n.chain_id) throw new Error(`the endpoint is chain ${id}, expected ${n.chain_id}`);
    for (const [what, addr, pin] of [
      ["EAS", n.eas, n.eas_code_hash],
      ["SchemaRegistry", n.schema_registry, n.registry_code_hash],
    ]) {
      const code = await rpc(url, "eth_getCode", [addr, "latest"]);
      const hash = code === "0x" ? "no code" : keccak256(code);
      const ok = hash === pin;
      if (!ok) bad += 1;
      console.log(`${ok ? "ok  " : "FAIL"} ${n.name} ${what} ${addr} ${hash}${ok ? "" : ` (pinned ${pin})`}`);
    }
  } catch (e) {
    bad += 1;
    console.log(`FAIL ${n.name}: ${e.message}`);
  }
}
if (bad) {
  console.error(`${bad} pin check(s) failed; do not release until this is understood`);
  process.exit(1);
}
console.log("all pins match the chain");
