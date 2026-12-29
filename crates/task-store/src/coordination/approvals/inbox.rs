//! A role alone is not a request. The owner opts an existing, unused,
//! expiring grant into one explicit review of its exact manifest.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Review {
    pub(super) request: String,
    pub(super) outcome: ReviewOutcome,
}

fn request_key(grant: &ApproverGrant) -> Result<String, Error> {
    fingerprint(&(
        "approval-review-v1",
        &grant.id,
        &grant.principal,
        &grant.manifest,
        grant.until,
    ))
}

fn prefix(subject: &Principal) -> Result<String, Error> {
    Ok(format!("review:{}:", fingerprint(subject)?))
}

impl Store {
    /// Used only to discover a candidate on the Host. Return to the client
    /// only after checking the current authenticated binding in review().
    pub fn next_review(
        &self,
        principal: &Principal,
        after: Option<&str>,
        now: u64,
    ) -> Result<Option<String>, Error> {
        principal.validate()?;
        if after.is_some_and(|v| !valid_digest(v)) {
            return Err(Error::Invalid);
        }
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        self.coordination_header(&tx.open_table(META).map_err(|_| Error::Corrupt)?)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let prefix = prefix(principal)?;
        let start = format!("{}{}", prefix, after.unwrap_or_default());
        let end = format!("{prefix}g");
        for entry in coord
            .range(start.as_str()..end.as_str())
            .map_err(|_| Error::Corrupt)?
        {
            let (key, _) = entry.map_err(|_| Error::Corrupt)?;
            let manifest = key
                .value()
                .strip_prefix(&prefix)
                .filter(|m| valid_digest(m))
                .ok_or(Error::Corrupt)?;
            if Some(manifest) == after {
                continue;
            }
            let grant = read_grant(&coord, manifest, principal)?.ok_or(Error::Corrupt)?;
            if self.grant_current(&grant, now) && grant.review.is_some() {
                return Ok(Some(manifest.into()));
            }
        }
        Ok(None)
    }

    pub fn request_review(
        &self,
        owner: &Principal,
        subject: &Principal,
        manifest: &str,
        verify: impl FnOnce(&Manifest) -> Result<ApprovalBinding, Error>,
    ) -> Result<String, Error> {
        owner.validate()?;
        subject.validate()?;
        if !self.is_owner(owner) || self.is_owner(subject) {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut grant = read_grant(&coord, manifest, subject)?.ok_or(Error::NotVisible)?;
        if grant.review.is_some() {
            return Err(Error::Conflict);
        }
        // Legacy approvals may have several request numbers on one grant.
        // Do not present a new request if that grant has ever decided.
        for entry in coord
            .range("decision:".."decision;")
            .map_err(|_| Error::Corrupt)?
        {
            let (key, _) = entry.map_err(|_| Error::Corrupt)?;
            let id = key
                .value()
                .strip_prefix("decision:")
                .ok_or(Error::Corrupt)?;
            if decision_record(&coord, id)?.grant.as_ref() == Some(&grant.id) {
                return Err(Error::Conflict);
            }
        }
        let row = manifest_row(&coord, manifest)?;
        let binding = verify(&row.manifest)?;
        if !self.grant_current(&grant, binding.now) || binding.approver.as_ref() != Some(subject) {
            return Err(Error::NotVisible);
        }
        self.current_manifest(
            &tx.open_table(ROWS).map_err(|_| Error::Corrupt)?,
            &meta,
            &coord,
            &row,
            &binding.context(),
        )?;
        let request = request_key(&grant)?;
        grant.review = Some(Review {
            request: request.clone(),
            outcome: ReviewOutcome::Pending,
        });
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &grant_key(manifest, subject)?,
            &grant,
        )?;
        // Only an index, never a source of authority. Nonces change on regrant.
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &format!("{}{manifest}", prefix(subject)?),
            &request,
        )?;
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)?;
        Ok(request)
    }

    /// Recheck identity, source, target and clock *after* waiting for the writer.
    /// The ordinary decision, request index and inbox transition commit together.
    pub fn resolve_review(
        &self,
        subject: &Principal,
        manifest: &str,
        request: &str,
        approve: bool,
        verify: impl FnOnce(&Manifest) -> Result<ApprovalBinding, Error>,
    ) -> Result<(), Error> {
        subject.validate()?;
        if self.is_owner(subject) {
            return Err(Error::NotVisible);
        }
        let tx = self.db.begin_write().map_err(|_| Error::Storage)?;
        let (mut grant, binding) = {
            let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
            self.coordination_header(&meta)?;
            let coord = open_coord(&tx)?;
            let grant = read_grant(&coord, manifest, subject)?.ok_or(Error::NotVisible)?;
            let review = checked(&coord, &grant)?;
            let row = manifest_row(&coord, manifest)?;
            let binding = verify(&row.manifest)?;
            if !self.grant_current(&grant, binding.now)
                || binding.approver.as_ref() != Some(subject)
            {
                return Err(Error::NotVisible);
            }
            if review.request != request || review.outcome != ReviewOutcome::Pending {
                return Err(Error::Conflict);
            }
            self.current_manifest(
                &tx.open_table(ROWS).map_err(|_| Error::Corrupt)?,
                &meta,
                &coord,
                &row,
                &binding.context(),
            )?;
            (grant, binding)
        };
        let outcome = if approve {
            let submission = self.approve_locked(
                &tx,
                subject,
                &binding.context(),
                &ApproveManifest {
                    manifest: manifest.into(),
                    request: request.into(),
                    until: grant.until,
                },
                Some(request),
            )?;
            if !submission.applied {
                return Err(Error::Conflict);
            }
            ReviewOutcome::Approved {
                decision: submission.decision.id,
            }
        } else {
            ReviewOutcome::Declined
        };
        grant.review = Some(Review {
            request: request.into(),
            outcome,
        });
        let mut meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        let mut header = self.coordination_header(&meta)?;
        let mut coord = open_coord(&tx)?;
        let mut budget: Budget = get(&meta, "budget")?.ok_or(Error::Corrupt)?;
        cput(
            &mut coord,
            &mut header,
            &mut budget,
            &grant_key(manifest, subject)?,
            &grant,
        )?;
        insert_meta(&mut meta, HEADER, &header)?;
        save_budget(&mut meta, &budget)?;
        drop(coord);
        drop(meta);
        tx.commit().map_err(|_| Error::Storage)
    }

    pub fn review(
        &self,
        subject: &Principal,
        manifest: &str,
        request: Option<&str>,
        verify: impl FnOnce(&Manifest) -> Result<ApprovalBinding, Error>,
    ) -> Result<ApprovalReview, Error> {
        subject.validate()?;
        let tx = self.db.begin_read().map_err(|_| Error::Storage)?;
        let meta = tx.open_table(META).map_err(|_| Error::Corrupt)?;
        self.coordination_header(&meta)?;
        let coord = tx.open_table(COORD).map_err(|_| Error::Corrupt)?;
        let grant = read_grant(&coord, manifest, subject)?.ok_or(Error::NotVisible)?;
        let review = checked(&coord, &grant)?;
        let row = manifest_row(&coord, manifest)?;
        let binding = verify(&row.manifest)?;
        if !self.grant_current(&grant, binding.now)
            || binding.approver.as_ref() != Some(subject)
            || request.is_some_and(|id| id != review.request)
        {
            return Err(Error::NotVisible);
        }
        let context = binding.context();
        let current = match self.current_manifest(
            &tx.open_table(ROWS).map_err(|_| Error::Corrupt)?,
            &meta,
            &coord,
            &row,
            &context,
        ) {
            Ok(()) => true,
            Err(Error::Conflict | Error::NotVisible | Error::NotReady) => false,
            Err(e) => return Err(e),
        };
        let applicable = current
            && match &review.outcome {
                ReviewOutcome::Pending => true,
                ReviewOutcome::Declined => false,
                ReviewOutcome::Approved { decision } => {
                    let saved = read_decision(&coord, decision)?;
                    if saved.approver != *subject
                        || saved.manifest != manifest
                        || saved.grant.as_ref() != Some(&grant.id)
                        || saved.until != grant.until
                    {
                        return Err(Error::Corrupt);
                    }
                    self.decision_current(&coord, &saved, &context)?
                }
            };
        let b = row.manifest.binding;
        Ok(ApprovalReview {
            request: review.request.clone(),
            manifest: manifest.into(),
            revision: b.revision,
            artifact: b.artifact,
            content_digest: b.content_digest,
            byte_len: b.byte_len,
            target: b.target,
            operation: b.operation,
            until: grant.until,
            checked_at: binding.now,
            outcome: review.outcome.clone(),
            applicable,
        })
    }
}

pub(super) fn checked<'a>(
    coord: &impl ReadableTable<&'static str, &'static [u8]>,
    grant: &'a ApproverGrant,
) -> Result<&'a Review, Error> {
    let review = grant.review.as_ref().ok_or(Error::NotVisible)?;
    let key = format!("{}{}", prefix(&grant.principal)?, grant.manifest);
    if review.request != request_key(grant)?
        || get::<String>(coord, &key)?.as_ref() != Some(&review.request)
    {
        return Err(Error::Corrupt);
    }
    Ok(review)
}
