//! Approval and observation are separate privileges. Every decision pins one manifest.
use super::*;
mod inbox;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproverGrant {
    id: String,
    manifest: String,
    principal: Principal,
    epoch: u64,
    until: u64,
    active: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review: Option<inbox::Review>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    id: String,
    manifest: String,
    approver: Principal,
    grant: Option<String>,
    epoch: u64,
    until: u64,
    active: u8,
    creation: String,
    fingerprint: String,
}

impl Store {
    /// Native Host metadata lookup; it is never an execution permit.
    pub fn approval_origin(
        &self,
        administrator: &Principal,
        id: &str,
    ) -> Result<ApprovalDecision, Error> {
        administrator.validate()?;
        if !self.is_owner(administrator) {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let decision = read_decision(&coord, id)?;
        manifest_row(&coord, &decision.manifest)?;
        Ok(summary(decision, false))
    }

    pub fn lookup_approval(
        &self,
        principal: &Principal,
        request: &str,
        context: &ApprovalContext<'_>,
    ) -> Result<Option<ApprovalDecision>, Error> {
        principal.validate()?;
        context.actor.validate()?;
        if !valid_id(request) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let key = format!("decision-request:{}", fingerprint(&(principal, request))?);
        let Some(index) = lookup_index(&coord, &key)? else {
            return Ok(None);
        };
        let decision = read_decision(&coord, &index.id)?;
        let original = ApproveManifest {
            manifest: decision.manifest.clone(),
            request: request.into(),
            until: decision.until,
        };
        if decision.creation != key
            || decision.fingerprint != index.fingerprint
            || decision.approver != *principal
            || fingerprint(&("approval-request-v1", principal, original))? != index.fingerprint
        {
            return Err(Error::Corrupt);
        }
        let row = manifest_row(&coord, &decision.manifest)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        self.manifest_observer(&records, &meta, &coord, &row, principal, context.now)?;
        let source_current = match self.current_manifest(&records, &meta, &coord, &row, context) {
            Ok(()) => true,
            Err(Error::NotVisible | Error::NotReady | Error::Conflict) => false,
            Err(error) => return Err(error),
        };
        let applicable = source_current && self.decision_current(&coord, &decision, context)?;
        Ok(Some(summary(decision, applicable)))
    }
    pub fn grant_approver(
        &self,
        administrator: &Principal,
        id: &str,
        principal: &Principal,
        now: u64,
        until: Option<u64>,
    ) -> Result<(), Error> {
        administrator.validate()?;
        principal.validate()?;
        if !self.is_owner(administrator) {
            return Err(Error::NotVisible);
        }
        if until.is_some_and(|n| n <= now || n.saturating_sub(now) > APPROVAL_LIFETIME) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let row = if until.is_some() {
            manifest_row(&coord, id)?
        } else {
            manifest_record(&coord, id)?
        };
        let key = grant_key(id, principal)?;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        if let Some(until) = until {
            if row.epoch != self.epoch || row.active != 1 {
                return Err(Error::NotVisible);
            }
            cput(
                &mut coord,
                &mut header,
                &mut budget,
                &key,
                &ApproverGrant {
                    id: new_id()?,
                    manifest: id.into(),
                    principal: principal.clone(),
                    epoch: self.epoch,
                    until,
                    active: 1,
                    review: None,
                },
            )?;
        } else if let Some(mut grant) = read_grant(&coord, id, principal)? {
            grant.active = 0;
            grant.review = None;
            // The fixed nonce prevents revoke/regrant from reviving old decisions.
            grant.id = new_id()?;
            cput(&mut coord, &mut header, &mut budget, &key, &grant)?;
        }
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)
    }
    pub fn approve_manifest(
        &self,
        principal: &Principal,
        context: &ApprovalContext<'_>,
        request: &ApproveManifest,
    ) -> Result<ApprovalSubmission, Error> {
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let result = self.approve_locked(&tx, principal, context, request, None)?;
        if result.applied {
            tx.commit().map_err(|_| Error::Storage)?;
        }
        Ok(result)
    }
    fn approve_locked(
        &self,
        tx: &redb::WriteTransaction,
        principal: &Principal,
        context: &ApprovalContext<'_>,
        request: &ApproveManifest,
        review: Option<&str>,
    ) -> Result<ApprovalSubmission, Error> {
        principal.validate()?;
        context.actor.validate()?;
        if !valid_id(&request.request)
            || request.until <= context.now
            || request.until - context.now > APPROVAL_LIFETIME
            || context.approver != Some(principal)
        {
            return Err(Error::Invalid);
        }
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(tx)?;
        let row = manifest_row(&coord, &request.manifest)?;
        self.current_manifest(&records, &meta, &coord, &row, context)?;
        let grant = if self.is_owner(principal) {
            None
        } else {
            let grant =
                read_grant(&coord, &request.manifest, principal)?.ok_or(Error::NotVisible)?;
            if !self.grant_current(&grant, context.now) || request.until > grant.until {
                return Err(Error::NotVisible);
            }
            // An explicit review is a one-shot contract. A legacy approval
            // must not bypass it, including after a decline.
            if grant.review.as_ref().map(|r| r.request.as_str()) != review {
                return Err(Error::Conflict);
            }
            Some(grant.id)
        };
        let key = format!(
            "decision-request:{}",
            fingerprint(&(principal, &request.request))?
        );
        let expected = fingerprint(&("approval-request-v1", principal, request))?;
        if let Some(index) = lookup_index(&coord, &key)? {
            if index.fingerprint != expected {
                return Err(Error::Conflict);
            }
            let decision = read_decision(&coord, &index.id)?;
            if decision.creation != key
                || decision.fingerprint != index.fingerprint
                || decision.approver != *principal
                || decision.manifest != request.manifest
                || decision.until != request.until
            {
                return Err(Error::Corrupt);
            }
            let applicable = self.decision_current(&coord, &decision, context)?;
            return Ok(ApprovalSubmission {
                applied: false,
                decision: summary(decision, applicable),
            });
        }
        let decision = Decision {
            id: new_id()?,
            manifest: request.manifest.clone(),
            approver: principal.clone(),
            grant,
            epoch: self.epoch,
            until: request.until,
            active: 1,
            creation: key.clone(),
            fingerprint: expected.clone(),
        };
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &format!("decision:{}", decision.id),
            &decision,
        )?;
        let index = Index {
            fingerprint: expected,
            id: decision.id.clone(),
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
        Ok(ApprovalSubmission {
            applied: true,
            decision: summary(decision, true),
        })
    }
    pub fn approval_current(
        &self,
        principal: &Principal,
        id: &str,
        context: &ApprovalContext<'_>,
    ) -> Result<ApprovalDecision, Error> {
        principal.validate()?;
        context.actor.validate()?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        self.approval_in(&records, &meta, &coord, principal, id, context)
    }
    pub(super) fn approval_in(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        coord: &impl ReadableTable<&'static str, &'static [u8]>,
        principal: &Principal,
        id: &str,
        context: &ApprovalContext<'_>,
    ) -> Result<ApprovalDecision, Error> {
        let decision = read_decision(coord, id)?;
        let row = manifest_row(coord, &decision.manifest)?;
        self.manifest_observer(records, meta, coord, &row, principal, context.now)?;
        let source_current = match self.current_manifest(records, meta, coord, &row, context) {
            Ok(()) => true,
            Err(Error::NotVisible | Error::NotReady | Error::Conflict) => false,
            Err(error) => return Err(error),
        };
        let applicable = source_current && self.decision_current(coord, &decision, context)?;
        Ok(summary(decision, applicable))
    }
    pub fn revoke_approval(&self, principal: &Principal, id: &str) -> Result<(), Error> {
        principal.validate()?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut decision = decision_record(&coord, id)?;
        if !self.is_owner(principal) && decision.approver != *principal {
            return Err(Error::NotVisible);
        }
        decision.active = 0;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &format!("decision:{id}"),
            &decision,
        )?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)
    }
    pub(super) fn manifest_observer(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        coord: &impl ReadableTable<&'static str, &'static [u8]>,
        row: &ManifestRow,
        principal: &Principal,
        now: u64,
    ) -> Result<(), Error> {
        if self.is_owner(principal) {
            return Ok(());
        }
        if row.manifest.binding.initiator == *principal {
            self.head(records, meta, principal, &row.manifest.binding.task)?;
            return Ok(());
        }
        if read_grant(coord, &row.manifest.id, principal)?
            .is_some_and(|g| self.grant_current(&g, now))
        {
            return Ok(());
        }
        Err(Error::NotVisible)
    }
    fn grant_current(&self, grant: &ApproverGrant, now: u64) -> bool {
        grant.active == 1 && grant.epoch == self.epoch && grant.until > now
    }
    fn decision_current(
        &self,
        coord: &impl ReadableTable<&'static str, &'static [u8]>,
        decision: &Decision,
        context: &ApprovalContext<'_>,
    ) -> Result<bool, Error> {
        if decision.active != 1
            || decision.epoch != self.epoch
            || decision.until <= context.now
            || context.approver != Some(&decision.approver)
        {
            return Ok(false);
        }
        if self.is_owner(&decision.approver) {
            return Ok(decision.grant.is_none());
        }
        let Some(grant) = read_grant(coord, &decision.manifest, &decision.approver)? else {
            return Ok(false);
        };
        if !self.grant_current(&grant, context.now)
            || decision.grant.as_ref() != Some(&grant.id)
            || decision.until > grant.until
        {
            return Ok(false);
        }
        if grant.review.is_some() {
            let review = inbox::checked(coord, &grant)?;
            let expected = format!(
                "decision-request:{}",
                fingerprint(&(&decision.approver, &review.request))?
            );
            if !matches!(&review.outcome,ReviewOutcome::Approved{decision:id} if id==&decision.id)
                || decision.creation != expected
                || decision.until != grant.until
            {
                return Err(Error::Corrupt);
            }
        }
        Ok(true)
    }
}
fn summary(decision: Decision, applicable: bool) -> ApprovalDecision {
    ApprovalDecision {
        id: decision.id,
        manifest: decision.manifest,
        approver: decision.approver,
        until: decision.until,
        applicable,
    }
}
fn grant_key(id: &str, principal: &Principal) -> Result<String, Error> {
    Ok(format!("approver:{}", fingerprint(&(id, principal))?))
}
fn read_grant(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
    principal: &Principal,
) -> Result<Option<ApproverGrant>, Error> {
    let Some(grant) = get::<ApproverGrant>(coord, &grant_key(id, principal)?)? else {
        return Ok(None);
    };
    if !valid_digest(&grant.id)
        || grant.manifest != id
        || grant.principal != *principal
        || grant.active > 1
        || grant.epoch == 0
        || grant.until == 0
    {
        return Err(Error::Corrupt);
    }
    Ok(Some(grant))
}
fn decision_record(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<Decision, Error> {
    if !valid_digest(id) {
        return Err(Error::Invalid);
    }
    let row: Decision = get(coord, &format!("decision:{id}"))?.ok_or(Error::NotVisible)?;
    if row.id != id
        || !valid_digest(&row.manifest)
        || row.approver.validate().is_err()
        || row.grant.as_ref().is_some_and(|g| !valid_digest(g))
        || row.epoch == 0
        || row.until == 0
        || row.active > 1
        || !row
            .creation
            .strip_prefix("decision-request:")
            .is_some_and(valid_digest)
        || !valid_digest(&row.fingerprint)
    {
        return Err(Error::Corrupt);
    }
    Ok(row)
}

fn read_decision(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<Decision, Error> {
    let row = decision_record(coord, id)?;
    require_index(coord, &row.creation, &row.fingerprint, id)?;
    Ok(row)
}
