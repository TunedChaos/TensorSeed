// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! File catalog over HTTP: publish to a directory, serve it from a local
//! mock server, and sync subscribers with mirror fallback and persistence.

use std::path::Path;
use std::sync::Arc;

use tensorseed_catalog::file::{FileCatalog, FileCatalogConfig, HEAD_PATH};
use tensorseed_catalog::minisign::SecretKey;
use tensorseed_catalog::sink::DirSink;
use tensorseed_catalog::{CatalogBackend, CatalogError, CatalogId, CatalogOp};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CAT: &str = "main";

fn key() -> SecretKey {
    SecretKey::from_seed(&[42; 32])
}

fn cfg(base: &str, state: Option<&Path>) -> FileCatalogConfig {
    let mut c = FileCatalogConfig::new(CAT, base, key().public_key());
    c.state_dir = state.map(Path::to_path_buf);
    c.snapshot_every = 2;
    c
}

fn publisher(out: &Path, state: &Path) -> FileCatalog {
    FileCatalog::new(cfg("http://unused.invalid/", Some(state)))
        .unwrap()
        .with_signer(key())
        .unwrap()
        .with_sink(Arc::new(DirSink::new(out)))
}

async fn publish(p: &FileCatalog, key: &str, doc: &str) {
    let id = CatalogId(CAT.into());
    p.stage(
        &id,
        &[CatalogOp::Upsert {
            key: key.into(),
            value: doc.as_bytes().to_vec(),
        }],
    )
    .await
    .unwrap();
    p.commit(&id).await.unwrap();
}

/// Serve every file under `dir` at the same relative path.
async fn mount_dir(server: &MockServer, dir: &Path, prefix: &str) {
    fn walk(root: &Path, d: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, dir, &mut files);
    for (rel, body) in files {
        Mock::given(method("GET"))
            .and(path(format!("{prefix}/{rel}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(server)
            .await;
    }
}

#[tokio::test]
async fn subscriber_syncs_over_http_and_persists_anchor() {
    let out = tempfile::tempdir().unwrap();
    let pstate = tempfile::tempdir().unwrap();
    let p = publisher(out.path(), pstate.path());
    for i in 1..=3 {
        publish(
            &p,
            &format!("ts/v1/index/model/org/m{i}"),
            &format!(r#"{{"n":{i}}}"#),
        )
        .await;
    }
    assert!(out.path().join("main/snapshots/0000000002.json").exists());
    assert!(
        out.path()
            .join("main/deltas/0000000003.json.minisig")
            .exists()
    );

    let server = MockServer::start().await;
    mount_dir(&server, out.path(), "").await;
    let sstate = tempfile::tempdir().unwrap();
    let base = format!("{}/", server.uri());
    let sub = FileCatalog::new(cfg(&base, Some(sstate.path()))).unwrap();
    let r = sub.sync().await.unwrap();
    assert_eq!((r.from, r.to), (0, 3));
    assert_eq!(sub.state(), p.state());
    let id = CatalogId(CAT.into());
    assert_eq!(
        sub.get(&id, "ts/v1/index/model/org/m2")
            .await
            .unwrap()
            .unwrap(),
        br#"{"n":2}"#
    );

    // A new process reloads and re-verifies the persisted state.
    let again = FileCatalog::new(cfg(&base, Some(sstate.path()))).unwrap();
    assert_eq!(again.state().revision, 3);
    let st = again.sync_status(&id).await.unwrap();
    assert!(st.is_synced());

    // Tampering with the state file is detected on load.
    let sp = sstate.path().join("main/state.json");
    let text = std::fs::read_to_string(&sp)
        .unwrap()
        .replace(r#"\"n\":2"#, r#"\"n\":9"#);
    std::fs::write(&sp, text).unwrap();
    assert!(FileCatalog::new(cfg(&base, Some(sstate.path()))).is_err());
}

#[tokio::test]
async fn bootstraps_from_snapshot_and_falls_back_to_mirror() {
    let out = tempfile::tempdir().unwrap();
    let pstate = tempfile::tempdir().unwrap();
    let p = publisher(out.path(), pstate.path());
    for i in 1..=4 {
        publish(&p, &format!("ts/v1/index/model/org/m{i}"), "{}").await;
    }
    // Primary is broken; the mirror serves only snapshot 4 and no deltas 1..=4,
    // so success proves the snapshot bootstrap path.
    let primary = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&primary)
        .await;
    let mirror = MockServer::start().await;
    for d in 1..=4 {
        std::fs::remove_file(out.path().join(format!("main/deltas/{d:010}.json"))).unwrap();
    }
    mount_dir(&mirror, out.path(), "/m").await;
    let mut c = cfg(&format!("{}/", primary.uri()), None);
    c.mirror_urls = vec![format!("{}/m", mirror.uri())];
    let sub = FileCatalog::new(c).unwrap();
    let r = sub.sync().await.unwrap();
    assert_eq!(r.to, 4);
    assert!(r.source.contains("/m/"));
    assert_eq!(r.skipped.len(), 1);
    assert_eq!(sub.state().root, p.state().root);
}

#[tokio::test]
async fn stale_mirror_is_skipped_and_tampered_head_rejected() {
    let out = tempfile::tempdir().unwrap();
    let pstate = tempfile::tempdir().unwrap();
    let p = publisher(out.path(), pstate.path());
    publish(&p, "ts/v1/catalog", "{}").await;
    let old = tempfile::tempdir().unwrap();
    copy_dir(out.path(), old.path());
    publish(&p, "ts/v1/index/model/org/x", "{}").await;

    // Subscriber already at revision 2.
    let fresh = MockServer::start().await;
    mount_dir(&fresh, out.path(), "").await;
    let sstate = tempfile::tempdir().unwrap();
    let sub = FileCatalog::new(cfg(&format!("{}/", fresh.uri()), Some(sstate.path()))).unwrap();
    sub.sync().await.unwrap();

    // Now the primary serves an old head (rollback) and a mirror serves a
    // tampered head; both are skipped and the error says why.
    let stale = MockServer::start().await;
    mount_dir(&stale, old.path(), "").await;
    let evil = MockServer::start().await;
    let mut head = std::fs::read(out.path().join("main/head.json")).unwrap();
    head[10] ^= 1;
    Mock::given(method("GET"))
        .and(path(format!("/main/{HEAD_PATH}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(head))
        .mount(&evil)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/main/{HEAD_PATH}.minisig")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(std::fs::read(out.path().join("main/head.json.minisig")).unwrap()),
        )
        .mount(&evil)
        .await;
    let mut c = cfg(&format!("{}/", stale.uri()), Some(sstate.path()));
    c.mirror_urls = vec![format!("{}/", evil.uri())];
    let sub = FileCatalog::new(c).unwrap();
    let err = sub.sync().await.unwrap_err().to_string();
    assert!(err.contains("rollback"), "{err}");
    assert!(err.contains("signature"), "{err}");
    assert_eq!(sub.state().revision, 2);
}

#[tokio::test]
async fn empty_catalog_and_head_resign() {
    let server = MockServer::start().await;
    let sub = FileCatalog::new(cfg(&format!("{}/", server.uri()), None)).unwrap();
    assert!(matches!(sub.sync().await, Err(CatalogError::NotFound(_))));

    let out = tempfile::tempdir().unwrap();
    let pstate = tempfile::tempdir().unwrap();
    let p = FileCatalog::new(cfg(&format!("{}/", server.uri()), Some(pstate.path())))
        .unwrap()
        .with_signer(key())
        .unwrap()
        .with_sink(Arc::new(DirSink::new(out.path())));
    p.sync_for_publish().await.unwrap();
    assert!(p.resign_head().await.is_err(), "nothing to re-sign yet");
    publish(&p, "ts/v1/catalog", "{}").await;
    let h1 = p.resign_head_at(1_000).await.unwrap();
    assert_eq!(h1.expires_unix, 1_000 + 7 * 24 * 3600);
    assert_eq!(h1.revision, 1);
    assert!(h1.snapshot.is_some());
    let snap = p.snapshot_now().await.unwrap();
    assert_eq!(snap.revision, 1);
}

/// A publisher that syncs from `base` and writes to `out`, resuming `state`.
fn recovering_publisher(base: &str, state: &Path, out: &Path) -> FileCatalog {
    FileCatalog::new(cfg(base, Some(state)))
        .unwrap()
        .with_signer(key())
        .unwrap()
        .with_sink(Arc::new(DirSink::new(out)))
}

/// Publish `n` entries under `signer` into a fresh directory, then re-sign
/// the head with an expiry in 1970. Returns (out dir, publisher state dir).
async fn expired_chain(signer: SecretKey, n: u32) -> (tempfile::TempDir, tempfile::TempDir) {
    let out = tempfile::tempdir().unwrap();
    let st = tempfile::tempdir().unwrap();
    let mut c = FileCatalogConfig::new(CAT, "http://unused.invalid/", signer.public_key());
    c.state_dir = Some(st.path().to_path_buf());
    c.snapshot_every = 2;
    let p = FileCatalog::new(c)
        .unwrap()
        .with_signer(signer)
        .unwrap()
        .with_sink(Arc::new(DirSink::new(out.path())));
    for i in 1..=n {
        publish(&p, &format!("ts/v1/index/model/org/m{i}"), "{}").await;
    }
    p.resign_head_at(1_000).await.unwrap();
    (out, st)
}

async fn serve(dir: &Path) -> (MockServer, String) {
    let server = MockServer::start().await;
    mount_dir(&server, dir, "").await;
    let base = format!("{}/", server.uri());
    (server, base)
}

#[tokio::test]
async fn expired_head_recovery_accepts_only_the_matching_expired_head() {
    let (out, st) = expired_chain(key(), 2).await;
    let (_server, base) = serve(out.path()).await;
    let p = recovering_publisher(&base, st.path(), out.path());

    // The default publisher sync and a client both refuse the expired head.
    let err = p.sync_for_publish().await.unwrap_err().to_string();
    assert!(err.contains("expired"), "{err}");
    let sub_state = tempfile::tempdir().unwrap();
    let sub = FileCatalog::new(cfg(&base, Some(sub_state.path()))).unwrap();
    let err = sub.sync().await.unwrap_err().to_string();
    assert!(err.contains("expired"), "{err}");
    assert_eq!(sub.state().revision, 0, "a client adopts nothing");

    // Recovery accepts it (same revision and root), then re-signs.
    p.sync_for_publish_allow_expired().await.unwrap();
    assert_eq!(p.state().revision, 2);
    let head = p.resign_head().await.unwrap();
    assert_eq!(head.revision, 2);
    assert!(head.expires_unix > 1_000 + 7 * 24 * 3600);

    // The re-signed head now serves a fresh client.
    let (_server2, base2) = serve(out.path()).await;
    let sub2_state = tempfile::tempdir().unwrap();
    let sub2 = FileCatalog::new(cfg(&base2, Some(sub2_state.path()))).unwrap();
    assert_eq!(sub2.sync().await.unwrap().to, 2);
}

#[tokio::test]
async fn expired_head_recovery_prefers_a_valid_unexpired_head() {
    let (out, st) = expired_chain(key(), 2).await;
    // Mirror serves a fresh head for the same chain; the base is expired.
    let fresh = tempfile::tempdir().unwrap();
    copy_dir(out.path(), fresh.path());
    let p0 = recovering_publisher("http://unused.invalid/", st.path(), fresh.path());
    p0.resign_head().await.unwrap();
    let (_old, old_base) = serve(out.path()).await;
    let (_new, new_base) = serve(fresh.path()).await;
    let mut c = cfg(&old_base, Some(st.path()));
    c.mirror_urls = vec![new_base];
    let p = FileCatalog::new(c)
        .unwrap()
        .with_signer(key())
        .unwrap()
        .with_sink(Arc::new(DirSink::new(out.path())));
    p.sync_for_publish_allow_expired().await.unwrap();
    assert_eq!(p.state().revision, 2);
}

#[tokio::test]
async fn expired_head_recovery_refuses_a_head_ahead_of_local_state() {
    let (out, _) = expired_chain(key(), 2).await;
    let (_server, base) = serve(out.path()).await;
    // Local state is at revision 1 only.
    let (_o1, st1) = expired_chain(key(), 1).await;
    let p = recovering_publisher(&base, st1.path(), out.path());
    let err = p
        .sync_for_publish_allow_expired()
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("expired"), "{err}");
    assert_eq!(
        p.state().revision,
        1,
        "nothing adopted from an expired head"
    );
}

#[tokio::test]
async fn expired_head_recovery_refuses_a_rollback() {
    // The server only has revision 1 (expired); local state is revision 2.
    let (out1, _) = expired_chain(key(), 1).await;
    let (out2, st2) = expired_chain(key(), 2).await;
    let (_server, base) = serve(out1.path()).await;
    let p = recovering_publisher(&base, st2.path(), out2.path());
    let err = p
        .sync_for_publish_allow_expired()
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("rollback"), "{err}");
}

#[tokio::test]
async fn expired_head_recovery_refuses_a_fork() {
    // Same revision, different root, validly signed by the pinned key.
    let (out, st) = expired_chain(key(), 2).await;
    let other = tempfile::tempdir().unwrap();
    let other_state = tempfile::tempdir().unwrap();
    let q = recovering_publisher("http://unused.invalid/", other_state.path(), other.path());
    publish(&q, "ts/v1/index/model/org/x1", "{}").await;
    publish(&q, "ts/v1/index/model/org/x2", "{}").await;
    q.resign_head_at(1_000).await.unwrap();
    let (_server, base) = serve(other.path()).await;
    let p = recovering_publisher(&base, st.path(), out.path());
    let err = p.sync_for_publish_allow_expired().await.unwrap_err();
    assert!(matches!(err, CatalogError::Fork { revision: 2 }), "{err}");
}

#[tokio::test]
async fn expired_head_recovery_refuses_a_head_from_another_key() {
    let (out, st) = expired_chain(key(), 2).await;
    let rogue_key = SecretKey::from_seed(&[7; 32]);
    let (rogue, _) = expired_chain(rogue_key, 2).await;
    let (_server, base) = serve(rogue.path()).await;
    let p = recovering_publisher(&base, st.path(), out.path());
    let err = p
        .sync_for_publish_allow_expired()
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("signature"), "{err}");
}

#[tokio::test]
async fn expired_head_recovery_refuses_a_tampered_head() {
    let (out, st) = expired_chain(key(), 2).await;
    let head = out.path().join("main/head.json");
    let body = std::fs::read_to_string(&head).unwrap();
    assert!(body.contains("\"expires_unix\":"), "{body}");
    let tampered = regex_free_bump(&body);
    std::fs::write(&head, tampered).unwrap();
    let (_server, base) = serve(out.path()).await;
    let p = recovering_publisher(&base, st.path(), out.path());
    let err = p
        .sync_for_publish_allow_expired()
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("signature"), "{err}");
}

/// Change the head's expiry digits without re-signing.
fn regex_free_bump(body: &str) -> String {
    let key = "\"expires_unix\":";
    let at = body.find(key).unwrap() + key.len();
    let end = at + body[at..].find(|c: char| !c.is_ascii_digit()).unwrap();
    format!("{}{}{}", &body[..at], "99999999999", &body[end..])
}

fn copy_dir(from: &Path, to: &Path) {
    for e in std::fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let dst = to.join(p.file_name().unwrap());
        if p.is_dir() {
            std::fs::create_dir_all(&dst).unwrap();
            copy_dir(&p, &dst);
        } else {
            std::fs::copy(&p, &dst).unwrap();
        }
    }
}

#[tokio::test]
async fn expected_head_picks_the_chain_anchored_source() {
    let out = tempfile::tempdir().unwrap();
    let pstate = tempfile::tempdir().unwrap();
    let p = publisher(out.path(), pstate.path());
    publish(&p, "ts/v1/catalog", "{}").await;
    let rev1 = p.state();
    let old = tempfile::tempdir().unwrap();
    copy_dir(out.path(), old.path());
    publish(&p, "ts/v1/index/model/org/x", "{}").await;
    let rev2 = p.state();

    let newer = MockServer::start().await;
    mount_dir(&newer, out.path(), "").await;
    let older = MockServer::start().await;
    mount_dir(&older, old.path(), "").await;

    // The chain anchors revision 1: the newer (unanchored) head is skipped
    // and the mirror that serves revision 1 is used.
    let s1 = tempfile::tempdir().unwrap();
    let mut c = cfg(&format!("{}/", newer.uri()), Some(s1.path()));
    c.mirror_urls = vec![format!("{}/", older.uri())];
    let sub = FileCatalog::new(c.clone()).unwrap();
    sub.set_expected_head(Some((1, rev1.root.clone())));
    let r = sub.sync().await.unwrap();
    assert_eq!(r.to, 1);
    assert!(r.source.contains(&older.uri()));
    assert!(
        r.skipped[0].contains("not the chain anchored"),
        "{:?}",
        r.skipped
    );

    // Anchored at revision 2 with a wrong root: every source is refused and
    // the local state does not move.
    sub.set_expected_head(Some((2, "00".repeat(32))));
    assert!(sub.sync().await.is_err());
    assert_eq!(sub.state().revision, 1);

    // Anchored at revision 2: advances.
    sub.set_expected_head(Some((2, rev2.root.clone())));
    assert_eq!(sub.sync().await.unwrap().to, 2);
}
