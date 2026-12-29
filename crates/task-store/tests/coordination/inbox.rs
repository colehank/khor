//! An authorization permits a review but cannot create or answer it by itself.
use super::*;

impl Fixture {
    fn verified(&self) -> ApprovalBinding {
        ApprovalBinding {
            actor: self.actor.clone(),
            approver: Some(self.approver.clone()),
            proof: Some(self.proof.clone()),
            target_proof: Some(self.proof.clone()),
            now: 100,
        }
    }
    fn issue(&self, id: &str) -> String {
        self.store
            .grant_approver(&self.owner, id, &self.approver, 100, Some(140))
            .unwrap();
        self.store
            .request_review(&self.owner, &self.approver, id, |_| Ok(self.verified()))
            .unwrap()
    }
}

#[test]
fn role_is_not_a_request_and_declining_is_final() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let id = f.prepare("scope").id;
    f.store
        .grant_approver(&f.owner, &id, &f.approver, 100, Some(140))
        .unwrap();
    assert_eq!(f.store.next_review(&f.approver, None, 100).unwrap(), None);
    assert_eq!(
        f.store
            .request_review(&f.actor, &f.approver, &id, |_| unreachable!()),
        Err(Error::NotVisible)
    );
    let request = f
        .store
        .request_review(&f.owner, &f.approver, &id, |_| Ok(f.verified()))
        .unwrap();
    for bystander in [&f.owner, &f.actor] {
        assert_eq!(f.store.next_review(bystander, None, 100).unwrap(), None);
        assert_eq!(
            f.store.review(bystander, &id, None, |_| unreachable!()),
            Err(Error::NotVisible)
        );
        assert_eq!(
            f.store
                .resolve_review(bystander, &id, &request, true, |_| Ok(f.verified())),
            Err(Error::NotVisible)
        );
    }
    assert_eq!(
        f.store.next_review(&f.approver, None, 100).unwrap(),
        Some(id.clone())
    );
    assert_eq!(
        f.store.next_review(&f.approver, Some(&id), 100).unwrap(),
        None
    );
    let read = || {
        f.store
            .review(&f.approver, &id, Some(&request), |_| Ok(f.verified()))
            .unwrap()
    };
    let entry = read();
    assert_eq!(entry.outcome, ReviewOutcome::Pending);
    assert!(entry.applicable);
    assert_eq!(entry.artifact, f.artifact);
    assert_eq!(entry.until, 140);
    let encoded = serde_json::to_string(&entry).unwrap();
    for secret in [
        "admission",
        "private input",
        "private goal",
        "version-one",
        "authority",
    ] {
        assert!(!encoded.contains(secret));
    }
    f.store
        .resolve_review(&f.approver, &id, &request, false, |_| Ok(f.verified()))
        .unwrap();
    assert_eq!(read().outcome, ReviewOutcome::Declined);
    assert!(!read().applicable);
    assert_eq!(
        f.store
            .request_review(&f.owner, &f.approver, &id, |_| unreachable!()),
        Err(Error::Conflict)
    );
    assert_eq!(
        f.store
            .resolve_review(&f.approver, &id, &request, true, |_| Ok(f.verified())),
        Err(Error::Conflict)
    );
    let original = ApproveManifest {
        request: "legacy".into(),
        manifest: id.clone(),
        until: 120,
    };
    assert_eq!(
        f.store
            .approve_manifest(&f.approver, &f.context(Some(&f.approver)), &original),
        Err(Error::Conflict)
    );
    assert_eq!(
        f.store
            .lookup_approval(&f.approver, &request, &f.context(Some(&f.approver)))
            .unwrap(),
        None
    );
}

#[test]
fn stale_review_cannot_cross_auth_time_or_revision_changes() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let id = f.prepare("scope").id;
    let old = f.issue(&id);
    f.store
        .grant_approver(&f.owner, &id, &f.approver, 100, None)
        .unwrap();
    assert_eq!(f.store.next_review(&f.approver, None, 100).unwrap(), None);
    assert_eq!(
        f.store
            .review(&f.approver, &id, Some(&old), |_| unreachable!()),
        Err(Error::NotVisible)
    );
    let request = f.issue(&id);
    assert_ne!(old, request);
    assert_eq!(
        f.store
            .resolve_review(&f.approver, &id, &old, true, |_| Ok(f.verified())),
        Err(Error::Conflict)
    );
    assert_eq!(f.store.next_review(&f.approver, None, 140).unwrap(), None);
    for invalid in [
        ApprovalBinding {
            now: 140,
            ..f.verified()
        },
        ApprovalBinding {
            approver: None,
            ..f.verified()
        },
        ApprovalBinding {
            target_proof: None,
            ..f.verified()
        },
        ApprovalBinding {
            proof: None,
            ..f.verified()
        },
    ] {
        assert_eq!(
            f.store
                .resolve_review(&f.approver, &id, &request, true, |_| Ok(invalid)),
            Err(Error::NotVisible)
        );
    }
    let mut edited = definition();
    edited.goal = "revised".into();
    f.store
        .revise(&f.actor, &f.task, 1, "edit", &edited)
        .unwrap();
    assert!(
        !f.store
            .review(&f.approver, &id, None, |_| Ok(f.verified()))
            .unwrap()
            .applicable
    );
    assert!(
        f.store
            .resolve_review(&f.approver, &id, &request, true, |_| Ok(f.verified()))
            .is_err()
    );
    assert_eq!(
        f.store
            .lookup_approval(&f.approver, &request, &f.context(Some(&f.approver)))
            .unwrap(),
        None
    );
}

#[test]
fn concurrent_answers_have_one_durable_winner_and_a_read_only_receipt() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let id = f.prepare("scope").id;
    let request = f.issue(&id);
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        let calls = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    f.store
                        .resolve_review(&f.approver, &id, &request, true, |_| Ok(f.verified()))
                })
            })
            .collect::<Vec<_>>();
        let outcomes = calls
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(outcomes.iter().filter(|o| o.is_ok()).count(), 1);
        assert_eq!(
            outcomes
                .iter()
                .filter(|o| **o == Err(Error::Conflict))
                .count(),
            7
        );
    });
    let read = || {
        f.store
            .review(&f.approver, &id, Some(&request), |_| Ok(f.verified()))
            .unwrap()
    };
    let receipt = f
        .store
        .lookup_approval(&f.approver, &request, &f.context(Some(&f.approver)))
        .unwrap()
        .unwrap();
    assert!(receipt.applicable);
    assert_eq!(
        read().outcome,
        ReviewOutcome::Approved {
            decision: receipt.id.clone()
        }
    );
    assert_eq!(
        f.store
            .resolve_review(&f.approver, &id, &request, false, |_| Ok(f.verified())),
        Err(Error::Conflict)
    );
    f.store.revoke_approval(&f.owner, &receipt.id).unwrap();
    let revoked = read();
    assert!(!revoked.applicable);
    assert_eq!(
        revoked.outcome,
        ReviewOutcome::Approved {
            decision: receipt.id
        }
    );
}
