//! Foreground Read-only carrier experiment. Not a path/ACK selector.
use super::*;
use crate::peer::peer_relay::{self, RelayedTerminal};
use khor_network::p2p::{BusinessReplyInfo, RouteEvidence, TransportInfo};
use tokio::sync::{mpsc, oneshot};
mod decision;
#[cfg(test)]
mod history;
#[cfg(test)]
use decision::eligible;
const SLOW: Duration = Duration::from_millis(200);
const PREPARE: Duration = Duration::from_millis(750);
const READ: Duration = Duration::from_millis(500);
const EPISODE: Duration = Duration::from_secs(8);
const COOLDOWN: Duration = Duration::from_secs(60);
const FRESH_US: u64 = 2_000_000;

fn preparation_deadline(started: Instant, operation: Instant, authority: Instant) -> Instant {
    operation.min(started + PREPARE).min(authority)
}
fn preparation_open(now: Instant, deadline: Instant) -> bool {
    now < deadline
}

#[derive(Clone, PartialEq, Eq)]
struct Context {
    source: String,
    target: String,
    session: String,
    generation: String,
    attachment: String,
    grant: String,
    epoch: Option<String>,
    writer: bool,
    writable: bool,
    connection: usize,
    route: u64,
    middle: String,
    forwarding: String,
    hint: String,
}
impl Context {
    fn of(primary: &TerminalClient, plan: &SinglePeerFallback) -> Option<Self> {
        if !primary.read_candidate_lease_supported || primary.connection.close_reason().is_some() {
            return None;
        }
        let lease = primary.lease.lock().ok()?;
        if lease
            .as_ref()
            .is_none_or(|lease| Instant::now() >= lease.deadline)
        {
            return None;
        }
        drop(lease);
        let binding = primary.recovery_binding().ok()?;
        let recovery = primary.connection.recovery_snapshot()?;
        if recovery.route_state != "fresh" {
            return None;
        }
        Some(Self {
            source: binding.subject.to_string(),
            target: binding.target.to_string(),
            session: binding.scope.session,
            generation: binding.scope.generation,
            attachment: binding.scope.attachment,
            grant: binding.grant,
            epoch: binding.write_epoch,
            writer: binding.write_view,
            writable: binding.writable,
            connection: primary.connection.stable_id(),
            route: recovery.route_generation?,
            middle: plan.middle.clone(),
            forwarding: plan.grant.clone(),
            hint: plan.hint.clone(),
        })
    }
    fn scope(&self) -> Scope {
        Scope {
            session: self.session.clone(),
            generation: self.generation.clone(),
            attachment: self.attachment.clone(),
        }
    }
}
fn output(reply: &Reply, cursor: u64) -> bool {
    reply.ok
        && serde_json::from_value::<local::Output>(reply.value.clone()).is_ok_and(|v| {
            !v.gap && v.start == cursor && v.next.checked_sub(cursor) == Some(v.bytes.len() as u64)
        })
}
fn trace(stage: &'static str) {
    if std::env::var("KHOR_DIAG_TRACE").is_ok_and(|v| v == "1") {
        eprintln!("{}", json!({"read_choice":{"stage":stage}}));
    }
}
struct Answer {
    reply: Reply,
    diagnostics: TransportInfo,
    route: RouteEvidence,
}
struct Pair {
    primary: BusinessReplyInfo,
    candidate: BusinessReplyInfo,
}
enum Work {
    Probe {
        cursor: u64,
        primary: BusinessReplyInfo,
        deadline: Instant,
    },
    Read {
        cursor: u64,
        deadline: Instant,
        answer: oneshot::Sender<Result<Answer>>,
    },
}
enum Event {
    Prepared,
    Pair(Pair),
    Failed,
}
struct Episode {
    context: Context,
    started: Instant,
    marker: u64,
    work: mpsc::Sender<Work>,
    events: mpsc::Receiver<Event>,
    task: tokio::task::JoinHandle<()>,
    ready: bool,
    pending: bool,
    probes: u8,
    pairs: Vec<Pair>,
    selected: bool,
}
impl Drop for Episode {
    fn drop(&mut self) {
        self.task.abort();
        trace("candidate_worker_abort_requested");
    }
}
#[derive(Default)]
pub(super) struct Choice {
    pub enabled: bool,
    slow: std::collections::VecDeque<Instant>,
    context: Option<Context>,
    episode: Option<Episode>,
    last_episode: Option<Instant>,
    last: Option<(TransportInfo, RouteEvidence)>,
}
impl Choice {
    pub fn reset(&mut self) {
        if self.episode.take().is_some() {
            trace("invalidated");
        }
        self.slow.clear();
        self.context = None;
        self.last = None;
    }
    fn valid(&self, primary: &TerminalClient, plan: &SinglePeerFallback) -> bool {
        self.enabled
            && Context::of(primary, plan).as_ref() == self.context.as_ref()
            && self.episode.as_ref().is_some_and(|e| {
                e.selected && e.started.elapsed() < EPISODE && !e.task.is_finished()
            })
    }
    pub fn diagnostics(
        &self,
        primary: &TerminalClient,
        plan: &SinglePeerFallback,
    ) -> Option<TransportInfo> {
        self.valid(primary, plan)
            .then(|| self.last.as_ref().map(|v| v.0.clone()))
            .flatten()
    }
    pub fn route(
        &self,
        primary: &TerminalClient,
        plan: &SinglePeerFallback,
    ) -> Option<RouteEvidence> {
        self.valid(primary, plan)
            .then(|| self.last.as_ref().map(|v| v.1.clone()))
            .flatten()
    }
    fn poll(&mut self, context: &Context) {
        if self.context.as_ref() != Some(context) {
            if let Some(episode) = &self.episode {
                decision::observe_end(
                    decision::End::ContextChanged,
                    episode.pairs.len(),
                    episode.started.elapsed(),
                );
            }
            self.reset();
            self.context = Some(context.clone());
        }
        let Some(episode) = self.episode.as_mut() else {
            return;
        };
        if episode.context != *context
            || episode.started.elapsed() >= EPISODE
            || episode.task.is_finished()
        {
            let reason = if episode.context != *context {
                decision::End::ContextChanged
            } else if episode.started.elapsed() >= EPISODE {
                decision::End::EpisodeExpired
            } else {
                decision::End::WorkerFinished
            };
            decision::observe_end(reason, episode.pairs.len(), episode.started.elapsed());
            self.reset();
            return;
        }
        while let Ok(event) = episode.events.try_recv() {
            match event {
                Event::Prepared => episode.ready = true,
                Event::Pair(pair) => {
                    episode.pending = false;
                    if episode.pairs.len() < 3 {
                        episode.pairs.push(pair);
                    }
                }
                Event::Failed => {
                    self.reset();
                    return;
                }
            }
        }
        if !episode.selected {
            let now = business_evidence::timestamp();
            let elapsed = episode.started.elapsed();
            let result = decision::decision(&episode.pairs, episode.marker, now, elapsed);
            decision::observe_gate(result, episode.pairs.len(), episode.marker, now, elapsed);
            if result == decision::Decision::Eligible {
                episode.selected = true;
                trace("selected_read_only");
            }
        }
    }
    pub async fn selected_read(
        &mut self,
        primary: &TerminalClient,
        plan: &SinglePeerFallback,
        cursor: u64,
        deadline: Instant,
    ) -> Option<Result<Reply>> {
        self.last = None;
        if !self.enabled {
            return None;
        }
        let Some(context) = Context::of(primary, plan) else {
            self.reset();
            return None;
        };
        self.poll(&context);
        let episode = self.episode.as_ref()?;
        if !episode.selected {
            return None;
        }
        let until = deadline
            .min(Instant::now() + READ)
            .min(episode.started + EPISODE);
        if Instant::now() >= until {
            self.reset();
            return None;
        }
        let (send, receive) = oneshot::channel();
        if episode
            .work
            .try_send(Work::Read {
                cursor,
                deadline: until,
                answer: send,
            })
            .is_err()
        {
            self.reset();
            return None;
        }
        let answer = tokio::select! {biased;
            _=primary.connection.closed()=>None,
            value=tokio::time::timeout_at(until.into(),receive)=>match value {Ok(Ok(Ok(value)))=>Some(value),_=>None},
        };
        if Context::of(primary, plan).as_ref() != Some(&context) || Instant::now() >= deadline {
            self.reset();
            return None;
        }
        match answer {
            Some(answer) if output(&answer.reply, cursor) => {
                self.last = Some((answer.diagnostics, answer.route));
                Some(Ok(answer.reply))
            }
            _ => {
                self.reset();
                None
            }
        }
    }
    pub fn observe(
        &mut self,
        primary: &TerminalClient,
        plan: &SinglePeerFallback,
        endpoint: Arc<DirectEndpoint>,
        cursor: u64,
        deadline: Instant,
        reply: &Reply,
    ) {
        self.last = None;
        if !self.enabled {
            return;
        }
        let Some(context) = Context::of(primary, plan) else {
            decision::observe_trigger(
                if primary.read_candidate_lease_supported {
                    decision::Trigger::ContextUnavailable
                } else {
                    decision::Trigger::CapabilityUnsupported
                },
                None,
                self.slow.len(),
                None,
            );
            self.reset();
            return;
        };
        self.poll(&context);
        if !output(reply, cursor) {
            self.reset();
            return;
        }
        let Some(sample) = primary.diagnostics().business_reply else {
            self.reset();
            return;
        };
        if sample.operation != "read" {
            self.reset();
            return;
        }
        if let Some(episode) = self.episode.as_mut() {
            if episode.ready
                && !episode.pending
                && !episode.selected
                && episode.probes < 3
                && sample.request_started_us >= episode.marker
                && Instant::now() < deadline
                && episode
                    .work
                    .try_send(Work::Probe {
                        cursor,
                        primary: sample,
                        deadline,
                    })
                    .is_ok()
            {
                episode.pending = true;
                episode.probes += 1;
            }
            return;
        }
        if sample
            .completed_us
            .saturating_sub(sample.request_started_us)
            < SLOW.as_micros() as u64
        {
            decision::observe_trigger(
                decision::Trigger::PrimaryFast,
                Some(
                    sample
                        .completed_us
                        .saturating_sub(sample.request_started_us),
                ),
                0,
                None,
            );
            self.slow.clear();
            return;
        }
        let now = Instant::now();
        let previous = self
            .slow
            .back()
            .map(|at| now.saturating_duration_since(*at));
        self.slow
            .retain(|at| now.saturating_duration_since(*at) <= Duration::from_secs(2));
        self.slow.push_back(now);
        while self.slow.len() > 2 {
            self.slow.pop_front();
        }
        if self.slow.len() != 2
            || self
                .last_episode
                .is_some_and(|at| now.saturating_duration_since(at) < COOLDOWN)
            || now >= deadline
        {
            let reason = if now >= deadline {
                decision::Trigger::OriginalDeadline
            } else if self
                .last_episode
                .is_some_and(|at| now.saturating_duration_since(at) < COOLDOWN)
            {
                decision::Trigger::Cooldown
            } else if previous.is_some_and(|gap| gap > Duration::from_secs(2)) {
                decision::Trigger::WindowLost
            } else {
                decision::Trigger::WaitingTwoSlowReads
            };
            decision::observe_trigger(
                reason,
                Some(
                    sample
                        .completed_us
                        .saturating_sub(sample.request_started_us),
                ),
                self.slow.len(),
                previous,
            );
            return;
        }
        self.last_episode = Some(now);
        self.slow.clear();
        let Some(authority_until) = primary
            .lease
            .lock()
            .ok()
            .and_then(|lease| lease.as_ref().map(|lease| lease.deadline))
        else {
            self.reset();
            return;
        };
        let marker = business_evidence::timestamp();
        let (work, requests) = mpsc::channel(1);
        let (events, answers) = mpsc::channel(1);
        let task = tokio::spawn(worker(
            WorkerStart {
                host: primary.host.clone(),
                endpoint,
                primary: (*primary.connection).clone(),
                context: context.clone(),
                started: now,
                authority_until,
                deadline,
            },
            requests,
            events,
        ));
        self.episode = Some(Episode {
            context,
            started: now,
            marker,
            work,
            events: answers,
            task,
            ready: false,
            pending: false,
            probes: 0,
            pairs: Vec::with_capacity(3),
            selected: false,
        });
        trace("episode_started");
    }
}

async fn read(flow: &mut RelayedTerminal, cursor: u64, deadline: Instant) -> Result<Answer> {
    if Instant::now() >= deadline {
        return error("read candidate deadline");
    }
    let reply = flow
        .client()
        .act_observed_without_redial(
            Action::Read { cursor },
            deadline,
            false,
            None,
            ClientStep::Normal,
        )
        .await?;
    if !output(&reply, cursor) {
        return error("read candidate output mismatch");
    }
    Ok(Answer {
        reply,
        diagnostics: flow.client_ref().diagnostics(),
        route: flow.client_ref().route_evidence(),
    })
}
// Frozen ownership and authority at the single episode decision. Channel
// capacity and later per-Read deadlines remain independent runtime controls.
struct WorkerStart {
    host: PeerHost,
    endpoint: Arc<DirectEndpoint>,
    primary: khor_network::p2p::Connection,
    context: Context,
    started: Instant,
    authority_until: Instant,
    deadline: Instant,
}
async fn worker(start: WorkerStart, mut work: mpsc::Receiver<Work>, events: mpsc::Sender<Event>) {
    // Declared before the owned flow, so this runs after flow/connection drops.
    // Retirement of carrier IO/slots remains separate and is not certified here.
    struct Dropped;
    impl Drop for Dropped {
        fn drop(&mut self) {
            trace("candidate_worker_dropped");
        }
    }
    let _dropped = Dropped;
    let WorkerStart {
        host,
        endpoint,
        primary,
        context,
        started,
        authority_until,
        deadline,
    } = start;
    let prepare_deadline = preparation_deadline(started, deadline, authority_until);
    let lease_until = deadline
        .min(authority_until)
        .min(started + EPISODE)
        .min(Instant::now() + Duration::from_millis(peer_relay::read_lease::MAX_MS));
    let prepare = super::fallback::candidate_within_deadline(prepare_deadline.into(), || async {
        if !preparation_open(Instant::now(), prepare_deadline) {
            return error("read candidate preparation expired");
        }
        let mut flow = host
            .terminal_via_with_options(
                &endpoint,
                context.middle.parse()?,
                context.hint.parse()?,
                &context.forwarding,
                peer_relay::Scope {
                    source: context.source.clone(),
                    target: context.target.clone(),
                    session: context.session.clone(),
                    generation: context.generation.clone(),
                },
                peer_relay::ConnectOptions {
                    diagnostics: None,
                    prefetch_initial: false,
                },
            )
            .await?;
        // A late carrier result must not start Attach/sentinel work under an
        // authority interval that was valid only at the episode decision.
        if !preparation_open(Instant::now(), prepare_deadline) {
            return error("read candidate preparation expired");
        }
        let (reply, confirmed_until) = flow
            .client()
            .attach_read_candidate(context.scope(), prepare_deadline, lease_until)
            .await?;
        if !preparation_open(Instant::now(), prepare_deadline) {
            return error("read candidate preparation expired");
        }
        if !reply.ok
            || flow.client_ref().write_view
            || flow.client_ref().grant.as_deref() != Some(context.grant.as_str())
        {
            return error("read candidate authority mismatch");
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>((flow, confirmed_until))
    });
    let prepared = tokio::select! {biased;
        _=primary.closed()=>None,
        result=tokio::time::timeout_at(prepare_deadline.into(),prepare)=>match result {Ok(Ok(flow))=>Some(flow),_=>None},
    };
    let Some((mut flow, confirmed_until)) = prepared else {
        let _ = events.try_send(Event::Failed);
        return;
    };
    if !preparation_open(Instant::now(), prepare_deadline) {
        let _ = events.try_send(Event::Failed);
        return;
    }
    if events.try_send(Event::Prepared).is_err() {
        return;
    }
    trace("candidate_prepared_read_only");
    let expires = (started + EPISODE)
        .min(authority_until)
        .min(confirmed_until);
    let mut probes = 0;
    loop {
        let outer = flow.outer_connection();
        let request = tokio::select! {biased;
            _=primary.closed()=>return,
            _=outer.closed()=>return,
            _=tokio::time::sleep_until(expires.into())=>return,
            value=work.recv()=>match value {Some(value)=>value,None=>return},
        };
        let (cursor, deadline) = match &request {
            Work::Probe {
                cursor, deadline, ..
            }
            | Work::Read {
                cursor, deadline, ..
            } => (*cursor, *deadline),
        };
        let until = deadline.min(Instant::now() + READ).min(expires);
        let answer = tokio::select! {biased;
            _=primary.closed()=>None,
            _=outer.closed()=>None,
            result=tokio::time::timeout_at(until.into(),read(&mut flow,cursor,until))=>match result {Ok(Ok(answer))=>Some(answer),_=>None},
        };
        match request {
            Work::Probe { primary, .. } => {
                probes += 1;
                let Some(answer) = answer else {
                    let _ = events.try_send(Event::Failed);
                    return;
                };
                let Some(candidate) = answer.diagnostics.business_reply else {
                    let _ = events.try_send(Event::Failed);
                    return;
                };
                if std::env::var("KHOR_DIAG_TRACE").is_ok_and(|v| v == "1") {
                    eprintln!(
                        "{}",
                        json!({"read_choice_sample": {
                            "primary_us": primary.completed_us.saturating_sub(primary.request_started_us),
                            "candidate_us": candidate.completed_us.saturating_sub(candidate.request_started_us),
                            "primary_issued_us": primary.request_started_us,
                            "candidate_issued_us": candidate.request_started_us,
                            "primary_completed_us": primary.completed_us,
                            "candidate_completed_us": candidate.completed_us
                        }})
                    );
                }
                if probes > 3
                    || events
                        .try_send(Event::Pair(Pair { primary, candidate }))
                        .is_err()
                {
                    return;
                }
                trace("candidate_read_measured");
            }
            Work::Read { answer: send, .. } => match answer {
                Some(answer) => {
                    let _ = send.send(Ok(answer));
                }
                None => {
                    let _ = send.send(error("read candidate unavailable"));
                    return;
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(start: u64, cost: u64) -> BusinessReplyInfo {
        BusinessReplyInfo {
            connection_type: "synthetic",
            operation: "read",
            connection_generation: 0,
            completed_sample: 1,
            request_started_us: start,
            completed_us: start + cost,
            observed_at_us: start + cost,
        }
    }
    fn pairs() -> Vec<Pair> {
        (0..3)
            .map(|i| {
                let start = 1_200_000 + i * 400_000;
                Pair {
                    primary: sample(start, 300_000),
                    candidate: sample(start + 300_000, 80_000),
                }
            })
            .collect()
    }
    #[test]
    fn production_gate_requires_three_recent_post_decision_material_wins() {
        assert!(eligible(
            &pairs(),
            1_000_000,
            3_100_000,
            Duration::from_millis(2100)
        ));
        assert!(!eligible(
            &pairs()[..2],
            1_000_000,
            3_100_000,
            Duration::from_millis(2100)
        ));
        assert!(!eligible(
            &pairs(),
            1_000_000,
            3_100_000,
            Duration::from_millis(1999)
        ));
        assert!(!eligible(&pairs(), 1_000_000, 3_100_000, EPISODE));
        assert!(!eligible(
            &pairs(),
            1_000_000,
            5_000_001,
            Duration::from_millis(2100)
        ));
        let mut old = pairs();
        old[0].candidate.request_started_us = 999_999;
        assert!(!eligible(
            &old,
            1_000_000,
            3_100_000,
            Duration::from_millis(2100)
        ));
        let mut input = pairs();
        input[0].candidate.operation = "input";
        assert!(!eligible(
            &input,
            1_000_000,
            3_100_000,
            Duration::from_millis(2100)
        ));
        let mut jitter = pairs();
        jitter[2].candidate.completed_us += 80_000;
        assert!(!eligible(
            &jitter,
            1_000_000,
            3_100_000,
            Duration::from_millis(2100)
        ));
        let mut near = pairs();
        for p in &mut near {
            p.candidate.completed_us = p.candidate.request_started_us + 290_000;
        }
        assert!(!eligible(
            &near,
            1_000_000,
            3_100_000,
            Duration::from_millis(2100)
        ));
    }
    #[test]
    fn observed_rejection_is_the_actual_production_gate() {
        let mut rows = pairs();
        assert!(matches!(
            decision::decision(&rows, 1_000_000, 3_100_000, Duration::from_millis(2100)),
            decision::Decision::Eligible
        ));
        rows[2].candidate.completed_us += 80_000;
        assert!(matches!(
            decision::decision(&rows, 1_000_000, 3_100_000, Duration::from_millis(2100)),
            decision::Decision::Unstable
        ));
        assert!(!eligible(
            &rows,
            1_000_000,
            3_100_000,
            Duration::from_millis(2100)
        ));
        let mut rows = pairs();
        rows[0].candidate.completed_us = rows[0].candidate.request_started_us + 290_000;
        assert!(matches!(
            decision::decision(&rows, 1_000_000, 3_100_000, Duration::from_millis(2100)),
            decision::Decision::InsufficientGain
        ));
    }
    #[test]
    fn probe_data_cannot_skip_a_user_cursor_or_hide_a_gap() {
        let reply = |value| Reply {
            version: VERSION,
            node: "synthetic".into(),
            subject: "synthetic".into(),
            ok: true,
            value,
        };
        let data = json!({"start":7,"next":8,"bytes":[65],"gap":false,"exited":false});
        assert!(output(&reply(data.clone()), 7));
        assert!(!output(&reply(data.clone()), 6));
        let mut gap = data.clone();
        gap["gap"] = json!(true);
        assert!(!output(&reply(gap), 7));
        let mut skip = data;
        skip["next"] = json!(9);
        assert!(!output(&reply(skip), 7));
        assert!(!output(&reply(json!({})), 7));
    }
    #[test]
    fn explicit_opt_in_and_cooldown_survive_invalidation() {
        let mut choice = Choice::default();
        assert!(!choice.enabled);
        choice.enabled = true;
        let started = Instant::now();
        choice.last_episode = Some(started);
        choice.slow.push_back(started);
        choice.reset();
        assert!(choice.enabled);
        assert!(choice.slow.is_empty());
        assert_eq!(choice.last_episode, Some(started));
    }
    fn context() -> Context {
        Context {
            source: "a".into(),
            target: "b".into(),
            session: "s".into(),
            generation: "g".into(),
            attachment: "v".into(),
            grant: "t".into(),
            epoch: Some("e".into()),
            writer: true,
            writable: true,
            connection: 1,
            route: 1,
            middle: "m".into(),
            forwarding: "f".into(),
            hint: "127.0.0.1:1".into(),
        }
    }
    #[tokio::test]
    async fn context_changes_abort_owned_work_and_reject_old_completion() {
        let changes: &[fn(&mut Context)] = &[
            |v| v.source = "other".into(),
            |v| v.target = "other".into(),
            |v| v.session = "other".into(),
            |v| v.generation = "other".into(),
            |v| v.attachment = "other".into(),
            |v| v.grant = "other".into(),
            |v| v.epoch = None,
            |v| v.writer = false,
            |v| v.writable = false,
            |v| v.connection += 1,
            |v| v.route += 1,
            |v| v.middle = "other".into(),
            |v| v.forwarding = "other".into(),
            |v| v.hint = "127.0.0.1:2".into(),
        ];
        for change in changes {
            let original = context();
            let mut changed = original.clone();
            change(&mut changed);
            let task = tokio::spawn(std::future::pending::<()>());
            let aborted = task.abort_handle();
            let (work, _) = mpsc::channel(1);
            let (old, events) = mpsc::channel(1);
            let started = Instant::now();
            let mut choice = Choice {
                enabled: true,
                context: Some(original.clone()),
                last_episode: Some(started),
                episode: Some(Episode {
                    context: original,
                    started,
                    marker: 1,
                    work,
                    events,
                    task,
                    ready: true,
                    pending: true,
                    probes: 1,
                    pairs: Vec::new(),
                    selected: false,
                }),
                ..Default::default()
            };
            choice.poll(&changed);
            assert!(choice.episode.is_none());
            assert_eq!(choice.last_episode, Some(started));
            assert!(old.try_send(Event::Failed).is_err());
            tokio::task::yield_now().await;
            assert!(aborted.is_finished());
        }
    }
    #[tokio::test(start_paused = true)]
    async fn preparation_expired_authority_never_polls_factory() {
        let now = tokio::time::Instant::now();
        let calls = std::cell::Cell::new(0);
        let until =
            preparation_deadline(now.into_std(), (now + REQUEST).into_std(), now.into_std());
        let result = super::super::fallback::candidate_within_deadline(until.into(), || {
            calls.set(calls.get() + 1);
            async { Ok(()) }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(calls.get(), 0);
    }
    #[tokio::test(start_paused = true)]
    async fn preparation_pending_is_cancelled_at_frozen_authority() {
        let now = tokio::time::Instant::now();
        let authority = now + Duration::from_millis(10);
        let until = preparation_deadline(
            now.into_std(),
            (now + REQUEST).into_std(),
            authority.into_std(),
        );
        let result = super::super::fallback::candidate_within_deadline(until.into(), || {
            std::future::pending::<Result<()>>()
        })
        .await;
        assert!(result.is_err());
        assert_eq!(tokio::time::Instant::now() - now, Duration::from_millis(10));
    }
    #[tokio::test(start_paused = true)]
    async fn preparation_result_at_authority_expiry_is_not_ready() {
        let now = tokio::time::Instant::now();
        let authority = now + Duration::from_millis(10);
        let until = preparation_deadline(
            now.into_std(),
            (now + REQUEST).into_std(),
            authority.into_std(),
        );
        let result = super::super::fallback::candidate_within_deadline(until.into(), || async {
            tokio::time::sleep_until(authority).await;
            Ok(())
        })
        .await;
        assert!(result.is_err());
    }
    #[test]
    fn preparation_stage_boundary_is_strict() {
        let now = Instant::now();
        assert!(preparation_open(now, now + Duration::from_nanos(1)));
        assert!(!preparation_open(now, now));
        assert!(!preparation_open(now + Duration::from_nanos(1), now));
    }
    #[test]
    fn preparation_keeps_earliest_existing_budget() {
        let now = Instant::now();
        assert_eq!(
            preparation_deadline(now, now + REQUEST, now + REQUEST),
            now + PREPARE
        );
        assert_eq!(
            preparation_deadline(
                now,
                now + Duration::from_millis(5),
                now + Duration::from_millis(10)
            ),
            now + Duration::from_millis(5)
        );
    }
    #[test]
    fn fixed_caps_are_not_silently_raised() {
        assert_eq!(PREPARE, Duration::from_millis(750));
        assert_eq!(READ, Duration::from_millis(500));
        assert_eq!(EPISODE, Duration::from_secs(8));
        assert_eq!(COOLDOWN, Duration::from_secs(60));
        assert_eq!(SLOW, Duration::from_millis(200));
    }
}
