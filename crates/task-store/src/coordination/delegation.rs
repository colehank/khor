//! One-way effect acceptance, explicit grants and bounded receipt-only recovery.
use super::*;
use std::net::SocketAddr;
mod effects;
mod policy;
mod records;
#[cfg(test)]
mod tests;
const RESULT_RESERVE: u64 = 1024;
const DISPATCH: &str = "dispatch-grant";
const EXECUTOR: &str = "executor-grant";
const RECEIPT: &str = "receipt-grant";
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Publisher {
    selection: DelegatedTarget,
    address: SocketAddr,
    publisher: String,
    active: u8,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    manifest: String,
    subject: Principal,
    initiator: Principal,
    target: DelegatedTarget,
    // A generation witness, never a bearer credential supplied by callers.
    nonce: String,
    // Canonical 20-digit values keep updates at capacity from growing a row.
    epoch: String,
    until: String,
    active: u8,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    manifest: Manifest,
    decision: String,
    principal: Principal,
    scope: String,
    epoch: u64,
    // 0 pending; 1 claimed; 2 unknown; 3 complete; 4 confirmed no effect.
    phase: u8,
    receipt: Option<PublicationReceipt>,
    reserved: u64,
    publisher: Option<Publisher>,
}
/// Host-only native metadata: deliberately no Serialize/Deserialize implementation.
#[derive(Clone)]
pub struct FixtureTarget {
    pub selection: DelegatedTarget,
    pub address: SocketAddr,
    pub publisher: String,
}
pub struct DispatchOrigin {
    pub manifest: Manifest,
    pub decision: String,
    pub principal: Principal,
    pub status: DelegationStatus,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptAccess {
    Execution,
    OriginalOperation,
}
pub struct EffectObservation {
    pub origin: EffectOrigin,
    pub access: ReceiptAccess,
    // Request-local permission version: compare again after IO, never send as authority.
    pub authorization: String,
}
pub struct DispatchPayload {
    pub manifest: Manifest,
    pub decision: String,
    pub principal: Principal,
    pub bytes: Vec<u8>,
}
pub struct EffectOrigin {
    pub manifest: Manifest,
    pub decision: String,
    pub principal: Principal,
    pub target: FixtureTarget,
    pub status: DelegationStatus,
}
fn stamp(value: u64) -> String {
    format!("{value:020}")
}
fn clock(value: &str) -> Result<u64, Error> {
    let parsed = value.parse::<u64>().map_err(|_| Error::Corrupt)?;
    if value != stamp(parsed) {
        return Err(Error::Corrupt);
    }
    Ok(parsed)
}
fn grant_key(kind: &str, manifest: &str) -> String {
    format!("{kind}:{manifest}")
}
fn read_scope(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    kind: &str,
    manifest: &str,
) -> Result<Option<Grant>, Error> {
    let Some(grant) = get::<Grant>(coord, &grant_key(kind, manifest))? else {
        return Ok(None);
    };
    if grant.manifest != manifest
        || !valid_digest(&grant.manifest)
        || !valid_digest(&grant.nonce)
        || grant.subject.validate().is_err()
        || grant.initiator.validate().is_err()
        || grant.target.validate().is_err()
        || grant.active > 1
        || clock(&grant.epoch)? == 0
    {
        return Err(Error::Corrupt);
    }
    clock(&grant.until)?;
    Ok(Some(grant))
}
fn scope_matches(grant: &Grant, manifest: &Manifest, subject: &Principal) -> bool {
    grant.manifest == manifest.id
        && grant.subject == *subject
        && grant.initiator == manifest.binding.initiator
        && grant.target == manifest.binding.target
}
fn active_scope(store: &Store, grant: &Grant, now: u64) -> Result<bool, Error> {
    Ok(grant.active == 1 && clock(&grant.epoch)? == store.epoch && clock(&grant.until)? > now)
}
pub(super) fn dispatch_scope_current(
    store: &Store,
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    manifest: &Manifest,
    now: u64,
) -> Result<bool, Error> {
    match read_scope(coord, DISPATCH, &manifest.id)? {
        None => Ok(true),
        Some(grant) => Ok(scope_matches(&grant, manifest, &manifest.binding.initiator)
            && active_scope(store, &grant, now)?),
    }
}
fn owner(store: &Store, principal: &Principal) -> Result<(), Error> {
    principal.validate()?;
    if store.is_owner(principal) {
        Ok(())
    } else {
        Err(Error::NotVisible)
    }
}
fn lifetime(now: u64, until: u64) -> Result<(), Error> {
    if until <= now || until - now > APPROVAL_LIFETIME {
        Err(Error::Invalid)
    } else {
        Ok(())
    }
}
fn foreign_manifest(
    store: &Store,
    manifest: &Manifest,
    authority: &Principal,
) -> Result<(), Error> {
    manifest.validate()?;
    authority.validate()?;
    if manifest.binding.target_authority.is_none()
        || manifest.binding.task.node != authority.device
        || manifest.binding.target.node != store.identity.node
        || authority.device == store.identity.node
    {
        return Err(Error::NotVisible);
    }
    Ok(())
}
fn read_publisher(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    node: &str,
    resource: &str,
) -> Result<Publisher, Error> {
    let publisher: Publisher =
        get(coord, &format!("publisher:{resource}"))?.ok_or(Error::NotVisible)?;
    if publisher.selection.validate().is_err()
        || publisher.selection.node != node
        || publisher.selection.resource != resource
        || publisher.active > 1
        || !publisher.address.ip().is_loopback()
        || publisher.address.port() == 0
        || !valid_digest(&publisher.publisher)
    {
        return Err(Error::Corrupt);
    }
    Ok(publisher)
}
fn selected_publisher(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    node: &str,
    manifest: &Manifest,
) -> Result<Publisher, Error> {
    let publisher = read_publisher(coord, node, &manifest.binding.target.resource)?;
    if publisher.active != 1 || publisher.selection != manifest.binding.target {
        return Err(Error::NotVisible);
    }
    Ok(publisher)
}
#[derive(Clone, Copy)]
struct ScopeRequest<'a> {
    kind: &'static str,
    manifest: &'a Manifest,
    subject: &'a Principal,
    now: u64,
    until: u64,
}
fn save_scope(
    store: &Store,
    coord: &mut redb::Table<'_, &'static str, &'static [u8]>,
    header: &mut Header,
    budget: &mut Budget,
    request: &ScopeRequest<'_>,
) -> Result<bool, Error> {
    let ScopeRequest {
        kind,
        manifest,
        subject,
        now,
        until,
    } = *request;
    if let Some(grant) = read_scope(coord, kind, &manifest.id)? {
        if kind == EXECUTOR {
            let receipt = read_scope(coord, RECEIPT, &manifest.id)?.ok_or(Error::Corrupt)?;
            if !scope_matches(&receipt, manifest, subject) {
                return Err(Error::Corrupt);
            }
        }
        if !scope_matches(&grant, manifest, subject) {
            return Err(Error::Conflict);
        }
        if !active_scope(store, &grant, now)? {
            return Err(Error::NotVisible);
        }
        return if clock(&grant.until)? == until {
            Ok(false)
        } else {
            Err(Error::Conflict)
        };
    }
    if kind == EXECUTOR
        && (read_scope(coord, RECEIPT, &manifest.id)?.is_some()
            || coord
                .get(effect_key(manifest)?.as_str())
                .map_err(|_| Error::Corrupt)?
                .is_some()
            || coord
                .get(fence_key(&effect_key(manifest)?).as_str())
                .map_err(|_| Error::Corrupt)?
                .is_some())
    {
        return Err(Error::Corrupt);
    }
    let grant = Grant {
        manifest: manifest.id.clone(),
        subject: subject.clone(),
        initiator: manifest.binding.initiator.clone(),
        target: manifest.binding.target.clone(),
        nonce: new_id()?,
        epoch: stamp(store.epoch),
        until: stamp(until),
        active: 1,
    };
    cput(
        coord,
        header,
        budget,
        &grant_key(kind, &manifest.id),
        &grant,
    )?;
    if kind == EXECUTOR {
        let placeholder = Grant {
            nonce: new_id()?,
            until: stamp(0),
            active: 0,
            ..grant
        };
        cput(
            coord,
            header,
            budget,
            &grant_key(RECEIPT, &manifest.id),
            &placeholder,
        )?;
    }
    Ok(true)
}
fn dispatch_key(manifest: &Manifest) -> String {
    format!("dispatch:{}", manifest.binding.operation)
}
fn effect_key(manifest: &Manifest) -> Result<String, Error> {
    Ok(format!(
        "effect:{}",
        fingerprint(&(
            "delegated-effect-v1",
            &manifest.binding.task.node,
            &manifest.binding.task.store,
            &manifest.binding.operation
        ))?
    ))
}
fn slot_key(manifest: &Manifest) -> Result<String, Error> {
    Ok(format!(
        "active-delegation:{}",
        fingerprint(&manifest.binding.task)?
    ))
}
#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    manifest: Option<String>,
}
fn read_slot(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    manifest: &Manifest,
) -> Result<Option<String>, Error> {
    let key = slot_key(manifest)?;
    let slot = get::<Slot>(coord, &key)?;
    let fence = get::<Slot>(coord, &fence_key(&key))?;
    match (slot, fence) {
        (None, None) => Ok(None),
        (Some(slot), Some(fence))
            if slot == fence && slot.manifest.as_ref().is_none_or(|id| valid_digest(id)) =>
        {
            Ok(slot.manifest)
        }
        _ => Err(Error::Corrupt),
    }
}
fn write_slot(
    coord: &mut redb::Table<'_, &'static str, &'static [u8]>,
    header: &mut Header,
    budget: &mut Budget,
    manifest: &Manifest,
    value: Option<String>,
) -> Result<(), Error> {
    let key = slot_key(manifest)?;
    let slot = Slot { manifest: value };
    cput(coord, header, budget, &key, &slot)?;
    cput(coord, header, budget, &fence_key(&key), &slot)
}
fn validate_operation(store: &Store, operation: &Operation, effect: bool) -> Result<(), Error> {
    operation.manifest.validate().map_err(|_| Error::Corrupt)?;
    if operation.manifest.binding.target_authority.is_none()
        || !valid_digest(&operation.decision)
        || !valid_digest(&operation.scope)
        || operation.principal.validate().is_err()
        || operation.epoch == 0
        || operation.phase > 4
        || operation.reserved
            != if operation.phase < 3 {
                RESULT_RESERVE
            } else {
                0
            }
        || operation.receipt.is_some() != (operation.phase == 3)
    {
        return Err(Error::Corrupt);
    }
    if let Some(receipt) = &operation.receipt {
        receipt
            .validate(&operation.manifest, &operation.decision)
            .map_err(|_| Error::Corrupt)?;
    }
    if effect {
        let publisher = operation.publisher.as_ref().ok_or(Error::Corrupt)?;
        if operation.principal.device != operation.manifest.binding.task.node
            || operation.manifest.binding.target.node != store.identity.node
            || publisher.selection != operation.manifest.binding.target
            || publisher.active != 1
            || !publisher.address.ip().is_loopback()
            || publisher.address.port() == 0
            || !valid_digest(&publisher.publisher)
            || operation
                .receipt
                .as_ref()
                .is_some_and(|receipt| receipt.publisher != publisher.publisher)
        {
            return Err(Error::Corrupt);
        }
    } else if operation.publisher.is_some()
        || operation.manifest.binding.task.node != store.identity.node
        || operation.manifest.binding.initiator != operation.principal
    {
        return Err(Error::Corrupt);
    }
    Ok(())
}
fn operation_fingerprint(operation: &Operation) -> Result<String, Error> {
    fingerprint(&("delegation-operation-record-v1", operation))
}
fn raw_operation(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> Result<Operation, Error> {
    let operation = get::<Operation>(coord, key)?;
    let guard = get::<Index>(coord, &fence_key(key))?;
    match (operation, guard) {
        (None, None) => Err(Error::NotReady),
        (Some(operation), Some(guard))
            if guard.id == operation.manifest.id
                && guard.fingerprint == operation_fingerprint(&operation)? =>
        {
            Ok(operation)
        }
        _ => Err(Error::Corrupt),
    }
}
fn insert_operation(
    coord: &mut redb::Table<'_, &'static str, &'static [u8]>,
    header: &mut Header,
    budget: &mut Budget,
    key: &str,
    operation: &Operation,
) -> Result<(), Error> {
    budget.reserved = budget
        .reserved
        .checked_add(RESULT_RESERVE)
        .ok_or(Error::Capacity)?;
    cput(coord, header, budget, key, operation)?;
    let guard = Index {
        id: operation.manifest.id.clone(),
        fingerprint: operation_fingerprint(operation)?,
    };
    cput(coord, header, budget, &fence_key(key), &guard)
}
fn load_dispatch(
    store: &Store,
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    manifest: &Manifest,
) -> Result<Operation, Error> {
    let operation = raw_operation(coord, &dispatch_key(manifest))?;
    validate_operation(store, &operation, false)?;
    if operation.manifest != *manifest {
        return Err(Error::Corrupt);
    }
    if operation.phase < 3 && read_slot(coord, manifest)?.as_deref() != Some(manifest.id.as_str()) {
        return Err(Error::Corrupt);
    }
    Ok(operation)
}
fn load_effect(
    store: &Store,
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    authority: &Principal,
    manifest: &Manifest,
) -> Result<Operation, Error> {
    let operation = raw_operation(coord, &effect_key(manifest)?)?;
    validate_operation(store, &operation, true)?;
    if operation.manifest != *manifest {
        return Err(Error::Conflict);
    }
    if operation.principal != *authority {
        return Err(Error::NotVisible);
    }
    Ok(operation)
}
fn status(store: &Store, operation: &Operation) -> DelegationStatus {
    let phase = match operation.phase {
        0 if operation.epoch == store.epoch => DelegationPhase::Pending,
        1 if operation.epoch == store.epoch => DelegationPhase::Working,
        3 => DelegationPhase::Complete,
        4 => DelegationPhase::Denied,
        _ => DelegationPhase::NeedsReconciliation,
    };
    DelegationStatus {
        manifest: operation.manifest.id.clone(),
        decision: operation.decision.clone(),
        operation: operation.manifest.binding.operation.clone(),
        phase,
        receipt: operation.receipt.clone(),
    }
}
fn effect_origin(store: &Store, operation: &Operation) -> Result<EffectOrigin, Error> {
    let publisher = operation.publisher.as_ref().ok_or(Error::Corrupt)?;
    Ok(EffectOrigin {
        manifest: operation.manifest.clone(),
        decision: operation.decision.clone(),
        principal: operation.principal.clone(),
        target: FixtureTarget {
            selection: publisher.selection.clone(),
            address: publisher.address,
            publisher: publisher.publisher.clone(),
        },
        status: status(store, operation),
    })
}
fn save_operation(
    coord: &mut redb::Table<'_, &'static str, &'static [u8]>,
    header: &mut Header,
    budget: &mut Budget,
    key: &str,
    operation: &mut Operation,
) -> Result<(), Error> {
    if operation.phase >= 3 && operation.reserved != 0 {
        budget.reserved = budget
            .reserved
            .checked_sub(operation.reserved)
            .ok_or(Error::Corrupt)?;
        operation.reserved = 0;
    }
    cput(coord, header, budget, key, operation)?;
    let guard = Index {
        id: operation.manifest.id.clone(),
        fingerprint: operation_fingerprint(operation)?,
    };
    cput(coord, header, budget, &fence_key(key), &guard)
}
fn execution_scope(
    store: &Store,
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    operation: &Operation,
    now: u64,
) -> Result<(), Error> {
    let grant = read_scope(coord, EXECUTOR, &operation.manifest.id)?.ok_or(Error::NotVisible)?;
    if !scope_matches(&grant, &operation.manifest, &operation.principal)
        || !active_scope(store, &grant, now)?
        || grant.nonce != operation.scope
    {
        return Err(Error::NotVisible);
    }
    let selected = selected_publisher(coord, &store.identity.node, &operation.manifest)?;
    if operation.publisher.as_ref() != Some(&selected) {
        return Err(Error::NotVisible);
    }
    Ok(())
}
fn dispatch_permission(
    store: &Store,
    records: &impl ReadableTable<&'static str, &'static [u8]>,
    meta: &impl ReadableTable<&'static str, &'static [u8]>,
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    manifest: &Manifest,
    decision: &str,
    context: &ApprovalContext<'_>,
) -> Result<Grant, Error> {
    let approval = store.approval_in(
        records,
        meta,
        coord,
        &Principal {
            device: store.identity.node.clone(),
            admission: "owner".into(),
        },
        decision,
        context,
    )?;
    if approval.manifest != manifest.id || !approval.applicable {
        return Err(Error::NotVisible);
    }
    let grant = read_scope(coord, DISPATCH, &manifest.id)?.ok_or(Error::NotVisible)?;
    if !scope_matches(&grant, manifest, &manifest.binding.initiator)
        || !active_scope(store, &grant, context.now)?
    {
        return Err(Error::NotVisible);
    }
    Ok(grant)
}

fn admission_fingerprint(grant: &Grant, publisher: &Publisher) -> Result<String, Error> {
    fingerprint(&("executor-upload-admission-v1", grant, &publisher.selection))
}
