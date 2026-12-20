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
struct State {
    life: Lifecycle,
    config: Option<Arc<Stored>>,
    pending: Option<String>,
    receipts: BTreeMap<String, (CliObservationSpec, Option<String>, CliConfigurationReceipt)>,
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
impl Service {
    pub(crate) fn new(dir: PathBuf, session: Session, start: Start) -> Self {
        let shared = Arc::new(Shared {
            dir,
            state: Mutex::new(State {
                life: Lifecycle::new(session.id.clone()),
                config: None,
                pending: None,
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
        });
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
                if let Some((original, original_expected, receipt)) = state.receipts.get(&request) {
                    if original != &spec || original_expected != &expected {
                        return fail("configuration request reused for another target");
                    }
                    return Ok(Reply::yes(receipt));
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
                state
                    .receipts
                    .insert(request, (spec, expected, receipt.clone()));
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
                        .map(|entry| entry.2.clone())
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
    fn phase(&self, now: Instant) -> CliReadState {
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
                state
                    .life
                    .checked(&config.binding.id, started, evidence == Evidence::Confirmed);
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
            state
                .life
                .checked(&config.binding.id, started, evidence == Evidence::Confirmed);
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
    let mut candidate = None;
    let mut publication_started = false;
    let result = (|| -> Result<(Stored, Instant)> {
        let existing = source::load_record(&shared.dir, &shared.session.generation)?;
        if existing.as_ref().map(|record| record.binding.id.clone()) != expected {
            return fail("observation changed since selection");
        }
        let config = source::prepare(
            &shared.dir,
            &shared.session,
            &shared.start,
            request.clone(),
            spec,
        )?;
        config.before_save(&shared.dir, &shared.session)?;
        if shared.stopped.load(Ordering::Acquire) {
            return fail("original Host is closing");
        }
        // The same single metadata worker owns all configuration publications.
        let fresh = source::load_record(&shared.dir, &shared.session.generation)?;
        if fresh.as_ref().map(|record| &record.binding)
            != existing.as_ref().map(|record| &record.binding)
        {
            return fail("observation changed before publication");
        }
        candidate = Some(config.binding.clone());
        publication_started = true;
        save(&source::path(&shared.dir), &config)?;
        let checked = Instant::now();
        if config.evidence(&shared.dir, &shared.session, &shared.start) != Evidence::Confirmed {
            return fail("observation target could not be confirmed after publication");
        }
        Ok((config, checked))
    })();
    let mut old = None;
    if let Ok(mut state) = shared.state.lock() {
        state.pending = None;
        match result {
            Ok((config, checked)) => {
                let binding = config.binding.clone();
                if state.life.install(binding.clone(), checked).is_ok() {
                    old = state.child.take();
                    state.opens.clear();
                    state.config = Some(Arc::new(config));
                    state.log = Arc::new(buffer::Log::default());
                    state.revision = state.revision.saturating_add(1);
                    state.provider = CliReadState::Starting;
                    state.provider_checked = None;
                    state.observed = None;
                    state.cursor = None;
                    state.retry_after = None;
                    if let Some(receipt) = state.receipts.get_mut(&request) {
                        receipt.2.state = CliConfigurationState::Configured;
                        receipt.2.binding = Some(binding);
                    }
                }
            }
            Err(_) => {
                if let Some(receipt) = state.receipts.get_mut(&request) {
                    receipt.2.state = if publication_started {
                        CliConfigurationState::Unknown
                    } else {
                        CliConfigurationState::Refused
                    };
                    receipt.2.binding = candidate;
                }
            }
        }
    }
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
    #[test]
    fn an_unsubscribed_source_is_retired_before_an_old_profile_can_return() {
        let root = std::env::temp_dir().join(format!("khor-cli-observer-{}", token().unwrap()));
        directory(&root);
        let _fixture = Fixture(root.clone());
        let home = root.join("profile");
        directory(&home);
        let program = std::env::current_exe()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let start = Start {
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
        let service = Service::new(root.clone(), session, start);
        until(|| {
            service
                .shared
                .state
                .lock()
                .is_ok_and(|state| !state.initializing && state.life.fresh(Instant::now()))
        });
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
}
