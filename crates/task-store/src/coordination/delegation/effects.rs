use super::*;
impl Store {
    pub fn begin_delegated_effect(
        &self,
        authority: &Principal,
        manifest: &Manifest,
        decision: &str,
        now: u64,
    ) -> Result<DelegationSubmission, Error> {
        self.begin_delegated_effect_admitted(authority, manifest, decision, now, None)
    }
    pub fn begin_delegated_effect_admitted(
        &self,
        authority: &Principal,
        manifest: &Manifest,
        decision: &str,
        now: u64,
        admission: Option<&str>,
    ) -> Result<DelegationSubmission, Error> {
        foreign_manifest(self, manifest, authority)?;
        if !valid_digest(decision) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let grant = read_scope(&coord, EXECUTOR, &manifest.id)?.ok_or(Error::NotVisible)?;
        let placeholder = read_scope(&coord, RECEIPT, &manifest.id)?.ok_or(Error::Corrupt)?;
        if !scope_matches(&grant, manifest, authority) || !active_scope(self, &grant, now)? {
            return Err(Error::NotVisible);
        }
        if !scope_matches(&placeholder, manifest, authority) {
            return Err(Error::Corrupt);
        }
        let publisher = selected_publisher(&coord, &self.identity.node, manifest)?;
        if let Some(expected) = admission
            && admission_fingerprint(&grant, &publisher)? != expected
        {
            return Err(Error::NotVisible);
        }
        match load_effect(self, &coord, authority, manifest) {
            Ok(operation) => {
                if operation.decision != decision {
                    return Err(Error::Conflict);
                }
                execution_scope(self, &coord, &operation, now)?;
                return Ok(DelegationSubmission {
                    applied: false,
                    status: status(self, &operation),
                });
            }
            Err(Error::NotReady) => {}
            Err(error) => return Err(error),
        }
        if placeholder.active != 0 {
            return Err(Error::Corrupt);
        }
        let operation = Operation {
            manifest: manifest.clone(),
            decision: decision.into(),
            principal: authority.clone(),
            scope: grant.nonce,
            epoch: self.epoch,
            phase: 0,
            receipt: None,
            reserved: RESULT_RESERVE,
            publisher: Some(publisher),
        };
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        insert_operation(
            &mut coord,
            &mut header,
            &mut budget,
            &effect_key(manifest)?,
            &operation,
        )?;
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(DelegationSubmission {
            applied: true,
            status: status(self, &operation),
        })
    }
    pub fn claim_delegated_effect(
        &self,
        administrator: &Principal,
        authority: &Principal,
        manifest: &Manifest,
        decision: &str,
        now: u64,
    ) -> Result<EffectOrigin, Error> {
        owner(self, administrator)?;
        foreign_manifest(self, manifest, authority)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut operation = load_effect(self, &coord, authority, manifest)?;
        execution_scope(self, &coord, &operation, now)?;
        if operation.phase != 0 || operation.epoch != self.epoch || operation.decision != decision {
            return Err(Error::NotReady);
        }
        operation.phase = 1;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        save_operation(
            &mut coord,
            &mut header,
            &mut budget,
            &effect_key(manifest)?,
            &mut operation,
        )?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        effect_origin(self, &operation)
    }
    pub fn delegated_effect_permit(
        &self,
        administrator: &Principal,
        authority: &Principal,
        manifest: &Manifest,
        decision: &str,
        now: u64,
    ) -> Result<bool, Error> {
        owner(self, administrator)?;
        foreign_manifest(self, manifest, authority)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let operation = load_effect(self, &coord, authority, manifest)?;
        if operation.phase != 1 || operation.epoch != self.epoch || operation.decision != decision {
            return Ok(false);
        }
        match execution_scope(self, &coord, &operation, now) {
            Ok(()) => Ok(true),
            Err(Error::NotVisible | Error::NotReady) => Ok(false),
            Err(error) => Err(error),
        }
    }
    /// Only this observation can enable an original-receipt GET. It contains no body.
    pub fn delegated_effect_observation(
        &self,
        authority: &Principal,
        manifest: &Manifest,
        decision: &str,
        now: u64,
    ) -> Result<EffectObservation, Error> {
        foreign_manifest(self, manifest, authority)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let operation = load_effect(self, &coord, authority, manifest)?;
        if operation.decision != decision {
            return Err(Error::Conflict);
        }
        if let Some(grant) = read_scope(&coord, RECEIPT, &manifest.id)?
            && scope_matches(&grant, manifest, authority)
            && active_scope(self, &grant, now)?
        {
            return Ok(EffectObservation {
                origin: effect_origin(self, &operation)?,
                access: ReceiptAccess::OriginalOperation,
                authorization: fingerprint(&("delegated-receipt-access-v1", RECEIPT, &grant))?,
            });
        }
        execution_scope(self, &coord, &operation, now)?;
        if operation.epoch != self.epoch {
            return Err(Error::NotVisible);
        }
        let grant = read_scope(&coord, EXECUTOR, &manifest.id)?.ok_or(Error::Corrupt)?;
        Ok(EffectObservation {
            origin: effect_origin(self, &operation)?,
            access: ReceiptAccess::Execution,
            authorization: fingerprint(&("delegated-receipt-access-v1", EXECUTOR, &grant))?,
        })
    }
    /// Native executor audit only; it does not grant a peer access to the result.
    pub fn delegated_effect_owner_origin(
        &self,
        administrator: &Principal,
        manifest: &Manifest,
    ) -> Result<EffectOrigin, Error> {
        owner(self, administrator)?;
        manifest.validate()?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let operation = raw_operation(&coord, &effect_key(manifest)?)?;
        validate_operation(self, &operation, true)?;
        if operation.manifest != *manifest {
            return Err(Error::Conflict);
        }
        effect_origin(self, &operation)
    }
    pub fn delegated_effect_origin(
        &self,
        administrator: &Principal,
        authority: &Principal,
        manifest: &Manifest,
    ) -> Result<EffectOrigin, Error> {
        owner(self, administrator)?;
        foreign_manifest(self, manifest, authority)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        effect_origin(self, &load_effect(self, &coord, authority, manifest)?)
    }
    /// Private truth can be recorded after revocation; release remains separately checked.
    pub fn complete_delegated_effect(
        &self,
        administrator: &Principal,
        authority: &Principal,
        manifest: &Manifest,
        decision: &str,
        receipt: &PublicationReceipt,
    ) -> Result<DelegationStatus, Error> {
        owner(self, administrator)?;
        foreign_manifest(self, manifest, authority)?;
        receipt.validate(manifest, decision)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut operation = load_effect(self, &coord, authority, manifest)?;
        if operation.decision != decision
            || operation
                .publisher
                .as_ref()
                .is_none_or(|publisher| publisher.publisher != receipt.publisher)
        {
            return Err(Error::Conflict);
        }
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
            &effect_key(manifest)?,
            &mut operation,
        )?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(status(self, &operation))
    }
    pub fn settle_delegated_effect(
        &self,
        administrator: &Principal,
        authority: &Principal,
        manifest: &Manifest,
        decision: &str,
    ) -> Result<DelegationStatus, Error> {
        owner(self, administrator)?;
        foreign_manifest(self, manifest, authority)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut operation = load_effect(self, &coord, authority, manifest)?;
        if operation.decision != decision {
            return Err(Error::Conflict);
        }
        if operation.phase >= 3 {
            return Ok(status(self, &operation));
        }
        operation.phase = if operation.phase == 0 { 4 } else { 2 };
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        save_operation(
            &mut coord,
            &mut header,
            &mut budget,
            &effect_key(manifest)?,
            &mut operation,
        )?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(status(self, &operation))
    }
}
