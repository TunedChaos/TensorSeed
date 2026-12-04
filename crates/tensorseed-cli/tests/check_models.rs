// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! End to end tests of `tensorseed check-claim --models-file` and
//! `--check-models`. The claim is a frozen 0.3.2 claim read from a file,
//! with no catalog configured, so its own verdict is a fixed failure; what
//! these tests pin is that the model list never changes that result, and
//! only changes the exit code the way the docs say. The network fetch is
//! covered by unit tests in `models_check.rs` (the command itself refuses
//! loopback, so a mock server on this machine cannot answer it).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use wiremock::{Mock, MockServer, ResponseTemplate};

const FROZEN_CLAIMS: &str = "../tensorseed-verify/tests/fixtures/vectors/claims-0.3.2.json";
const MODEL: &str = "org/tiny";

fn here(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(p)
}

fn claim(dir: &Path, public_base_url: Option<&str>) -> PathBuf {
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
    let mut c: Value = serde_json::from_str(&doc).unwrap();
    assert_eq!(c["served_model_id"], MODEL);
    if let Some(u) = public_base_url {
        // A changed claim no longer hashes; the claim checks fail, which is
        // fine here: only the models section is under test.
        c["public_base_url"] = Value::String(u.into());
    }
    let p = dir.join("claim.json");
    std::fs::write(&p, serde_json::to_string_pretty(&c).unwrap()).unwrap();
    p
}

fn run(home: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tensorseed"));
    c.args(args)
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("cfg"))
        .env("XDG_DATA_HOME", home.join("data"));
    for (k, v) in env {
        c.env(k, v);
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

fn list(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

fn report(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}{}", out(o), err(o)))
}

fn without_models(mut v: Value) -> Value {
    v.as_object_mut().unwrap().remove("models");
    v
}

#[test]
fn a_model_list_file_is_a_separate_section_that_never_changes_the_claim_result() {
    let t = tempfile::tempdir().unwrap();
    let c = claim(t.path(), None);
    let cs = c.to_str().unwrap();
    let base = run(t.path(), &["check-claim", cs, "--no-wait", "--json"], &[]);
    // No catalog is trusted, so the claim fails, with no models section.
    assert_eq!(code(&base), 1, "{}{}", out(&base), err(&base));
    let base = report(&base);
    assert!(base.get("models").is_none());
    assert_eq!(base["verdict"], "fail");

    let cases = [
        (
            "match",
            r#"{"object":"list","data":[{"id":"other"},{"id":"org/tiny"}]}"#,
            "match",
        ),
        ("array", r#"["org/tiny"]"#, "match"),
        ("mismatch", r#"{"data":[{"id":"ORG/TINY"}]}"#, "mismatch"),
        ("empty", r#"{"data":[]}"#, "mismatch"),
        ("html", "<html>", "inconclusive"),
        ("shape", r#"{"models":["org/tiny"]}"#, "inconclusive"),
    ];
    for (name, body, want) in cases {
        let f = list(t.path(), &format!("{name}.json"), body);
        let o = run(
            t.path(),
            &[
                "check-claim",
                cs,
                "--no-wait",
                "--json",
                "--models-file",
                f.to_str().unwrap(),
            ],
            &[],
        );
        let v = report(&o);
        assert_eq!(v["models"]["status"], want, "{name}: {v}");
        assert_eq!(v["models"]["source"], f.to_str().unwrap());
        // The claim result is exactly what it was without the flag.
        assert_eq!(without_models(v.clone()), base, "{name}");
        assert_eq!(code(&o), 1, "{name}");
    }
    // The case-only difference is named.
    let f = list(t.path(), "case.json", r#"{"data":[{"id":"ORG/TINY"}]}"#);
    let o = run(
        t.path(),
        &[
            "check-claim",
            cs,
            "--no-wait",
            "--models-file",
            f.to_str().unwrap(),
        ],
        &[],
    );
    assert!(
        out(&o).contains("MISMATCH") && out(&o).contains("letter case"),
        "{}",
        out(&o)
    );
}

#[test]
fn a_down_endpoint_is_inconclusive_unless_required_and_the_url_is_never_fetched_from_here() {
    let t = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let srv = rt.block_on(async {
        let s = MockServer::start().await;
        Mock::given(wiremock::matchers::method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"["org/tiny"]"#))
            .mount(&s)
            .await;
        s
    });
    // The claim's endpoint is on loopback: refused, never contacted.
    let c = claim(t.path(), Some(&format!("{}/v1", srv.uri())));
    let cs = c.to_str().unwrap();
    let o = run(
        t.path(),
        &["check-claim", cs, "--no-wait", "--json", "--check-models"],
        &[],
    );
    let v = report(&o);
    assert_eq!(v["models"]["status"], "inconclusive");
    assert!(
        v["models"]["message"]
            .as_str()
            .unwrap()
            .contains("non-public"),
        "{v}"
    );
    assert_eq!(v["verdict"], "fail");
    assert!(rt.block_on(srv.received_requests()).unwrap().is_empty());
    // A key is not sent to a claim that is not proven to belong to the
    // endpoint (a file without --expect-url), and its value is not shown.
    let o = run(
        t.path(),
        &[
            "check-claim",
            cs,
            "--no-wait",
            "--json",
            "--check-models",
            "--api-key-env",
            "ENDPOINT_KEY",
        ],
        &[("ENDPOINT_KEY", "s3cr3t-value")],
    );
    let v = report(&o);
    assert!(
        v["models"]["message"]
            .as_str()
            .unwrap()
            .contains("proven to belong"),
        "{v}"
    );
    assert!(!out(&o).contains("s3cr3t-value") && !err(&o).contains("s3cr3t-value"));
    assert!(rt.block_on(srv.received_requests()).unwrap().is_empty());
    // A variable that is not set stops before anything is read.
    let o = run(
        t.path(),
        &[
            "check-claim",
            cs,
            "--check-models",
            "--api-key-env",
            "NOT_SET_VAR",
        ],
        &[],
    );
    assert_eq!(code(&o), 2);
    assert!(err(&o).contains("not set"), "{}", err(&o));
}

#[test]
fn the_flags_go_together() {
    let t = tempfile::tempdir().unwrap();
    let c = claim(t.path(), None);
    let cs = c.to_str().unwrap();
    let f = list(t.path(), "l.json", "[]");
    let fs = f.to_str().unwrap();
    for args in [
        vec!["--require-models"],
        vec!["--api-key-env", "X"],
        vec!["--check-models", "--models-file", fs],
        vec!["--models-file", fs, "--api-key-env", "X"],
    ] {
        let mut a = vec!["check-claim", cs, "--no-wait"];
        a.extend(args.iter().copied());
        let o = run(t.path(), &a, &[]);
        assert_eq!(code(&o), 2, "{args:?}: {}", err(&o));
    }
    // Without the flags nothing about models is printed.
    let o = run(t.path(), &["check-claim", cs, "--no-wait"], &[]);
    assert!(!out(&o).contains("models:"), "{}", out(&o));
}
