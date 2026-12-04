// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! `check-claim --check-models`: read the endpoint's model list and compare
//! it with the claim's `served_model_id`. The comparison is pure and lives
//! in [`tensorseed_app::claim_check::compare_models`]; this module fetches.
//!
//! A claim is attacker-controlled input and a marketplace may run this on
//! a server, so the fetch cannot be pointed at the machine's own network:
//!
//! - A host that is an address literal, or that resolves (checked at
//!   connect time, for every address, so a DNS answer that changes between
//!   a check and a connect is still caught) to a loopback, private,
//!   link-local, shared, documentation, multicast, or otherwise non-public
//!   address is refused.
//! - No redirect leaves the origin, and there are at most 3.
//! - No proxy is used (a proxy would resolve the name where this code
//!   cannot see it); use `--models-file` behind one.
//! - 10 second timeout, 1 MiB cap, no cookies.
//! - The endpoint's key (`--api-key-env`) goes only to the claim's own
//!   origin, only over https, and is never printed.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::dns::{Name, Resolve, Resolving};
use reqwest::{Url, redirect};

/// Largest model list read.
pub const MAX_BYTES: usize = 1024 * 1024;

/// How strict the fetch is. Production uses [`Policy::strict`]; only the
/// unit tests relax it, so they can talk to a mock server on loopback.
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    /// Allow non-public addresses (tests only).
    pub allow_non_public: bool,
    /// Whole-request timeout.
    pub timeout: Duration,
}

impl Policy {
    /// The policy of the command.
    #[must_use]
    pub const fn strict() -> Self {
        Self {
            allow_non_public: false,
            timeout: Duration::from_secs(10),
        }
    }
}

fn v4_public(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_unspecified()
        || a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_broadcast()
        || a.is_multicast()
        || o[0] == 0
        // 100.64.0.0/10 shared address space
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
        // 192.0.0.0/24 protocol assignments, 192.0.2.0/24, 198.51.100.0/24,
        // 203.0.113.0/24 documentation
        || (o[0] == 192 && o[1] == 0 && (o[2] == 0 || o[2] == 2))
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
        // 198.18.0.0/15 benchmarking
        || (o[0] == 198 && (o[1] & 0xfe) == 18)
        // 240.0.0.0/4 reserved
        || o[0] >= 240)
}

fn v6_public(a: Ipv6Addr) -> bool {
    let s = a.segments();
    // An IPv4 address carried inside an IPv6 one is judged as IPv4:
    // ::ffff:a.b.c.d (mapped), ::a.b.c.d (compatible), 64:ff9b::/96 (NAT64),
    // and 2002::/16 (6to4).
    if let Some(v4) = a.to_ipv4_mapped() {
        return v4_public(v4);
    }
    let embedded = |hi: u16, lo: u16| {
        let (h, l) = (hi.to_be_bytes(), lo.to_be_bytes());
        Ipv4Addr::new(h[0], h[1], l[0], l[1])
    };
    if s[..6] == [0, 0, 0, 0, 0, 0] {
        return false; // unspecified, loopback, and compatible addresses
    }
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return v4_public(embedded(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return v4_public(embedded(s[1], s[2]));
    }
    !(a.is_unspecified()
        || a.is_loopback()
        || a.is_multicast()
        // fc00::/7 unique local, fe80::/10 link-local, fec0::/10 site-local
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
        || (s[0] & 0xffc0) == 0xfec0
        // 2001:db8::/32 documentation, 2001::/32 Teredo
        || (s[0] == 0x2001 && (s[1] == 0x0db8 || s[1] == 0))
        // 100::/64 discard-only
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0]))
}

/// True for an address a public endpoint may have.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => v4_public(a),
        IpAddr::V6(a) => v6_public(a),
    }
}

/// Resolves with the system resolver and refuses any answer that holds a
/// non-public address.
struct PublicOnly {
    refused: Arc<AtomicBool>,
}

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let refused = self.refused.clone();
        Box::pin(async move {
            let host = name.as_str().to_string();
            let addrs: Vec<SocketAddr> =
                tokio::task::spawn_blocking(move || (host.as_str(), 0).to_socket_addrs())
                    .await??
                    .collect();
            if addrs.is_empty() || addrs.iter().any(|a| !is_public(a.ip())) {
                refused.store(true, Ordering::SeqCst);
                return Err("the host resolves to a non-public address".into());
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// The URL of the model list for a claim's `public_base_url`.
///
/// # Errors
///
/// Fails for a value that is not an http(s) URL, or has credentials, a
/// query, or a fragment.
pub fn models_url(public_base_url: &str) -> Result<Url, String> {
    let base = public_base_url.trim().trim_end_matches('/');
    let url = Url::parse(&format!("{base}/models"))
        .map_err(|_| "public_base_url is not a URL".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("public_base_url is not an http or https URL".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("public_base_url holds credentials".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("public_base_url has a query or fragment".into());
    }
    Ok(url)
}

/// Fetch the model list. The error is a one line reason for an
/// `inconclusive` result; it never holds a key.
///
/// # Errors
///
/// A refused or unreachable host, a non-success status, a refused redirect,
/// a timeout, or an answer over [`MAX_BYTES`].
pub async fn fetch_models(
    url: &Url,
    key: Option<&str>,
    policy: &Policy,
) -> Result<Vec<u8>, String> {
    let refused_msg = "refused: the endpoint is a loopback, private, or other non-public address";
    if !policy.allow_non_public {
        let literal = url.host_str().and_then(|h| {
            h.trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<IpAddr>()
                .ok()
        });
        if literal.is_some_and(|ip| !is_public(ip)) {
            return Err(refused_msg.into());
        }
    }
    if key.is_some() && url.scheme() != "https" {
        return Err("refused: an API key is never sent over http".into());
    }
    let refused = Arc::new(AtomicBool::new(false));
    let mut b = reqwest::Client::builder()
        .timeout(policy.timeout)
        .no_proxy()
        .user_agent(concat!("tensorseed/", env!("CARGO_PKG_VERSION")))
        .redirect(redirect::Policy::custom(|a| {
            let same = a
                .previous()
                .first()
                .is_some_and(|f| f.origin() == a.url().origin());
            if same && a.previous().len() <= 3 {
                a.follow()
            } else {
                a.stop()
            }
        }));
    if !policy.allow_non_public {
        b = b.dns_resolver(Arc::new(PublicOnly {
            refused: refused.clone(),
        }));
    }
    let http = b
        .build()
        .map_err(|_| "could not start the HTTP client".to_string())?;
    let mut req = http.get(url.clone()).header("accept", "application/json");
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    let mut r = req.send().await.map_err(|e| {
        if refused.load(Ordering::SeqCst) {
            refused_msg.to_string()
        } else if e.is_timeout() {
            "the endpoint timed out".into()
        } else if e.is_connect() {
            "could not connect to the endpoint".into()
        } else {
            "the request to the endpoint failed".into()
        }
    })?;
    let status = r.status();
    if status.is_redirection() {
        return Err(
            "the endpoint redirected the model list elsewhere; a redirect to another origin is refused"
                .into(),
        );
    }
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(format!(
            "HTTP {}: the endpoint wants a key for its model list; pass --api-key-env",
            status.as_u16()
        ));
    }
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let mut buf = Vec::new();
    while let Some(c) = r
        .chunk()
        .await
        .map_err(|_| "the answer could not be read".to_string())?
    {
        if buf.len() + c.len() > MAX_BYTES {
            return Err(format!("the model list is larger than {MAX_BYTES} bytes"));
        }
        buf.extend_from_slice(&c);
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn only_public_addresses_pass() {
        for ok in [
            "8.8.8.8",
            "93.184.216.34",
            "172.32.0.1",
            "100.63.0.1",
            "2606:4700:4700::1111",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "2002:808:808::1",
        ] {
            assert!(is_public(ip(ok)), "{ok}");
        }
        for bad in [
            "127.0.0.1",
            "127.1.2.3",
            "0.0.0.0",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "240.0.0.1",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::7f00:1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
            "2002:a00:1::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "2001:db8::1",
            "2001::1",
            "100::1",
        ] {
            assert!(!is_public(ip(bad)), "{bad}");
        }
    }

    #[test]
    fn the_models_url_is_the_base_plus_models() {
        let u = |s: &str| models_url(s).map(|u| u.to_string());
        assert_eq!(
            u("https://h.example/v1").unwrap(),
            "https://h.example/v1/models"
        );
        assert_eq!(
            u("https://h.example/v1/").unwrap(),
            "https://h.example/v1/models"
        );
        assert_eq!(u("http://h.example").unwrap(), "http://h.example/models");
        for bad in [
            "ftp://h.example",
            "https://u:p@h.example/v1",
            "https://h.example/v1?x=1",
            "https://h.example/v1#f",
            "nope",
        ] {
            assert!(u(bad).is_err(), "{bad}");
        }
    }

    fn relaxed() -> Policy {
        Policy {
            allow_non_public: true,
            timeout: Duration::from_millis(600),
        }
    }

    async fn url_of(s: &MockServer) -> Url {
        models_url(&format!("{}/v1", s.uri())).unwrap()
    }

    #[tokio::test]
    async fn a_key_is_never_sent_over_http() {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("authorization", "Bearer k3y"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":[{"id":"a"}]}"#))
            .mount(&s)
            .await;
        let body = fetch_models(&url_of(&s).await, None, &relaxed()).await;
        // Without the key the mock does not answer (404), which is a reason.
        assert_eq!(body.unwrap_err(), "HTTP 404");
        // The key is refused over http, even to a loopback mock, and the
        // mock saw no second request.
        assert_eq!(s.received_requests().await.unwrap().len(), 1);
        let e = fetch_models(&url_of(&s).await, Some("k3y"), &relaxed())
            .await
            .unwrap_err();
        assert!(
            e.contains("never sent over http") && !e.contains("k3y"),
            "{e}"
        );
    }

    #[tokio::test]
    async fn bad_answers_are_reasons_not_panics() {
        let s = MockServer::start().await;
        let u = url_of(&s).await;
        for (status, want) in [
            (401, "wants a key"),
            (403, "wants a key"),
            (500, "HTTP 500"),
        ] {
            s.reset().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(status))
                .mount(&s)
                .await;
            let e = fetch_models(&u, None, &relaxed()).await.unwrap_err();
            assert!(e.contains(want), "{status}: {e}");
        }
        // Slow.
        s.reset().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(3)))
            .mount(&s)
            .await;
        let e = fetch_models(&u, None, &relaxed()).await.unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        // Oversized.
        s.reset().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_BYTES + 1]))
            .mount(&s)
            .await;
        let e = fetch_models(&u, None, &relaxed()).await.unwrap_err();
        assert!(e.contains("larger than"), "{e}");
        // A redirect to another origin (another port) is refused, and the
        // target is never contacted.
        let other = MockServer::start().await;
        s.reset().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("{}/v1/models", other.uri()).as_str()),
            )
            .mount(&s)
            .await;
        let e = fetch_models(&u, None, &relaxed()).await.unwrap_err();
        assert!(e.contains("redirect"), "{e}");
        assert!(other.received_requests().await.unwrap().is_empty());
        // A redirect inside the origin is followed.
        s.reset().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "/v1/models2"))
            .mount(&s)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/models2"))
            .respond_with(ResponseTemplate::new(200).set_body_string("[\"a\"]"))
            .mount(&s)
            .await;
        assert_eq!(
            fetch_models(&u, None, &relaxed()).await.unwrap(),
            b"[\"a\"]"
        );
    }

    #[tokio::test]
    async fn the_strict_policy_refuses_loopback_by_address_and_by_name() {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("[]"))
            .mount(&s)
            .await;
        let port = s.address().port();
        // By literal address.
        for host in [
            format!("http://127.0.0.1:{port}"),
            format!("http://[::1]:{port}"),
            format!("http://10.1.2.3:{port}"),
            format!("http://169.254.169.254:{port}"),
        ] {
            let u = models_url(&host).unwrap();
            let e = fetch_models(&u, None, &Policy::strict()).await.unwrap_err();
            assert!(e.contains("non-public"), "{host}: {e}");
        }
        // By name: localhost resolves to loopback and the resolver refuses
        // at connect time.
        let u = models_url(&format!("http://localhost:{port}")).unwrap();
        let e = fetch_models(&u, None, &Policy::strict()).await.unwrap_err();
        assert!(e.contains("non-public"), "{e}");
        assert!(s.received_requests().await.unwrap().is_empty());
    }
}
