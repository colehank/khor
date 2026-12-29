//! An execution is claimed once; reopening never turns an old claim into pending work.
use super::*;
pub(super) const OUTPUT_RESERVE: u64 = (MAX_ARTIFACTS * (MAX_BODY + 4096) + 8192) as u64;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub task: TaskRef,
    pub creator: Principal,
    pub run: Run,
    pub authority: String,
    pub epoch: u64,
    pub reservation: u64,
    pub result: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunIndex {
    fingerprint: String,
    task: TaskRef,
    run: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct RunSubmission {
    pub applied: bool,
    pub task: TaskRef,
    pub run: Run,
}
/// Private execution input is deliberately neither Debug nor Serialize.
pub struct Claim {
    pub task: TaskRef,
    pub run: Run,
    pub definition: Definition,
    pub principal: Principal,
    pub authority: String,
}

impl Store {
    pub fn lookup_run(
        &self,
        principal: &Principal,
        task: &TaskRef,
        request: &str,
    ) -> Result<Option<Run>, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        if !valid_id(request) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.head(&records, &meta, principal, task)?;
        let key = format!("run-request:{}", fingerprint(&(principal, task, request))?);
        let Some(index) = get::<RunIndex>(&records, &key)? else {
            return Ok(None);
        };
        if index.task != *task {
            return Err(Error::Corrupt);
        }
        let record = self.run_record(&records, &head, &index.run)?;
        if index.fingerprint
            != fingerprint(&(
                "run-request-v1",
                record.run.task_revision,
                &record.run.operation,
            ))?
        {
            return Err(Error::Corrupt);
        }
        Ok(Some(self.run_summary(record)))
    }
    /// Private detail for Host validation before accepting an explicit run request.
    pub fn execution_definition(
        &self,
        principal: &Principal,
        task: &TaskRef,
        revision: u64,
    ) -> Result<Definition, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.controlled_head(&records, &meta, principal, task)?;
        if revision == 0 || revision > head.revision {
            return Err(Error::NotVisible);
        }
        self.definition(&records, task, revision)
    }
    /// Return the immutable original input only for read-only receipt reconciliation.
    /// It does not claim, reset a phase, or grant permission to dispatch that input.
    pub fn reconciliation(
        &self,
        principal: &Principal,
        task: &TaskRef,
        run: &str,
    ) -> Result<Claim, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.controlled_head(&records, &meta, principal, task)?;
        let record = self.run_record(&records, &head, run)?;
        if !matches!(
            record.run.phase,
            RunPhase::Working | RunPhase::NeedsReconciliation
        ) {
            return Err(Error::NotReady);
        }
        let definition = self.definition(&records, task, record.run.task_revision)?;
        if definition.input_version()?.as_ref() != Some(&record.run.input_version) {
            return Err(Error::Corrupt);
        }
        Ok(Claim {
            task: task.clone(),
            run: record.run,
            definition,
            principal: record.creator,
            authority: record.authority,
        })
    }
    pub fn begin_run(
        &self,
        principal: &Principal,
        task: &TaskRef,
        expected_revision: u64,
        request: &str,
        operation: &str,
        authority: &str,
    ) -> Result<RunSubmission, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        if !valid_id(request) || !valid_id(operation) || !valid_digest(authority) {
            return Err(Error::Invalid);
        }
        let key = format!("run-request:{}", fingerprint(&(principal, task, request))?);
        let expected = fingerprint(&("run-request-v1", expected_revision, operation))?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut head = self.head(&records, &meta, principal, task)?;
        if head.creator != *principal {
            return Err(Error::NotVisible);
        }
        if let Some(index) = get::<RunIndex>(&records, &key)? {
            if index.task != *task || index.fingerprint != expected {
                return Err(Error::Conflict);
            }
            let record = self.run_record(&records, &head, &index.run)?;
            if record.run.task_revision != expected_revision || record.run.operation != operation {
                return Err(Error::Corrupt);
            }
            return Ok(RunSubmission {
                applied: false,
                task: task.clone(),
                run: self.run_summary(record),
            });
        }
        if head.revision != expected_revision {
            return Err(Error::Conflict);
        }
        if head.runs >= MAX_RUNS {
            return Err(Error::Capacity);
        }
        if let Some(id) = &head.latest_run {
            let prior = self.run_record(&records, &head, id)?;
            if matches!(
                prior.run.phase,
                RunPhase::Pending | RunPhase::Working | RunPhase::NeedsReconciliation
            ) {
                return Err(Error::NotReady);
            }
        }
        let definition = self.definition(&records, task, head.revision)?;
        if !definition.ready() {
            return Err(Error::NotReady);
        }
        let execution = definition.execution.as_ref().ok_or(Error::NotReady)?;
        // P5.1 has one explicitly chosen execution home. Delegation is P5.2.
        if execution.node != self.identity.node {
            return Err(Error::WrongStore);
        }
        let operation_key = format!(
            "operation:{}",
            fingerprint(&(principal, execution, operation))?
        );
        if get::<RunIndex>(&records, &operation_key)?.is_some() {
            return Err(Error::Conflict);
        }
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        budget.reserved = budget
            .reserved
            .checked_add(OUTPUT_RESERVE)
            .ok_or(Error::Capacity)?;
        if budget.reserved > CAPACITY {
            return Err(Error::Capacity);
        }
        let run = Run {
            id: new_id()?,
            task_revision: head.revision,
            input_version: head.input_version.clone().ok_or(Error::Corrupt)?,
            executor: execution.node.clone(),
            operation: operation.into(),
            phase: RunPhase::Pending,
            artifacts: vec![],
        };
        let record = Record {
            task: task.clone(),
            creator: head.creator.clone(),
            run: run.clone(),
            authority: authority.into(),
            epoch: self.epoch,
            reservation: OUTPUT_RESERVE,
            result: None,
        };
        head.runs += 1;
        head.latest_run = Some(run.id.clone());
        put(
            &mut records,
            &mut budget,
            &format!("task:{}", task.task),
            &head,
        )?;
        put(
            &mut records,
            &mut budget,
            &format!("run:{}", run.id),
            &record,
        )?;
        let index = RunIndex {
            fingerprint: expected,
            task: task.clone(),
            run: run.id.clone(),
        };
        put(&mut records, &mut budget, &key, &index)?;
        put(&mut records, &mut budget, &operation_key, &index)?;
        save_budget(&mut meta, &budget)?;
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(RunSubmission {
            applied: true,
            task: task.clone(),
            run,
        })
    }

    pub fn claim_run(
        &self,
        principal: &Principal,
        task: &TaskRef,
        run: &str,
        authority: &str,
    ) -> Result<Claim, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        if !valid_digest(authority) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.head(&records, &meta, principal, task)?;
        let mut record = self.run_record(&records, &head, run)?;
        if record.creator != *principal {
            return Err(Error::NotVisible);
        }
        if record.run.phase != RunPhase::Pending || record.epoch != self.epoch {
            return Err(Error::AlreadyClaimed);
        }
        if record.authority != authority {
            return Err(Error::NotVisible);
        }
        let definition = self.definition(&records, task, record.run.task_revision)?;
        if definition.input_version()?.as_ref() != Some(&record.run.input_version) {
            return Err(Error::Corrupt);
        }
        record.run.phase = RunPhase::Working;
        record.epoch = self.epoch;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        save_active(&mut records, &mut budget, &mut record)?;
        save_budget(&mut meta, &budget)?;
        let claim = Claim {
            task: task.clone(),
            run: record.run,
            definition,
            principal: record.creator,
            authority: record.authority,
        };
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(claim)
    }

    pub fn inspect_run(
        &self,
        principal: &Principal,
        task: &TaskRef,
        run: &str,
    ) -> Result<Run, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.head(&records, &meta, principal, task)?;
        Ok(self.run_summary(self.run_record(&records, &head, run)?))
    }

    pub fn mark_unknown(
        &self,
        principal: &Principal,
        task: &TaskRef,
        run: &str,
    ) -> Result<Run, Error> {
        self.change_phase(principal, task, run, false)
    }
    /// Pending has never been claimed by this Task. Its operation ID remains fenced.
    pub fn abandon_pending(
        &self,
        principal: &Principal,
        task: &TaskRef,
        run: &str,
    ) -> Result<Run, Error> {
        self.change_phase(principal, task, run, true)
    }
    fn change_phase(
        &self,
        principal: &Principal,
        task: &TaskRef,
        run: &str,
        abandon: bool,
    ) -> Result<Run, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.controlled_head(&records, &meta, principal, task)?;
        let mut record = self.run_record(&records, &head, run)?;
        if abandon && record.run.phase != RunPhase::Pending {
            return Err(Error::AlreadyClaimed);
        }
        if !abandon
            && !matches!(
                record.run.phase,
                RunPhase::Working | RunPhase::NeedsReconciliation
            )
        {
            return Err(Error::NotReady);
        }
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        if abandon {
            budget.reserved = budget
                .reserved
                .checked_sub(record.reservation)
                .ok_or(Error::Corrupt)?;
            record.run.phase = RunPhase::Denied;
            record.reservation = 0;
            put(&mut records, &mut budget, &format!("run:{run}"), &record)?;
        } else {
            record.run.phase = RunPhase::NeedsReconciliation;
            save_active(&mut records, &mut budget, &mut record)?;
        }
        save_budget(&mut meta, &budget)?;
        let result = self.run_summary(record);
        drop(meta);
        drop(records);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(result)
    }

    pub(super) fn run_record(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        head: &Head,
        id: &str,
    ) -> Result<Record, Error> {
        if !valid_id(id) {
            return Err(Error::Invalid);
        }
        let record: Record = get(records, &format!("run:{id}"))?.ok_or(Error::NotVisible)?;
        if record.task != head.task
            || record.creator != head.creator
            || record.run.id != id
            || record.run.task_revision == 0
            || record.run.task_revision > head.revision
            || !valid_digest(&record.run.input_version)
            || !valid_digest(&record.authority)
            || record.run.executor != self.identity.node
            || !valid_id(&record.run.operation)
            || record.epoch == 0
            || record.epoch > self.epoch
            || record.run.artifacts.len() > MAX_ARTIFACTS
        {
            return Err(Error::Corrupt);
        }
        if matches!(
            record.run.phase,
            RunPhase::Pending | RunPhase::Working | RunPhase::NeedsReconciliation
        ) {
            if !(OUTPUT_RESERVE - 4096..=OUTPUT_RESERVE + 4096).contains(&record.reservation)
                || !record.run.artifacts.is_empty()
                || record.result.is_some()
            {
                return Err(Error::Corrupt);
            }
        } else if record.reservation != 0 {
            return Err(Error::Corrupt);
        }
        let definition = self.definition(records, &head.task, record.run.task_revision)?;
        if !definition.ready()
            || definition
                .execution
                .as_ref()
                .is_none_or(|e| e.node != record.run.executor)
            || definition.input_version()?.as_ref() != Some(&record.run.input_version)
        {
            return Err(Error::Corrupt);
        }
        if record.run.phase == RunPhase::Completed {
            if record.result.as_ref().is_none_or(|s| !valid_digest(s))
                || record.run.artifacts.is_empty()
            {
                return Err(Error::Corrupt);
            }
            let mut seen = std::collections::BTreeSet::new();
            for artifact in &record.run.artifacts {
                if artifact.reference.task != record.task
                    || !valid_id(&artifact.reference.artifact)
                    || !valid_digest(&artifact.reference.version)
                    || !seen.insert(&artifact.reference.artifact)
                    || artifact.run != id
                    || artifact.task_revision != record.run.task_revision
                    || artifact.input_version != record.run.input_version
                    || artifact.byte_len > MAX_BODY as u64
                {
                    return Err(Error::Corrupt);
                }
            }
        } else if record.result.is_some() || !record.run.artifacts.is_empty() {
            return Err(Error::Corrupt);
        }
        Ok(record)
    }
    pub(super) fn run_summary(&self, mut record: Record) -> Run {
        if record.epoch != self.epoch
            && matches!(record.run.phase, RunPhase::Pending | RunPhase::Working)
        {
            record.run.phase = RunPhase::NeedsReconciliation;
        }
        record.run
    }
    pub(super) fn progress_with_runs(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        head: &Head,
        definition: &Definition,
    ) -> Result<Progress, Error> {
        let mut result = progress(head, definition)?;
        if let Some(id) = &head.latest_run {
            let run = self.run_summary(self.run_record(records, head, id)?);
            result.phase = if run.task_revision != head.revision {
                if matches!(
                    run.phase,
                    RunPhase::Pending | RunPhase::Working | RunPhase::NeedsReconciliation
                ) {
                    TaskPhase::Blocked
                } else {
                    result.phase
                }
            } else {
                match run.phase {
                    RunPhase::Pending | RunPhase::Working => TaskPhase::Running,
                    RunPhase::NeedsReconciliation => TaskPhase::NeedsReconciliation,
                    RunPhase::Completed => TaskPhase::ResultsAvailable,
                    _ => TaskPhase::Blocked,
                }
            };
            result.latest_run = Some(run);
        }
        Ok(result)
    }
}

// Preserve bytes + reservation exactly while an accepted execution changes state.
// Reservation uses a six-digit bounded range, so changing its value cannot change
// its own JSON width. No per-transition disk scan or unbounded retry is needed.
fn save_active(
    table: &mut redb::Table<'_, &'static str, &'static [u8]>,
    budget: &mut Budget,
    record: &mut Record,
) -> Result<(), Error> {
    let key = format!("run:{}", record.run.id);
    let old = table
        .get(key.as_str())
        .map_err(|_| Error::Storage)?
        .ok_or(Error::Corrupt)?
        .value()
        .len() as u64;
    let new = serde_json::to_vec(record)
        .map_err(|_| Error::Invalid)?
        .len() as u64;
    let before = record.reservation;
    record.reservation = before
        .checked_add(old)
        .and_then(|n| n.checked_sub(new))
        .ok_or(Error::Corrupt)?;
    if !(OUTPUT_RESERVE - 4096..=OUTPUT_RESERVE + 4096).contains(&record.reservation) {
        return Err(Error::Corrupt);
    }
    budget.reserved = budget
        .reserved
        .checked_sub(before)
        .and_then(|n| n.checked_add(record.reservation))
        .ok_or(Error::Corrupt)?;
    put(table, budget, &key, record)
}
