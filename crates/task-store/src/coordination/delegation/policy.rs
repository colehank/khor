use super::*;
impl Store {
    /// Test adapter configuration is native-only and never returned by public metadata.
    pub fn configure_fixture(
        &self,
        administrator: &Principal,
        resource: &str,
        address: SocketAddr,
        publisher_id: &str,
    ) -> Result<DelegatedTarget, Error> {
        owner(self, administrator)?;
        if !valid_id(resource)
            || !address.ip().is_loopback()
            || address.port() == 0
            || !valid_digest(publisher_id)
        {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut names: Vec<String> = get(&coord, "publishers")?.unwrap_or_default();
        if names.len() > 16
            || names.iter().any(|name| !valid_id(name))
            || names
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != names.len()
        {
            return Err(Error::Corrupt);
        }
        let exists = coord
            .get(format!("publisher:{resource}").as_str())
            .map_err(|_| Error::Corrupt)?
            .is_some();
        if exists != names.iter().any(|name| name == resource) {
            return Err(Error::Corrupt);
        }
        if exists {
            let old = read_publisher(&coord, &self.identity.node, resource)?;
            if old.active == 1 && old.address == address && old.publisher == publisher_id {
                return Ok(old.selection);
            }
        } else {
            if names.len() == 16 {
                return Err(Error::Capacity);
            }
            names.push(resource.into());
        }
        let selection = DelegatedTarget {
            node: self.identity.node.clone(),
            resource: resource.into(),
            generation: new_id()?,
            capability: DelegatedCapability::FixturePublish,
        };
        let publisher = Publisher {
            selection: selection.clone(),
            address,
            publisher: publisher_id.into(),
            active: 1,
        };
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        cput(&mut coord, &mut header, &mut budget, "publishers", &names)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &format!("publisher:{resource}"),
            &publisher,
        )?;
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(selection)
    }
    pub fn withdraw_fixture(&self, administrator: &Principal, resource: &str) -> Result<(), Error> {
        owner(self, administrator)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut publisher = read_publisher(&coord, &self.identity.node, resource)?;
        publisher.active = 0;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &format!("publisher:{resource}"),
            &publisher,
        )?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)
    }
    pub fn fixture_target(
        &self,
        administrator: &Principal,
        manifest: &Manifest,
    ) -> Result<FixtureTarget, Error> {
        owner(self, administrator)?;
        manifest.validate()?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let publisher = selected_publisher(&coord, &self.identity.node, manifest)?;
        Ok(FixtureTarget {
            selection: publisher.selection,
            address: publisher.address,
            publisher: publisher.publisher,
        })
    }
    pub fn grant_dispatch(
        &self,
        administrator: &Principal,
        context: &ApprovalContext<'_>,
        manifest_id: &str,
        until: u64,
    ) -> Result<bool, Error> {
        owner(self, administrator)?;
        lifetime(context.now, until)?;
        context.actor.validate()?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let row = manifest_row(&coord, manifest_id)?;
        self.current_manifest(&records, &meta, &coord, &row, context)?;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        let applied = save_scope(
            self,
            &mut coord,
            &mut header,
            &mut budget,
            &ScopeRequest {
                kind: DISPATCH,
                manifest: &row.manifest,
                subject: &row.manifest.binding.initiator,
                now: context.now,
                until,
            },
        )?;
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(applied)
    }
    /// Read-only preflight. It grants no input transfer and never creates an operation.
    pub fn delegated_executor_ready(
        &self,
        authority: &Principal,
        manifest: &Manifest,
        now: u64,
    ) -> Result<bool, Error> {
        foreign_manifest(self, manifest, authority)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let Some(grant) = read_scope(&coord, EXECUTOR, &manifest.id)? else {
            return Ok(false);
        };
        if !scope_matches(&grant, manifest, authority) || !active_scope(self, &grant, now)? {
            return Ok(false);
        }
        match selected_publisher(&coord, &self.identity.node, manifest) {
            Ok(_) => {}
            Err(Error::NotVisible) => return Ok(false),
            Err(error) => return Err(error),
        }
        let receipt = read_scope(&coord, RECEIPT, &manifest.id)?.ok_or(Error::Corrupt)?;
        if !scope_matches(&receipt, manifest, authority) {
            return Err(Error::Corrupt);
        }
        match load_effect(self, &coord, authority, manifest) {
            Ok(operation) => Ok(operation.scope == grant.nonce && operation.epoch == self.epoch),
            Err(Error::NotReady) if receipt.active == 0 => Ok(true),
            Err(Error::NotReady) => Err(Error::Corrupt),
            Err(error) => Err(error),
        }
    }
    /// A private, non-bearer witness for the exact native grant during an upload.
    /// It does not authorize the source to release Artifact bytes.
    pub fn delegated_executor_admission(
        &self,
        authority: &Principal,
        manifest: &Manifest,
        now: u64,
    ) -> Result<String, Error> {
        foreign_manifest(self, manifest, authority)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let grant = read_scope(&coord, EXECUTOR, &manifest.id)?.ok_or(Error::NotVisible)?;
        if !scope_matches(&grant, manifest, authority) || !active_scope(self, &grant, now)? {
            return Err(Error::NotVisible);
        }
        let publisher = selected_publisher(&coord, &self.identity.node, manifest)?;
        let receipt = read_scope(&coord, RECEIPT, &manifest.id)?.ok_or(Error::Corrupt)?;
        if !scope_matches(&receipt, manifest, authority) {
            return Err(Error::Corrupt);
        }
        match load_effect(self, &coord, authority, manifest) {
            Ok(operation) if operation.scope != grant.nonce || operation.epoch != self.epoch => {
                return Err(Error::NotVisible);
            }
            Ok(_) => {}
            Err(Error::NotReady) if receipt.active == 0 => {}
            Err(Error::NotReady) => return Err(Error::Corrupt),
            Err(error) => return Err(error),
        }
        admission_fingerprint(&grant, &publisher)
    }
    pub fn grant_executor(
        &self,
        administrator: &Principal,
        authority: &Principal,
        manifest: &Manifest,
        now: u64,
        until: u64,
    ) -> Result<bool, Error> {
        owner(self, administrator)?;
        foreign_manifest(self, manifest, authority)?;
        lifetime(now, until)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        selected_publisher(&coord, &self.identity.node, manifest)?;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        let applied = save_scope(
            self,
            &mut coord,
            &mut header,
            &mut budget,
            &ScopeRequest {
                kind: EXECUTOR,
                manifest,
                subject: authority,
                now,
                until,
            },
        )?;
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(applied)
    }
    /// Explicitly authorizes only metadata reconciliation of an already accepted operation.
    /// The preallocated fixed-width row keeps this control action available at capacity.
    pub fn grant_original_receipt(
        &self,
        administrator: &Principal,
        authority: &Principal,
        manifest: &Manifest,
        now: u64,
        until: u64,
    ) -> Result<(), Error> {
        owner(self, administrator)?;
        foreign_manifest(self, manifest, authority)?;
        lifetime(now, until)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let record = load_effect(self, &coord, authority, manifest)?;
        let mut grant = read_scope(&coord, RECEIPT, &manifest.id)?.ok_or(Error::Corrupt)?;
        if !scope_matches(&grant, manifest, authority) || record.principal != *authority {
            return Err(Error::NotVisible);
        }
        grant.nonce = new_id()?;
        grant.epoch = stamp(self.epoch);
        grant.until = stamp(until);
        grant.active = 1;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &grant_key(RECEIPT, &manifest.id),
            &grant,
        )?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)
    }
    pub fn revoke_executor(
        &self,
        administrator: &Principal,
        manifest_id: &str,
    ) -> Result<(), Error> {
        owner(self, administrator)?;
        if !valid_digest(manifest_id) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        for kind in [EXECUTOR, RECEIPT] {
            // Malformed scopes already fail closed. Their bytes are preserved; an
            // unrelated malformed row cannot prevent closing another valid scope.
            if let Ok(Some(mut grant)) = read_scope(&coord, kind, manifest_id) {
                grant.active = 0;
                grant.nonce = new_id()?;
                cput(
                    &mut coord,
                    &mut header,
                    &mut budget,
                    &grant_key(kind, manifest_id),
                    &grant,
                )?;
            }
        }
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)
    }
}
