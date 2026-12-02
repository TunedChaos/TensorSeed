// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

// Node tests for @tensorseed/verify against the vectors that
// crates/tensorseed-wasm/tests/npm_fixtures.rs generates. Every key in
// them is a throwaway test key.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createPrivateKey, createPublicKey, sign, verify } from "node:crypto";
import { readFileSync } from "node:fs";

import * as v from "../node.js";

const x = JSON.parse(readFileSync(new URL("./fixtures/vectors.json", import.meta.url), "utf8"));
const NOW = x.catalog.now_unix; // 2026-11-20T00:00:00Z
const DAY = 86400;
const at = (iso) => Math.floor(Date.parse(iso) / 1000);
const claim = JSON.parse(x.claim);

const check = (r, name) => r.checks.find((c) => c.name === name);
const statuses = (r) => Object.fromEntries(r.checks.map((c) => [c.name, c.status]));

function catalog() {
  const { verifier, head } = v.openCatalog({ ...x.catalog, now: NOW });
  assert.equal(head.status, "up_to_date");
  return verifier;
}

// The fixtures' response key is the Ed25519 seed [7; 32].
function responseKey() {
  const seed = Buffer.alloc(32, 7);
  const der = Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), seed]);
  return createPrivateKey({ key: der, format: "der", type: "pkcs8" });
}

function revocationList(reason, revokedAt) {
  const msg = v.revocationSigningMessage(claim.claim_sha256, revokedAt, reason);
  const sig = sign(null, Buffer.from(msg, "utf8"), responseKey()).toString("hex");
  return {
    schema: "ts.claim-revocations/1",
    revocations: [
      { claim_sha256: claim.claim_sha256, revoked_at: revokedAt, reason, response_sig: sig },
    ],
  };
}

const response = (extra = {}) => ({
  claim: x.claim,
  headers: x.response.headers,
  body: x.response.body,
  requestId: x.response.request_id,
  now: x.response.now_unix,
  ...extra,
});

test("a claim checks out against a verified catalog", () => {
  const r = v.checkClaimWithCatalog(catalog(), x.claim, {
    originUrl: x.claim_url,
    now: NOW,
    revocationsAbsent: "test",
    requireWalletSig: true,
    requireExpiry: true,
  });
  assert.equal(r.verdict, "pass", JSON.stringify(r.checks));
  assert.equal(r.schema, "ts.claim-check/1");
  assert.equal(r.wallet_verified, true);
  assert.equal(r.seller_wallet, x.seller_wallet);
  assert.equal(r.expires_at, "2026-12-13T00:00:00Z");
  assert.equal(r.revoked, false);
  assert.equal(check(r, "freshness").status, "pass");
  assert.equal(check(r, "manifest").status, "pass");
});

test("without a catalog the best verdict is inconclusive", () => {
  const r = v.checkClaim(x.claim, { originUrl: x.claim_url, now: NOW });
  assert.equal(r.verdict, "inconclusive");
  assert.equal(check(r, "claim_sha256").status, "pass");
  assert.equal(check(r, "wallet_signature").status, "pass");
  assert.equal(check(r, "catalog").status, "skip");
  assert.equal(check(r, "revocation").status, "skip");
});

test("a claim object, bytes, and a string give the same report", () => {
  const o = { originUrl: x.claim_url, now: NOW };
  const a = v.checkClaim(x.claim, o);
  assert.deepEqual(v.checkClaim(claim, o), a);
  assert.deepEqual(v.checkClaim(new TextEncoder().encode(x.claim), o), a);
});

test("a tampered claim fails its hash", () => {
  const bad = { ...claim, served_model_id: "org/other" };
  const r = v.checkClaimWithCatalog(catalog(), bad, { originUrl: x.claim_url, now: NOW });
  assert.equal(r.verdict, "fail");
  assert.equal(check(r, "claim_sha256").status, "fail");
});

test("a claim whose hashed fields are not in the one allowed form fails", () => {
  const o = { originUrl: x.claim_url, now: NOW };
  const forms = [
    [{ ...claim, expires_at: null }, /expires_at is null/],
    [{ ...claim, catalog: { ...claim.catalog, note: "not hashed" } }, /unknown field catalog.note/],
  ];
  const { id, ...licenseWithoutId } = claim.license;
  forms.push([{ ...claim, license: licenseWithoutId }, /license.id is missing/]);
  for (const [c, want] of forms) {
    const r = v.checkClaim(c, o);
    assert.equal(r.verdict, "fail");
    assert.match(check(r, "claim").detail, want);
  }
  // sig is outside the hash: null is still accepted.
  assert.notEqual(v.checkClaim({ ...claim, sig: null, signed: false }, o).checks[0].name, "claim");
});

test("a claim copied to another host fails the public URL check", () => {
  const r = v.checkClaim(x.claim, {
    originUrl: "https://copy.example.net/.well-known/tensorseed/served-weights.json",
    now: NOW,
  });
  assert.equal(r.verdict, "fail");
  assert.equal(check(r, "public_url").status, "fail");
});

test("a claim fails after expires_at", () => {
  const ok = v.checkClaim(x.claim, { originUrl: x.claim_url, now: at("2026-12-12T23:59:00Z") });
  assert.equal(check(ok, "expiry").status, "pass");
  const r = v.checkClaim(x.claim, { originUrl: x.claim_url, now: at("2026-12-13T00:00:01Z") });
  assert.equal(r.verdict, "fail");
  assert.equal(check(r, "expiry").status, "fail");
});

test("stripping expires_at from a claim breaks its hash", () => {
  // expires_at is covered by claim_sha256 and the wallet signature, so a
  // copy with the expiry removed cannot pass for a claim that never had one.
  const noExpiry = { ...claim };
  delete noExpiry.expires_at;
  const r = v.checkClaim(noExpiry, { originUrl: x.claim_url, now: NOW, requireExpiry: true });
  assert.equal(r.verdict, "fail");
  assert.equal(check(r, "claim_sha256").status, "fail");
  assert.equal(check(r, "expiry").status, "skip");
});

test("a pending revocation warns, and an effective one fails", () => {
  const pending = v.checkClaim(x.claim, {
    originUrl: x.claim_url,
    now: NOW,
    revocations: x.revocations,
    revocationsFrom: "test",
  });
  assert.equal(check(pending, "revocation").status, "warn");
  assert.equal(pending.revoked, false);

  const later = NOW + 6 * DAY; // after 2026-11-25
  const r = v.checkClaimWithCatalog(catalog(), x.claim, {
    originUrl: x.claim_url,
    now: later,
    revocations: x.revocations,
    revocationsFrom: "test",
  });
  assert.equal(r.verdict, "fail");
  assert.equal(r.revoked, true);
  assert.equal(check(r, "revocation").status, "fail");
});

test("a revocation signed in JavaScript verifies, a forged one is ignored", () => {
  const list = revocationList("stopped", "2026-11-19T00:00:00Z");
  const r = v.checkClaim(x.claim, { originUrl: x.claim_url, now: NOW, revocations: list });
  assert.equal(check(r, "revocation").status, "fail");

  const forged = structuredClone(list);
  forged.revocations[0].reason = "other";
  const f = v.checkClaim(x.claim, { originUrl: x.claim_url, now: NOW, revocations: forged });
  assert.notEqual(check(f, "revocation").status, "fail");
});

test("an unreachable revocation list is not a pass", () => {
  const r = v.checkClaim(x.claim, {
    originUrl: x.claim_url,
    now: NOW,
    revocationsError: "HTTP 500",
  });
  assert.equal(check(r, "revocation").status, "warn");
  // With everything else passing, the verdict is inconclusive, not a pass.
  const opts = { originUrl: x.claim_url, now: NOW, requireWalletSig: true };
  const unread = v.checkClaimWithCatalog(catalog(), x.claim, { ...opts, revocationsError: "HTTP 500" });
  assert.equal(unread.verdict, "inconclusive", JSON.stringify(statuses(unread)));
  assert.equal(unread.revoked, false);
  // A seller list that does not parse counts the same; one that parses is merged.
  const bad = v.checkClaimWithCatalog(catalog(), x.claim, { ...opts, sellerRevocations: "{not json" });
  assert.equal(bad.verdict, "inconclusive");
  assert.match(check(bad, "revocation").detail, /could not read revocations/);
  const mine = { schema: "ts.claim-revocations/1", revocations: [] };
  const partial = v.checkClaimWithCatalog(catalog(), x.claim, {
    ...opts,
    revocations: mine,
    revocationsError: "HTTP 500",
  });
  assert.equal(partial.verdict, "inconclusive");
  // A list you pass yourself that does not parse is an error.
  assert.throws(() => v.checkClaim(x.claim, { ...opts, revocations: "{not json" }));
});

test("a signed response verifies", () => {
  const r = v.verifyResponse(response());
  assert.equal(r.valid, true, JSON.stringify(r));
  assert.equal(r.claim_sha256, claim.claim_sha256);
  assert.equal(r.seller_wallet, x.seller_wallet);
  assert.equal(r.served_model_id, "org/tiny");
});

test("response headers may be a Headers object or a plain object", () => {
  assert.equal(v.verifyResponse(response({ headers: new Headers(x.response.headers) })).valid, true);
  const obj = Object.fromEntries(x.response.headers);
  assert.equal(v.verifyResponse(response({ headers: obj })).valid, true);
  assert.equal(v.verifyResponse(response({ body: new TextEncoder().encode(x.response.body) })).valid, true);
});

test("a tampered response body fails", () => {
  const r = v.verifyResponse(response({ body: x.response.body.replace("chatcmpl-1", "chatcmpl-2") }));
  assert.equal(r.valid, false);
  assert.equal(r.error, "body_hash_mismatch");
});

test("a replayed response fails the request id check", () => {
  const r = v.verifyResponse(response({ requestId: "req-2" }));
  assert.equal(r.valid, false);
  assert.equal(r.error, "request_id_mismatch");
});

test("a response for another model fails", () => {
  const r = v.verifyResponse(response({ requestedModel: "org/other" }));
  assert.equal(r.valid, false);
});

test("a response must come from the claim's public URL", () => {
  const ok = v.verifyResponse(
    response({ originUrl: x.claim_url, responseUrl: "https://llm.example.com/v1/chat/completions" }),
  );
  assert.equal(ok.valid, true, JSON.stringify(ok));
  const elsewhere = v.verifyResponse(response({ responseUrl: "https://relay.example.net/v1/chat/completions" }));
  assert.equal(elsewhere.valid, false);
  assert.equal(elsewhere.error, "url_mismatch");
  const copied = v.verifyResponse(
    response({ originUrl: "https://relay.example.net/.well-known/tensorseed/served-weights.json" }),
  );
  assert.equal(copied.error, "url_mismatch");
  assert.match(copied.detail, /copied from another endpoint/);
});

test("a stale response fails the clock check", () => {
  const r = v.verifyResponse(response({ now: NOW + 3600 }));
  assert.equal(r.valid, false);
  assert.equal(r.error, "timestamp_skew");
  // A wider window accepts it; the window is 1 second to 7 days.
  assert.equal(v.verifyResponse(response({ now: NOW + 3600, maxSkewSecs: 7200 })).valid, true);
  assert.throws(() => v.verifyResponse(response({ maxSkewSecs: 0 })), /1 to 604800/);
  assert.throws(() => v.verifyResponse(response({ maxSkewSecs: 604801 })), /1 to 604800/);
});

test("a response signed before a revocation still verifies", () => {
  const r = v.verifyResponse(response({ revocations: x.revocations }));
  assert.equal(r.valid, true, JSON.stringify(r));
});

test("a response signed after a revocation fails", () => {
  const r = v.verifyResponse(response({ revocations: revocationList("stopped", "2026-11-19T00:00:00Z") }));
  assert.equal(r.valid, false);
  assert.equal(r.error, "claim_revoked");
});

test("key_compromised revokes every response under the claim", () => {
  const r = v.verifyResponse(response({ revocations: revocationList("key_compromised", "2026-12-01T00:00:00Z") }));
  assert.equal(r.valid, false);
  assert.equal(r.error, "claim_revoked");
});

test("the wallet signature recovers to the seller wallet", () => {
  const msg = v.claimSigningMessage(claim.claim_sha256);
  assert.equal(msg, `tensorseed served-weights/1:\n${claim.claim_sha256}`);
  assert.equal(v.recoverWallet(msg, claim.sig.value), x.seller_wallet);
});

// Tagged seller wallets (0.4.0): vectors generated by
// crates/tensorseed-verify/tests/vectors.rs, throwaway keys only.
const w = JSON.parse(
  readFileSync(new URL("./fixtures/wallet-claims-throwaway.json", import.meta.url), "utf8"),
);
const W_NOW = at("2026-12-10T00:00:00Z");

test("a claim bound to an ed25519 wallet verifies", () => {
  const r = v.checkClaim(w.positive.claim, { originFile: "vectors", now: W_NOW });
  assert.equal(check(r, "claim_sha256").status, "pass");
  assert.equal(check(r, "claim_fields").status, "pass");
  assert.equal(check(r, "wallet_signature").status, "pass", check(r, "wallet_signature").detail);
  assert.equal(r.seller_wallet, w.wallet.seller_wallet);
  assert.equal(r.wallet_kind, "solana");
  assert.equal(r.wallet_verified, true);
  const strict = v.checkClaim(w.positive.claim, {
    originFile: "vectors",
    now: W_NOW,
    requireWalletSig: true,
    expectWallet: w.wallet.seller_wallet,
  });
  assert.equal(check(strict, "wallet_signature").status, "pass");
  // The same claim with a bare EVM wallet still verifies as before.
  const e = v.checkClaim(w.positive.evm_claim, { originFile: "vectors", now: W_NOW });
  assert.equal(check(e, "wallet_signature").status, "pass");
  assert.equal(e.wallet_kind, "evm");
});

test("Node's own Ed25519 verifies the wallet vector (independent check)", () => {
  const raw = Buffer.from(w.wallet.pubkey_hex, "hex");
  const spki = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), raw]);
  const key = createPublicKey({ key: spki, format: "der", type: "spki" });
  const sig = Buffer.from(w.positive.signature_hex, "hex");
  const msg = Buffer.from(w.claim_message, "utf8");
  assert.equal(verify(null, msg, key, sig), true);
  assert.equal(verify(null, Buffer.from(`${w.claim_message}x`, "utf8"), key, sig), false);
  const c = JSON.parse(w.positive.claim);
  assert.equal(v.claimSigningMessage(c.claim_sha256), w.claim_message);
});

test("verifyWalletSignature takes hex, base64, base58, or bytes and returns the stored form", () => {
  const hex = w.positive.signature_hex;
  const bytes = Uint8Array.from(Buffer.from(hex, "hex"));
  const c = JSON.parse(w.positive.claim);
  assert.equal(c.sig.value, hex);
  const b58 = w.positive.signature_base58;
  for (const sig of [hex, hex.toUpperCase(), Buffer.from(bytes).toString("base64"), b58, bytes]) {
    const r = v.verifyWalletSignature(w.wallet.seller_wallet, "ed25519", w.claim_message, sig);
    assert.deepEqual(r, {
      wallet: w.wallet.seller_wallet,
      wallet_kind: "solana",
      alg: "ed25519",
      signature: hex,
    });
  }
  // Wrong algorithm, wrong message, non-canonical wallet.
  assert.throws(() => v.verifyWalletSignature(w.wallet.seller_wallet, "eip191", w.claim_message, hex));
  assert.throws(() => v.verifyWalletSignature(w.wallet.seller_wallet, "ed25519", "other", hex));
  assert.throws(() => v.verifyWalletSignature(` ${w.wallet.seller_wallet}`, "ed25519", w.claim_message, hex));
  // The EVM path is the same call with eip191.
  const evm = JSON.parse(w.positive.evm_claim);
  const m = v.claimSigningMessage(evm.claim_sha256);
  const r = v.verifyWalletSignature(evm.seller_wallet, "eip191", m, evm.sig.value);
  assert.equal(r.wallet_kind, "evm");
  assert.throws(() => v.verifyWalletSignature(evm.seller_wallet, "ed25519", m, hex));
});

test("a revocation signed by an ed25519 wallet revokes the claim", () => {
  const list = { schema: "ts.claim-revocations/1", revocations: [w.positive.revocation] };
  const before = v.checkClaim(w.positive.claim, { originFile: "vectors", now: W_NOW, revocations: list });
  assert.equal(check(before, "revocation").status, "warn");
  const after = v.checkClaim(w.positive.claim, {
    originFile: "vectors",
    now: at("2026-12-16T00:00:00Z"),
    revocations: list,
  });
  assert.equal(check(after, "revocation").status, "fail");
  assert.equal(after.revoked, true);
  assert.equal(
    v.revocationSigningMessage(w.positive.revocation.claim_sha256, w.positive.revocation.revoked_at,
      w.positive.revocation.reason),
    w.positive.revocation_message,
  );
});

test("every negative wallet vector fails for the documented reason", () => {
  assert.ok(w.negative.length >= 17);
  for (const n of w.negative) {
    const r = v.checkClaim(n.claim, { originFile: "vectors", now: W_NOW });
    assert.equal(check(r, "claim_sha256").status, "pass", n.name);
    assert.equal(r.verdict, "fail", n.name);
    const failed = r.checks.filter((c) => c.status === "fail");
    assert.ok(
      failed.some((c) => c.detail.includes(n.error)),
      `${n.name}: ${JSON.stringify(failed)} lacks ${n.error}`,
    );
  }
});

const rx = JSON.parse(
  readFileSync(new URL("./fixtures/receipts-throwaway.json", import.meta.url), "utf8"),
);
const RX_NOW = at(rx.timestamp);

function rxInput(c, expect) {
  return {
    claim: c.claim ?? rx.claim,
    headers: c.headers,
    body: c.body,
    requestId: rx.request_id,
    requestedModel: rx.served_model_id,
    now: RX_NOW,
    request: expect.request,
    method: expect.method,
    path: expect.path,
    status: expect.status,
    requireReceipt: expect.require_receipt,
  };
}

test("every receipt vector verifies, with its usage, and binds the request", () => {
  const base = { method: rx.request.method, path: rx.request.path, request: rx.request.body, require_receipt: true };
  for (const p of rx.positive) {
    const r = v.verifyResponse(rxInput(p, { ...base, status: p.status }));
    assert.equal(r.valid, true, `${p.name}: ${JSON.stringify(r)}`);
    assert.equal(r.receipt.request_checked, true, p.name);
    assert.equal(r.receipt.request_sha256, rx.request.sha256, p.name);
    if (p.prompt_tokens !== undefined) {
      assert.equal(r.receipt.prompt_tokens, p.prompt_tokens, p.name);
      assert.equal(r.receipt.completion_tokens, p.completion_tokens, p.name);
    }
    const dual = p.name !== "stream-receipt-only";
    assert.deepEqual(
      r.signatures,
      dual ? ["ts.response-sig/1", "ts.response-sig/2"] : ["ts.response-sig/2"],
    );
  }
  const json = rx.positive.find((p) => p.name === "json-with-usage");
  const r = v.verifyResponse(rxInput(json, { ...base, status: 200, request: `${rx.request.body} ` }));
  assert.equal(r.error, "request_mismatch");
  // Without the request, the receipt still verifies but says it was not compared.
  const loose = v.verifyResponse(rxInput(json, { require_receipt: true }));
  assert.equal(loose.valid, true);
  assert.equal(loose.receipt.request_checked, false);
  assert.equal(loose.receipt.prompt_tokens, 9);
});

test("Node's own Ed25519 verifies the v1 and v2 messages (independent check)", () => {
  const raw = Buffer.from(rx.response_pubkey_hex, "hex");
  const spki = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), raw]);
  const key = createPublicKey({ key: spki, format: "der", type: "spki" });
  const sig = (h) => Buffer.from(h, "hex");
  for (const p of rx.positive.filter((p) => p.receipt_message)) {
    assert.ok(p.receipt_message.startsWith("ts.response-sig/2\n"), p.name);
    assert.equal(verify(null, Buffer.from(p.receipt_message), key, sig(p.receipt_signature)), true);
    assert.equal(verify(null, Buffer.from(p.v1_message), key, sig(p.v1_signature)), true);
    // Domain separation: a receipt signature never verifies as v1.
    assert.equal(verify(null, Buffer.from(p.v1_message), key, sig(p.receipt_signature)), false);
  }
});

test("every negative receipt vector fails for the documented reason", () => {
  assert.ok(rx.negative.length >= 25);
  for (const n of rx.negative) {
    const r = v.verifyResponse(rxInput(n, n.expect));
    assert.equal(r.valid, false, n.name);
    assert.equal(r.error, n.error, `${n.name}: ${r.detail}`);
  }
});

test("claimUrl and revocationsUrl follow the well-known layout", () => {
  assert.equal(v.claimUrl("https://llm.example.com/v1/"), x.claim_url);
  assert.equal(v.claimUrl("https://llm.example.com"), x.claim_url);
  assert.equal(
    v.revocationsUrl(x.claim_url),
    "https://llm.example.com/.well-known/tensorseed/revocations.json",
  );
  assert.throws(() => v.claimUrl("ftp://llm.example.com"));
  assert.throws(() => v.claimUrl("https://user:pw@llm.example.com"));
});

test("checkEndpoint fetches the claim and the revocation list", async () => {
  const seen = [];
  const fakeFetch = async (url) => {
    seen.push(url);
    if (url === x.claim_url) return new Response(x.claim, { status: 200 });
    return new Response(x.revocations, { status: 200 });
  };
  const r = await v.checkEndpoint("https://llm.example.com/v1", {
    fetch: fakeFetch,
    now: NOW + 6 * DAY,
    catalog: catalog(),
  });
  assert.deepEqual(seen, [x.claim_url, "https://llm.example.com/.well-known/tensorseed/revocations.json"]);
  assert.equal(r.revoked, true);
  assert.equal(r.verdict, "fail");

  const absent = await v.checkEndpoint("https://llm.example.com/v1", {
    fetch: async (url) =>
      url === x.claim_url ? new Response(x.claim) : new Response("", { status: 404 }),
    now: NOW,
    catalog: catalog(),
  });
  assert.equal(absent.verdict, "pass", JSON.stringify(statuses(absent)));

  // A list that cannot be fetched or does not parse: inconclusive, unless
  // noRevocations skips it.
  for (const bad of [new Response("busy", { status: 503 }), new Response("{not json")]) {
    const fetchBad = async (url) => (url === x.claim_url ? new Response(x.claim) : bad.clone());
    const r = await v.checkEndpoint("https://llm.example.com/v1", { fetch: fetchBad, now: NOW, catalog: catalog() });
    assert.equal(r.verdict, "inconclusive", JSON.stringify(statuses(r)));
    assert.equal(check(r, "revocation").status, "warn");
    const skipped = await v.checkEndpoint("https://llm.example.com/v1", {
      fetch: fetchBad,
      now: NOW,
      catalog: catalog(),
      noRevocations: true,
    });
    assert.equal(skipped.verdict, "pass", JSON.stringify(statuses(skipped)));
    assert.equal(check(skipped, "revocation").status, "skip");
  }
});

test("a follow list verifies against the pinned key and refuses rollbacks", async () => {
  const fl = x.follow_list;
  const r = v.verifyFollowList(fl);
  assert.equal(r.valid, true, JSON.stringify(r));
  assert.equal(r.name, "example-list");
  assert.equal(r.rev, 2);
  assert.equal(r.update, "new");
  assert.equal(r.catalogs[0].name, x.catalog.name);
  assert.equal(r.catalogs[0].publisher_pubkey, x.catalog.pubkey);
  assert.match(r.sha256, /^[0-9a-f]{64}$/);

  // Same bytes again, a newer list, a rollback, and a fork.
  assert.equal(v.verifyFollowList({ ...fl, seen: { rev: 2, sha256: r.sha256 } }).update, "same");
  assert.equal(v.verifyFollowList({ ...fl, seen: { rev: 1, sha256: "00".repeat(32) } }).update, "newer");
  assert.equal(v.verifyFollowList({ ...fl, seen: { rev: 3, sha256: "00".repeat(32) } }).error, "rollback");
  assert.equal(v.verifyFollowList({ ...fl, seen: { rev: 2, sha256: "00".repeat(32) } }).error, "fork");

  // Another key, edited bytes, a key that does not parse.
  assert.equal(v.verifyFollowList({ ...fl, pubkey: x.catalog.pubkey }).error, "signature");
  const edited = fl.body.replace("catalog.example.org", "evil.example.org");
  assert.equal(v.verifyFollowList({ ...fl, body: edited }).error, "signature");
  assert.throws(() => v.verifyFollowList({ ...fl, pubkey: "RWnope" }));

  // fetchFollowList reads <url>.minisig next to the list.
  const url = "https://lists.example.org/example-list.json";
  const seen = [];
  const fetch = async (u) => {
    seen.push(u);
    if (u === url) return new Response(fl.body);
    if (u === `${url}.minisig`) return new Response(fl.sig);
    return new Response("", { status: 404 });
  };
  const f = await v.fetchFollowList(url, { pubkey: fl.pubkey, fetch });
  assert.equal(f.valid, true);
  assert.deepEqual(seen.sort(), [url, `${url}.minisig`]);
});

test("the browser entry works once initialized with the wasm bytes", async () => {
  const web = await import("../index.js");
  assert.throws(() => web.checkClaim(x.claim), /await init/);
  await web.init(readFileSync(new URL("../pkg/tensorseed_wasm_bg.wasm", import.meta.url)));
  const r = web.verifyResponse(response());
  assert.equal(r.valid, true);
});
