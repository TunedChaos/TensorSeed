// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! Wiremock integration tests for the OpenTimestamps HTTP clients (section 11.3).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::Digest as _;
use tensorseed_catalog::ots::{
    Attestation, BITCOIN_TAG, BitcoinRpcClient, BlockHeader, CalendarClient, DetachedProof,
    HeaderClient, OtsResult, PENDING_TAG, SafeUrl, VerifyOptions, required_heights, verify_proof,
};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

fn ots_fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tensorseed-verify/tests/fixtures/ots")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn fixture_headers() -> BTreeMap<u32, BlockHeader> {
    serde_json::from_slice(&ots_fixture("headers.json")).unwrap()
}

async fn mount_esplora(headers: &BTreeMap<u32, BlockHeader>) -> MockServer {
    let server = MockServer::start().await;
    for (h, hdr) in headers {
        let hash_hex = hdr.hash_hex();
        let hdr_hex = hex::encode(hdr.as_bytes());
        Mock::given(method("GET"))
            .and(path(format!("/api/block-height/{h}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(hash_hex.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/block/{hash_hex}/header")))
            .respond_with(ResponseTemplate::new(200).set_body_string(hdr_hex))
            .mount(&server)
            .await;
    }
    server
}

fn varuint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

fn varbytes(b: &[u8]) -> Vec<u8> {
    let mut v = varuint(b.len() as u64);
    v.extend_from_slice(b);
    v
}

fn pending_subtree(uri: &str) -> Vec<u8> {
    let mut v = vec![0x00];
    v.extend(PENDING_TAG);
    v.extend(varbytes(&varbytes(uri.as_bytes())));
    v
}

fn bitcoin_subtree(height: u32) -> Vec<u8> {
    let mut v = vec![0x00];
    v.extend(BITCOIN_TAG);
    v.extend(varbytes(&varuint(u64::from(height))));
    v
}

#[tokio::test]
async fn two_agreeing_esplora_sources_verify_complete() {
    let headers = fixture_headers();
    let s1 = mount_esplora(&headers).await;
    let s2 = mount_esplora(&headers).await;

    let urls = vec![
        SafeUrl::parse(&format!("{}/api", s1.uri()), "source").unwrap(),
        SafeUrl::parse(&format!("{}/api", s2.uri()), "source").unwrap(),
    ];
    let client = HeaderClient::new(urls, Duration::from_secs(5)).unwrap();

    let digest: [u8; 32] = sha2::Sha256::digest(ots_fixture("block100000-tx1.bin")).into();
    let proof = DetachedProof::parse(&ots_fixture("block100000-tx1.bin.ots")).unwrap();
    let heights = required_heights(&proof, 6);
    let fetched = client.fetch_heights(&heights, 14).await;

    let rep = verify_proof(&digest, &proof, &fetched, &VerifyOptions::default());
    assert_eq!(rep.result, OtsResult::Complete, "{rep:?}");
    assert_eq!(rep.bitcoin.as_ref().unwrap().height, 100_000);
    assert_eq!(rep.bitcoin.as_ref().unwrap().depth, 6);
}

#[tokio::test]
async fn disagreeing_and_redirecting_and_oversized_sources_are_handled() {
    let headers = fixture_headers();
    let s1 = mount_esplora(&headers).await;

    // Source 2 lies by serving block 978000's header at height 100000.
    let mut lying = headers.clone();
    lying.insert(100_000, headers[&978_000]);
    let s2_lie = mount_esplora(&lying).await;

    let digest: [u8; 32] = sha2::Sha256::digest(ots_fixture("block100000-tx1.bin")).into();
    let proof = DetachedProof::parse(&ots_fixture("block100000-tx1.bin.ots")).unwrap();
    let heights = required_heights(&proof, 6);

    let client_lie = HeaderClient::new(
        vec![
            SafeUrl::parse(&format!("{}/api", s1.uri()), "source").unwrap(),
            SafeUrl::parse(&format!("{}/api", s2_lie.uri()), "source").unwrap(),
        ],
        Duration::from_secs(5),
    )
    .unwrap();
    let rep = verify_proof(
        &digest,
        &proof,
        &client_lie.fetch_heights(&heights, 14).await,
        &VerifyOptions::default(),
    );
    assert_eq!(rep.result, OtsResult::Failed);

    // Source 2 redirects (302) -> refused, counted as unreachable -> inconclusive.
    let s_redir = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", s1.uri()))
        .mount(&s_redir)
        .await;
    let client_redir = HeaderClient::new(
        vec![
            SafeUrl::parse(&format!("{}/api", s1.uri()), "source").unwrap(),
            SafeUrl::parse(&format!("{}/api", s_redir.uri()), "source").unwrap(),
        ],
        Duration::from_secs(5),
    )
    .unwrap();
    let fetched = client_redir.fetch_heights(&heights, 14).await;
    assert!(fetched[1].headers.is_empty());
    let rep = verify_proof(&digest, &proof, &fetched, &VerifyOptions::default());
    assert_eq!(rep.result, OtsResult::Inconclusive);

    // Oversized hash body (> 256 B) and non-hex body are refused cleanly.
    let s_bad = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/block-height/100000"))
        .respond_with(ResponseTemplate::new(200).set_body_string("a".repeat(300)))
        .mount(&s_bad)
        .await;
    let client_bad = HeaderClient::new(
        vec![SafeUrl::parse(&format!("{}/api", s_bad.uri()), "source").unwrap()],
        Duration::from_secs(5),
    )
    .unwrap();
    let fetched = client_bad.fetch_heights(&[100_000], 14).await;
    assert!(fetched[0].headers.is_empty());
    assert!(fetched[0].error.is_some());
}

#[derive(Clone)]
struct MockBitcoinRpc {
    headers: BTreeMap<u32, BlockHeader>,
    max_height: u32,
}

impl Respond for MockBitcoinRpc {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let v: Value = serde_json::from_slice(&req.body).unwrap();
        match v["method"].as_str().unwrap() {
            "getblockhash" => {
                let h = v["params"][0].as_u64().unwrap() as u32;
                if h > self.max_height {
                    return ResponseTemplate::new(500).set_body_json(json!({
                        "result": null,
                        "error": { "code": -8, "message": "Block height out of range" },
                        "id": v["id"]
                    }));
                }
                let hash = self.headers[&h].hash_hex();
                ResponseTemplate::new(200).set_body_json(json!({
                    "result": hash, "error": null, "id": v["id"]
                }))
            }
            "getblockheader" => {
                let hash = v["params"][0].as_str().unwrap();
                let hdr = self
                    .headers
                    .values()
                    .find(|x| x.hash_hex() == hash)
                    .unwrap();
                ResponseTemplate::new(200).set_body_json(json!({
                    "result": hex::encode(hdr.as_bytes()), "error": null, "id": v["id"]
                }))
            }
            _ => ResponseTemplate::new(404),
        }
    }
}

#[tokio::test]
async fn bitcoin_rpc_client_fetches_headers_with_auth_and_handles_out_of_range() {
    let headers = fixture_headers();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(header("authorization", "Basic cnBjOnNlY3JldA=="))
        .respond_with(MockBitcoinRpc {
            headers: headers.clone(),
            max_height: 100_005,
        })
        .mount(&server)
        .await;

    let authed_url = server.uri().replace("http://", "http://rpc:secret@");
    let ep = SafeUrl::parse(&authed_url, "bitcoin-rpc").unwrap();
    assert!(!ep.label().contains("secret"));

    let rpc = BitcoinRpcClient::new(ep, Duration::from_secs(5)).unwrap();
    let digest: [u8; 32] = sha2::Sha256::digest(ots_fixture("block100000-tx1.bin")).into();
    let proof = DetachedProof::parse(&ots_fixture("block100000-tx1.bin.ots")).unwrap();
    let fetched = rpc.fetch_heights(&required_heights(&proof, 6)).await;
    assert!(!fetched.label.contains("secret"));

    let opts = VerifyOptions {
        min_sources: 1,
        ..VerifyOptions::default()
    };
    let rep = verify_proof(&digest, &proof, &[fetched], &opts);
    assert_eq!(rep.result, OtsResult::Complete, "{rep:?}");

    // Out of range (-8) -> shallow depth -> inconclusive.
    let shallow_srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(MockBitcoinRpc {
            headers,
            max_height: 100_003,
        })
        .mount(&shallow_srv)
        .await;
    let ep2 = SafeUrl::parse(&shallow_srv.uri(), "bitcoin-rpc").unwrap();
    let rpc2 = BitcoinRpcClient::new(ep2, Duration::from_secs(5)).unwrap();
    let fetched2 = rpc2.fetch_heights(&required_heights(&proof, 6)).await;
    let rep2 = verify_proof(&digest, &proof, &[fetched2], &opts);
    assert_eq!(rep2.result, OtsResult::Inconclusive);
}

#[tokio::test]
async fn calendar_client_submit_upgrade_and_allowlist_enforcement() {
    let server = MockServer::start().await;
    let cal_url = SafeUrl::parse(&server.uri(), "calendar").unwrap();
    let commitment = [0xab_u8; 32];
    let commit_hex = hex::encode(commitment);

    // Submit returns a valid pending subtree pointing back to this calendar.
    Mock::given(method("POST"))
        .and(path("/digest"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(pending_subtree(&server.uri())))
        .mount(&server)
        .await;
    let client = CalendarClient::new(vec![cal_url.clone()], Duration::from_secs(5)).unwrap();
    let ts = client.submit(&cal_url, &commitment).await.unwrap();
    assert_eq!(ts.leaves().len(), 1);
    assert!(matches!(
        ts.leaves()[0].attestation,
        Attestation::Pending { .. }
    ));

    // Poisoned pending URI (metadata IP) from a rogue calendar is refused.
    let rogue = MockServer::start().await;
    let rogue_url = SafeUrl::parse(&rogue.uri(), "calendar").unwrap();
    Mock::given(method("POST"))
        .and(path("/digest"))
        .respond_with(
            ResponseTemplate::new(200).set_body_bytes(pending_subtree("http://169.254.169.254")),
        )
        .mount(&rogue)
        .await;
    assert!(client.submit(&rogue_url, &commitment).await.is_err());

    // Redirect on submit is refused.
    let redir = MockServer::start().await;
    let redir_url = SafeUrl::parse(&redir.uri(), "calendar").unwrap();
    Mock::given(method("POST"))
        .and(path("/digest"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", server.uri()))
        .mount(&redir)
        .await;
    assert!(client.submit(&redir_url, &commitment).await.is_err());

    // Upgrade 404 -> Ok(None).
    Mock::given(method("GET"))
        .and(path(format!("/timestamp/{commit_hex}")))
        .respond_with(ResponseTemplate::new(404))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    assert_eq!(
        client.upgrade(&server.uri(), &commitment).await.unwrap(),
        None
    );

    // Upgrade 200 with Bitcoin attestation -> Ok(Some(ts)).
    Mock::given(method("GET"))
        .and(path(format!("/timestamp/{commit_hex}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bitcoin_subtree(978_000)))
        .mount(&server)
        .await;
    let upgraded = client
        .upgrade(&server.uri(), &commitment)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        upgraded.leaves()[0].attestation,
        Attestation::Bitcoin { height: 978_000 }
    ));

    // Unlisted host MUST NOT be contacted (expect 0 requests).
    let unlisted = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&unlisted)
        .await;
    assert!(client.upgrade(&unlisted.uri(), &commitment).await.is_err());
}
