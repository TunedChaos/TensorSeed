// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! `tensorseed ots info|verify|upgrade|stamp` (docs/plans/0.4.4.md, section 7).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use serde::Serialize;
use tensorseed_app::config::Config;
use tensorseed_app::ots::{
    self, Attestation, DetachedProof, OtsReport, OtsResult, OtsSubject, Status, VerifyRequest,
    calendar_uri_allowed,
};

use crate::cli::{OtsCmd, OtsInfoArgs, OtsStampArgs, OtsUpgradeArgs, OtsVerifyArgs};

/// Dispatch `tensorseed ots <subcommand>`.
pub async fn run(
    cmd: &OtsCmd,
    load: &dyn Fn() -> anyhow::Result<Config>,
) -> anyhow::Result<ExitCode> {
    match cmd {
        OtsCmd::Info(args) => info(args),
        OtsCmd::Verify(args) => verify(args, &load()?).await,
        OtsCmd::Upgrade(args) => upgrade(args, &load()?).await,
        OtsCmd::Stamp(args) => stamp(args, &load()?).await,
    }
}

#[derive(Serialize)]
struct InfoJson {
    proof: String,
    file_digest: String,
    status: &'static str,
    bitcoin_attestations: Vec<InfoBitcoin>,
    pending_attestations: Vec<InfoPending>,
    unknown_attestations: Vec<InfoUnknown>,
}

#[derive(Serialize)]
struct InfoBitcoin {
    height: u32,
    merkle_root: String,
}

#[derive(Serialize)]
struct InfoPending {
    uri: String,
    commitment: String,
    allowlisted: bool,
}

#[derive(Serialize)]
struct InfoUnknown {
    tag: String,
    payload_bytes: usize,
}

fn info(args: &OtsInfoArgs) -> anyhow::Result<ExitCode> {
    let raw = ots::read_proof_file(&args.proof)?;
    let proof = match DetachedProof::parse(&raw) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {}: {e}", args.proof.display());
            return Ok(ExitCode::from(1));
        }
    };

    let mut bitcoin = Vec::new();
    let mut pending = Vec::new();
    let mut unknown = Vec::new();
    for leaf in proof.leaves() {
        match leaf.attestation {
            Attestation::Bitcoin { height } => bitcoin.push(InfoBitcoin {
                height: *height,
                merkle_root: hex::encode(leaf.msg),
            }),
            Attestation::Pending { uri } => pending.push(InfoPending {
                uri: uri.clone(),
                commitment: hex::encode(leaf.msg),
                allowlisted: calendar_uri_allowed(uri, &[]).is_ok(),
            }),
            Attestation::Unknown { tag, payload } => unknown.push(InfoUnknown {
                tag: hex::encode(tag),
                payload_bytes: payload.len(),
            }),
        }
    }
    let status = if !bitcoin.is_empty() {
        "complete"
    } else if !pending.is_empty() {
        "pending"
    } else {
        "unknown"
    };

    if args.json {
        let doc = InfoJson {
            proof: args.proof.display().to_string(),
            file_digest: format!("sha256:{}", hex::encode(proof.file_digest)),
            status,
            bitcoin_attestations: bitcoin,
            pending_attestations: pending,
            unknown_attestations: unknown,
        };
        println!("{}", serde_json::to_string_pretty(&doc)?);
        return Ok(ExitCode::SUCCESS);
    }

    println!("proof        {}", args.proof.display());
    println!("  digest     sha256:{}", hex::encode(proof.file_digest));
    println!("  status     {status}");
    if !bitcoin.is_empty() {
        println!("\nbitcoin attestations");
        for b in &bitcoin {
            println!("  block {:<10} merkle_root {}", b.height, b.merkle_root);
        }
    }
    if !pending.is_empty() {
        println!("\npending calendars");
        for p in &pending {
            let note = if p.allowlisted {
                "allowlisted"
            } else {
                "not on default allowlist"
            };
            println!("  {} ({note})", p.uri);
        }
    }
    if !unknown.is_empty() {
        println!("\nignored attestations");
        for u in &unknown {
            println!("  tag {} ({} bytes)", u.tag, u.payload_bytes);
        }
    }
    Ok(ExitCode::SUCCESS)
}

async fn verify(args: &OtsVerifyArgs, cfg: &Config) -> anyhow::Result<ExitCode> {
    let (digest, proof_path, subject) = if let Some(hex_digest) = &args.digest {
        let d = ots::parse_digest_hex(hex_digest)?;
        let p = args
            .proof
            .clone()
            .context("--proof is required with --digest")?;
        (d, p, OtsSubject::File)
    } else {
        let file = args
            .file
            .as_ref()
            .context("a file path or --digest is required")?;
        let d = ots::sha256_file(file)?;
        let p = args
            .proof
            .clone()
            .unwrap_or_else(|| ots::default_ots_path(file));
        let subj = if file.file_name().and_then(|s| s.to_str()) == Some("SHA256SUMS") {
            OtsSubject::Release
        } else {
            OtsSubject::File
        };
        (d, p, subj)
    };

    let proof_bytes = ots::read_proof_file(&proof_path)?;
    let rep = ots::verify(
        cfg,
        VerifyRequest {
            digest,
            subject,
            proof_bytes,
            header_sources: args.header_sources.clone(),
            min_sources: args.min_sources,
            bitcoin_rpc: args.bitcoin_rpc.clone(),
            min_depth: args.min_depth,
            upgrade: args.upgrade,
            no_cache: args.no_cache,
            strict: args.strict,
        },
    )
    .await?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&rep)?);
    } else {
        print_verify_report(&rep, &proof_path);
    }
    Ok(ExitCode::from(rep.result.exit_code(args.strict)))
}

fn tag(s: Status) -> &'static str {
    match s {
        Status::Pass => "ok  ",
        Status::Fail => "FAIL",
        Status::Warn => "warn",
        Status::Skip => "skip",
    }
}

fn print_verify_report(r: &OtsReport, proof: &Path) {
    println!("proof        {}", proof.display());
    println!("  digest     {}", r.digest);
    if let Some(b) = &r.bitcoin {
        println!("  block      {} ({})", b.height, b.block_hash);
        println!(
            "  time       existed before about {} (unix {})",
            b.time_iso, b.time_unix
        );
        println!("  depth      {} confirmations", b.depth);
        println!("  sources    {}", b.sources.join(", "));
    }
    println!();
    for c in &r.checks {
        println!("  {} {:<16} {}", tag(c.status), c.name, c.detail);
    }
    if !r.warnings.is_empty() {
        println!("\nwarnings");
        for w in &r.warnings {
            println!("  - {w}");
        }
    }
    println!();
    match r.result {
        OtsResult::Complete => {
            if let Some(b) = &r.bitcoin {
                println!(
                    "result: complete; document existed before about {} (Bitcoin block {})",
                    b.time_iso, b.height
                );
            } else {
                println!("result: complete");
            }
        }
        OtsResult::Pending => println!(
            "result: pending; proves nothing yet (wait for calendar commitment and run `tensorseed ots upgrade` or pass `--upgrade`)"
        ),
        OtsResult::Failed => {
            println!("result: FAIL; do not rely on this timestamp proof")
        }
        OtsResult::Inconclusive => {
            println!("result: inconclusive; could not verify against Bitcoin headers")
        }
    }
}

async fn upgrade(args: &OtsUpgradeArgs, cfg: &Config) -> anyhow::Result<ExitCode> {
    let raw = ots::read_proof_file(&args.proof)?;
    let proof =
        DetachedProof::parse(&raw).with_context(|| format!("parsing {}", args.proof.display()))?;
    let outcome = ots::upgrade(cfg, proof, &args.calendars).await?;

    for s in &outcome.skipped_disallowed {
        eprintln!("warning: skipped disallowed calendar ({s})");
    }
    for e in &outcome.errors {
        eprintln!("warning: {e}");
    }

    if outcome.upgraded > 0 {
        let bytes = outcome.proof.to_bytes();
        if args.in_place {
            write_atomic(&args.proof, &bytes)?;
            println!(
                "upgraded {} attestation(s) and updated {}",
                outcome.upgraded,
                args.proof.display()
            );
        } else if let Some(out) = &args.out {
            write_new(out, &bytes)?;
            println!(
                "upgraded {} attestation(s) and wrote {}",
                outcome.upgraded,
                out.display()
            );
        } else {
            println!(
                "upgraded {} attestation(s) in memory; pass --in-place or --out <file.ots> to save",
                outcome.upgraded
            );
        }
    } else if !outcome.proof.bitcoin_heights().is_empty() {
        println!(
            "{} already has a Bitcoin attestation (no new upgrades)",
            args.proof.display()
        );
    } else {
        println!(
            "{} is still pending ({} calendar(s) waiting)",
            args.proof.display(),
            outcome.still_pending
        );
    }

    if !outcome.proof.bitcoin_heights().is_empty() {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::from(2))
    }
}

async fn stamp(args: &OtsStampArgs, cfg: &Config) -> anyhow::Result<ExitCode> {
    let out_path = args
        .out
        .clone()
        .unwrap_or_else(|| ots::default_ots_path(&args.file));
    if out_path.exists() {
        bail!(
            "{} already exists; remove it or pass --out with another path",
            out_path.display()
        );
    }

    let digest = ots::sha256_file(&args.file)?;
    let outcome = ots::stamp(cfg, digest, &args.calendars, args.min_calendars).await?;
    for w in &outcome.warnings {
        eprintln!("warning: {w}");
    }
    let bytes = outcome.proof.to_bytes();
    write_new(&out_path, &bytes)?;

    println!("wrote        {}", out_path.display());
    println!("  digest     sha256:{}", hex::encode(digest));
    println!("  calendars  {}", outcome.accepted.join(", "));
    println!(
        "  status     pending (run `tensorseed ots upgrade {} --in-place` in about a day)",
        out_path.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn write_new(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| {
            format!(
                "{} already exists or cannot be created; choose another path",
                path.display()
            )
        })?;
    f.write_all(bytes)
        .with_context(|| format!("writing {}", path.display()))?;
    f.sync_all()
        .with_context(|| format!("syncing {}", path.display()))?;
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp_path = PathBuf::from(tmp);
    std::fs::write(&tmp_path, bytes).with_context(|| format!("writing {}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}
