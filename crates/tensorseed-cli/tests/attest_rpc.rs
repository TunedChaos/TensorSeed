// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! End to end tests of `tensorseed check-attestation --rpc`, against a mock
//! JSON-RPC node on the loopback interface. No test reaches the public
//! network. Claims are the frozen 0.3.2 snapshot (throwaway keys only); the
//! on-chain answers are the independent golden vectors.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use sha3::Digest as _;
use tensorseed_app::claim_check::parse_claim;
use tensorseed_app::signing::ServedClaim;
use tensorseed_attest::eas;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const FROZEN_CLAIMS: &str = "../tensorseed-verify/tests/fixtures/vectors/claims-0.3.2.json";
const GOLDEN: &str = "../tensorseed-attest/tests/fixtures/eas-golden.json";
// Well-known development account 0: a public test key.
const DEV_EVM_KEY: &str = "ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const UID: &str = "0x00000000000000000000000000000000000000000000000000000000deadbeef";
const BASE_EAS: &str = "0x4200000000000000000000000000000000000021";
const SECRET: &str = "S3CR3TK3Y";

fn here(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(p)
}

fn evergreen() -> ServedClaim {
    let v: Value = serde_json::from_slice(&std::fs::read(here(FROZEN_CLAIMS)).unwrap()).unwrap();
    let doc = v["claims"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "evm-wallet-unsigned")
        .unwrap()["document"]
        .as_str()
        .unwrap()
        .to_string();
    let mut c = parse_claim(doc.as_bytes()).unwrap();
    let sk = k256::ecdsa::SigningKey::from_slice(&hex::decode(DEV_EVM_KEY).unwrap()).unwrap();
    let msg = c.message();
    let mut p = format!("\x19Ethereum Signed Message:\n{}", msg.len()).into_bytes();
    p.extend_from_slice(msg.as_bytes());
    let h: [u8; 32] = sha3::Keccak256::digest(&p).into();
    let (sig, rid) = sk.sign_prehash_recoverable(&h);
    let mut b = sig.to_bytes().to_vec();
    b.push(27 + rid.to_byte());
    c.attach_signature(&format!("0x{}", hex::encode(b)))
        .unwrap();
    c
}

fn run(home: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tensorseed"));
    // An empty environment: no configuration, no keys, no proxy variables.
    c.args(args)
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("cfg"))
        .env("XDG_DATA_HOME", home.join("data"));
    // Windows needs `SystemRoot` (and `windir`) to start Winsock. Without
    // them every socket call fails, so the client reports "could not
    // connect" even to a listener on 127.0.0.1. Keep them, and point the
    // per-user folders at the empty home.
    #[cfg(windows)]
    {
        for k in ["SystemRoot", "windir"] {
            if let Some(v) = std::env::var_os(k) {
                c.env(k, v);
            }
        }
        c.env("USERPROFILE", home)
            .env("APPDATA", home.join("cfg"))
            .env("LOCALAPPDATA", home.join("data"));
    }
    c.output().unwrap()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}
fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn golden_return(key: &str) -> Vec<u8> {
    let g: Value = serde_json::from_slice(&std::fs::read(here(GOLDEN)).unwrap()).unwrap();
    let h = g["cases"][0][key].as_str().unwrap();
    hex::decode(h.strip_prefix("0x").unwrap()).unwrap()
}

/// Overwrite the low bytes of word `i` of the returned record.
fn set_word(mut ret: Vec<u8>, i: usize, v: u64) -> Vec<u8> {
    let at = 32 + i * 32 + 24;
    ret[at..at + 8].copy_from_slice(&v.to_be_bytes());
    ret
}

#[derive(Clone)]
struct Node {
    chain_id: u64,
    block: u64,
    ts: u64,
    tags: bool,
    code: Vec<u8>,
    ret: Vec<u8>,
    receipt: Value,
    huge: bool,
    redirect: Option<String>,
    methods: Arc<Mutex<Vec<String>>>,
    /// The block parameter of every state read.
    state_at: Arc<Mutex<Vec<String>>>,
}

impl Node {
    fn good() -> Self {
        Self {
            chain_id: 8453,
            block: 100,
            // After the golden attestation's time (1796290000).
            ts: 1_796_290_100,
            tags: true,
            code: vec![0x60, 0x80, 0x60, 0x40],
            ret: golden_return("get_attestation_return"),
            receipt: Value::Null,
            huge: false,
            redirect: None,
            methods: Arc::default(),
            state_at: Arc::default(),
        }
    }
}

impl Respond for Node {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        if let Some(to) = &self.redirect {
            return ResponseTemplate::new(307).insert_header("location", to.as_str());
        }
        let v: Value = serde_json::from_slice(&req.body).unwrap();
        let method = v["method"].as_str().unwrap().to_string();
        self.methods.lock().unwrap().push(method.clone());
        if matches!(method.as_str(), "eth_getCode" | "eth_call") {
            self.state_at
                .lock()
                .unwrap()
                .push(v["params"][1].as_str().unwrap_or("?").to_string());
        }
        let hexs = |b: &[u8]| json!(format!("0x{}", hex::encode(b)));
        let result = match method.as_str() {
            "eth_chainId" => json!(format!("0x{:x}", self.chain_id)),
            "eth_getBlockByNumber" => {
                let tag = v["params"][0].as_str().unwrap();
                if !self.tags && tag != "latest" {
                    return ResponseTemplate::new(200).set_body_json(json!({
                        "jsonrpc": "2.0", "id": 1,
                        "error": {"code": -32602, "message": "unknown block tag"}
                    }));
                }
                json!({"number": format!("0x{:x}", self.block), "timestamp": format!("0x{:x}", self.ts)})
            }
            "eth_getCode" => hexs(&self.code),
            "eth_call" if self.huge => json!(format!("0x{}", "00".repeat(1_100_000))),
            "eth_call" => hexs(&self.ret),
            "eth_getTransactionReceipt" => self.receipt.clone(),
            _ => {
                return ResponseTemplate::new(200).set_body_json(json!({
                    "jsonrpc": "2.0", "id": 1,
                    "error": {"code": -32601, "message": "method not found"}
                }));
            }
        };
        ResponseTemplate::new(200)
            .set_body_json(json!({"jsonrpc": "2.0", "id": 1, "result": result}))
    }
}

async fn serve(n: &Node) -> MockServer {
    let s = MockServer::start().await;
    Mock::given(wiremock::matchers::method("POST"))
        .respond_with(n.clone())
        .mount(&s)
        .await;
    s
}

/// The URL as a user would write it, with a provider key in the path and
/// the query.
fn keyed(s: &MockServer) -> String {
    format!("{}/v3/{SECRET}?apikey={SECRET}", s.uri())
}

struct Env {
    dir: tempfile::TempDir,
    claim: PathBuf,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let claim = dir.path().join("claim.json");
    std::fs::write(&claim, serde_json::to_string_pretty(&evergreen()).unwrap()).unwrap();
    Env { dir, claim }
}

fn check(e: &Env, target: &str, extra: &[&str]) -> Output {
    let mut a = vec!["check-attestation", e.claim.to_str().unwrap(), "-t", target];
    a.extend_from_slice(extra);
    run(e.dir.path(), &a)
}

fn failed_names(v: &Value) -> Vec<String> {
    v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["status"] == "fail")
        .map(|c| c["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_found_attestation_passes_and_matches_the_saved_copy() {
    let node = Node::good();
    let srv = serve(&node).await;
    let e = env();
    let url = keyed(&srv);
    let o = check(&e, "eas:base", &["--rpc", &url, "--uid", UID, "--json"]);
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(rep["verdict"], "pass");
    assert_eq!(rep["read"]["chain_id"], 8453);
    assert_eq!(rep["read"]["contract"], BASE_EAS);
    assert_eq!(rep["read"]["block_tag"], "finalized");
    assert_eq!(rep["read"]["finalized"], true);
    assert_eq!(rep["read"]["endpoints"][0]["block"], 100);
    // State is read at the latest block (nodes do not keep older state).
    assert_eq!(node.state_at.lock().unwrap().clone(), ["latest", "latest"]);
    // The URL's key is in no output.
    assert!(!out(&o).contains(SECRET) && !err(&o).contains(SECRET));
    assert_eq!(rep["read"]["endpoints"][0]["endpoint"], srv.uri());
    // Only the read methods were used.
    let used = node.methods.lock().unwrap().clone();
    for m in &used {
        assert!(
            [
                "eth_chainId",
                "eth_getBlockByNumber",
                "eth_getCode",
                "eth_call"
            ]
            .contains(&m.as_str()),
            "{m}"
        );
    }
    // The same attestation saved to a file gives the same claim and
    // attestation checks.
    let copy = eas::decode_get_attestation(&node.ret, UID).unwrap();
    let f = e.dir.path().join("copy.json");
    std::fs::write(&f, copy).unwrap();
    let o2 = check(
        &e,
        "eas:base",
        &["--attestation", f.to_str().unwrap(), "--json"],
    );
    assert_eq!(code(&o2), 0, "{}{}", out(&o2), err(&o2));
    let saved: Value = serde_json::from_slice(&o2.stdout).unwrap();
    assert_eq!(saved["verdict"], rep["verdict"]);
    let status = |v: &Value, n: &str| {
        v["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == n)
            .map(|c| c["status"].clone())
    };
    for n in ["claim_sha256", "wallet_signature", "record", "uid"] {
        assert_eq!(status(&saved, n), status(&rep, n), "{n}");
    }
    assert!(saved.get("read").is_none());
    // The text report names where it was read.
    let t = check(&e, "eas:base", &["--rpc", &url, "--uid", UID]);
    assert_eq!(code(&t), 0);
    assert!(out(&t).contains("at finalized block 100"), "{}", out(&t));
    assert!(!out(&t).contains(SECRET));
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_revoked_and_changed_attestations_fail() {
    let e = env();
    let cases = [
        ("missing", golden_return("get_attestation_return_missing")),
        // revocationTime is word 4, expirationTime word 3.
        (
            "revoked",
            set_word(golden_return("get_attestation_return"), 4, 1_796_300_000),
        ),
        (
            "expiration",
            set_word(golden_return("get_attestation_return"), 3, 1_796_300_000),
        ),
    ];
    for (name, ret) in cases {
        let mut n = Node::good();
        n.ret = ret;
        let srv = serve(&n).await;
        let o = check(
            &e,
            "eas:base",
            &["--rpc", &srv.uri(), "--uid", UID, "--json"],
        );
        assert_eq!(code(&o), 1, "{name}: {}{}", out(&o), err(&o));
        let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!(rep["verdict"], "fail", "{name}");
        assert!(!failed_names(&rep).is_empty(), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn chain_level_problems_are_exit_two_and_never_show_the_key() {
    let e = env();
    // Wrong chain.
    let mut n = Node::good();
    n.chain_id = 1;
    let srv = serve(&n).await;
    let url = keyed(&srv);
    let o = check(&e, "eas:base", &["--rpc", &url, "--uid", UID]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    assert!(err(&o).contains("wrong chain"), "{}", err(&o));
    assert!(!err(&o).contains(SECRET) && !out(&o).contains(SECRET));
    // A node that refuses `finalized`.
    let mut n = Node::good();
    n.tags = false;
    let srv = serve(&n).await;
    let url = keyed(&srv);
    let o = check(&e, "eas:base", &["--rpc", &url, "--uid", UID]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("--rpc-block latest"), "{}", err(&o));
    assert!(!err(&o).contains(SECRET));
    // ...and `latest` works, labeled as not final.
    let o = check(
        &e,
        "eas:base",
        &[
            "--rpc",
            &url,
            "--uid",
            UID,
            "--rpc-block",
            "latest",
            "--json",
        ],
    );
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(rep["read"]["finalized"], false);
    let warn = rep["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "chain_block")
        .unwrap();
    assert_eq!(warn["status"], "warn");
    // Nothing listening.
    let o = check(
        &e,
        "eas:base",
        &[
            "--rpc",
            &format!("http://127.0.0.1:1/{SECRET}"),
            "--uid",
            UID,
        ],
    );
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("could not connect"), "{}", err(&o));
    assert!(!err(&o).contains(SECRET));
    // http to a remote host, a non-url, a wrong scheme.
    for bad in [
        format!("http://node.example/{SECRET}"),
        format!("ws://127.0.0.1/{SECRET}"),
        SECRET.to_string(),
    ] {
        let o = check(&e, "eas:base", &["--rpc", &bad, "--uid", UID]);
        assert_eq!(code(&o), 2, "{bad}");
        assert!(
            !err(&o).contains(SECRET) && !out(&o).contains(SECRET),
            "{bad}"
        );
    }
    // The json target has no chain.
    let o = check(&e, "json", &["--rpc", &srv.uri(), "--uid", UID]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("no chain"), "{}", err(&o));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_contract_or_a_different_pinned_contract_fails() {
    let e = env();
    // No code at the address.
    let mut n = Node::good();
    n.code = vec![];
    let srv = serve(&n).await;
    let o = check(
        &e,
        "eas:base",
        &["--rpc", &srv.uri(), "--uid", UID, "--json"],
    );
    assert_eq!(code(&o), 1, "{}", err(&o));
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(failed_names(&rep).contains(&"contract_code".to_string()));
    // The attestation was not read from a contract that is not there.
    assert!(!n.methods.lock().unwrap().contains(&"eth_call".to_string()));
    // A pinned deployment whose code is something else.
    let mut n = Node::good();
    n.chain_id = 4663;
    let srv = serve(&n).await;
    let o = check(
        &e,
        "eas:robinhood-3p",
        &["--rpc", &srv.uri(), "--uid", UID, "--json"],
    );
    assert_eq!(code(&o), 1, "{}{}", out(&o), err(&o));
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    let c = rep["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "contract_code")
        .unwrap();
    assert_eq!(c["status"], "fail");
    assert!(c["detail"].as_str().unwrap().contains("not the pinned"));
    assert_eq!(rep["read"]["chain_id"], 4663);
    assert!(!n.methods.lock().unwrap().contains(&"eth_call".to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn endpoints_must_agree_and_agreement_is_reported() {
    let e = env();
    let a = serve(&Node::good()).await;
    let b = serve(&Node::good()).await;
    let o = check(
        &e,
        "eas:base",
        &["--rpc", &a.uri(), "--rpc", &b.uri(), "--uid", UID, "--json"],
    );
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(rep["read"]["endpoints"].as_array().unwrap().len(), 2);
    let nodes = rep["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "nodes")
        .unwrap()
        .clone();
    assert_eq!(nodes["status"], "pass");
    // One endpoint is allowed, with a one line warning.
    let one = check(&e, "eas:base", &["--rpc", &a.uri(), "--uid", UID, "--json"]);
    let rep: Value = serde_json::from_slice(&one.stdout).unwrap();
    let nodes = rep["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "nodes")
        .unwrap()
        .clone();
    assert_eq!(nodes["status"], "warn");
    // Two nodes that disagree: nothing is trusted, exit 2, hosts named.
    let mut other = Node::good();
    other.ret = golden_return("get_attestation_return_missing");
    let c = serve(&other).await;
    let o = check(
        &e,
        "eas:base",
        &["--rpc", &keyed(&a), "--rpc", &keyed(&c), "--uid", UID],
    );
    assert_eq!(code(&o), 2, "{}{}", out(&o), err(&o));
    assert!(
        err(&o).contains("disagree about the attestation"),
        "{}",
        err(&o)
    );
    assert!(err(&o).contains(&c.uri()), "{}", err(&o));
    assert!(!err(&o).contains(SECRET));
    // A node that is behind: the finality line is the older block.
    let mut behind = Node::good();
    behind.block = 90;
    let d = serve(&behind).await;
    let o = check(
        &e,
        "eas:base",
        &["--rpc", &a.uri(), "--rpc", &d.uri(), "--uid", UID, "--json"],
    );
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(rep["read"]["endpoints"][0]["block"], 100);
    assert_eq!(rep["read"]["endpoints"][1]["block"], 90);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_oversized_answer_and_a_redirect_to_another_host_are_refused() {
    let e = env();
    let mut n = Node::good();
    n.huge = true;
    let srv = serve(&n).await;
    let o = check(&e, "eas:base", &["--rpc", &srv.uri(), "--uid", UID]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    assert!(err(&o).contains("larger than"), "{}", err(&o));
    // A node that redirects elsewhere: the other host is never contacted.
    let target = serve(&Node::good()).await;
    let mut r = Node::good();
    r.redirect = Some(format!("{}/steal?{SECRET}", target.uri()));
    let srv = serve(&r).await;
    // Different port counts as a different origin, though the host is the same.
    let o = check(&e, "eas:base", &["--rpc", &keyed(&srv), "--uid", UID]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    assert!(err(&o).contains("redirect"), "{}", err(&o));
    assert!(!err(&o).contains(SECRET));
    assert!(target.received_requests().await.unwrap().is_empty());
}

fn attested_receipt(block: &str) -> Value {
    let pad = |a: &str| format!("0x{:0>64}", a.trim_start_matches("0x"));
    json!({
        "status": "0x1",
        "blockNumber": block,
        "logs": [{
            "address": BASE_EAS,
            "topics": [
                eas::ATTESTED_TOPIC,
                pad(&"00".repeat(20)),
                pad("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266"),
                eas::SCHEMA_UID
            ],
            "data": UID,
        }],
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transaction_hash_gives_the_uid_and_must_be_final() {
    let e = env();
    let tx = format!("0x{}", "ab".repeat(32));
    let mut n = Node::good();
    n.receipt = attested_receipt("0x10");
    let srv = serve(&n).await;
    let o = check(
        &e,
        "eas:base",
        &["--rpc", &srv.uri(), "--tx", &tx, "--json"],
    );
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    // Mined after the finalized block (100): not final yet.
    n.receipt = attested_receipt("0x200");
    let srv = serve(&n).await;
    let o = check(&e, "eas:base", &["--rpc", &srv.uri(), "--tx", &tx]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("not that final yet"), "{}", err(&o));
    // Not mined: no receipt.
    n.receipt = Value::Null;
    let srv = serve(&n).await;
    let o = check(&e, "eas:base", &["--rpc", &srv.uri(), "--tx", &tx]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("no receipt"), "{}", err(&o));
    // A malformed hash.
    let o = check(&e, "eas:base", &["--rpc", &srv.uri(), "--tx", "0x1234"]);
    assert_eq!(code(&o), 2);
}

#[test]
fn the_flags_go_together_and_the_offline_path_stays_offline() {
    let e = env();
    // --rpc needs --uid or --tx; --uid needs --rpc; both ids conflict;
    // --rpc and --attestation are alternatives.
    let local = "http://127.0.0.1:1";
    for args in [
        vec!["--rpc", local],
        vec!["--uid", UID],
        vec!["--rpc", local, "--uid", UID, "--tx", "0x00"],
        vec!["--rpc", local, "--uid", UID, "--attestation", "x.json"],
        vec!["--rpc-block", "latest"],
    ] {
        let o = check(&e, "eas:base", &args);
        assert_eq!(code(&o), 2, "{args:?}: {}", err(&o));
    }
    // Without --rpc nothing is read from a node: a saved copy checks with
    // no endpoint anywhere, and the output has no read section.
    let copy = eas::decode_get_attestation(&golden_return("get_attestation_return"), UID).unwrap();
    let f = e.dir.path().join("copy.json");
    std::fs::write(&f, copy).unwrap();
    let o = check(&e, "eas:base", &["--attestation", f.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    assert!(!out(&o).contains("read       chain"));
    // A URL is still refused where a file is expected.
    let o = check(
        &e,
        "eas:base",
        &["--attestation", "https://example.com/a.json"],
    );
    assert_ne!(code(&o), 0);
    assert!(
        err(&o).contains("offline unless you pass --rpc"),
        "{}",
        err(&o)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_attestation_that_is_not_final_yet_is_exit_two_unless_latest_is_asked() {
    let e = env();
    // The finalized block is older than the attestation (time 1796290000).
    let mut n = Node::good();
    n.ts = 1_796_289_000;
    let srv = serve(&n).await;
    let o = check(&e, "eas:base", &["--rpc", &srv.uri(), "--uid", UID]);
    assert_eq!(code(&o), 2, "{}{}", out(&o), err(&o));
    assert!(err(&o).contains("not final yet"), "{}", err(&o));
    // The same time as the finalized block is not before it.
    n.ts = 1_796_290_000;
    let srv = serve(&n).await;
    let o = check(&e, "eas:base", &["--rpc", &srv.uri(), "--uid", UID]);
    assert_eq!(code(&o), 2);
    // `latest` reads it, and says it is not final.
    let o = check(
        &e,
        "eas:base",
        &[
            "--rpc",
            &srv.uri(),
            "--uid",
            UID,
            "--rpc-block",
            "latest",
            "--json",
        ],
    );
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(rep["read"]["finalized"], false);
    // A missing attestation is exit 1 with a hint, not exit 2.
    let mut m = Node::good();
    m.ret = golden_return("get_attestation_return_missing");
    let srv = serve(&m).await;
    let o = check(
        &e,
        "eas:base",
        &["--rpc", &srv.uri(), "--uid", UID, "--json"],
    );
    assert_eq!(code(&o), 1);
    assert!(out(&o).contains("may not be final yet"), "{}", out(&o));
}
