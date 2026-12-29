//! One selected execution and optional evidence index. No action file,
//! create, reconcile, or retry operation is accepted by this entry point.
use khor_host::peer::{
    PeerHost, Result,
    routing::tasks::{
        TaskAction, TaskReply,
        durable::{self, Run, TaskRef},
    },
};
use serde_json::{Value, json};

#[cfg(any(windows, test))]
pub(super) fn windows_command(args: &[String]) -> bool {
    matches!(
        (args.first().map(String::as_str), args.len()),
        (Some("terminal"), 8) | (Some("call"), 6) | (Some("result"), 7..=8)
    )
}

fn locator(args: &[String]) -> Result<(TaskRef, Option<usize>)> {
    if !(7..=8).contains(&args.len())
        || args[0] != "result"
        || args[5].len() > 4096
        || !durable::valid_id(&args[6])
    {
        return Err("invalid result arguments".into());
    }
    let task: TaskRef =
        serde_json::from_str(&args[5]).map_err(|_| "invalid task reference JSON")?;
    task.validate()?;
    if task.node != args[3] {
        return Err("task execution device mismatch".into());
    }
    let index = args
        .get(7)
        .map(|text| {
            text.parse::<usize>()
                .ok()
                .filter(|n| *n < durable::MAX_ARTIFACTS && n.to_string() == *text)
                .ok_or("invalid artifact index")
        })
        .transpose()?;
    Ok((task, index))
}

fn confirmed(reply: &TaskReply) -> Result<bool> {
    match reply.state.as_str() {
        "confirmed"
            if reply.value.is_some() && reply.request.is_none() && reply.error.is_none() =>
        {
            Ok(true)
        }
        "denied" | "unknown" | "rejected" if reply.value.is_none() && reply.request.is_none() => {
            Ok(false)
        }
        _ => Err("malformed task result response".into()),
    }
}

pub(super) async fn read(host: &PeerHost, args: &[String]) -> Result<Value> {
    let (task, index) = locator(args)?;
    let target = args[3].parse()?;
    let original = host.task_admission(target)?;
    let check = || -> Result<()> {
        if host.task_admission(target)? != original {
            return Err("reader pairing changed".into());
        }
        Ok(())
    };
    let endpoint = host.bind_address(args[2].parse()?).await?;
    let result = async {
        let client = host
            .routing_connect_address(&endpoint, target, args[4].parse()?)
            .await?;
        check()?;
        let reply = client
            .task(&TaskAction::Run {
                task: task.clone(),
                run: args[6].clone(),
            })
            .await;
        check()?;
        let mut output = json!({"run":reply});
        if confirmed(&reply)? {
            let run: Run = serde_json::from_value(reply.value.ok_or("missing run")?)
                .map_err(|_| "invalid run")?;
            if !run.matches(&task, &args[6]) {
                return Err("unexpected run".into());
            }
            if let Some(index) = index {
                let artifact = run
                    .artifacts
                    .get(index)
                    .ok_or("artifact index out of range")?;
                let body = client
                    .task(&TaskAction::Body {
                        reference: artifact.reference.clone(),
                    })
                    .await;
                if confirmed(&body)? && body.verified_artifact(artifact).is_none() {
                    return Err("unexpected artifact".into());
                }
                output["body"] = serde_json::to_value(body)?;
            }
        }
        Ok(output)
    }
    .await;
    endpoint.close().await;
    check()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_allows_exact_result_only() {
        let mut args = [
            "result",
            "identity",
            "relay",
            "node",
            "relay",
            r#"{"node":"node","store":"store","task":"task"}"#,
            "original",
        ]
        .map(String::from)
        .to_vec();
        assert!(windows_command(&args));
        assert_eq!(locator(&args).unwrap().1, None);
        for denied in [
            "init", "admin", "serve", "takeover", "start", "run", "body", "call",
        ] {
            let mut other = args.clone();
            other[0] = denied.into();
            assert!(!windows_command(&other));
            assert!(locator(&other).is_err());
        }
        args.push("0".into());
        assert!(windows_command(&args));
        assert_eq!(locator(&args).unwrap().1, Some(0));
        for (index, value) in [
            (3, "other"),
            (6, "a/b"),
            (7, "8"),
            (7, "-1"),
            (7, "+1"),
            (7, "filename"),
        ] {
            let mut invalid = args.clone();
            invalid[index] = value.into();
            assert!(locator(&invalid).is_err());
        }
        args.push("extra".into());
        assert!(!windows_command(&args));
    }

    #[test]
    fn unauthorized_responses_cannot_forward_hidden_data() {
        for state in ["denied", "rejected", "unknown"] {
            let mut reply = TaskReply {
                state: state.into(),
                request: None,
                value: None,
                error: None,
            };
            assert!(!confirmed(&reply).unwrap());
            reply.value = Some(json!({"bytes_base64":"cHJpdmF0ZQ=="}));
            assert!(confirmed(&reply).is_err());
        }
    }
}
