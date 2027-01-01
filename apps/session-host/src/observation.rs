//! A read adapter belongs to the existing CLI Host, never a second execution Host.
mod buffer;
mod lifecycle;
mod source;

use khor_protocol::*;
use lifecycle::{AccessFailure, Lifecycle};
use source::{Evidence, Stored};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

mod driver;
struct Configuration {
    spec: CliObservationSpec,
    expected: Option<String>,
    receipt: CliConfigurationReceipt,
    candidate: Option<Arc<Stored>>,
}
struct State {
    life: Lifecycle,
    config: Option<Arc<Stored>>,
    pending: Option<String>,
    publishing: bool,
    receipts: BTreeMap<String, Configuration>,
    order: VecDeque<String>,
    log: Arc<buffer::Log>,
    revision: u64,
    observed: Option<u64>,
    provider: CliReadState,
    provider_checked: Option<Instant>,
    cursor: Option<String>,
    retry_after: Option<Instant>,
    agent_name: Option<String>,
    agent_version: Option<String>,
    child: Option<Arc<driver::Control>>,
    initializing: bool,
    check_queued: bool,
    opens: BTreeMap<String, (CliObservationTarget, Instant)>,
}
struct Shared {
    dir: PathBuf,
    session: Session,
    start: Start,
    state: Mutex<State>,
    stopped: AtomicBool,
}
enum MetadataWork {
    Check,
    Configure {
        request: String,
        expected: Option<String>,
        spec: CliObservationSpec,
    },
    Withdraw {
        target: CliObservationTarget,
    },
    Stop,
}
pub(crate) struct Service {
    shared: Arc<Shared>,
    metadata: mpsc::SyncSender<MetadataWork>,
}
impl Shared {
    fn new(dir: PathBuf, session: Session, start: Start) -> Arc<Self> {
        Arc::new(Shared {
            dir,
            state: Mutex::new(State {
                life: Lifecycle::new(session.id.clone()),
                config: None,
                pending: None,
                publishing: false,
                receipts: BTreeMap::new(),
                order: VecDeque::new(),
                log: Arc::new(buffer::Log::default()),
                revision: 1,
                observed: None,
                provider: CliReadState::Starting,
                provider_checked: None,
                cursor: None,
                retry_after: None,
                agent_name: None,
                agent_version: None,
                child: None,
                initializing: true,
                check_queued: false,
                opens: BTreeMap::new(),
            }),
            session,
            start,
            stopped: AtomicBool::new(false),
        })
    }
}
impl Service {
    pub(crate) fn new(dir: PathBuf, session: Session, start: Start) -> Self {
        let shared = Shared::new(dir, session, start);
        let (metadata, receive) = mpsc::sync_channel(4);
        let worker = shared.clone();
        std::thread::spawn(move || metadata_loop(worker, receive));
        Self { shared, metadata }
    }
    fn check(&self) {
        let Ok(mut state) = self.shared.state.lock() else {
            return;
        };
        if !state.check_queued && !state.initializing {
            state.check_queued = self.metadata.try_send(MetadataWork::Check).is_ok();
        }
    }
    pub(crate) fn handle(&self, op: Op) -> Result<Reply> {
        self.check();
        match op {
            Op::CliObservationConfigure {
                request,
                expected,
                spec,
                ..
            } => {
                if !valid_id(&request)
                    || !spec.valid()
                    || expected.as_ref().is_some_and(|id| !valid_id(id))
                {
                    return fail("invalid observation configuration");
                }
                let mut state = self
                    .shared
                    .state
                    .lock()
                    .map_err(|_| "observation unavailable")?;
                if let Some(original) = state.receipts.get(&request) {
                    if original.spec != spec || original.expected != expected {
                        return fail("configuration request reused for another target");
                    }
                    return Ok(Reply::yes(&original.receipt));
                }
                if state.pending.is_some() {
                    return fail("observation configuration temporarily busy; not accepted");
                }
                let receipt = CliConfigurationReceipt {
                    generation: self.shared.session.generation.clone(),
                    request: request.clone(),
                    state: CliConfigurationState::Pending,
                    binding: None,
                };
                self.metadata
                    .try_send(MetadataWork::Configure {
                        request: request.clone(),
                        expected: expected.clone(),
                        spec: spec.clone(),
                    })
                    .map_err(|_| "observation metadata lane busy; not accepted")?;
                state.pending = Some(request.clone());
                state.order.push_back(request.clone());
                state.receipts.insert(
                    request,
                    Configuration {
                        spec,
                        expected,
                        receipt: receipt.clone(),
                        candidate: None,
                    },
                );
                while state.order.len() > 32 {
                    if let Some(old) = state.order.pop_front() {
                        state.receipts.remove(&old);
                    }
                }
                Ok(Reply::yes(receipt))
            }
            Op::CliObservationReceipt { request, .. } => {
                if !valid_id(&request) {
                    return fail("invalid configuration request");
                }
                let state = self
                    .shared
                    .state
                    .lock()
                    .map_err(|_| "observation unavailable")?;
                Ok(Reply::yes(
                    state
                        .receipts
                        .get(&request)
                        .map(|entry| entry.receipt.clone())
                        .unwrap_or(CliConfigurationReceipt {
                            generation: self.shared.session.generation.clone(),
                            request,
                            state: CliConfigurationState::Unknown,
                            binding: None,
                        }),
                ))
            }
            Op::CliObservationInfo { .. } => {
                let state = self
                    .shared
                    .state
                    .lock()
                    .map_err(|_| "observation unavailable")?;
                Ok(Reply::yes(CliObservationInfo {
                    generation: self.shared.session.generation.clone(),
                    binding: state.life.binding().cloned(),
                    state: state.phase(Instant::now()),
                    agent_name: state.agent_name.clone(),
                    agent_version: state.agent_version.clone(),
                }))
            }
            Op::CliObservationOpen { target, reader } => {
                let candidate = token()?;
                let result = {
                    let mut state = self
                        .shared
                        .state
                        .lock()
                        .map_err(|_| "observation unavailable")?;
                    state.request_open(&target, &reader, candidate, Instant::now())
                };
                match result {
                    Ok(Some(lease)) => {
                        ensure_driver(&self.shared);
                        let state = self
                            .shared
                            .state
                            .lock()
                            .map_err(|_| "observation unavailable")?;
                        Ok(Reply::yes(CliObservationOpenReply {
                            state: state.phase(Instant::now()),
                            lease: Some(lease),
                        }))
                    }
                    Ok(None) => {
                        self.check();
                        Ok(Reply::yes(CliObservationOpenReply {
                            state: CliReadState::Unconfirmed,
                            lease: None,
                        }))
                    }
                    Err(error) => Ok(Reply::yes(CliObservationOpenReply {
                        state: access_state(error),
                        lease: None,
                    })),
                }
            }
            Op::CliObservationRead {
                target,
                lease,
                revision,
                cursor,
            } => {
                let snapshot = {
                    let mut state = self
                        .shared
                        .state
                        .lock()
                        .map_err(|_| "observation unavailable")?;
                    if state.publishing {
                        return Ok(Reply::yes(CliObservationReadReply::AuthorityUnconfirmed));
                    }
                    if let Err(error) = state.life.touch(&target, &lease, Instant::now()) {
                        return Ok(Reply::yes(access_reply(error)));
                    }
                    (
                        state
                            .config
                            .as_ref()
                            .ok_or("observation unavailable")?
                            .binding
                            .clone(),
                        state.log.clone(),
                        state.revision,
                        state.phase(Instant::now()),
                        state.observed,
                    )
                };
                ensure_driver(&self.shared);
                driver::hint(&self.shared);
                let (binding, log, current_revision, phase, observed) = snapshot;
                let (start, next, events) = log.page(if revision == Some(current_revision) {
                    cursor
                } else {
                    None
                });
                let window = CliTranscriptWindow {
                    binding,
                    revision: current_revision,
                    start,
                    next,
                    end: log.end,
                    events: events.into_iter().map(|event| (*event).clone()).collect(),
                    state: phase,
                    observed_at_millis: observed,
                };
                if !window.valid() {
                    return fail("observation snapshot unavailable");
                }
                // Building the bounded wire value must not hold the state lock. Recheck
                // the same lease afterwards so a concurrent source withdrawal cannot
                // publish an old captured history as a newly authorized response.
                let mut state = self
                    .shared
                    .state
                    .lock()
                    .map_err(|_| "observation unavailable")?;
                if state.publishing {
                    return Ok(Reply::yes(CliObservationReadReply::AuthorityUnconfirmed));
                }
                if let Err(error) = state.life.touch(&target, &lease, Instant::now()) {
                    return Ok(Reply::yes(access_reply(error)));
                }
                drop(state);
                Ok(Reply::yes(CliObservationReadReply::Window { window }))
            }
            Op::CliObservationClose { target, lease } => {
                let old = {
                    let mut state = self
                        .shared
                        .state
                        .lock()
                        .map_err(|_| "observation unavailable")?;
                    if state
                        .life
                        .close(&target, &lease)
                        .map_err(|_| "observation lease unavailable")?
                    {
                        state.child.take()
                    } else {
                        None
                    }
                };
                if let Some(old) = old {
                    old.stop();
                }
                Ok(Reply::yes(serde_json::json!({"closed":true})))
            }
            Op::CliObservationWithdraw { target } => {
                let old = {
                    let mut state = self
                        .shared
                        .state
                        .lock()
                        .map_err(|_| "observation unavailable")?;
                    if !state.life.matches(&target) {
                        return fail("observation target changed; select it again");
                    }
                    if state.pending.is_some() {
                        return fail("observation configuration temporarily busy; not accepted");
                    }
                    self.metadata
                        .try_send(MetadataWork::Withdraw {
                            target: target.clone(),
                        })
                        .map_err(|_| "observation metadata lane busy; not accepted")?;
                    state.life.retire(&target.observation);
                    for entry in state.receipts.values_mut() {
                        entry.candidate = None;
                    }
                    state.opens.clear();
                    state.provider = CliReadState::Revoked;
                    state.log = Arc::new(buffer::Log::default());
                    state.child.take()
                };
                if let Some(old) = old {
                    old.stop();
                }
                Ok(Reply::yes(serde_json::json!({"withdrawn":true})))
            }
            _ => fail("unsupported observation operation"),
        }
    }
}
impl State {
    fn request_open(
        &mut self,
        target: &CliObservationTarget,
        reader: &str,
        candidate: String,
        now: Instant,
    ) -> std::result::Result<Option<CliReaderLease>, AccessFailure> {
        if self.publishing {
            return Ok(None);
        }
        if !valid_id(reader) {
            return Err(AccessFailure::Revoked);
        }
        self.opens.retain(|_, (_, requested)| {
            now.checked_duration_since(*requested)
                .is_some_and(|age| age < lifecycle::READER_TTL)
        });
        let requested = match self.opens.get(reader) {
            Some((selected, requested)) if selected == target => *requested,
            Some(_) => return Err(AccessFailure::Revoked),
            None => {
                self.life.verified_after(target, now, now)?;
                if self.opens.len() >= 32 {
                    return Err(AccessFailure::Capacity);
                }
                self.opens.insert(reader.into(), (target.clone(), now));
                now
            }
        };
        if !self.life.verified_after(target, requested, now)? {
            return Ok(None);
        }
        let lease = self.life.open(target, reader, candidate, now)?;
        self.opens.remove(reader);
        Ok(Some(lease))
    }
    fn invalidate_source_proof(&mut self, now: Instant) {
        if let Some(binding) = self.life.binding().cloned() {
            self.life.checked(&binding.id, now, false);
        }
    }
    fn install_configuration(
        &mut self,
        config: Arc<Stored>,
        checked: Instant,
    ) -> std::result::Result<Option<Arc<driver::Control>>, AccessFailure> {
        self.life.install(config.binding.clone(), checked)?;
        let old = self.child.take();
        self.opens.clear();
        self.config = Some(config.clone());
        self.log = Arc::new(buffer::Log::default());
        self.revision = self.revision.saturating_add(1);
        self.provider = CliReadState::Starting;
        self.provider_checked = None;
        self.agent_name = None;
        self.agent_version = None;
        self.observed = None;
        self.cursor = None;
        self.retry_after = None;
        if let Some(entry) = self.receipts.get_mut(&config.request) {
            entry.receipt.state = CliConfigurationState::Configured;
            entry.receipt.binding = Some(config.binding.clone());
            entry.candidate = None;
        }
        Ok(old)
    }
    fn phase(&self, now: Instant) -> CliReadState {
        if self.publishing {
            return CliReadState::Unconfirmed;
        }
        if self.life.binding().is_none() {
            return if self.initializing {
                CliReadState::Starting
            } else {
                CliReadState::Unconfirmed
            };
        }
        if self.provider == CliReadState::Revoked {
            return CliReadState::Revoked;
        }
        if !self.life.fresh(now) {
            return CliReadState::Unconfirmed;
        }
        if self.provider == CliReadState::Ready
            && !self
                .provider_checked
                .and_then(|at| now.checked_duration_since(at))
                .is_some_and(|age| age < Duration::from_secs(2))
        {
            return CliReadState::Unconfirmed;
        }
        self.provider
    }
}
fn access_state(error: AccessFailure) -> CliReadState {
    match error {
        AccessFailure::Revoked => CliReadState::Revoked,
        _ => CliReadState::Unconfirmed,
    }
}
fn access_reply(error: AccessFailure) -> CliObservationReadReply {
    match error {
        AccessFailure::Revoked => CliObservationReadReply::Revoked,
        AccessFailure::ReaderClosed => CliObservationReadReply::ReaderClosed,
        _ => CliObservationReadReply::AuthorityUnconfirmed,
    }
}
fn ensure_driver(shared: &Arc<Shared>) {
    driver::ensure(shared);
}

fn metadata_loop(shared: Arc<Shared>, receive: mpsc::Receiver<MetadataWork>) {
    let started = Instant::now();
    if let Ok(Some(config)) = source::load_record(&shared.dir, &shared.session.generation) {
        let evidence = config.evidence(&shared.dir, &shared.session, &shared.start);
        if let Ok(mut state) = shared.state.lock() {
            let _ = state.life.install(config.binding.clone(), started);
            if evidence == Evidence::Changed {
                state.life.retire(&config.binding.id);
                state.opens.clear();
                state.provider = CliReadState::Revoked;
            } else {
                let confirmed = evidence == Evidence::Confirmed && !state.publishing;
                state.life.checked(&config.binding.id, started, confirmed);
            }
            state.config = Some(Arc::new(config));
        }
    }
    if let Ok(mut state) = shared.state.lock() {
        state.initializing = false;
    }
    while !shared.stopped.load(Ordering::Acquire) {
        let interval = shared.state.lock().ok().and_then(|state| {
            if state.life.has_readers() {
                Some(Duration::from_millis(250))
            } else if state.config.is_some() && state.provider != CliReadState::Revoked {
                // Keep source replacement observable while the expensive reader is
                // released. An unconfigured ordinary Shell has no periodic work.
                Some(Duration::from_secs(1))
            } else {
                None
            }
        });
        let work = match interval {
            Some(interval) => receive.recv_timeout(interval).ok(),
            None => receive.recv().ok(),
        };
        if shared.stopped.load(Ordering::Acquire) || matches!(work, Some(MetadataWork::Stop)) {
            break;
        }
        match work {
            Some(MetadataWork::Configure {
                request,
                expected,
                spec,
            }) => configure(&shared, request, expected, spec),
            Some(MetadataWork::Withdraw { target })
                if source::load_record(&shared.dir, &shared.session.generation)
                    .ok()
                    .flatten()
                    .is_some_and(|record| record.binding.id == target.observation) =>
            {
                let _ = std::fs::remove_file(source::path(&shared.dir));
            }
            _ => {}
        }
        reconcile_configuration(&shared);
        check_source(&shared);
    }
}
fn check_source(shared: &Arc<Shared>) {
    let (config, started) = {
        let Ok(mut state) = shared.state.lock() else {
            return;
        };
        state.check_queued = false;
        (state.config.clone(), Instant::now())
    };
    let Some(config) = config else {
        return;
    };
    let evidence = config.evidence(&shared.dir, &shared.session, &shared.start);
    let old = {
        let Ok(mut state) = shared.state.lock() else {
            return;
        };
        if state
            .config
            .as_ref()
            .is_none_or(|current| current.binding != config.binding)
        {
            return;
        }
        let _ = state.life.expire(Instant::now());
        if evidence == Evidence::Changed {
            state.life.retire(&config.binding.id);
            state.opens.clear();
            state.provider = CliReadState::Revoked;
            state.log = Arc::new(buffer::Log::default());
            state.child.take()
        } else {
            let confirmed = evidence == Evidence::Confirmed && !state.publishing;
            state.life.checked(&config.binding.id, started, confirmed);
            if !state.life.fresh(Instant::now()) || !state.life.has_readers() {
                state.child.take()
            } else {
                None
            }
        }
    };
    if let Some(old) = old {
        old.stop();
    }
}
fn configure(
    shared: &Arc<Shared>,
    request: String,
    expected: Option<String>,
    spec: CliObservationSpec,
) {
    configure_checked(shared, request, expected, spec, |config| {
        config.evidence(&shared.dir, &shared.session, &shared.start)
    });
}
fn configure_checked(
    shared: &Arc<Shared>,
    request: String,
    expected: Option<String>,
    spec: CliObservationSpec,
    confirm: impl FnOnce(&Stored) -> Evidence,
) {
    let mut candidate = None;
    let mut publication_started = false;
    let mut changed = false;
    let result = (|| -> Result<(Arc<Stored>, Instant)> {
        let existing = source::load_record(&shared.dir, &shared.session.generation)?;
        if existing.as_ref().map(|record| record.binding.id.clone()) != expected {
            return fail("observation changed since selection");
        }
        let config = Arc::new(source::prepare(
            &shared.dir,
            &shared.session,
            &shared.start,
            request.clone(),
            spec,
        )?);
        config.before_save(&shared.dir, &shared.session, &shared.start)?;
        if shared.stopped.load(Ordering::Acquire) {
            return fail("original Host is closing");
        }
        let fresh = source::load_record(&shared.dir, &shared.session.generation)?;
        if fresh.as_ref().map(|record| &record.binding)
            != existing.as_ref().map(|record| &record.binding)
        {
            return fail("observation changed before publication");
        }
        // A new publication supersedes older deferred intents. An invalid
        // prepublication command must not invalidate a still valid old reader.
        if let Ok(mut state) = shared.state.lock() {
            for entry in state.receipts.values_mut() {
                entry.candidate = None;
            }
            state.invalidate_source_proof(Instant::now());
            state.publishing = true;
        }
        candidate = Some(config.clone());
        publication_started = true;
        save(&source::path(&shared.dir), &*config)?;
        // A successful atomic publication is a witnessed replacement. The old
        // resource may not revive if its file is subsequently restored.
        let previous = {
            let mut state = shared.state.lock().map_err(|_| "observation unavailable")?;
            if let Some(binding) = state.life.binding().cloned() {
                state.life.retire(&binding.id);
            }
            state.provider = CliReadState::Revoked;
            state.opens.clear();
            state.child.take()
        };
        if let Some(previous) = previous {
            previous.stop();
        }
        let checked = Instant::now();
        let evidence = confirm(&config);
        changed = evidence == Evidence::Changed;
        if evidence != Evidence::Confirmed {
            return fail("observation target could not be confirmed after publication");
        }
        Ok((config, checked))
    })();
    let mut old = None;
    if let Ok(mut state) = shared.state.lock() {
        if publication_started {
            state.invalidate_source_proof(Instant::now());
        }
        state.pending = None;
        state.publishing = false;
        match result {
            Ok((config, checked)) => {
                if let Ok(previous) = state.install_configuration(config.clone(), checked) {
                    old = previous;
                } else if let Some(entry) = state.receipts.get_mut(&request) {
                    entry.receipt.state = CliConfigurationState::Unknown;
                    entry.receipt.binding = Some(config.binding.clone());
                }
            }
            Err(_) => {
                if let Some(entry) = state.receipts.get_mut(&request) {
                    entry.receipt.state = if publication_started {
                        CliConfigurationState::Unknown
                    } else {
                        CliConfigurationState::Refused
                    };
                    entry.receipt.binding = candidate.as_ref().map(|config| config.binding.clone());
                    if !changed {
                        entry.candidate = candidate;
                    }
                }
            }
        }
    }
    if let Some(old) = old {
        old.stop();
    }
}
fn reconcile_configuration(shared: &Arc<Shared>) {
    let candidates: Vec<_> = {
        let Ok(state) = shared.state.lock() else {
            return;
        };
        if state.pending.is_some() {
            return;
        }
        state
            .receipts
            .values()
            .filter_map(|entry| entry.candidate.clone())
            .collect()
    };
    if candidates.is_empty() {
        return;
    }
    let Ok(current) = source::load_record(&shared.dir, &shared.session.generation) else {
        return;
    };
    let selected = candidates
        .iter()
        .find(|candidate| {
            current
                .as_ref()
                .is_some_and(|record| record == candidate.as_ref())
        })
        .cloned();
    let started = Instant::now();
    let evidence = selected
        .as_ref()
        .map(|candidate| candidate.evidence(&shared.dir, &shared.session, &shared.start));
    let old = {
        let Ok(mut state) = shared.state.lock() else {
            return;
        };
        if state.pending.is_some() || shared.stopped.load(Ordering::Acquire) {
            return;
        }
        // An observed different valid record, deletion, or changed source cannot
        // be recovered by restoring an old file. The historical outcome stays
        // unknown; this never fabricates not-accepted or repeats publication.
        for candidate in &candidates {
            let keep = selected
                .as_ref()
                .is_some_and(|selected| selected.binding == candidate.binding)
                && evidence != Some(Evidence::Changed);
            if !keep
                && let Some(entry) = state.receipts.get_mut(&candidate.request)
                && entry
                    .candidate
                    .as_ref()
                    .is_some_and(|value| value.binding == candidate.binding)
            {
                entry.candidate = None;
            }
        }
        let Some(candidate) = selected else {
            return;
        };
        if evidence != Some(Evidence::Confirmed) {
            return;
        }
        if !state.receipts.get(&candidate.request).is_some_and(|entry| {
            entry.receipt.state == CliConfigurationState::Unknown
                && entry
                    .candidate
                    .as_ref()
                    .is_some_and(|value| value.binding == candidate.binding)
        }) {
            return;
        }
        state
            .install_configuration(candidate, started)
            .ok()
            .flatten()
    };
    if let Some(old) = old {
        old.stop();
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        let _ = self.metadata.try_send(MetadataWork::Stop);
        if let Ok(mut state) = self.shared.state.lock()
            && let Some(child) = state.child.take()
        {
            child.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::Path};
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn directory(path: &Path) {
        fs::DirBuilder::new().mode(0o700).create(path).unwrap();
    }
    fn until(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(
                Instant::now() < deadline,
                "source observation did not converge"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn fixture_parts() -> (Fixture, PathBuf, Session, Start, Stored) {
        let root = std::env::temp_dir().join(format!("khor-cli-observer-{}", token().unwrap()));
        directory(&root);
        let fixture = Fixture(root.clone());
        let home = root.join("profile");
        directory(&home);
        let program = std::env::current_exe()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let start = Start {
            ghostty_terminfo: None,
            request: "original-cli".into(),
            cwd: root.to_str().unwrap().into(),
            program: program.clone(),
            args: vec![],
        };
        let session = Session {
            id: "original-cli".into(),
            generation: "original-generation".into(),
            host_pid: std::process::id(),
            shell_pid: std::process::id(),
            endpoint: Endpoint {
                version: VERSION,
                port: 1,
                cookie: token().unwrap(),
                generation: "original-generation".into(),
                pid: std::process::id(),
            },
        };
        save(&root.join("session.json"), &session).unwrap();
        save(&root.join("start.json"), &start).unwrap();
        let config = source::prepare(
            &root,
            &session,
            &start,
            "explicit-profile".into(),
            CliObservationSpec {
                native_id: "selected-native-id".into(),
                program,
                args: vec![],
                home: home.to_str().unwrap().into(),
            },
        )
        .unwrap();
        save(&source::path(&root), &config).unwrap();
        (fixture, root, session, start, config)
    }
    fn configured() -> (Fixture, Service) {
        let (fixture, root, session, start, _) = fixture_parts();
        let service = Service::new(root, session, start);
        until(|| {
            service
                .shared
                .state
                .lock()
                .is_ok_and(|state| !state.initializing && state.life.fresh(Instant::now()))
        });
        (fixture, service)
    }
    #[test]
    fn an_unsubscribed_source_is_retired_before_an_old_profile_can_return() {
        let (_fixture, service) = configured();
        let root = service.shared.dir.clone();
        let home = root.join("profile");
        assert!(!service.shared.state.lock().unwrap().life.has_readers());
        let old_home = root.join("original-profile");
        fs::rename(&home, &old_home).unwrap();
        directory(&home);
        // No Runtime query or reader is present to cause this check.
        until(|| {
            service
                .shared
                .state
                .lock()
                .is_ok_and(|state| state.provider == CliReadState::Revoked)
        });
        fs::remove_dir(&home).unwrap();
        fs::rename(&old_home, &home).unwrap();
        service.check();
        let state = service.shared.state.lock().unwrap();
        assert_eq!(state.phase(Instant::now()), CliReadState::Revoked);
        assert!(!state.life.has_readers());
        assert!(state.child.is_none());
    }
    fn uncertain_publication(service: &Service) -> Arc<Stored> {
        let original = service.shared.state.lock().unwrap().config.clone().unwrap();
        let mut spec = original.spec.clone();
        spec.native_id = "replacement-native".into();
        let request = "uncertain-publication".to_owned();
        let expected = Some(original.binding.id.clone());
        {
            let mut state = service.shared.state.lock().unwrap();
            state.pending = Some(request.clone());
            state.receipts.insert(
                request.clone(),
                Configuration {
                    spec: spec.clone(),
                    expected: expected.clone(),
                    receipt: CliConfigurationReceipt {
                        generation: original.binding.generation.clone(),
                        request: request.clone(),
                        state: CliConfigurationState::Pending,
                        binding: None,
                    },
                    candidate: None,
                },
            );
        }
        configure_checked(&service.shared, request.clone(), expected, spec, |config| {
            // A real incomplete metadata file makes post-publication authority
            // unconfirmed, after the actual configuration was atomically saved.
            fs::write(service.shared.dir.join("session.json"), b"{").unwrap();
            let evidence = config.evidence(
                &service.shared.dir,
                &service.shared.session,
                &service.shared.start,
            );
            assert_eq!(evidence, Evidence::Unconfirmed);
            evidence
        });
        let state = service.shared.state.lock().unwrap();
        let receipt = state.receipts.get(&request).unwrap();
        assert_eq!(receipt.receipt.state, CliConfigurationState::Unknown);
        receipt.candidate.clone().unwrap()
    }
    #[test]
    fn an_uncertain_publication_is_confirmed_without_rewriting_or_replaying() {
        let (_fixture, service) = configured();
        let candidate = uncertain_publication(&service);
        let path = source::path(&service.shared.dir);
        let bytes = fs::read(&path).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        save(
            &service.shared.dir.join("session.json"),
            &service.shared.session,
        )
        .unwrap();
        service.check();
        until(|| {
            service.shared.state.lock().is_ok_and(|state| {
                state
                    .receipts
                    .get(&candidate.request)
                    .is_some_and(|entry| entry.receipt.state == CliConfigurationState::Configured)
            })
        });
        let state = service.shared.state.lock().unwrap();
        assert_eq!(state.life.binding(), Some(&candidate.binding));
        assert!(state.child.is_none());
        drop(state);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    }
    #[test]
    fn withdrawing_before_reconciliation_never_adopts_the_restored_candidate() {
        let (_fixture, service) = configured();
        let original = service.shared.state.lock().unwrap().config.clone().unwrap();
        let candidate = uncertain_publication(&service);
        let reply = service
            .handle(Op::CliObservationWithdraw {
                target: CliObservationTarget {
                    session: service.shared.session.id.clone(),
                    generation: original.binding.generation.clone(),
                    observation: original.binding.id.clone(),
                    native_id: original.binding.native_id.clone(),
                },
            })
            .unwrap();
        assert!(reply.ok);
        save(
            &service.shared.dir.join("session.json"),
            &service.shared.session,
        )
        .unwrap();
        save(&source::path(&service.shared.dir), &*candidate).unwrap();
        reconcile_configuration(&service.shared);
        check_source(&service.shared);
        let state = service.shared.state.lock().unwrap();
        assert_eq!(state.life.binding(), Some(&original.binding));
        assert_eq!(state.phase(Instant::now()), CliReadState::Revoked);
        assert!(state.receipts[&candidate.request].candidate.is_none());
        assert!(state.child.is_none());
    }

    #[test]
    fn a_different_record_cancels_deferred_confirmation_even_if_the_candidate_returns() {
        let (_fixture, service) = configured();
        let candidate = uncertain_publication(&service);
        let mut changed = (*candidate).clone();
        changed.spec.native_id = "different-native".into();
        changed.binding.native_id = changed.spec.native_id.clone();
        save(&source::path(&service.shared.dir), &changed).unwrap();
        reconcile_configuration(&service.shared);
        save(
            &service.shared.dir.join("session.json"),
            &service.shared.session,
        )
        .unwrap();
        save(&source::path(&service.shared.dir), &*candidate).unwrap();
        reconcile_configuration(&service.shared);
        check_source(&service.shared);
        let state = service.shared.state.lock().unwrap();
        assert_ne!(state.life.binding(), Some(&candidate.binding));
        assert_eq!(
            state.receipts[&candidate.request].receipt.state,
            CliConfigurationState::Unknown
        );
        assert!(state.receipts[&candidate.request].candidate.is_none());
        assert_eq!(state.phase(Instant::now()), CliReadState::Revoked);
    }

    #[test]
    fn publication_does_not_expose_old_cached_content_or_hold_the_state_lock() {
        let (_fixture, service) = configured();
        check_source(&service.shared);
        let original = service.shared.state.lock().unwrap().config.clone().unwrap();
        let target = CliObservationTarget {
            session: service.shared.session.id.clone(),
            generation: original.binding.generation.clone(),
            observation: original.binding.id.clone(),
            native_id: original.binding.native_id.clone(),
        };
        let mut spec = original.spec.clone();
        spec.native_id = "next-record".into();
        let request = "publication-gate".to_owned();
        let expected = Some(original.binding.id.clone());
        let lease = {
            let mut state = service.shared.state.lock().unwrap();
            let lease = state
                .life
                .open(
                    &target,
                    "old-reader",
                    "old-reader-token".into(),
                    Instant::now(),
                )
                .unwrap();
            Arc::make_mut(&mut state.log).push(CliTranscriptEvent::Notice {
                message: "old private record".into(),
            });
            state.pending = Some(request.clone());
            state.receipts.insert(
                request.clone(),
                Configuration {
                    spec: spec.clone(),
                    expected: expected.clone(),
                    receipt: CliConfigurationReceipt {
                        generation: original.binding.generation.clone(),
                        request: request.clone(),
                        state: CliConfigurationState::Pending,
                        binding: None,
                    },
                    candidate: None,
                },
            );
            lease
        };
        let foreground = &service;
        configure_checked(&service.shared, request, expected, spec, |config| {
            std::thread::scope(|scope| {
                let (send, receive) = mpsc::channel();
                scope.spawn(move || {
                    send.send(foreground.handle(Op::CliObservationRead {
                        target,
                        lease,
                        revision: None,
                        cursor: None,
                    }))
                    .unwrap();
                });
                let reply = receive
                    .recv_timeout(Duration::from_secs(1))
                    .expect("publication blocked the foreground state lock")
                    .unwrap();
                assert!(reply.ok);
                assert_eq!(reply.value["kind"], "authority_unconfirmed");
            });
            config.evidence(
                &service.shared.dir,
                &service.shared.session,
                &service.shared.start,
            )
        });
    }
    #[test]
    fn a_different_execution_is_refused_before_source_publication() {
        let (_fixture, service) = configured();
        let shared = &service.shared;
        let original = shared.state.lock().unwrap().config.clone().unwrap();
        let candidate = source::prepare(
            &shared.dir,
            &shared.session,
            &shared.start,
            "next-proposal".into(),
            original.spec.clone(),
        )
        .unwrap();
        let path = source::path(&shared.dir);
        let bytes = fs::read(&path).unwrap();
        let mut replacement = shared.session.clone();
        replacement.generation = "different-execution".into();
        save(&shared.dir.join("session.json"), &replacement).unwrap();
        assert!(
            candidate
                .before_save(&shared.dir, &shared.session, &shared.start)
                .is_err()
        );
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    fn without_worker() -> (Fixture, Service, mpsc::Receiver<MetadataWork>) {
        let (fixture, root, session, start, config) = fixture_parts();
        let shared = Shared::new(root, session, start);
        let checked = Instant::now();
        assert_eq!(
            config.evidence(&shared.dir, &shared.session, &shared.start),
            Evidence::Confirmed
        );
        {
            let mut state = shared.state.lock().unwrap();
            state.initializing = false;
            state
                .install_configuration(Arc::new(config), checked)
                .unwrap();
            state.agent_name = Some("profile A".into());
            state.agent_version = Some("A-version".into());
        }
        let (metadata, receive) = mpsc::sync_channel(4);
        (fixture, Service { shared, metadata }, receive)
    }
    fn proposal(shared: &Arc<Shared>, request: &str) -> (Option<String>, CliObservationSpec) {
        let mut state = shared.state.lock().unwrap();
        let original = state.config.clone().unwrap();
        let mut spec = original.spec.clone();
        spec.native_id = "profile-B-native".into();
        let expected = Some(original.binding.id.clone());
        state.pending = Some(request.into());
        state.receipts.insert(
            request.into(),
            Configuration {
                spec: spec.clone(),
                expected: expected.clone(),
                receipt: CliConfigurationReceipt {
                    generation: original.binding.generation.clone(),
                    request: request.into(),
                    state: CliConfigurationState::Pending,
                    binding: None,
                },
                candidate: None,
            },
        );
        (expected, spec)
    }
    #[test]
    fn returned_uncertain_publication_cannot_read_or_start_a_from_cached_evidence() {
        for outcome in [Evidence::Unconfirmed, Evidence::Changed] {
            let (_fixture, service, _receive) = without_worker();
            let shared = &service.shared;
            let original = shared.state.lock().unwrap().config.clone().unwrap();
            let target = CliObservationTarget {
                session: shared.session.id.clone(),
                generation: original.binding.generation.clone(),
                observation: original.binding.id.clone(),
                native_id: original.binding.native_id.clone(),
            };
            let lease = shared
                .state
                .lock()
                .unwrap()
                .life
                .open(&target, "reader-A", "reader-A-token".into(), Instant::now())
                .unwrap();
            let late_check = Instant::now();
            let (expected, spec) = proposal(shared, "uncertain-B");
            configure_checked(shared, "uncertain-B".into(), expected, spec, |config| {
                if outcome == Evidence::Unconfirmed {
                    fs::write(shared.dir.join("session.json"), b"{").unwrap();
                } else {
                    let mut changed = config.clone();
                    changed.spec.native_id = "different-record".into();
                    changed.binding.native_id = changed.spec.native_id.clone();
                    save(&source::path(&shared.dir), &changed).unwrap();
                }
                let evidence = config.evidence(&shared.dir, &shared.session, &shared.start);
                assert_eq!(evidence, outcome);
                evidence
            });
            // Deterministically stopped immediately after configure_checked:
            // there is no metadata worker, reconcile or check_source call.
            {
                let mut state = shared.state.lock().unwrap();
                assert!(!state.publishing);
                assert!(!state.life.fresh(Instant::now()));
                state.life.checked(&original.binding.id, late_check, true);
                assert!(!state.life.fresh(Instant::now()));
                assert_eq!(
                    state.life.touch(&target, &lease, Instant::now()),
                    Err(AccessFailure::Revoked)
                );
            }
            driver::ensure(shared);
            assert!(shared.state.lock().unwrap().child.is_none());
        }
    }
    #[test]
    fn invalid_prepublication_does_not_expire_a_and_b_never_inherits_a_labels() {
        let (_fixture, service, _receive) = without_worker();
        let shared = &service.shared;
        let original = shared.state.lock().unwrap().config.clone().unwrap();
        let (expected, mut spec) = proposal(shared, "invalid-B");
        spec.program = shared.dir.join("no-such-adapter").to_str().unwrap().into();
        configure_checked(shared, "invalid-B".into(), expected, spec, |_| {
            panic!("invalid proposal published")
        });
        {
            let state = shared.state.lock().unwrap();
            assert!(state.life.fresh(Instant::now()));
            assert_eq!(state.life.binding(), Some(&original.binding));
            assert_eq!(state.agent_name.as_deref(), Some("profile A"));
        }
        let (expected, spec) = proposal(shared, "confirmed-B");
        configure(shared, "confirmed-B".into(), expected, spec);
        let state = shared.state.lock().unwrap();
        assert_ne!(state.life.binding(), Some(&original.binding));
        assert!(state.agent_name.is_none());
        assert!(state.agent_version.is_none());
    }
}
