//! Durable acceptance before external IO. A missing/retired answer never permits replay.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fetch {
    pub route: RouteInfo,
    pub request: u64,
    pub path: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpResult {
    pub status: u16,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub actor: String,
    pub route: RouteInfo,
    pub request: u64,
    pub state: String,
    pub response: Option<HttpResult>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    outcome: Outcome,
    path: String,
    admission: String,
    #[serde(default)]
    authority: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    #[serde(default = "legacy_version")]
    version: u32,
    node: String,
    highwater: std::collections::BTreeMap<String, u64>,
    entries: Vec<Entry>,
}
fn legacy_version() -> u32 {
    1
}
impl Default for Journal {
    fn default() -> Self {
        Self {
            version: 2,
            node: String::new(),
            highwater: Default::default(),
            entries: Vec::new(),
        }
    }
}

impl Fetch {
    /// Structural validation only. The execution host still checks current grants.
    pub fn validate(&self) -> Result<()> {
        let uri: hyper::Uri = self.path.parse()?;
        if !policy::valid_route(&self.route)
            || self.request == 0
            || self.path.len() > 2048
            || !self.path.starts_with('/')
            || self.path.starts_with("//")
            || uri.scheme().is_some()
            || uri.authority().is_some()
            || uri.path_and_query().is_none_or(|p| p.as_str() != self.path)
        {
            return error("invalid bounded HTTP GET");
        }
        Ok(())
    }
    pub(super) fn outcome(&self, actor: DeviceId, state: &str) -> Outcome {
        Outcome {
            actor: actor.to_string(),
            route: self.route.clone(),
            request: self.request,
            state: state.into(),
            response: None,
        }
    }
}

impl PeerHost {
    /// Private Task reconciliation may archive only the exact original claim's evidence.
    /// This is never exposed as a routing receipt or a replacement body authorization.
    #[cfg(feature = "tasks")]
    pub(super) fn task_original_receipt(
        &self,
        actor: DeviceId,
        admission: &str,
        authority: &str,
        request: &Fetch,
    ) -> Result<Outcome> {
        request.validate()?;
        let journal = self.journal_load()?;
        let entry = journal
            .entries
            .iter()
            .find(|e| e.outcome.actor == actor.to_string() && e.outcome.request == request.request);
        match entry {
            Some(entry)
                if journal.version == 2
                    && khor_protocol::digest(&serde_json::to_vec(&(
                        "task-admission-v1",
                        actor.to_string(),
                        &entry.admission,
                    ))?) == admission
                    && entry.authority.as_deref() == Some(authority)
                    && entry.outcome.route == request.route
                    && entry.path == request.path =>
            {
                Ok(entry.outcome.clone())
            }
            _ => Ok(request.outcome(actor, "unknown")),
        }
    }
    fn journal_load(&self) -> Result<Journal> {
        let root = self
            .catalog_root
            .as_ref()
            .ok_or("routing directory missing")?;
        PrivateStore::open(root)?;
        let path = root.join("routing-journal.json");
        let journal: Journal = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if self.journal_version()? != 1 {
                    return error("routing journal missing; restore original evidence");
                }
                return Ok(Journal {
                    node: self.id.to_string(),
                    ..Default::default()
                });
            }
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > 4 * 1024 * 1024 => {
                return error("invalid routing journal file");
            }
            Ok(_) => khor_protocol::load(&path)?,
        };
        if !matches!(journal.version, 1 | 2)
            || journal.node != self.id.to_string()
            || journal.entries.len() > 16
            || journal.highwater.len() > 128
        {
            return error("invalid bounded routing journal");
        }
        let mut ids = BTreeSet::new();
        for entry in &journal.entries {
            let o = &entry.outcome;
            if !ids.insert((&o.actor, o.request))
                || o.route.node != journal.node
                || !matches!(o.state.as_str(), "unknown" | "complete")
                || (o.state == "complete") != o.response.is_some()
                || o.response
                    .as_ref()
                    .is_some_and(|r| r.bytes.len() > 32 * 1024 || !(100..=599).contains(&r.status))
                || journal
                    .highwater
                    .get(&o.actor)
                    .is_none_or(|high| o.request == 0 || o.request > *high)
                || !khor_protocol::valid_id(&entry.admission)
                || (journal.version == 1 && entry.authority.is_some())
                || entry
                    .authority
                    .as_ref()
                    .is_some_and(|a| a.len() != 64 || !a.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return error("invalid routing journal entry");
            }
            Fetch {
                route: o.route.clone(),
                request: o.request,
                path: entry.path.clone(),
            }
            .validate()?;
        }
        Ok(journal)
    }

    fn journal_edit<T>(&self, change: impl FnOnce(&mut Journal) -> Result<T>) -> Result<T> {
        let root = self
            .catalog_root
            .as_ref()
            .ok_or("routing directory missing")?;
        let _lock = policy::routing_lock(root.join("routing-journal.lock"))?;
        let mut journal = self.journal_load()?;
        let result = change(&mut journal)?;
        journal.version = 2;
        // Old startup rejects this unknown policy field before rewriting its epoch.
        // The marker also prevents a missing accepted journal becoming a fresh store.
        self.mark_journal_v2()?;
        if serde_json::to_vec(&journal)?.len() > 4 * 1024 * 1024 {
            return error("routing journal budget exceeded");
        }
        khor_protocol::save(&root.join("routing-journal.json"), &journal)?;
        Ok(result)
    }

    pub(super) fn reserve_fetch(
        &self,
        actor: DeviceId,
        request: &Fetch,
    ) -> Result<(Outcome, bool)> {
        request.validate()?;
        let ticket =
            self.route_ticket(actor, &request.route.resource, &request.route.generation)?;
        if ticket.0.info != request.route {
            return error("selected execution or exit changed");
        }
        let admission = self.admission(actor)?;
        let authority = ticket.1.fingerprint()?;
        self.journal_edit(|journal| {
            if let Some(entry) = journal.entries.iter().find(|e| {
                e.outcome.actor == actor.to_string() && e.outcome.request == request.request
            }) {
                if entry.outcome.route != request.route
                    || entry.path != request.path
                    || entry.admission != admission
                    || entry.authority.as_ref() != Some(&authority)
                {
                    return error("original request binding mismatch");
                }
                return Ok((entry.outcome.clone(), false));
            }
            let highwater = journal.highwater.entry(actor.to_string()).or_insert(0);
            if request.request <= *highwater {
                return Ok((request.outcome(actor, "retired"), false));
            }
            if journal.highwater.len() > 128 {
                return error("routing actor capacity");
            }
            *journal
                .highwater
                .get_mut(&actor.to_string())
                .ok_or("missing highwater")? = request.request;
            let outcome = request.outcome(actor, "unknown");
            if journal.entries.len() == 16 {
                journal.entries.remove(0);
            }
            journal.entries.push(Entry {
                outcome: outcome.clone(),
                path: request.path.clone(),
                admission,
                authority: Some(authority),
            });
            Ok((outcome, true))
        })
    }

    pub(super) fn fetch_receipt(&self, actor: DeviceId, request: &Fetch) -> Result<Outcome> {
        request.validate()?;
        let ticket =
            self.route_ticket(actor, &request.route.resource, &request.route.generation)?;
        if ticket.0.info != request.route {
            return error("selected execution or exit changed");
        }
        let admission = self.admission(actor)?;
        let authority = ticket.1.fingerprint()?;
        let journal = self.journal_load()?;
        let outcome =
            if let Some(entry) = journal.entries.into_iter().find(|e| {
                e.outcome.actor == actor.to_string() && e.outcome.request == request.request
            }) {
                if entry.outcome.route != request.route
                    || entry.path != request.path
                    || entry.admission != admission
                    || entry.authority.as_ref() != Some(&authority)
                {
                    return error("original request binding mismatch");
                }
                entry.outcome
            } else {
                request.outcome(
                    actor,
                    if journal
                        .highwater
                        .get(&actor.to_string())
                        .is_some_and(|high| request.request <= *high)
                    {
                        "retired"
                    } else {
                        "not_observed"
                    },
                )
            };
        if self.route_ticket(actor, &request.route.resource, &request.route.generation)? != ticket {
            return error("receipt authority changed while reading");
        }
        Ok(outcome)
    }

    pub(super) fn complete_fetch(
        &self,
        actor: DeviceId,
        request: &Fetch,
        result: HttpResult,
        expected: &(policy::Route, policy::Access),
    ) -> Result<Outcome> {
        if self.route_ticket(actor, &request.route.resource, &request.route.generation)?
            != *expected
        {
            return error("execution authority changed before completion");
        }
        let admission = self.admission(actor)?;
        let authority = expected.1.fingerprint()?;
        self.journal_edit(|journal| {
            let entry = journal
                .entries
                .iter_mut()
                .find(|e| {
                    e.outcome.actor == actor.to_string() && e.outcome.request == request.request
                })
                .ok_or("request retired while executing")?;
            if entry.outcome.route != request.route
                || entry.path != request.path
                || entry.outcome.state != "unknown"
                || entry.admission != admission
                || entry.authority.as_ref() != Some(&authority)
            {
                return error("original request changed");
            }
            entry.outcome.state = "complete".into();
            entry.outcome.response = Some(result);
            Ok(entry.outcome.clone())
        })?;
        if self.route_ticket(actor, &request.route.resource, &request.route.generation)?
            != *expected
        {
            return error("execution authority changed during completion");
        }
        self.fetch_receipt(actor, request)
    }
}
