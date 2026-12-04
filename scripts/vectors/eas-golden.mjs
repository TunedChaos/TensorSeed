// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos
//
// Independent golden vectors for the `eas` attestation encoder in
// crates/tensorseed-attest. Reads the records in
// crates/tensorseed-attest/tests/fixtures/eas-golden-inputs.json and computes,
// with libraries that share no code with the Rust encoder:
//
//   - the schema data bytes: eas-sdk SchemaEncoder (ethers) and viem
//     encodeAbiParameters, which must agree;
//   - the EAS `attest` and `revoke` calldata and the SchemaRegistry
//     `register` calldata: viem encodeFunctionData and ethers Interface,
//     which must agree.
//
// `--write` rewrites eas-golden.json next to the inputs; `--check` (the
// default) fails when the committed file differs. Reads no key and sends
// nothing over the network.
import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import {
  encodeAbiParameters,
  encodeFunctionData,
  encodeFunctionResult,
  parseAbi,
  parseAbiParameters,
} from "viem";
import { Interface } from "ethers";

const require = createRequire(import.meta.url);
const { SchemaEncoder, SchemaRegistry } = require("@ethereum-attestation-service/eas-sdk");

const dir = new URL("../../crates/tensorseed-attest/tests/fixtures/", import.meta.url);
const inputs = JSON.parse(readFileSync(new URL("eas-golden-inputs.json", dir), "utf8"));
const outFile = new URL("eas-golden.json", dir);

const ZERO = "0x0000000000000000000000000000000000000000";
const ZERO32 = "0x" + "00".repeat(32);

const easAbi = [
  "function attest((bytes32 schema, (address recipient, uint64 expirationTime, bool revocable, bytes32 refUID, bytes data, uint256 value) data) request) payable returns (bytes32)",
  "function revoke((bytes32 schema, (bytes32 uid, uint256 value) data) request) payable",
  "function getAttestation(bytes32 uid) view returns ((bytes32 uid, bytes32 schema, uint64 time, uint64 expirationTime, uint64 revocationTime, bytes32 refUID, address recipient, address attester, bool revocable, bytes data))",
];
const registryAbi = [
  "function register(string schema, address resolver, bool revocable) returns (bytes32)",
];
const ethersEas = new Interface(easAbi);
const ethersReg = new Interface(registryAbi);
const viemEas = parseAbi(easAbi);
const viemReg = parseAbi(registryAbi);

const schema = inputs.schema;
const schemaUid = SchemaRegistry.getSchemaUID(schema, ZERO, true);

function dataBytes(r) {
  const fields = [
    ["claimSha256", "bytes32", "0x" + r.claim_sha256],
    ["catalog", "string", r.catalog],
    ["repo", "string", r.repo],
    ["revision", "string", r.revision],
    ["servedModelId", "string", r.served_model_id],
    ["publicBaseUrl", "string", r.public_base_url],
    ["runtime", "string", r.runtime],
    ["entrypoint", "string", r.entrypoint],
    ["responsePubkey", "bytes32", "0x" + r.response_pubkey],
    ["startedAt", "uint64", BigInt(r.started_at)],
  ];
  const sdk = new SchemaEncoder(schema).encodeData(
    fields.map(([name, type, value]) => ({ name, type, value })),
  );
  const viem = encodeAbiParameters(
    parseAbiParameters(
      "bytes32 claimSha256, string catalog, string repo, string revision, string servedModelId, string publicBaseUrl, string runtime, string entrypoint, bytes32 responsePubkey, uint64 startedAt",
    ),
    fields.map(([, , v]) => v),
  );
  if (sdk !== viem) throw new Error("eas-sdk and viem disagree on the data bytes");
  return sdk;
}

function agree(what, a, b) {
  if (a !== b) throw new Error(`ethers and viem disagree on ${what}`);
  return a;
}

const ATTESTED_AT = 1796290000n;

function attestationResult(c, data, exp) {
  return {
    uid: c.revoke_uid,
    schema: schemaUid,
    time: ATTESTED_AT,
    expirationTime: exp,
    revocationTime: 0n,
    refUID: ZERO32,
    recipient: ZERO,
    attester: c.record.attester,
    revocable: true,
    data,
  };
}

function missingResult() {
  return {
    uid: ZERO32,
    schema: ZERO32,
    time: 0n,
    expirationTime: 0n,
    revocationTime: 0n,
    refUID: ZERO32,
    recipient: ZERO,
    attester: ZERO,
    revocable: false,
    data: "0x",
  };
}


const cases = inputs.cases.map((c) => {
  const data = dataBytes(c.record);
  const exp = BigInt(c.record.expires_at);
  const attestArgs = [
    { schema: schemaUid, data: { recipient: ZERO, expirationTime: exp, revocable: true, refUID: ZERO32, data, value: 0n } },
  ];
  const revokeArgs = [{ schema: schemaUid, data: { uid: c.revoke_uid, value: 0n } }];
  return {
    name: c.name,
    data,
    attest_calldata: agree(
      "attest",
      encodeFunctionData({ abi: viemEas, functionName: "attest", args: attestArgs }),
      ethersEas.encodeFunctionData("attest", attestArgs),
    ),
    get_attestation_calldata: agree(
      "getAttestation calldata",
      encodeFunctionData({ abi: viemEas, functionName: "getAttestation", args: [c.revoke_uid] }),
      ethersEas.encodeFunctionData("getAttestation", [c.revoke_uid]),
    ),
    // What EAS returns for an attestation of this claim, and for a uid
    // that does not exist (an all-zero record).
    get_attestation_return: agree(
      "getAttestation result",
      encodeFunctionResult({ abi: viemEas, functionName: "getAttestation", result: attestationResult(c, data, exp) }),
      ethersEas.encodeFunctionResult("getAttestation", [attestationResult(c, data, exp)]),
    ),
    get_attestation_return_missing: agree(
      "getAttestation missing result",
      encodeFunctionResult({ abi: viemEas, functionName: "getAttestation", result: missingResult() }),
      ethersEas.encodeFunctionResult("getAttestation", [missingResult()]),
    ),
    revoke_calldata: agree(
      "revoke",
      encodeFunctionData({ abi: viemEas, functionName: "revoke", args: revokeArgs }),
      ethersEas.encodeFunctionData("revoke", revokeArgs),
    ),
  };
});

const registerArgs = [schema, ZERO, true];
const out = {
  note: "Golden vectors for the eas encoder, computed by scripts/vectors/eas-golden.mjs from eas-golden-inputs.json with independent libraries. Do not edit by hand.",
  computed_with: [
    "@ethereum-attestation-service/eas-sdk 2.10.0 (SchemaEncoder, SchemaRegistry.getSchemaUID)",
    "viem 2.58.8 (encodeAbiParameters, encodeFunctionData, encodeFunctionResult)",
    "ethers 6.17.0 (Interface.encodeFunctionData, encodeFunctionResult)",
  ],
  schema_uid: schemaUid,
  register_calldata: agree(
    "register",
    encodeFunctionData({ abi: viemReg, functionName: "register", args: registerArgs }),
    ethersReg.encodeFunctionData("register", registerArgs),
  ),
  cases,
};
const text = JSON.stringify(out, null, 2) + "\n";
if (process.argv.includes("--write")) {
  writeFileSync(outFile, text);
  console.log(`wrote ${outFile.pathname}`);
} else {
  const have = readFileSync(outFile, "utf8");
  if (have !== text) {
    console.error("eas-golden.json is out of date; run with --write");
    process.exit(1);
  }
  console.log("eas-golden.json is current");
}
