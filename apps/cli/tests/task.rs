use std::time::{Duration, SystemTime};

use khor_host::{Host, Node, Scope};
use khor_text_stats::TextStats;
use khor_workbench::{Task, TaskError};

fn setup(id: &str) -> (Node, Scope) {
    let mut node = Node::new(id);
    let scope = node.register::<TextStats>("doc").unwrap();
    assert!(node.grant("guest", &scope, SystemTime::now() + Duration::from_secs(60)));
    (node, scope)
}

fn task() -> Task {
    Task {
        goal: "Measure text".into(),
        capability: "text.stats".into(),
        input: "Hi".into(),
    }
}

#[test]
fn grants_require_a_live_local_capability_and_future_deadline() {
    let (mut a, scope) = setup("a");
    let (mut b, _) = setup("b");
    let until = SystemTime::now() + Duration::from_secs(60);
    assert!(!b.grant("other", &scope, until));
    assert!(!a.grant("other", &scope, SystemTime::UNIX_EPOCH));
    let unknown = Scope {
        resource: "unknown".into(),
        ..scope
    };
    assert!(!a.grant("other", &unknown, until));
}

#[test]
fn an_old_card_cannot_be_reused_by_another_principal_or_after_revocation() {
    let (node, scope) = setup("a");
    let mut host = Host::default();
    assert!(host.attach(node).is_ok());
    let guest = host.client("guest");
    let graph = guest.discover();
    let result = task().run(&graph, None, &guest).unwrap();
    assert_eq!(result.source, scope);
    assert_eq!(result.content, "lines=1 chars=2 bytes=2");

    let stranger = host.client("stranger");
    assert_eq!(
        task().run(&stranger.discover(), None, &stranger),
        Err(TaskError::NoCandidate)
    );
    assert_eq!(
        task().run(&graph, None, &stranger),
        Err(TaskError::AccessDenied)
    );

    let mut node = host.detach("a").unwrap();
    node.revoke("guest", &scope);
    assert!(host.attach(node).is_ok());
    let guest = host.client("guest");
    assert_eq!(
        task().run(&graph, None, &guest),
        Err(TaskError::AccessDenied)
    );
    assert_eq!(
        task().run(&guest.discover(), None, &guest),
        Err(TaskError::NoCandidate)
    );
}

#[test]
fn ambiguity_and_disconnect_never_redirect_input() {
    let mut host = Host::default();
    let (a, target) = setup("a");
    let (b, _) = setup("b");
    assert!(host.attach(a).is_ok());
    assert!(host.attach(b).is_ok());
    assert!(host.attach(Node::new("a")).is_err());

    let guest = host.client("guest");
    let graph = guest.discover();
    assert_eq!(
        task().run(&graph, None, &guest),
        Err(TaskError::ChooseTarget)
    );
    assert_eq!(
        task().run(&graph, Some(&target), &guest).unwrap().source,
        target
    );

    host.detach("a").unwrap();
    let guest = host.client("guest");
    assert_eq!(
        task().run(&graph, Some(&target), &guest),
        Err(TaskError::Unavailable)
    );
    assert_eq!(
        task().run(&guest.discover(), Some(&target), &guest),
        Err(TaskError::NoCandidate)
    );
}
