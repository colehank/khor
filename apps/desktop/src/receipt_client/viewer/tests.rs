use super::*;
use durable::{ArtifactKind, ArtifactRef, RunPhase};
use serde_json::json;

struct Lab {
    ui: Viewer,
    rx: mpsc::Receiver<Request>,
    now: Instant,
    run: Run,
    input: String,
}
impl Lab {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let target = PeerHost::initialize(&root.path().join("peer"))
            .unwrap()
            .id();
        let task = TaskRef {
            node: target.to_string(),
            store: "generation".into(),
            task: "task-a".into(),
        };
        let artifact = Artifact {
            reference: ArtifactRef {
                task: task.clone(),
                artifact: "proof".into(),
                version: durable::digest(b"version"),
            },
            run: "r-1".into(),
            task_revision: 2,
            input_version: durable::digest(b"in"),
            byte_len: 4,
            kind: ArtifactKind::TextReport,
        };
        let run = Run {
            id: artifact.run.clone(),
            task_revision: 2,
            input_version: artifact.input_version.clone(),
            executor: task.node.clone(),
            operation: "42".into(),
            phase: RunPhase::Completed,
            artifacts: vec![artifact],
        };
        assert!(run.matches(&task, "r-1"));
        let input = format!("{}\nr-1", serde_json::to_string(&task).unwrap());
        let (tx, rx) = mpsc::channel(1);
        Self {
            ui: Viewer::with_queue(target, tx),
            rx,
            run,
            input,
            now: Instant::now(),
        }
    }
    fn answer(&self, request: Request, display: Option<Result<Display, Failure>>) {
        assert_eq!(request.query.locator.run.as_ref(), Some(&self.run.id));
        assert!(
            request
                .response
                .send(Ok(Readout {
                    status: Status::Run(self.run.clone()),
                    progress_until: self.now + BUDGET,
                    activity: None,
                    display
                }))
                .is_ok()
        );
    }
    fn read(&mut self) {
        self.ui.lookup(&self.input, 1, self.now);
        let query = self.rx.try_recv().unwrap();
        assert!(query.query.body.is_none());
        assert!(!query.query.activity);
        self.answer(query, None);
        assert!(self.ui.tick(1, self.now));
        assert_eq!(self.ui.progress(self.now), Some(&self.run));
    }
    fn open(&mut self, duration: Option<Duration>) {
        self.read();
        self.ui.open_preview(&self.run.artifacts[0], 1, self.now);
        let query = self.rx.try_recv().unwrap();
        assert!(matches!(query.query.body, Some(Body::Open(_))));
        self.answer(
            query,
            Some(Ok(Display::Opened {
                text: "view".into(),
                visible_until: duration.map(|ttl| self.now + ttl),
            })),
        );
        assert!(self.ui.tick(1, self.now));
        assert_eq!(
            self.ui.preview(&self.run.artifacts[0], self.now),
            Some("view")
        );
    }
    fn next(&mut self) -> Request {
        self.now += REFRESH;
        self.ui.tick(1, self.now);
        self.rx.try_recv().unwrap()
    }
}

#[test]
fn mobile_handoff_is_a_locator_only() {
    let mut lab = Lab::new();
    let target = lab.ui.target;
    let parse = |s: &str| Locator::parse(s, target);
    let key = parse(&lab.input).unwrap();
    assert_eq!(parse(&lab.input.replace('\n', "  ")), Some(key.clone()));
    assert!(parse(&format!("{}\nextra", lab.input)).is_none());
    assert!(parse(&lab.input.replace("r-1", "r-1/../../")).is_none());
    assert!(parse(&lab.input.replace('{', r#"{"allow":true,"#)).is_none());
    assert!(parse(&lab.input.replace(&key.task.node, "different")).is_none());
    assert!(parse(&"x".repeat(2049)).is_none());
    lab.ui.lookup("invalid", 1, lab.now);
    assert!(lab.rx.try_recv().is_err());
    let mut forged = lab.run.clone();
    forged.artifacts[0].reference.task.task = "another".into();
    assert!(!forged.matches(&key.task, key.run.as_ref().unwrap()));
    assert!(!lab.run.matches(&key.task, "r-2"));
    assert!(!preview_text(b"\x1b[0m").contains('\x1b'));
    assert_eq!(preview_text("A\u{202e}B".as_bytes()), "AB");
}

#[test]
fn progress_does_not_extend_old_host_preview_or_restore_after_expiry() {
    let mut lab = Lab::new();
    lab.open(None);
    let query = lab.next();
    assert!(query.query.body.is_none());
    lab.answer(query, None);
    lab.ui.tick(1, lab.now);
    lab.now += PREVIEW - REFRESH;
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.preview.is_none());
    assert!(lab.ui.progress(lab.now).is_some());
    let mut current = Lab::new();
    current.open(Some(Duration::from_secs(3)));
    let check = current.next();
    assert!(matches!(check.query.body, Some(Body::Check(_))));
    current.now += Duration::from_secs(1);
    current.answer(check, Some(Ok(Display::Continued(current.now + BUDGET))));
    current.ui.tick(1, current.now);
    assert!(current.ui.preview.is_none());
}

#[test]
fn slow_open_uses_the_final_checks_and_cannot_outlive_them() {
    let mut lab = Lab::new();
    lab.read();
    let selected = lab.run.artifacts[0].clone();
    let click = lab.now;
    lab.ui.open_preview(&selected, 1, click);
    let open = lab.rx.try_recv().unwrap();
    // The final metadata requests are sent four seconds after the click.
    // Authenticated data first paints at +4439 ms. At +5021 ms we must
    // still see this result, but never past +9000 without fresh checks.
    let issued = click + Duration::from_secs(4);
    lab.now = issued;
    lab.answer(
        open,
        Some(Ok(Display::Opened {
            text: "view".into(),
            visible_until: Some(issued + BUDGET),
        })),
    );
    lab.now = click + Duration::from_millis(4439);
    assert!(lab.ui.tick(1, lab.now));
    lab.now = click + Duration::from_millis(5021);
    lab.ui.tick(1, lab.now);
    assert_eq!(lab.ui.preview(&selected, lab.now), Some("view"));
    let renewal = lab.rx.try_recv().unwrap();
    assert!(matches!(renewal.query.body, Some(Body::Check(_))));
    let next = lab.now + BUDGET;
    lab.answer(renewal, Some(Ok(Display::Continued(next))));
    lab.now = issued + BUDGET;
    lab.ui.tick(1, lab.now);
    assert_eq!(lab.ui.progress(lab.now), Some(&lab.run));
    assert!(lab.ui.preview(&selected, lab.now).is_none());
    assert!(lab.ui.notice().contains("到期"));
}

#[test]
fn late_open_cannot_reset_the_click_or_grant_deadline() {
    for (received, validity) in [(5, 6), (2, 1)] {
        let mut lab = Lab::new();
        lab.read();
        let selected = lab.run.artifacts[0].clone();
        lab.ui.open_preview(&selected, 1, lab.now);
        let open = lab.rx.try_recv().unwrap();
        lab.answer(
            open,
            Some(Ok(Display::Opened {
                text: "view".into(),
                visible_until: Some(lab.now + Duration::from_secs(validity)),
            })),
        );
        lab.now += Duration::from_secs(received);
        lab.ui.tick(1, lab.now);
        assert!(lab.ui.preview(&selected, lab.now).is_none());
        assert!(!lab.ui.notice().is_empty());
    }
}

#[test]
fn refresh_checks_only_and_revocation_hides_only_denied_material() {
    let mut lab = Lab::new();
    lab.open(Some(BUDGET));
    for _ in 0..4 {
        let previous = lab.ui.preview.as_ref().unwrap().until;
        let query = lab.next();
        assert!(matches!(query.query.body, Some(Body::Check(_))));
        assert!(!lab.ui.reading());
        lab.answer(query, Some(Ok(Display::Continued(lab.now + BUDGET))));
        assert!(!lab.ui.tick(1, lab.now), "stable refresh must not redraw");
        assert!(lab.ui.preview.as_ref().unwrap().until > previous);
    }
    let request = lab.next();
    lab.answer(request, Some(Err(Failure::Denied)));
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.preview.is_none());
    assert!(lab.ui.progress(lab.now).is_some());
    let progress = lab.next();
    assert!(progress.query.body.is_none());
    assert!(progress.response.send(Err(Failure::Denied)).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.progress(lab.now).is_none());
    assert!(!lab.ui.observing());
}

#[test]
fn transient_failure_single_flight_and_no_stale_replies_after_dismissal() {
    let mut lab = Lab::new();
    assert!(!lab.ui.tick(0, lab.now));
    lab.read();
    let first = lab.next();
    assert!(!lab.ui.tick(1, lab.now + Duration::from_secs(1)));
    assert!(lab.rx.try_recv().is_err());
    assert!(first.response.send(Err(Failure::Unavailable)).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.progress(lab.now).is_some());
    let late = lab.next();
    assert!(lab.ui.progress(lab.now).is_none());
    lab.ui.clear();
    assert!(late.response.send(Err(Failure::Unavailable)).is_err());
    assert!(!lab.ui.tick(1, lab.now + FOLLOW));
    assert!(lab.rx.try_recv().is_err());
    lab.ui.lookup(&lab.input, 1, lab.now);
    let stale = lab.rx.try_recv().unwrap();
    lab.ui.edited(2);
    assert!(stale.response.send(Err(Failure::Unavailable)).is_err());
    assert!(!lab.ui.observing());
    lab.read();
    lab.ui.tick(1, lab.now + FOLLOW);
    assert!(!lab.ui.observing() && lab.ui.progress(lab.now).is_none());
}

fn confirmed(value: serde_json::Value) -> TaskReply {
    TaskReply {
        state: "confirmed".into(),
        request: None,
        value: Some(value),
        error: None,
    }
}
#[test]
fn capability_requires_same_node_generation_and_strict_display_schema() {
    let lab = Lab::new();
    let artifact = &lab.run.artifacts[0];
    let task = &artifact.reference.task;
    let mut old = json!({"identity":{"node":task.node,"generation":task.store}});
    assert_eq!(supports_checks(confirmed(old.clone()), task), Ok(false));
    old["body_check"] = json!(true);
    assert_eq!(
        supports_checks(confirmed(old.clone()), task),
        Err(Failure::Invalid)
    );
    old["body_check"] = json!(1);
    assert_eq!(supports_checks(confirmed(old.clone()), task), Ok(true));
    assert_eq!(
        supports(confirmed(old.clone()), task, "task_activity"),
        Ok(false)
    );
    old["task_activity"] = json!("1");
    assert_eq!(
        supports(confirmed(old.clone()), task, "task_activity"),
        Err(Failure::Invalid)
    );
    old["task_activity"] = json!(1);
    assert_eq!(
        supports(confirmed(old.clone()), task, "task_activity"),
        Ok(true)
    );
    old["identity"]["generation"] = json!("new");
    assert_eq!(
        supports(confirmed(old.clone()), task, "task_activity"),
        Err(Failure::Invalid)
    );
    assert_eq!(supports_checks(confirmed(old), task), Err(Failure::Invalid));
    let mut body = json!({"reference":artifact.reference,"display_ms":1500});
    assert_eq!(
        duration(confirmed(body.clone()), artifact).unwrap(),
        Duration::from_millis(1500)
    );
    for invalid in [json!(0), json!(5001), json!("1000"), json!(null)] {
        body["display_ms"] = invalid;
        assert_eq!(
            duration(confirmed(body.clone()), artifact),
            Err(Failure::Invalid)
        );
    }
    body["display_ms"] = json!(500);
    body["bytes_base64"] = json!("cHJvb2Y=");
    assert_eq!(duration(confirmed(body), artifact), Err(Failure::Invalid));
}

#[test]
fn re_pairing_does_not_inherit_a_pinned_view() {
    let root = tempfile::tempdir().unwrap();
    let local = root.path().join("client");
    let host = PeerHost::initialize(&local).unwrap();
    let peer = PeerHost::initialize(&root.path().join("source"))
        .unwrap()
        .id();
    let settings = || {
        let mut params = Arguments::default();
        params
            .set("--receipt-node", peer.to_string().into())
            .unwrap();
        params
            .set("--receipt-identity", local.clone().into_os_string())
            .unwrap();
        params.set("--receipt-bind", "127.0.0.1:0".into()).unwrap();
        params.set("--receipt-hint", "127.0.0.1:1".into()).unwrap();
        params.finish()
    };
    assert!(settings().is_err());
    host.set_pair(peer, true).unwrap();
    let original = settings().unwrap().unwrap();
    assert!(original.check().is_ok());
    host.set_pair(peer, false).unwrap();
    host.set_pair(peer, true).unwrap();
    assert!(matches!(original.check(), Err(Failure::Changed)));
    assert!(settings().unwrap().unwrap().check().is_ok());
    std::fs::write(local.join("network.json"), "invalid").unwrap();
    assert!(settings().is_err());
}

mod activity;
mod context;

#[test]
fn qa_denial_proof_distinguishes_body_refusal_from_timeout_and_resets_on_new_read() {
    let mut lab = Lab::new();
    lab.read();
    for failure in [Failure::Unavailable, Failure::Denied] {
        lab.ui.open_preview(&lab.run.artifacts[0], 1, lab.now);
        assert!(!lab.ui.body_denied());
        let query = lab.rx.try_recv().unwrap();
        lab.answer(query, Some(Err(failure)));
        lab.ui.tick(1, lab.now);
        assert_eq!(lab.ui.body_denied(), failure == Failure::Denied);
        assert_eq!(lab.ui.progress(lab.now), Some(&lab.run));
    }
    let request = lab.next();
    assert!(request.response.send(Err(Failure::Unavailable)).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(!lab.ui.progress_denied());
    lab.now += Duration::from_millis(1);
    lab.ui.lookup(&lab.input, 1, lab.now);
    let request = lab.rx.try_recv().unwrap();
    assert!(request.response.send(Err(Failure::Denied)).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.progress_denied());
    lab.ui.clear();
    assert!(!lab.ui.body_denied() && !lab.ui.progress_denied());
}

#[test]
fn task_refusal_preserves_only_independently_confirmed_unexpired_discovery() {
    for discovery_first in [true, false] {
        let mut lab = Lab::new();
        lab.read();
        let (queue, mut discoveries) = mpsc::channel(1);
        lab.ui.discovery.queue = Some(queue);
        if discovery_first {
            lab.ui.discover(lab.now);
            assert!(
                discoveries
                    .try_recv()
                    .unwrap()
                    .reply
                    .send(Ok(Vec::new()))
                    .is_ok()
            );
            lab.ui.tick(1, lab.now);
            assert!(lab.ui.discovery_confirmed(lab.now));
        }
        let request = lab.next();
        assert!(request.response.send(Err(Failure::Denied)).is_ok());
        lab.ui.tick(1, lab.now);
        if !discovery_first {
            lab.ui.discover(lab.now);
            assert!(
                discoveries
                    .try_recv()
                    .unwrap()
                    .reply
                    .send(Ok(Vec::new()))
                    .is_ok()
            );
            lab.ui.tick(1, lab.now);
        }
        assert!(lab.ui.progress_denied());
        assert!(lab.ui.progress(lab.now).is_none());
        assert!(lab.ui.discovery_confirmed(lab.now));
        assert!(lab.ui.discovered(lab.now).is_empty());
        assert!(!lab.ui.discovery_confirmed(lab.now + BUDGET));
        lab.ui.clear();
        assert!(!lab.ui.discovery_confirmed(lab.now));
    }
}

#[test]
fn task_refusal_filters_its_row_without_forging_empty_proof_or_accepting_old_reply() {
    let mut lab = Lab::new();
    lab.read();
    let original = lab.run.artifacts[0].reference.task.clone();
    let mut other = original.clone();
    other.task = "task-z".into();
    let (queue, mut discoveries) = mpsc::channel(1);
    lab.ui.discovery.queue = Some(queue);
    lab.ui.discover(lab.now);
    let initial = discoveries.try_recv().unwrap();
    assert!(
        initial
            .reply
            .send(Ok(vec![original.clone(), other.clone()]))
            .is_ok()
    );
    lab.ui.tick(1, lab.now);
    let request = lab.next();
    let stale = discoveries.try_recv().unwrap();
    assert!(request.response.send(Err(Failure::Denied)).is_ok());
    lab.ui.tick(1, lab.now);
    assert_eq!(lab.ui.discovered(lab.now), std::slice::from_ref(&other));
    assert!(
        !lab.ui.discovery_confirmed(lab.now),
        "local filtering is not a new server-confirmed page"
    );
    assert!(stale.reply.send(Ok(vec![original, other.clone()])).is_err());
    let fresh = discoveries.try_recv().unwrap();
    assert!(fresh.reply.send(Ok(vec![other.clone()])).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.discovery_confirmed(lab.now));
    assert_eq!(lab.ui.discovered(lab.now), &[other]);
}

#[test]
fn changed_local_authority_still_discards_discovery_and_its_pending_reply() {
    let mut lab = Lab::new();
    lab.read();
    let (queue, mut discoveries) = mpsc::channel(1);
    lab.ui.discovery.queue = Some(queue);
    lab.ui.discover(lab.now);
    let discovery = discoveries.try_recv().unwrap();
    let request = lab.next();
    assert!(request.response.send(Err(Failure::Changed)).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(discovery.reply.send(Ok(Vec::new())).is_err());
    assert!(!lab.ui.discovery_confirmed(lab.now));
    assert!(lab.ui.progress(lab.now).is_none());
}

#[test]
fn task_refusal_cannot_accept_a_pre_refusal_page_even_when_no_page_was_visible() {
    let mut lab = Lab::new();
    lab.read();
    let original = lab.run.artifacts[0].reference.task.clone();
    let (queue, mut discoveries) = mpsc::channel(1);
    lab.ui.discovery.queue = Some(queue);
    lab.ui.discover(lab.now);
    let old = discoveries.try_recv().unwrap();
    let request = lab.next();
    assert!(request.response.send(Err(Failure::Denied)).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(old.reply.send(Ok(vec![original])).is_err());
    assert!(!lab.ui.discovery_confirmed(lab.now));
    let fresh = discoveries.try_recv().unwrap();
    assert!(fresh.reply.send(Ok(Vec::new())).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.progress_denied() && lab.ui.discovery_confirmed(lab.now));
    assert!(lab.ui.discovered(lab.now).is_empty());
}

#[test]
fn filtering_the_only_refused_task_is_not_a_confirmed_empty_page() {
    let mut lab = Lab::new();
    lab.read();
    let original = lab.run.artifacts[0].reference.task.clone();
    let (queue, mut discoveries) = mpsc::channel(1);
    lab.ui.discovery.queue = Some(queue);
    lab.ui.discover(lab.now);
    assert!(
        discoveries
            .try_recv()
            .unwrap()
            .reply
            .send(Ok(vec![original]))
            .is_ok()
    );
    lab.ui.tick(1, lab.now);
    let request = lab.next();
    let old = discoveries.try_recv().unwrap();
    assert!(request.response.send(Err(Failure::Denied)).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.discovered(lab.now).is_empty());
    assert!(!lab.ui.discovery_confirmed(lab.now));
    assert!(old.reply.send(Ok(Vec::new())).is_err());
    let fresh = discoveries.try_recv().unwrap();
    assert!(fresh.reply.send(Ok(Vec::new())).is_ok());
    lab.ui.tick(1, lab.now);
    assert!(lab.ui.discovery_confirmed(lab.now));
}
