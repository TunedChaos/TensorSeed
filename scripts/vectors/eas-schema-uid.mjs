// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos
//
// Compute the EAS schema UID for the frozen schema in
// crates/tensorseed-verify/tests/fixtures/vectors/eas-schema.json with two
// independent libraries, and compare with the recorded value (--check).
// Reads no key and sends nothing over the network.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { encodePacked, keccak256 } from "viem";

const require = createRequire(import.meta.url);
// The SDK's ES module build fails to import lodash under Node 24; its
// CommonJS build works.
const { SchemaRegistry } = require("@ethereum-attestation-service/eas-sdk");

const file = new URL(
  "../../crates/tensorseed-verify/tests/fixtures/vectors/eas-schema.json",
  import.meta.url,
);
const v = JSON.parse(readFileSync(file, "utf8"));
const bySdk = SchemaRegistry.getSchemaUID(v.schema, v.resolver, v.revocable);
const byViem = keccak256(
  encodePacked(["string", "address", "bool"], [v.schema, v.resolver, v.revocable]),
);
console.log(`eas-sdk ${bySdk}`);
console.log(`viem    ${byViem}`);
if (bySdk !== byViem) {
  console.error("the two libraries disagree");
  process.exit(1);
}
if (process.argv.includes("--check") && bySdk !== v.uid) {
  console.error(`recorded uid ${v.uid} differs`);
  process.exit(1);
}
