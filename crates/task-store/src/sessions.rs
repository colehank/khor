//! Immutable task context; a binding never grants terminal access or sends input.
use super::*;

impl Store {
    pub fn bind_session(
        &self,
        principal: &Principal,
        binding: &SessionBinding,
    ) -> Result<SessionBinding, Error> {
        principal.validate()?;
        self.check_ref(&binding.task)?;
        if !valid_id(&binding.node) || !valid_id(&binding.session) || !valid_id(&binding.generation)
        {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.controlled_head(&records, &meta, principal, &binding.task)?;
        let key = format!("session:{}:{}", binding.task.task, binding.revision);
        if head.revision != binding.revision {
            return Err(Error::Conflict);
        }
        if let Some(existing) = get::<SessionBinding>(&records, &key)? {
            return if existing == *binding {
                Ok(existing)
            } else {
                Err(Error::Conflict)
            };
        }
        let definition = self.definition(&records, &binding.task, head.revision)?;
        if definition
            .execution
            .as_ref()
            .is_none_or(|e| e.node != binding.node || e.capability != "terminal")
        {
            return Err(Error::Invalid);
        }
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        put(&mut records, &mut budget, &key, binding)?;
        save_budget(&mut meta, &budget)?;
        drop(records);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(binding.clone())
    }

    pub fn task_session(
        &self,
        principal: &Principal,
        task: &TaskRef,
    ) -> Result<Option<SessionBinding>, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.controlled_head(&records, &meta, principal, task)?;
        self.session_at(&records, task, head.revision)
    }

    /// Host candidates only. The Host must check a current read grant and
    /// live terminal generation for each row. History never implies control.
    pub fn task_sessions(
        &self,
        principal: &Principal,
        task: &TaskRef,
    ) -> Result<Vec<SessionBinding>, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.controlled_head(&records, &meta, principal, task)?;
        let mut result = Vec::new();
        for revision in (1..=head.revision).rev() {
            if let Some(binding) = self.session_at(&records, task, revision)? {
                result.push(binding);
                if result.len() == MAX_ACTIVITY_ROWS {
                    break;
                }
            }
        }
        Ok(result)
    }

    fn session_at(
        &self,
        records: &impl ReadableTable<&'static str, &'static [u8]>,
        task: &TaskRef,
        revision: u64,
    ) -> Result<Option<SessionBinding>, Error> {
        let binding: Option<SessionBinding> =
            get(records, &format!("session:{}:{}", task.task, revision))?;
        if let Some(b) = &binding {
            let definition = self.definition(records, task, revision)?;
            if b.task != *task
                || b.revision != revision
                || !valid_id(&b.node)
                || !valid_id(&b.session)
                || !valid_id(&b.generation)
                || definition
                    .execution
                    .as_ref()
                    .is_none_or(|e| e.node != b.node || e.capability != "terminal")
            {
                return Err(Error::Corrupt);
            }
        }
        Ok(binding)
    }
}
