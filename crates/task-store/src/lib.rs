//! One authoritative, bounded transactional task store. Opening never dispatches work.
pub use khor_workbench::durable;
use khor_workbench::durable::*;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};
mod artifacts;
mod coordination;
mod files;
mod runs;
mod sessions;
pub use artifacts::Output;
pub use coordination::delegation::{
    DispatchOrigin, DispatchPayload, EffectObservation, EffectOrigin, FixtureTarget, ReceiptAccess,
};
pub use durable::SessionBinding;
pub use runs::{Claim, RunSubmission};

const ROWS: TableDefinition<&str, &[u8]> = TableDefinition::new("task_records_v1");
const META: TableDefinition<&str, &[u8]> = TableDefinition::new("task_meta_v1");
const VERSION: u32 = 2;
const CAPACITY: u64 = 64 * 1024 * 1024;
const TASKS: u64 = 10000;
// An existing Head can grow by one byte when JSON true becomes false.
// This space cannot be consumed by accepting or editing work.
const CONTROL_RESERVE: u64 = TASKS;
const MAX_ROW: usize = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub version: u32,
    pub node: String,
    pub generation: String,
}
impl Identity {
    fn validate(&self, owner: &str) -> Result<(), Error> {
        if self.version != VERSION {
            return Err(Error::Unsupported);
        }
        if self.node != owner || !valid_id(owner) || !valid_id(&self.generation) {
            return Err(Error::WrongStore);
        }
        Ok(())
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Budget {
    tasks: u64,
    bytes: u64,
    reserved: u64,
    control_bytes: u64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    task: TaskRef,
    creator: Principal,
    revision: u64,
    input_version: Option<String>,
    view: bool,
    // A legacy/newly submitted task starts creator-only while retaining the
    // historical `view=true` bit. This marker records that the owner explicitly
    // changed progress visibility and is required before paired viewers are let
    // through. Missing fields in old rows stay creator-only by default.
    #[serde(skip, default)]
    explicit_view: u8,
    creation: String,
    creation_fingerprint: String,
    runs: u64,
    latest_run: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestIndex {
    fingerprint: String,
    task: TaskRef,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Submission {
    pub applied: bool,
    pub progress: Progress,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Usage {
    pub tasks: u64,
    pub logical_bytes: u64,
    pub capacity: u64,
    pub control_reserve: u64,
    pub reserved_bytes: u64,
}

pub struct Store {
    db: Database,
    identity: Identity,
    epoch: u64,
}

impl Store {
    pub fn usage(&self, administrator: &Principal) -> Result<Usage, Error> {
        administrator.validate()?;
        if administrator.device != self.identity.node || administrator.admission != "owner" {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        Ok(Usage {
            tasks: budget.tasks,
            logical_bytes: budget.bytes,
            capacity: CAPACITY,
            control_reserve: CONTROL_RESERVE,
            reserved_bytes: budget.reserved,
        })
    }
    /// Only an explicitly new directory may be initialized. Partial initialization is preserved.
    pub fn initialize(path: &Path, owner: &str) -> Result<Self, Error> {
        if !valid_id(owner) {
            return Err(Error::Invalid);
        }
        files::new_directory(path)?;
        let identity = Identity {
            version: VERSION,
            node: owner.into(),
            generation: new_id()?,
        };
        let mut file = files::new_file(&path.join("store.json"))?;
        file.write_all(&serde_json::to_vec(&identity).map_err(|_| Error::Storage)?)
            .map_err(|_| Error::Storage)?;
        file.sync_all().map_err(|_| Error::Storage)?;
        drop(file);
        let database = files::new_file(&path.join("tasks.redb"))?;
        drop(database);
        let db = builder()
            .create(path.join("tasks.redb"))
            .map_err(database_error)?;
        let tx = db.begin_write().map_err(|_| Error::Storage)?;
        {
            let mut meta = tx.open_table(META).map_err(|_| Error::Storage)?;
            insert_meta(&mut meta, "identity", &identity)?;
            insert_meta(&mut meta, "epoch", &1u64)?;
            // Meta is a constant-size envelope, separate from the live-record budget.
            insert_meta(&mut meta, "budget", &Budget::default())?;
            tx.open_table(ROWS).map_err(|_| Error::Storage)?;
        }
        tx.commit().map_err(|_| Error::Storage)?;
        files::sync_directory(path)?;
        Ok(Self {
            db,
            identity,
            epoch: 1,
        })
    }

    pub fn open(path: &Path, owner: &str) -> Result<Self, Error> {
        files::check_directory(path)?;
        let mut header = files::read_file(&path.join("store.json"), 4096)?;
        let mut bytes = Vec::new();
        Read::by_ref(&mut header)
            .take(4097)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Storage)?;
        if bytes.len() > 4096 {
            return Err(Error::Corrupt);
        }
        let identity: Identity = serde_json::from_slice(&bytes).map_err(|_| Error::Corrupt)?;
        identity.validate(owner)?;
        files::read_file(&path.join("tasks.redb"), u64::MAX)?;
        let db = builder()
            .open(path.join("tasks.redb"))
            .map_err(database_error)?;
        let tx = db.begin_write().map_err(|_| Error::Storage)?;
        let epoch;
        {
            let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
            let stored: Identity = get(&meta, "identity")?.ok_or(Error::Corrupt)?;
            if stored != identity {
                return Err(Error::Corrupt);
            }
            let previous: u64 = get(&meta, "epoch")?.ok_or(Error::Corrupt)?;
            epoch = previous.checked_add(1).ok_or(Error::Capacity)?;
            let budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
            if budget.tasks > TASKS
                || budget.control_bytes > budget.tasks
                || budget.bytes < budget.control_bytes
                || budget
                    .bytes
                    .checked_sub(budget.control_bytes)
                    .and_then(|n| n.checked_add(budget.reserved))
                    .is_none_or(|n| n > CAPACITY)
            {
                return Err(Error::Corrupt);
            }
            insert_meta(&mut meta, "epoch", &epoch)?;
            // Validate the required table instead of silently creating it during recovery.
            let read = db.begin_read().map_err(|_| Error::Storage)?;
            read.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        }
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(Self {
            db,
            identity,
            epoch,
        })
    }
    pub fn identity(&self) -> &Identity {
        &self.identity
    }
    pub fn writer_epoch(&self) -> u64 {
        self.epoch
    }
    pub fn close(self) -> Result<(), Error> {
        self.db.close().map_err(database_error)
    }
    fn check_ref(&self, task: &TaskRef) -> Result<(), Error> {
        task.validate()?;
        if task.node != self.identity.node || task.store != self.identity.generation {
            return Err(Error::WrongStore);
        }
        Ok(())
    }

    pub fn submit(
        &self,
        principal: &Principal,
        store: &str,
        request: &str,
        definition: &Definition,
    ) -> Result<Submission, Error> {
        principal.validate()?;
        definition.validate()?;
        if !valid_id(request) {
            return Err(Error::Invalid);
        }
        if store != self.identity.generation {
            return Err(Error::WrongStore);
        }
        let key = format!("submit:{}", fingerprint(&(principal, request))?);
        let expected = fingerprint(&("task-submission-v1", principal, definition))?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        if let Some(index) = get::<RequestIndex>(&records, &key)? {
            if index.fingerprint != expected {
                return Err(Error::Conflict);
            }
            let head = self.head(&records, &meta, principal, &index.task)?;
            if head.creation != key || head.creation_fingerprint != index.fingerprint {
                return Err(Error::Corrupt);
            }
            let current = self.definition(&records, &head.task, head.revision)?;
            let progress = self.progress_with_runs(&records, &head, &current)?;
            return Ok(Submission {
                applied: false,
                progress,
            });
        }
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        if budget.tasks >= TASKS {
            return Err(Error::Capacity);
        }
        let task = TaskRef {
            node: self.identity.node.clone(),
            store: self.identity.generation.clone(),
            task: new_id()?,
        };
        let head = Head {
            task: task.clone(),
            creator: principal.clone(),
            revision: 1,
            input_version: definition.input_version()?,
            view: true,
            explicit_view: 0,
            creation: key.clone(),
            creation_fingerprint: expected.clone(),
            runs: 0,
            latest_run: None,
        };
        put(
            &mut records,
            &mut budget,
            &format!("task:{}", task.task),
            &head,
        )?;
        put(
            &mut records,
            &mut budget,
            &format!("revision:{}:1", task.task),
            definition,
        )?;
        put(
            &mut records,
            &mut budget,
            &key,
            &RequestIndex {
                fingerprint: expected,
                task,
            },
        )?;
        budget.tasks += 1;
        save_budget(&mut meta, &budget)?;
        let result = Submission {
            applied: true,
            progress: self.progress_with_runs(&records, &head, definition)?,
        };
        drop(records);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(result)
    }

    pub fn lookup(&self, principal: &Principal, request: &str) -> Result<Option<Progress>, Error> {
        principal.validate()?;
        if !valid_id(request) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let key = format!("submit:{}", fingerprint(&(principal, request))?);
        let Some(index) = get::<RequestIndex>(&records, &key)? else {
            return Ok(None);
        };
        let head = self.head(&records, &meta, principal, &index.task)?;
        if head.creation != key || head.creation_fingerprint != index.fingerprint {
            return Err(Error::Corrupt);
        }
        let definition = self.definition(&records, &head.task, head.revision)?;
        Ok(Some(self.progress_with_runs(
            &records,
            &head,
            &definition,
        )?))
    }
    /// Discover only currently visible references. The Host must additionally
    /// fence each immutable creator against its current pairing admission.
    /// No private definition, hidden count, or hidden identifier leaves this API.
    /// The existing task-key index also covers stores written by older clients.
    pub fn discover(
        &self,
        principal: &Principal,
        after: Option<&TaskRef>,
        mut admitted: impl FnMut(&Principal) -> bool,
    ) -> Result<Vec<TaskRef>, Error> {
        principal.validate()?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        if let Some(after) = after {
            let head = self.head(&records, &meta, principal, after)?;
            if !admitted(&head.creator) {
                return Err(Error::NotVisible);
            }
        }
        let mut visible = Vec::new();
        // The store's existing admission limit bounds this index to 10,000
        // heads. Do not walk revisions, runs, artifacts or private definitions.
        let lower = after
            .map(|task| std::ops::Bound::Excluded(format!("task:{}", task.task)))
            .unwrap_or_else(|| std::ops::Bound::Included("task:".to_owned()));
        for row in records
            .range::<&str>((
                lower.as_ref().map(|key| key.as_str()),
                std::ops::Bound::Excluded("task;"),
            ))
            .map_err(|_| Error::Corrupt)?
        {
            let (key, value) = row.map_err(|_| Error::Corrupt)?;
            if value.value().len() > MAX_ROW {
                return Err(Error::Corrupt);
            }
            let head: Head = serde_json::from_slice(value.value()).map_err(|_| Error::Corrupt)?;
            if key.value() != format!("task:{}", head.task.task) {
                return Err(Error::Corrupt);
            }
            match self.head(&records, &meta, principal, &head.task) {
                Ok(head) if admitted(&head.creator) => {
                    visible.push(head.task);
                    if visible.len() == 64 {
                        break;
                    }
                }
                Ok(_) | Err(Error::NotVisible) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(visible)
    }

    pub fn inspect(&self, principal: &Principal, task: &TaskRef) -> Result<Progress, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.head(&records, &meta, principal, task)?;
        let definition = self.definition(&records, task, head.revision)?;
        self.progress_with_runs(&records, &head, &definition)
    }
    /// Return the immutable creator identity for Host admission fencing.
    /// Callers must still perform the operation-specific visibility check.
    pub fn task_creator(&self, task: &TaskRef) -> Result<Principal, Error> {
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        Ok(self.load_head(&records, &meta, task)?.creator)
    }
    pub fn revise(
        &self,
        principal: &Principal,
        task: &TaskRef,
        expected_revision: u64,
        request: &str,
        definition: &Definition,
    ) -> Result<Submission, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        definition.validate()?;
        if !valid_id(request) || expected_revision == 0 {
            return Err(Error::Invalid);
        }
        let key = format!("edit:{}", fingerprint(&(principal, task, request))?);
        let expected = fingerprint(&("task-edit-v1", expected_revision, definition))?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut head = self.controlled_head(&records, &meta, principal, task)?;
        if let Some(index) = get::<RequestIndex>(&records, &key)? {
            if index.fingerprint != expected || index.task != *task {
                return Err(Error::Conflict);
            }
            let definition = self.definition(&records, task, head.revision)?;
            return Ok(Submission {
                applied: false,
                progress: self.progress_with_runs(&records, &head, &definition)?,
            });
        }
        if head.revision != expected_revision {
            return Err(Error::Conflict);
        }
        if head.revision >= MAX_REVISIONS {
            return Err(Error::Capacity);
        }
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        head.revision += 1;
        head.input_version = definition.input_version()?;
        put(
            &mut records,
            &mut budget,
            &format!("task:{}", task.task),
            &head,
        )?;
        put(
            &mut records,
            &mut budget,
            &format!("revision:{}:{}", task.task, head.revision),
            definition,
        )?;
        put(
            &mut records,
            &mut budget,
            &key,
            &RequestIndex {
                fingerprint: expected,
                task: task.clone(),
            },
        )?;
        save_budget(&mut meta, &budget)?;
        let result = Submission {
            applied: true,
            progress: self.progress_with_runs(&records, &head, definition)?,
        };
        drop(records);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(result)
    }
    /// The Host uses private detail for an explicitly claimed execution; progress never contains it.
    pub fn input_version(
        &self,
        principal: &Principal,
        task: &TaskRef,
        revision: u64,
    ) -> Result<Option<String>, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.head(&records, &meta, principal, task)?;
        if revision == 0 || revision > head.revision {
            return Err(Error::NotVisible);
        }
        self.definition(&records, task, revision)?.input_version()
    }
    pub fn set_progress_access(
        &self,
        administrator: &Principal,
        task: &TaskRef,
        allowed: bool,
    ) -> Result<(), Error> {
        administrator.validate()?;
        self.check_ref(task)?;
        if administrator.device != self.identity.node || administrator.admission != "owner" {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let key = format!("task:{}", task.task);
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut head = self.load_head(&records, &meta, task)?;
        let previous = head.view;
        let previous_explicit = head.explicit_view != 0;
        head.view = allowed;
        head.explicit_view = 1;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        // Only an explicitly revoked row consumes control-reserve space. The
        // creator-only default (`view=true, explicit_view=0`) is compact,
        // while each explicit false transition reserves one fixed byte.
        let previous_control = previous_explicit && !previous;
        let current_control = head.explicit_view != 0 && !head.view;
        if previous_control != current_control {
            budget.control_bytes = if current_control {
                budget.control_bytes.checked_add(1)
            } else {
                budget.control_bytes.checked_sub(1)
            }
            .ok_or(Error::Corrupt)?;
        }
        if budget.control_bytes > budget.tasks {
            return Err(Error::Corrupt);
        }
        let limit = data_limit(&budget)?;
        put_with_limit(&mut records, &mut budget, &key, &head, limit)?;
        let marker = serde_json::to_vec(&head.explicit_view).map_err(|_| Error::Invalid)?;
        meta.insert(visibility_key(task).as_str(), marker.as_slice())
            .map_err(|_| Error::Storage)?;
        if previous != allowed || !previous_explicit {
            coordination::invalidate_task(&tx, &meta, &mut budget, task, &head.creator)?;
        }
        save_budget(&mut meta, &budget)?;
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)
    }

    fn head(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        principal: &Principal,
        task: &TaskRef,
    ) -> Result<Head, Error> {
        let head = self.load_head(records, meta, task)?;
        if !self.is_owner(principal)
            && (!head.view || (head.explicit_view == 0 && head.creator != *principal))
        {
            return Err(Error::NotVisible);
        }
        Ok(head)
    }

    // Progress sharing and body grants cannot delegate control. Keep this check
    // in the same transaction as the edit, including idempotent request lookups.
    fn controlled_head(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        principal: &Principal,
        task: &TaskRef,
    ) -> Result<Head, Error> {
        let head = self.head(records, meta, principal, task)?;
        if !self.is_owner(principal) && head.creator != *principal {
            return Err(Error::NotVisible);
        }
        Ok(head)
    }

    fn load_head(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        task: &TaskRef,
    ) -> Result<Head, Error> {
        self.check_ref(task)?;
        let mut head: Head =
            get(records, &format!("task:{}", task.task))?.ok_or(Error::NotVisible)?;
        head.explicit_view = get(meta, &visibility_key(task))?.unwrap_or(0);
        if head.task != *task
            || head.revision == 0
            || head.revision > MAX_REVISIONS
            || head.runs > MAX_RUNS
            || (head.runs == 0) != head.latest_run.is_none()
            || head.latest_run.as_ref().is_some_and(|s| !valid_id(s))
            || head.creator.validate().is_err()
            || !valid_digest(&head.creation_fingerprint)
            || head.explicit_view > 1
            || !head
                .creation
                .strip_prefix("submit:")
                .is_some_and(valid_digest)
        {
            return Err(Error::Corrupt);
        }
        Ok(head)
    }
    fn is_owner(&self, principal: &Principal) -> bool {
        principal.device == self.identity.node && principal.admission == "owner"
    }
    fn definition(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        task: &TaskRef,
        revision: u64,
    ) -> Result<Definition, Error> {
        let definition: Definition =
            get(records, &format!("revision:{}:{revision}", task.task))?.ok_or(Error::Corrupt)?;
        definition.validate().map_err(|_| Error::Corrupt)?;
        Ok(definition)
    }
}

fn builder() -> redb::Builder {
    let mut b = Database::builder();
    b.set_cache_size(2 * 1024 * 1024)
        .set_concurrency_mode(redb::ConcurrencyMode::ExclusiveWriter)
        .set_check_integrity_on_open(true);
    b
}
fn database_error(error: redb::DatabaseError) -> Error {
    match error {
        redb::DatabaseError::DatabaseAlreadyOpen => Error::Busy,
        _ => Error::Storage,
    }
}
fn visibility_key(task: &TaskRef) -> String {
    format!("task-visibility:{}", task.task)
}
fn new_id() -> Result<String, Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| Error::Storage)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
fn get<T: DeserializeOwned>(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> Result<Option<T>, Error> {
    let Some(value) = table.get(key).map_err(|_| Error::Corrupt)? else {
        return Ok(None);
    };
    if value.value().len() > MAX_ROW {
        return Err(Error::Corrupt);
    }
    Ok(Some(
        serde_json::from_slice(value.value()).map_err(|_| Error::Corrupt)?,
    ))
}
fn put(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    budget: &mut Budget,
    key: &str,
    value: &impl Serialize,
) -> Result<(), Error> {
    put_with_limit(table, budget, key, value, data_limit(budget)?)
}
fn data_limit(budget: &Budget) -> Result<u64, Error> {
    CAPACITY
        .checked_add(budget.control_bytes)
        .and_then(|n| n.checked_sub(budget.reserved))
        .ok_or(Error::Capacity)
}
fn put_with_limit(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    budget: &mut Budget,
    key: &str,
    value: &impl Serialize,
    limit: u64,
) -> Result<(), Error> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::Invalid)?;
    put_bytes(table, budget, key, &bytes, limit)
}
fn put_bytes(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    budget: &mut Budget,
    key: &str,
    bytes: &[u8],
    limit: u64,
) -> Result<(), Error> {
    if bytes.len() > MAX_ROW {
        return Err(Error::Capacity);
    }
    let old = table
        .get(key)
        .map_err(|_| Error::Storage)?
        .map(|v| v.value().len() as u64);
    let cost = bytes.len() as u64 + if old.is_none() { key.len() as u64 } else { 0 };
    budget.bytes = budget
        .bytes
        .checked_sub(old.unwrap_or(0))
        .and_then(|n| n.checked_add(cost))
        .ok_or(Error::Corrupt)?;
    if budget.bytes > limit {
        return Err(Error::Capacity);
    }
    table.insert(key, bytes).map_err(|_| Error::Storage)?;
    Ok(())
}
fn save_budget(
    meta: &mut redb::Table<'_, &'static str, &'static [u8]>,
    budget: &Budget,
) -> Result<(), Error> {
    let bytes = serde_json::to_vec(budget).map_err(|_| Error::Storage)?;
    meta.insert("budget", bytes.as_slice())
        .map_err(|_| Error::Storage)?;
    Ok(())
}
fn progress(head: &Head, definition: &Definition) -> Result<Progress, Error> {
    if head.input_version != definition.input_version()? {
        return Err(Error::Corrupt);
    }
    Ok(Progress {
        task: head.task.clone(),
        revision: head.revision,
        input_version: head.input_version.clone(),
        phase: if definition.ready() {
            TaskPhase::Ready
        } else {
            TaskPhase::Draft
        },
        latest_run: None,
    })
}

fn insert_meta(
    meta: &mut redb::Table<'_, &'static str, &'static [u8]>,
    key: &str,
    value: &impl Serialize,
) -> Result<(), Error> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::Storage)?;
    meta.insert(key, bytes.as_slice())
        .map_err(|_| Error::Storage)?;
    Ok(())
}

#[cfg(test)]
mod visibility_tests {
    use super::Head;

    #[test]
    fn legacy_head_without_explicit_visibility_stays_creator_only() {
        let value = serde_json::json!({
            "task": {"node":"node","store":"store","task":"task"},
            "creator": {"device":"creator","admission":"admission"},
            "revision": 1,
            "input_version": null,
            "view": true,
            "creation": "submit:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "creation_fingerprint": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "runs": 0,
            "latest_run": null
        });
        let head: Head = serde_json::from_value(value).expect("legacy head remains readable");
        assert!(head.view);
        assert_eq!(head.explicit_view, 0);
    }
}
