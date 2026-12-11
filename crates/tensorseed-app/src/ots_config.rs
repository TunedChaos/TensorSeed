// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! `[ots]` configuration (docs/plans/0.4.4.md, section 7.4).

use anyhow::bail;
use serde::{Deserialize, Serialize};
use tensorseed_catalog::ots::{
    DEFAULT_CALENDARS, DEFAULT_HEADER_SOURCES, DEFAULT_MIN_DEPTH, DEFAULT_MIN_SOURCES,
    DEFAULT_TIMEOUT_SECS, SafeUrl,
};

/// `[ots]`: Bitcoin timestamp (OpenTimestamps) verification and stamping
/// settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OtsConfig {
    /// Esplora-compatible Bitcoin header API base URLs (at least
    /// `min_sources` must agree).
    pub header_sources: Vec<String>,
    /// Minimum number of independent header sources that must agree (default 2).
    pub min_sources: usize,
    /// Minimum confirmations (attested block plus `min_depth - 1` following
    /// blocks; default 6).
    pub min_depth: u32,
    /// Optional environment variable name holding a Bitcoin Core JSON-RPC URL
    /// (replaces `header_sources` when set; never put credentials in the
    /// config file).
    pub bitcoin_rpc_env: String,
    /// Public OpenTimestamps calendar URLs for `ots stamp` and allowlisted for
    /// `ots upgrade`.
    pub calendars: Vec<String>,
    /// Minimum calendars that must accept in `ots stamp` (default 2).
    pub min_calendars: usize,
    /// Per-request HTTP timeout in seconds (default 10).
    pub timeout_secs: u64,
}

impl Default for OtsConfig {
    fn default() -> Self {
        Self {
            header_sources: DEFAULT_HEADER_SOURCES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            min_sources: DEFAULT_MIN_SOURCES,
            min_depth: DEFAULT_MIN_DEPTH,
            bitcoin_rpc_env: String::new(),
            calendars: DEFAULT_CALENDARS.iter().map(|s| (*s).to_owned()).collect(),
            min_calendars: 2,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }
}

impl OtsConfig {
    /// Validate every `[ots]` setting.
    ///
    /// # Errors
    ///
    /// Returns an error naming the invalid key without repeating URL values.
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.min_sources < 1 {
            bail!("ots.min_sources must be at least 1");
        }
        if !(1..=32).contains(&self.min_depth) {
            bail!("ots.min_depth must be between 1 and 32");
        }
        if self.min_calendars < 1 {
            bail!("ots.min_calendars must be at least 1");
        }
        if !(1..=120).contains(&self.timeout_secs) {
            bail!("ots.timeout_secs must be between 1 and 120");
        }
        if !self.bitcoin_rpc_env.is_empty()
            && !self
                .bitcoin_rpc_env
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            bail!(
                "ots.bitcoin_rpc_env must be an environment variable name (like BITCOIN_RPC_URL), \
                 not a URL or credential"
            );
        }
        for u in &self.header_sources {
            SafeUrl::parse(u, "ots.header_sources")?;
        }
        for u in &self.calendars {
            SafeUrl::parse(u, "ots.calendars")?;
        }
        Ok(())
    }
}
