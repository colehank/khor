//! Explicit local publication metadata; paths and policy stay on the provider.
use super::*;
use std::path::PathBuf;

mod discovery;
pub(crate) use discovery::authorize as authorize_workspace_discovery;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    kind: String,
    id: String,
    generation: String,
    source: PathBuf,
    grants: Vec<Access>,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Access {
    subject: String,
    admission: String,
    gateway: String,
    issued_ms: u64,
    until_ms: u64,
    id: String,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    node: String,
    #[serde(default)]
    gateway: String,
    publications: Vec<Publication>,
}
fn now_ms() -> Result<u64> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
fn capability(kind: &str) -> Result<&'static str> {
    match kind {
        "file" => Ok("read"),
        "workspace" => Ok("edit"),
        "agent" => Ok("invoke"),
        "quota" => Ok("inspect"),
        _ => error("unsupported resource kind"),
    }
}
fn load(path: &Path, node: DeviceId) -> Result<Record> {
    PrivateStore::open(path)?;
    let record: Record = match std::fs::symlink_metadata(path.join("catalog.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Record {
                node: node.to_string(),
                gateway: String::new(),
                publications: Vec::new(),
            });
        }
        Err(e) => return Err(e.into()),
        Ok(metadata) if metadata.len() > 1024 * 1024 => {
            return error("catalog publication budget exceeded");
        }
        Ok(_) => khor_protocol::load(&path.join("catalog.json"))?,
    };
    if (!record.gateway.is_empty() && !khor_protocol::valid_id(&record.gateway))
        || record.node != node.to_string()
        || record.publications.len() > 512
    {
        return error("invalid catalog publication record");
    }
    let mut seen = BTreeSet::new();
    for publication in &record.publications {
        capability(&publication.kind)?;
        if !khor_protocol::valid_id(&publication.id)
            || !khor_protocol::valid_id(&publication.generation)
            || !publication.source.is_absolute()
            || publication.grants.len() > 128
            || !seen.insert((&publication.kind, &publication.id))
        {
            return error("invalid publication");
        }
        let mut subjects = BTreeSet::new();
        for grant in &publication.grants {
            let subject: DeviceId = grant.subject.parse()?;
            if !subjects.insert(&grant.subject)
                || grant.until_ms.saturating_sub(grant.issued_ms) > 86_400_000
                || grant.gateway != record.gateway
                || subject.to_string() != grant.subject
                || !khor_protocol::valid_id(&grant.admission)
                || !khor_protocol::valid_id(&grant.id)
                || grant.issued_ms >= grant.until_ms
            {
                return error("invalid publication grant");
            }
        }
    }
    Ok(record)
}

/// Durable metadata needed to restore the host-side Zed registry after a
/// process restart. Filesystem paths never leave the executor, and the caller
/// must still revalidate each grant before serving an operation.
pub(crate) struct WorkspacePublication {
    pub id: String,
    pub generation: String,
    pub source: PathBuf,
    pub grants: Vec<WorkspaceAccess>,
}

pub(crate) struct WorkspaceAccess {
    pub subject: String,
    pub id: String,
    pub gateway: String,
    pub until_ms: u64,
}

pub(crate) fn workspace_publications(
    host: &PeerHost,
    live: bool,
) -> Result<Vec<WorkspacePublication>> {
    let root = host.catalog_root.as_ref().ok_or("catalog disabled")?;
    let record = load(root, host.id)?;
    if live {
        require_live_gateway(root)?;
        if host
            .catalog_gateway
            .lock()
            .map_err(|_| "catalog gateway poisoned")?
            .as_deref()
            != Some(record.gateway.as_str())
        {
            return error("catalog gateway changed");
        }
    }
    let pairing: Option<PairRecord> = host.store.read_record()?;
    if let Some(pairing) = &pairing {
        pairing.validate(host.id)?;
    }
    let now = authorization_time(now_ms()?, host.catalog_minimum()?)?;
    Ok(record
        .publications
        .into_iter()
        .filter(|publication| publication.kind == "workspace")
        .map(|publication| {
            let grants = publication
                .grants
                .iter()
                .filter_map(|grant| {
                    let pairing = pairing.as_ref()?;
                    let admission = pairing.admissions.get(&grant.subject)?;
                    let peer = grant.subject.parse::<DeviceId>().ok()?;
                    if !pairing.peers.contains(&grant.subject)
                        || !allowed(&publication, host.id, peer, admission, now)
                    {
                        return None;
                    }
                    Some(WorkspaceAccess {
                        subject: grant.subject.clone(),
                        id: grant.id.clone(),
                        gateway: grant.gateway.clone(),
                        until_ms: grant.until_ms,
                    })
                })
                .collect();
            WorkspacePublication {
                id: publication.id,
                generation: publication.generation,
                source: publication.source,
                grants,
            }
        })
        .collect())
}
fn edit(path: &Path, node: DeviceId, change: impl FnOnce(&mut Record) -> Result<()>) -> Result<()> {
    let deadline = std::time::Instant::now() + REQUEST;
    let _lock = loop {
        match khor_protocol::lock(&path.join("catalog-admin.lock")) {
            Ok(lock) => break lock,
            Err(error)
                if terminal::contended(error.as_ref()) && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(error) => return Err(error),
        }
    };
    let mut record = load(path, node)?;
    change(&mut record)?;
    let encoded = serde_json::to_vec(&record)?;
    if encoded.len() > 1024 * 1024 {
        return error("catalog publication budget exceeded");
    }
    khor_protocol::save(&path.join("catalog.json"), &record)
}
fn authorization_time(wall: u64, minimum: u64) -> Result<u64> {
    if wall.saturating_add(250) < minimum {
        return error("catalog clock moved backward");
    }
    Ok(wall.max(minimum))
}
#[cfg(windows)]
fn read_counter(_: &Path) -> Result<u64> {
    error("quota publication needs Unix")
}
#[cfg(unix)]
fn read_counter(path: &Path) -> Result<u64> {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    let before = std::fs::symlink_metadata(path)?;
    if !before.is_file() {
        return error("counter source is not a regular file");
    }
    let file = std::fs::File::open(path)?;
    let opened = file.metadata()?;
    let after = std::fs::symlink_metadata(path)?;
    if !opened.is_file()
        || !after.is_file()
        || before.dev() != opened.dev()
        || before.ino() != opened.ino()
        || after.dev() != opened.dev()
        || after.ino() != opened.ino()
    {
        return error("counter source changed while opening");
    }
    let mut value = String::new();
    file.take(129).read_to_string(&mut value)?;
    if value.len() > 128 {
        return error("quota counter too large");
    }
    Ok(value.trim().parse()?)
}
pub(crate) fn require_live_gateway(root: &Path) -> Result<()> {
    match khor_protocol::lock(&root.join("catalog-gateway.lock")) {
        Ok(_) => error("catalog service is not running; start it before granting"),
        Err(error) if terminal::contended(error.as_ref()) => Ok(()),
        Err(error) => Err(error),
    }
}
impl PeerHost {
    pub(in crate::peer) fn catalog_minimum(&self) -> Result<u64> {
        let minimum: u64 = (self.catalog_clock.0 + self.catalog_clock.1.elapsed())
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis()
            .try_into()?;
        let mut highwater = self
            .catalog_highwater
            .lock()
            .map_err(|_| "catalog clock poisoned")?;
        *highwater = (*highwater).max(minimum).max(now_ms()?);
        Ok(*highwater)
    }
    /// Prepare an exclusive service epoch. Retain the returned owner through serve.
    /// Read-only callers must not invoke this lifecycle operation.
    pub fn prepare_catalog_service(&self) -> Result<Option<std::fs::File>> {
        let Some(root) = self.catalog_root.as_ref() else {
            return Ok(None);
        };
        let record = match load(root, self.id) {
            Ok(record) => record,
            Err(_) => return Ok(None),
        };
        let owner = match khor_protocol::lock(&root.join("catalog-gateway.lock")) {
            Ok(owner) => owner,
            Err(error) if record.publications.is_empty() && terminal::contended(error.as_ref()) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let gateway = khor_protocol::token()?;
        let now = now_ms()?;
        edit(root, self.id, |record| {
            record.gateway = gateway.clone();
            for publication in &mut record.publications {
                if publication.kind == "workspace" {
                    publication.grants.retain(|grant| grant.until_ms > now);
                    for grant in &mut publication.grants {
                        grant.gateway = gateway.clone();
                    }
                } else {
                    publication.grants.clear();
                }
            }
            Ok(())
        })?;
        *self
            .catalog_gateway
            .lock()
            .map_err(|_| "catalog gateway poisoned")? = Some(gateway);
        Ok(Some(owner))
    }

    /// Configure a private metadata source directory, without initializing or writing it.
    pub fn with_catalog(mut self, path: &Path) -> Result<Self> {
        PrivateStore::open(path)?;
        self.catalog_root = Some(path.canonicalize()?);
        // A damaged optional catalog must not prevent status or other
        // authenticated services from starting. Zed requests re-read and
        // validate the catalog before execution, failing closed there.
        let _ = self.sync_zed_workspaces();
        Ok(self)
    }
    /// Stop peer gateways first. Existing Node and PTY state are untouched.
    pub fn rollback_pairing_record(&self) -> Result<()> {
        let root = self
            .catalog_root
            .as_ref()
            .ok_or("catalog directory not configured")?;
        let _owner = khor_protocol::lock(&root.join("catalog-gateway.lock"))?;
        let _forwarding = self.store.peer_relay_gateway_lock()?;
        self.store.update_record::<serde_json::Value>(|value| {
            let record: PairRecord = serde_json::from_value(value.clone())?;
            record.validate(self.id)?;
            let map = value.as_object_mut().ok_or("invalid pairing record")?;
            map.remove("admissions");
            map.remove("forwarding");
            map.insert("version".into(), serde_json::json!(1));
            Ok(())
        })
    }
    pub fn publish_resource(&self, kind: &str, id: &str, source: &Path) -> Result<()> {
        capability(kind)?;
        if !khor_protocol::valid_id(id) {
            return error("invalid resource ID");
        }
        let root = self.catalog_root.as_ref().ok_or("catalog disabled")?;
        let source = source.canonicalize()?;
        if kind == "workspace" && !source.is_dir() {
            return error("workspace source is not a directory");
        }
        let generation = khor_protocol::token()?;
        edit(root, self.id, |record| {
            if let Some(existing) = record
                .publications
                .iter_mut()
                .find(|p| p.kind == kind && p.id == id)
            {
                *existing = Publication {
                    kind: kind.into(),
                    id: id.into(),
                    generation,
                    source,
                    grants: Vec::new(),
                };
            } else {
                if record.publications.len() == 512 {
                    return error("publication capacity");
                }
                record.publications.push(Publication {
                    kind: kind.into(),
                    id: id.into(),
                    generation,
                    source,
                    grants: Vec::new(),
                });
            }
            Ok(())
        })
    }
    pub fn grant_resource(
        &self,
        kind: &str,
        id: &str,
        subject: DeviceId,
        ttl_ms: u64,
    ) -> Result<()> {
        capability(kind)?;
        if ttl_ms > 86_400_000 {
            return error("grant lifetime limit");
        }
        let root = self.catalog_root.as_ref().ok_or("catalog disabled")?;
        let preview = load(root, self.id)?;
        let publication = preview
            .publications
            .iter()
            .find(|p| p.kind == kind && p.id == id)
            .ok_or("resource not published")?;
        if ttl_ms == 0 {
            return edit(root, self.id, |record| {
                let publication = record
                    .publications
                    .iter_mut()
                    .find(|p| p.kind == kind && p.id == id)
                    .ok_or("resource not published")?;
                publication
                    .grants
                    .retain(|grant| grant.subject != subject.to_string());
                Ok(())
            });
        }
        if preview.gateway.is_empty() {
            return error("start catalog service before granting");
        }
        require_live_gateway(root)?;
        if publication.grants.len() >= 128
            && !publication
                .grants
                .iter()
                .any(|g| g.subject == subject.to_string())
        {
            return error("grant capacity");
        }
        let expected_generation = publication.generation.clone();
        let now = now_ms()?;
        let pairing: PairRecord = self.store.read_record()?.ok_or("not paired")?;
        pairing.validate(self.id)?;
        let admission = if let Some(admission) = pairing.admissions.get(&subject.to_string()) {
            admission.clone()
        } else {
            let mut issued = None;
            self.store.update_record::<PairRecord>(|record| {
                record.validate(self.id)?;
                if !record.peers.contains(&subject.to_string()) {
                    return error("subject not paired");
                }
                let admission = record
                    .admissions
                    .entry(subject.to_string())
                    .or_insert(khor_protocol::token()?);
                issued = Some(admission.clone());
                record.version = 2;
                Ok(())
            })?;
            issued.ok_or("admission unavailable")?
        };
        let expected_admission = admission.clone();
        edit(root, self.id, |record| {
            if record.gateway != preview.gateway {
                return error("catalog service changed; retry grant");
            }
            let gateway = record.gateway.clone();
            let publication = record
                .publications
                .iter_mut()
                .find(|p| p.kind == kind && p.id == id)
                .ok_or("resource not published")?;
            if publication.generation != expected_generation {
                return error("publication changed; retry grant");
            }
            publication
                .grants
                .retain(|g| g.subject != subject.to_string());
            if ttl_ms != 0 {
                if publication.grants.len() >= 128 {
                    return error("grant capacity");
                }
                publication.grants.push(Access {
                    subject: subject.to_string(),
                    admission,
                    gateway,
                    issued_ms: now,
                    until_ms: now.checked_add(ttl_ms).ok_or("time overflow")?,
                    id: khor_protocol::token()?,
                });
            }
            Ok(())
        })?;
        require_live_gateway(root)?;
        let current = load(root, self.id)?;
        if current.gateway != preview.gateway {
            return error("catalog service changed; retry grant");
        }
        let pairing: PairRecord = self.store.read_record()?.ok_or("not paired")?;
        pairing.validate(self.id)?;
        if pairing.admissions.get(&subject.to_string()) != Some(&expected_admission) {
            return error("admission changed; retry grant");
        }
        Ok(())
    }

    /// Revoke one subject or every subject for a durable publication.
    pub fn revoke_resource(&self, kind: &str, id: &str, subject: Option<DeviceId>) -> Result<()> {
        capability(kind)?;
        let root = self.catalog_root.as_ref().ok_or("catalog disabled")?;
        edit(root, self.id, |record| {
            let publication = record
                .publications
                .iter_mut()
                .find(|p| p.kind == kind && p.id == id)
                .ok_or("resource not published")?;
            match subject {
                Some(subject) => publication
                    .grants
                    .retain(|grant| grant.subject != subject.to_string()),
                None => publication.grants.clear(),
            }
            Ok(())
        })
    }
}

/// Bounded bytes from the selected provider. No filesystem path crosses the wire.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileChunk {
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub offset: u64,
    pub length: u64,
    pub revision: String,
    pub bytes: Vec<u8>,
    pub eof: bool,
}

impl PeerHost {
    #[cfg(unix)]
    fn file_ticket(
        &self,
        peer: DeviceId,
        id: &str,
        generation: &str,
    ) -> Result<(Publication, String)> {
        if !khor_protocol::valid_id(id) || !khor_protocol::valid_id(generation) {
            return error("invalid selected file");
        }
        let root = self.catalog_root.as_ref().ok_or("catalog disabled")?;
        if peer != self.id {
            require_live_gateway(root)?;
        }
        let record = load(root, self.id)?;
        if peer != self.id
            && self
                .catalog_gateway
                .lock()
                .map_err(|_| "catalog gateway poisoned")?
                .as_deref()
                != Some(record.gateway.as_str())
        {
            return error("catalog gateway changed");
        }
        let publication = record
            .publications
            .into_iter()
            .find(|p| p.kind == "file" && p.id == id && p.generation == generation)
            .ok_or("selected file unavailable")?;
        let now = authorization_time(now_ms()?, self.catalog_minimum()?)?;
        let admission = if peer == self.id {
            String::new()
        } else {
            let pairing: PairRecord = self.store.read_record()?.ok_or("not paired")?;
            pairing.validate(self.id)?;
            if !pairing.peers.contains(&peer.to_string()) {
                return error("file access denied");
            }
            let admission = pairing
                .admissions
                .get(&peer.to_string())
                .ok_or("file access denied")?;
            if !allowed(&publication, self.id, peer, admission, now) {
                return error("file access denied");
            }
            admission.clone()
        };
        // Unrelated subjects' policy changes do not interrupt this reader.
        let mut publication = publication;
        publication.grants.retain(|g| g.subject == peer.to_string());
        Ok((publication, admission))
    }

    #[cfg(windows)]
    pub fn read_selected_file(
        &self,
        _: DeviceId,
        _: &str,
        _: &str,
        _: u64,
        _: Option<&str>,
    ) -> Result<FileChunk> {
        error("remote file publication needs Unix")
    }

    #[cfg(unix)]
    /// Execute against live source authority, never a discovery snapshot.
    /// Call on a bounded blocking worker; revalidate policy and file identity after IO.
    pub fn read_selected_file(
        &self,
        peer: DeviceId,
        id: &str,
        generation: &str,
        offset: u64,
        revision: Option<&str>,
    ) -> Result<FileChunk> {
        use std::io::{Read, Seek, SeekFrom};
        use std::os::unix::fs::MetadataExt;
        use std::os::unix::fs::OpenOptionsExt;
        if offset != 0 && revision.is_none() {
            return error("continuing file reads require the original revision");
        }
        let ticket = self.file_ticket(peer, id, generation)?;
        let path = &ticket.0.source;
        if path.canonicalize()? != *path {
            return error("published file path changed");
        }
        let before = std::fs::symlink_metadata(path)?;
        if !before.is_file() {
            return error("selected source is not a regular file");
        }
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let opened = file.metadata()?;
        let identity = |m: &std::fs::Metadata| {
            khor_protocol::digest(
                format!(
                    "file-revision-v1:{generation}:{}-{}-{}-{}-{}-{}-{}",
                    m.dev(),
                    m.ino(),
                    m.len(),
                    m.mtime(),
                    m.mtime_nsec(),
                    m.ctime(),
                    m.ctime_nsec()
                )
                .as_bytes(),
            )
        };
        let version = identity(&opened);
        if !opened.is_file()
            || identity(&before) != version
            || revision.is_some_and(|r| r != version)
        {
            return error("selected file revision changed");
        }
        if offset > opened.len() {
            return error("file cursor outside revision");
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        file.by_ref().take(16 * 1024).read_to_end(&mut bytes)?;
        let after = std::fs::symlink_metadata(path)?;
        if !after.is_file()
            || identity(&after) != version
            || identity(&file.metadata()?) != version
            || path.canonicalize()? != *path
        {
            return error("selected file changed while reading");
        }
        if self.file_ticket(peer, id, generation)? != ticket {
            return error("file authorization changed");
        }
        Ok(FileChunk {
            node: self.id.to_string(),
            resource: id.into(),
            generation: generation.into(),
            offset,
            length: opened.len(),
            eof: offset + bytes.len() as u64 == opened.len(),
            revision: version,
            bytes,
        })
    }
}

fn allowed(
    publication: &Publication,
    node: DeviceId,
    subject: DeviceId,
    admission: &str,
    now: u64,
) -> bool {
    publication.grants.iter().any(|grant| {
        grant.admission == admission
            && khor_trust::TimedAccess {
                subject: &grant.subject,
                node: &node.to_string(),
                resource: &publication.id,
                generation: &publication.generation,
                operation: &publication.kind,
                issued_ms: grant.issued_ms,
                until_ms: grant.until_ms,
            }
            .allows(
                &subject.to_string(),
                &node.to_string(),
                &publication.id,
                &publication.generation,
                &publication.kind,
                now,
            )
    })
}
pub(super) fn snapshot(
    root: &Path,
    store: &PrivateStore,
    node: DeviceId,
    subject: DeviceId,
    minimum_ms: u64,
    gateway: Option<&str>,
) -> Result<Vec<Entry>> {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let record = load(root, node)?;
    if record.publications.is_empty() {
        return Ok(Vec::new());
    }
    if gateway != Some(record.gateway.as_str()) {
        return error("catalog gateway not active on this service");
    }
    let started = std::time::Instant::now();
    let observed = authorization_time(now_ms()?, minimum_ms)?;
    let pairing: PairRecord = store.read_record()?.ok_or("not paired")?;
    pairing.validate(node)?;
    let Some(admission) = pairing.admissions.get(&subject.to_string()) else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for publication in &record.publications {
        use khor_resource_graph::{Availability, Resource, ResourceKind, Scope};
        let resource = Resource {
            scope: Scope {
                node: node.to_string(),
                resource: publication.id.clone(),
                capability: capability(&publication.kind)?.into(),
            },
            kind: match publication.kind.as_str() {
                "file" => ResourceKind::File,
                "workspace" => ResourceKind::Workspace,
                "agent" => ResourceKind::Agent,
                _ => ResourceKind::Quota,
            },
            availability: Availability::Unknown,
            updated_at: std::time::SystemTime::UNIX_EPOCH + Duration::from_millis(observed),
        };
        if khor_resource_graph::catalog_by([&resource], |_| {
            allowed(publication, node, subject, admission, observed)
        })
        .is_empty()
        {
            continue;
        }
        let mut amount = None;
        let (availability, evidence) = match std::fs::symlink_metadata(&publication.source) {
            Ok(metadata) if metadata.is_file() => match publication.kind.as_str() {
                "file" => ("available", "file_present"),
                #[cfg(unix)]
                "agent" if metadata.permissions().mode() & 0o111 != 0 => {
                    ("unknown", "executable_present")
                }
                "agent" => ("unavailable", "not_executable"),
                "quota" => {
                    let count = read_counter(&publication.source);
                    match count {
                        Ok(remaining) => {
                            amount = Some(remaining);
                            if remaining == 0 {
                                ("unavailable", "exhausted")
                            } else {
                                ("available", "remaining")
                            }
                        }
                        Err(_) => ("unknown", "counter_unreadable"),
                    }
                }
                _ => ("unknown", "unsupported"),
            },
            Ok(metadata) if metadata.is_dir() && publication.kind == "workspace" => {
                ("available", "workspace_present")
            }
            Ok(_) => ("unavailable", "not_a_file"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ("unavailable", "source_missing"),
            Err(_) => ("unknown", "source_unreadable"),
        };
        entries.push(Entry {
            node: node.to_string(),
            resource: publication.id.clone(),
            generation: publication.generation.clone(),
            kind: publication.kind.clone(),
            capability: capability(&publication.kind)?.into(),
            availability: availability.into(),
            updated_ms: observed,
            input_ready: None,
            writer_attached: None,
            amount,
            evidence: Some(evidence.into()),
        });
    }
    let finished = now_ms()?;
    let expected =
        observed.saturating_add(started.elapsed().as_millis().try_into().unwrap_or(u64::MAX));
    if finished.saturating_add(250) < expected {
        return error("catalog clock moved backward");
    }
    let current = load(root, node)?;
    let pairing_now: PairRecord = store.read_record()?.ok_or("not paired")?;
    pairing_now.validate(node)?;
    if pairing_now.admissions.get(&subject.to_string()) != Some(admission) {
        return error("admission changed");
    }
    let policy = |record: &Record| -> Result<Vec<u8>> {
        let visible: Vec<_> = record
            .publications
            .iter()
            .filter(|p| p.grants.iter().any(|g| g.subject == subject.to_string()))
            .map(|p| {
                (
                    p.kind.clone(),
                    p.id.clone(),
                    p.generation.clone(),
                    p.source.clone(),
                    p.grants
                        .iter()
                        .filter(|g| g.subject == subject.to_string())
                        .cloned()
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        Ok(serde_json::to_vec(&visible)?)
    };
    if policy(&record)? != policy(&current)?
        || current
            .publications
            .iter()
            .filter(|p| {
                entries
                    .iter()
                    .any(|e| e.kind == p.kind && e.resource == p.id)
            })
            .any(|p| !allowed(p, node, subject, admission, finished.max(expected)))
    {
        return error("publication authorization changed; retry discovery");
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_tolerance_never_revives_an_expired_grant() {
        let now = authorization_time(100, 200).unwrap();
        assert_eq!(now, 200);
        assert!(authorization_time(100, 400).is_err());
        let access = khor_trust::TimedAccess {
            subject: "s",
            node: "n",
            resource: "r",
            generation: "g",
            operation: "inspect",
            issued_ms: 1,
            until_ms: 150,
        };
        assert!(!access.allows("s", "n", "r", "g", "inspect", now));
    }
    #[cfg(unix)]
    #[test]
    fn publication_rejects_unpaired_subject_bad_ttl_duplicate_policy_and_backward_clock() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let owner = PeerHost::initialize(directory.path())
            .unwrap()
            .with_catalog(directory.path())
            .unwrap();
        let visitor_directory = tempfile::tempdir().unwrap();
        std::fs::set_permissions(
            visitor_directory.path(),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        let visitor = PeerHost::initialize(visitor_directory.path()).unwrap();
        let source = directory.path().join("source");
        std::fs::write(&source, "resource").unwrap();
        owner.publish_resource("file", "file", &source).unwrap();
        let _gateway = owner.prepare_catalog_service().unwrap();
        assert!(
            owner
                .grant_resource("file", "file", visitor.id(), 10_000)
                .is_err()
        );
        owner.set_pair(visitor.id(), true).unwrap();
        assert!(
            owner
                .grant_resource("file", "file", visitor.id(), 86_400_001)
                .is_err()
        );
        owner
            .grant_resource("file", "file", visitor.id(), 10_000)
            .unwrap();
        assert!(
            snapshot(
                directory.path(),
                &owner.store,
                owner.id(),
                visitor.id(),
                now_ms().unwrap() + 10_000,
                owner.catalog_gateway.lock().unwrap().as_deref()
            )
            .is_err()
        );
        let mut record = load(directory.path(), owner.id()).unwrap();
        let duplicate = record.publications[0].grants[0].clone();
        record.publications[0].grants.push(duplicate);
        khor_protocol::save(&directory.path().join("catalog.json"), &record).unwrap();
        assert!(load(directory.path(), owner.id()).is_err());
        for name in ["identity.key", "identity.id", "peers.json"] {
            std::fs::remove_file(directory.path().join(name)).unwrap();
        }
        assert!(PeerHost::initialize(directory.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn workspace_publication_is_visible_as_an_editable_resource() {
        let root = tempfile::tempdir().unwrap();
        let owner_root = root.path().join("owner");
        let visitor_root = root.path().join("visitor");
        let workspace = root.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let owner = PeerHost::initialize(&owner_root)
            .unwrap()
            .with_catalog(&owner_root)
            .unwrap();
        let visitor = PeerHost::initialize(&visitor_root).unwrap();
        owner.set_pair(visitor.id(), true).unwrap();
        visitor.set_pair(owner.id(), true).unwrap();
        let _service = owner.prepare_catalog_service().unwrap().unwrap();
        owner
            .publish_resource("workspace", "zed", &workspace)
            .unwrap();
        owner
            .grant_resource("workspace", "zed", visitor.id(), 60_000)
            .unwrap();
        let gateway = owner.catalog_gateway.lock().unwrap().clone();
        let entries = snapshot(
            &owner_root,
            &owner.store,
            owner.id(),
            visitor.id(),
            now_ms().unwrap(),
            gateway.as_deref(),
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, "workspace");
        assert_eq!(entries[0].capability, "edit");
        assert_eq!(entries[0].availability, "available");
    }
}
