// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! OpenTimestamps network clients (Bitcoin header sources, Bitcoin Core
//! JSON-RPC, and public calendars) plus re-exports of the pure verifier in
//! [`tensorseed_verify::ots`].

pub mod calendar;
pub mod headers;
pub mod url_policy;

pub use calendar::CalendarClient;
pub use headers::{BitcoinRpcClient, HeaderClient};
pub use tensorseed_verify::ots::*;
pub use url_policy::{SafeUrl, calendar_uri_allowed};

/// Default Esplora-compatible Bitcoin header sources (section 7.4).
pub const DEFAULT_HEADER_SOURCES: &[&str] =
    &["https://mempool.space/api", "https://blockstream.info/api"];

/// Default public OpenTimestamps calendars (section 7.4).
pub const DEFAULT_CALENDARS: &[&str] = &[
    "https://alice.btc.calendar.opentimestamps.org",
    "https://bob.btc.calendar.opentimestamps.org",
    "https://finney.calendar.eternitywall.com",
];

/// Built-in allowed calendar host suffixes for upgrading pending proofs
/// (HTTPS on port 443 only; appendix A and section 7.4).
pub const DEFAULT_CALENDAR_HOST_SUFFIXES: &[&str] = &[
    ".calendar.opentimestamps.org",
    ".calendar.eternitywall.com",
    ".calendar.catallaxy.com",
];

/// Default per-request HTTP timeout in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 10;
