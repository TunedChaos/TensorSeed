// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

export type Json = string | Uint8Array | ArrayBuffer | object;
export type Bytes = string | Uint8Array | ArrayBuffer;
/** A Date, or Unix seconds. Defaults to the current time. */
export type When = Date | number;

export const WELL_KNOWN_CLAIM: string;
export const WELL_KNOWN_REVOCATIONS: string;

/** Load the wasm. Required once in a browser; a no-op in Node. */
export function init(wasm?: string | URL | Request | Response | BufferSource | WebAssembly.Module): Promise<void>;

export interface ClaimCheckOptions {
  /** The URL the claim was fetched from. */
  originUrl?: string;
  /** Or the local file name it was read from. */
  originFile?: string;
  /** The endpoint base URL the buyer was given. */
  expectUrl?: string;
  requireWalletSig?: boolean;
  /** Seller wallet the claim must name (0x address). */
  expectWallet?: string;
  /** Fail, instead of warn, when the claim has no expires_at. */
  requireExpiry?: boolean;
  now?: When;
  /** A ts.claim-revocations/1 list (merge your own with the seller's). */
  revocations?: Json;
  /** Where the list came from, for the report. */
  revocationsFrom?: string;
  /** The seller's list URL returned 404. */
  revocationsAbsent?: string;
  /** The seller's list could not be read: a passing verdict becomes inconclusive. */
  revocationsError?: string;
  /** The seller's list as fetched, merged with `revocations`; one that does not parse counts as `revocationsError`. */
  sellerRevocations?: Json;
  /** Where the seller's list came from, for the report. */
  sellerRevocationsFrom?: string;
}

export type CheckStatus = "pass" | "fail" | "warn" | "skip";

export interface ClaimCheckReport {
  schema: "ts.claim-check/1";
  source: string;
  claim_sha256?: string;
  repo?: string;
  revision?: string;
  served_model_id?: string;
  public_base_url?: string;
  expires_at?: string | null;
  revoked?: boolean;
  seller_wallet?: string;
  /** Kind of `seller_wallet`: `evm` (bare 0x) or a registry namespace such as `solana`. */
  wallet_kind?: WalletKind;
  wallet_verified?: boolean;
  response_pubkey?: string;
  checks: { name: string; status: CheckStatus; detail: string }[];
  verdict: "pass" | "fail" | "inconclusive";
  counts: Record<CheckStatus, number>;
  [key: string]: unknown;
}

export interface VerifyResponseInput {
  claim: Json;
  /** A Headers object, [name, value] pairs, or a plain object. */
  headers: Headers | [string, string][] | Record<string, string>;
  /** The exact response body bytes (for a stream, every byte received, the closing signature lines included). */
  body: Bytes;
  /** The X-Tensorseed-Request-Id you sent. */
  requestId?: string;
  /** The model you asked for. */
  requestedModel?: string;
  /** The checking time (default now). For a stored response, pass the time you received it. */
  now?: When;
  /** Allowed timestamp skew either way, 1 to 604800 seconds (default 300). */
  maxSkewSecs?: number;
  revocations?: Json;
  /** Where you fetched the claim; it must be the claim's own well-known URL (`url_mismatch` otherwise). */
  originUrl?: string;
  /** The URL you sent the request to; it must be under the claim's public_base_url (`url_mismatch` otherwise). */
  responseUrl?: string;
  /** The exact request body you sent; a usage receipt must name it (`request_mismatch` otherwise). */
  request?: Bytes;
  /** The HTTP method you used (`method_mismatch` otherwise). */
  method?: string;
  /** The request path the seller's proxy saw, without the query (`path_mismatch` otherwise). */
  path?: string;
  /** The HTTP status you received (`status_mismatch` otherwise). */
  status?: number;
  /** Fail a response without a valid usage receipt (`receipt_missing`). */
  requireReceipt?: boolean;
}

/** A verified usage receipt (ts.response-sig/2). Token counts are null when the body did not report usage. */
export interface UsageReceipt {
  schema: "ts.response-sig/2";
  timestamp: string;
  method: string;
  path: string;
  status: number;
  request_sha256: string;
  /** True when request_sha256 was compared with the `request` you passed. */
  request_checked: boolean;
  body_sha256: string;
  prompt_tokens: number | null;
  completion_tokens: number | null;
}

export type VerifyResponseResult =
  | {
      valid: true;
      claim_sha256: string;
      claim_expires_at: string | null;
      /** The seller wallet when the claim's wallet signature verified, otherwise null. */
      seller_wallet: string | null;
      wallet_kind: WalletKind | null;
      served_model_id: string;
      request_id: string;
      timestamp: string;
      body_sha256: string;
      /** The signature forms the response carried and that verified. */
      signatures: ("ts.response-sig/1" | "ts.response-sig/2")[];
      /** The verified usage receipt, or null when the response had none. */
      receipt: UsageReceipt | null;
    }
  | { valid: false; error: string; detail: string };

export class CatalogVerifier {
  constructor(catalog: string, pubkey: string);
  readonly catalog: string;
  readonly revision: bigint;
  readonly root: string;
  readonly entry_count: number;
  verify_head(body: Uint8Array, sig: string, now_unix: number): string;
  apply_delta(body: Uint8Array, sig: string): void;
  load_snapshot(body: Uint8Array, sig: string): void;
  get_entry(key: string): string;
  check_claim(claim_json: string, options_json: string): string;
  list_keys(prefix: string): string[];
  free(): void;
}

export interface SignedFile {
  body: Bytes;
  sig: string;
}

export function openCatalog(input: {
  name: string;
  /** The publisher's minisign public key. */
  pubkey: string;
  snapshot?: SignedFile;
  deltas?: SignedFile[];
  head?: SignedFile;
  now?: When;
}): { verifier: CatalogVerifier; head?: { status: string; [key: string]: unknown } };

export function checkClaim(claim: Json, options?: ClaimCheckOptions): ClaimCheckReport;
export function checkClaimWithCatalog(
  verifier: CatalogVerifier,
  claim: Json,
  options?: ClaimCheckOptions,
): ClaimCheckReport;
export function checkEndpoint(
  baseUrl: string,
  options?: ClaimCheckOptions & {
    fetch?: typeof fetch;
    catalog?: CatalogVerifier;
    /** Skip the seller's revocation list (accept one that cannot be read). */
    noRevocations?: boolean;
  },
): Promise<ClaimCheckReport>;
export function verifyResponse(input: VerifyResponseInput): VerifyResponseResult;

export interface FollowedCatalog {
  name: string;
  label?: string;
  /** The catalog's own publisher key; verify the catalog against it. */
  publisher_pubkey: string;
  base_url: string;
  store_id?: string;
  note?: string;
}

/** The revision you accepted last. */
export interface FollowListSeen {
  rev: number;
  sha256: string;
}

export type FollowListResult =
  | {
      valid: true;
      name: string;
      rev: number;
      issued_at: string;
      /** SHA-256 of the list bytes; store it with `rev` as your next `seen`. */
      sha256: string;
      update: "new" | "same" | "newer";
      catalogs: FollowedCatalog[];
    }
  | { valid: false; error: "signature" | "invalid" | "rollback" | "fork"; detail: string };

/** Verify a signed follow list (ts.follow-list/1) against the signer key you pinned. */
export function verifyFollowList(input: {
  /** The exact list bytes. */
  body: Bytes;
  /** The detached minisign signature (`<list>.minisig`). */
  sig: string;
  /** The list signer's key, pinned by you; a list never supplies its own. */
  pubkey: string;
  seen?: FollowListSeen;
}): FollowListResult;
/** Fetch a list and `<url>.minisig` (or `sigUrl`), then verify them. */
export function fetchFollowList(
  url: string,
  options: { pubkey: string; seen?: FollowListSeen; sigUrl?: string; fetch?: typeof fetch },
): Promise<FollowListResult>;

export function claimUrl(baseUrl: string): string;
export function revocationsUrl(claimUrl: string): string | undefined;
export function claimSigningMessage(claimSha256: string): string;
export function revocationSigningMessage(claimSha256: string, revokedAt: string, reason: string): string;
/** The 0x address that signed `message` (EIP-191), lowercase. EVM wallets only. */
export function recoverWallet(message: string, signature: string): string;

/** Seller wallet kinds in the closed registry. */
export type WalletKind = "evm" | "solana";

export interface WalletSignatureResult {
  /** The canonical wallet string. */
  wallet: string;
  wallet_kind: WalletKind;
  alg: "eip191" | "ed25519";
  /** The signature in its stored form (`0x` and 130 hex, or 128 lowercase hex). */
  signature: string;
}

/**
 * Check a seller wallet signature over `message` (from `claimSigningMessage`
 * or `revocationSigningMessage`) with the one algorithm of the wallet's kind:
 * `eip191` for a bare 0x wallet, `ed25519` (raw, `verify_strict`) for a
 * `solana:<base58 public key>` wallet. `wallet` must be canonical, exactly as
 * in a claim. An Ed25519 signature may be hex, padded base64, base58, or
 * bytes. Throws when the wallet, the algorithm, or the signature is wrong.
 */
export function verifyWalletSignature(
  wallet: string,
  alg: "eip191" | "ed25519",
  message: string,
  signature: string | Uint8Array,
): WalletSignatureResult;
