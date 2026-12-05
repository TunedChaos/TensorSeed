// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos
//
// Account fixtures for the `sas` encoder, written by the deployed Solana
// Attestation Service program itself.
//
// Reads the program data account from a public node (read only, one
// getAccountInfo call; `--rpc URL` picks the node), refuses unless its code
// hashes to the pin in crates/tensorseed-attest/tests/fixtures/sas-pins.json,
// then runs that exact code in LiteSVM, a local Solana runtime. There it
// sends the instructions from sas-golden.json (the bytes the Rust encoder
// prints, checked against two client libraries) from throwaway test
// wallets whose seeds are published in sas-golden-inputs.json, and saves
// the resulting accounts. Nothing is sent to any cluster.
//
// `--write` rewrites sas-fixtures.json; `--check` (the default) fails when
// the committed file differs. `--program FILE` reads the program data
// account bytes (or the bare code) from a file instead of a node.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import {
  address,
  appendTransactionMessageInstructions,
  createKeyPairSignerFromPrivateKeyBytes,
  createTransactionMessage,
  getAddressDecoder,
  lamports,
  pipe,
  setTransactionMessageFeePayerSigner,
  setTransactionMessageLifetimeUsingBlockhash,
  signTransactionMessageWithSigners,
} from "@solana/kit";
import * as A from "@solana/attestation";
import { FailedTransactionMetadata, LiteSVM } from "litesvm";

const dir = new URL("../../crates/tensorseed-attest/tests/fixtures/", import.meta.url);
const read = (f) => JSON.parse(readFileSync(new URL(f, dir), "utf8"));
const inputs = read("sas-golden-inputs.json");
const golden = read("sas-golden.json");
const pins = read("sas-pins.json");
const outFile = new URL("sas-fixtures.json", dir);

const arg = (name) => {
  const i = process.argv.indexOf(name);
  return i < 0 ? undefined : process.argv[i + 1];
};
const sha256 = (b) => createHash("sha256").update(b).digest("hex");
const HEADER = 45;

async function programCode() {
  let bytes;
  const file = arg("--program");
  if (file) {
    bytes = readFileSync(file);
  } else {
    const url = arg("--rpc") ?? "https://api.mainnet-beta.solana.com";
    const res = await fetch(url, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method: "getAccountInfo",
        params: [pins.program_data, { encoding: "base64", commitment: "finalized" }],
      }),
      redirect: "error",
    });
    if (!res.ok) throw new Error(`the node answered HTTP ${res.status}`);
    const v = (await res.json()).result?.value;
    if (!v || v.owner !== pins.loader) throw new Error("the program data account is missing or not owned by the loader");
    bytes = Buffer.from(v.data[0], "base64");
  }
  // A program data account: a 45-byte header, then the code.
  for (const code of [bytes.subarray(HEADER), bytes]) {
    if (sha256(code) === pins.program_code_sha256) {
      // Drop the zero padding the loader keeps after the ELF.
      return Uint8Array.from(code.subarray(0, elfLength(code)));
    }
  }
  throw new Error("the program code does not match the pinned hash; the program was upgraded (see docs/RELEASING.md)");
}

// The length of a 64-bit little-endian ELF: the end of its last section,
// program segment, or header table.
function elfLength(b) {
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  if (v.getUint32(0) !== 0x7f454c46 || b[4] !== 2 || b[5] !== 1) throw new Error("the program code is not a 64-bit ELF");
  const u64 = (o) => Number(v.getBigUint64(o, true));
  const phoff = u64(0x20);
  const shoff = u64(0x28);
  const phentsize = v.getUint16(0x36, true);
  const phnum = v.getUint16(0x38, true);
  const shentsize = v.getUint16(0x3a, true);
  const shnum = v.getUint16(0x3c, true);
  let end = Math.max(64, phoff + phnum * phentsize, shoff + shnum * shentsize);
  for (let i = 0; i < phnum; i++) {
    const o = phoff + i * phentsize;
    end = Math.max(end, u64(o + 8) + u64(o + 32));
  }
  for (let i = 0; i < shnum; i++) {
    const o = shoff + i * shentsize;
    const NOBITS = 8;
    if (v.getUint32(o + 4, true) !== NOBITS) end = Math.max(end, u64(o + 24) + u64(o + 32));
  }
  if (end > b.length) throw new Error("the ELF runs past the program data");
  return end;
}

function seed(label) {
  return Uint8Array.from(createHash("sha256").update(label).digest());
}

async function wallet(w) {
  const s = await createKeyPairSignerFromPrivateKeyBytes(seed(w.seed_label));
  if (s.address !== w.address) throw new Error(`seed for ${w.label} gives ${s.address}`);
  return s;
}

const code = await programCode();
const PROGRAM = address(pins.program_id);

function fresh() {
  const svm = new LiteSVM();
  svm.addProgram(PROGRAM, code);
  const clock = svm.getClock();
  clock.unixTimestamp = BigInt(inputs.now);
  svm.setClock(clock);
  return svm;
}

// Turn an instruction as the Rust plan prints it (or as sas-golden.json
// holds it) into a kit instruction.
function fromPlan(ix, signers) {
  return {
    programAddress: PROGRAM,
    accounts: ix.accounts.map((m) => {
      const role = (m.signer ? 2 : 0) | (m.writable ? 1 : 0);
      const signer = m.signer ? signers[m.address] : undefined;
      if (m.signer && !signer) throw new Error(`no signer for ${m.address}`);
      return signer ? { address: m.address, role, signer } : { address: m.address, role };
    }),
    data: Uint8Array.from(Buffer.from(ix.data, "hex")),
  };
}

async function send(svm, payer, ixs) {
  const msg = pipe(
    createTransactionMessage({ version: 0 }),
    (m) => setTransactionMessageFeePayerSigner(payer, m),
    (m) => setTransactionMessageLifetimeUsingBlockhash({ blockhash: svm.latestBlockhash(), lastValidBlockHeight: 0n }, m),
    (m) => appendTransactionMessageInstructions(ixs, m),
  );
  const tx = await signTransactionMessageWithSigners(msg);
  const r = svm.sendTransaction(tx);
  if (r instanceof FailedTransactionMetadata) {
    throw new Error(`the program refused the transaction: ${r.toString()}\n${r.meta().logs().join("\n")}`);
  }
  svm.expireBlockhash();
}

function saved(svm, addr) {
  const a = svm.getAccount(address(addr));
  if (!a.exists) return null;
  if (a.programAddress !== PROGRAM) throw new Error(`${addr} is not owned by the program`);
  return {
    pubkey: addr,
    account: {
      lamports: Number(a.lamports),
      data: [Buffer.from(a.data).toString("base64"), "base64"],
      owner: a.programAddress,
      executable: a.executable,
      space: a.data.length,
    },
  };
}

const copy = (svm, g) => ({
  credential: saved(svm, g.credential),
  schema: saved(svm, g.schema),
  attestation: saved(svm, g.attestation),
});

const wallets = {};
for (const w of inputs.wallets) wallets[w.label] = await wallet(w);
const other = await wallet(inputs.extra_signer);
const byName = Object.fromEntries(golden.cases.map((g) => [g.name, g]));
const copies = [];

// 1. The documented flow: setup once per wallet, then one attestation per
//    claim, each a transaction of exactly the planned instructions.
{
  const svm = fresh();
  const done = new Set();
  for (const c of inputs.cases) {
    const w = wallets[c.wallet];
    const g = byName[c.name];
    const signers = { [w.address]: w };
    if (!done.has(w.address)) {
      svm.airdrop(w.address, lamports(10_000_000_000n));
      await send(svm, w, [fromPlan(g.create_credential, signers), fromPlan(g.create_schema, signers)]);
      done.add(w.address);
    }
    await send(svm, w, [fromPlan(g.create_attestation, signers)]);
    copies.push({ name: `attested ${c.name}`, case: c.name, copy: copy(svm, g) });
  }
  // Revoke the first one: the account is gone afterwards.
  const c = inputs.cases[0];
  const w = wallets[c.wallet];
  const g = byName[c.name];
  await send(svm, w, [fromPlan(g.close_attestation, { [w.address]: w })]);
  copies.push({ name: `closed ${c.name}`, case: c.name, copy: copy(svm, g) });
}

// 2. A credential that authorizes a second signer, which then attests a
//    claim the seller wallet did not attest.
{
  const svm = fresh();
  const c1 = inputs.cases[0];
  const c2 = inputs.cases[1];
  const w = wallets[c1.wallet];
  if (wallets[c2.wallet] !== w) throw new Error("cases 0 and 1 must share a wallet");
  const g1 = byName[c1.name];
  const g2 = byName[c2.name];
  svm.airdrop(w.address, lamports(10_000_000_000n));
  svm.airdrop(other.address, lamports(10_000_000_000n));
  await send(svm, w, [
    A.getCreateCredentialInstruction({
      payer: w,
      credential: g1.credential,
      authority: w,
      name: inputs.credential_name,
      signers: [w.address, other.address],
    }),
    fromPlan(g1.create_schema, { [w.address]: w }),
  ]);
  await send(svm, w, [fromPlan(g1.create_attestation, { [w.address]: w })]);
  copies.push({ name: `extra signer, wallet attested ${c1.name}`, case: c1.name, copy: copy(svm, g1) });
  const r2 = c2.record;
  await send(svm, other, [
    A.getCreateAttestationInstruction({
      payer: other,
      authority: other,
      credential: g2.credential,
      schema: g2.schema,
      attestation: g2.attestation,
      nonce: getAddressDecoder().decode(Buffer.from(c2.claim_sha256, "hex")),
      data: Uint8Array.from(Buffer.from(g2.data, "hex")),
      expiry: BigInt(r2.expires_at),
    }),
  ]);
  copies.push({ name: `extra signer, other attested ${c2.name}`, case: c2.name, copy: copy(svm, g2) });
}

const out = {
  note: "Accounts written by the deployed Solana Attestation Service code (pinned by program_code_sha256) run locally in LiteSVM by scripts/vectors/sas-fixtures.mjs, from throwaway test wallets. Nothing here was sent to a cluster. Do not edit by hand.",
  program_code_sha256: pins.program_code_sha256,
  now: inputs.now,
  copies,
};
const text = JSON.stringify(out, null, 2) + "\n";
if (process.argv.includes("--write")) {
  writeFileSync(outFile, text);
  console.log(`wrote ${outFile.pathname}`);
} else {
  const have = readFileSync(outFile, "utf8");
  if (have !== text) {
    console.error("sas-fixtures.json is out of date; run with --write");
    process.exit(1);
  }
  console.log("sas-fixtures.json is current");
}
