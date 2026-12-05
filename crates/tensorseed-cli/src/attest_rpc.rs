// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! The `--rpc` path of `check-attestation`: read the attestation from one
//! or more nodes the user names, then hand it to the same offline check as
//! a saved copy. EAS targets read an EVM node ([`read_eas`]); `sas`
//! targets read a Solana node ([`read_sas`]).
//!
//! What is read is fixed: the chain id, the block header for the tag asked
//! for (`finalized` by default), the code at the EAS address, optionally
//! one transaction receipt, and one `getAttestation` call. The pure
//! decoding lives in `tensorseed-attest`; the network is only here and in
//! [`crate::rpc`].
//!
//! State is read at the `latest` block, because public nodes do not keep
//! state for older blocks (a `finalized` state read is refused with
//! "historical state is not available"; the public Robinhood Chain node was
//! observed doing exactly that). Finality is proved another way: the
//! attestation's `time` is the timestamp of the block that made it, block
//! timestamps never go backward, so an attestation made strictly before the
//! tagged block's timestamp was made in a block that is at or before the
//! tagged block. Its revoked or expired state is then as of the latest
//! block, which is the state you want, and a revocation that is not final
//! yet still counts (the safe direction).
//!
//! A problem with the chain read itself (no answer, wrong chain, nodes that
//! disagree, a transaction that is not final) is an error, which the
//! caller reports with exit code 2. A pinned contract whose code is not the
//! pinned code is a failed check (exit code 1), with the copy not read.

use std::fmt::Debug;

use anyhow::{Context, Result, bail};
use serde_json::json;
use tensorseed_app::claim_check::{Check, Status, check};
use tensorseed_attest::eas::{self, RpcTarget};
use tensorseed_attest::sas::{self, Addresses, Cluster, SasCopy, SavedAccount};
use tensorseed_attest::{ChainRead, EndpointRead};

use crate::rpc::{self, Client, Endpoint, Method, RpcError};

/// What to read.
pub struct ReadRequest<'a> {
    /// The deployment.
    pub target: &'a RpcTarget,
    /// The nodes; every one must agree.
    pub endpoints: &'a [Endpoint],
    /// The attestation uid, when given.
    pub uid: Option<&'a str>,
    /// The transaction that made it, when given instead.
    pub tx: Option<&'a str>,
    /// `finalized`, `safe`, or `latest`.
    pub tag: &'a str,
}

/// What was read.
pub struct ChainResult {
    /// The attestation copy as the offline check reads it; `None` when the
    /// contract check failed and nothing was read.
    pub copy: Option<Vec<u8>>,
    /// Where it came from.
    pub read: ChainRead,
    /// The chain-side checks, to add to the report.
    pub checks: Vec<Check>,
}

fn node_err(ep: &Endpoint, what: &str, e: &RpcError) -> anyhow::Error {
    anyhow::anyhow!("{} ({what}): {e}", ep.label())
}

/// All the endpoints must give the same value.
fn agree<T: PartialEq + Debug>(what: &str, vals: &[(&str, T)]) -> Result<()> {
    let Some((first, v0)) = vals.first() else {
        return Ok(());
    };
    let differ: Vec<&str> = vals
        .iter()
        .filter(|(_, v)| v != v0)
        .map(|(l, _)| *l)
        .collect();
    if differ.is_empty() {
        return Ok(());
    }
    bail!(
        "the endpoints disagree about {what}: {first} gave one answer and {} another. Nothing is trusted; try again, or use endpoints you trust",
        differ.join(", ")
    )
}

fn valid_tx(tx: &str) -> Result<String> {
    let t = tx.trim().to_ascii_lowercase();
    let ok = t
        .strip_prefix("0x")
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    if !ok {
        bail!("--tx must be a transaction hash: 0x and 64 hex digits");
    }
    Ok(t)
}

/// Read an EAS attestation.
///
/// # Errors
///
/// See the module docs. No error text holds a node URL.
pub async fn read_eas(req: &ReadRequest<'_>) -> Result<ChainResult> {
    let client = Client::new()?;
    let eps = req.endpoints;
    let t = req.target;

    // 1. The chain, and one block number every node can serve.
    let mut blocks: Vec<(u64, u64)> = Vec::new();
    for ep in eps {
        let id = client
            .call(ep, Method::ChainId, json!([]))
            .await
            .and_then(|v| rpc::quantity(&v))
            .map_err(|e| node_err(ep, "chain id", &e))?;
        if id != t.chain_id {
            bail!(
                "{} is chain {id}, but {} is chain {}; this endpoint is for the wrong chain",
                ep.label(),
                t.name,
                t.chain_id
            );
        }
        let b = match client
            .call(ep, Method::GetBlockByNumber, json!([req.tag, false]))
            .await
        {
            Ok(v) if v.is_null() => None,
            Ok(v) => {
                let field = |k: &str| {
                    v.get(k)
                        .ok_or(RpcError::Malformed(format!("the block has no {k}")))
                        .and_then(rpc::quantity)
                        .map_err(|e| node_err(ep, "block", &e))
                };
                Some((field("number")?, field("timestamp")?))
            }
            Err(RpcError::Node { .. }) => None,
            Err(e) => return Err(node_err(ep, "block", &e)),
        };
        let Some(b) = b else {
            if req.tag == "latest" {
                bail!("{} did not return a latest block", ep.label());
            }
            bail!(
                "{} does not support the `{}` block tag. Use --rpc-block latest, and note that a latest answer is not final",
                ep.label(),
                req.tag
            );
        };
        blocks.push(b);
    }
    // The oldest of the tagged blocks: the most cautious finality line.
    let n = blocks
        .iter()
        .map(|b| b.0)
        .min()
        .context("no endpoint given")?;
    let line = blocks
        .iter()
        .map(|b| b.1)
        .min()
        .context("no endpoint given")?;
    let at = json!("latest");

    // 2. The attestation uid: given, or from the transaction's event.
    let uid = if let Some(tx) = req.tx {
        let tx = valid_tx(tx)?;
        let mut found = Vec::new();
        for ep in eps {
            let rc = client
                .call(ep, Method::GetTransactionReceipt, json!([tx]))
                .await
                .map_err(|e| node_err(ep, "receipt", &e))?;
            if rc.is_null() {
                bail!(
                    "{} has no receipt for that transaction (not mined yet, or on another chain)",
                    ep.label()
                );
            }
            let (uid, block) = eas::uid_from_receipt(&rc, &t.eas)?;
            found.push((ep.label(), (uid, block)));
        }
        agree("the transaction", &found)?;
        let (uid, block) = found.remove(0).1;
        if block > n {
            bail!(
                "the transaction is in block {block}, but the {} block is {n}. It is not that final yet; wait, or use --rpc-block latest (a latest answer is not final)",
                req.tag
            );
        }
        uid
    } else {
        let u = req.uid.context("--uid or --tx is required")?;
        let u = u.trim().to_ascii_lowercase();
        eas::get_attestation_calldata(&u)?;
        u
    };

    // 3. The contract.
    let mut codes = Vec::new();
    for ep in eps {
        let code = client
            .call(ep, Method::GetCode, json!([t.eas, at]))
            .await
            .and_then(|v| rpc::data(&v))
            .map_err(|e| node_err(ep, "contract code", &e))?;
        // An empty hash stands for "no contract here".
        let h = if code.is_empty() {
            String::new()
        } else {
            eas::code_hash(&code)
        };
        codes.push((ep.label(), h));
    }
    agree("the contract code", &codes)?;
    let hash = codes[0].1.clone();

    let mut checks = vec![check(
        "chain_id",
        Status::Pass,
        format!("every endpoint is chain {}", t.chain_id),
    )];
    let mut read = ChainRead {
        chain_id: t.chain_id,
        cluster: None,
        genesis_hash: None,
        contract: t.eas.clone(),
        block_tag: req.tag.into(),
        finalized: false,
        endpoints: eps
            .iter()
            .zip(&blocks)
            .map(|(e, b)| EndpointRead {
                endpoint: e.label().into(),
                block: b.0,
            })
            .collect(),
    };
    let code_check = if hash.is_empty() {
        check(
            "contract_code",
            Status::Fail,
            format!("there is no contract at {} on chain {}", t.eas, t.chain_id),
        )
    } else if let Some(pin) = &t.eas_code_hash {
        if hash.eq_ignore_ascii_case(pin) {
            check(
                "contract_code",
                Status::Pass,
                format!(
                    "the code at {} is the pinned {} code ({hash})",
                    t.eas, t.name
                ),
            )
        } else {
            check(
                "contract_code",
                Status::Fail,
                format!(
                    "the code at {} hashes to {hash}, not the pinned {pin}; this is not the contract Tensorseed pinned for {}",
                    t.eas, t.name
                ),
            )
        }
    } else if t.name.starts_with("chain-") {
        check(
            "contract_code",
            Status::Warn,
            format!(
                "there is code at {} ({hash}), but this deployment is not pinned; confirm the address from the operator's own documentation",
                t.eas
            ),
        )
    } else {
        check(
            "contract_code",
            Status::Pass,
            format!("there is code at the {} EAS address", t.name),
        )
    };
    let stop = code_check.status == Status::Fail;
    checks.push(code_check);
    checks.push(if eps.len() > 1 {
        check(
            "nodes",
            Status::Pass,
            format!("{} endpoints gave the same answers", eps.len()),
        )
    } else {
        check(
            "nodes",
            Status::Warn,
            "one endpoint: a node can give a wrong answer. For anything that gates money, pass --rpc twice with independent endpoints, or use your own node",
        )
    });
    if stop {
        return Ok(ChainResult {
            copy: None,
            read,
            checks,
        });
    }

    // 4. The attestation.
    let call = json!({"to": t.eas, "data": eas::get_attestation_calldata(&uid)?});
    let mut rets = Vec::new();
    for ep in eps {
        let r = client
            .call(ep, Method::Call, json!([call, at]))
            .await
            .and_then(|v| rpc::data(&v))
            .map_err(|e| node_err(ep, "getAttestation", &e))?;
        rets.push((ep.label(), r));
    }
    agree("the attestation", &rets)?;
    let copy = eas::decode_get_attestation(&rets[0].1, &uid)?;
    let made: u64 = serde_json::from_slice::<serde_json::Value>(&copy)
        .ok()
        .and_then(|v| v["time"].as_str().and_then(|s| s.parse().ok()))
        .context("the decoded attestation has no time")?;
    if made == 0 {
        checks.push(check(
            "chain_block",
            Status::Warn,
            "no attestation with that uid was found. If it was made in the last few minutes it may not be final yet; try --rpc-block latest (not final) or wait, then run again",
        ));
    } else if req.tag == "latest" {
        checks.push(check(
            "chain_block",
            Status::Warn,
            "read at the latest block, which is not final; a reorganization could change the answer",
        ));
    } else if made >= line {
        bail!(
            "the attestation was made at {made}, which is not before the {} block's time {line} (block {n}), so it is not final yet. Wait a few minutes and run again, or use --rpc-block latest (a latest answer is not final)",
            req.tag
        );
    } else {
        read.finalized = req.tag == "finalized";
        checks.push(check(
            "chain_block",
            Status::Pass,
            format!(
                "the attestation was made before the {} block {n} (time {line}), so its creation is final; revoked and expired status is as of the latest block",
                req.tag
            ),
        ));
    }
    Ok(ChainResult {
        copy: Some(copy),
        read,
        checks,
    })
}

// ---------------------------------------------------------------------------
// Solana Attestation Service.
// ---------------------------------------------------------------------------

/// What to read for a `sas` target.
pub struct SasRequest<'a> {
    /// The cluster.
    pub cluster: &'static Cluster,
    /// The nodes; every one must agree.
    pub endpoints: &'a [Endpoint],
    /// The claim's credential, schema, and attestation.
    pub addresses: Addresses,
    /// The pinned code hash: always [`sas::PROGRAM_CODE_SHA256`] outside
    /// this module's tests (which cannot ship the real program).
    pub code_sha256: &'a str,
    /// An upgrade authority other than the pinned one fails
    /// `program_authority` instead of warning.
    pub strict_authority: bool,
}

/// One account as a node returned it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NodeAccount {
    saved: SavedAccount,
    executable: bool,
}

fn node_account(v: &serde_json::Value, what: &str) -> Result<Option<NodeAccount>> {
    Ok(SavedAccount::from_json(v, what)?.map(|saved| NodeAccount {
        saved,
        executable: v["executable"].as_bool().unwrap_or(false),
    }))
}

/// Read the program, its code, and the claim's three accounts from Solana
/// nodes, all in one `getMultipleAccounts` call per node at the
/// `finalized` commitment, so everything is from one slot and final.
///
/// Sent: `getGenesisHash` (the node must be on the cluster asked for) and
/// `getMultipleAccounts` for five fixed addresses: the program, its program
/// data, and the credential, schema, and attestation derived from the
/// claim. Nothing else.
///
/// # Errors
///
/// A node on another cluster, no answer, nodes that disagree, or an answer
/// that is not the documented form. No error text holds a node URL.
pub async fn read_sas(req: &SasRequest<'_>) -> Result<ChainResult> {
    let client = Client::new()?;
    let eps = req.endpoints;
    let c = req.cluster;
    let a = &req.addresses;
    let att = a
        .attestation
        .context("the claim gives no attestation address")?;

    // 1. The cluster.
    for ep in eps {
        let g = client
            .call(ep, Method::SolanaGenesisHash, json!([]))
            .await
            .map_err(|e| node_err(ep, "genesis hash", &e))?;
        let g = g.as_str().ok_or_else(|| {
            node_err(
                ep,
                "genesis hash",
                &RpcError::Malformed("expected text".into()),
            )
        })?;
        if g != c.genesis_hash {
            bail!(
                "{} is on a Solana cluster with genesis hash {}, but {} is {}; this endpoint is for the wrong cluster",
                ep.label(),
                g.chars()
                    .filter(char::is_ascii_alphanumeric)
                    .take(44)
                    .collect::<String>(),
                c.name,
                c.genesis_hash
            );
        }
    }

    // 2. Five accounts at one finalized slot.
    let keys = [
        sas::PROGRAM_ID.to_string(),
        sas::PROGRAM_DATA.to_string(),
        sas::encode_address(&a.credential),
        sas::encode_address(&a.schema),
        sas::encode_address(&att),
    ];
    let names = [
        "program",
        "program data",
        "credential",
        "schema",
        "attestation",
    ];
    let mut rets: Vec<(&str, Vec<Option<NodeAccount>>)> = Vec::new();
    let mut slots = Vec::new();
    for ep in eps {
        let v = client
            .call(
                ep,
                Method::SolanaMultipleAccounts,
                json!([keys, {"encoding": "base64", "commitment": "finalized"}]),
            )
            .await
            .map_err(|e| node_err(ep, "accounts", &e))?;
        let bad = |m: &str| node_err(ep, "accounts", &RpcError::Malformed(m.into()));
        let slot = v["context"]["slot"]
            .as_u64()
            .ok_or_else(|| bad("no context slot"))?;
        let vals = v["value"].as_array().ok_or_else(|| bad("no value list"))?;
        if vals.len() != keys.len() {
            return Err(bad("the value list has the wrong length"));
        }
        let accts = vals
            .iter()
            .zip(names)
            .map(|(v, n)| node_account(v, n))
            .collect::<Result<Vec<_>>>()
            .map_err(|e| anyhow::anyhow!("{} (accounts): {e}", ep.label()))?;
        rets.push((ep.label(), accts));
        slots.push(slot);
    }
    agree("the accounts", &rets)?;
    let accts = rets.remove(0).1;
    let slot = slots.iter().copied().min().context("no endpoint given")?;

    let mut checks = vec![check(
        "cluster",
        Status::Pass,
        format!(
            "every endpoint is Solana {} (genesis hash {})",
            c.name, c.genesis_hash
        ),
    )];
    let read = ChainRead {
        chain_id: 0,
        cluster: Some(c.name.into()),
        genesis_hash: Some(c.genesis_hash.into()),
        contract: sas::PROGRAM_ID.into(),
        block_tag: "finalized".into(),
        finalized: true,
        endpoints: eps
            .iter()
            .zip(&slots)
            .map(|(e, s)| EndpointRead {
                endpoint: e.label().into(),
                block: *s,
            })
            .collect(),
    };

    // 3. The program: the pinned program data, holding the pinned code.
    let program = match &accts[0] {
        None => Err(format!("there is no program at {}", sas::PROGRAM_ID)),
        Some(p) => sas::program_account(&p.saved.owner, p.executable, &p.saved.data)
            .map_err(|e| e.to_string())
            .and_then(|pd| {
                if sas::encode_address(&pd) == sas::PROGRAM_DATA {
                    Ok(())
                } else {
                    Err(format!(
                        "the program's code now lives at {}, not the pinned {}; the program was redeployed",
                        sas::encode_address(&pd),
                        sas::PROGRAM_DATA
                    ))
                }
            }),
    };
    let data = program.and_then(|()| match &accts[1] {
        None => Err(format!(
            "there is no program data account {}",
            sas::PROGRAM_DATA
        )),
        Some(d) => sas::program_data(&d.saved.owner, &d.saved.data).map_err(|e| e.to_string()),
    });
    let code_check = match &data {
        Err(e) => check("program_code", Status::Fail, e.clone()),
        Ok(d) if d.code_sha256 == req.code_sha256 => check(
            "program_code",
            Status::Pass,
            format!(
                "the program's code is the pinned code ({}), last deployed at slot {}",
                d.code_sha256, d.slot
            ),
        ),
        Ok(d) => check(
            "program_code",
            Status::Fail,
            format!(
                "the program's code hashes to {}, not the pinned {}; it was upgraded at slot {} and is not the code Tensorseed was tested against",
                d.code_sha256, req.code_sha256, d.slot
            ),
        ),
    };
    let stop = code_check.status == Status::Fail;
    checks.push(code_check);
    if let Ok(d) = &data {
        checks.push(match d.upgrade_authority.as_deref() {
            None => check(
                "program_authority",
                Status::Pass,
                "the program has no upgrade authority: its code can no longer change",
            ),
            Some(u) if u == c.upgrade_authority => check(
                "program_authority",
                Status::Pass,
                format!("upgradeable by {u}, the authority when it was pinned; the code pin above is what is relied on"),
            ),
            Some(u) if req.strict_authority => check(
                "program_authority",
                Status::Fail,
                format!(
                    "the upgrade authority is now {u}, not {} as when it was pinned, and --strict-authority was given. The code is unchanged, but whoever holds {u} can replace it; check why it changed before you trust this program again",
                    c.upgrade_authority
                ),
            ),
            Some(u) => check(
                "program_authority",
                Status::Warn,
                format!(
                    "the upgrade authority is now {u}, not {} as when it was pinned. The code is unchanged, but whoever holds {u} can replace it (add --strict-authority to fail on this)",
                    c.upgrade_authority
                ),
            ),
        });
    }
    checks.push(if eps.len() > 1 {
        check(
            "nodes",
            Status::Pass,
            format!("{} endpoints gave the same answers", eps.len()),
        )
    } else {
        check(
            "nodes",
            Status::Warn,
            "one endpoint: a node can give a wrong answer. For anything that gates money, pass --rpc twice with independent endpoints, or use your own node",
        )
    });
    checks.push(check(
        "chain_block",
        Status::Pass,
        format!(
            "read at the finalized commitment (slot {slot}), so what was read is final; an attestation made or closed in the last few seconds may not show yet"
        ),
    ));
    if stop {
        return Ok(ChainResult {
            copy: None,
            read,
            checks,
        });
    }
    let saved = |i: usize, addr: [u8; 32]| {
        accts[i].as_ref().map(|n| SavedAccount {
            pubkey: Some(addr),
            ..n.saved.clone()
        })
    };
    let copy = SasCopy {
        credential: saved(2, a.credential),
        schema: saved(3, a.schema),
        attestation: saved(4, att),
    };
    Ok(ChainResult {
        copy: Some(copy.to_json()),
        read,
        checks,
    })
}

#[cfg(test)]
mod tests {
    //! The success path of [`read_sas`], against a mock node that serves a
    //! stand-in program (the real one cannot ship with the tests) and the
    //! accounts the deployed program wrote in `sas-fixtures.json`. The
    //! binary tests in `tests/attest_rpc.rs` cover the failures.

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;
    use serde_json::{Value, json};
    use sha2::Digest as _;
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::*;

    const FIXTURES: &str = include_str!("../../tensorseed-attest/tests/fixtures/sas-fixtures.json");
    const INPUTS: &str =
        include_str!("../../tensorseed-attest/tests/fixtures/sas-golden-inputs.json");
    const CODE: &[u8] = b"\x7fELF stand-in program code";

    fn code_hash() -> String {
        hex::encode(sha2::Sha256::digest(CODE))
    }

    fn account(owner: &str, data: &[u8], executable: bool) -> Value {
        json!({"lamports": 1, "owner": owner, "data": [B64.encode(data), "base64"], "executable": executable, "rentEpoch": 0, "space": data.len()})
    }

    fn program(pd: &str) -> Value {
        let mut d = vec![2, 0, 0, 0];
        d.extend_from_slice(&sas::decode_address(pd, "x").unwrap());
        account(sas::UPGRADEABLE_LOADER, &d, true)
    }

    fn program_data(authority: Option<&str>) -> Value {
        let mut d = vec![3, 0, 0, 0];
        d.extend_from_slice(&345_635_788u64.to_le_bytes());
        match authority {
            Some(a) => {
                d.push(1);
                d.extend_from_slice(&sas::decode_address(a, "x").unwrap());
            }
            None => {
                d.push(0);
                d.extend_from_slice(&[0; 32]);
            }
        }
        d.extend_from_slice(CODE);
        account(sas::UPGRADEABLE_LOADER, &d, false)
    }

    #[derive(Clone)]
    struct Node {
        accounts: Vec<Value>,
        params: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
    }

    impl Respond for Node {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            let v: Value = serde_json::from_slice(&req.body).unwrap();
            let result = match v["method"].as_str().unwrap() {
                "getGenesisHash" => json!(sas::CLUSTERS[0].genesis_hash),
                "getMultipleAccounts" => {
                    self.params.lock().unwrap().push(v["params"].clone());
                    json!({"context": {"slot": 400_000_000u64}, "value": self.accounts})
                }
                _ => return ResponseTemplate::new(404),
            };
            ResponseTemplate::new(200)
                .set_body_json(json!({"jsonrpc": "2.0", "id": 1, "result": result}))
        }
    }

    fn fixture() -> (Addresses, Value) {
        let f: Value = serde_json::from_str(FIXTURES).unwrap();
        let i: Value = serde_json::from_str(INPUTS).unwrap();
        let copy = f["copies"][0]["copy"].clone();
        let name = f["copies"][0]["case"].as_str().unwrap();
        let case = i["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap();
        let a = sas::addresses(
            case["record"]["attester"].as_str().unwrap(),
            Some(case["claim_sha256"].as_str().unwrap()),
        )
        .unwrap();
        (a, copy)
    }

    async fn read(accounts: Vec<Value>, nodes: usize) -> (Result<ChainResult>, Vec<Value>) {
        read_with(accounts, nodes, false).await
    }

    async fn read_with(
        accounts: Vec<Value>,
        nodes: usize,
        strict_authority: bool,
    ) -> (Result<ChainResult>, Vec<Value>) {
        let node = Node {
            accounts,
            params: std::sync::Arc::default(),
        };
        let mut servers = Vec::new();
        for _ in 0..nodes {
            let s = MockServer::start().await;
            Mock::given(wiremock::matchers::method("POST"))
                .respond_with(node.clone())
                .mount(&s)
                .await;
            servers.push(s);
        }
        let eps: Vec<Endpoint> = servers
            .iter()
            .map(|s| Endpoint::parse(&s.uri()).unwrap())
            .collect();
        let (a, _) = fixture();
        let hash = code_hash();
        let r = read_sas(&SasRequest {
            cluster: &sas::CLUSTERS[0],
            endpoints: &eps,
            addresses: a,
            code_sha256: &hash,
            strict_authority,
        })
        .await;
        let p = node.params.lock().unwrap().clone();
        (r, p)
    }

    fn accounts(pd: &str, authority: Option<&str>, copy: &Value) -> Vec<Value> {
        vec![
            program(pd),
            program_data(authority),
            copy["credential"]["account"].clone(),
            copy["schema"]["account"].clone(),
            copy["attestation"]["account"].clone(),
        ]
    }

    fn status<'a>(r: &'a ChainResult, name: &str) -> &'a Check {
        r.checks.iter().find(|c| c.name == name).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_accounts_are_read_at_finalized_and_saved_as_the_documented_copy() {
        let (a, copy) = fixture();
        let auth = sas::CLUSTERS[0].upgrade_authority;
        let (r, params) = read(accounts(sas::PROGRAM_DATA, Some(auth), &copy), 2).await;
        let r = r.unwrap();
        // Exactly the five fixed addresses, base64, finalized.
        assert_eq!(params.len(), 2);
        let keys: Vec<&str> = params[0][0]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap())
            .collect();
        assert_eq!(
            keys,
            [
                sas::PROGRAM_ID.to_string(),
                sas::PROGRAM_DATA.to_string(),
                sas::encode_address(&a.credential),
                sas::encode_address(&a.schema),
                sas::encode_address(&a.attestation.unwrap()),
            ]
        );
        assert_eq!(
            params[0][1],
            json!({"encoding": "base64", "commitment": "finalized"})
        );
        for n in [
            "cluster",
            "program_code",
            "program_authority",
            "nodes",
            "chain_block",
        ] {
            assert_eq!(status(&r, n).status, Status::Pass, "{n}: {:?}", r.checks);
        }
        assert!(r.read.finalized && r.read.chain_id == 0);
        assert_eq!(r.read.cluster.as_deref(), Some("mainnet"));
        assert_eq!(r.read.endpoints[0].block, 400_000_000);
        let got = SasCopy::parse(&r.copy.unwrap()).unwrap();
        let want = SasCopy::parse(&serde_json::to_vec(&copy).unwrap()).unwrap();
        assert_eq!(got, want);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_upgrade_authority_and_the_program_pin_are_reported() {
        let (_, copy) = fixture();
        // One node, a new upgrade authority: warnings, not failures.
        let other = sas::CLUSTERS[1].upgrade_authority;
        let (r, _) = read(accounts(sas::PROGRAM_DATA, Some(other), &copy), 1).await;
        let r = r.unwrap();
        assert_eq!(status(&r, "program_authority").status, Status::Warn);
        assert_eq!(status(&r, "nodes").status, Status::Warn);
        assert!(r.copy.is_some());
        // No upgrade authority left: immutable.
        let (r, _) = read(accounts(sas::PROGRAM_DATA, None, &copy), 1).await;
        let r = r.unwrap();
        let p = status(&r, "program_authority");
        assert_eq!(p.status, Status::Pass);
        assert!(p.detail.contains("can no longer change"));
        // Redeployed to another program data account: fail, nothing read.
        let elsewhere = sas::encode_address(&a_key());
        let (r, _) = read(accounts(&elsewhere, None, &copy), 1).await;
        let r = r.unwrap();
        assert_eq!(status(&r, "program_code").status, Status::Fail);
        assert!(r.copy.is_none());
        // A missing attestation is a copy without one, for the offline check.
        let mut acc = accounts(sas::PROGRAM_DATA, None, &copy);
        acc[4] = Value::Null;
        let (r, _) = read(acc, 1).await;
        let got = SasCopy::parse(&r.unwrap().copy.unwrap()).unwrap();
        assert!(got.attestation.is_none() && got.credential.is_some());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn strict_authority_fails_only_a_changed_authority() {
        let (_, copy) = fixture();
        let pinned = sas::CLUSTERS[0].upgrade_authority;
        let other = sas::CLUSTERS[1].upgrade_authority;
        // Default: a changed authority warns (and the copy is still read).
        let (r, _) = read_with(accounts(sas::PROGRAM_DATA, Some(other), &copy), 2, false).await;
        let r = r.unwrap();
        let p = status(&r, "program_authority");
        assert_eq!(p.status, Status::Warn);
        assert!(p.detail.contains("--strict-authority"));
        assert!(r.copy.is_some());
        // --strict-authority: the same read fails the same named check, and
        // names both authorities. The other checks are unaffected, so a
        // report shows exactly one new failure.
        let (r, _) = read_with(accounts(sas::PROGRAM_DATA, Some(other), &copy), 2, true).await;
        let r = r.unwrap();
        let p = status(&r, "program_authority");
        assert_eq!(p.status, Status::Fail);
        assert!(p.detail.contains(other) && p.detail.contains(pinned));
        let failed: Vec<&str> = r
            .checks
            .iter()
            .filter(|c| c.status == Status::Fail)
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(failed, ["program_authority"]);
        assert_eq!(status(&r, "program_code").status, Status::Pass);
        // The pinned authority and an immutable program still pass.
        for auth in [Some(pinned), None] {
            let (r, _) = read_with(accounts(sas::PROGRAM_DATA, auth, &copy), 2, true).await;
            let r = r.unwrap();
            assert_eq!(status(&r, "program_authority").status, Status::Pass);
            assert!(!r.checks.iter().any(|c| c.status == Status::Fail));
        }
    }

    fn a_key() -> [u8; 32] {
        sas::credential_address(&[7; 32])
    }
}
