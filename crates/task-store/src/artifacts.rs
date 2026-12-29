//! Immutable evidence and independently revocable, version-specific body access.
use super::*;

/// Private bytes are neither Debug nor returned by progress queries.
#[derive(Serialize)]
pub struct Output {
    pub kind: ArtifactKind,
    pub bytes: Vec<u8>,
}
impl Output {
    /// Version 1 binds bytes and kind to the precise input and execution.
    pub fn version(
        &self,
        task: &TaskRef,
        run: &str,
        revision: u64,
        input: &str,
    ) -> Result<String, Error> {
        fingerprint(&("task-artifact-v1", task, run, revision, input, self))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    artifact: Artifact,
    creator: Principal,
    authority: String,
    original_access: u8,
    policy: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    reference: ArtifactRef,
    principal: Principal,
    policy: String,
    epoch: u64,
    until: u64,
}

impl Store {
    /// Host-only provenance for checking current body authority; never a progress DTO.
    pub fn artifact_origin(
        &self,
        administrator: &Principal,
        reference: &ArtifactRef,
    ) -> Result<Claim, Error> {
        administrator.validate()?;
        self.check_ref(&reference.task)?;
        if !self.is_owner(administrator) {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let evidence = self.evidence(&records, &meta, reference)?;
        let head = self.head(&records, &meta, administrator, &reference.task)?;
        let record = self.run_record(&records, &head, &evidence.artifact.run)?;
        let definition = self.definition(&records, &reference.task, record.run.task_revision)?;
        if definition.input_version()?.as_ref() != Some(&record.run.input_version) {
            return Err(Error::Corrupt);
        }
        Ok(Claim {
            task: reference.task.clone(),
            run: record.run,
            definition,
            principal: record.creator,
            authority: record.authority,
        })
    }
    /// Only a confirmed original operation may complete a claim. This never dispatches work.
    pub fn complete_run(
        &self,
        principal: &Principal,
        task: &TaskRef,
        run: &str,
        authority: &str,
        outputs: &[Output],
    ) -> Result<Run, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        if !valid_digest(authority)
            || outputs.is_empty()
            || outputs.len() > MAX_ARTIFACTS
            || outputs.iter().any(|o| o.bytes.len() > MAX_BODY)
        {
            return Err(Error::Invalid);
        }
        let result = fingerprint(&("task-result-v1", outputs))?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.controlled_head(&records, &meta, principal, task)?;
        let mut record = self.run_record(&records, &head, run)?;
        if record.authority != authority {
            return Err(Error::NotVisible);
        }
        if record.run.phase == RunPhase::Completed {
            return if record.result.as_ref() == Some(&result) {
                Ok(record.run)
            } else {
                Err(Error::Conflict)
            };
        }
        if !matches!(
            record.run.phase,
            RunPhase::Working | RunPhase::NeedsReconciliation
        ) {
            return Err(Error::NotReady);
        }
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        budget.reserved = budget
            .reserved
            .checked_sub(record.reservation)
            .ok_or(Error::Corrupt)?;
        for output in outputs {
            let reference = ArtifactRef {
                task: task.clone(),
                artifact: new_id()?,
                version: output.version(
                    task,
                    run,
                    record.run.task_revision,
                    &record.run.input_version,
                )?,
            };
            let artifact = Artifact {
                reference: reference.clone(),
                run: run.into(),
                task_revision: record.run.task_revision,
                input_version: record.run.input_version.clone(),
                byte_len: output.bytes.len() as u64,
                kind: output.kind,
            };
            let evidence = Evidence {
                artifact: artifact.clone(),
                creator: record.creator.clone(),
                authority: record.authority.clone(),
                original_access: 1,
                policy: new_id()?,
            };
            let limit = data_limit(&budget)?;
            put_bytes(
                &mut records,
                &mut budget,
                &format!("body:{}", reference.artifact),
                &output.bytes,
                limit,
            )?;
            put(
                &mut records,
                &mut budget,
                &format!("artifact:{}", reference.artifact),
                &evidence,
            )?;
            record.run.artifacts.push(artifact);
        }
        record.run.phase = RunPhase::Completed;
        record.reservation = 0;
        record.result = Some(result);
        put(&mut records, &mut budget, &format!("run:{run}"), &record)?;
        save_budget(&mut meta, &budget)?;
        let result = record.run;
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(result)
    }

    /// Host must derive current_authority from current authorization, never from caller JSON.
    /// Body permission does not imply progress permission, or vice versa.
    pub fn body(
        &self,
        principal: &Principal,
        reference: &ArtifactRef,
        current_authority: Option<&str>,
        now: u64,
    ) -> Result<Vec<u8>, Error> {
        principal.validate()?;
        self.check_ref(&reference.task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        Ok(self
            .body_in(
                &records,
                &meta,
                principal,
                reference,
                current_authority,
                now,
            )?
            .0)
    }
    pub(super) fn body_in(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        principal: &Principal,
        reference: &ArtifactRef,
        current_authority: Option<&str>,
        now: u64,
    ) -> Result<(Vec<u8>, String), Error> {
        let (evidence, proof, _) =
            self.body_access(records, meta, principal, reference, current_authority, now)?;
        let key = format!("body:{}", reference.artifact);
        let bytes = records
            .get(key.as_str())
            .map_err(|_| Error::Corrupt)?
            .ok_or(Error::Corrupt)?;
        if bytes.value().len() as u64 != evidence.artifact.byte_len
            || bytes.value().len() > MAX_BODY
        {
            return Err(Error::Corrupt);
        }
        let output = Output {
            kind: evidence.artifact.kind,
            bytes: bytes.value().to_vec(),
        };
        let version = output.version(
            &reference.task,
            &evidence.artifact.run,
            evidence.artifact.task_revision,
            &evidence.artifact.input_version,
        )?;
        if version != reference.version {
            return Err(Error::Corrupt);
        }
        Ok((output.bytes, proof))
    }

    /// Validate visibility without opening body bytes. A client can only
    /// keep an already displayed version for this bounded duration.
    pub fn body_display_ms(
        &self,
        principal: &Principal,
        reference: &ArtifactRef,
        current_authority: Option<&str>,
        now_ms: u64,
    ) -> Result<u64, Error> {
        principal.validate()?;
        self.check_ref(&reference.task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let (_, _, until) = self.body_access(
            &records,
            &meta,
            principal,
            reference,
            current_authority,
            now_ms / 1000,
        )?;
        Ok(until.saturating_mul(1000).saturating_sub(now_ms).min(5000))
    }

    fn body_access(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        principal: &Principal,
        reference: &ArtifactRef,
        current_authority: Option<&str>,
        now: u64,
    ) -> Result<(Evidence, String, u64), Error> {
        let evidence = self.evidence(records, meta, reference)?;
        let original = evidence.original_access == 1
            && evidence.creator == *principal
            && current_authority == Some(evidence.authority.as_str());
        let grant: Option<Grant> = get(records, &grant_key(principal, reference)?)?;
        let explicit = grant.as_ref().is_some_and(|g| {
            g.reference == *reference
                && g.principal == *principal
                && g.policy == evidence.policy
                && g.epoch == self.epoch
                && g.until > now
        });
        if !self.is_owner(principal) && !original && !explicit {
            return Err(Error::NotVisible);
        }
        let proof = if self.is_owner(principal) {
            fingerprint(&("artifact-owner-v1", principal, reference, self.epoch))?
        } else if original {
            fingerprint(&(
                "artifact-original-v1",
                principal,
                reference,
                &evidence.policy,
                &evidence.authority,
            ))?
        } else {
            fingerprint(&(
                "artifact-grant-v1",
                grant.as_ref().ok_or(Error::NotVisible)?,
            ))?
        };
        let until = if self.is_owner(principal) || original {
            u64::MAX
        } else {
            grant.ok_or(Error::NotVisible)?.until
        };
        Ok((evidence, proof, until))
    }

    /// A fixed-size policy change invalidates every prior explicit body grant without scanning.
    pub fn set_body_access(
        &self,
        administrator: &Principal,
        reference: &ArtifactRef,
        original_allowed: bool,
    ) -> Result<(), Error> {
        administrator.validate()?;
        self.check_ref(&reference.task)?;
        if !self.is_owner(administrator) {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut evidence = self.evidence(&records, &meta, reference)?;
        evidence.original_access = u8::from(original_allowed);
        evidence.policy = new_id()?;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        put(
            &mut records,
            &mut budget,
            &format!("artifact:{}", reference.artifact),
            &evidence,
        )?;
        coordination::invalidate_source(&tx, &meta, &mut budget, reference, &evidence.creator)?;
        save_budget(&mut meta, &budget)?;
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)
    }

    /// Explicit grants are bounded to one writer lifetime and one day; revoke only deletes.
    pub fn grant_body(
        &self,
        administrator: &Principal,
        principal: &Principal,
        reference: &ArtifactRef,
        now: u64,
        until: Option<u64>,
    ) -> Result<(), Error> {
        administrator.validate()?;
        principal.validate()?;
        self.check_ref(&reference.task)?;
        if !self.is_owner(administrator) {
            return Err(Error::NotVisible);
        }
        if until.is_some_and(|n| n <= now || n.saturating_sub(now) > 86400) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let evidence = self.evidence(&records, &meta, reference)?;
        let key = grant_key(principal, reference)?;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        if let Some(until) = until {
            put(
                &mut records,
                &mut budget,
                &key,
                &Grant {
                    reference: reference.clone(),
                    principal: principal.clone(),
                    policy: evidence.policy,
                    epoch: self.epoch,
                    until,
                },
            )?;
        } else if let Some(old) = records.remove(key.as_str()).map_err(|_| Error::Storage)? {
            budget.bytes = budget
                .bytes
                .checked_sub((old.value().len() + key.len()) as u64)
                .ok_or(Error::Corrupt)?;
        }
        if evidence.creator == *principal {
            coordination::invalidate_source(&tx, &meta, &mut budget, reference, principal)?;
        }
        save_budget(&mut meta, &budget)?;
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)
    }

    fn evidence(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        reference: &ArtifactRef,
    ) -> Result<Evidence, Error> {
        if !valid_id(&reference.artifact) || !valid_digest(&reference.version) {
            return Err(Error::Invalid);
        }
        let evidence: Evidence =
            get(records, &format!("artifact:{}", reference.artifact))?.ok_or(Error::NotVisible)?;
        if evidence.artifact.reference != *reference
            || evidence.artifact.byte_len > MAX_BODY as u64
            || !valid_digest(&evidence.authority)
            || !valid_digest(&evidence.policy)
            || evidence.original_access > 1
        {
            return Err(Error::Corrupt);
        }
        let head = self.load_head(records, meta, &reference.task)?;
        if head.task != reference.task || head.creator != evidence.creator {
            return Err(Error::Corrupt);
        }
        let run = self.run_record(records, &head, &evidence.artifact.run)?;
        if run.run.phase != RunPhase::Completed
            || !run.run.artifacts.contains(&evidence.artifact)
            || run.authority != evidence.authority
        {
            return Err(Error::Corrupt);
        }
        Ok(evidence)
    }
}
fn grant_key(principal: &Principal, reference: &ArtifactRef) -> Result<String, Error> {
    Ok(format!(
        "body-grant:{}",
        fingerprint(&(principal, reference))?
    ))
}
