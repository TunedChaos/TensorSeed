// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! `tensorseed` binary. See `docs/SPEC.md` and <https://tensorseed.dev>.

mod attest;
mod attest_rpc;
mod catalog_cmd;
mod chain;
mod challenge;
mod claim_check;
mod cli;
mod consumer;
mod doctor;
mod follow_list_cmd;
mod gui;
mod harvest;
mod hf_auth;
mod inference;
mod keys;
mod mirrors;
mod models_check;
mod ots_cmd;
mod rpc;
mod serve;
mod signing;
mod torrents;

use std::process::ExitCode;

// Library modules, reachable as `crate::config` and so on from the CLI.
use tensorseed_app::{backend, config, follow};

use clap::Parser;
use tracing_subscriber::EnvFilter;

use cli::{Cli, Command, ConfigCmd, LogFormat, generate_completions, write_shell_docs};

/// Exit code used for commands that are not implemented yet.
const EXIT_NOT_IMPLEMENTED: u8 = 2;

fn init_tracing(format: LogFormat, verbose: u8) {
    let default = match verbose {
        0 => "info",
        1 => "debug",
        _ => "trace",
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        // No color codes in log files, journald, or pipes.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()));
    match format {
        LogFormat::Pretty => builder.init(),
        LogFormat::Json => builder.json().init(),
    }
}

/// Stack for the thread that drives the command. The async command tree
/// is deep, more so in unoptimized builds, and Windows gives the main
/// thread only 1 MiB where Linux gives 8 MiB. Use the Linux size everywhere.
const MAIN_STACK: usize = 8 * 1024 * 1024;

fn main() -> ExitCode {
    let main = std::thread::Builder::new()
        .name("main".into())
        .stack_size(MAIN_STACK)
        .spawn(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("start the async runtime")
                .block_on(async_main())
        })
        .expect("start the main thread");
    match main.join() {
        Ok(code) => code,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

async fn async_main() -> ExitCode {
    let cli = Cli::parse();
    init_tracing(cli.log_format, cli.verbose);
    match run(cli).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// The response skew window: `--max-skew` when given (the config is then
/// not read), else `verify.max_skew_secs` from the config.
fn max_skew(
    flag: Option<u64>,
    load: &dyn Fn() -> anyhow::Result<config::Config>,
) -> anyhow::Result<u64> {
    match flag {
        Some(_) => config::Verify::default().max_skew(flag),
        None => load()?.verify.max_skew(None),
    }
}

/// Exit 2 with the error, for commands whose 1 means "checked and failed".
fn usage_error(e: &anyhow::Error) -> ExitCode {
    eprintln!("error: {e:#}");
    ExitCode::from(2)
}

async fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    let path = cli
        .config
        .as_deref()
        .map(tensorseed_core::paths::native_path)
        .unwrap_or_else(config::default_path);
    let load = || config::load(&path);
    match &cli.command {
        Command::Completions { shell } => {
            generate_completions(*shell, &mut std::io::stdout())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::GenerateDocs { dir } => {
            write_shell_docs(dir)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Config(ConfigCmd::Path) => {
            println!("{}", path.display());
            Ok(ExitCode::SUCCESS)
        }
        Command::Config(ConfigCmd::Show) => {
            println!("{}", serde_json::to_string_pretty(&load()?)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Doctor(args) => doctor::run(&path, args).await,
        Command::Hf(cmd) => hf_auth::run(&load()?, cmd).await,
        Command::Gui(args) => gui::run(&path, args),
        Command::Catalog(cmd) => catalog_cmd::run(cmd, load, &path).await,
        Command::Harvest(args) => harvest::run(&load()?, args).await,
        Command::Publish {
            repo_id,
            repo_type,
            revision,
            allow_license,
        } => {
            harvest::publish(
                &load()?,
                repo_id,
                (*repo_type).into(),
                revision.as_deref(),
                allow_license,
            )
            .await
        }
        Command::Pull(args) => {
            let mut cfg = load()?;
            args.limits.apply(&mut cfg.torrent);
            cfg.torrent.validate()?;
            consumer::pull(&cfg, args).await
        }
        Command::Verify(args) => consumer::verify(&load()?, args).await,
        Command::List {
            filter,
            commercial,
            commercial_serving,
            json,
            no_wait,
            catalog,
        } => {
            let opts = consumer::ListOptions {
                filter: filter.clone(),
                commercial: *commercial,
                serving: commercial_serving.iter().map(|&c| c.into()).collect(),
                json: *json,
            };
            consumer::list(&load()?, &opts, *no_wait, catalog.as_deref()).await
        }
        Command::ServeInference(args) => inference::run(&load()?, &path, args).await,
        Command::ReferenceLogprobs(args) => challenge::reference(&load()?, args).await,
        Command::CheckEndpoint(args) => Ok(match max_skew(args.max_skew, &load) {
            Ok(skew) => challenge::check(args, skew).await,
            Err(e) => usage_error(&e),
        }),
        Command::CalibrateReference(args) => challenge::calibrate(args).await,
        Command::CheckClaim(args) => Ok(claim_check::run(&load()?, args).await),
        Command::ResponseKey(cmd) => signing::key_cmd(&path, cmd),
        Command::ClaimServing(args) => signing::claim_serving(&load()?, &path, args).await,
        Command::RevokeClaim(args) => signing::revoke_claim(&path, args),
        // Exit 1 means the claim or attestation failed its checks; any
        // other problem is 2, as in check-claim.
        Command::AttestServing(args) => Ok(attest::attest_serving(args)
            .await
            .unwrap_or_else(|e| usage_error(&e))),
        Command::CheckAttestation(args) => Ok(attest::check_attestation(args)
            .await
            .unwrap_or_else(|e| usage_error(&e))),
        Command::SignResponses(args) => signing::sign_responses(&load()?, &path, args).await,
        Command::VerifyResponse(args) => Ok(match max_skew(args.max_skew, &load) {
            Ok(skew) => signing::verify_response(args, skew).await,
            Err(e) => usage_error(&e),
        }),
        Command::Ots(cmd) => Ok(ots_cmd::run(cmd, &load)
            .await
            .unwrap_or_else(|e| usage_error(&e))),
        Command::Show {
            repo,
            repo_type,
            revision,
            no_wait,
            catalog,
        } => {
            consumer::show(
                &load()?,
                repo,
                (*repo_type).into(),
                revision.as_deref(),
                *no_wait,
                catalog.as_deref(),
            )
            .await
        }
        Command::Mirror(cmd) => mirrors::run(&load()?, cmd.clone()).await,
        Command::Seed {
            dir,
            duration,
            serve_catalog,
            limits,
            ratio_limit,
            seed_time,
        } => {
            let mut cfg = load()?;
            limits.apply(&mut cfg.torrent);
            if let Some(r) = ratio_limit {
                cfg.torrent.seed_ratio_limit = *r;
            }
            if let Some(t) = seed_time {
                cfg.torrent.seed_time_limit.clone_from(t);
            }
            cfg.torrent.validate()?;
            torrents::seed(&cfg, dir, duration.as_deref(), *serve_catalog).await
        }
        Command::Serve(args) => serve::run(load()?, args).await,
        Command::Jobs { show, clear } => {
            consumer::jobs(&load()?, show.as_deref(), clear.as_deref())
        }
        other => {
            tracing::debug!(command = other.name(), ?other, "parsed command");
            eprintln!(
                "tensorseed {}: not implemented yet (pre-alpha). See docs/MILESTONES.md.",
                other.name()
            );
            Ok(ExitCode::from(EXIT_NOT_IMPLEMENTED))
        }
    }
}
