// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Application-level OpenTimestamps verification, caching, upgrading, and
//! stamping (docs/plans/0.4.4.md, sections 5 and 7).

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::Digest as _;
use tensorseed_catalog::file::unix_now;
pub use tensorseed_catalog::ots::*;
use tensorseed_core::time::rfc3339;

use crate::claim_check::check;
use crate::config::{Config, expand};

const CACHE_SCHEMA: &str = "ts.ots-cache/1";
const HASH_BUF_BYTES: usize = 64 * 1024;

/// Default detached proof path for `file`: `<file>.ots`.
///
/// Uses `OsString` append rather than `Path::with_extension` so filenames
/// with dots (such as `archive.tar.gz`) become `archive.tar.gz.ots`.
#[must_use]
pub fn default_ots_path(file: &Path) -> PathBuf {
    let mut s = file.as_os_str().to_os_string();
    s.push(".ots");
    PathBuf::from(s)
}

/// Stream-hash a file with SHA-256 without loading it all into memory.
///
/// # Errors
///
/// Fails when the file cannot be opened or read.
pub fn sha256_file(path: &Path) -> anyhow::Result<[u8; 32]> {
    let f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut reader = std::io::BufReader::with_capacity(HASH_BUF_BYTES, f);
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; HASH_BUF_BYTES];
    loop {
        let n = reader
            .read(&mut buf)
            .with_context(|| format!("reading {}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
}

/// Read a `.ots` file capped at `MAX_PROOF_BYTES + 1` bytes so oversized files
/// fail cleanly without allocating large buffers.
///
/// # Errors
///
/// Fails when the file cannot be opened or read.
pub fn read_proof_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    let f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let limit = (MAX_PROOF_BYTES + 1) as u64;
    let mut buf = Vec::new();
    f.take(limit)
        .read_to_end(&mut buf)
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(buf)
}

/// Parse a 64-character SHA-256 hex digest (with optional `sha256:` prefix).
///
/// # Errors
///
/// Fails when `raw` is not 64 hex characters.
pub fn parse_digest_hex(raw: &str) -> anyhow::Result<[u8; 32]> {
    let s = raw.trim();
    let s = s.strip_prefix("sha256:").unwrap_or(s);
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("--digest must be 64 hex characters (optional sha256: prefix)");
    }
    let bytes = hex::decode(s).context("decoding --digest hex")?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("digest must be 32 bytes"))?;
    Ok(arr)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CacheFile {
    schema: String,
    entries: BTreeMap<String, CacheEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheEntry {
    file_digest: String,
    height: u32,
    block_hash: String,
    time_unix: u64,
    depth: u32,
    sources: Vec<String>,
    all_bitcoin_valid: bool,
    verified_unix: u64,
}

fn cache_path(cfg: &Config) -> PathBuf {
    let db = expand(&cfg.general.state_db);
    db.parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        .join("ots-cache.json")
}

fn load_cache(path: &Path) -> CacheFile {
    let Ok(bytes) = std::fs::read(path) else {
        return CacheFile {
            schema: CACHE_SCHEMA.into(),
            entries: BTreeMap::new(),
        };
    };
    match serde_json::from_slice::<CacheFile>(&bytes) {
        Ok(c) if c.schema == CACHE_SCHEMA => c,
        Ok(_) => {
            tracing::warn!("ignoring {} with unexpected schema", path.display());
            CacheFile {
                schema: CACHE_SCHEMA.into(),
                entries: BTreeMap::new(),
            }
        }
        Err(e) => {
            tracing::warn!("ignoring unreadable OTS cache {}: {e}", path.display());
            CacheFile {
                schema: CACHE_SCHEMA.into(),
                entries: BTreeMap::new(),
            }
        }
    }
}

fn save_cache(path: &Path, cache: &CacheFile) {
    let res = (|| -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(cache)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if let Err(e) = res {
        tracing::warn!("could not save {}: {e:#}", path.display());
    }
}

/// Parameters for [`verify()`].
#[derive(Debug, Clone)]
pub struct VerifyRequest {
    /// Expected SHA-256 of the stamped file.
    pub digest: [u8; 32],
    /// Subject category for `ts.ots-check/1`.
    pub subject: OtsSubject,
    /// Raw `.ots` bytes.
    pub proof_bytes: Vec<u8>,
    /// Optional CLI `--header-source` overrides.
    pub header_sources: Vec<String>,
    /// Optional CLI `--min-sources` override.
    pub min_sources: Option<usize>,
    /// Optional CLI `--bitcoin-rpc` override.
    pub bitcoin_rpc: Option<String>,
    /// Optional CLI `--min-depth` override.
    pub min_depth: Option<u32>,
    /// Try upgrading pending attestations in memory before verifying.
    pub upgrade: bool,
    /// Ignore and do not write the local verification cache.
    pub no_cache: bool,
    /// Fail on any bad Bitcoin attestation and exit 1 on pending/inconclusive.
    pub strict: bool,
}

/// Verify an OpenTimestamps proof against `req.digest`, using the local cache
/// unless `req.no_cache` is set.
///
/// # Errors
///
/// Fails on invalid URL options, a configured `ots.bitcoin_rpc_env` that is
/// unset, or HTTP client construction failure.
pub async fn verify(cfg: &Config, req: VerifyRequest) -> anyhow::Result<OtsReport> {
    let min_depth = req.min_depth.unwrap_or(cfg.ots.min_depth);
    if !(1..=32).contains(&min_depth) {
        bail!("--min-depth must be between 1 and 32");
    }

    let mut proof = match DetachedProof::parse(&req.proof_bytes) {
        Ok(p) => p,
        Err(_) => {
            let opts = VerifyOptions {
                subject: req.subject,
                min_sources: req.min_sources.unwrap_or(cfg.ots.min_sources),
                min_depth,
                strict: req.strict,
            };
            return Ok(verify_bytes(&req.digest, &req.proof_bytes, &[], &opts));
        }
    };

    let mut extra_warnings = Vec::new();
    if req.upgrade && !proof.pending_to_upgrade().is_empty() {
        match upgrade(cfg, proof.clone(), &[]).await {
            Ok(out) => {
                if out.upgraded > 0 {
                    proof = out.proof;
                }
                for u in out.skipped_disallowed {
                    extra_warnings.push(format!("skipped disallowed calendar: {u}"));
                }
                for e in out.errors {
                    extra_warnings.push(format!("calendar upgrade: {e}"));
                }
            }
            Err(e) => extra_warnings.push(format!("calendar upgrade failed: {e:#}")),
        }
    }

    // Resolve H3 Bitcoin RPC vs H2 public header sources.
    let rpc_url: Option<String> = if let Some(u) = req.bitcoin_rpc {
        Some(u)
    } else if req.header_sources.is_empty() && !cfg.ots.bitcoin_rpc_env.is_empty() {
        let var = &cfg.ots.bitcoin_rpc_env;
        let val = std::env::var(var).unwrap_or_default();
        if val.trim().is_empty() {
            bail!(
                "ots.bitcoin_rpc_env names {var}, which is unset or empty; set it or pass --header-source"
            );
        }
        Some(val)
    } else {
        None
    };

    let min_sources = req.min_sources.unwrap_or(if rpc_url.is_some() {
        1
    } else {
        cfg.ots.min_sources
    });
    if min_sources < 1 {
        bail!("--min-sources must be at least 1");
    }

    // Validate URLs before checking cache so bad CLI flags always fail cleanly.
    let timeout = Duration::from_secs(cfg.ots.timeout_secs);
    let rpc_client = match &rpc_url {
        Some(u) => Some(BitcoinRpcClient::new(
            SafeUrl::parse(u, "--bitcoin-rpc")?,
            timeout,
        )?),
        None => None,
    };
    let header_client = if rpc_client.is_none() {
        let raw_sources = if req.header_sources.is_empty() {
            &cfg.ots.header_sources
        } else {
            &req.header_sources
        };
        let mut parsed = Vec::with_capacity(raw_sources.len());
        for u in raw_sources {
            parsed.push(SafeUrl::parse(u, "--header-source")?);
        }
        Some(HeaderClient::new(parsed, timeout)?)
    } else {
        None
    };

    let opts = VerifyOptions {
        subject: req.subject,
        min_sources,
        min_depth,
        strict: req.strict,
    };

    // Short-circuit digest mismatch or pending-only proofs without touching the network.
    let heights = required_heights(&proof, min_depth);
    if proof.file_digest != req.digest || heights.is_empty() {
        let mut rep = verify_proof(&req.digest, &proof, &[], &opts);
        rep.warnings.extend(extra_warnings);
        return Ok(rep);
    }

    let effective_bytes = proof.to_bytes();
    let proof_sha256 = hex::encode(sha2::Sha256::digest(&effective_bytes));
    let digest_hex = hex::encode(req.digest);
    let cpath = cache_path(cfg);

    if !req.no_cache {
        let cache = load_cache(&cpath);
        if let Some(entry) = cache.entries.get(&proof_sha256)
            && entry.file_digest == digest_hex
            && entry.depth >= min_depth
            && entry.sources.len() >= min_sources
            && (!req.strict || entry.all_bitcoin_valid)
        {
            let mut rep = cached_report(&req.digest, req.subject, &proof, entry);
            rep.warnings.extend(extra_warnings);
            return Ok(rep);
        }
    }

    let sources: Vec<SourceHeaders> = if let Some(rpc) = rpc_client {
        vec![rpc.fetch_heights(&heights).await]
    } else if let Some(hc) = header_client {
        let att_count = proof.bitcoin_heights().len().max(1);
        let cap = (2 * min_depth as usize).max(14) * att_count;
        hc.fetch_heights(&heights, cap).await
    } else {
        Vec::new()
    };

    let mut rep = verify_proof(&req.digest, &proof, &sources, &opts);
    rep.warnings.extend(extra_warnings);

    if !req.no_cache
        && rep.result == OtsResult::Complete
        && let Some(btc) = &rep.bitcoin
    {
        let all_bitcoin_valid = !rep.attestations.iter().any(|a| {
            matches!(
                a,
                AttestationEntry::Bitcoin { status, .. } if status == "failed"
            )
        });
        let mut cache = load_cache(&cpath);
        cache.schema = CACHE_SCHEMA.into();
        cache.entries.insert(
            proof_sha256,
            CacheEntry {
                file_digest: digest_hex,
                height: btc.height,
                block_hash: btc.block_hash.clone(),
                time_unix: btc.time_unix,
                depth: btc.depth,
                sources: btc.sources.clone(),
                all_bitcoin_valid,
                verified_unix: unix_now(),
            },
        );
        save_cache(&cpath, &cache);
    }

    Ok(rep)
}

fn cached_report(
    digest: &[u8; 32],
    subject: OtsSubject,
    proof: &DetachedProof,
    entry: &CacheEntry,
) -> OtsReport {
    let time_iso = rfc3339(entry.time_unix);
    let mut attestations = Vec::new();
    let mut pending_count = 0usize;
    for leaf in proof.leaves() {
        match leaf.attestation {
            Attestation::Bitcoin { height } => {
                let (status, detail) = if *height == entry.height {
                    (
                        "complete".to_owned(),
                        format!(
                            "verified in Bitcoin block {height} (before about {time_iso}; cached)"
                        ),
                    )
                } else {
                    ("complete".to_owned(), "cached verification".to_owned())
                };
                attestations.push(AttestationEntry::Bitcoin {
                    height: *height,
                    status,
                    detail,
                });
            }
            Attestation::Pending { uri } => {
                pending_count += 1;
                attestations.push(AttestationEntry::Pending {
                    host: uri.clone(),
                    status: "pending".into(),
                    detail: "calendar commitment not yet upgraded to Bitcoin".into(),
                });
            }
            Attestation::Unknown { tag, payload } => {
                attestations.push(AttestationEntry::Ignored {
                    tag: hex::encode(tag),
                    status: "ignored".into(),
                    detail: format!(
                        "unrecognized attestation tag ({} byte payload), ignored",
                        payload.len()
                    ),
                });
            }
        }
    }
    let mut warnings = Vec::new();
    if pending_count > 0 {
        warnings.push(format!(
            "also pending at {pending_count} calendar{}",
            if pending_count == 1 { "" } else { "s" }
        ));
    }
    let cached_note = "verified (cached; pass --no-cache to re-check)";
    OtsReport {
        schema: OTS_CHECK_SCHEMA.into(),
        subject,
        digest: format!("sha256:{}", hex::encode(digest)),
        result: OtsResult::Complete,
        bitcoin: Some(BitcoinMatch {
            height: entry.height,
            block_hash: entry.block_hash.clone(),
            time_unix: entry.time_unix,
            time_iso,
            depth: entry.depth,
            sources: entry.sources.clone(),
        }),
        attestations,
        checks: vec![
            check("format", Status::Pass, "valid SHA-256 detached OTS proof"),
            check("digest", Status::Pass, "proof matches expected SHA-256"),
            check(
                "path",
                Status::Pass,
                "all operations executed within limits",
            ),
            check("header_pow", Status::Pass, cached_note),
            check("header_floor", Status::Pass, cached_note),
            check("header_agreement", Status::Pass, cached_note),
            check("depth", Status::Pass, cached_note),
            check("merkle_root", Status::Pass, cached_note),
        ],
        warnings,
    }
}

/// Result of [`upgrade`].
#[derive(Debug, Clone)]
pub struct UpgradeOutcome {
    /// Updated proof (identical to input when `upgraded == 0`).
    pub proof: DetachedProof,
    /// Number of pending attestations replaced with Bitcoin attestations.
    pub upgraded: usize,
    /// Pending attestations still waiting on calendars.
    pub still_pending: usize,
    /// Pending calendar URIs refused by the allowlist (never contacted).
    pub skipped_disallowed: Vec<String>,
    /// Non-fatal errors from contacted calendars.
    pub errors: Vec<String>,
}

/// Query allowlisted calendars to upgrade pending attestations in `proof`.
///
/// # Errors
///
/// Fails on invalid configured/extra calendar URLs or HTTP client setup errors.
pub async fn upgrade(
    cfg: &Config,
    mut proof: DetachedProof,
    extra_calendars: &[String],
) -> anyhow::Result<UpgradeOutcome> {
    let mut allowed = Vec::new();
    for u in cfg.ots.calendars.iter().chain(extra_calendars.iter()) {
        allowed.push(SafeUrl::parse(u, "calendar")?);
    }
    let client = CalendarClient::new(allowed.clone(), Duration::from_secs(cfg.ots.timeout_secs))?;

    let pending = proof.pending_to_upgrade();
    let mut upgraded = 0usize;
    let mut still_pending = 0usize;
    let mut skipped_disallowed = Vec::new();
    let mut errors = Vec::new();

    for (commitment, uri) in pending {
        if let Err(e) = calendar_uri_allowed(&uri, &allowed) {
            skipped_disallowed.push(e.to_string());
            still_pending += 1;
            continue;
        }
        match client.upgrade(&uri, &commitment).await {
            Ok(Some(sub)) => match proof.merge_upgrade(&commitment, &uri, sub) {
                Ok(true) => upgraded += 1,
                Ok(false) => still_pending += 1,
                Err(e) => {
                    errors.push(e.to_string());
                    still_pending += 1;
                }
            },
            Ok(None) => still_pending += 1,
            Err(e) => {
                errors.push(e.to_string());
                still_pending += 1;
            }
        }
    }

    Ok(UpgradeOutcome {
        proof,
        upgraded,
        still_pending,
        skipped_disallowed,
        errors,
    })
}

/// Result of [`stamp`].
#[derive(Debug, Clone)]
pub struct StampOutcome {
    /// Detached pending proof ready to write to `<file>.ots`.
    pub proof: DetachedProof,
    /// Safe labels of calendars that accepted the commitment.
    pub accepted: Vec<String>,
    /// Non-fatal errors from calendars that failed.
    pub warnings: Vec<String>,
}

/// Submit a nonced commitment of `file_digest` to the configured calendars and
/// return a pending [`DetachedProof`].
///
/// # Errors
///
/// Fails if fewer than `min_calendars` accept, a calendar URL is invalid, or
/// the OS random source fails.
pub async fn stamp(
    cfg: &Config,
    file_digest: [u8; 32],
    calendars_override: &[String],
    min_calendars: Option<usize>,
) -> anyhow::Result<StampOutcome> {
    let raw_cals = if calendars_override.is_empty() {
        &cfg.ots.calendars
    } else {
        calendars_override
    };
    if raw_cals.is_empty() {
        bail!("no OpenTimestamps calendars configured");
    }
    let min_cals = min_calendars.unwrap_or(cfg.ots.min_calendars);
    if min_cals < 1 {
        bail!("--min-calendars must be at least 1");
    }
    let mut cals = Vec::with_capacity(raw_cals.len());
    for u in raw_cals {
        cals.push(SafeUrl::parse(u, "--calendar")?);
    }

    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|e| anyhow::anyhow!("random source: {e}"))?;
    let mut step1 = Vec::with_capacity(48);
    step1.extend_from_slice(&file_digest);
    step1.extend_from_slice(&nonce);
    let commitment: [u8; 32] = sha2::Sha256::digest(&step1).into();

    let client = CalendarClient::new(cals.clone(), Duration::from_secs(cfg.ots.timeout_secs))?;
    let mut subtrees = Vec::new();
    let mut accepted = Vec::new();
    let mut warnings = Vec::new();

    for cal in &cals {
        match client.submit(cal, &commitment).await {
            Ok(ts) => {
                accepted.push(cal.label().to_owned());
                subtrees.push(ts);
            }
            Err(e) => warnings.push(e.to_string()),
        }
    }

    if subtrees.len() < min_cals {
        bail!(
            "only {} of {} calendars accepted (need {min_cals}): {}",
            subtrees.len(),
            cals.len(),
            warnings.join("; ")
        );
    }

    let proof = DetachedProof::new_stamped(file_digest, nonce, subtrees)
        .context("building detached OTS proof")?;
    Ok(StampOutcome {
        proof,
        accepted,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ots_path_preserves_existing_extensions() {
        assert_eq!(
            default_ots_path(Path::new("SHA256SUMS")),
            PathBuf::from("SHA256SUMS.ots")
        );
        assert_eq!(
            default_ots_path(Path::new("/tmp/foo.tar.gz")),
            PathBuf::from("/tmp/foo.tar.gz.ots")
        );
    }

    #[test]
    fn parse_digest_hex_accepts_plain_and_prefixed() {
        let hex64 = "ab".repeat(32);
        assert_eq!(parse_digest_hex(&hex64).unwrap(), [0xab; 32]);
        assert_eq!(
            parse_digest_hex(&format!("sha256:{hex64}")).unwrap(),
            [0xab; 32]
        );
        assert!(parse_digest_hex("abcd").is_err());
        assert!(parse_digest_hex(&"zz".repeat(32)).is_err());
    }
}
