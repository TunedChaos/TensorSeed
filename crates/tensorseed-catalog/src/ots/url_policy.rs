// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! URL validation, calendar host allowlisting, safe error redaction, and
//! bounded HTTP body reading for OpenTimestamps clients.

use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use reqwest::Url;

use crate::{CatalogError, Result};

use super::DEFAULT_CALENDAR_HOST_SUFFIXES;

/// A validated URL whose `Debug` and [`Self::label`] never expose userinfo,
/// path segments, or query strings (which may hold provider keys or node
/// credentials).
#[derive(Clone, PartialEq, Eq)]
pub struct SafeUrl {
    url: Url,
    label: String,
}

impl fmt::Debug for SafeUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SafeUrl({})", self.label)
    }
}

impl SafeUrl {
    /// Parse and check a configured URL (header source, calendar, or Bitcoin
    /// RPC node).
    ///
    /// Allows `https://` everywhere and `http://` only for loopback hosts
    /// (`localhost`, `127.0.0.1`, `::1`). Error messages never repeat `raw`.
    ///
    /// # Errors
    ///
    /// [`CatalogError::Config`] when `raw` is not a valid URL, has no host,
    /// contains a fragment, or uses a disallowed scheme.
    pub fn parse(raw: &str, kind: &str) -> Result<Self> {
        let Ok(url) = Url::parse(raw.trim()) else {
            return Err(CatalogError::Config(format!(
                "{kind} is not a valid URL (value not shown)"
            )));
        };
        if url.fragment().is_some() {
            return Err(CatalogError::Config(format!(
                "{kind} URL must not have a fragment"
            )));
        }
        let Some(host) = url.host_str().filter(|h| !h.is_empty()) else {
            return Err(CatalogError::Config(format!("{kind} URL has no host")));
        };
        match url.scheme() {
            "https" => {}
            "http" if is_loopback_host(host) => {}
            "http" => {
                return Err(CatalogError::Config(format!(
                    "{kind} URL uses http to a non-loopback host; use https"
                )));
            }
            other => {
                return Err(CatalogError::Config(format!(
                    "{kind} URL uses unsupported scheme {other}; only https is allowed"
                )));
            }
        }
        let label = format_label(&url);
        Ok(Self { url, label })
    }

    /// Underlying parsed URL.
    #[must_use]
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Safe `scheme://host[:port]` label for reports, logs, and errors.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Base URL without trailing slashes, for appending fixed API paths.
    #[must_use]
    pub(crate) fn base_trimmed(&self) -> String {
        self.url.as_str().trim_end_matches('/').to_owned()
    }
}

/// True for `localhost`, `127.0.0.0/8`, and `::1`.
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .is_ok_and(|a| a.is_loopback())
}

fn format_label(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(p) => format!("{}://{host}:{p}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    }
}

/// Check whether a calendar URL from a proof's `Pending` attestation may be
/// contacted (section 7.4).
///
/// Allowed only when it matches an explicitly configured calendar (same
/// scheme, host, port, and base path) OR matches one of the built-in public
/// calendar host suffixes over HTTPS on port 443 with no path, query,
/// fragment, or userinfo.
///
/// # Errors
///
/// [`CatalogError::Config`] when the URL is malformed or not allowlisted.
pub fn calendar_uri_allowed(uri: &str, configured: &[SafeUrl]) -> Result<SafeUrl> {
    let Ok(url) = Url::parse(uri.trim()) else {
        return Err(CatalogError::Config(
            "pending calendar URI is not a valid URL".into(),
        ));
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(CatalogError::Config(
            "pending calendar URI must not contain credentials, query, or fragment".into(),
        ));
    }
    let Some(host) = url.host_str().filter(|h| !h.is_empty()) else {
        return Err(CatalogError::Config(
            "pending calendar URI has no host".into(),
        ));
    };

    // 1. Exact origin + base path match against explicitly configured calendars.
    let norm_path = url.path().trim_end_matches('/');
    for allowed in configured {
        let a = allowed.url();
        let a_host = a.host_str().unwrap_or_default();
        if url.scheme() == a.scheme()
            && host.eq_ignore_ascii_case(a_host)
            && url.port_or_known_default() == a.port_or_known_default()
            && norm_path == a.path().trim_end_matches('/')
        {
            return Ok(SafeUrl {
                label: format_label(&url),
                url,
            });
        }
    }

    // 2. Built-in public calendar patterns: HTTPS, default port 443, domain
    //    host (never an IP), empty/root path.
    if url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && norm_path.is_empty()
        && host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .is_err()
        && matches_default_calendar_host(host)
    {
        return Ok(SafeUrl {
            label: format_label(&url),
            url,
        });
    }

    Err(CatalogError::Config(format!(
        "calendar host {} is not on the allowlist",
        format_label(&url)
    )))
}

fn matches_default_calendar_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    for suffix in DEFAULT_CALENDAR_HOST_SUFFIXES {
        if let Some(prefix) = lower.strip_suffix(suffix) {
            if prefix.is_empty()
                || prefix.starts_with('.')
                || prefix.ends_with('.')
                || prefix.contains("..")
            {
                continue;
            }
            if prefix
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
            {
                return true;
            }
        }
    }
    false
}

/// Build a `reqwest::Client` that never follows redirects and enforces `timeout`.
///
/// # Errors
///
/// [`CatalogError::Http`] if the TLS client cannot be constructed.
pub fn build_http_client(timeout: Duration) -> Result<reqwest::Client> {
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(timeout)
        .timeout(timeout)
        .user_agent(concat!("tensorseed/", env!("CARGO_PKG_VERSION")))
        .build()?;
    Ok(http)
}

/// Stream a response body up to `max_bytes`, returning an error without
/// reading more bytes if the limit is exceeded.
///
/// # Errors
///
/// Returns a short, URL-free description on transport error or oversize body.
pub async fn read_capped_body(
    resp: &mut reqwest::Response,
    max_bytes: usize,
) -> std::result::Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| transport_text(&e))? {
        if buf.len() + chunk.len() > max_bytes {
            return Err(format!("response exceeds {max_bytes} byte limit"));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Sanitize a `reqwest::Error` so no URL, path, query, or credential leaks.
#[must_use]
pub fn transport_text(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "request timed out".into()
    } else if e.is_connect() {
        "could not connect".into()
    } else if e.is_redirect() {
        "redirect refused".into()
    } else if e.is_decode() || e.is_body() {
        "could not read response body".into()
    } else {
        "request failed".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_url_scheme_and_label_redaction() {
        let u = SafeUrl::parse(
            "https://user:SECRET@node.example:8443/v1/KEY?tok=2",
            "source",
        )
        .unwrap();
        assert_eq!(u.label(), "https://node.example:8443");
        assert!(!format!("{u:?}").contains("SECRET"));
        assert!(!format!("{u:?}").contains("KEY"));

        assert!(SafeUrl::parse("http://127.0.0.1:8332", "rpc").is_ok());
        assert!(SafeUrl::parse("http://localhost:8332", "rpc").is_ok());
        assert!(SafeUrl::parse("http://[::1]:8332", "rpc").is_ok());

        for bad in [
            "http://remote.example/SECRET",
            "http://10.0.0.1/SECRET",
            "ftp://node.example",
            "file:///etc/passwd",
            "https://node.example/#frag",
            "not-a-url-SECRET",
        ] {
            let e = SafeUrl::parse(bad, "test").unwrap_err().to_string();
            assert!(!e.contains("SECRET"), "{e}");
        }
    }

    #[test]
    fn calendar_allowlist_checks_host_port_scheme_and_private_ips() {
        for ok in [
            "https://alice.btc.calendar.opentimestamps.org",
            "https://bob.btc.calendar.opentimestamps.org/",
            "https://finney.calendar.eternitywall.com",
            "https://ots.btc.calendar.catallaxy.com",
        ] {
            assert!(calendar_uri_allowed(ok, &[]).is_ok(), "{ok}");
        }
        for bad in [
            "http://alice.btc.calendar.opentimestamps.org",
            "https://alice.btc.calendar.opentimestamps.org:8443",
            "https://alice.btc.calendar.opentimestamps.org/extra",
            "https://evilcalendar.opentimestamps.org",
            "https://.calendar.opentimestamps.org",
            "https://127.0.0.1",
            "http://127.0.0.1:8080",
            "https://169.254.169.254/latest",
            "https://10.0.0.1",
            "https://evil.example",
            "https://user@alice.btc.calendar.opentimestamps.org",
        ] {
            assert!(calendar_uri_allowed(bad, &[]).is_err(), "{bad}");
        }

        // Explicitly configured loopback calendar is allowed on exact match only.
        let cfg = vec![SafeUrl::parse("http://127.0.0.1:18080", "calendar").unwrap()];
        assert!(calendar_uri_allowed("http://127.0.0.1:18080", &cfg).is_ok());
        assert!(calendar_uri_allowed("http://127.0.0.1:18081", &cfg).is_err());
    }
}
