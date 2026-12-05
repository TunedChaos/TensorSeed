// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos
//
// Compares the code Tensorseed pins for each third-party deployment with
// the code on chain. Run by hand before each release (docs/RELEASING.md);
// it needs the network, so it is not part of `pnpm check`.
//
//   node check-pins.mjs [--rpc URL] [--solana-rpc URL]
//
// It only reads: eth_chainId and eth_getCode for the EAS deployments, and
// getGenesisHash and getAccountInfo for the Solana Attestation Service
// program and its program data on each cluster. Pass --rpc (EVM) or
// --solana-rpc to use your own node instead of the public ones in the
// fixtures. A URL is never printed.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { getAddressDecoder } from "@solana/kit";
import { keccak256 } from "viem";

const fixture = JSON.parse(
  readFileSync(new URL("../../crates/tensorseed-attest/tests/fixtures/pinned-networks.json", import.meta.url), "utf8"),
);
const sasPins = JSON.parse(
  readFileSync(new URL("../../crates/tensorseed-attest/tests/fixtures/sas-pins.json", import.meta.url), "utf8"),
);
const flag = (name) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : undefined;
};
const override = flag("--rpc");
const solanaOverride = flag("--solana-rpc");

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
// The Solana Attestation Service: the program must still point at the
// pinned program data, whose code (after the 45-byte header) must hash to
// the pin, with the pinned upgrade authority.
const b58 = (b) => getAddressDecoder().decode(Uint8Array.from(b));
for (const [cluster, c] of Object.entries(sasPins.clusters)) {
  const url = solanaOverride ?? c.public_rpc;
  const line = (ok, what, detail) => {
    if (!ok) bad += 1;
    console.log(`${ok ? "ok  " : "FAIL"} sas:${cluster} ${what} ${detail}`);
  };
  try {
    const g = await rpc(url, "getGenesisHash", []);
    if (g !== c.genesis_hash) throw new Error(`the endpoint is genesis ${g}, expected ${c.genesis_hash}`);
    const info = async (addr) => {
      const v = (await rpc(url, "getAccountInfo", [addr, { encoding: "base64", commitment: "finalized" }])).value;
      if (!v) throw new Error(`no account ${addr}`);
      return { owner: v.owner, executable: v.executable, data: Buffer.from(v.data[0], "base64") };
    };
    const prog = await info(sasPins.program_id);
    const pd = prog.data.length === 36 && prog.data.readUInt32LE(0) === 2 ? b58(prog.data.subarray(4)) : "not a program";
    line(
      prog.owner === sasPins.loader && prog.executable && pd === sasPins.program_data,
      "program",
      `${sasPins.program_id} -> ${pd}${pd === sasPins.program_data ? "" : ` (pinned ${sasPins.program_data})`}`,
    );
    const d = await info(sasPins.program_data);
    const hash = createHash("sha256").update(d.data.subarray(45)).digest("hex");
    line(
      d.owner === sasPins.loader && hash === sasPins.program_code_sha256,
      "code",
      `${hash}${hash === sasPins.program_code_sha256 ? "" : ` (pinned ${sasPins.program_code_sha256})`}`,
    );
    const slot = d.data.readBigUInt64LE(4);
    const auth = d.data[12] === 1 ? b58(d.data.subarray(13, 45)) : "none";
    line(
      auth === c.upgrade_authority,
      "upgrade authority",
      `${auth}, last deployed at slot ${slot}${auth === c.upgrade_authority ? "" : ` (pinned ${c.upgrade_authority})`}`,
    );
  } catch (e) {
    bad += 1;
    console.log(`FAIL sas:${cluster}: ${e.message}`);
  }
}

if (bad) {
  console.error(`${bad} pin check(s) failed; do not release until this is understood`);
  process.exit(1);
}
console.log("all pins match the chain");
