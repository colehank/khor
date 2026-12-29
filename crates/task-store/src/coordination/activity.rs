use super::*;

impl Store {
    /// Candidates for a single authorized Run. Reuse the bounded per-task
    /// manifest index. Never enumerate other tasks, reviewers or decisions.
    pub fn task_manifests(
        &self,
        principal: &Principal,
        task: &TaskRef,
        run: &str,
        now: u64,
    ) -> Result<Vec<Manifest>, Error> {
        principal.validate()?;
        self.check_ref(task)?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let records = tx.open_table(ROWS).map_err(|_| Error::Corrupt)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let head = self.head(&records, &meta, principal, task)?;
        let record = self.run_record(&records, &head, run)?;
        match self.coordination_header(&meta) {
            Err(Error::Unsupported) => return Ok(Vec::new()),
            other => {
                other?;
            }
        }
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let key = format!("task:{}", fingerprint(task)?);
        let list: Vec<String> = get(&coord, &key)?.unwrap_or_default();
        if list.len() > MAX_MANIFESTS {
            return Err(Error::Corrupt);
        }
        let mut result = vec![];
        for id in list.iter().rev() {
            let row = manifest_row(&coord, id)?;
            let binding = &row.manifest.binding;
            if binding.task != *task || binding.initiator != head.creator {
                return Err(Error::Corrupt);
            }
            if !record
                .run
                .artifacts
                .iter()
                .any(|a| a.reference == binding.artifact)
            {
                continue;
            }
            match self.manifest_observer(&records, &meta, &coord, &row, principal, now) {
                Ok(()) => result.push(row.manifest),
                Err(Error::NotVisible) => continue,
                Err(e) => return Err(e),
            }
            if result.len() == MAX_ACTIVITY_ROWS {
                break;
            }
        }
        Ok(result)
    }
}
