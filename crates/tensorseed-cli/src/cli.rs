// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Command line definition (spec section 9).
//!
//! The `///` comments on these types double as clap's `--help` text, so
//! they use the placeholder style of a terminal (`<dir>`, `org/name[@rev]`)
//! instead of Markdown. The rustdoc lints that would flag those
//! placeholders as HTML tags or links are allowed for this module only.

#![allow(rustdoc::invalid_html_tags, rustdoc::broken_intra_doc_links)]

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use tensorseed_core::commercial::CommercialServing;
use tensorseed_core::keys::RepoType;

/// Tensorseed: verifiable, chain anchored mirrors of open Hugging Face models.
#[derive(Debug, Parser)]
#[command(name = "tensorseed", version, about, long_about = None)]
pub struct Cli {
    /// Path to the config file (default: ~/.config/tensorseed/tensorseed.toml, or %APPDATA%\tensorseed\tensorseed.toml on Windows).
    #[arg(long, global = true, env = "TENSORSEED_CONFIG")]
    pub config: Option<PathBuf>,

    /// Log output format.
    #[arg(long, global = true, value_enum, default_value_t = LogFormat::Pretty)]
    pub log_format: LogFormat,

    /// Increase verbosity (-v debug, -vv trace).
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,

    /// Command to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Shells that `tensorseed completions` can generate a script for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CompletionShell {
    /// Bash.
    Bash,
    /// Zsh.
    Zsh,
    /// Fish.
    Fish,
    /// PowerShell.
    PowerShell,
}

impl From<CompletionShell> for clap_complete::Shell {
    fn from(shell: CompletionShell) -> Self {
        match shell {
            CompletionShell::Bash => Self::Bash,
            CompletionShell::Zsh => Self::Zsh,
            CompletionShell::Fish => Self::Fish,
            CompletionShell::PowerShell => Self::PowerShell,
        }
    }
}

/// Log formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    /// Human readable.
    Pretty,
    /// One JSON object per line.
    Json,
}

/// Repo type argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RepoTypeArg {
    /// Model repository.
    Model,
    /// Dataset repository.
    Dataset,
}

impl From<RepoTypeArg> for RepoType {
    fn from(v: RepoTypeArg) -> Self {
        match v {
            RepoTypeArg::Model => RepoType::Model,
            RepoTypeArg::Dataset => RepoType::Dataset,
        }
    }
}

/// Commercial serving mark argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CommercialServingArg {
    /// Permissive license.
    Allowed,
    /// Commercial use allowed with conditions.
    Restricted,
    /// Non-commercial or research only.
    Forbidden,
    /// Missing, custom, or unrecognized license.
    Unknown,
}

impl From<CommercialServingArg> for CommercialServing {
    fn from(v: CommercialServingArg) -> Self {
        match v {
            CommercialServingArg::Allowed => Self::Allowed,
            CommercialServingArg::Restricted => Self::Restricted,
            CommercialServingArg::Forbidden => Self::Forbidden,
            CommercialServingArg::Unknown => Self::Unknown,
        }
    }
}

/// Runtime argument for `serve-inference`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RuntimeArg {
    /// llama.cpp for GGUF files, vLLM for safetensors.
    Auto,
    /// llama.cpp `llama-server`.
    LlamaCpp,
    /// vLLM `vllm serve`.
    Vllm,
}

/// Top level commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check config, catalog backend, credentials, ports, and disk space.
    ///
    /// Each check prints ok, warn, or fail. Exits 1 when any check fails.
    Doctor(DoctorArgs),
    /// Manage the catalog.
    #[command(subcommand)]
    Catalog(CatalogCmd),
    /// Publish one Hugging Face repo revision.
    Publish {
        /// Hugging Face repo id (org/name).
        repo_id: String,
        /// Repo type.
        #[arg(long = "type", value_enum, default_value_t = RepoTypeArg::Model)]
        repo_type: RepoTypeArg,
        /// Commit SHA to publish (default: current main).
        #[arg(long)]
        revision: Option<String>,
        /// Accept this license id for this run even though it is not on the
        /// allowlist (repeatable), e.g. `--allow-license other` for your own
        /// repo. Gated, private, and takedown rules still apply.
        #[arg(long = "allow-license", value_name = "ID")]
        allow_license: Vec<String>,
    },
    /// Publish every target in the config.
    Sync,
    /// Mirror repos from the Hugging Face Hub while it is available
    /// (watchlist in `[harvest]`).
    Harvest(HarvestArgs),
    /// Download and verify a repo revision.
    Pull(PullArgs),
    /// Seed published revisions (storage.local_dir and torrent targets) or
    /// pulled directories over BitTorrent.
    Seed {
        /// Seed these directories instead: a pulled directory (with
        /// `.tensorseed/torrent`) or a published tree (with `t/`).
        #[arg(long)]
        dir: Vec<PathBuf>,
        /// Stop after this long (30s, 10m, 2h, 1d; default: until Ctrl-C).
        #[arg(long = "for")]
        duration: Option<String>,
        /// Also subscribe to and serve the catalog (not implemented yet).
        #[arg(long)]
        serve_catalog: bool,
        /// Swarm limits for this run.
        #[command(flatten)]
        limits: SwarmArgs,
        /// Stop seeding a torrent once it uploaded this multiple of its size
        /// (overrides torrent.seed_ratio_limit; 0 for no limit).
        #[arg(long, value_name = "RATIO")]
        ratio_limit: Option<f64>,
        /// Stop seeding a torrent after it seeded this long (30m, 12h, 7d;
        /// overrides torrent.seed_time_limit; 0 for no limit).
        #[arg(long, value_name = "DURATION")]
        seed_time: Option<String>,
    },
    /// Run the long lived seeder: sync the catalog on a timer, seed the
    /// selected revisions, drop takedowns, optionally fetch new revisions,
    /// serve files over HTTP, and report health (spec 8.3).
    Serve(ServeArgs),
    /// Re-hash a local copy against a signed manifest or the Hub's hashes.
    Verify(VerifyArgs),
    /// Serve a verified local copy through an OpenAI compatible inference
    /// engine you install separately (llama.cpp for GGUF, vLLM for
    /// safetensors).
    ///
    /// The copy is verified against the signed manifest first and is never
    /// served when verification fails. Licenses marked forbidden for
    /// commercial serving are refused unless `--i-have-rights` is passed.
    ///
    /// Tensorseed does not bundle an engine. Install llama.cpp's
    /// `llama-server` for GGUF files (`winget install llama.cpp`, `brew
    /// install llama.cpp`, your distribution's package, or
    /// <https://github.com/ggml-org/llama.cpp/releases>) or vLLM for
    /// safetensors (`pip install vllm`; Linux with a supported GPU).
    /// Tensorseed looks for it on PATH, at `inference.llama_server` or
    /// `inference.vllm` in the config, or in
    /// `TENSORSEED_INFERENCE__LLAMA_SERVER` or `TENSORSEED_INFERENCE__VLLM`
    /// for one run. Without it, serve-inference stops with an error that says
    /// what to install, and `--print-command` still prints the command. See
    /// docs/SELL-INFERENCE.md.
    ServeInference(ServeInferenceArgs),
    /// Generate expected next-token logprobs for a verified copy
    /// (`ts.reference-logprobs/1`), for logprob challenges.
    ///
    /// The copy is verified against the signed manifest first. The runtime
    /// is started the same way serve-inference starts it (on a private
    /// loopback port), or an already running endpoint is used with
    /// `--endpoint`. The output file holds the challenge prompts and is
    /// secret until revealed; `--commitment` writes the public part
    /// (`set_hash`). See docs/plans/verified-serving.md section 5.2.
    ReferenceLogprobs(ReferenceLogprobsArgs),
    /// Send logprob challenges from a reference file to an OpenAI
    /// compatible endpoint and compare the answers within tolerances.
    ///
    /// The verdict is decided over the set (`ts.set-decision/1`): the run
    /// fails when more than `--max-fail-fraction` of the scored challenges
    /// fail or their median deviation is above `--max-median`, and always
    /// when a response is unsigned or badly signed under a claim.
    /// Tolerances come from the flags, else from the reference file's
    /// calibration (`calibrate-reference`), else the defaults.
    ///
    /// Under a claim, its `expires_at` and revocations are honored as
    /// `check-claim` honors them: the seller's revocation list is fetched,
    /// a revocation in effect fails the run, one dated in the future is a
    /// warning, and a list that cannot be read makes a passing run
    /// inconclusive (`--no-revocations` skips it).
    ///
    /// Exit status: 0 pass, 1 fail, 2 inconclusive or unsupported (also
    /// for errors that prevent a verdict).
    CheckEndpoint(CheckEndpointArgs),
    /// Measure how far an honest endpoint's logprobs drift from a
    /// reference set, and write calibrated tolerances into a copy of it.
    ///
    /// Point it at an endpoint you run yourself that serves the same
    /// verified file. It sends every challenge `--runs` times, records the
    /// spread, and writes the reference file again with a `calibration`
    /// block, which is covered by `set_hash` (so the set gets a new
    /// `set_hash`; publish that one). `check-endpoint` then uses the
    /// calibrated tolerances unless flags override them.
    CalibrateReference(CalibrateReferenceArgs),
    /// Check a seller's `ts.served-weights/1` claim against a catalog you
    /// trust.
    ///
    /// SOURCE is the endpoint base URL (the claim is read from
    /// `/.well-known/tensorseed/served-weights.json` under it), a claim
    /// URL ending in `.json`, or a local file. Checks: `claim_sha256`
    /// under the canonical rule, the fields, the wallet signature when
    /// present, that `public_base_url` is where the claim was fetched,
    /// that the catalog the claim names is one you trust (the default
    /// catalog or one added with `catalog add`) and its signed manifest
    /// for the revision matches the claim's manifest hash, key, and files,
    /// no takedown, catalog freshness (synced now unless `--no-wait`), and
    /// the commercial serving mark recomputed from the catalog's license
    /// (the seller's own mark is not trusted).
    ///
    /// Also checks `expires_at` and revocations: the seller's list at
    /// `/.well-known/tensorseed/revocations.json` next to a claim fetched
    /// from its well-known path, plus any `--revocations` you pass. A
    /// seller list that cannot be read or does not parse makes a passing
    /// run inconclusive (the claim may be revoked); `--no-revocations`
    /// skips it.
    ///
    /// Exit status: 0 pass, 1 fail, 2 inconclusive (for example the claim,
    /// the catalog, or the seller's revocation list could not be read) or
    /// an error (a `--revocations` list could not be read).
    CheckClaim(CheckClaimArgs),
    /// Create or show the Ed25519 response signing key.
    ///
    /// The key lives in an owner-only file next to the config file
    /// (`response-key.json`). The secret is never printed or taken on the
    /// command line; only the public key is shown.
    #[command(subcommand)]
    ResponseKey(ResponseKeyCmd),
    /// Write the `ts.served-weights/1` claim for an engine you run
    /// yourself, or attach a wallet signature to an existing claim.
    ///
    /// The copy is verified against the signed manifest first. With
    /// `--wallet` the claim names your wallet and the command prints the
    /// exact message to sign in your own wallet: EIP-191 (personal_sign)
    /// for a bare 0x wallet, a raw Ed25519 message signature for a
    /// `solana:` wallet. Tensorseed never holds wallet keys. Run again
    /// with `--sig` to check and attach the signature.
    ClaimServing(ClaimServingArgs),
    /// Revoke a `ts.served-weights/1` claim.
    ///
    /// Signs a revocation with your response key (or attaches a signature
    /// made in your own wallet) and adds it to `revocations.json`
    /// next to the claim. The signing proxy serves that file at
    /// `/.well-known/tensorseed/revocations.json`. A revocation cannot be
    /// taken back; write a new claim to serve again.
    RevokeClaim(RevokeClaimArgs),
    /// Print the data a wallet sends to publish a claim as a public,
    /// revocable attestation.
    ///
    /// Reads a claim file (offline), runs the same document, expiry, and
    /// revocation checks as `check-claim` (a claim that fails them is
    /// refused), derives a `ts.serving-record/1` from it, and prints a
    /// `ts.attestation-plan/1`: the exact call data, a readable decode of
    /// every field, and the steps for the wallet owner. The sender is
    /// always the claim's `seller_wallet`.
    ///
    /// Tensorseed holds no key, reads no key file, never sends anything,
    /// and needs no token. The plan is data; you send it from your own
    /// wallet. An attestation is a statement by the seller, not proof of
    /// what runs, and a claim is checked without one.
    ///
    /// `--list-targets` shows the encoders. `--revoke UID` prints the
    /// revocation plan for an attestation you made. `--register-schema`
    /// prints the one-time schema registration for a deployment that does
    /// not have the Tensorseed schema yet.
    ///
    /// Exit status: 0 plan printed, 1 the claim failed its checks (no plan),
    /// 2 an error (a bad option, an unreadable file, a claim that cannot be
    /// attested).
    AttestServing(AttestServingArgs),
    /// Check a copy of an on-chain attestation against a claim, offline.
    ///
    /// The copy is JSON saved from an explorer or from a read-only call
    /// (see docs/INTEGRATE-A-MARKETPLACE.md for the form). The attester
    /// must be the claim's `seller_wallet`, every field must equal what the
    /// claim gives, and the attestation must not be revoked or expired. A
    /// revocation of the claim (from `--revocations`) or of the
    /// attestation each count as revoked. Two live attestations for one
    /// endpoint and model id with different claims are a warning.
    ///
    /// Exit status: 0 pass, 1 fail, 2 inconclusive (a revocation list could
    /// not be read in full) or an error (a file could not be read).
    CheckAttestation(CheckAttestationArgs),
    /// Run the signing proxy in front of an OpenAI compatible engine.
    ///
    /// The engine (llama.cpp's `llama-server` or vLLM) is not bundled: you
    /// install and start it yourself, and the proxy forwards to it.
    ///
    /// Requests and headers pass through unchanged. JSON responses get
    /// `X-Tensorseed-*` signature headers; event streams end with a signed
    /// SSE comment. The claim is served at
    /// `/.well-known/tensorseed/served-weights.json`.
    SignResponses(SignResponsesArgs),
    /// Verify a signed response against a `ts.served-weights/1` claim.
    ///
    /// Exit status: 0 valid, 1 invalid or unsigned, 2 error.
    VerifyResponse(VerifyResponseArgs),
    /// Bitcoin timestamps via OpenTimestamps (keyless: never holds a key or
    /// broadcasts a transaction).
    #[command(subcommand)]
    Ots(OtsCmd),
    /// List catalog entries.
    ///
    /// Each row shows a commercial serving mark derived from the license id
    /// (allowed, restricted, forbidden, or unknown). The mark is not legal
    /// advice; read the license before serving a model commercially.
    List {
        /// Filter by repo id substring.
        #[arg(long)]
        filter: Option<String>,
        /// Only entries whose license permits commercial use (marked
        /// allowed or restricted).
        #[arg(long)]
        commercial: bool,
        /// Only entries with this commercial serving mark (repeatable).
        #[arg(long = "commercial-serving", value_enum, value_name = "MARK")]
        commercial_serving: Vec<CommercialServingArg>,
        /// Print one JSON document (`ts.list/1`) instead of text.
        #[arg(long)]
        json: bool,
        /// Use the local catalog copy without syncing.
        #[arg(long)]
        no_wait: bool,
        /// List this subscribed catalog only.
        #[arg(long, value_name = "NAME")]
        catalog: Option<String>,
    },
    /// Print a manifest from the catalog.
    Show {
        /// Hugging Face repo id (org/name[@commit]).
        repo: String,
        /// Repo type.
        #[arg(long = "type", value_enum, default_value_t = RepoTypeArg::Model)]
        repo_type: RepoTypeArg,
        /// Commit SHA (default: latest).
        #[arg(long)]
        revision: Option<String>,
        /// Use the local catalog copy without syncing.
        #[arg(long)]
        no_wait: bool,
        /// Use this subscribed catalog (required when two catalogs disagree on hashes).
        #[arg(long, value_name = "NAME")]
        catalog: Option<String>,
    },
    /// Write a tombstone for a repo and optionally delete webseed objects.
    Takedown {
        /// Hugging Face repo id (org/name).
        repo_id: String,
        /// Reason for the takedown.
        #[arg(long)]
        reason: String,
        /// Specific revisions (default: all).
        #[arg(long, num_args = 1..)]
        revisions: Vec<String>,
        /// Also delete webseed objects.
        #[arg(long)]
        delete_webseed: bool,
    },
    /// Inspect and manage resumable jobs.
    Jobs {
        /// Show the files of this job.
        #[arg(long)]
        show: Option<String>,
        /// Delete the record of this job (files on disk are kept).
        #[arg(long)]
        clear: Option<String>,
    },
    /// Manage mirror lists (local mirrors.toml and the signed published list).
    #[command(subcommand)]
    Mirror(MirrorCmd),
    /// Inspect configuration.
    #[command(subcommand)]
    Config(ConfigCmd),
    /// Hugging Face token: login, logout, and status.
    #[command(subcommand)]
    Hf(HfCmd),
    /// Open Tensorseed Desktop, if it is installed.
    ///
    /// Looks for the `tensorseed-desktop` binary in `TENSORSEED_DESKTOP`,
    /// next to this binary, on PATH, and in the standard install locations
    /// (and the Flatpak `dev.tensorseed.Tensorseed`, or
    /// `dev.tensorseed.desktop` from the 0.3.x bundles). Desktop gets the same
    /// config file. With a target, it opens that entry page. Prints where
    /// to get Desktop when it is not installed. The CLI links no GUI code.
    Gui(GuiArgs),
    /// Print a shell completion script (bash, zsh, fish, or powershell).
    Completions {
        /// Shell to generate completions for.
        shell: CompletionShell,
    },
    /// Write shell completions and man pages into a directory (`just generate-docs`).
    #[command(hide = true)]
    GenerateDocs {
        /// Output directory (`completions/` and `man/` are created under it).
        dir: PathBuf,
    },
}

/// `hf` subcommands.
#[derive(Debug, Clone, Subcommand)]
pub enum HfCmd {
    /// Save a Hugging Face token for Tensorseed (0600 on Unix, user-only ACL on Windows).
    Login,
    /// Remove the token saved by `tensorseed hf login`.
    Logout,
    /// Show the account and token source without printing the token.
    Status,
}

/// `mirror` subcommands.
#[derive(Debug, Clone, Subcommand)]
pub enum MirrorCmd {
    /// Add or replace (by name or URL) a mirror in the local mirrors.toml.
    Add {
        /// Public base URL of the mirrored tree.
        url: Option<String>,
        /// Unique name.
        #[arg(long)]
        name: Option<String>,
        /// http | s3 | r2 | b2 | vultr | wasabi | minio | aws | torrent.
        #[arg(long, default_value = "http")]
        provider: String,
        /// Lower is tried first.
        #[arg(long, default_value_t = 100)]
        priority: i64,
        /// Magnet link (torrent mirrors).
        #[arg(long)]
        magnet: Option<String>,
        /// Free text label.
        #[arg(long)]
        label: Option<String>,
        /// Only use for catalogs signed by this minisign public key.
        #[arg(long)]
        pubkey: Option<String>,
        /// Keep the entry but do not use it.
        #[arg(long)]
        disabled: bool,
    },
    /// Remove a mirror by name or URL.
    Remove {
        /// Name or URL.
        name_or_url: String,
    },
    /// Show the merged mirror ranking.
    List {
        /// Do not fetch the published list; use the cached copy.
        #[arg(long)]
        offline: bool,
    },
    /// Sign a mirror list and publish it as <catalog>/mirrors.toml.
    Publish {
        /// List to publish (default: the local mirrors.toml).
        #[arg(long)]
        file: Option<std::path::PathBuf>,
    },
}

/// `catalog` subcommands.
#[derive(Debug, Subcommand)]
pub enum CatalogCmd {
    /// Create a new catalog through the configured backend.
    Create {
        /// Chia: return right after submitting the store instead of waiting
        /// for it to confirm on chain (imports and publishes need it confirmed).
        #[arg(long)]
        no_wait: bool,
    },
    /// Generate a publisher key pair (minisign format).
    Keygen {
        /// Directory for `<name>.key` and `<name>.pub` (default ~/.config/tensorseed, or %APPDATA%\tensorseed on Windows).
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// File name stem.
        #[arg(long, default_value = "publisher")]
        name: String,
        /// Store the secret key unencrypted (not recommended).
        #[arg(long)]
        no_password: bool,
        /// Overwrite existing files.
        #[arg(long)]
        force: bool,
    },
    /// Sync and show catalog revision, root, and sources.
    Info {
        /// Use the local catalog copy without syncing.
        #[arg(long)]
        no_wait: bool,
        /// Report this subscribed catalog only.
        #[arg(long, value_name = "NAME")]
        catalog: Option<String>,
    },
    /// Advertise a catalog mirror.
    AddMirror {
        /// Public mirror URL(s).
        #[arg(long, required = true, num_args = 1..)]
        url: Vec<String>,
        /// Mirror coin amount in mojos.
        #[arg(long)]
        amount: Option<u64>,
        /// Fee in mojos.
        #[arg(long)]
        fee: Option<u64>,
    },
    /// Subscribe the local DataLayer to the catalog store (Chia backend) so
    /// it downloads and keeps a copy. Mirrors advertised on chain are added
    /// automatically; `--url` adds extra ones.
    Subscribe {
        /// Extra DataLayer mirror URL(s) (default: chia.catalog_mirror_urls).
        #[arg(long, num_args = 1..)]
        url: Vec<String>,
    },
    /// Export every signed entry to a backend neutral bundle (ts.export/1).
    ///
    /// Works for your own catalog and for any catalog you follow
    /// (`catalog add`): the entries keep their publisher's signatures, so
    /// the bundle verifies against that publisher's key.
    Export {
        /// Output file for the bundle.
        #[arg(long)]
        out: PathBuf,
        /// Backend to read from (default: catalog.backend for the default
        /// catalog, the file backend for one added with `catalog add`).
        #[arg(long, value_enum)]
        backend: Option<BackendArg>,
        /// Use the local catalog copy without syncing (file backend).
        #[arg(long)]
        no_wait: bool,
        /// Export this subscribed catalog (name or label) instead of the
        /// default one.
        #[arg(long, value_name = "NAME")]
        catalog: Option<String>,
    },
    /// Verify a bundle against the pinned publisher key and publish its
    /// entries, signatures unchanged, as one new generation.
    Import {
        /// Bundle written by `catalog export`.
        bundle: PathBuf,
        /// Backend to write to (default: catalog.backend).
        #[arg(long, value_enum)]
        backend: Option<BackendArg>,
        /// Verify only; do not write anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Re-sign head.json with a fresh expiry and upload it (file backend).
    ResignHead {
        /// Recovery after the published head has expired: accept it when it
        /// verifies against the pinned key and has exactly the local
        /// revision and root, ignoring only its expiry. Any other mismatch
        /// still fails. Clients keep refusing expired heads.
        #[arg(long)]
        allow_expired_head: bool,
    },
    /// Publisher: rewrite the signed catalog info (ts/v1/catalog) from the
    /// current config, for example after changing `publisher_contact` or
    /// `publisher_policy_url` (file backend). Keeps the original `created_at`.
    UpdateInfo {
        /// Print the current and proposed values without signing or uploading.
        #[arg(long)]
        dry_run: bool,
    },
    /// Write a full snapshot now and point head.json at it (file backend).
    Snapshot,
    /// Publisher: make the Chia store (chia.catalog_store_id) anchor the
    /// current file catalog revision, writing every entry and the
    /// ts/v1/file-head anchor in one generation if needed, then upload
    /// chain-proof.json. Use once to bootstrap a new store, or to recover
    /// after an interrupted publish.
    Anchor,
    /// Check the file catalog against the Chia store and print the result,
    /// whatever catalog.chain_check says. Exits non-zero on a mismatch.
    ChainStatus {
        /// Compare the local catalog copy without syncing it first.
        #[arg(long)]
        no_wait: bool,
        /// Check this subscribed catalog only.
        #[arg(long, value_name = "NAME")]
        catalog: Option<String>,
    },
    /// List subscribed catalogs (name, label, head, chain status).
    List,
    /// Add a `[[catalogs]]` subscription to the config file.
    Add {
        /// Catalog name bound into signatures.
        #[arg(long)]
        name: String,
        /// Publisher public key (minisign `RW...`).
        #[arg(long)]
        publisher_pubkey: String,
        /// File catalog HTTPS base.
        #[arg(long)]
        base_url: String,
        /// Chia DataLayer store id (64 hex).
        #[arg(long)]
        store_id: Option<String>,
        /// Local display name (not signed).
        #[arg(long)]
        label: Option<String>,
        /// `strict`, `warn`, or `off`.
        #[arg(long)]
        chain_check: Option<String>,
        /// Lower is preferred when hashes agree.
        #[arg(long)]
        priority: Option<i64>,
    },
    /// Drop a `[[catalogs]]` subscription. Verified file catalog state on disk is kept.
    Remove {
        /// Catalog name.
        name: String,
    },
    /// Signed follow lists (`ts.follow-list/1`): publish a list of catalogs
    /// for others to follow, or follow one.
    #[command(subcommand)]
    FollowList(FollowListCmd),
}

/// `catalog follow-list` subcommands.
#[derive(Debug, Subcommand)]
pub enum FollowListCmd {
    /// Write an unsigned list from catalogs you follow.
    Create {
        /// The list's name (1 to 64 of a-z, 0-9, -).
        #[arg(long)]
        name: String,
        /// Output file.
        #[arg(long)]
        out: PathBuf,
        /// Catalogs to include by name or label (repeat it). Default: every
        /// catalog you follow.
        #[arg(long = "catalog", value_name = "NAME")]
        catalogs: Vec<String>,
        /// Overwrite `--out`.
        #[arg(long)]
        force: bool,
    },
    /// Sign a list: sets `issued_at`, raises `rev` past the last signed
    /// revision, rewrites FILE, and writes FILE.minisig.
    Sign {
        /// The list file.
        file: PathBuf,
        /// Revision to sign (must be above the one in FILE.minisig).
        #[arg(long)]
        rev: Option<u64>,
        /// Minisign secret key to sign with (default:
        /// catalog.publisher_seckey_file).
        #[arg(long, value_name = "FILE")]
        key: Option<PathBuf>,
    },
    /// Verify a list (URL or file) against a key and print it.
    Verify {
        /// URL or file of the list.
        source: String,
        /// The list signer's key (minisign base64).
        #[arg(long, value_name = "KEY")]
        pubkey: String,
        /// Signature URL or file (default: SOURCE.minisig).
        #[arg(long)]
        sig: Option<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Follow a list, or refresh one you follow: verify it, show the
    /// `[[catalogs]]` changes, and write them with --yes.
    Follow {
        /// URL or file of the list, or the name of a list you follow.
        source: String,
        /// The list signer's key (minisign base64). Needed the first time;
        /// afterwards the pinned key is used.
        #[arg(long, value_name = "KEY")]
        pubkey: Option<String>,
        /// Signature URL or file (default: SOURCE.minisig).
        #[arg(long)]
        sig: Option<String>,
        /// Write the changes (without it, only show them).
        #[arg(long)]
        yes: bool,
        /// Apply a listed catalog whose publisher key changed.
        #[arg(long)]
        allow_key_change: bool,
    },
    /// Stop following a list and drop the catalogs it added.
    Unfollow {
        /// The list's name.
        name: String,
        /// Keep its catalogs as your own entries.
        #[arg(long)]
        keep_catalogs: bool,
    },
}

/// Catalog backend argument (mirrors `catalog.backend`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BackendArg {
    /// Chia DataLayer.
    Chia,
    /// Signed static files.
    File,
}

impl BackendArg {
    /// Config name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chia => "chia",
            Self::File => "file",
        }
    }
}

/// `config` subcommands.
#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Print the effective merged configuration as JSON.
    Show,
    /// Print the config file path that would be used.
    Path,
}

/// `pull` arguments.
#[derive(Debug, Args)]
pub struct PullArgs {
    /// Hugging Face repo id, optionally with a revision: `org/name[@rev]`.
    pub repo: String,
    /// Repo type.
    #[arg(long = "type", value_enum, default_value_t = RepoTypeArg::Model)]
    pub repo_type: RepoTypeArg,
    /// Revision (catalog: commit SHA; --from-hf: branch, tag, or commit).
    #[arg(long)]
    pub revision: Option<String>,
    /// Output directory (default: <general.download_dir>/<org>/<name>).
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Ignore the catalog and download straight from the Hub, verifying
    /// against the Hub's published SHA-256 and git blob ids (unsigned).
    #[arg(long, conflicts_with_all = ["manifest_file", "manifest_url"])]
    pub from_hf: bool,
    /// Use a local manifest file (signed entry or plain manifest) instead of the catalog.
    #[arg(long, conflicts_with = "manifest_url")]
    pub manifest_file: Option<PathBuf>,
    /// Use a manifest URL (signed entry or plain manifest) instead of the catalog.
    #[arg(long)]
    pub manifest_url: Option<String>,
    /// Do not fall back to Hugging Face when webseeds fail.
    #[arg(long)]
    pub no_hf_fallback: bool,
    /// Ignore cooldown marks and try every HTTP mirror this run. A
    /// successful download from a previously dead origin clears the mark.
    #[arg(long)]
    pub retry_dead_mirrors: bool,
    /// Files downloaded at the same time (default: general.max_concurrent_downloads).
    #[arg(long)]
    pub jobs: Option<usize>,
    /// Also download pickle based files (.bin, .pt, .ckpt, ...), which can run code when loaded.
    #[arg(long)]
    pub allow_pickle: bool,
    /// Only download files whose paths match this glob (repeatable). `*`
    /// matches any run of characters, including `/`, the same rules
    /// `serve` uses for repo selection. If any `--include` is given, only
    /// matching paths are fetched.
    #[arg(long, value_name = "GLOB")]
    pub include: Vec<String>,
    /// Skip files whose paths match this glob (repeatable). Wins over
    /// `--include` when both match.
    #[arg(long, value_name = "GLOB")]
    pub exclude: Vec<String>,
    /// Allow gated repos with --from-hf (needs HF_TOKEN and accepted terms).
    #[arg(long)]
    pub allow_gated: bool,
    /// Accept this license id without the "would not be published" warning
    /// (repeatable). Personal downloads are never refused for license.
    #[arg(long = "allow-license", value_name = "ID")]
    pub allow_license: Vec<String>,
    /// Use the current local catalog copy without syncing.
    #[arg(long)]
    pub no_wait: bool,
    /// Use this subscribed catalog (required when two catalogs disagree on hashes).
    #[arg(long, value_name = "NAME")]
    pub catalog: Option<String>,
    /// Download even if the repo is tombstoned.
    #[arg(long)]
    pub ignore_tombstone: bool,
    /// Use the BitTorrent swarm first (the default when the manifest has a
    /// torrent and torrent.pull_swarm is on). HTTP mirrors and the Hub fill
    /// gaps. Accepted as a no-op alias so older command lines still work;
    /// it also forces the swarm on if pull_swarm is off.
    #[arg(long, conflicts_with = "no_swarm")]
    pub swarm: bool,
    /// Skip the swarm and download over HTTP mirrors and the Hub only.
    #[arg(long, conflicts_with = "swarm_only")]
    pub no_swarm: bool,
    /// Use only the BitTorrent swarm: never download over HTTP or from the
    /// Hub. Files the swarm does not deliver fail (exit 3). Useful to test
    /// seeders. Waits up to torrent.swarm_timeout_secs and does not apply
    /// the no-peer or stall failover rules.
    #[arg(long, conflicts_with = "from_hf")]
    pub swarm_only: bool,
    /// Extra peer to dial (`host:port`), repeatable. Used when the swarm is
    /// used (the default on pull).
    #[arg(long)]
    pub peer: Vec<String>,
    /// After a verified download, seed it for this long (30s, 10m, 2h, 1d,
    /// or forever).
    #[arg(long)]
    pub seed_after: Option<String>,
    /// Swarm limits for this run (also used by `--seed-after`).
    #[command(flatten)]
    pub limits: SwarmArgs,
}

/// Swarm limits shared by `pull` and `seed`; each overrides a `[torrent]`
/// key for this run.
#[derive(Debug, Clone, Default, Args)]
pub struct SwarmArgs {
    /// Download cap in KiB/s, 0 for unlimited (torrent.download_limit_kbps).
    #[arg(long, value_name = "KIBPS")]
    pub download_limit: Option<u64>,
    /// Upload cap in KiB/s, 0 for unlimited (torrent.upload_limit_kbps).
    #[arg(long, value_name = "KIBPS")]
    pub upload_limit: Option<u64>,
    /// Peer connections per torrent, 0 for the default of 128
    /// (torrent.max_peers_per_torrent).
    #[arg(long, value_name = "N")]
    pub max_peers: Option<u32>,
}

impl SwarmArgs {
    /// Apply the overrides to `t`.
    pub fn apply(&self, t: &mut tensorseed_app::config::Torrent) {
        if let Some(k) = self.download_limit {
            t.download_limit_kbps = k;
        }
        if let Some(k) = self.upload_limit {
            t.upload_limit_kbps = k;
        }
        if let Some(n) = self.max_peers {
            t.max_peers_per_torrent = n;
        }
    }
}

/// `serve` arguments (each overrides the matching `[serve]` key).
#[derive(Debug, Clone, Default, Args)]
pub struct ServeArgs {
    /// Stop after this long (30s, 10m, 2h, 1d; default: until SIGTERM or Ctrl-C).
    #[arg(long = "for")]
    pub duration: Option<String>,
    /// Mirror the signed catalog files and serve them over HTTP (needs an
    /// HTTP address, `--http` or `serve.http_listen`).
    #[arg(long)]
    pub serve_catalog: bool,
    /// Serve seeded revisions over HTTP on this address (webseed layout).
    #[arg(long, value_name = "ADDR:PORT")]
    pub http: Option<String>,
    /// Health endpoint address (`off` to disable).
    #[arg(long, value_name = "ADDR:PORT")]
    pub health: Option<String>,
    /// Download selected revisions that are not on disk yet.
    #[arg(long, conflicts_with = "no_fetch")]
    pub fetch: bool,
    /// Only seed what is already on disk.
    #[arg(long)]
    pub no_fetch: bool,
    /// Extra published tree (with `t/`) to seed from; repeatable.
    #[arg(long)]
    pub dir: Vec<PathBuf>,
    /// Seconds between catalog syncs.
    #[arg(long, value_name = "SECS")]
    pub sync_interval: Option<u64>,
}

/// `doctor` arguments.
#[derive(Debug, Clone, Args)]
pub struct DoctorArgs {
    /// Print the report as one JSON document (`ts.doctor/1`) on stdout.
    #[arg(long)]
    pub json: bool,
    /// Skip every network check (catalogs, mirrors, Hub).
    #[arg(long)]
    pub offline: bool,
    /// Seconds each network check may take.
    #[arg(long, value_name = "SECS", default_value_t = 15)]
    pub timeout: u64,
    /// Warn when the download directory has less than this many GiB free.
    #[arg(long, value_name = "GIB", default_value_t = 10)]
    pub min_free_gib: u64,
    /// Do not ask the Hub who the token belongs to.
    #[arg(long)]
    pub no_whoami: bool,
}

/// `serve-inference` arguments.
#[derive(Debug, Args)]
pub struct ServeInferenceArgs {
    /// A directory written by `pull`, or a repo id `org/name[@rev]` (served
    /// from the pull default directory).
    pub target: String,
    /// Directory to serve when the target is a repo id.
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Inference runtime.
    #[arg(long, value_enum, default_value_t = RuntimeArg::Auto)]
    pub runtime: RuntimeArg,
    /// GGUF file to load, relative to the directory (needed when the repo
    /// has more than one quantization).
    #[arg(long, value_name = "PATH")]
    pub file: Option<String>,
    /// Model id the server reports on /v1/models and that you list on a
    /// marketplace (default: the repo id).
    #[arg(long, value_name = "ID")]
    pub model_id: Option<String>,
    /// Listen address (overrides inference.host).
    #[arg(long)]
    pub host: Option<String>,
    /// Listen port (overrides inference.port).
    #[arg(long)]
    pub port: Option<u16>,
    /// Public base URL buyers reach, usually your TLS reverse proxy (for
    /// example `https://llm.example.com/v1`); recorded in served-weights.json.
    #[arg(long, value_name = "URL")]
    pub public_url: Option<String>,
    /// Serve a model whose license is marked forbidden for commercial
    /// serving, because you hold a separate license or will not charge.
    #[arg(long = "i-have-rights")]
    pub i_have_rights: bool,
    /// Print the runtime command and exit without starting it.
    #[arg(long)]
    pub print_command: bool,
    /// Seconds to wait for /v1/models to answer (overrides
    /// inference.ready_timeout_secs).
    #[arg(long, value_name = "SECS")]
    pub ready_timeout: Option<u64>,
    /// Use the local catalog copy without syncing.
    #[arg(long)]
    pub no_wait: bool,
    /// Use this subscribed catalog for the manifest.
    #[arg(long, value_name = "NAME")]
    pub catalog: Option<String>,
    /// Hashing threads for verification.
    #[arg(long, default_value_t = 4)]
    pub threads: usize,
    /// Put the signing proxy in front of the runtime: the runtime moves to
    /// a private loopback port, the proxy listens on host:port, and a
    /// signed-format claim (`ts.served-weights/1`) is written.
    #[arg(long)]
    pub sign: bool,
    /// Response key file (default: response-key.json next to the config).
    #[arg(long, value_name = "PATH", requires = "sign")]
    pub response_key: Option<PathBuf>,
    /// Seller wallet named in the claim: a bare 0x address or
    /// `solana:<base58 public key>` (plain data; sign the printed message
    /// in your wallet and attach it with `claim-serving --sig`).
    #[arg(long, value_name = "WALLET", requires = "sign")]
    pub wallet: Option<String>,
    /// Logprob tier recorded in the claim.
    #[arg(long, value_enum, default_value_t = LogprobsArg::Required, requires = "sign")]
    pub logprobs: LogprobsArg,
    /// Make the claim expire this long after it is written (as in
    /// `claim-serving --expires-in`).
    #[arg(long, value_name = "DURATION", value_parser = parse_lifetime, requires = "sign")]
    pub expires_in: Option<u64>,
    /// Response signatures to write. Default: `inference.receipts` in the
    /// config, else both.
    #[arg(long, value_enum, value_name = "MODE", requires = "sign")]
    pub receipts: Option<ReceiptsArg>,
    /// Ask the engine for usage on streams the buyer did not ask it for
    /// (changes the request the engine sees). Default:
    /// `inference.stream_usage` in the config, else off.
    #[arg(long, value_enum, value_name = "MODE", requires = "sign")]
    pub stream_usage: Option<StreamUsageArg>,
    /// Extra arguments passed to the runtime after the configured ones
    /// (after `--`).
    #[arg(last = true, value_name = "ARGS")]
    pub extra: Vec<String>,
}

/// Response signatures the signing proxy writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ReceiptsArg {
    /// `ts.response-sig/1` and the `ts.response-sig/2` usage receipt.
    Both,
    /// `ts.response-sig/1` only (deprecated).
    V1,
    /// The usage receipt only (all buyers on 0.4 or later).
    V2,
}

impl From<ReceiptsArg> for tensorseed_app::sign_proxy::ReceiptMode {
    fn from(a: ReceiptsArg) -> Self {
        match a {
            ReceiptsArg::Both => Self::Both,
            ReceiptsArg::V1 => Self::V1,
            ReceiptsArg::V2 => Self::V2,
        }
    }
}

/// Stream usage injection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum StreamUsageArg {
    /// Forward requests unchanged.
    Off,
    /// Add `stream_options.include_usage` to streaming requests.
    Inject,
}

impl From<StreamUsageArg> for tensorseed_app::sign_proxy::StreamUsage {
    fn from(a: StreamUsageArg) -> Self {
        match a {
            StreamUsageArg::Off => Self::Off,
            StreamUsageArg::Inject => Self::Inject,
        }
    }
}

/// Logprob tier of an offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogprobsArg {
    /// Responses carry logprobs (the logprob-verified tier).
    Required,
    /// The engine cannot return logprobs.
    None,
}

/// `response-key` subcommands.
#[derive(Debug, Clone, Subcommand)]
pub enum ResponseKeyCmd {
    /// Create a new key (refuses to replace one without --force).
    Create {
        /// Key file (default: response-key.json next to the config).
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Replace an existing key. Claims and buyers pinned to the old
        /// public key stop verifying.
        #[arg(long)]
        force: bool,
    },
    /// Print the public key and the key file path.
    Show {
        /// Key file (default: response-key.json next to the config).
        #[arg(long, value_name = "PATH")]
        key: Option<PathBuf>,
    },
}

/// `claim-serving` arguments.
#[derive(Debug, Args)]
pub struct ClaimServingArgs {
    /// A directory written by `pull`, or a repo id `org/name[@rev]`. With
    /// `--sig`, also a claim file.
    pub target: String,
    /// Directory when the target is a repo id.
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Inference runtime the engine is.
    #[arg(long, value_enum, default_value_t = RuntimeArg::Auto)]
    pub runtime: RuntimeArg,
    /// GGUF file the engine loads, relative to the directory.
    #[arg(long, value_name = "PATH")]
    pub file: Option<String>,
    /// Model id the engine serves (default: the repo id).
    #[arg(long, value_name = "ID")]
    pub model_id: Option<String>,
    /// Base URL of the signing proxy in front of the engine.
    #[arg(long, value_name = "URL", default_value = "http://127.0.0.1:8090/v1")]
    pub base_url: String,
    /// Public base URL buyers reach (https).
    #[arg(long, value_name = "URL")]
    pub public_url: Option<String>,
    /// Seller wallet named in the claim: a bare 0x address or
    /// `solana:<base58 public key>` (plain data until it signs).
    #[arg(long, value_name = "WALLET")]
    pub wallet: Option<String>,
    /// Response key file (default: response-key.json next to the config).
    #[arg(long, value_name = "PATH")]
    pub response_key: Option<PathBuf>,
    /// Logprob tier.
    #[arg(long, value_enum, default_value_t = LogprobsArg::Required)]
    pub logprobs: LogprobsArg,
    /// Engine version string (default: the runtime's `--version`).
    #[arg(long, value_name = "TEXT")]
    pub engine_version: Option<String>,
    /// Serve a model whose license is marked forbidden for commercial
    /// serving, because you hold a separate license or will not charge.
    #[arg(long = "i-have-rights")]
    pub i_have_rights: bool,
    /// Use the local catalog copy without syncing.
    #[arg(long)]
    pub no_wait: bool,
    /// Use this subscribed catalog for the manifest.
    #[arg(long, value_name = "NAME")]
    pub catalog: Option<String>,
    /// Hashing threads for verification.
    #[arg(long, default_value_t = 4)]
    pub threads: usize,
    /// Claim file to write (default: `.tensorseed/served-weights.json` in
    /// the directory).
    #[arg(long, short = 'o', value_name = "PATH")]
    pub out: Option<PathBuf>,
    /// Attach this wallet signature to the existing claim after checking
    /// it verifies for the claim's wallet. A 0x wallet: the EIP-191
    /// signature (0x and 130 hex). A `solana:` wallet: the Ed25519
    /// signature as 128 hex, padded base64, or base58.
    #[arg(long, value_name = "SIGNATURE")]
    pub sig: Option<String>,
    /// Make the claim expire this long after it is written, for example
    /// `30d`, `12h`, or `2w` (1 hour to 400 days). Buyers reject an
    /// expired claim and responses signed after it; run `claim-serving`
    /// again to renew. Default: no expiry.
    #[arg(long, value_name = "DURATION", value_parser = parse_lifetime)]
    pub expires_in: Option<u64>,
}

/// `revoke-claim` arguments.
#[derive(Debug, Args)]
pub struct RevokeClaimArgs {
    /// The claim file to revoke.
    pub claim: PathBuf,
    /// Why: superseded, stopped, key_compromised (every response under the
    /// claim becomes untrusted, whenever it was signed), or other.
    #[arg(long, default_value = "superseded", value_name = "REASON")]
    pub reason: String,
    /// When the revocation takes effect (RFC 3339 UTC; default: now).
    /// Pass the same value again when attaching a wallet signature.
    #[arg(long, value_name = "TIME")]
    pub at: Option<String>,
    /// Revocation list to update (default: revocations.json next to the
    /// claim).
    #[arg(long, short = 'o', value_name = "PATH")]
    pub out: Option<PathBuf>,
    /// Response key file (default: response-key.json next to the config).
    #[arg(long, value_name = "PATH")]
    pub response_key: Option<PathBuf>,
    /// Do not sign with the response key (for a lost key; needs
    /// `--wallet-sig`).
    #[arg(long, requires = "wallet_sig")]
    pub no_response_key: bool,
    /// Attach this signature by the claim's seller wallet over the message
    /// printed by `--print-message` (same forms as `claim-serving --sig`).
    #[arg(long, value_name = "SIGNATURE")]
    pub wallet_sig: Option<String>,
    /// Print the exact message to sign in your wallet and exit.
    #[arg(long)]
    pub print_message: bool,
}

/// `attest-serving` arguments.
#[derive(Debug, Args)]
pub struct AttestServingArgs {
    /// The claim file to attest (a `ts.served-weights/1` document).
    #[arg(value_name = "CLAIM", required_unless_present_any = ["list_targets", "register_schema"])]
    pub claim: Option<PathBuf>,
    /// Where to publish: `eas:base`, `eas:base-sepolia`, `eas:robinhood-3p`,
    /// `eas` (with `--chain-id`, `--eas`, and `--schema-registry`),
    /// `sas:mainnet` or `sas:devnet` (Solana Attestation Service, for a
    /// solana wallet), or `json`. See `--list-targets`.
    #[arg(
        long,
        short = 't',
        value_name = "TARGET",
        required_unless_present = "list_targets"
    )]
    pub target: Option<String>,
    /// List the targets and the wallet kinds each accepts, then exit.
    #[arg(long, conflicts_with_all = ["revoke", "register_schema"])]
    pub list_targets: bool,
    /// Print the plan to revoke an attestation of the claim instead of
    /// making one. EAS: give its UID (0x and 64 hex). sas: the address is
    /// derived from the claim, so the value may be left out (put the claim
    /// before `--revoke`). Allowed for an expired or revoked claim.
    #[arg(
        long,
        value_name = "UID|ADDRESS",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with = "register_schema"
    )]
    pub revoke: Option<String>,
    /// Print the one-time setup for the target (needs no claim). EAS: the
    /// schema registration, which any wallet may send. sas: the
    /// credential and schema for your wallet, which needs `--authority`.
    #[arg(long)]
    pub register_schema: bool,
    /// For a sas `--register-schema`: the solana wallet that will sign your
    /// claims (base58, or `solana:` and base58). It owns the credential.
    #[arg(long, value_name = "WALLET", requires = "register_schema")]
    pub authority: Option<String>,
    /// For a sas plan: a recent blockhash you fetched from a node you
    /// trust (its `getLatestBlockhash` answer). The plan then also carries a complete
    /// unsigned transaction, in base64 and base58, for your wallet or a
    /// signing tool to sign. A blockhash is accepted for only about 60 to
    /// 90 seconds. Tensorseed checks its form, never signs, and never
    /// sends.
    #[arg(long, value_name = "BLOCKHASH", conflicts_with = "list_targets")]
    pub blockhash: Option<String>,
    /// Write the plan JSON to this file (it must not exist) instead of
    /// printing text.
    #[arg(long, short = 'o', value_name = "PATH")]
    pub out: Option<PathBuf>,
    /// Print the plan as JSON on standard output.
    #[arg(long, conflicts_with = "out")]
    pub json: bool,
    /// Also refuse a claim revoked in this list (file or URL; repeatable).
    /// Without one, revocations are not checked and the plan says so.
    #[arg(long, value_name = "PATH|URL")]
    pub revocations: Vec<String>,
    /// For the bare `eas` target: the chain id.
    #[arg(long, value_name = "ID")]
    pub chain_id: Option<u64>,
    /// For the bare `eas` target: the EAS contract address.
    #[arg(long, value_name = "ADDRESS")]
    pub eas: Option<String>,
    /// For the bare `eas` target: the schema registry address.
    #[arg(long, value_name = "ADDRESS")]
    pub schema_registry: Option<String>,
}

/// `check-attestation` arguments.
#[derive(Debug, Args)]
#[command(group(
    clap::ArgGroup::new("chain_ref").args(["uid", "tx"]).multiple(false)
))]
pub struct CheckAttestationArgs {
    /// The claim file the attestation should vouch for.
    #[arg(value_name = "CLAIM")]
    pub claim: PathBuf,
    /// The target the attestation was made for (`eas:base`,
    /// `eas:robinhood-3p`, `eas` with `--chain-id` and `--eas`,
    /// `sas:mainnet`, `sas:devnet`, or `json`).
    #[arg(long, short = 't', value_name = "TARGET")]
    pub target: String,
    /// A saved copy of the attestation (JSON file). Repeat it to include
    /// the seller's other attestations, so a second live one for the same
    /// endpoint and model id is reported. For sas, the copy holds the
    /// credential, schema, and attestation accounts. Without it, read the
    /// attestation from a node with `--rpc`.
    #[arg(
        long,
        required_unless_present = "rpc",
        conflicts_with = "rpc",
        value_name = "FILE"
    )]
    pub attestation: Vec<PathBuf>,
    /// Read the attestation from this JSON-RPC node instead of a file
    /// (repeat it to require that independent nodes agree). It must be
    /// https, or http to this machine. The URL may hold a provider key;
    /// Tensorseed never prints it, and sends only read requests. EAS needs
    /// `--uid` or `--tx`; for sas the addresses come from the claim and
    /// everything is read at the finalized commitment.
    #[arg(long, value_name = "URL")]
    pub rpc: Vec<String>,
    /// With `--rpc`: the attestation UID (0x and 64 hex).
    #[arg(long, value_name = "UID", requires = "rpc")]
    pub uid: Option<String>,
    /// With `--rpc`: the transaction hash that made the attestation; its
    /// UID is read from the `Attested` event.
    #[arg(long, value_name = "HASH", requires = "rpc")]
    pub tx: Option<String>,
    /// With `--rpc`: the block to read at. `finalized` (the default) is
    /// final on the chain; `safe` and `latest` are quicker, but not final
    /// (EAS only; sas always reads `finalized`).
    #[arg(
        long,
        value_name = "TAG",
        default_value = "finalized",
        value_parser = ["finalized", "safe", "latest"],
        requires = "rpc"
    )]
    pub rpc_block: String,
    /// For the bare `eas` target with `--rpc`: the chain id.
    #[arg(long, value_name = "ID", requires = "rpc")]
    pub chain_id: Option<u64>,
    /// For the bare `eas` target with `--rpc`: the EAS contract address.
    #[arg(long, value_name = "ADDRESS", requires = "rpc")]
    pub eas: Option<String>,
    /// With `--rpc` and a sas target: fail, instead of warn, when the
    /// program's upgrade authority is not the one Tensorseed pinned (check
    /// `program_authority`, exit 1). Use it when you want to hear about a
    /// change of whoever can replace the program before you trust it again.
    #[arg(long, requires = "rpc")]
    pub strict_authority: bool,
    /// Also check this revocation list (file or URL; repeatable).
    #[arg(long, value_name = "PATH|URL")]
    pub revocations: Vec<String>,
    /// Print a `ts.attestation-check/1` report.
    #[arg(long)]
    pub json: bool,
}

/// `tensorseed ots` subcommands (docs/TIMESTAMPS.md).
#[derive(Debug, Subcommand)]
pub enum OtsCmd {
    /// Inspect a `.ots` proof offline: digest, Bitcoin attestations, and pending calendars.
    ///
    /// Exit status: 0 valid proof, 1 malformed proof, 2 I/O or usage error.
    Info(OtsInfoArgs),
    /// Verify a file (or `--digest`) against a `.ots` proof and Bitcoin headers.
    ///
    /// Uses at least two independent header sources (or `--bitcoin-rpc` for
    /// your own node), checks proof of work against the embedded difficulty
    /// floor, and requires 6 confirmations by default. A pending proof never
    /// passes.
    ///
    /// Exit status: 0 complete and verified, 1 failed (or pending/inconclusive
    /// with `--strict`), 2 pending, inconclusive, or error.
    Verify(OtsVerifyArgs),
    /// Ask allowlisted calendars for Bitcoin attestations for a pending `.ots` proof.
    ///
    /// Exit status: 0 proof has a Bitcoin attestation, 2 still pending or error.
    Upgrade(OtsUpgradeArgs),
    /// Submit a nonced SHA-256 commitment of a file to public calendars and write a pending `.ots`.
    ///
    /// Exit status: 0 pending proof written, 2 error or too few calendars accepted.
    Stamp(OtsStampArgs),
}

/// Arguments for `tensorseed ots info`.
#[derive(Debug, Args)]
pub struct OtsInfoArgs {
    /// Path to the `.ots` proof file.
    #[arg(value_name = "PROOF")]
    pub proof: PathBuf,
    /// Print JSON instead of text.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `tensorseed ots verify`.
#[derive(Debug, Args)]
pub struct OtsVerifyArgs {
    /// Stamped file to hash and verify (looks for <FILE>.ots unless `--proof` is given).
    #[arg(
        value_name = "FILE",
        required_unless_present = "digest",
        conflicts_with = "digest"
    )]
    pub file: Option<PathBuf>,
    /// Detached proof file (default: <FILE>.ots; required with `--digest`).
    #[arg(long, value_name = "FILE.ots")]
    pub proof: Option<PathBuf>,
    /// Expected SHA-256 hex digest (optional `sha256:` prefix) instead of hashing a file.
    #[arg(long, value_name = "HEX", requires = "proof")]
    pub digest: Option<String>,
    /// Esplora-compatible Bitcoin header source base URL (repeatable; overrides config).
    #[arg(long = "header-source", value_name = "URL")]
    pub header_sources: Vec<String>,
    /// Minimum agreeing header sources (default from config: 2, or 1 with `--bitcoin-rpc`).
    #[arg(long, value_name = "N")]
    pub min_sources: Option<usize>,
    /// Your own Bitcoin Core JSON-RPC URL (replaces public header sources; never printed).
    #[arg(
        long = "bitcoin-rpc",
        value_name = "URL",
        conflicts_with = "header_sources"
    )]
    pub bitcoin_rpc: Option<String>,
    /// Minimum confirmations including the attested block (default from config: 6).
    #[arg(long, value_name = "N")]
    pub min_depth: Option<u32>,
    /// Try upgrading pending attestations in memory before verifying (never edits the file).
    #[arg(long)]
    pub upgrade: bool,
    /// Ignore and do not update the local verification cache.
    #[arg(long)]
    pub no_cache: bool,
    /// Fail when any Bitcoin attestation fails, and exit 1 on pending or inconclusive proofs.
    #[arg(long)]
    pub strict: bool,
    /// Print a `ts.ots-check/1` JSON report.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `tensorseed ots upgrade`.
#[derive(Debug, Args)]
pub struct OtsUpgradeArgs {
    /// Detached `.ots` proof file to upgrade.
    #[arg(value_name = "PROOF")]
    pub proof: PathBuf,
    /// Extra allowlisted calendar base URL (repeatable).
    #[arg(long = "calendar", value_name = "URL")]
    pub calendars: Vec<String>,
    /// Atomically replace `<PROOF>` on disk when upgraded.
    #[arg(long, conflicts_with = "out")]
    pub in_place: bool,
    /// Write the upgraded proof to a new file (refuses to overwrite an existing file).
    #[arg(long, value_name = "FILE.ots", conflicts_with = "in_place")]
    pub out: Option<PathBuf>,
}

/// Arguments for `tensorseed ots stamp`.
#[derive(Debug, Args)]
pub struct OtsStampArgs {
    /// File to stamp.
    #[arg(value_name = "FILE")]
    pub file: PathBuf,
    /// Calendar base URL to submit to (repeatable; overrides config).
    #[arg(long = "calendar", value_name = "URL")]
    pub calendars: Vec<String>,
    /// Minimum calendars that must accept (default from config: 2).
    #[arg(long, value_name = "N")]
    pub min_calendars: Option<usize>,
    /// Output proof path (default: <FILE>.ots; refuses to overwrite).
    #[arg(long, value_name = "FILE.ots")]
    pub out: Option<PathBuf>,
}

/// Parse a claim lifetime such as `30d`, `12h`, `90m`, or `2w` to seconds
/// (1 hour to 400 days).
///
/// # Errors
///
/// Fails on another format or a value out of range.
pub fn parse_lifetime(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u64 = num
        .parse()
        .map_err(|_| format!("{s:?} is not a duration like 30d, 12h, or 2w"))?;
    let mult = match unit {
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        "w" => 7 * 86_400,
        _ => return Err(format!("{s:?} is not a duration like 30d, 12h, or 2w")),
    };
    let secs = n.saturating_mul(mult);
    if !(3_600..=400 * 86_400).contains(&secs) {
        return Err(format!("{s} is outside 1h to 400d"));
    }
    Ok(secs)
}

/// `gui` arguments.
#[derive(Debug, Args)]
pub struct GuiArgs {
    /// A `tensorseed://` link, or a repo id `org/name` to open its entry
    /// page.
    pub target: Option<String>,
    /// Repo type when the target is a repo id.
    #[arg(long = "type", value_enum, default_value_t = RepoTypeArg::Model)]
    pub repo_type: RepoTypeArg,
    /// Print the command that would start Desktop and exit.
    #[arg(long)]
    pub print_command: bool,
}

/// `sign-responses` arguments.
#[derive(Debug, Args)]
pub struct SignResponsesArgs {
    /// Engine root URL, without `/v1` (for example `http://127.0.0.1:8081`).
    #[arg(long, value_name = "URL")]
    pub upstream: String,
    /// The `ts.served-weights/1` claim to sign under.
    #[arg(long, value_name = "PATH")]
    pub claim: PathBuf,
    /// Listen address.
    #[arg(long, default_value = "127.0.0.1:8090")]
    pub listen: String,
    /// Response key file (default: response-key.json next to the config).
    #[arg(long, value_name = "PATH")]
    pub response_key: Option<PathBuf>,
    /// Response signatures to write. Default: `inference.receipts` in the
    /// config, else both.
    #[arg(long, value_enum, value_name = "MODE")]
    pub receipts: Option<ReceiptsArg>,
    /// Ask the engine for usage on streams the buyer did not ask it for.
    /// Default: `inference.stream_usage` in the config, else off.
    #[arg(long, value_enum, value_name = "MODE")]
    pub stream_usage: Option<StreamUsageArg>,
}

/// `verify-response` arguments.
#[derive(Debug, Args)]
pub struct VerifyResponseArgs {
    /// The claim: a file, or an http(s) URL (a base URL fetches the
    /// well-known path).
    #[arg(long, value_name = "PATH|URL")]
    pub claim: String,
    /// Response headers (as written by `curl -D`).
    #[arg(long, value_name = "PATH")]
    pub headers: PathBuf,
    /// Response body exactly as received (`curl -o`; for streams, with
    /// `--no-buffer`).
    #[arg(long, value_name = "PATH")]
    pub body: PathBuf,
    /// The request id you sent; the response must echo it.
    #[arg(long, value_name = "ID")]
    pub request_id: Option<String>,
    /// The model id you requested.
    #[arg(long, value_name = "ID")]
    pub model_id: Option<String>,
    /// Allowed timestamp skew in seconds, either way (1 to 604800).
    /// Default: `verify.max_skew_secs` in the config, else 300.
    #[arg(long, value_name = "SECS")]
    pub max_skew: Option<u64>,
    /// The URL you sent the request to. It must be under the claim's
    /// `public_base_url` (same scheme, host, and port); otherwise the
    /// response fails with `url_mismatch`. A claim given as a URL must
    /// also be the one published at its own `public_base_url`, as in
    /// `check-claim`.
    #[arg(long, value_name = "URL")]
    pub response_url: Option<String>,
    /// Check the timestamp as of this time (RFC 3339) instead of now, for
    /// a response you stored: pass the time you received it. Expiry and
    /// revocation are judged by the signing time either way.
    #[arg(long, value_name = "TIME")]
    pub at: Option<String>,
    /// Also check this revocation list (file or URL; repeatable). With a
    /// claim URL, the seller's own list next to it is checked too, unless
    /// `--no-revocations` is given.
    #[arg(long, value_name = "PATH|URL")]
    pub revocations: Vec<String>,
    /// Do not fetch the seller's revocation list (lists given with
    /// `--revocations` are still read).
    #[arg(long)]
    pub no_revocations: bool,
    /// The exact request body you sent; the usage receipt must name it.
    #[arg(long, value_name = "PATH")]
    pub request: Option<PathBuf>,
    /// The HTTP method you used; the usage receipt must name it.
    #[arg(long, value_name = "METHOD")]
    pub method: Option<String>,
    /// The request path the seller's proxy saw (for example
    /// `/v1/chat/completions`, no query); the usage receipt must name it.
    #[arg(long, value_name = "PATH")]
    pub path: Option<String>,
    /// Fail a response without a valid usage receipt
    /// (`ts.response-sig/2`).
    #[arg(long)]
    pub require_receipt: bool,
    /// Print a JSON result.
    #[arg(long)]
    pub json: bool,
}

/// `reference-logprobs` arguments.
#[derive(Debug, Args)]
pub struct ReferenceLogprobsArgs {
    /// A directory written by `pull`, or a repo id `org/name[@rev]` (read
    /// from the pull default directory).
    pub target: String,
    /// Directory when the target is a repo id.
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Inference runtime.
    #[arg(long, value_enum, default_value_t = RuntimeArg::Auto)]
    pub runtime: RuntimeArg,
    /// GGUF file (quantization) to load, relative to the directory. Each
    /// file gets its own reference set.
    #[arg(long, value_name = "PATH")]
    pub file: Option<String>,
    /// Write the reference file (secret until revealed) here.
    #[arg(long, short = 'o', value_name = "PATH")]
    pub out: PathBuf,
    /// Also write the public commitment (`set_hash` and bindings, no
    /// prompts) here.
    #[arg(long, value_name = "PATH")]
    pub commitment: Option<PathBuf>,
    /// Challenge prompts: a JSON array, an object with `prompts`, or JSON
    /// Lines; each prompt has `messages` (chat) or `prompt` (completions).
    #[arg(long, value_name = "PATH", conflicts_with_all = ["count", "gen_seed"])]
    pub prompts: Option<PathBuf>,
    /// Number of prompts to generate (ts.challenge-gen/1).
    #[arg(long, default_value_t = 32)]
    pub count: u32,
    /// Generator seed, 64 hex digits (default: random, kept in the
    /// secret file so the set can be regenerated after reveal).
    #[arg(long, value_name = "HEX")]
    pub gen_seed: Option<String>,
    /// Alternatives per position (1 to 20).
    #[arg(long, default_value_t = 5)]
    pub top_logprobs: u32,
    /// Tokens per challenge (1 to 64).
    #[arg(long, default_value_t = 1)]
    pub max_tokens: u32,
    /// Request seed sent with every challenge.
    #[arg(long, default_value_t = 1)]
    pub sampling_seed: u64,
    /// Requests per prompt (1 to 50). The expected values are the
    /// per-token medians, which keeps one unlucky run of a
    /// nondeterministic engine out of the set.
    #[arg(long, default_value_t = tensorseed_app::challenge::DEFAULT_REFERENCE_SAMPLES)]
    pub samples: u32,
    /// Use this already running OpenAI compatible endpoint (for example
    /// `http://127.0.0.1:8090/v1`) instead of starting the runtime. It
    /// must be serving this verified copy and entrypoint.
    #[arg(long, value_name = "URL")]
    pub endpoint: Option<String>,
    /// Model id to request (default: the repo id).
    #[arg(long, value_name = "ID")]
    pub model_id: Option<String>,
    /// Environment variable holding the endpoint's API key (with
    /// `--endpoint`). The key is never taken on the command line.
    #[arg(long, value_name = "VAR")]
    pub api_key_env: Option<String>,
    /// Engine version to record (default: the runtime's `--version`, or
    /// the endpoint's `/props` build info, or `unknown`).
    #[arg(long, value_name = "TEXT")]
    pub engine_version: Option<String>,
    /// Seconds per request.
    #[arg(long, value_name = "SECS", default_value_t = 120)]
    pub timeout: u64,
    /// Seconds to wait for /v1/models after starting the runtime
    /// (overrides inference.ready_timeout_secs).
    #[arg(long, value_name = "SECS")]
    pub ready_timeout: Option<u64>,
    /// Use the local catalog copy without syncing.
    #[arg(long)]
    pub no_wait: bool,
    /// Use this subscribed catalog for the manifest.
    #[arg(long, value_name = "NAME")]
    pub catalog: Option<String>,
    /// Hashing threads for verification.
    #[arg(long, default_value_t = 4)]
    pub threads: usize,
    /// Extra arguments passed to the runtime after the configured ones
    /// (after `--`).
    #[arg(last = true, value_name = "ARGS")]
    pub extra: Vec<String>,
}

/// `check-claim` arguments.
#[derive(Debug, Args)]
#[command(group(clap::ArgGroup::new("models_source").args(["check_models", "models_file"])))]
pub struct CheckClaimArgs {
    /// Endpoint base URL, claim URL, or claim file.
    #[arg(value_name = "SOURCE")]
    pub source: String,
    /// Match against this configured catalog instead of the one the claim
    /// names (the names must still agree).
    #[arg(long, value_name = "NAME")]
    pub catalog: Option<String>,
    /// Use the local catalog copy without syncing (freshness becomes a
    /// warning, or a failure with `--require-fresh`).
    #[arg(long)]
    pub no_wait: bool,
    /// Fail unless the catalog was synced during the check.
    #[arg(long)]
    pub require_fresh: bool,
    /// Fail a claim without a wallet signature.
    #[arg(long)]
    pub require_wallet_sig: bool,
    /// Fail unless the claim names this seller wallet (a 0x address in
    /// any case, or a canonical `solana:` wallet).
    #[arg(long, value_name = "WALLET")]
    pub expect_wallet: Option<String>,
    /// For a claim file: the public base URL it must name.
    #[arg(long, value_name = "URL")]
    pub expect_url: Option<String>,
    /// Fail a claim without `expires_at`.
    #[arg(long)]
    pub require_expiry: bool,
    /// Also check this revocation list (file or URL; repeatable), for
    /// example one your marketplace keeps. The seller's own list next to a
    /// fetched claim is checked too, unless `--no-revocations` is given.
    #[arg(long, value_name = "PATH|URL")]
    pub revocations: Vec<String>,
    /// Do not fetch the seller's revocation list (lists given with
    /// `--revocations` are still read). Use it to accept a seller list
    /// that cannot be read, which otherwise makes the run inconclusive.
    #[arg(long)]
    pub no_revocations: bool,
    /// Also read the endpoint's model list (`{public_base_url}/models`) and
    /// check that it lists the claim's `served_model_id`. A mismatch fails
    /// the run (exit 1); an endpoint that cannot be read is reported as
    /// inconclusive and changes nothing unless `--require-models` is given.
    /// The claim verdict never depends on it. A seller can make this list
    /// say anything; it finds a stale or misconfigured listing, and does
    /// not prove which weights run (`check-endpoint` does).
    #[arg(long, conflicts_with = "models_file")]
    pub check_models: bool,
    /// Compare with a model list you already have (an OpenAI style
    /// `{"data":[{"id":...}]}` document, or an array of ids), instead of
    /// fetching one. Makes no network call.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["check_models", "api_key_env"])]
    pub models_file: Option<PathBuf>,
    /// With `--check-models` or `--models-file`: exit 2 when the model list
    /// could not be read, instead of reporting it and carrying on.
    #[arg(long, requires = "models_source")]
    pub require_models: bool,
    /// With `--check-models`: environment variable holding the endpoint's
    /// own API key, sent only to the claim's origin and only over https.
    /// The key is never taken on the command line and never printed.
    #[arg(long, value_name = "VAR", requires = "check_models")]
    pub api_key_env: Option<String>,
    /// Print a `ts.claim-check/1` report.
    #[arg(long)]
    pub json: bool,
}

/// `check-endpoint` arguments.
#[derive(Debug, Args)]
pub struct CheckEndpointArgs {
    /// Endpoint base URL, usually ending in `/v1`.
    pub base_url: String,
    /// Reference file (`ts.reference-logprobs/1`).
    #[arg(long, short = 'r', value_name = "PATH")]
    pub reference: PathBuf,
    /// Require the reference file to have this published set_hash.
    #[arg(long, value_name = "HEX")]
    pub expect_set_hash: Option<String>,
    /// Challenges to send, sampled from the set (0 for all).
    #[arg(long, default_value_t = 8)]
    pub sample: usize,
    /// Sampling seed, 64 hex digits (default: random; printed so a run
    /// can be repeated).
    #[arg(long, value_name = "HEX")]
    pub sample_seed: Option<String>,
    /// Model id to request (default: the reference file's repo id).
    #[arg(long, value_name = "ID")]
    pub model_id: Option<String>,
    /// Environment variable holding the endpoint's API key. The key is
    /// never taken on the command line and never printed.
    #[arg(long, value_name = "VAR")]
    pub api_key_env: Option<String>,
    /// Seconds per request.
    #[arg(long, value_name = "SECS", default_value_t = 60)]
    pub timeout: u64,
    /// Challenges in flight at once.
    #[arg(long, default_value_t = 2)]
    pub concurrency: usize,
    /// Attempts for a challenge outside tolerance; it fails only when
    /// every attempt does.
    #[arg(long, default_value_t = 3)]
    pub repeats: u32,
    /// Largest mean absolute logprob deviation per challenge (nats;
    /// default: the reference file's calibration, else 0.5).
    #[arg(long, value_name = "NATS")]
    pub max_mean_abs: Option<f64>,
    /// Largest deviation of any one token (nats; default: calibration,
    /// else 2).
    #[arg(long, value_name = "NATS")]
    pub max_token_abs: Option<f64>,
    /// Largest share of scored challenges that may fail before the run
    /// fails, 0 to 1 (default: calibration, else 0.25). 0 fails the run on
    /// any failing challenge, as 0.3.0 did.
    #[arg(long, value_name = "FRACTION")]
    pub max_fail_fraction: Option<f64>,
    /// Largest median, over the scored challenges, of their mean deviation
    /// (nats; default: calibration, else 0.35).
    #[arg(long, value_name = "NATS")]
    pub max_median: Option<f64>,
    /// Send llama.cpp's `cache_prompt: false` with every challenge, for
    /// self-checks and calibration against your own llama.cpp server. A
    /// marketplace should not send it, so challenges look like ordinary
    /// requests.
    #[arg(long)]
    pub no_prompt_cache: bool,
    /// Check response signatures against this `ts.served-weights/1` claim
    /// (a file or an http(s) URL). Without it, the claim is fetched from
    /// the endpoint's well-known path when one is served there. With a
    /// claim, an unsigned or badly signed response fails its challenge.
    #[arg(long, value_name = "PATH|URL")]
    pub claim: Option<String>,
    /// Fail when the endpoint serves no claim (no signed responses).
    #[arg(long)]
    pub require_signatures: bool,
    /// Allowed signature timestamp skew in seconds, either way (1 to
    /// 604800). Default: `verify.max_skew_secs` in the config, else 300.
    #[arg(long, value_name = "SECS")]
    pub max_skew: Option<u64>,
    /// Also check this revocation list (file or URL; repeatable), for
    /// example one your marketplace keeps. With a claim, the seller's list
    /// at `/.well-known/tensorseed/revocations.json` is fetched too (next
    /// to a claim read from its well-known path, else from the endpoint).
    /// A revocation in effect fails the run; a list that cannot be read
    /// makes it inconclusive.
    #[arg(long, value_name = "PATH|URL")]
    pub revocations: Vec<String>,
    /// Do not fetch the seller's revocation list (lists given with
    /// `--revocations` are still read). Use it when the list cannot be
    /// read and you accept not knowing whether the claim was revoked.
    #[arg(long)]
    pub no_revocations: bool,
    /// Fail a challenge whose response has no valid usage receipt
    /// (`ts.response-sig/2`). Every receipt is checked against the exact
    /// request sent, whether or not this is set.
    #[arg(long)]
    pub require_receipt: bool,
    /// Print one JSON document (`ts.check-endpoint/1`) on stdout.
    #[arg(long)]
    pub json: bool,
}

/// `calibrate-reference` arguments.
#[derive(Debug, Args)]
pub struct CalibrateReferenceArgs {
    /// Base URL of an endpoint you run that serves the same verified
    /// file, usually ending in `/v1`.
    pub base_url: String,
    /// Reference file (`ts.reference-logprobs/1`).
    #[arg(long, short = 'r', value_name = "PATH")]
    pub reference: PathBuf,
    /// Write the calibrated reference file here (owner-only). It may be
    /// the input path.
    #[arg(long, short = 'o', value_name = "PATH")]
    pub out: PathBuf,
    /// Also write the new public commitment here.
    #[arg(long, value_name = "PATH")]
    pub commitment: Option<PathBuf>,
    /// Full passes over the set (2 to 100).
    #[arg(long, default_value_t = 10)]
    pub runs: u32,
    /// Safety factor applied to the observed spread (1 to 10).
    #[arg(long, default_value_t = 1.5)]
    pub margin: f64,
    /// Model id to request (default: the reference file's repo id).
    #[arg(long, value_name = "ID")]
    pub model_id: Option<String>,
    /// Environment variable holding the endpoint's API key. The key is
    /// never taken on the command line and never printed.
    #[arg(long, value_name = "VAR")]
    pub api_key_env: Option<String>,
    /// Seconds per request.
    #[arg(long, value_name = "SECS", default_value_t = 60)]
    pub timeout: u64,
    /// Challenges in flight at once. Use the concurrency your checks will
    /// use, so batching effects are measured.
    #[arg(long, default_value_t = 2)]
    pub concurrency: usize,
    /// Send llama.cpp's `cache_prompt: false`. Leave it off to measure the
    /// prompt cache effects that real checks will see.
    #[arg(long)]
    pub no_prompt_cache: bool,
    /// Engine version to record (default: the endpoint's `/props` build
    /// info, or `unknown`).
    #[arg(long, value_name = "TEXT")]
    pub engine_version: Option<String>,
}

/// `verify` arguments.
#[derive(Debug, Args)]
pub struct VerifyArgs {
    /// A directory written by `pull`, or a repo id `org/name[@rev]`.
    pub target: String,
    /// Directory to check when the target is a repo id (default: the pull default).
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Repo whose catalog manifest to check a directory against.
    #[arg(long)]
    pub repo: Option<String>,
    /// Repo type.
    #[arg(long = "type", value_enum, default_value_t = RepoTypeArg::Model)]
    pub repo_type: RepoTypeArg,
    /// Revision (commit SHA for the catalog; any revision with --hf).
    #[arg(long)]
    pub revision: Option<String>,
    /// Check against the Hugging Face Hub's own SHA-256 (LFS) and git blob ids.
    #[arg(long, conflicts_with = "manifest_file")]
    pub hf: bool,
    /// Check against a manifest file (signed entry or plain manifest).
    #[arg(long)]
    pub manifest_file: Option<PathBuf>,
    /// Use the local catalog copy without syncing.
    #[arg(long)]
    pub no_wait: bool,
    /// Use this subscribed catalog (required when two catalogs disagree on hashes).
    #[arg(long, value_name = "NAME")]
    pub catalog: Option<String>,
    /// Count missing pickle files as failures (by default they were skipped on pull).
    #[arg(long)]
    pub strict: bool,
    /// Hashing threads.
    #[arg(long, default_value_t = 4)]
    pub threads: usize,
}

/// `harvest` arguments.
#[derive(Debug, Args)]
pub struct HarvestArgs {
    /// Keep running: re-check the watchlist every `harvest.poll_interval_secs`.
    #[arg(long)]
    pub watch: bool,
    /// Only harvest these repo ids (default: everything in the watchlist).
    #[arg(long, num_args = 1..)]
    pub only: Vec<String>,
    /// Plan only: discover and print what would be harvested.
    #[arg(long)]
    pub dry_run: bool,
    /// Print what has been harvested so far and exit.
    #[arg(long, conflicts_with_all = ["watch", "dry_run"])]
    pub status: bool,
    /// Stop after this many watch cycles (0 = forever; for testing).
    #[arg(long, default_value_t = 0, hide = true)]
    pub max_cycles: u64,
    /// Accept this license id for every repo in this run even though it is
    /// not on the allowlist (repeatable). Prefer the per-repo
    /// `allow_license` in the watchlist for anything long lived.
    #[arg(long = "allow-license", value_name = "ID")]
    pub allow_license: Vec<String>,
}

impl Command {
    /// Name used in "not implemented yet" messages.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Doctor(_) => "doctor",
            Self::Catalog(CatalogCmd::Create { .. }) => "catalog create",
            Self::Catalog(CatalogCmd::Subscribe { .. }) => "catalog subscribe",
            Self::Catalog(CatalogCmd::Keygen { .. }) => "catalog keygen",
            Self::Catalog(CatalogCmd::Info { .. }) => "catalog info",
            Self::Catalog(CatalogCmd::AddMirror { .. }) => "catalog add-mirror",
            Self::Catalog(CatalogCmd::Export { .. }) => "catalog export",
            Self::Catalog(CatalogCmd::Import { .. }) => "catalog import",
            Self::Catalog(CatalogCmd::ResignHead { .. }) => "catalog resign-head",
            Self::Catalog(CatalogCmd::UpdateInfo { .. }) => "catalog update-info",
            Self::Catalog(CatalogCmd::Snapshot) => "catalog snapshot",
            Self::Catalog(CatalogCmd::Anchor) => "catalog anchor",
            Self::Catalog(CatalogCmd::ChainStatus { .. }) => "catalog chain-status",
            Self::Catalog(CatalogCmd::List) => "catalog list",
            Self::Catalog(CatalogCmd::Add { .. }) => "catalog add",
            Self::Catalog(CatalogCmd::Remove { .. }) => "catalog remove",
            Self::Catalog(CatalogCmd::FollowList(FollowListCmd::Create { .. })) => {
                "catalog follow-list create"
            }
            Self::Catalog(CatalogCmd::FollowList(FollowListCmd::Sign { .. })) => {
                "catalog follow-list sign"
            }
            Self::Catalog(CatalogCmd::FollowList(FollowListCmd::Verify { .. })) => {
                "catalog follow-list verify"
            }
            Self::Catalog(CatalogCmd::FollowList(FollowListCmd::Follow { .. })) => {
                "catalog follow-list follow"
            }
            Self::Catalog(CatalogCmd::FollowList(FollowListCmd::Unfollow { .. })) => {
                "catalog follow-list unfollow"
            }
            Self::Publish { .. } => "publish",
            Self::Sync => "sync",
            Self::Harvest(_) => "harvest",
            Self::Pull(_) => "pull",
            Self::Seed { .. } => "seed",
            Self::Serve(_) => "serve",
            Self::Verify(_) => "verify",
            Self::ServeInference(_) => "serve-inference",
            Self::ReferenceLogprobs(_) => "reference-logprobs",
            Self::CheckEndpoint(_) => "check-endpoint",
            Self::CalibrateReference(_) => "calibrate-reference",
            Self::CheckClaim(_) => "check-claim",
            Self::ResponseKey(ResponseKeyCmd::Create { .. }) => "response-key create",
            Self::ResponseKey(ResponseKeyCmd::Show { .. }) => "response-key show",
            Self::ClaimServing(_) => "claim-serving",
            Self::RevokeClaim(_) => "revoke-claim",
            Self::AttestServing(_) => "attest-serving",
            Self::CheckAttestation(_) => "check-attestation",
            Self::SignResponses(_) => "sign-responses",
            Self::VerifyResponse(_) => "verify-response",
            Self::Ots(OtsCmd::Info(_)) => "ots info",
            Self::Ots(OtsCmd::Verify(_)) => "ots verify",
            Self::Ots(OtsCmd::Upgrade(_)) => "ots upgrade",
            Self::Ots(OtsCmd::Stamp(_)) => "ots stamp",
            Self::List { .. } => "list",
            Self::Show { .. } => "show",
            Self::Takedown { .. } => "takedown",
            Self::Jobs { .. } => "jobs",
            Self::Mirror(_) => "mirror",
            Self::Config(ConfigCmd::Show) => "config show",
            Self::Config(ConfigCmd::Path) => "config path",
            Self::Hf(HfCmd::Login) => "hf login",
            Self::Hf(HfCmd::Logout) => "hf logout",
            Self::Hf(HfCmd::Status) => "hf status",
            Self::Gui(_) => "gui",
            Self::Completions { .. } => "completions",
            Self::GenerateDocs { .. } => "generate-docs",
        }
    }
}

/// Write a completion script for `shell` to `out`.
///
/// # Errors
///
/// Returns an error if the script cannot be written, except for a broken
/// pipe (so `tensorseed completions bash | head` exits cleanly).
pub fn generate_completions(shell: CompletionShell, out: &mut dyn Write) -> anyhow::Result<()> {
    let mut cmd = Cli::command();
    let mut buf = Vec::new();
    clap_complete::generate::<clap_complete::Shell, _>(
        shell.into(),
        &mut cmd,
        "tensorseed",
        &mut buf,
    );
    match out.write_all(&buf) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(e).context("writing the completion script"),
    }
}

/// Write bash, zsh, fish, and PowerShell completions plus man pages under `dir`.
///
/// Completions go in `dir/completions/`. Man pages go in `dir/man/`, one page
/// per visible command (`tensorseed.1`, `tensorseed-pull.1`, and so on).
///
/// # Errors
///
/// Returns an error if a directory cannot be created or a file cannot be written.
pub fn write_shell_docs(dir: &Path) -> anyhow::Result<()> {
    let completions = dir.join("completions");
    let man = dir.join("man");
    std::fs::create_dir_all(&completions)
        .with_context(|| format!("creating {}", completions.display()))?;
    std::fs::create_dir_all(&man).with_context(|| format!("creating {}", man.display()))?;
    for (shell, name) in [
        (CompletionShell::Bash, "tensorseed.bash"),
        (CompletionShell::Zsh, "_tensorseed"),
        (CompletionShell::Fish, "tensorseed.fish"),
        (CompletionShell::PowerShell, "tensorseed.ps1"),
    ] {
        let mut buf = Vec::new();
        generate_completions(shell, &mut buf)?;
        let path = completions.join(name);
        std::fs::write(&path, buf).with_context(|| format!("writing {}", path.display()))?;
    }
    write_man_pages(Cli::command(), &man)
}

fn write_man_pages(mut cmd: clap::Command, dir: &Path) -> anyhow::Result<()> {
    cmd = cmd.disable_help_subcommand(true);
    cmd.build();
    fn walk(cmd: clap::Command, dir: &Path) -> anyhow::Result<()> {
        let parent = cmd
            .get_display_name()
            .unwrap_or_else(|| cmd.get_name())
            .to_owned();
        for sub in cmd.get_subcommands().filter(|s| !s.is_hide_set()).cloned() {
            let display = format!("{parent}-{}", sub.get_name());
            walk(sub.display_name(display), dir)?;
        }
        clap_mangen::Man::new(cmd)
            .generate_to(dir)
            .with_context(|| format!("writing man pages in {}", dir.display()))?;
        Ok(())
    }
    walk(cmd, dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_pull() {
        let cli = Cli::try_parse_from([
            "tensorseed",
            "pull",
            "org/name@main",
            "--from-hf",
            "--out",
            "/tmp/x",
        ])
        .unwrap();
        assert_eq!(cli.command.name(), "pull");
        assert!(
            Cli::try_parse_from([
                "tensorseed",
                "pull",
                "o/n",
                "--from-hf",
                "--manifest-file",
                "m.json"
            ])
            .is_err()
        );
    }

    #[test]
    fn pull_swarm_flags() {
        let cli = Cli::try_parse_from(["tensorseed", "pull", "org/name", "--no-swarm"]).unwrap();
        match cli.command {
            Command::Pull(a) => assert!(a.no_swarm && !a.swarm && !a.swarm_only),
            _ => panic!("expected pull"),
        }
        let cli = Cli::try_parse_from(["tensorseed", "pull", "org/name", "--swarm"]).unwrap();
        match cli.command {
            Command::Pull(a) => assert!(a.swarm && !a.no_swarm),
            _ => panic!("expected pull"),
        }
        // --from-hf with the default swarm flag is accepted; pull skips the
        // swarm silently because there is no torrent.
        assert!(
            Cli::try_parse_from(["tensorseed", "pull", "org/name", "--from-hf", "--swarm"]).is_ok()
        );
        assert!(
            Cli::try_parse_from(["tensorseed", "pull", "org/name", "--no-swarm", "--swarm"])
                .is_err()
        );
        assert!(
            Cli::try_parse_from([
                "tensorseed",
                "pull",
                "org/name",
                "--from-hf",
                "--swarm-only"
            ])
            .is_err()
        );
        let cli = Cli::try_parse_from([
            "tensorseed",
            "pull",
            "org/name",
            "--include",
            "*.gguf",
            "--include",
            "tokenizer.json",
            "--exclude",
            "*.md",
        ])
        .unwrap();
        match cli.command {
            Command::Pull(a) => {
                assert_eq!(a.include, vec!["*.gguf", "tokenizer.json"]);
                assert_eq!(a.exclude, vec!["*.md"]);
            }
            _ => panic!("expected pull"),
        }
    }

    #[test]
    fn parses_and_writes_completions() {
        let cli = Cli::try_parse_from(["tensorseed", "completions", "bash"]).unwrap();
        assert_eq!(cli.command.name(), "completions");
        assert!(Cli::try_parse_from(["tensorseed", "completions", "elvish"]).is_err());
        let dir = tempfile::tempdir().unwrap();
        write_shell_docs(dir.path()).unwrap();
        let bash = std::fs::read_to_string(dir.path().join("completions/tensorseed.bash")).unwrap();
        assert!(
            bash.contains("tensorseed"),
            "bash completions:
{bash}"
        );
        assert!(dir.path().join("completions/_tensorseed").is_file());
        assert!(dir.path().join("completions/tensorseed.fish").is_file());
        assert!(dir.path().join("completions/tensorseed.ps1").is_file());
        let man = std::fs::read_to_string(dir.path().join("man/tensorseed.1")).unwrap();
        assert!(
            man.contains("tensorseed") || man.contains("TENSORSEED"),
            "man page:
{man}"
        );
        assert!(dir.path().join("man/tensorseed-pull.1").is_file());
        assert!(dir.path().join("man/tensorseed-hf-login.1").is_file());
        assert!(!dir.path().join("man/tensorseed-generate-docs.1").exists());
        let hidden =
            Cli::try_parse_from(["tensorseed", "generate-docs", dir.path().to_str().unwrap()])
                .unwrap();
        assert_eq!(hidden.command.name(), "generate-docs");
    }

    #[test]
    fn parses_hf_subcommands() {
        for (args, name) in [
            (["tensorseed", "hf", "login"], "hf login"),
            (["tensorseed", "hf", "logout"], "hf logout"),
            (["tensorseed", "hf", "status"], "hf status"),
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            assert_eq!(cli.command.name(), name);
        }
    }

    #[test]
    fn parses_verify_modes() {
        let cli = Cli::try_parse_from(["tensorseed", "verify", "--hf", "org/name", "--dir", "d"])
            .unwrap();
        match cli.command {
            Command::Verify(v) => {
                assert!(v.hf);
                assert_eq!(v.target, "org/name");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_catalog_export_import() {
        let cli = Cli::try_parse_from([
            "tensorseed",
            "catalog",
            "export",
            "--out",
            "bundle.json",
            "--backend",
            "chia",
        ])
        .unwrap();
        assert_eq!(cli.command.name(), "catalog export");
        let cli = Cli::try_parse_from([
            "tensorseed",
            "catalog",
            "import",
            "bundle.json",
            "--backend",
            "file",
            "--dry-run",
        ])
        .unwrap();
        match cli.command {
            Command::Catalog(CatalogCmd::Import {
                backend, dry_run, ..
            }) => {
                assert_eq!(backend, Some(BackendArg::File));
                assert!(dry_run);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_publish_dataset() {
        let cli = Cli::try_parse_from([
            "tensorseed",
            "-v",
            "publish",
            "org/data",
            "--type",
            "dataset",
        ])
        .unwrap();
        match cli.command {
            Command::Publish { repo_type, .. } => assert_eq!(repo_type, RepoTypeArg::Dataset),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(cli.verbose, 1);
    }
}
