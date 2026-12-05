// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos
//
// Independent check of `attest-serving --blockhash`, the unsigned Solana
// transaction built by crates/tensorseed-attest. Reads
// crates/tensorseed-attest/tests/fixtures/sas-tx-vectors.json (written by
// tests/sas_vectors.rs) and, for every transaction, with @solana/kit, which
// shares no code with the Rust serializer:
//
//   1. decodes it and decompiles the message back to a fee payer, a
//      blockhash, and instructions;
//   2. checks those equal the instructions two SAS client libraries agreed
//      on (sas-golden.json) and the fee payer and blockhash asked for;
//   3. compiles the same instructions with kit and requires the same
//      message once the key order inside each role is ignored: the same
//      header, the same keys per role, the same instructions;
//   4. re-encodes the decoded message with kit's encoder and requires
//      exactly the bytes Rust wrote;
//   5. has kit sign it with the throwaway wallet's key (the Ed25519 seed is
//      the SHA-256 of a published label) and verifies the signature, so the
//      message is one a signer accepts.
//
// Order of keys inside a role is a choice every client makes for itself
// (kit sorts them with a locale collator, web3.js keeps first use order);
// any order is valid on chain, so only the order of the roles, which the
// runtime does enforce, is compared byte for byte, in 4 and by the header.
// Reads no real key and sends nothing over the network.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import {
  appendTransactionMessageInstructions,
  compileTransaction,
  createTransactionMessage,
  decompileTransactionMessage,
  getAddressFromPublicKey,
  getCompiledTransactionMessageDecoder,
  getCompiledTransactionMessageEncoder,
  getTransactionDecoder,
  getTransactionEncoder,
  partiallySignTransaction,
  pipe,
  setTransactionMessageFeePayer,
  setTransactionMessageLifetimeUsingBlockhash,
  signatureBytes,
  verifySignature,
} from "@solana/kit";

const dir = new URL("../../crates/tensorseed-attest/tests/fixtures/", import.meta.url);
const vectors = JSON.parse(readFileSync(new URL("sas-tx-vectors.json", dir), "utf8"));
const golden = JSON.parse(readFileSync(new URL("sas-golden.json", dir), "utf8"));
const inputs = JSON.parse(readFileSync(new URL("sas-golden-inputs.json", dir), "utf8"));

const fail = (m) => {
  console.error(m);
  process.exit(1);
};
const eq = (what, a, b) => {
  const x = JSON.stringify(a);
  const y = JSON.stringify(b);
  if (x !== y) fail(`${what} differs:\n${x}\n${y}`);
};

const roleOf = (m) => (m.signer ? 2 : 0) + (m.writable ? 1 : 0);
const toKit = (i) => ({
  programAddress: golden.program_id,
  accounts: i.accounts.map((m) => ({ address: m.address, role: roleOf(m) })),
  data: Uint8Array.from(Buffer.from(i.data, "hex")),
});
const fromKit = (i) => ({
  accounts: i.accounts.map((m) => ({ address: m.address, role: m.role })),
  data: Buffer.from(i.data).toString("hex"),
});

// The wallets' throwaway keys: the seed is SHA-256 of the published label.
const seeds = new Map();
for (const w of [...inputs.wallets, inputs.extra_signer]) {
  seeds.set(w.address, createHash("sha256").update(w.seed_label).digest());
}

// A WebCrypto Ed25519 key pair from a raw seed (PKCS8 wrapper, then the
// public half through JWK), the form kit's signer takes.
async function keyPairFor(address) {
  const seed = seeds.get(address);
  if (!seed) fail(`no throwaway key for ${address}`);
  const der = Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), seed]);
  const privateKey = await crypto.subtle.importKey("pkcs8", der, { name: "Ed25519" }, true, ["sign"]);
  const jwk = await crypto.subtle.exportKey("jwk", privateKey);
  const publicKey = await crypto.subtle.importKey(
    "jwk",
    { kty: jwk.kty, crv: jwk.crv, x: jwk.x },
    { name: "Ed25519" },
    true,
    ["verify"],
  );
  return { privateKey, publicKey };
}

// Key order inside each role is free; the roles' order is not.
function canonical(compiled) {
  const h = compiled.header;
  const keys = compiled.staticAccounts;
  const nSig = h.numSignerAccounts;
  const roClassStart = keys.length - h.numReadonlyNonSignerAccounts;
  const roSignedStart = nSig - h.numReadonlySignerAccounts;
  const roles = {
    writableSigners: keys.slice(0, roSignedStart),
    readonlySigners: keys.slice(roSignedStart, nSig),
    writable: keys.slice(nSig, roClassStart),
    readonly: keys.slice(roClassStart),
  };
  if (roles.writableSigners[0] !== keys[0]) fail("the fee payer is not first");
  const rest = (a) => [...a].sort();
  return {
    header: h,
    first: keys[0],
    writableSigners: rest(roles.writableSigners.slice(1)),
    readonlySigners: rest(roles.readonlySigners),
    writable: rest(roles.writable),
    readonly: rest(roles.readonly),
    lifetime: compiled.lifetimeToken,
    instructions: compiled.instructions.map((i) => ({
      program: keys[i.programAddressIndex],
      accounts: (i.accountIndices ?? []).map((n) => keys[n]),
      data: Buffer.from(i.data ?? []).toString("hex"),
    })),
  };
}

const goldenIx = new Map();
for (const c of golden.cases) {
  goldenIx.set(`${c.wallet}:register-schema`, [c.create_credential, c.create_schema]);
  goldenIx.set(`${c.name}:attest`, [c.create_attestation]);
  goldenIx.set(`${c.name}:revoke`, [c.close_attestation]);
}

let n = 0;
for (const v of vectors.vectors) {
  const label = `${v.name} ${v.action}`;
  const t = v.transaction;
  const bytes = Uint8Array.from(Buffer.from(t.transaction_base64, "base64"));

  // 1. Decode and decompile.
  const tx = getTransactionDecoder().decode(bytes);
  const compiled = getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
  const back = decompileTransactionMessage(compiled);
  eq(`${label}: fee payer`, back.feePayer.address, v.wallet);
  eq(`${label}: blockhash`, back.lifetimeConstraint.blockhash, vectors.blockhash);
  eq(`${label}: signatures needed`, Object.keys(tx.signatures), t.signers);
  for (const sig of Object.values(tx.signatures)) {
    if (sig !== null) fail(`${label}: the transaction is not unsigned`);
  }

  // 2. The instructions are the ones the two client libraries gave.
  const want = goldenIx.get(v.action === "register-schema" ? `${v.wallet}:${v.action}` : `${v.name}:${v.action}`);
  if (!want) fail(`${label}: no golden instructions`);
  eq(`${label}: instructions vs sas-golden.json`, v.instructions, want);
  eq(`${label}: decoded instructions`, back.instructions.map(fromKit).map((i) => ({
    accounts: i.accounts.map((m) => m.address),
    data: i.data,
  })), v.instructions.map((i) => ({ accounts: i.accounts.map((m) => m.address), data: i.data })));

  // 3. Kit's own compile of the same instructions: same message modulo
  // the order of keys inside a role.
  const own = compileTransaction(pipe(
    createTransactionMessage({ version: "legacy" }),
    (m) => setTransactionMessageFeePayer(v.wallet, m),
    (m) => setTransactionMessageLifetimeUsingBlockhash({ blockhash: vectors.blockhash, lastValidBlockHeight: 0n }, m),
    (m) => appendTransactionMessageInstructions(want.map(toKit), m),
  ));
  const ownCompiled = getCompiledTransactionMessageDecoder().decode(own.messageBytes);
  const a = canonical(compiled);
  const b = canonical(ownCompiled);
  // The instructions refer to keys by index, so compare them resolved.
  eq(`${label}: header`, a.header, b.header);
  for (const k of ["first", "writableSigners", "readonlySigners", "writable", "readonly", "lifetime", "instructions"]) {
    eq(`${label}: ${k} vs kit`, a[k], b[k]);
  }

  // 4. Kit's encoder writes the same bytes Rust did.
  const again = getCompiledTransactionMessageEncoder().encode(compiled);
  eq(`${label}: kit re-encodes the message identically`, Buffer.from(again).toString("base64"), t.message_base64);
  eq(`${label}: kit re-encodes the transaction identically`, Buffer.from(getTransactionEncoder().encode(tx)).toString("base64"), t.transaction_base64);

  // 5. A signer signs it, and the signature verifies.
  const pair = await keyPairFor(v.wallet);
  if ((await getAddressFromPublicKey(pair.publicKey)) !== v.wallet) {
    fail(`${label}: the throwaway key is not the wallet`);
  }
  const signed = await partiallySignTransaction([pair], tx);
  const sig = signed.signatures[v.wallet];
  if (!sig) fail(`${label}: kit did not sign`);
  if (!(await verifySignature(pair.publicKey, signatureBytes(sig), tx.messageBytes))) {
    fail(`${label}: the signature does not verify`);
  }
  n++;
}
console.log(`sas-tx-vectors.json: ${n} transactions match @solana/kit`);
