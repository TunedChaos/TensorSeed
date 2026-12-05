// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! `tensorseed attest-serving` and `tensorseed check-attestation`
//! (docs/plans/multi-chain-claims.md, section 5.3). Both are offline by
//! default: they read files, build or check data, and print. Neither reads
//! a key file or needs a token, and neither ever sends a transaction.
//! `check-attestation --rpc` is the one opt-in exception: it reads the
//! attestation from a node the user names (see [`crate::attest_rpc`]) and
//! only reads.

use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, bail};
use tensorseed_app::claim_check::{RevocationInput, Status, parse_claim};
use tensorseed_app::signing::ServedClaim;
use tensorseed_attest::{
    AttestationPlan, AttestationReport, Check, PlanAction, ServingRecord, Verdict, encoder_for,
    gate_claim, targets,
};

use crate::claim_check::gather_revocations;

/// Largest claim or attestation copy read.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

fn read_capped(p: &Path, what: &str) -> anyhow::Result<Vec<u8>> {
    let name = p.to_string_lossy();
    if name.starts_with("http://") || name.starts_with("https://") {
        bail!(
            "{what} must be a file: these commands are offline unless you pass --rpc. Save it first (for example with curl) and pass the file"
        );
    }
    let meta = std::fs::metadata(p).with_context(|| format!("reading {name}"))?;
    if meta.len() > MAX_BYTES {
        bail!("{name} is larger than {MAX_BYTES} bytes");
    }
    std::fs::read(p).with_context(|| format!("reading {name}"))
}

/// Read a claim and check that it is the document it says it is.
fn load_claim(p: &Path) -> anyhow::Result<ServedClaim> {
    let raw = read_capped(p, "the claim")?;
    parse_claim(&raw).with_context(|| format!("{}", p.display()))
}

async fn revocation_input(extra: &[String]) -> anyhow::Result<RevocationInput> {
    gather_revocations(
        None,
        extra,
        "revocation lists were not read; pass --revocations to check the seller's list or your marketplace's"
            .into(),
    )
    .await
}

fn tag(s: Status) -> &'static str {
    match s {
        Status::Pass => "ok  ",
        Status::Fail => "FAIL",
        Status::Warn => "warn",
        Status::Skip => "skip",
    }
}

fn print_checks(checks: &[Check]) {
    for c in checks {
        println!("  {} {:<16} {}", tag(c.status), c.name, c.detail);
    }
}

/// `tensorseed attest-serving`.
pub async fn attest_serving(args: &crate::cli::AttestServingArgs) -> anyhow::Result<ExitCode> {
    if args.list_targets {
        let t = targets();
        if args.json {
            println!("{}", serde_json::to_string_pretty(&t)?);
        } else {
            for x in &t {
                println!(
                    "{:<18} wallets: {:<12} {}",
                    x.target,
                    x.wallet_kinds.join(","),
                    x.note
                );
            }
        }
        return Ok(ExitCode::SUCCESS);
    }
    let target = args.target.as_deref().context("--target is required")?;
    let (enc, mut opts) = encoder_for(target)?;
    if args.authority.is_some() && enc.id() != "sas" {
        bail!(
            "--authority is for sas targets; an EAS schema registration can be sent by any wallet"
        );
    }
    opts.authority.clone_from(&args.authority);
    if args.blockhash.is_some() && enc.id() != "sas" {
        bail!(
            "--blockhash is for sas targets: an EVM wallet fills in the nonce and gas itself, so there is no transaction to build"
        );
    }
    opts.blockhash.clone_from(&args.blockhash);
    opts.chain_id = args.chain_id;
    opts.eas.clone_from(&args.eas);
    opts.schema_registry.clone_from(&args.schema_registry);

    let plan = if args.register_schema {
        enc.registration_plan(&opts)?
    } else if let Some(uid) = &args.revoke {
        // Revoking is exactly what an expired or revoked claim needs, so
        // the claim is read for its wallet only.
        let claim = load_claim(args.claim.as_deref().context("a claim file is required")?)?;
        opts.attester.clone_from(&claim.seller_wallet);
        let Some(wallet) = opts.attester.clone() else {
            bail!("the claim has no seller_wallet, so no wallet made an attestation of it");
        };
        let uid = if !uid.trim().is_empty() {
            uid.clone()
        } else if enc.id() == "sas" {
            // The attestation address is derived from the claim.
            let a = tensorseed_attest::sas::addresses(&wallet, Some(&claim.claim_sha256))?;
            tensorseed_attest::sas::encode_address(
                &a.attestation.context("no attestation address")?,
            )
        } else {
            bail!("--revoke needs the attestation UID for an EAS target (0x and 64 hex)");
        };
        enc.revoke_plan(&uid, &opts)?
    } else {
        let claim = load_claim(args.claim.as_deref().context("a claim file is required")?)?;
        let now = crate::signing::now_unix();
        let revs = revocation_input(&args.revocations).await?;
        let checks = gate_claim(&claim, &revs, now);
        if checks.iter().any(|c| c.status == Status::Fail) {
            eprintln!("error: the claim fails its checks, so no attestation is planned:");
            for c in checks.iter().filter(|c| c.status == Status::Fail) {
                eprintln!("  FAIL {:<16} {}", c.name, c.detail);
            }
            return Ok(ExitCode::from(1));
        }
        let rec = ServingRecord::from_claim(&claim)?;
        let mut plan = enc.plan(&rec, &opts)?;
        // What the checks could not settle goes into the plan itself.
        for c in checks
            .iter()
            .filter(|c| matches!(c.status, Status::Warn | Status::Skip))
        {
            plan.warnings.push(format!("{}: {}", c.name, c.detail));
        }
        plan
    };
    emit(&plan, args)?;
    Ok(ExitCode::SUCCESS)
}

fn emit(plan: &AttestationPlan, args: &crate::cli::AttestServingArgs) -> anyhow::Result<()> {
    let mut json = serde_json::to_string_pretty(plan)?;
    json.push('\n');
    if let Some(out) = &args.out {
        // Never overwrite: a plan that was reviewed must not change under it.
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(out)
            .with_context(|| {
                format!(
                    "{} already exists or cannot be created; choose another path",
                    out.display()
                )
            })?;
        f.write_all(json.as_bytes())?;
        print_text(plan);
        println!("\nwrote {}", out.display());
    } else if args.json {
        print!("{json}");
    } else {
        print_text(plan);
    }
    Ok(())
}

fn print_text(p: &AttestationPlan) {
    println!("plan       {} ({})", p.target, p.action.as_str());
    if let Some(c) = &p.chain {
        println!("chain      {} (id {})", c.name, c.id);
    }
    if let Some(c) = &p.cluster {
        println!(
            "cluster    solana {} (genesis hash {})",
            c.name, c.genesis_hash
        );
    }
    match (&p.action, &p.from) {
        (PlanAction::RegisterSchema, Some(f)) if p.instructions.is_some() => {
            println!("send from  {f} (it signs and pays the rent)")
        }
        (PlanAction::RegisterSchema, _) => {
            println!("send from  any wallet of yours (it pays the gas)")
        }
        (_, Some(f)) => println!("send from  {f}"),
        (_, None) => println!("send from  the wallet that made the attestation"),
    }
    if let Some(t) = &p.to {
        println!("send to    {t}");
    }
    if let Some(v) = &p.value {
        println!("value      {v}");
    }
    if let Some(d) = &p.calldata {
        println!("calldata   {d}");
    }
    if let Some(ixs) = &p.instructions {
        println!("\ninstructions (one transaction, in this order)");
        for (i, ix) in ixs.iter().enumerate() {
            println!("  {}. {} (program {})", i + 1, ix.name, ix.program_id);
            for a in &ix.accounts {
                let role = match (a.signer, a.writable) {
                    (true, true) => "signer, writable",
                    (true, false) => "signer",
                    (false, true) => "writable",
                    (false, false) => "read only",
                };
                println!("       {:<20} {} ({role})", a.name, a.pubkey);
            }
            println!("       data (base64)        {}", ix.data_base64);
        }
    }
    if let Some(t) = &p.transaction {
        println!(
            "\nunsigned transaction ({}, {} bytes; every signature is zero)",
            t.version, t.bytes
        );
        println!("  fee payer          {}", t.fee_payer);
        println!("  signers            {}", t.signers.join(", "));
        println!("  recent blockhash   {}", t.recent_blockhash);
        println!("  message (base64)   {}", t.message_base64);
        println!("  transaction (base64) {}", t.transaction_base64);
        println!("  transaction (base58) {}", t.transaction_base58);
    }
    if let Some(u) = &p.schema_uid {
        println!("schema uid {u}");
    }
    if let Some(h) = &p.record_sha256 {
        println!("record     {h}");
    }
    if let Some(h) = &p.claim_sha256 {
        println!("claim      {h}");
    }
    if let Some(pl) = &p.payload {
        println!(
            "payload    {}",
            serde_json::to_string(pl).unwrap_or_default()
        );
    }
    println!("\nfields");
    for f in &p.decoded {
        println!("  {:<18} {}", f.name, f.value);
    }
    if !p.warnings.is_empty() {
        println!("\nbefore you send");
        for w in &p.warnings {
            println!("  - {w}");
        }
    }
    println!("\nsteps");
    for (i, s) in p.steps.iter().enumerate() {
        println!("  {}. {s}", i + 1);
    }
}

/// Read the attestation from the `--rpc` nodes: for EAS the one named by
/// `--uid` or `--tx`, for sas the accounts derived from the claim.
async fn read_chain(
    args: &crate::cli::CheckAttestationArgs,
    mut opts: tensorseed_attest::EncodeOptions,
    claim: &ServedClaim,
) -> anyhow::Result<crate::attest_rpc::ChainResult> {
    let endpoints = || {
        args.rpc
            .iter()
            .map(|s| crate::rpc::Endpoint::parse(s))
            .collect::<anyhow::Result<Vec<_>>>()
    };
    if let Some(name) = args.target.strip_prefix("sas:") {
        if args.uid.is_some() || args.tx.is_some() {
            bail!("--uid and --tx are for EAS targets; for sas the addresses come from the claim");
        }
        if args.chain_id.is_some() || args.eas.is_some() {
            bail!("--chain-id and --eas are for EAS targets, not sas");
        }
        if args.rpc_block != "finalized" {
            bail!("a sas target is always read at the finalized commitment; leave out --rpc-block");
        }
        let cluster = tensorseed_attest::sas::cluster(name)?;
        let wallet = claim
            .seller_wallet
            .as_deref()
            .context("the claim has no seller_wallet, so there is no attestation to read")?;
        let addresses = tensorseed_attest::sas::addresses(wallet, Some(&claim.claim_sha256))?;
        let endpoints = endpoints()?;
        return crate::attest_rpc::read_sas(&crate::attest_rpc::SasRequest {
            cluster,
            endpoints: &endpoints,
            addresses,
            code_sha256: tensorseed_attest::sas::PROGRAM_CODE_SHA256,
            strict_authority: args.strict_authority,
        })
        .await;
    }
    if args.strict_authority {
        bail!("--strict-authority is for sas targets: an EAS contract has no upgrade authority");
    }
    if !args.target.starts_with("eas") {
        bail!(
            "--rpc reads an EAS or sas attestation; the {} target has no chain to read",
            args.target
        );
    }
    if args.uid.is_none() && args.tx.is_none() {
        bail!("--rpc needs --uid or --tx for an EAS target");
    }
    opts.chain_id = args.chain_id;
    opts.eas.clone_from(&args.eas);
    let target = tensorseed_attest::eas::rpc_target(&opts)?;
    let endpoints = endpoints()?;
    crate::attest_rpc::read_eas(&crate::attest_rpc::ReadRequest {
        target: &target,
        endpoints: &endpoints,
        uid: args.uid.as_deref(),
        tx: args.tx.as_deref(),
        tag: &args.rpc_block,
    })
    .await
}

/// `tensorseed check-attestation`.
pub async fn check_attestation(
    args: &crate::cli::CheckAttestationArgs,
) -> anyhow::Result<ExitCode> {
    let (enc, opts) = encoder_for(&args.target)?;
    let claim = load_claim(&args.claim)?;
    let mut copies = Vec::new();
    for p in &args.attestation {
        copies.push(read_capped(p, "the attestation copy")?);
    }
    let mut chain = None;
    if !args.rpc.is_empty() {
        // A problem with the chain read itself (a bad URL, no answer, the
        // wrong chain, nodes that disagree, a transaction that is not
        // final) is not a verdict about the claim: exit 2.
        match read_chain(args, opts, &claim).await {
            Ok(r) => {
                copies.extend(r.copy.clone());
                chain = Some(r);
            }
            Err(e) => {
                eprintln!("error: {e:#}");
                return Ok(ExitCode::from(2));
            }
        }
    }
    let revs = revocation_input(&args.revocations).await?;
    let mut rep = tensorseed_attest::check_attestation(
        enc.as_ref(),
        &args.target,
        &claim,
        &revs,
        &copies,
        crate::signing::now_unix(),
    )?;
    if let Some(c) = chain {
        if c.copy.is_none() {
            for k in &mut rep.checks {
                if k.name == "attestation" {
                    k.detail = "not read: the contract or program check failed".into();
                }
            }
        }
        rep.add_chain_read(c.read, c.checks);
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&rep)?);
    } else {
        print_report(&rep, &args.claim);
    }
    Ok(ExitCode::from(
        u8::try_from(rep.verdict.exit_code()).unwrap_or(2),
    ))
}

fn print_report(r: &AttestationReport, claim: &Path) {
    println!("claim        {}", claim.display());
    println!("  sha256     {}", r.claim_sha256);
    if let Some(h) = &r.record_sha256 {
        println!("  record     {h}");
    }
    println!("  target     {}", r.target);
    if let Some(c) = &r.read {
        let from: Vec<&str> = c.endpoints.iter().map(|e| e.endpoint.as_str()).collect();
        let block = c.endpoints.first().map_or(0, |e| e.block);
        if let Some(cl) = &c.cluster {
            println!(
                "  read       solana {cl} program {} at {} slot {block} from {}",
                c.contract,
                c.block_tag,
                from.join(", ")
            );
        } else {
            println!(
                "  read       chain {} contract {} at {} block {block} from {}",
                c.chain_id,
                c.contract,
                c.block_tag,
                from.join(", ")
            );
        }
    }
    println!();
    print_checks(&r.checks);
    println!();
    match r.verdict {
        Verdict::Pass => println!("result: pass; the attestation vouches for this claim"),
        Verdict::Fail => println!("result: FAIL; do not rely on this attestation for this claim"),
        Verdict::Inconclusive => {
            println!("result: inconclusive; a revocation list could not be read in full")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_refused_because_the_commands_are_offline() {
        let e = read_capped(Path::new("https://example.com/claim.json"), "the claim")
            .unwrap_err()
            .to_string();
        assert!(e.contains("offline"), "{e}");
    }
}
