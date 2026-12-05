// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! End to end tests of `attest-serving` and `check-attestation` for the
//! `sas` targets. Plans are compared with the independent golden vectors;
//! saved copies are the accounts the deployed program wrote
//! (`sas-fixtures.json`); `--rpc` runs against a mock Solana node on the
//! loopback interface. No test reaches the public network, and every key
//! is a throwaway test key derived from a published label.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signer as _, SigningKey};
use serde_json::{Value, json};
use sha2::Digest as _;
use tensorseed_app::claim_check::parse_claim;
use tensorseed_app::signing::ServedClaim;
use tensorseed_attest::sas;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const FROZEN_CLAIMS: &str = "../tensorseed-verify/tests/fixtures/vectors/claims-0.3.2.json";
const FIXTURES: &str = "../tensorseed-attest/tests/fixtures/sas-fixtures.json";
const GOLDEN: &str = "../tensorseed-attest/tests/fixtures/sas-golden.json";
const TX_VECTORS: &str = "../tensorseed-attest/tests/fixtures/sas-tx-vectors.json";
const SECRET: &str = "S3CR3TK3Y";

fn here(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(p)
}

fn read_json(p: &str) -> Value {
    serde_json::from_slice(&std::fs::read(here(p)).unwrap()).unwrap()
}

/// The `solana-evergreen` vector claim: the frozen evergreen claim moved to
/// the throwaway wallet "sas wallet 1" and signed by it.
fn claim() -> ServedClaim {
    let v = read_json(FROZEN_CLAIMS);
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
    let seed: [u8; 32] =
        sha2::Sha256::digest(b"tensorseed test vector, throwaway key: sas wallet 1").into();
    let sk = SigningKey::from_bytes(&seed);
    c.seller_wallet = Some(format!(
        "solana:{}",
        bs58::encode(sk.verifying_key().as_bytes()).into_string()
    ));
    c.sig = None;
    c.signed = false;
    c.seal().unwrap();
    let sig = sk.sign(c.message().as_bytes());
    c.attach_signature(&hex::encode(sig.to_bytes())).unwrap();
    c
}

fn run(home: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tensorseed"));
    c.args(args)
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("cfg"))
        .env("XDG_DATA_HOME", home.join("data"));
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

struct Env {
    dir: tempfile::TempDir,
    claim: PathBuf,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let claim_path = dir.path().join("claim.json");
    std::fs::write(&claim_path, serde_json::to_string_pretty(&claim()).unwrap()).unwrap();
    Env {
        dir,
        claim: claim_path,
    }
}

fn fixture(name: &str) -> Value {
    read_json(FIXTURES)["copies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == name)
        .unwrap()["copy"]
        .clone()
}

fn golden() -> Value {
    read_json(GOLDEN)["cases"][0].clone()
}

fn plan(e: &Env, args: &[&str]) -> Output {
    let mut a = vec!["attest-serving"];
    a.extend_from_slice(args);
    run(e.dir.path(), &a)
}

fn check(e: &Env, extra: &[&str]) -> Output {
    let mut a = vec![
        "check-attestation",
        e.claim.to_str().unwrap(),
        "-t",
        "sas:mainnet",
    ];
    a.extend_from_slice(extra);
    run(e.dir.path(), &a)
}

fn ix_of(plan: &Value, i: usize) -> Value {
    let ix = &plan["instructions"][i];
    assert_eq!(ix["program_id"], sas::PROGRAM_ID);
    json!({
        "accounts": ix["accounts"].as_array().unwrap().iter().map(|a| json!({"address": a["pubkey"], "signer": a["signer"], "writable": a["writable"]})).collect::<Vec<_>>(),
        "data": ix["data_hex"],
    })
}

// ---------------------------------------------------------------------------
// Plans.
// ---------------------------------------------------------------------------

#[test]
fn the_printed_plans_are_the_golden_instructions() {
    let e = env();
    let g = golden();
    let claim = e.claim.to_str().unwrap();
    let wallet = g["wallet"].as_str().unwrap();

    let o = plan(&e, &["-t", "sas:mainnet", "--list-targets"]);
    assert_eq!(code(&o), 0);
    assert!(out(&o).contains("sas:mainnet") && out(&o).contains("sas:devnet"));

    let o = plan(
        &e,
        &[
            "--register-schema",
            "-t",
            "sas:mainnet",
            "--authority",
            wallet,
            "--json",
        ],
    );
    assert_eq!(code(&o), 0, "{}", err(&o));
    let p: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(p["action"], "register-schema");
    assert_eq!(p["cluster"]["genesis_hash"], sas::CLUSTERS[0].genesis_hash);
    assert_eq!(ix_of(&p, 0), g["create_credential"]);
    assert_eq!(ix_of(&p, 1), g["create_schema"]);
    assert!(p.get("calldata").is_none() && p.get("chain").is_none());

    let o = plan(&e, &[claim, "-t", "sas:mainnet", "--json"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let p: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(p["action"], "attest");
    assert_eq!(ix_of(&p, 0), g["create_attestation"]);

    // Revocation: the address comes from the claim, or may be given.
    let o = plan(&e, &[claim, "-t", "sas:mainnet", "--json", "--revoke"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let p: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(p["action"], "revoke");
    assert_eq!(ix_of(&p, 0), g["close_attestation"]);
    let att = g["attestation"].as_str().unwrap();
    let o = plan(&e, &[claim, "-t", "sas:mainnet", "--json", "--revoke", att]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let p2: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(p2["instructions"], p["instructions"]);

    // The text form names every account and the data, and says who signs.
    let o = plan(&e, &[claim, "-t", "sas:devnet"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let t = out(&o);
    for want in [
        "cluster    solana devnet",
        "CreateAttestation",
        att,
        "data (base64)",
        "upgradeable",
        "test cluster",
        "never signs or sends",
    ] {
        assert!(t.contains(want), "{want}: {t}");
    }
}

#[test]
fn plans_refuse_bad_combinations() {
    let e = env();
    let claim = e.claim.to_str().unwrap();
    for args in [
        vec!["--register-schema", "-t", "sas:mainnet"],
        vec!["--register-schema", "-t", "eas:base", "--authority", "x"],
        vec![claim, "-t", "sas:mainnet", "--authority", "x"],
        vec![claim, "-t", "sas"],
        vec![claim, "-t", "sas:testnet"],
        vec![claim, "-t", "sas:mainnet", "--chain-id", "1"],
        vec![claim, "-t", "eas:base", "--revoke"],
    ] {
        let o = plan(&e, &args);
        assert_ne!(code(&o), 0, "{args:?}: {}", out(&o));
    }
}

// ---------------------------------------------------------------------------
// Saved copies.
// ---------------------------------------------------------------------------

#[test]
fn a_saved_copy_from_the_program_checks_offline() {
    let e = env();
    let f = e.dir.path().join("copy.json");
    std::fs::write(&f, fixture("attested solana-evergreen").to_string()).unwrap();
    let o = check(&e, &["--attestation", f.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("result: pass"));
    assert!(!out(&o).contains("read "));
    // Closed (revoked): the account is gone.
    std::fs::write(&f, fixture("closed solana-evergreen").to_string()).unwrap();
    let o = check(&e, &["--attestation", f.to_str().unwrap(), "--json"]);
    assert_eq!(code(&o), 1);
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(rep["verdict"], "fail");
}

// ---------------------------------------------------------------------------
// --rpc against a mock Solana node.
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Node {
    genesis: String,
    accounts: Vec<Value>,
    huge: bool,
    redirect: Option<String>,
    methods: Arc<Mutex<Vec<String>>>,
    params: Arc<Mutex<Vec<Value>>>,
}

fn account(owner: &str, data: &[u8], executable: bool) -> Value {
    json!({"lamports": 1, "owner": owner, "data": [B64.encode(data), "base64"], "executable": executable, "rentEpoch": 0, "space": data.len()})
}

impl Node {
    /// A node whose program is the pinned program data address, holding
    /// code that is not the pinned code (the real program is not shipped
    /// with the tests). Every read through it must fail `program_code`.
    fn upgraded() -> Self {
        Self::upgraded_by(sas::CLUSTERS[0].upgrade_authority)
    }

    /// The same, with `authority` as the program's upgrade authority.
    fn upgraded_by(authority: &str) -> Self {
        let copy = fixture("attested solana-evergreen");
        let mut prog = vec![2, 0, 0, 0];
        prog.extend_from_slice(&sas::decode_address(sas::PROGRAM_DATA, "x").unwrap());
        let mut pd = vec![3, 0, 0, 0];
        pd.extend_from_slice(&400_000_000u64.to_le_bytes());
        pd.push(1);
        pd.extend_from_slice(&sas::decode_address(authority, "x").unwrap());
        pd.extend_from_slice(b"\x7fELF some other code");
        Self {
            genesis: sas::CLUSTERS[0].genesis_hash.into(),
            accounts: vec![
                account(sas::UPGRADEABLE_LOADER, &prog, true),
                account(sas::UPGRADEABLE_LOADER, &pd, false),
                copy["credential"]["account"].clone(),
                copy["schema"]["account"].clone(),
                copy["attestation"]["account"].clone(),
            ],
            huge: false,
            redirect: None,
            methods: Arc::default(),
            params: Arc::default(),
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
        let result = match method.as_str() {
            "getGenesisHash" => json!(self.genesis),
            "getMultipleAccounts" if self.huge => json!("A".repeat(1_100_000)),
            "getMultipleAccounts" => {
                self.params.lock().unwrap().push(v["params"].clone());
                json!({"context": {"slot": 400_000_123u64}, "value": self.accounts})
            }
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

fn keyed(s: &MockServer) -> String {
    format!("{}/v3/{SECRET}?api-key={SECRET}", s.uri())
}

fn no_secret(o: &Output) {
    assert!(!out(o).contains(SECRET) && !err(o).contains(SECRET));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_program_fails_and_nothing_else_is_trusted() {
    let e = env();
    let n = Node::upgraded();
    let srv = serve(&n).await;
    let o = check(&e, &["--rpc", &keyed(&srv), "--json"]);
    assert_eq!(code(&o), 1, "{}{}", out(&o), err(&o));
    no_secret(&o);
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    let get = |name: &str| {
        rep["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {rep}"))
            .clone()
    };
    assert_eq!(get("program_code")["status"], "fail");
    assert!(
        get("program_code")["detail"]
            .as_str()
            .unwrap()
            .contains("upgraded")
    );
    assert_eq!(get("cluster")["status"], "pass");
    assert_eq!(rep["read"]["cluster"], "mainnet");
    assert_eq!(rep["read"]["genesis_hash"], sas::CLUSTERS[0].genesis_hash);
    assert!(rep["read"].get("chain_id").is_none());
    assert_eq!(rep["read"]["endpoints"][0]["endpoint"], srv.uri());
    // Only the two read methods, at finalized.
    let m = n.methods.lock().unwrap().clone();
    assert_eq!(m, ["getGenesisHash", "getMultipleAccounts"]);
    let p = n.params.lock().unwrap()[0].clone();
    assert_eq!(p[1]["commitment"], "finalized");
    assert_eq!(p[0].as_array().unwrap().len(), 5);
    // The text report.
    let o = check(&e, &["--rpc", &keyed(&srv)]);
    assert_eq!(code(&o), 1);
    no_secret(&o);
    assert!(
        out(&o).contains("read       solana mainnet program"),
        "{}",
        out(&o)
    );
    assert!(
        out(&o).contains("not read: the contract or program check failed"),
        "{}",
        out(&o)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cluster_and_transport_problems_are_exit_two_and_never_show_the_key() {
    let e = env();
    // Wrong cluster (devnet's genesis for a mainnet target).
    let mut n = Node::upgraded();
    n.genesis = sas::CLUSTERS[1].genesis_hash.into();
    let srv = serve(&n).await;
    let o = check(&e, &["--rpc", &keyed(&srv)]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    assert!(err(&o).contains("wrong cluster"), "{}", err(&o));
    no_secret(&o);
    assert_eq!(n.methods.lock().unwrap().clone(), ["getGenesisHash"]);
    // Two nodes that disagree about an account.
    let a = serve(&Node::upgraded()).await;
    let mut other = Node::upgraded();
    other.accounts[4] = Value::Null;
    let b = serve(&other).await;
    let o = check(&e, &["--rpc", &keyed(&a), "--rpc", &keyed(&b)]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    assert!(err(&o).contains("disagree"), "{}", err(&o));
    no_secret(&o);
    // An oversized answer.
    let mut n = Node::upgraded();
    n.huge = true;
    let srv = serve(&n).await;
    let o = check(&e, &["--rpc", &keyed(&srv)]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("larger than"), "{}", err(&o));
    // A redirect to another origin: never followed.
    let target = serve(&Node::upgraded()).await;
    let mut r = Node::upgraded();
    r.redirect = Some(format!("{}/steal?{SECRET}", target.uri()));
    let srv = serve(&r).await;
    let o = check(&e, &["--rpc", &keyed(&srv)]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("redirect"), "{}", err(&o));
    no_secret(&o);
    assert!(target.received_requests().await.unwrap().is_empty());
    // http to a remote host.
    let o = check(&e, &["--rpc", &format!("http://node.example/{SECRET}")]);
    assert_eq!(code(&o), 2);
    no_secret(&o);
}

#[test]
fn the_sas_flags_go_together() {
    let e = env();
    let local = "http://127.0.0.1:1";
    for args in [
        vec!["--rpc", local, "--uid", "0x00"],
        vec!["--rpc", local, "--tx", "0x00"],
        vec!["--rpc", local, "--rpc-block", "latest"],
        vec!["--rpc", local, "--chain-id", "1"],
    ] {
        let o = check(&e, &args);
        assert_eq!(code(&o), 2, "{args:?}: {}", err(&o));
    }
}

fn check_named(rep: &Value, name: &str) -> Value {
    rep["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("{name}: {rep}"))
        .clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_authority_turns_a_changed_authority_into_a_named_failure() {
    let e = env();
    let other = sas::CLUSTERS[1].upgrade_authority;
    let pinned = sas::CLUSTERS[0].upgrade_authority;
    // The default: a changed authority is a warning. (The stand-in code
    // here is not the pinned code, so the run fails on program_code in
    // both cases; only the authority check differs.)
    let srv = serve(&Node::upgraded_by(other)).await;
    let o = check(&e, &["--rpc", &keyed(&srv), "--json"]);
    assert_eq!(code(&o), 1, "{}", err(&o));
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(check_named(&rep, "program_authority")["status"], "warn");
    // With the flag: the same check fails, naming both authorities.
    let o = check(&e, &["--rpc", &keyed(&srv), "--json", "--strict-authority"]);
    assert_eq!(code(&o), 1, "{}", err(&o));
    no_secret(&o);
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    let c = check_named(&rep, "program_authority");
    assert_eq!(c["status"], "fail");
    let d = c["detail"].as_str().unwrap();
    assert!(d.contains(other) && d.contains(pinned) && d.contains("--strict-authority"));
    // The pinned authority still passes with the flag.
    let srv = serve(&Node::upgraded()).await;
    let o = check(&e, &["--rpc", &keyed(&srv), "--json", "--strict-authority"]);
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(check_named(&rep, "program_authority")["status"], "pass");
    // The text report names the check too.
    let srv = serve(&Node::upgraded_by(other)).await;
    let o = check(&e, &["--rpc", &keyed(&srv), "--strict-authority"]);
    assert_eq!(code(&o), 1);
    assert!(out(&o).contains("program_authority"), "{}", out(&o));
}

#[test]
fn strict_authority_needs_rpc_and_a_sas_target() {
    let e = env();
    // Without --rpc.
    let o = check(&e, &["--strict-authority"]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    // With an EAS target (no upgrade authority to compare).
    let o = run(
        e.dir.path(),
        &[
            "check-attestation",
            e.claim.to_str().unwrap(),
            "-t",
            "eas:base",
            "--rpc",
            "http://127.0.0.1:1",
            "--uid",
            &format!("0x{}", "00".repeat(32)),
            "--strict-authority",
        ],
    );
    assert_eq!(code(&o), 2, "{}", err(&o));
}

// ---------------------------------------------------------------------------
// --blockhash: the unsigned transaction.
// ---------------------------------------------------------------------------

fn tx_vector(action: &str) -> Value {
    let v = read_json(TX_VECTORS);
    let one = v["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "solana-evergreen" && e["action"] == action)
        .unwrap()
        .clone();
    json!({"blockhash": v["blockhash"], "vector": one})
}

#[test]
fn blockhash_adds_the_unsigned_transaction_kit_checked() {
    let e = env();
    let claim = e.claim.to_str().unwrap();
    let g = golden();
    let wallet = g["wallet"].as_str().unwrap();
    let register = tx_vector("register-schema");
    let bh = register["blockhash"].as_str().unwrap().to_string();
    let cases: Vec<(&str, Vec<&str>)> = vec![
        (
            "register-schema",
            vec![
                "--register-schema",
                "-t",
                "sas:devnet",
                "--authority",
                wallet,
            ],
        ),
        ("attest", vec![claim, "-t", "sas:devnet"]),
        ("revoke", vec![claim, "-t", "sas:devnet", "--revoke"]),
    ];
    for (action, mut args) in cases {
        args.extend(["--blockhash", &bh, "--json"]);
        let o = plan(&e, &args);
        assert_eq!(code(&o), 0, "{action}: {}", err(&o));
        let p: Value = serde_json::from_slice(&o.stdout).unwrap();
        let want = &tx_vector(action)["vector"]["transaction"];
        assert_eq!(&p["transaction"], want, "{action}");
        assert_eq!(p["transaction"]["fee_payer"], wallet);
        assert_eq!(p["transaction"]["signers"], json!([wallet]));
        assert_eq!(p["transaction"]["recent_blockhash"], bh.as_str());
        let w = p["warnings"].to_string();
        assert!(w.contains("60 to 90 seconds"), "{w}");
        // The instructions are still listed, unchanged.
        assert!(p["instructions"].as_array().is_some());
    }
    // The text form prints both encodings.
    let o = plan(&e, &[claim, "-t", "sas:devnet", "--blockhash", &bh]);
    assert_eq!(code(&o), 0);
    let want = &tx_vector("attest")["vector"]["transaction"];
    assert!(out(&o).contains(want["transaction_base64"].as_str().unwrap()));
    assert!(out(&o).contains(want["transaction_base58"].as_str().unwrap()));
    assert!(out(&o).contains("unsigned transaction"));
    // Without --blockhash a plan has no transaction.
    let o = plan(&e, &[claim, "-t", "sas:devnet", "--json"]);
    let p: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(p.get("transaction").is_none());
}

#[test]
fn a_bad_blockhash_or_target_is_refused() {
    let e = env();
    let claim = e.claim.to_str().unwrap();
    let good = bs58_of(7);
    for bad in [
        "short".to_string(),
        "0OIl0OIl0OIl0OIl0OIl0OIl0OIl0OIl0OIl".to_string(),
        "11111111111111111111111111111111".to_string(),
        bs58_of_len(31),
        bs58_of_len(33),
        "z".repeat(60),
    ] {
        let o = plan(&e, &[claim, "-t", "sas:devnet", "--blockhash", &bad]);
        assert_eq!(code(&o), 2, "{bad}: {}", out(&o));
        assert!(!out(&o).contains("unsigned transaction"));
    }
    // An EVM target has no transaction to build.
    let o = plan(&e, &[claim, "-t", "eas:base", "--blockhash", &good]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("--blockhash is for sas"), "{}", err(&o));
    let o = plan(&e, &["-t", "json", "--blockhash", &good, claim]);
    assert_eq!(code(&o), 2);
    // Not with --list-targets.
    let o = plan(&e, &["--list-targets", "--blockhash", &good]);
    assert_eq!(code(&o), 2);
}

fn bs58_of_len(n: usize) -> String {
    bs58::encode(vec![7u8; n]).into_string()
}

fn bs58_of(b: u8) -> String {
    bs58::encode([b; 32]).into_string()
}
