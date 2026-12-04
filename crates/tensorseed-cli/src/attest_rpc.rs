// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Tuned Chaos

//! The `--rpc` path of `check-attestation` for EAS: read the attestation
//! from one or more nodes the user names, then hand it to the same offline
//! check as a saved copy.
//!
//! What is read is fixed: the chain id, a block number for the tag asked
//! for, the code at the EAS address, optionally one transaction receipt,
//! and one `getAttestation` call, all at one block. The pure decoding lives
//! in `tensorseed-attest`; the network is only here and in [`crate::rpc`].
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
    let mut blocks = Vec::new();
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
            Ok(v) => Some(
                v.get("number")
                    .ok_or(RpcError::Malformed("the block has no number".into()))
                    .and_then(rpc::quantity)
                    .map_err(|e| node_err(ep, "block", &e))?,
            ),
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
    let n = blocks.iter().copied().min().context("no endpoint given")?;
    let at = json!(format!("0x{n:x}"));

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
    let read = ChainRead {
        chain_id: t.chain_id,
        contract: t.eas.clone(),
        block_tag: req.tag.into(),
        finalized: req.tag == "finalized",
        endpoints: eps
            .iter()
            .map(|e| EndpointRead {
                endpoint: e.label().into(),
                block: n,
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
    checks.push(if req.tag == "finalized" {
        check(
            "chain_block",
            Status::Pass,
            format!("read at finalized block {n}"),
        )
    } else {
        check(
            "chain_block",
            Status::Warn,
            format!(
                "read at the {} block {n}, which is not final; a reorganization could change the answer",
                req.tag
            ),
        )
    });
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
    Ok(ChainResult {
        copy: Some(copy),
        read,
        checks,
    })
}
