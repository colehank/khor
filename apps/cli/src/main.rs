//! Offline smoke test. Only user-supplied text is processed, entirely in memory.
use std::time::{Duration, SystemTime};

use khor_host::{Host, Node};
use khor_text_stats::TextStats;
use khor_workbench::Task;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: khor-cli demo [text]";
    if args.next().as_deref() != Some("demo") {
        return Err(usage.into());
    }
    let input = args.next().unwrap_or_else(|| "Hello, Khor!".into());
    if args.next().is_some() {
        return Err(usage.into());
    }

    let mut host = Host::default();
    let mut node = Node::new("demo-node");
    let scope = node
        .register::<TextStats>("document")
        .ok_or("duplicate capability")?;
    if !node.grant(
        "demo-user",
        &scope,
        SystemTime::now() + Duration::from_secs(60),
    ) {
        return Err("cannot grant the demo capability".into());
    }
    host.attach(node).map_err(|_| "duplicate node")?;

    let client = host.client("demo-user");
    let task = Task {
        goal: "Measure text".into(),
        capability: scope.capability,
        input,
    };
    let result = task
        .run(&client.discover(), None, &client)
        .map_err(|err| format!("task failed: {err:?}"))?;
    println!(
        "{} @ {}/{} → {}",
        result.goal, result.source.node, result.source.resource, result.content
    );
    Ok(())
}
