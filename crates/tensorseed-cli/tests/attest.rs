// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! End to end tests of `tensorseed attest-serving` and
//! `tensorseed check-attestation`. They run the real binary on files, with
//! no network and no configuration: these commands read no key and contact
//! nothing. Claims are the frozen 0.3.2 snapshot (throwaway keys only).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use sha3::Digest as _;
use tensorseed_app::claim_check::parse_claim;
use tensorseed_app::signing::{ClaimSig, Revocation, Revocations, ServedClaim};
use tensorseed_attest::ServingRecord;
use tensorseed_attest::eas::{self, Data};

const FROZEN_CLAIMS: &str = "../tensorseed-verify/tests/fixtures/vectors/claims-0.3.2.json";
const GOLDEN: &str = "../tensorseed-attest/tests/fixtures/eas-golden.json";
// Well-known development account 0: a public test key.
const DEV_EVM_KEY: &str = "ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const UID: &str = "0x00000000000000000000000000000000000000000000000000000000deadbeef";

fn here(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(p)
}

fn frozen_doc(name: &str) -> String {
    let v: Value = serde_json::from_slice(&std::fs::read(here(FROZEN_CLAIMS)).unwrap()).unwrap();
    v["claims"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == name)
        .unwrap()["document"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The frozen claim with no expiry (never goes stale), unsigned.
fn unsigned_evergreen() -> ServedClaim {
    parse_claim(frozen_doc("evm-wallet-unsigned").as_bytes()).unwrap()
}

/// The same claim, signed with the throwaway development wallet.
fn evergreen() -> ServedClaim {
    let mut c = unsigned_evergreen();
    let sig = evm_personal_sign(c.message().as_bytes());
    c.attach_signature(&sig).unwrap();
    c
}

fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

fn claim_file(dir: &Path, name: &str, c: &ServedClaim) -> PathBuf {
    write(dir, name, &serde_json::to_string_pretty(c).unwrap())
}

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tensorseed"))
        .args(args)
        // No configuration, no keys: an empty home.
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("cfg"))
        .env("XDG_DATA_HOME", home.join("data"))
        .output()
        .unwrap()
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

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn golden() -> Value {
    serde_json::from_slice(&std::fs::read(here(GOLDEN)).unwrap()).unwrap()
}

fn evm_personal_sign(msg: &[u8]) -> String {
    let sk = k256::ecdsa::SigningKey::from_slice(&hex::decode(DEV_EVM_KEY).unwrap()).unwrap();
    let mut p = format!("\x19Ethereum Signed Message:\n{}", msg.len()).into_bytes();
    p.extend_from_slice(msg);
    let h: [u8; 32] = sha3::Keccak256::digest(&p).into();
    let (sig, rid) = sk.sign_prehash_recoverable(&h);
    let mut b = sig.to_bytes().to_vec();
    b.push(27 + rid.to_byte());
    format!("0x{}", hex::encode(b))
}

/// A revocation of `c` signed by the (throwaway) development wallet.
fn revocations_file(dir: &Path, c: &ServedClaim, at: &str) -> PathBuf {
    let mut r = Revocation {
        claim_sha256: c.claim_sha256.clone(),
        revoked_at: at.into(),
        reason: "superseded".into(),
        response_sig: None,
        wallet_sig: None::<ClaimSig>,
    };
    let sig = evm_personal_sign(r.message().as_bytes());
    r.attach_wallet_sig(c.seller_wallet.as_deref().unwrap(), &sig)
        .unwrap();
    let mut list = Revocations::default();
    list.upsert(r);
    write(
        dir,
        "revocations.json",
        &serde_json::to_string_pretty(&list).unwrap(),
    )
}

fn copy_json(c: &ServedClaim) -> Value {
    let r = ServingRecord::from_claim(c).unwrap();
    json!({
        "uid": "0x1111111111111111111111111111111111111111111111111111111111111111",
        "schema": eas::SCHEMA_UID,
        "attester": r.attester,
        "recipient": eas::ZERO_ADDRESS,
        "refUID": format!("0x{}", "00".repeat(32)),
        "revocable": true,
        "time": 1_796_290_000u64,
        "expirationTime": r.expires_at,
        "revocationTime": 0,
        "data": format!("0x{}", hex::encode(Data::from_record(&r).unwrap().encode())),
    })
}

#[test]
fn list_targets_names_every_encoder() {
    let t = tempfile::tempdir().unwrap();
    let o = run(t.path(), &["attest-serving", "--list-targets"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    for want in [
        "eas:base ",
        "eas:base-sepolia",
        "eas:robinhood-3p",
        "third-party",
        "sas:mainnet",
        "sas:devnet",
        "upgradeable",
        "json",
        "no default",
    ] {
        assert!(out(&o).contains(want), "{want}: {}", out(&o));
    }
    let o = run(t.path(), &["attest-serving", "--list-targets", "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 7);
}

#[test]
fn the_plan_for_a_claim_matches_the_independent_golden_call_data() {
    let t = tempfile::tempdir().unwrap();
    let claim = claim_file(t.path(), "claim.json", &evergreen());
    let plan_path = t.path().join("plan.json");
    let o = run(
        t.path(),
        &[
            "attest-serving",
            s(&claim),
            "--target",
            "eas:base",
            "--out",
            s(&plan_path),
        ],
    );
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).contains("wrote"), "{}", out(&o));
    let plan: Value = serde_json::from_slice(&std::fs::read(&plan_path).unwrap()).unwrap();
    assert_eq!(plan["schema"], "ts.attestation-plan/1");
    assert_eq!(plan["action"], "attest");
    assert_eq!(plan["chain"]["id"], 8453);
    assert_eq!(plan["to"], "0x4200000000000000000000000000000000000021");
    assert_eq!(plan["from"], "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266");
    let want = &golden()["cases"][0];
    assert_eq!(want["name"], "evm-wallet-unsigned");
    assert_eq!(plan["calldata"], want["attest_calldata"]);
    // Revocations were not read, and the plan says so.
    assert!(
        plan["warnings"]
            .to_string()
            .contains("revocation lists were not read"),
        "{}",
        plan["warnings"]
    );
    // A written plan is never overwritten.
    let again = run(
        t.path(),
        &[
            "attest-serving",
            s(&claim),
            "--target",
            "eas:base",
            "--out",
            s(&plan_path),
        ],
    );
    assert_eq!(code(&again), 2, "{}", out(&again));
    assert!(err(&again).contains("already exists"), "{}", err(&again));
}

#[test]
fn an_unsigned_claim_is_refused_on_every_target_with_the_sign_command() {
    let t = tempfile::tempdir().unwrap();
    let c = unsigned_evergreen();
    let claim = claim_file(t.path(), "claim.json", &c);
    let copy = write(t.path(), "copy.json", &copy_json(&c).to_string());
    for (label, args) in [
        (
            "attest eas",
            vec!["attest-serving", s(&claim), "-t", "eas:base"],
        ),
        (
            "attest json",
            vec!["attest-serving", s(&claim), "-t", "json"],
        ),
        (
            "check eas",
            vec![
                "check-attestation",
                s(&claim),
                "-t",
                "eas:base",
                "--attestation",
                s(&copy),
            ],
        ),
    ] {
        let o = run(t.path(), &args);
        assert_eq!(code(&o), 1, "{label}: {}{}", out(&o), err(&o));
        let text = format!("{}{}", out(&o), err(&o));
        assert!(
            text.contains("claim-serving") && text.contains("--sig"),
            "{label}: {text}"
        );
        assert!(
            text.contains("FAIL") && text.contains("wallet_signature"),
            "{label}: {text}"
        );
    }
}

#[test]
fn json_output_and_the_json_target() {
    let t = tempfile::tempdir().unwrap();
    let claim = claim_file(t.path(), "claim.json", &evergreen());
    let o = run(
        t.path(),
        &["attest-serving", s(&claim), "-t", "json", "--json"],
    );
    assert_eq!(code(&o), 0, "{}", err(&o));
    let plan: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(plan["encoder"], "json");
    assert!(plan.get("calldata").is_none());
    assert_eq!(
        plan["record_sha256"], plan["payload"]["record_sha256"],
        "the payload carries the hash that covers it"
    );
}

#[test]
fn register_schema_and_revoke_plans() {
    let t = tempfile::tempdir().unwrap();
    let o = run(
        t.path(),
        &[
            "attest-serving",
            "--target",
            "eas:base-sepolia",
            "--register-schema",
            "--json",
        ],
    );
    assert_eq!(code(&o), 0, "{}", err(&o));
    let plan: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(plan["action"], "register-schema");
    assert_eq!(plan["calldata"], golden()["register_calldata"]);
    assert_eq!(plan["to"], "0x4200000000000000000000000000000000000020");

    // Revoking works for an expired claim: build one that expired in 2020.
    let mut c = evergreen();
    c.expires_at = Some("2020-01-01T00:00:00Z".into());
    c.seal().unwrap();
    let sig = evm_personal_sign(c.message().as_bytes());
    c.attach_signature(&sig).unwrap();
    let claim = claim_file(t.path(), "old.json", &c);
    let o = run(
        t.path(),
        &["attest-serving", s(&claim), "-t", "eas:base", "--json"],
    );
    assert_eq!(code(&o), 1, "an expired claim is not attested: {}", out(&o));
    let o = run(
        t.path(),
        &[
            "attest-serving",
            s(&claim),
            "-t",
            "eas:base",
            "--revoke",
            UID,
            "--json",
        ],
    );
    assert_eq!(code(&o), 0, "{}", err(&o));
    let plan: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(plan["action"], "revoke");
    assert_eq!(plan["from"], "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266");
    // The same uid and schema as the golden revoke call data.
    let want = &golden()["cases"][0]["revoke_calldata"];
    assert_eq!(plan["calldata"], *want);
}

#[test]
fn bad_input_is_an_error_and_never_a_plan() {
    let t = tempfile::tempdir().unwrap();
    let claim = claim_file(t.path(), "claim.json", &evergreen());
    // Unknown target.
    let o = run(t.path(), &["attest-serving", s(&claim), "-t", "eas:mars"]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("known targets"), "{}", err(&o));
    // The bare target has no default chain.
    let o = run(t.path(), &["attest-serving", s(&claim), "-t", "eas"]);
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("--chain-id"), "{}", err(&o));
    // A URL is refused: the commands are offline.
    let o = run(
        t.path(),
        &[
            "attest-serving",
            "https://example.com/claim.json",
            "-t",
            "json",
        ],
    );
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("offline"), "{}", err(&o));
    // A claim without a wallet is unsigned and is refused at the gate.
    let nowallet = write(t.path(), "nw.json", &frozen_doc("no-wallet-directory"));
    let o = run(t.path(), &["attest-serving", s(&nowallet), "-t", "json"]);
    assert_eq!(code(&o), 1, "{}{}", out(&o), err(&o));
    assert!(
        err(&o).contains("claim-serving") && err(&o).contains("--sig"),
        "{}",
        err(&o)
    );
    // A changed claim fails its own hash and is refused.
    let mut v: Value = serde_json::from_str(&frozen_doc("evm-wallet-unsigned")).unwrap();
    v["repo"] = "org/other".into();
    let tampered = write(
        t.path(),
        "tampered.json",
        &serde_json::to_string(&v).unwrap(),
    );
    let o = run(t.path(), &["attest-serving", s(&tampered), "-t", "json"]);
    assert_eq!(code(&o), 1, "{}{}", out(&o), err(&o));
    // Nothing was written anywhere in the home.
    assert!(!t.path().join("cfg").exists() && !t.path().join("data").exists());
}

#[test]
fn a_revoked_claim_is_refused_and_a_revoked_one_fails_the_check() {
    let t = tempfile::tempdir().unwrap();
    let c = evergreen();
    let claim = claim_file(t.path(), "claim.json", &c);
    let revs = revocations_file(t.path(), &c, "2026-01-01T00:00:00Z");
    let o = run(
        t.path(),
        &[
            "attest-serving",
            s(&claim),
            "-t",
            "eas:base",
            "--revocations",
            s(&revs),
        ],
    );
    assert_eq!(code(&o), 1, "{}", out(&o));
    assert!(err(&o).contains("revoked"), "{}", err(&o));
    // check-attestation: a clean on-chain copy still fails when the claim is revoked.
    let copy = write(t.path(), "copy.json", &copy_json(&c).to_string());
    let o = run(
        t.path(),
        &[
            "check-attestation",
            s(&claim),
            "-t",
            "eas:base",
            "--attestation",
            s(&copy),
            "--revocations",
            s(&revs),
        ],
    );
    assert_eq!(code(&o), 1, "{}", out(&o));
    assert!(out(&o).contains("FAIL revocation"), "{}", out(&o));
    // A revocation dated in the future does not stop an attestation yet.
    let later = revocations_file(t.path(), &c, "2999-01-01T00:00:00Z");
    let o = run(
        t.path(),
        &[
            "attest-serving",
            s(&claim),
            "-t",
            "eas:base",
            "--revocations",
            s(&later),
        ],
    );
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("takes effect"), "{}", out(&o));
}

#[test]
fn check_attestation_passes_a_good_copy_and_rejects_each_tampered_field() {
    let t = tempfile::tempdir().unwrap();
    let c = evergreen();
    let claim = claim_file(t.path(), "claim.json", &c);
    let good = copy_json(&c);
    let copy = write(t.path(), "copy.json", &good.to_string());
    let args = |f: &Path| -> Vec<String> {
        [
            "check-attestation",
            s(&claim),
            "-t",
            "eas:base",
            "--attestation",
            s(f),
        ]
        .map(String::from)
        .to_vec()
    };
    let go = |f: &Path| {
        let a = args(f);
        run(t.path(), &a.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let o = go(&copy);
    assert_eq!(code(&o), 0, "{}", out(&o));
    assert!(out(&o).contains("result: pass"), "{}", out(&o));
    let o = {
        let mut a = args(&copy);
        a.push("--json".into());
        run(t.path(), &a.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let rep: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(rep["schema"], "ts.attestation-check/1");
    assert_eq!(rep["verdict"], "pass");

    type Edit = fn(&mut Value);
    let edits: [(&str, Edit); 7] = [
        ("attester", |v| {
            v["attester"] = "0x70997970c51812dc3a010c7d01b50e0d17dc79c8".into()
        }),
        ("schema", |v| {
            v["schema"] = format!("0x{}", "ab".repeat(32)).into()
        }),
        ("expiration", |v| {
            v["expirationTime"] = 1_900_000_000u64.into()
        }),
        ("revoked", |v| v["revocationTime"] = 1_796_295_000u64.into()),
        ("data", |v| {
            let d = v["data"]
                .as_str()
                .unwrap()
                .replace("6c6c6d2e6578616d706c65", "6c6c6d2e6578616d706c66");
            v["data"] = d.into();
        }),
        ("revocable", |v| v["revocable"] = false.into()),
        ("missing", |v| {
            v.as_object_mut().unwrap().remove("time");
        }),
    ];
    for (what, edit) in edits {
        let mut v = good.clone();
        edit(&mut v);
        let f = write(t.path(), &format!("{what}.json"), &v.to_string());
        let o = go(&f);
        let c = code(&o);
        assert!(c == 1 || c == 2, "{what}: exit {c}\n{}", out(&o));
        assert!(!out(&o).contains("result: pass"), "{what}");
    }
}

#[test]
fn a_second_live_attestation_for_the_same_endpoint_is_a_warning() {
    let t = tempfile::tempdir().unwrap();
    let a = evergreen();
    let mut b = evergreen();
    b.expires_at = Some("2999-01-01T00:00:00Z".into());
    b.seal().unwrap();
    let sig = evm_personal_sign(b.message().as_bytes());
    b.attach_signature(&sig).unwrap();
    assert_ne!(a.claim_sha256, b.claim_sha256);
    let claim = claim_file(t.path(), "a.json", &a);
    let ca = write(t.path(), "ca.json", &copy_json(&a).to_string());
    let cb = write(t.path(), "cb.json", &copy_json(&b).to_string());
    let o = run(
        t.path(),
        &[
            "check-attestation",
            s(&claim),
            "-t",
            "eas:base",
            "--attestation",
            s(&ca),
            "--attestation",
            s(&cb),
        ],
    );
    assert_eq!(code(&o), 0, "{}", out(&o));
    assert!(out(&o).contains("warn conflict"), "{}", out(&o));
}

#[test]
fn the_json_target_checks_a_decoded_copy() {
    let t = tempfile::tempdir().unwrap();
    let c = evergreen();
    let claim = claim_file(t.path(), "claim.json", &c);
    let o = run(
        t.path(),
        &["attest-serving", s(&claim), "-t", "json", "--json"],
    );
    let plan: Value = serde_json::from_slice(&o.stdout).unwrap();
    let payload = write(t.path(), "payload.json", &plan["payload"].to_string());
    let o = run(
        t.path(),
        &[
            "check-attestation",
            s(&claim),
            "-t",
            "json",
            "--attestation",
            s(&payload),
        ],
    );
    assert_eq!(code(&o), 0, "{}", out(&o));
    let mut bad = plan["payload"].clone();
    bad["repo"] = "org/other".into();
    let f = write(t.path(), "bad.json", &bad.to_string());
    let o = run(
        t.path(),
        &[
            "check-attestation",
            s(&claim),
            "-t",
            "json",
            "--attestation",
            s(&f),
        ],
    );
    assert_eq!(code(&o), 1, "{}", out(&o));
}
