// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos
//
// Independent golden vectors for the `sas` attestation encoder in
// crates/tensorseed-attest. Reads
// crates/tensorseed-attest/tests/fixtures/sas-golden-inputs.json and
// computes, with two client libraries for the Solana Attestation Service
// that share no code with the Rust encoder (or with each other's codecs):
//
//   - the credential, schema, attestation, and event authority addresses;
//   - the attestation data bytes for the frozen layout;
//   - the accounts and data of CreateCredential, CreateSchema,
//     CreateAttestation, and CloseAttestation.
//
// @solana/attestation (the current client, on @solana/kit) and sas-lib
// (the earlier client, on its own kit and borsh) must agree on every byte.
// `--write` rewrites sas-golden.json next to the inputs; `--check` (the
// default) fails when the committed file differs. Reads no key and sends
// nothing over the network.
import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { address, createNoopSigner, getAddressDecoder } from "@solana/kit";
import * as A from "@solana/attestation";

const require = createRequire(import.meta.url);
const L = require("sas-lib");

const dir = new URL("../../crates/tensorseed-attest/tests/fixtures/", import.meta.url);
const inputs = JSON.parse(readFileSync(new URL("sas-golden-inputs.json", dir), "utf8"));
const outFile = new URL("sas-golden.json", dir);

if (A.SOLANA_ATTESTATION_SERVICE_PROGRAM_ADDRESS !== inputs.program_id) {
  throw new Error("@solana/attestation has another program id");
}
if (L.SOLANA_ATTESTATION_SERVICE_PROGRAM_ADDRESS !== inputs.program_id) {
  throw new Error("sas-lib has another program id");
}

const hex = (b) => Buffer.from(b).toString("hex");
const fromHex = (h) => Uint8Array.from(Buffer.from(h, "hex"));
const b58 = (bytes) => getAddressDecoder().decode(bytes);

function same(what, a, b) {
  const x = JSON.stringify(a);
  const y = JSON.stringify(b);
  if (x !== y) throw new Error(`the two libraries disagree on ${what}:\n${x}\n${y}`);
  return a;
}

// AccountRole: 0 readonly, 1 writable, 2 readonly signer, 3 writable signer.
function ix(i) {
  if (i.programAddress !== inputs.program_id) throw new Error("wrong program");
  return {
    accounts: i.accounts.map((m) => ({
      address: m.address,
      signer: m.role >= 2,
      writable: (m.role & 1) === 1,
    })),
    data: hex(i.data),
  };
}

// The record fields in schema order, as each library takes them.
function fields(r) {
  return {
    claimSha256: fromHex(r.claim_sha256),
    catalog: r.catalog,
    repo: r.repo,
    revision: r.revision,
    servedModelId: r.served_model_id,
    publicBaseUrl: r.public_base_url,
    runtime: r.runtime,
    entrypoint: r.entrypoint,
    responsePubkey: fromHex(r.response_pubkey),
    startedAt: BigInt(r.started_at),
  };
}

// sas-lib takes the schema as the program stores it: field names joined
// with u32 length prefixes.
function joined(names) {
  const parts = [];
  for (const n of names) {
    const b = Buffer.from(n, "utf8");
    const len = Buffer.alloc(4);
    len.writeUInt32LE(b.length);
    parts.push(len, b);
  }
  return Uint8Array.from(Buffer.concat(parts));
}

const layout = inputs.layout;
const names = inputs.field_names;
const schemaA = { layout, fieldNames: names };
const schemaL = { layout: Uint8Array.from(layout), fieldNames: joined(names) };

const eventAuthority = same(
  "the event authority",
  await A.deriveEventAuthorityAddress(),
  await L.deriveEventAuthorityAddress(),
);

const cases = [];
for (const c of inputs.cases) {
  const r = c.record;
  const wallet = address(r.attester.replace(/^solana:/, ""));
  const signer = createNoopSigner(wallet);
  const nonce = b58(fromHex(c.claim_sha256));
  const name = inputs.credential_name;

  const [credential] = same(
    `${c.name} credential`,
    await A.deriveCredentialPda({ authority: wallet, name }),
    await L.deriveCredentialPda({ authority: wallet, name }),
  );
  const [schema] = same(
    `${c.name} schema`,
    await A.deriveSchemaPda({ credential, name: inputs.schema_name, version: inputs.schema_version }),
    await L.deriveSchemaPda({ credential, name: inputs.schema_name, version: inputs.schema_version }),
  );
  const [attestation] = same(
    `${c.name} attestation`,
    await A.deriveAttestationPda({ credential, schema, nonce }),
    await L.deriveAttestationPda({ credential, schema, nonce }),
  );

  const data = same(
    `${c.name} data`,
    hex(A.serializeAttestationData(schemaA, fields(r))),
    hex(L.serializeAttestationData(schemaL, fields(r))),
  );

  const createCredential = same(
    `${c.name} CreateCredential`,
    ix(A.getCreateCredentialInstruction({ payer: signer, credential, authority: signer, name, signers: [wallet] })),
    ix(L.getCreateCredentialInstruction({ payer: signer, credential, authority: signer, name, signers: [wallet] })),
  );
  const schemaArgs = {
    payer: signer,
    authority: signer,
    credential,
    schema,
    name: inputs.schema_name,
    description: inputs.schema_description,
    fieldNames: names,
  };
  const createSchema = same(
    `${c.name} CreateSchema`,
    ix(A.getCreateSchemaInstruction({ ...schemaArgs, layout })),
    ix(L.getCreateSchemaInstruction({ ...schemaArgs, layout: Uint8Array.from(layout) })),
  );
  const attestArgs = {
    payer: signer,
    authority: signer,
    credential,
    schema,
    attestation,
    nonce,
    data: fromHex(data),
    expiry: BigInt(r.expires_at),
  };
  const createAttestation = same(
    `${c.name} CreateAttestation`,
    ix(A.getCreateAttestationInstruction(attestArgs)),
    ix(L.getCreateAttestationInstruction(attestArgs)),
  );
  const closeArgs = { payer: signer, authority: signer, credential, attestation, eventAuthority };
  const closeAttestation = same(
    `${c.name} CloseAttestation`,
    ix(A.getCloseAttestationInstruction({ ...closeArgs, attestationProgram: inputs.program_id })),
    ix(L.getCloseAttestationInstruction({ ...closeArgs, attestationProgram: inputs.program_id })),
  );

  cases.push({
    name: c.name,
    wallet,
    credential,
    schema,
    attestation,
    data,
    create_credential: createCredential,
    create_schema: createSchema,
    create_attestation: createAttestation,
    close_attestation: closeAttestation,
  });
}

const out = {
  note: "Computed by scripts/vectors/sas-golden.mjs from sas-golden-inputs.json with @solana/attestation and sas-lib, which agree on every byte. Do not edit by hand.",
  program_id: inputs.program_id,
  event_authority: eventAuthority,
  cases,
};
const text = JSON.stringify(out, null, 2) + "\n";
if (process.argv.includes("--write")) {
  writeFileSync(outFile, text);
  console.log(`wrote ${outFile.pathname}`);
} else {
  const have = readFileSync(outFile, "utf8");
  if (have !== text) {
    console.error("sas-golden.json is out of date; run with --write");
    process.exit(1);
  }
  console.log("sas-golden.json is current");
}
