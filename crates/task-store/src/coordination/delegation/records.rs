use super::*;
impl Store {
    pub fn begin_dispatch(
        &self,
        principal: &Principal,
        context: &ApprovalContext<'_>,
        manifest_id: &str,
        decision: &str,
    ) -> Result<DelegationSubmission, Error> {
        principal.validate()?;
        context.actor.validate()?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let manifest = manifest_row(&coord, manifest_id)?.manifest;
        self.head(&records, &meta, principal, &manifest.binding.task)?;
        if manifest.binding.initiator != *principal || context.actor != principal {
            return Err(Error::NotVisible);
        }
        match load_dispatch(self, &coord, &manifest) {
            Ok(operation) => {
                if operation.decision != decision {
                    return Err(Error::Conflict);
                }
                return Ok(DelegationSubmission {
                    applied: false,
                    status: status(self, &operation),
                });
            }
            Err(Error::NotReady) => {}
            Err(error) => return Err(error),
        }
        let grant =
            dispatch_permission(self, &records, &meta, &coord, &manifest, decision, context)?;
        if read_slot(&coord, &manifest)?.is_some() {
            return Err(Error::NotReady);
        }
        let operation = Operation {
            manifest: manifest.clone(),
            decision: decision.into(),
            principal: principal.clone(),
            scope: grant.nonce,
            epoch: self.epoch,
            phase: 0,
            receipt: None,
            reserved: RESULT_RESERVE,
            publisher: None,
        };
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        write_slot(
            &mut coord,
            &mut header,
            &mut budget,
            &manifest,
            Some(manifest.id.clone()),
        )?;
        insert_operation(
            &mut coord,
            &mut header,
            &mut budget,
            &dispatch_key(&manifest),
            &operation,
        )?;
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(DelegationSubmission {
            applied: true,
            status: status(self, &operation),
        })
    }
    pub fn delegation_status(
        &self,
        principal: &Principal,
        manifest_id: &str,
    ) -> Result<DelegationStatus, Error> {
        principal.validate()?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let manifest = manifest_row(&coord, manifest_id)?.manifest;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        self.head(&records, &meta, principal, &manifest.binding.task)?;
        Ok(status(self, &load_dispatch(self, &coord, &manifest)?))
    }
    pub fn dispatch_origin(
        &self,
        administrator: &Principal,
        manifest_id: &str,
    ) -> Result<DispatchOrigin, Error> {
        owner(self, administrator)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let manifest = manifest_row(&coord, manifest_id)?.manifest;
        let operation = load_dispatch(self, &coord, &manifest)?;
        Ok(DispatchOrigin {
            manifest,
            decision: operation.decision.clone(),
            principal: operation.principal.clone(),
            status: status(self, &operation),
        })
    }
    pub fn claim_dispatch(
        &self,
        administrator: &Principal,
        context: &ApprovalContext<'_>,
        manifest_id: &str,
    ) -> Result<DispatchPayload, Error> {
        owner(self, administrator)?;
        context.actor.validate()?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let manifest = manifest_row(&coord, manifest_id)?.manifest;
        let mut operation = load_dispatch(self, &coord, &manifest)?;
        let grant = dispatch_permission(
            self,
            &records,
            &meta,
            &coord,
            &manifest,
            &operation.decision,
            context,
        )?;
        if operation.phase != 0
            || operation.epoch != self.epoch
            || grant.nonce != operation.scope
            || operation.principal != *context.actor
        {
            return Err(Error::NotReady);
        }
        let (bytes, _) = self.body_in(
            &records,
            &meta,
            &operation.principal,
            &manifest.binding.artifact,
            context.body_authority,
            context.now,
        )?;
        operation.phase = 1;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        save_operation(
            &mut coord,
            &mut header,
            &mut budget,
            &dispatch_key(&manifest),
            &mut operation,
        )?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(DispatchPayload {
            manifest,
            decision: operation.decision,
            principal: operation.principal,
            bytes,
        })
    }
    pub fn dispatch_permit(
        &self,
        administrator: &Principal,
        context: &ApprovalContext<'_>,
        manifest_id: &str,
    ) -> Result<bool, Error> {
        self.dispatch_permit_kind(administrator, context, manifest_id, false)
    }
    pub fn dispatch_receipt_permit(
        &self,
        administrator: &Principal,
        context: &ApprovalContext<'_>,
        manifest_id: &str,
    ) -> Result<bool, Error> {
        self.dispatch_permit_kind(administrator, context, manifest_id, true)
    }
    fn dispatch_permit_kind(
        &self,
        administrator: &Principal,
        context: &ApprovalContext<'_>,
        manifest_id: &str,
        receipt: bool,
    ) -> Result<bool, Error> {
        owner(self, administrator)?;
        context.actor.validate()?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let manifest = manifest_row(&coord, manifest_id)?.manifest;
        let operation = load_dispatch(self, &coord, &manifest)?;
        if !(operation.phase == 1 || (receipt && operation.phase == 2))
            || operation.epoch != self.epoch
            || operation.principal != *context.actor
        {
            return Ok(false);
        }
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        match dispatch_permission(
            self,
            &records,
            &meta,
            &coord,
            &manifest,
            &operation.decision,
            context,
        ) {
            Ok(grant) => Ok(grant.nonce == operation.scope),
            Err(Error::NotVisible | Error::NotReady | Error::Conflict) => Ok(false),
            Err(error) => Err(error),
        }
    }
    pub fn complete_dispatch(
        &self,
        administrator: &Principal,
        manifest_id: &str,
        receipt: &PublicationReceipt,
    ) -> Result<DelegationStatus, Error> {
        owner(self, administrator)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let manifest = manifest_row(&coord, manifest_id)?.manifest;
        let mut operation = load_dispatch(self, &coord, &manifest)?;
        receipt.validate(&manifest, &operation.decision)?;
        if operation.phase == 3 {
            return if operation.receipt.as_ref() == Some(receipt) {
                Ok(status(self, &operation))
            } else {
                Err(Error::Conflict)
            };
        }
        if operation.phase == 4 {
            return Err(Error::Conflict);
        }
        if operation.phase == 0 {
            return Err(Error::NotReady);
        }
        operation.phase = 3;
        operation.receipt = Some(receipt.clone());
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        save_operation(
            &mut coord,
            &mut header,
            &mut budget,
            &dispatch_key(&manifest),
            &mut operation,
        )?;
        write_slot(&mut coord, &mut header, &mut budget, &manifest, None)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(status(self, &operation))
    }
    /// A failure after claim stays unknown. It cannot be relabeled as never executed.
    pub fn settle_dispatch(
        &self,
        administrator: &Principal,
        manifest_id: &str,
    ) -> Result<DelegationStatus, Error> {
        owner(self, administrator)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let manifest = manifest_row(&coord, manifest_id)?.manifest;
        let mut operation = load_dispatch(self, &coord, &manifest)?;
        if operation.phase >= 3 {
            return Ok(status(self, &operation));
        }
        operation.phase = if operation.phase == 0 { 4 } else { 2 };
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        save_operation(
            &mut coord,
            &mut header,
            &mut budget,
            &dispatch_key(&manifest),
            &mut operation,
        )?;
        if operation.phase == 4 {
            write_slot(&mut coord, &mut header, &mut budget, &manifest, None)?;
        }
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(status(self, &operation))
    }
    /// Host supplies a correlated final no-effect result from the pinned executor.
    pub fn record_executor_denial(
        &self,
        administrator: &Principal,
        manifest_id: &str,
        outcome: &DelegationStatus,
    ) -> Result<DelegationStatus, Error> {
        owner(self, administrator)?;
        if outcome.phase != DelegationPhase::Denied || outcome.receipt.is_some() {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let manifest = manifest_row(&coord, manifest_id)?.manifest;
        let mut operation = load_dispatch(self, &coord, &manifest)?;
        if outcome.manifest != manifest_id
            || outcome.operation != manifest.binding.operation
            || outcome.decision != operation.decision
        {
            return Err(Error::Conflict);
        }
        if operation.phase == 0 {
            return Err(Error::NotReady);
        }
        if operation.phase == 3 {
            return Err(Error::Conflict);
        }
        if operation.phase == 4 {
            return Ok(status(self, &operation));
        }
        operation.phase = 4;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        save_operation(
            &mut coord,
            &mut header,
            &mut budget,
            &dispatch_key(&manifest),
            &mut operation,
        )?;
        write_slot(&mut coord, &mut header, &mut budget, &manifest, None)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(status(self, &operation))
    }
}
