// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! End-to-end tests of `tensorseed ots info|verify|upgrade|stamp` against
//! local mock servers (no real network).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use tensorseed_app::ots::{BITCOIN_TAG, BlockHeader, DetachedProof, PENDING_TAG};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

fn ots_fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tensorseed-verify/tests/fixtures/ots")
        .join(name)
}

fn fixture_headers() -> BTreeMap<u32, BlockHeader> {
    serde_json::from_slice(&std::fs::read(ots_fixture("headers.json")).unwrap()).unwrap()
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

#[test]
fn ots_info_offline_and_malformed() {
    let tmp = tempfile::tempdir().unwrap();
    let complete = ots_fixture("block100000-tx1.bin.ots");
    let o = run(tmp.path(), &["ots", "info", complete.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "stderr: {}", err(&o));
    assert!(out(&o).contains("complete"));
    assert!(out(&o).contains("100000"));

    let pending = ots_fixture("sha256sums-0.4.3.txt.ots");
    let o = run(
        tmp.path(),
        &["ots", "info", pending.to_str().unwrap(), "--json"],
    );
    assert_eq!(code(&o), 0, "stderr: {}", err(&o));
    let v: Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(v["status"], "pending");
    assert_eq!(v["pending_attestations"].as_array().unwrap().len(), 3);

    let bad = tmp.path().join("bad.ots");
    std::fs::write(&bad, b"garbage").unwrap();
    let o = run(tmp.path(), &["ots", "info", bad.to_str().unwrap()]);
    assert_eq!(code(&o), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ots_verify_complete_cache_digest_and_tamper() {
    let tmp = tempfile::tempdir().unwrap();
    let headers = fixture_headers();
    let s1 = mount_esplora(&headers).await;
    let s2 = mount_esplora(&headers).await;
    let u1 = format!("{}/api", s1.uri());
    let u2 = format!("{}/api", s2.uri());

    let file = ots_fixture("block100000-tx1.bin");
    let proof = ots_fixture("block100000-tx1.bin.ots");

    // 1. Fresh verify with two agreeing header sources -> exit 0, valid ts.ots-check/1.
    let o = run(
        tmp.path(),
        &[
            "ots",
            "verify",
            file.to_str().unwrap(),
            "--header-source",
            &u1,
            "--header-source",
            &u2,
            "--json",
        ],
    );
    assert_eq!(code(&o), 0, "stdout: {}\nstderr: {}", out(&o), err(&o));
    let rep: Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(rep["schema"], "ts.ots-check/1");
    assert_eq!(rep["result"], "complete");
    assert_eq!(rep["bitcoin"]["height"], 100_000);
    assert_eq!(rep["bitcoin"]["depth"], 6);

    // 2. Second verify with dead endpoints hits the local cache -> exit 0 without network!
    drop(s1);
    drop(s2);
    let dead1 = "http://127.0.0.1:1/api";
    let dead2 = "http://127.0.0.1:2/api";
    let o_cached = run(
        tmp.path(),
        &[
            "ots",
            "verify",
            file.to_str().unwrap(),
            "--header-source",
            dead1,
            "--header-source",
            dead2,
        ],
    );
    assert_eq!(code(&o_cached), 0, "stderr: {}", err(&o_cached));
    assert!(out(&o_cached).contains("cached"));

    // 3. --no-cache tries the unreachable endpoints -> exit 2 (inconclusive).
    let o_nocache = run(
        tmp.path(),
        &[
            "ots",
            "verify",
            file.to_str().unwrap(),
            "--header-source",
            dead1,
            "--header-source",
            dead2,
            "--no-cache",
        ],
    );
    assert_eq!(
        code(&o_nocache),
        2,
        "stdout: {}\nstderr: {}",
        out(&o_nocache),
        err(&o_nocache)
    );

    // 4. --digest + --proof hits the cache without the original file.
    let parsed = DetachedProof::parse(&std::fs::read(&proof).unwrap()).unwrap();
    let digest_hex = hex::encode(parsed.file_digest);
    let o_dig = run(
        tmp.path(),
        &[
            "ots",
            "verify",
            "--digest",
            &digest_hex,
            "--proof",
            proof.to_str().unwrap(),
            "--header-source",
            dead1,
            "--header-source",
            dead2,
        ],
    );
    assert_eq!(code(&o_dig), 0, "stderr: {}", err(&o_dig));

    // 5. Tampered file -> exit 1 (failed).
    let tampered = tmp.path().join("tampered.bin");
    std::fs::write(&tampered, b"wrong bytes").unwrap();
    let o_bad = run(
        tmp.path(),
        &[
            "ots",
            "verify",
            tampered.to_str().unwrap(),
            "--proof",
            proof.to_str().unwrap(),
            "--header-source",
            &u1,
            "--header-source",
            &u2,
        ],
    );
    assert_eq!(code(&o_bad), 1);
}

#[test]
fn ots_verify_pending_exit_codes() {
    let tmp = tempfile::tempdir().unwrap();
    let file = ots_fixture("sha256sums-0.4.3.txt");
    let o = run(tmp.path(), &["ots", "verify", file.to_str().unwrap()]);
    assert_eq!(code(&o), 2, "stdout: {}\nstderr: {}", out(&o), err(&o));
    assert!(out(&o).contains("pending"));

    let o_strict = run(
        tmp.path(),
        &["ots", "verify", file.to_str().unwrap(), "--strict"],
    );
    assert_eq!(code(&o_strict), 1);
}

#[derive(Clone)]
struct MockRpc {
    headers: BTreeMap<u32, BlockHeader>,
}

impl Respond for MockRpc {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let v: Value = serde_json::from_slice(&req.body).unwrap();
        match v["method"].as_str().unwrap() {
            "getblockhash" => {
                let h = v["params"][0].as_u64().unwrap() as u32;
                ResponseTemplate::new(200).set_body_json(json!({
                    "result": self.headers[&h].hash_hex(), "error": null, "id": v["id"]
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

#[tokio::test(flavor = "multi_thread")]
async fn ots_verify_bitcoin_rpc_redacts_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    let headers = fixture_headers();
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(MockRpc { headers })
        .mount(&srv)
        .await;

    let rpc_url = srv.uri().replace("http://", "http://btcuser:S3CR3TPW@");
    let file = ots_fixture("block100000-tx1.bin");
    let o = run(
        tmp.path(),
        &[
            "ots",
            "verify",
            file.to_str().unwrap(),
            "--bitcoin-rpc",
            &rpc_url,
            "--json",
        ],
    );
    assert_eq!(code(&o), 0, "stderr: {}", err(&o));
    assert!(!out(&o).contains("S3CR3TPW"));
    assert!(!err(&o).contains("S3CR3TPW"));
}

#[tokio::test(flavor = "multi_thread")]
async fn ots_stamp_upgrade_and_verify_with_upgrade_flag() {
    let tmp = tempfile::tempdir().unwrap();
    let headers = fixture_headers();
    let h1 = mount_esplora(&headers).await;
    let h2 = mount_esplora(&headers).await;

    // 3 mock calendars: 2 accept, 1 returns 500 -> stamp succeeds (min_calendars = 2).
    let cal1 = MockServer::start().await;
    let cal2 = MockServer::start().await;
    let cal3 = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/digest"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(pending_subtree(&cal1.uri())))
        .mount(&cal1)
        .await;
    Mock::given(method("POST"))
        .and(path("/digest"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(pending_subtree(&cal2.uri())))
        .mount(&cal2)
        .await;
    Mock::given(method("POST"))
        .and(path("/digest"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&cal3)
        .await;

    let data_file = tmp.path().join("release.txt");
    std::fs::write(&data_file, b"tensorseed ots stamp test\n").unwrap();
    let ots_file = tmp.path().join("release.txt.ots");

    let o = run(
        tmp.path(),
        &[
            "ots",
            "stamp",
            data_file.to_str().unwrap(),
            "--calendar",
            &cal1.uri(),
            "--calendar",
            &cal2.uri(),
            "--calendar",
            &cal3.uri(),
        ],
    );
    assert_eq!(code(&o), 0, "stdout: {}\nstderr: {}", out(&o), err(&o));
    assert!(ots_file.is_file());

    // Stamping again refuses to overwrite existing .ots.
    let o_dup = run(
        tmp.path(),
        &[
            "ots",
            "stamp",
            data_file.to_str().unwrap(),
            "--calendar",
            &cal1.uri(),
            "--calendar",
            &cal2.uri(),
        ],
    );
    assert_eq!(code(&o_dup), 2);

    // Parse stamped proof to grab its commitment for mock upgrade.
    let pending_bytes = std::fs::read(&ots_file).unwrap();
    let parsed = DetachedProof::parse(&pending_bytes).unwrap();
    let (commit, _) = parsed.pending_to_upgrade()[0].clone();
    let commit_hex = hex::encode(&commit);

    // Both calendars return 404 initially -> ots upgrade exits 2, file untouched.
    Mock::given(method("GET"))
        .and(path(format!("/timestamp/{commit_hex}")))
        .respond_with(ResponseTemplate::new(404))
        .up_to_n_times(1)
        .mount(&cal1)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/timestamp/{commit_hex}")))
        .respond_with(ResponseTemplate::new(404))
        .mount(&cal2)
        .await;
    let o_wait = run(
        tmp.path(),
        &[
            "ots",
            "upgrade",
            ots_file.to_str().unwrap(),
            "--calendar",
            &cal1.uri(),
            "--calendar",
            &cal2.uri(),
            "--in-place",
        ],
    );
    assert_eq!(code(&o_wait), 2);
    assert_eq!(std::fs::read(&ots_file).unwrap(), pending_bytes);

    // Configure cal1 in config and have it serve a Bitcoin upgrade subtree for block 100000
    // (note: leaf message won't match block 100000's real Merkle root, so test --upgrade
    // in-memory on a proof whose pending leaf sits directly at block 100000's real Merkle root!).
    let cfg_path = tmp.path().join("ots.toml");
    std::fs::write(
        &cfg_path,
        format!(
            "[ots]\ncalendars = [\"{}\", \"{}\"]\nheader_sources = [\"{}/api\", \"{}/api\"]\n",
            cal1.uri(),
            cal2.uri(),
            h1.uri(),
            h2.uri()
        ),
    )
    .unwrap();

    // Build a pending proof for block100000-tx1.bin whose pending leaf sits at the
    // exact Merkle root of block 100000 so upgrading it completes to a genuine proof!
    let real_proof =
        DetachedProof::parse(&std::fs::read(ots_fixture("block100000-tx1.bin.ots")).unwrap())
            .unwrap();
    let mr = real_proof.leaves()[0].msg.to_vec();
    let mr_hex = hex::encode(&mr);
    let mut pending_real = real_proof.clone();
    replace_bitcoin_with_pending(&mut pending_real.timestamp, &cal1.uri());
    let pending_real_path = tmp.path().join("block100000.pending.ots");
    let pending_real_bytes = pending_real.to_bytes();
    std::fs::write(&pending_real_path, &pending_real_bytes).unwrap();

    Mock::given(method("GET"))
        .and(path(format!("/timestamp/{mr_hex}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bitcoin_subtree(100_000)))
        .mount(&cal1)
        .await;

    // 1. `ots verify --upgrade` upgrades in memory, verifies -> exit 0, file UNCHANGED!
    let o_ver_up = run(
        tmp.path(),
        &[
            "--config",
            cfg_path.to_str().unwrap(),
            "ots",
            "verify",
            ots_fixture("block100000-tx1.bin").to_str().unwrap(),
            "--proof",
            pending_real_path.to_str().unwrap(),
            "--upgrade",
            "--no-cache",
        ],
    );
    assert_eq!(
        code(&o_ver_up),
        0,
        "stdout: {}\nstderr: {}",
        out(&o_ver_up),
        err(&o_ver_up)
    );
    assert_eq!(
        std::fs::read(&pending_real_path).unwrap(),
        pending_real_bytes
    );

    // 2. `ots upgrade --in-place` updates the file on disk -> exit 0, and plain `ots verify` passes!
    let o_up = run(
        tmp.path(),
        &[
            "--config",
            cfg_path.to_str().unwrap(),
            "ots",
            "upgrade",
            pending_real_path.to_str().unwrap(),
            "--in-place",
        ],
    );
    assert_eq!(
        code(&o_up),
        0,
        "stdout: {}\nstderr: {}",
        out(&o_up),
        err(&o_up)
    );
    assert_ne!(
        std::fs::read(&pending_real_path).unwrap(),
        pending_real_bytes
    );

    let o_ver_final = run(
        tmp.path(),
        &[
            "--config",
            cfg_path.to_str().unwrap(),
            "ots",
            "verify",
            ots_fixture("block100000-tx1.bin").to_str().unwrap(),
            "--proof",
            pending_real_path.to_str().unwrap(),
            "--strict",
            "--no-cache",
        ],
    );
    assert_eq!(
        code(&o_ver_final),
        0,
        "stdout: {}\nstderr: {}",
        out(&o_ver_final),
        err(&o_ver_final)
    );
}

fn replace_bitcoin_with_pending(t: &mut tensorseed_app::ots::Timestamp, uri: &str) {
    use tensorseed_app::ots::{Attestation, Item};
    for item in &mut t.items {
        match item {
            Item::Attestation(a @ Attestation::Bitcoin { .. }) => {
                *a = Attestation::Pending {
                    uri: uri.to_owned(),
                };
            }
            Item::Attestation(_) => {}
            Item::Op(_, next) => replace_bitcoin_with_pending(next, uri),
        }
    }
}
