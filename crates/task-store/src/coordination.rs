//! Optional, versioned extension tables preserve the original v2 Task rows and budget.
use super::*;
use redb::TableHandle;
mod activity;
mod approvals;
pub(super) mod delegation;
#[cfg(test)]
mod tests;

const COORD_NAME: &str = "task_coordination_v1";
const COORD: TableDefinition<&str, &[u8]> = TableDefinition::new(COORD_NAME);
const HEADER: &str = "coordination-v1";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    version: u32,
    node: String,
    store: String,
    records: u64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestRow {
    manifest: Manifest,
    epoch: u64,
    active: u8,
    creation: String,
    fingerprint: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    fingerprint: String,
    id: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceFence {
    generation: String,
}

impl Store {
    pub fn manifest_origin(&self, administrator: &Principal, id: &str) -> Result<Manifest, Error> {
        administrator.validate()?;
        if !self.is_owner(administrator) {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        Ok(manifest_row(&coord, id)?.manifest)
    }
    /// Null is only a current observation. This query never recreates an expired intent.
    pub fn lookup_manifest(
        &self,
        principal: &Principal,
        request: &str,
        context: &ApprovalContext<'_>,
    ) -> Result<Option<ManifestStatus>, Error> {
        principal.validate()?;
        context.actor.validate()?;
        if !valid_id(request) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let key = format!("prepare:{}", fingerprint(&(principal, request))?);
        let Some(index) = lookup_index(&coord, &key)? else {
            return Ok(None);
        };
        let row = manifest_row(&coord, &index.id)?;
        let b = &row.manifest.binding;
        let original = PrepareManifest {
            task: b.task.clone(),
            revision: b.revision,
            artifact: b.artifact.clone(),
            target: b.target.clone(),
            request: request.into(),
        };
        if row.creation != key
            || row.fingerprint != index.fingerprint
            || b.initiator != *principal
            || fingerprint(&("prepare-manifest-v1", original))? != index.fingerprint
            || fingerprint(&(
                "delegation-operation-v1",
                &self.identity,
                principal,
                request,
            ))? != b.operation
        {
            return Err(Error::Corrupt);
        }
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        self.manifest_observer(&records, &meta, &coord, &row, principal, context.now)?;
        let applicable = match self.current_manifest(&records, &meta, &coord, &row, context) {
            Ok(()) => true,
            Err(Error::NotVisible | Error::NotReady | Error::Conflict) => false,
            Err(error) => return Err(error),
        };
        Ok(Some(ManifestStatus {
            manifest: row.manifest,
            applicable,
        }))
    }
    /// Explicit native initialization only. Missing tables after the marker are corruption.
    pub fn initialize_coordination(&self, administrator: &Principal) -> Result<bool, Error> {
        administrator.validate()?;
        if !self.is_owner(administrator) {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        if get::<Header>(&meta, HEADER)?.is_some() {
            self.coordination_header(&meta)?;
            let read = self.db.begin_read().map_err(|_| Error::Storage)?;
            read.open_table(COORD).map_err(|_| Error::Corrupt)?;
            return Ok(false);
        }
        let read = self.db.begin_read().map_err(|_| Error::Storage)?;
        match read.open_table(COORD) {
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            _ => return Err(Error::Corrupt),
        }
        tx.open_table(COORD).map_err(|_| Error::Storage)?;
        insert_meta(
            &mut meta,
            HEADER,
            &Header {
                version: 1,
                node: self.identity.node.clone(),
                store: self.identity.generation.clone(),
                records: 0,
            },
        )?;
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(true)
    }
    fn coordination_header(
        &self,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
    ) -> Result<Header, Error> {
        let header: Header = get(meta, HEADER)?.ok_or(Error::Unsupported)?;
        if header.version != 1 {
            return Err(Error::Unsupported);
        }
        if header.node != self.identity.node
            || header.store != self.identity.generation
            || header.records > MAX_COORDINATION
        {
            return Err(Error::Corrupt);
        }
        Ok(header)
    }
    pub fn prepare_manifest(
        &self,
        principal: &Principal,
        context: &ApprovalContext<'_>,
        request: &PrepareManifest,
    ) -> Result<ManifestSubmission, Error> {
        principal.validate()?;
        context.actor.validate()?;
        self.check_ref(&request.task)?;
        request.target.validate()?;
        if !valid_id(&request.request)
            || principal != context.actor
            || request.target.node == self.identity.node
        {
            return Err(Error::Invalid);
        }
        let target_authority = context
            .target_authority
            .filter(|proof| valid_digest(proof))
            .ok_or(Error::NotVisible)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.head(&records, &meta, principal, &request.task)?;
        if head.creator != *principal {
            return Err(Error::NotVisible);
        }
        if head.revision != request.revision {
            return Err(Error::Conflict);
        }
        let run = head.latest_run.as_ref().ok_or(Error::NotReady)?;
        let run = self.run_summary(self.run_record(&records, &head, run)?);
        let artifact = run
            .artifacts
            .iter()
            .find(|a| a.reference == request.artifact)
            .ok_or(Error::NotReady)?;
        if run.phase != RunPhase::Completed || run.task_revision != head.revision {
            return Err(Error::NotReady);
        }
        let (bytes, body_proof) = self.body_in(
            &records,
            &meta,
            principal,
            &request.artifact,
            context.body_authority,
            context.now,
        )?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let key = format!("prepare:{}", fingerprint(&(principal, &request.request))?);
        let expected = fingerprint(&("prepare-manifest-v1", request))?;
        if let Some(index) = lookup_index(&coord, &key)? {
            if index.fingerprint != expected {
                return Err(Error::Conflict);
            }
            let row = manifest_row(&coord, &index.id)?;
            if row.creation != key
                || row.fingerprint != index.fingerprint
                || row.manifest.binding.task != request.task
                || row.manifest.binding.initiator != *principal
            {
                return Err(Error::Corrupt);
            }
            self.current_manifest(&records, &meta, &coord, &row, context)?;
            return Ok(ManifestSubmission {
                applied: false,
                manifest: row.manifest,
            });
        }
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        let source_key = source_key(&request.artifact, principal)?;
        let fence = match get::<SourceFence>(&coord, &source_key)? {
            Some(fence) => {
                validate_fence(&fence)?;
                fence
            }
            None => {
                let fence = SourceFence {
                    generation: new_id()?,
                };
                cput(&mut coord, &mut header, &mut budget, &source_key, &fence)?;
                fence
            }
        };
        let task_key = task_key(&request.task, principal)?;
        let task_fence = match get::<SourceFence>(&coord, &task_key)? {
            Some(fence) => {
                validate_fence(&fence)?;
                fence
            }
            None => {
                let fence = SourceFence {
                    generation: new_id()?,
                };
                cput(&mut coord, &mut header, &mut budget, &task_key, &fence)?;
                fence
            }
        };
        let binding = ManifestBinding {
            task: request.task.clone(),
            revision: head.revision,
            input_version: head.input_version.ok_or(Error::NotReady)?,
            artifact: request.artifact.clone(),
            content_digest: digest(&bytes),
            byte_len: artifact.byte_len,
            initiator: principal.clone(),
            source_authority: fingerprint(&(
                "delegation-source-v1",
                &body_proof,
                &fence.generation,
                &task_fence.generation,
            ))?,
            target: request.target.clone(),
            target_authority: Some(target_authority.into()),
            operation: fingerprint(&(
                "delegation-operation-v1",
                &self.identity,
                principal,
                &request.request,
            ))?,
        };
        let manifest = Manifest::new(binding)?;
        let list_key = format!("task:{}", fingerprint(&request.task)?);
        let mut list: Vec<String> = get(&coord, &list_key)?.unwrap_or_default();
        if list.len() >= MAX_MANIFESTS {
            return Err(Error::Capacity);
        }
        list.push(manifest.id.clone());
        cput(&mut coord, &mut header, &mut budget, &list_key, &list)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &format!("manifest:{}", manifest.id),
            &ManifestRow {
                manifest: manifest.clone(),
                epoch: self.epoch,
                active: 1,
                creation: key.clone(),
                fingerprint: expected.clone(),
            },
        )?;
        let index = Index {
            fingerprint: expected,
            id: manifest.id.clone(),
        };
        cput(&mut coord, &mut header, &mut budget, &key, &index)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &fence_key(&key),
            &index,
        )?;
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(ManifestSubmission {
            applied: true,
            manifest,
        })
    }
    pub fn manifest_current(
        &self,
        principal: &Principal,
        id: &str,
        context: &ApprovalContext<'_>,
    ) -> Result<bool, Error> {
        principal.validate()?;
        context.actor.validate()?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let row = manifest_row(&coord, id)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        self.manifest_observer(&records, &meta, &coord, &row, principal, context.now)?;
        match self.current_manifest(&records, &meta, &coord, &row, context) {
            Ok(()) => Ok(true),
            Err(Error::NotVisible | Error::NotReady | Error::Conflict) => Ok(false),
            Err(error) => Err(error),
        }
    }
    pub fn revoke_manifest(&self, principal: &Principal, id: &str) -> Result<(), Error> {
        principal.validate()?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut row = manifest_record(&coord, id)?;
        if !self.is_owner(principal) && row.manifest.binding.initiator != *principal {
            return Err(Error::NotVisible);
        }
        row.active = 0;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &format!("manifest:{id}"),
            &row,
        )?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)
    }
    fn current_manifest(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        coord: &impl ReadableTable<&'static str, &'static [u8]>,
        row: &ManifestRow,
        context: &ApprovalContext<'_>,
    ) -> Result<(), Error> {
        let binding = &row.manifest.binding;
        if row.active != 1
            || row.epoch != self.epoch
            || binding.initiator != *context.actor
            || binding.target_authority.as_deref().is_none()
            || binding.target_authority.as_deref() != context.target_authority
            || !delegation::dispatch_scope_current(self, coord, &row.manifest, context.now)?
        {
            return Err(Error::NotVisible);
        }
        let head = self.head(records, meta, context.actor, &binding.task)?;
        if head.creator != *context.actor {
            return Err(Error::NotVisible);
        }
        if head.revision != binding.revision
            || head.input_version.as_ref() != Some(&binding.input_version)
        {
            return Err(Error::Conflict);
        }
        let run = head.latest_run.as_ref().ok_or(Error::NotReady)?;
        let run = self.run_summary(self.run_record(records, &head, run)?);
        if run.phase != RunPhase::Completed
            || run.task_revision != head.revision
            || !run
                .artifacts
                .iter()
                .any(|a| a.reference == binding.artifact && a.byte_len == binding.byte_len)
        {
            return Err(Error::NotReady);
        }
        let fence: SourceFence =
            get(coord, &source_key(&binding.artifact, context.actor)?)?.ok_or(Error::Corrupt)?;
        validate_fence(&fence)?;
        let task_fence: SourceFence =
            get(coord, &task_key(&binding.task, context.actor)?)?.ok_or(Error::Corrupt)?;
        validate_fence(&task_fence)?;
        let (bytes, proof) = self.body_in(
            records,
            meta,
            context.actor,
            &binding.artifact,
            context.body_authority,
            context.now,
        )?;
        if fingerprint(&(
            "delegation-source-v1",
            proof,
            fence.generation,
            task_fence.generation,
        ))? != binding.source_authority
            || digest(&bytes) != binding.content_digest
            || bytes.len() as u64 != binding.byte_len
        {
            return Err(Error::NotVisible);
        }
        Ok(())
    }
}

fn cput(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    header: &mut Header,
    budget: &mut Budget,
    key: &str,
    value: &impl Serialize,
) -> Result<(), Error> {
    if table.get(key).map_err(|_| Error::Corrupt)?.is_none() {
        header.records = header
            .records
            .checked_add(1)
            .filter(|n| *n <= MAX_COORDINATION)
            .ok_or(Error::Capacity)?;
    }
    put(table, budget, key, value)
}
fn manifest_record(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<ManifestRow, Error> {
    if !valid_digest(id) {
        return Err(Error::Invalid);
    }
    let row: ManifestRow = get(coord, &format!("manifest:{id}"))?.ok_or(Error::NotVisible)?;
    if row.manifest.id != id
        || row.manifest.validate().is_err()
        || row.epoch == 0
        || row.active > 1
        || !row
            .creation
            .strip_prefix("prepare:")
            .is_some_and(valid_digest)
        || !valid_digest(&row.fingerprint)
    {
        return Err(Error::Corrupt);
    }
    Ok(row)
}
fn manifest_row(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<ManifestRow, Error> {
    let row = manifest_record(coord, id)?;
    require_index(coord, &row.creation, &row.fingerprint, id)?;
    Ok(row)
}
fn fence_key(key: &str) -> String {
    format!("fence:{key}")
}
fn lookup_index(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> Result<Option<Index>, Error> {
    let index = get::<Index>(coord, key)?;
    let fence = get::<Index>(coord, &fence_key(key))?;
    match (index, fence) {
        (None, None) => Ok(None),
        (Some(index), Some(fence))
            if index.id == fence.id
                && index.fingerprint == fence.fingerprint
                && valid_digest(&index.id)
                && valid_digest(&index.fingerprint) =>
        {
            Ok(Some(index))
        }
        _ => Err(Error::Corrupt),
    }
}
fn require_index(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    fingerprint: &str,
    id: &str,
) -> Result<(), Error> {
    let index = lookup_index(coord, key)?.ok_or(Error::Corrupt)?;
    if index.id != id || index.fingerprint != fingerprint {
        return Err(Error::Corrupt);
    }
    Ok(())
}
fn task_key(task: &TaskRef, principal: &Principal) -> Result<String, Error> {
    Ok(format!("task-access:{}", fingerprint(&(task, principal))?))
}
fn source_key(reference: &ArtifactRef, principal: &Principal) -> Result<String, Error> {
    Ok(format!("source:{}", fingerprint(&(reference, principal))?))
}
fn validate_fence(fence: &SourceFence) -> Result<(), Error> {
    if valid_digest(&fence.generation) {
        Ok(())
    } else {
        Err(Error::Corrupt)
    }
}

/// Rotate only an existing source fence; revocation cannot allocate or grow a row.
pub(super) fn invalidate_source(
    tx: &redb::WriteTransaction,
    meta: &impl ReadableTable<&'static str, &'static [u8]>,
    budget: &mut Budget,
    reference: &ArtifactRef,
    principal: &Principal,
) -> Result<(), Error> {
    let Some(header) = get::<Header>(meta, HEADER)? else {
        return Ok(());
    };
    if header.version != 1 {
        return Err(Error::Unsupported);
    }
    invalidate_fence(tx, meta, budget, &source_key(reference, principal)?)
}
pub(super) fn invalidate_task(
    tx: &redb::WriteTransaction,
    meta: &impl ReadableTable<&'static str, &'static [u8]>,
    budget: &mut Budget,
    task: &TaskRef,
    principal: &Principal,
) -> Result<(), Error> {
    invalidate_fence(tx, meta, budget, &task_key(task, principal)?)
}
fn invalidate_fence(
    tx: &redb::WriteTransaction,
    meta: &impl ReadableTable<&'static str, &'static [u8]>,
    budget: &mut Budget,
    key: &str,
) -> Result<(), Error> {
    let Some(header) = get::<Header>(meta, HEADER)? else {
        return Ok(());
    };
    if header.version != 1 {
        return Err(Error::Unsupported);
    }
    let mut coord = open_coord(tx)?;
    if let Some(fence) = get::<SourceFence>(&coord, key)? {
        validate_fence(&fence)?;
        put(
            &mut coord,
            budget,
            key,
            &SourceFence {
                generation: new_id()?,
            },
        )?;
    }
    Ok(())
}

fn open_coord(
    tx: &redb::WriteTransaction,
) -> Result<redb::Table<'_, &'static str, &'static [u8]>, Error> {
    if !tx
        .list_tables()
        .map_err(|_| Error::Corrupt)?
        .any(|table| table.name() == COORD_NAME)
    {
        return Err(Error::Corrupt);
    }
    tx.open_table(COORD).map_err(|_| Error::Corrupt)
}
