// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! `tensorseed response-key`, `claim-serving`, `revoke-claim`,
//! `sign-responses`, and `verify-response`
//! (docs/plans/verified-serving.md sections 3 and 5.1).
//! The logic lives in [`tensorseed_app::signing`] and
//! [`tensorseed_app::sign_proxy`]; this module resolves paths and prints.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, bail};
use tensorseed_app::claim_check::{
    Origin, response_url_error, revocations_url_next_to, rough_duration,
};
use tensorseed_app::inference::{
    Runtime, ServedWeights, VerifyCopyOptions, check_extra_files, choose_runtime, default_model_id,
    find_binary, license_gate, missing_engine_message, verify_copy,
};
use tensorseed_app::sign_proxy::{ProxyOptions, ReceiptMode, SignProxy, StreamUsage};
use tensorseed_app::signing::{
    ClaimCheck, ClaimExtras, ClaimFile, DEFAULT_MAX_SKEW_SECS, Expect, LogprobsMode,
    RECEIPT_SCHEMA, RESPONSE_KEY_FILE, RESPONSE_SIG_SCHEMA, ReceiptExpect, ResponseKey,
    Revocations, ServedClaim, SigError, VerifiedReceipt, VerifiedResponse, WELL_KNOWN_CLAIM,
    WELL_KNOWN_REVOCATIONS, WalletStatus, claim_from_bytes, claim_path, load_claim,
    load_revocations, parse_rfc3339, revocation_message, revocations_path, valid_reason,
    verify_response as verify_signed_response, write_revocations,
};
use tensorseed_core::commercial::DISCLAIMER;

use crate::challenge::runtime_version;
use crate::cli::{
    ClaimServingArgs, LogprobsArg, ResponseKeyCmd, RevokeClaimArgs, RuntimeArg, SignResponsesArgs,
    VerifyResponseArgs,
};
use crate::config::Config;
use crate::inference::resolve_target;

/// Largest claim document fetched over HTTP.
const MAX_CLAIM_BYTES: usize = 4 * 1024 * 1024;

/// `response-key.json` next to the config file.
pub fn default_key_path(config_path: &Path) -> PathBuf {
    config_path.parent().map_or_else(
        || PathBuf::from(RESPONSE_KEY_FILE),
        |p| p.join(RESPONSE_KEY_FILE),
    )
}

fn key_path(config_path: &Path, given: Option<&Path>) -> PathBuf {
    given.map_or_else(|| default_key_path(config_path), Path::to_path_buf)
}

/// Load the response key, with a hint when it does not exist yet.
pub fn load_key(
    config_path: &Path,
    given: Option<&Path>,
) -> anyhow::Result<(ResponseKey, PathBuf)> {
    let p = key_path(config_path, given);
    if !p.exists() {
        bail!(
            "no response key at {}; create one with `tensorseed response-key create`",
            p.display()
        );
    }
    Ok((ResponseKey::load(&p)?, p))
}

impl From<LogprobsArg> for LogprobsMode {
    fn from(a: LogprobsArg) -> Self {
        match a {
            LogprobsArg::Required => Self::Required,
            LogprobsArg::None => Self::None,
        }
    }
}

/// `tensorseed response-key`.
pub fn key_cmd(config_path: &Path, cmd: &ResponseKeyCmd) -> anyhow::Result<ExitCode> {
    match cmd {
        ResponseKeyCmd::Create { out, force } => {
            let p = key_path(config_path, out.as_deref());
            let k = ResponseKey::generate()?;
            k.save_new(&p, *force)?;
            println!("created response key {} (owner-only file)", p.display());
            println!("pubkey {}", k.pubkey_hex());
            eprintln!(
                "note: keep the file private and back it up; the secret is never printed. Write a new claim if you replace it"
            );
        }
        ResponseKeyCmd::Show { key } => {
            let (k, p) = load_key(config_path, key.as_deref())?;
            println!("key    {}", p.display());
            println!("pubkey {}", k.pubkey_hex());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_claim_summary(path: &Path, c: &ServedClaim, check: &ClaimCheck) {
    println!("claim {} ({})", path.display(), c.schema);
    println!("  claim_sha256 {}", c.claim_sha256);
    println!(
        "  model        {} ({}@{})",
        c.served_model_id, c.repo, c.revision
    );
    println!("  engine       {} {}", c.runtime.label(), c.engine_version);
    println!("  response key {}", c.response_key.pubkey);
    match &c.expires_at {
        Some(x) => println!("  expires      {x}"),
        None => println!("  expires      never (pass --expires-in to set an expiry)"),
    }
    match (&c.seller_wallet, &check.wallet) {
        (Some(_), WalletStatus::Verified(a)) => println!("  wallet       {a} (signature verified)"),
        (Some(w), WalletStatus::NotSigned) => {
            println!("  wallet       {w} (not signed yet)");
        }
        (None, _) => println!("  wallet       (none)"),
    }
    for w in &check.warnings {
        eprintln!("warning: {w}");
    }
}

/// How to sign with a wallet of this kind, as lines to print before the
/// message.
fn how_to_sign(wallet: &str) -> Vec<String> {
    match tensorseed_app::signing::parse_wallet(wallet).map(|w| w.kind()) {
        Ok(tensorseed_app::signing::WalletKind::Solana) => vec![
            "sign the exact UTF-8 bytes of this message, raw, with the Ed25519 key of".into(),
            format!("{wallet}: use your wallet's \"sign message\" call, never a transaction."),
            "Tensorseed never holds wallet keys:".into(),
        ],
        _ => vec![
            "sign this exact message with EIP-191 (personal_sign) in your own wallet".into(),
            format!("{wallet}; Tensorseed never holds wallet keys:"),
        ],
    }
}

/// What to pass after `--sig` or `--wallet-sig` for a wallet of this kind.
fn sig_placeholder(wallet: &str) -> &'static str {
    match tensorseed_app::signing::parse_wallet(wallet).map(|w| w.kind()) {
        Ok(tensorseed_app::signing::WalletKind::Solana) => {
            "<signature: 128 hex, base64, or base58>"
        }
        _ => "0x...",
    }
}

/// For a raw-signing wallet, the message bytes in hex, so a signing tool
/// that takes bytes signs exactly these.
fn print_message_bytes(wallet: &str, message: &str) {
    if let Ok(tensorseed_app::signing::WalletKind::Solana) =
        tensorseed_app::signing::parse_wallet(wallet).map(|w| w.kind())
    {
        println!(
            "message bytes ({} bytes, hex): {}",
            message.len(),
            hex::encode(message.as_bytes())
        );
        println!();
    }
}

/// Print the message the wallet signs and how to attach the signature.
pub fn print_wallet_instructions(c: &ServedClaim, target: &str) {
    let Some(wallet) = c.seller_wallet.as_deref() else {
        return;
    };
    if c.sig.is_some() {
        return;
    }
    println!();
    let how = how_to_sign(wallet);
    println!("To bind the claim to your wallet, {}", how[0]);
    for l in &how[1..] {
        println!("{l}");
    }
    println!();
    println!("{}", c.message());
    println!();
    println!("(two lines, one line break between them, none at the end)");
    print_message_bytes(wallet, &c.message());
    println!(
        "then attach it: tensorseed claim-serving {target} --sig {}",
        sig_placeholder(wallet)
    );
}

/// Load the existing v1 claim at `path`, if one is there, verifies, has
/// not expired, and is not revoked in the list next to it (a revoked claim
/// is never reused, so writing again makes a new one).
pub fn existing_claim(path: &Path) -> Option<ServedClaim> {
    let (c, _) = load_claim(path).ok()?;
    if c.expired_at(now_unix()).is_some() {
        return None;
    }
    let revoked = load_revocations(&revocations_path(path))
        .ok()
        .and_then(|r| r.revoked_from(&c))
        .is_some();
    (!revoked).then_some(c)
}

/// The creation time of a new claim and, with a lifetime in seconds, its
/// `expires_at` (both RFC 3339 UTC).
pub fn claim_times(expires_in: Option<u64>) -> (String, Option<String>) {
    let now = tensorseed_core::time::unix_now();
    (
        tensorseed_core::time::rfc3339(now),
        expires_in.map(|s| tensorseed_core::time::rfc3339(now.saturating_add(s))),
    )
}

/// The current time as signed Unix seconds.
pub fn now_unix() -> i64 {
    i64::try_from(tensorseed_core::time::unix_now()).unwrap_or(i64::MAX)
}

/// `tensorseed revoke-claim`.
pub fn revoke_claim(config_path: &Path, args: &RevokeClaimArgs) -> anyhow::Result<ExitCode> {
    // An expired claim can still be revoked, so load without the clock.
    let (claim, _) = load_claim(&args.claim)?;
    if !valid_reason(&args.reason) {
        bail!(
            "--reason {:?} must be 1 to 32 of a-z, 0-9, _ (superseded, stopped, key_compromised, or other)",
            args.reason
        );
    }
    let at = match &args.at {
        Some(t) => {
            if parse_rfc3339(t).is_none() {
                bail!("--at {t:?} is not an RFC 3339 time like 2026-11-20T00:00:00Z");
            }
            t.clone()
        }
        None => tensorseed_core::time::now_rfc3339(),
    };
    if args.print_message {
        if claim.seller_wallet.is_none() {
            bail!("this claim names no seller_wallet, so only its response key can revoke it");
        }
        let wallet = claim.seller_wallet.as_deref().unwrap_or_default();
        let how = how_to_sign(wallet);
        let mut first = how[0].clone();
        if let Some(c) = first.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        println!("{first}");
        for l in &how[1..] {
            println!("{l}");
        }
        println!();
        let message = revocation_message(&claim.claim_sha256, &at, &args.reason);
        print!("{message}");
        println!();
        println!("(four lines, each ending in a line break)");
        print_message_bytes(wallet, &message);
        println!(
            "then attach it: tensorseed revoke-claim {} --at {at} --reason {} --wallet-sig {}",
            args.claim.display(),
            args.reason,
            sig_placeholder(wallet)
        );
        return Ok(ExitCode::SUCCESS);
    }
    let mut rev = if args.no_response_key {
        tensorseed_app::signing::Revocation {
            claim_sha256: claim.claim_sha256.clone(),
            revoked_at: at.clone(),
            reason: args.reason.clone(),
            response_sig: None,
            wallet_sig: None,
        }
    } else {
        let (key, _) = load_key(config_path, args.response_key.as_deref())?;
        if key.pubkey_hex() != claim.response_key.pubkey {
            bail!(
                "the claim names response key {}, but the loaded key is {}; pass the claim's key with --response-key, or use --no-response-key with --wallet-sig",
                claim.response_key.pubkey,
                key.pubkey_hex()
            );
        }
        key.sign_revocation(&claim.claim_sha256, &at, &args.reason)?
    };
    if let Some(sig) = &args.wallet_sig {
        let wallet = claim
            .seller_wallet
            .as_deref()
            .context("this claim names no seller_wallet")?;
        rev.attach_wallet_sig(wallet, sig)?;
    }
    let by = rev.verify_for(&claim)?;
    let out = args
        .out
        .clone()
        .unwrap_or_else(|| revocations_path(&args.claim));
    let mut list = load_revocations(&out)?;
    list.upsert(rev);
    write_revocations(&out, &list)?;
    println!(
        "revoked claim {} at {at} ({}), signed by {}",
        claim.claim_sha256,
        args.reason,
        by.as_str()
    );
    println!(
        "  list {} ({} entries)",
        out.display(),
        list.revocations.len()
    );
    println!(
        "the signing proxy serves this file at {WELL_KNOWN_REVOCATIONS}; if you publish the claim another way, publish this file next to it"
    );
    if args.reason == tensorseed_app::signing::REASON_KEY_COMPROMISED {
        eprintln!(
            "note: key_compromised makes every response under this claim untrusted. Create a new key with `tensorseed response-key create --force` and write a new claim"
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// Read revocation lists from files or URLs and merge them. A URL that
/// answers 404 adds nothing. Returns the list and where it came from.
pub async fn read_revocation_lists(
    sources: &[String],
) -> anyhow::Result<(Revocations, Vec<String>, Vec<String>)> {
    let mut list = Revocations::default();
    let mut from = Vec::new();
    let mut absent = Vec::new();
    for s in sources {
        let raw = if s.starts_with("http://") || s.starts_with("https://") {
            match fetch_capped_opt(s).await? {
                Some(raw) => raw,
                None => {
                    absent.push(s.clone());
                    continue;
                }
            }
        } else {
            std::fs::read(s).with_context(|| format!("reading {s}"))?
        };
        list.merge(Revocations::parse(&raw).with_context(|| format!("revocations at {s}"))?);
        from.push(s.clone());
    }
    Ok((list, from, absent))
}

/// `tensorseed claim-serving`.
pub async fn claim_serving(
    cfg: &Config,
    config_path: &Path,
    args: &ClaimServingArgs,
) -> anyhow::Result<ExitCode> {
    if let Some(sig) = &args.sig {
        let t = Path::new(&args.target);
        let path = if t.is_file() {
            t.to_path_buf()
        } else if let Some(o) = &args.out {
            o.clone()
        } else {
            claim_path(&resolve_target(cfg, &args.target, args.dir.as_deref())?.0)
        };
        let (mut c, _) = load_claim(&path)?;
        let addr = c.attach_signature(sig)?;
        let check = c.verify()?;
        c.write(&path)?;
        if let Some(x) = c.expired_at(now_unix()) {
            eprintln!(
                "warning: this claim expired at {x}; run claim-serving without --sig to write a fresh one"
            );
        }
        println!("attached the wallet signature of {addr}");
        print_claim_summary(&path, &c, &check);
        return Ok(ExitCode::SUCCESS);
    }

    let (key, kp) = load_key(config_path, args.response_key.as_deref())?;
    let (dir, repo) = resolve_target(cfg, &args.target, args.dir.as_deref())?;
    println!("verifying {} against the signed manifest", dir.display());
    let copy = verify_copy(
        cfg,
        &dir,
        repo,
        &VerifyCopyOptions {
            no_wait: args.no_wait,
            catalog: args.catalog.clone(),
            threads: args.threads,
        },
    )
    .await?;
    println!(
        "verified {} files of {}@{}",
        copy.files.len(),
        copy.manifest.repo.id,
        copy.manifest.hf_commit
    );
    let lic = license_gate(&copy.manifest, args.i_have_rights)?;
    for w in &lic.warnings {
        eprintln!("warning: {w}");
    }
    eprintln!("note: {DISCLAIMER}");
    let requested = match args.runtime {
        RuntimeArg::Auto => None,
        RuntimeArg::LlamaCpp => Some(Runtime::LlamaCpp),
        RuntimeArg::Vllm => Some(Runtime::Vllm),
    };
    let (runtime, entry) = choose_runtime(requested, &copy.paths(), args.file.as_deref())?;
    check_extra_files(runtime, &copy.extra)?;
    let engine_version = match &args.engine_version {
        Some(v) => v.clone(),
        None => {
            let lookup = find_binary(&cfg.inference(), runtime);
            let found = match &lookup.found {
                Some(p) => runtime_version(p).await,
                None => bail!(
                    "{} (or pass --engine-version for an engine you run elsewhere)",
                    missing_engine_message(runtime, &lookup)
                ),
            };
            found.with_context(|| {
                format!(
                    "could not read the {} version; pass --engine-version",
                    runtime.label()
                )
            })?
        }
    };
    let base_url = check_base_url(&args.base_url)?;
    let model_id = args
        .model_id
        .clone()
        .unwrap_or_else(|| default_model_id(&copy.manifest));
    let (now, expires_at) = claim_times(args.expires_in);
    let record = ServedWeights::from_parts(
        &copy,
        runtime,
        entry,
        model_id,
        base_url,
        &lic,
        args.i_have_rights,
        args.public_url.clone(),
        now.clone(),
    );
    let claim = ServedClaim::from_record(
        record,
        ClaimExtras {
            engine_version,
            response_pubkey: key.pubkey_hex(),
            seller_wallet: args.wallet.clone(),
            logprobs: args.logprobs.into(),
            started_at: now,
            expires_at,
        },
    )?;
    let out = args.out.clone().unwrap_or_else(|| claim_path(&copy.dir));
    let (claim, reused) = claim.reuse(existing_claim(&out));
    if reused {
        println!("the claim at {} already says this; kept it", out.display());
    } else {
        claim.write(&out)?;
    }
    let check = claim.verify()?;
    println!("response key {}", kp.display());
    print_claim_summary(&out, &claim, &check);
    println!(
        "run the signing proxy: tensorseed sign-responses --upstream <engine root URL> --claim {}",
        out.display()
    );
    print_wallet_instructions(&claim, &out.display().to_string());
    Ok(ExitCode::SUCCESS)
}

fn check_base_url(u: &str) -> anyhow::Result<String> {
    let url = reqwest::Url::parse(u).with_context(|| format!("{u:?} is not a URL"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        bail!("{u} must be an http or https URL");
    }
    if !url.username().is_empty() || url.password().is_some() {
        bail!("do not put credentials in the URL");
    }
    Ok(u.trim_end_matches('/').to_string())
}

/// Proxy options: the flags when given, else `[inference]`.
pub fn proxy_options(
    inf: &tensorseed_app::inference::InferenceConfig,
    receipts: Option<crate::cli::ReceiptsArg>,
    stream_usage: Option<crate::cli::StreamUsageArg>,
) -> ProxyOptions {
    ProxyOptions {
        receipts: receipts.map_or(inf.receipts, Into::into),
        stream_usage: stream_usage.map_or(inf.stream_usage, Into::into),
    }
}

/// What the proxy signs, for the startup banner.
pub fn describe_proxy(opts: ProxyOptions) -> String {
    let r = match opts.receipts {
        ReceiptMode::Both => "ts.response-sig/1 and usage receipts (ts.response-sig/2)",
        ReceiptMode::V1 => "ts.response-sig/1 only (deprecated; no usage receipts)",
        ReceiptMode::V2 => "usage receipts (ts.response-sig/2) only",
    };
    match opts.stream_usage {
        StreamUsage::Off => r.to_string(),
        StreamUsage::Inject => format!("{r}; stream usage requested from the engine"),
    }
}

/// `tensorseed sign-responses`.
pub async fn sign_responses(
    cfg: &Config,
    config_path: &Path,
    args: &SignResponsesArgs,
) -> anyhow::Result<ExitCode> {
    let listen: SocketAddr = args.listen.parse().with_context(|| {
        format!(
            "--listen {:?} is not an address like 127.0.0.1:8090",
            args.listen
        )
    })?;
    let (key, _) = load_key(config_path, args.response_key.as_deref())?;
    let opts = proxy_options(&cfg.inference(), args.receipts, args.stream_usage);
    let proxy = SignProxy::bind(listen, &args.upstream, &args.claim, key, opts).await?;
    let addr = proxy.local_addr()?;
    if !addr.ip().is_loopback() {
        eprintln!(
            "warning: the signing proxy listens on {addr}; prefer 127.0.0.1 behind your TLS reverse proxy"
        );
    }
    println!("signing proxy on http://{addr} -> {}", args.upstream);
    println!("  claim_sha256 {}", proxy.claim_sha256());
    println!("  claim at     http://{addr}{WELL_KNOWN_CLAIM}");
    println!("  signs        {}", describe_proxy(opts));
    println!("press Ctrl-C to stop");
    proxy
        .run(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(ExitCode::SUCCESS)
}

/// Load a claim from a file or an http(s) URL. A URL that does not end in
/// `.json` is a base URL: `/v1` is stripped and the well-known path added.
pub async fn fetch_claim(src: &str) -> anyhow::Result<(ServedClaim, ClaimCheck, String)> {
    if !(src.starts_with("http://") || src.starts_with("https://")) {
        let (c, check) = load_claim(Path::new(src))?;
        return Ok((c, check, src.to_string()));
    }
    let url = reqwest::Url::parse(src).with_context(|| format!("{src:?} is not a URL"))?;
    if !url.username().is_empty() || url.password().is_some() {
        bail!("do not put credentials in the URL");
    }
    let url = if url.path().ends_with(".json") {
        url.to_string()
    } else {
        let root = src.trim_end_matches('/');
        let root = root.strip_suffix("/v1").unwrap_or(root);
        format!("{root}{WELL_KNOWN_CLAIM}")
    };
    let raw = fetch_capped(&url).await?;
    let (c, check) = claim_from_bytes(&raw).with_context(|| format!("claim at {url}"))?;
    Ok((c, check, url))
}

/// GET `url`, `Ok(None)` on 404.
pub async fn fetch_capped_opt(url: &str) -> anyhow::Result<Option<Vec<u8>>> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()?;
    let mut r = http
        .get(url)
        .send()
        .await
        .with_context(|| format!("fetching {url}"))?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !r.status().is_success() {
        bail!("fetching {url}: HTTP {}", r.status());
    }
    let mut buf = Vec::new();
    while let Some(c) = r.chunk().await? {
        if buf.len() + c.len() > MAX_CLAIM_BYTES {
            bail!("{url} is larger than {MAX_CLAIM_BYTES} bytes");
        }
        buf.extend_from_slice(&c);
    }
    Ok(Some(buf))
}

async fn fetch_capped(url: &str) -> anyhow::Result<Vec<u8>> {
    fetch_capped_opt(url)
        .await?
        .with_context(|| format!("{url}: HTTP 404 Not Found"))
}

/// The claim an endpoint serves at its well-known path, `None` when it
/// serves none (404, or not a claim).
pub async fn discover_claim(
    base_url: &str,
) -> anyhow::Result<Option<(ServedClaim, ClaimCheck, String)>> {
    let root = base_url.trim_end_matches('/');
    let root = root.strip_suffix("/v1").unwrap_or(root);
    let url = format!("{root}{WELL_KNOWN_CLAIM}");
    let Some(raw) = fetch_capped_opt(&url).await.ok().flatten() else {
        return Ok(None);
    };
    if serde_json::from_slice::<serde_json::Value>(&raw).is_err() {
        return Ok(None);
    }
    let (c, check) =
        claim_from_bytes(&raw).with_context(|| format!("the claim served at {url}"))?;
    Ok(Some((c, check, url)))
}

/// The HTTP status of the last response block in `curl -D` output.
pub fn parse_status_dump(text: &str) -> Option<u16> {
    text.lines()
        .rfind(|l| l.starts_with("HTTP/"))
        .and_then(|l| l.split_whitespace().nth(1))
        .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse().ok())
}

/// The receipt as JSON for reports: its fields, whether the request body
/// was compared, and `null` token counts when not reported.
pub fn receipt_json(r: &VerifiedReceipt) -> serde_json::Value {
    let f = &r.fields;
    serde_json::json!({
        "schema": RECEIPT_SCHEMA,
        "timestamp": f.timestamp,
        "method": f.method,
        "path": f.path,
        "status": f.status,
        "request_sha256": f.request_sha256,
        "request_checked": r.request_checked,
        "body_sha256": f.body_sha256,
        "prompt_tokens": f.usage.prompt_tokens,
        "completion_tokens": f.usage.completion_tokens,
    })
}

/// Parse `curl -D` output: the last response block's header lines.
pub fn parse_header_dump(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with("HTTP/") {
            out.clear();
            continue;
        }
        if let Some((k, v)) = line.split_once(':')
            && !k.is_empty()
            && !k.contains(' ')
        {
            out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    out
}

/// The signature forms a verified response carried.
pub fn signature_names(v: &VerifiedResponse) -> Vec<&'static str> {
    let mut out = Vec::new();
    if v.v1.is_some() {
        out.push(RESPONSE_SIG_SCHEMA);
    }
    if v.receipt.is_some() {
        out.push(RECEIPT_SCHEMA);
    }
    out
}

/// `tensorseed verify-response`. 0 valid, 1 invalid or unsigned, 2 error.
/// `max_skew` is the resolved skew window (`--max-skew` or the config).
pub async fn verify_response(args: &VerifyResponseArgs, max_skew: u64) -> ExitCode {
    match verify_inner(args, max_skew).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(2)
        }
    }
}

async fn verify_inner(args: &VerifyResponseArgs, max_skew: u64) -> anyhow::Result<bool> {
    let at = args
        .at
        .as_deref()
        .map(|t| {
            parse_rfc3339(t).ok_or_else(|| anyhow::anyhow!("--at {t:?} is not an RFC 3339 time"))
        })
        .transpose()?;
    let (claim, check, source) = fetch_claim(&args.claim).await?;
    let pubkey = claim.response_pubkey()?;
    let headers_text = std::fs::read_to_string(&args.headers)
        .with_context(|| format!("reading {}", args.headers.display()))?;
    let headers = parse_header_dump(&headers_text);
    let body =
        std::fs::read(&args.body).with_context(|| format!("reading {}", args.body.display()))?;
    let now = now_unix();
    let checked_at = at.unwrap_or(now);
    let mut sources = args.revocations.clone();
    if let Some(u) = revocations_url_next_to(&source).filter(|_| !args.no_revocations) {
        sources.insert(0, u);
    }
    let (revs, rev_from, _) = read_revocation_lists(&sources).await?;
    let claim_revoked_unix = revs.revoked_from(&claim);
    let claim_expires_unix = claim.expires_unix()?;
    let request_body = args
        .request
        .as_ref()
        .map(|p| std::fs::read(p).with_context(|| format!("reading {}", p.display())))
        .transpose()?;
    let e = Expect {
        pubkey,
        claim_sha256: &claim.claim_sha256,
        served_model_id: &claim.served_model_id,
        request_id: args.request_id.as_deref(),
        requested_model: args.model_id.as_deref(),
        now_unix: checked_at,
        max_skew_secs: max_skew,
        claim_expires_unix,
        claim_revoked_unix,
    };
    let rx = ReceiptExpect {
        request_body: request_body.as_deref(),
        method: args.method.as_deref(),
        path: args.path.as_deref(),
        status: parse_status_dump(&headers_text),
        require: args.require_receipt,
    };
    let result = verify_signed_response(&headers, &body, &e, &rx);
    let origin = if source.starts_with("http://") || source.starts_with("https://") {
        Origin::Url(source.clone())
    } else {
        Origin::File(source.clone())
    };
    let result = result.and_then(|f| {
        match response_url_error(&claim, &origin, args.response_url.as_deref()) {
            Some(e) => Err(SigError::Url(e)),
            None => Ok(f),
        }
    });
    let wallet = match &check.wallet {
        WalletStatus::Verified(a) => Some(a.clone()),
        WalletStatus::NotSigned => None,
    };
    if args.json {
        let v = match &result {
            Ok(f) => serde_json::json!({
                "valid": true,
                "claim_source": source,
                "claim_sha256": claim.claim_sha256,
                "served_model_id": f.served_model_id,
                "request_id": f.request_id,
                "timestamp": f.timestamp(),
                "body_sha256": f.body_sha256(),
                "signatures": signature_names(f),
                "receipt": f.receipt.as_ref().map(receipt_json),
                "seller_wallet": wallet,
                "claim_expires_at": claim.expires_at,
                "revocation_lists": rev_from,
            }),
            Err(e) => serde_json::json!({
                "valid": false,
                "claim_source": source,
                "claim_sha256": claim.claim_sha256,
                "claim_expires_at": claim.expires_at,
                "revocation_lists": rev_from,
                "error": e.label(),
                "detail": e.to_string(),
            }),
        };
        let mut v = v;
        if let Some(t) = &args.at {
            v["checked_at"] = serde_json::Value::String(t.clone());
        }
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        match &result {
            Ok(f) => {
                println!(
                    "valid: signed by the response key of claim {}",
                    claim.claim_sha256
                );
                println!("  model      {}", f.served_model_id);
                println!("  request id {}", f.request_id);
                println!("  timestamp  {}", f.timestamp());
                println!("  signatures {}", signature_names(f).join(", "));
                match &f.receipt {
                    Some(r) => {
                        let u = &r.fields.usage;
                        let n = |t: Option<u64>| t.map_or_else(|| "-".into(), |n| n.to_string());
                        println!(
                            "  receipt    {} {} status {}, tokens {} in, {} out{}",
                            r.fields.method,
                            r.fields.path,
                            r.fields.status,
                            n(u.prompt_tokens),
                            n(u.completion_tokens),
                            if u.reported() { "" } else { " (not reported)" }
                        );
                        if !r.request_checked {
                            println!("             request body not compared (pass --request)");
                        }
                    }
                    None => println!("  receipt    none"),
                }
                match &wallet {
                    Some(a) => println!("  wallet     {a} (claim signature verified)"),
                    None => println!("  wallet     (claim not wallet-signed)"),
                }
                if let (Some(x), Ok(Some(xu))) = (&claim.expires_at, claim.expires_unix()) {
                    println!(
                        "  claim      expires {x} (in {})",
                        rough_duration(xu.abs_diff(now))
                    );
                }
                if !rev_from.is_empty() {
                    println!("  revoked    no (checked {})", rev_from.join(", "));
                }
            }
            Err(e) => println!("invalid: {e}"),
        }
        for w in &check.warnings {
            eprintln!("warning: {w}");
        }
    }
    if max_skew != DEFAULT_MAX_SKEW_SECS && result.is_ok() && !args.json {
        eprintln!("note: checked with a skew window of {max_skew} s");
    }
    if let (Some(t), Ok(_), false) = (&args.at, &result, args.json) {
        eprintln!("note: timestamp checked as of {t}, not now");
    }
    Ok(result.is_ok())
}
