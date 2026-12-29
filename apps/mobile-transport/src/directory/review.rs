//! An authenticated Task authority supplies a single review at a time. This
//! interface cannot issue grants, create requests or dispatch operations.
use super::*;
use khor_host::peer::routing::tasks::{CoordinationAction, TaskAction, TaskReply};
use khor_workbench::durable::{
    APPROVAL_LIFETIME, ApprovalReview, Error, MAX_BODY, MAX_REVISIONS, ReviewOutcome, valid_digest,
    valid_id,
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Query {
    Inbox {
        after: Option<String>,
    },
    Status {
        manifest: String,
        request: String,
    },
    Answer {
        manifest: String,
        request: String,
        approve: bool,
    },
}

impl Query {
    fn action(&self) -> Result<TaskAction> {
        let action = match self {
            Query::Inbox { after } if after.as_deref().is_none_or(valid_digest) => {
                CoordinationAction::ApprovalInbox {
                    after: after.clone(),
                }
            }
            Query::Status { manifest, request }
                if valid_digest(manifest) && valid_digest(request) =>
            {
                CoordinationAction::ReviewStatus {
                    manifest: manifest.clone(),
                    request: request.clone(),
                    device: None,
                }
            }
            Query::Answer {
                manifest,
                request,
                approve,
            } if valid_digest(manifest) && valid_digest(request) => {
                CoordinationAction::ResolveReview {
                    manifest: manifest.clone(),
                    request: request.clone(),
                    approve: *approve,
                }
            }
            _ => return Err(Refused.into()),
        };
        Ok(TaskAction::Coordination { action })
    }

    fn response(&self, node: &str, reply: TaskReply) -> Result<Value> {
        let value = match (reply.state.as_str(), reply.error) {
            ("confirmed", None) => reply.value.ok_or("missing approval reply")?,
            ("denied", _) => return Ok(json!({"state":"denied"})),
            ("rejected", Some(Error::Unsupported)) => return Ok(json!({"state":"unsupported"})),
            ("rejected", Some(Error::Conflict | Error::Invalid)) => {
                return Ok(json!({"state":"rejected"}));
            }
            _ => return Ok(json!({"state":"unknown"})),
        };
        let row: ApprovalReview = match self {
            Query::Inbox { .. } => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Page {
                    entry: Value,
                }
                let page: Page = serde_json::from_value(value)?;
                if page.entry.is_null() {
                    return Ok(json!({"state":"confirmed","entry":null}));
                }
                serde_json::from_value(page.entry)?
            }
            _ => serde_json::from_value(value)?,
        };
        let exact = match self {
            Query::Inbox { after } => after.as_ref().is_none_or(|last| row.manifest > *last),
            Query::Status { request, manifest } => {
                row.request == *request && row.manifest == *manifest
            }
            Query::Answer {
                request,
                manifest,
                approve,
            } => {
                row.request == *request
                    && row.manifest == *manifest
                    && matches!(
                        (&row.outcome, approve),
                        (ReviewOutcome::Approved { .. }, true) | (ReviewOutcome::Declined, false)
                    )
            }
        };
        if !exact
            || row.artifact.task.node != node
            || row.artifact.task.validate().is_err()
            || !valid_id(&row.artifact.artifact)
            || row.target.validate().is_err()
            || row.target.node == node
            || ![
                &row.manifest,
                &row.request,
                &row.operation,
                &row.content_digest,
                &row.artifact.version,
            ]
            .iter()
            .all(|s| valid_digest(s))
            || row.checked_at >= row.until
            || row.until - row.checked_at > APPROVAL_LIFETIME
            || row.byte_len > MAX_BODY as u64
            || !(1..=MAX_REVISIONS).contains(&row.revision)
            || matches!(&row.outcome,ReviewOutcome::Approved{decision} if !valid_digest(decision))
            || matches!(row.outcome,ReviewOutcome::Declined if row.applicable)
        {
            return Err("approval mismatch".into());
        }
        Ok(json!({"state":"confirmed","entry":row}))
    }
}

pub(super) async fn inspect(
    host: PeerHost,
    node: DeviceId,
    bind: String,
    hint: String,
    query: Query,
) -> Result<Value> {
    let action = query.action()?;
    if !host.paired_ids()?.contains(&node.to_string()) {
        return Err(Refused.into());
    }
    let hint = hint.parse().map_err(|_| Refused)?;
    let endpoint = host
        .bind_address(bind.parse().map_err(|_| Refused)?)
        .await?;
    let result = async {
        let client = host.routing_connect_address(&endpoint, node, hint).await?;
        // The client preflights support, then sends the answer at most once.
        let reply = client.task(&action).await;
        client.close();
        query.response(&node.to_string(), reply)
    }
    .await;
    endpoint.close().await;
    result
}
