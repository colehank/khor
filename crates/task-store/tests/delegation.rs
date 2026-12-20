//! Core transactions only. Network execution and external effects have separate tests.
use khor_task_store::{Output, ReceiptAccess, Store, durable::*};
#[path = "support/delegation.rs"]
mod fixture;
use fixture::*;
#[test]
fn separate_grants_bind_original_actor_and_one_claim_at_each_authority() {
    let f = Fixture::new();
    let manifest = f.manifest("manifest");
    let decision = f.approve(&manifest, "decision");
    assert!(decision.applicable);
    assert!(matches!(
        f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100),
        Err(Error::NotVisible)
    ));
    assert!(
        !f.c.delegated_executor_ready(&f.authority, &manifest, 100)
            .unwrap()
    );
    assert!(matches!(
        f.b.grant_dispatch(&f.a, &f.context(), &manifest.id, 160),
        Err(Error::NotVisible)
    ));
    f.b.grant_dispatch(&f.bowner, &f.context(), &manifest.id, 160)
        .unwrap();
    assert!(matches!(
        f.b.begin_dispatch(&f.bowner, &f.context(), &manifest.id, &decision.id),
        Err(Error::NotVisible)
    ));
    let accepted =
        f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
            .unwrap();
    assert!(accepted.applied);
    assert!(
        !f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
            .unwrap()
            .applied
    );
    let claims = std::thread::scope(|threads| {
        let handles: Vec<_> = (0..20)
            .map(|_| threads.spawn(|| f.b.claim_dispatch(&f.bowner, &f.context(), &manifest.id)))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(claims.iter().filter(|claim| claim.is_ok()).count(), 1);
    assert_eq!(
        claims.into_iter().find_map(Result::ok).unwrap().bytes,
        b"private artifact"
    );
    assert!(
        f.b.dispatch_permit(&f.bowner, &f.context(), &manifest.id)
            .unwrap()
    );
    assert!(matches!(
        f.c.grant_executor(&f.cowner, &f.a, &manifest, 100, 170),
        Err(Error::NotVisible)
    ));
    f.c.grant_executor(&f.cowner, &f.authority, &manifest, 100, 170)
        .unwrap();
    assert!(
        f.c.delegated_executor_ready(&f.authority, &manifest, 100)
            .unwrap()
    );
    assert!(
        f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
            .unwrap()
            .applied
    );
    assert!(
        !f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
            .unwrap()
            .applied
    );
    assert_eq!(
        f.c.delegated_effect_owner_origin(&f.cowner, &manifest)
            .unwrap()
            .manifest,
        manifest
    );
    assert!(matches!(
        f.c.delegated_effect_owner_origin(&f.authority, &manifest),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.c.delegated_effect_owner_origin(&f.a, &manifest),
        Err(Error::NotVisible)
    ));
    let claims = std::thread::scope(|threads| {
        let handles: Vec<_> = (0..20)
            .map(|_| {
                threads.spawn(|| {
                    f.c.claim_delegated_effect(
                        &f.cowner,
                        &f.authority,
                        &manifest,
                        &decision.id,
                        100,
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(claims.iter().filter(|claim| claim.is_ok()).count(), 1);
    let mut changed = manifest.binding.clone();
    changed.initiator = principal("another-a", "unrelated-admission");
    let unrelated = Manifest::new(changed).unwrap();
    assert!(matches!(
        f.c.begin_delegated_effect(&f.authority, &unrelated, &decision.id, 100),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.c.begin_delegated_effect(&f.a, &manifest, &decision.id, 100),
        Err(Error::NotVisible)
    ));
    f.b.revoke_manifest(&f.a, &manifest.id).unwrap();
    assert!(
        !f.b.dispatch_permit(&f.bowner, &f.context(), &manifest.id)
            .unwrap()
    );
    assert_eq!(
        f.b.settle_dispatch(&f.bowner, &manifest.id).unwrap().phase,
        DelegationPhase::NeedsReconciliation
    );
}
#[test]
fn unknown_blocks_another_operation_and_receipt_right_cannot_publish_or_export_body() {
    let f = Fixture::new();
    let (manifest, decision) = f.authorized();
    f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
        .unwrap();
    f.b.claim_dispatch(&f.bowner, &f.context(), &manifest.id)
        .unwrap();
    f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
        .unwrap();
    f.c.claim_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, 100)
        .unwrap();
    f.b.settle_dispatch(&f.bowner, &manifest.id).unwrap();
    assert!(
        !f.b.dispatch_permit(&f.bowner, &f.context(), &manifest.id)
            .unwrap()
    );
    assert!(
        f.b.dispatch_receipt_permit(&f.bowner, &f.context(), &manifest.id)
            .unwrap()
    );
    f.c.settle_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id)
        .unwrap();
    let another = f.manifest("another");
    f.b.grant_dispatch(&f.bowner, &f.context(), &another.id, 160)
        .unwrap();
    let another_decision = f.approve(&another, "another-decision");
    assert!(matches!(
        f.b.begin_dispatch(&f.a, &f.context(), &another.id, &another_decision.id),
        Err(Error::NotReady)
    ));
    f.c.revoke_executor(&f.cowner, &manifest.id).unwrap();
    assert!(matches!(
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 100),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.c.grant_executor(&f.cowner, &f.authority, &manifest, 100, 170),
        Err(Error::NotVisible)
    ));
    let receipt = f.receipt(&manifest, &decision);
    f.c.complete_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, &receipt)
        .unwrap();
    assert!(matches!(
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 100),
        Err(Error::NotVisible)
    ));
    f.c.grant_original_receipt(&f.cowner, &f.authority, &manifest, 100, 180)
        .unwrap();
    assert!(
        !f.c.delegated_executor_ready(&f.authority, &manifest, 100)
            .unwrap()
    );
    let observation =
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 100)
            .unwrap();
    assert!(matches!(
        observation.access,
        ReceiptAccess::OriginalOperation
    ));
    f.c.grant_original_receipt(&f.cowner, &f.authority, &manifest, 100, 180)
        .unwrap();
    assert_ne!(
        observation.authorization,
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 100)
            .unwrap()
            .authorization
    );
    assert!(matches!(
        f.c.claim_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, 100),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.c.begin_delegated_effect(&f.authority, &another, &another_decision.id, 100),
        Err(Error::NotVisible)
    ));
    assert!(
        !f.c.delegated_effect_permit(&f.cowner, &f.authority, &manifest, &decision.id, 100)
            .unwrap()
    );
    assert!(matches!(
        f.c.body(&f.cowner, &f.artifact, None, 100),
        Err(Error::WrongStore)
    ));
    let completed =
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 100)
            .unwrap()
            .origin
            .status;
    assert_eq!(completed.phase, DelegationPhase::Complete);
    assert!(
        !serde_json::to_string(&completed)
            .unwrap()
            .contains("private artifact")
    );
    assert!(matches!(
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 180),
        Err(Error::NotVisible)
    ));
    f.b.complete_dispatch(&f.bowner, &manifest.id, &receipt)
        .unwrap();
    assert!(
        f.b.begin_dispatch(&f.a, &f.context(), &another.id, &another_decision.id)
            .unwrap()
            .applied
    );
    assert!(
        !f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
            .unwrap()
            .applied
    );
    let mut conflict = receipt.clone();
    conflict.publication = digest(b"contradicting result");
    assert!(matches!(
        f.b.complete_dispatch(&f.bowner, &manifest.id, &conflict),
        Err(Error::Conflict)
    ));
    f.b.set_progress_access(&f.bowner, &f.task, false).unwrap();
    assert!(matches!(
        f.b.delegation_status(&f.a, &manifest.id),
        Err(Error::NotVisible)
    ));
}
#[test]
fn reopen_needs_explicit_original_receipt_permission_and_never_claims_again() {
    let f = Fixture::new();
    let (manifest, decision) = f.authorized();
    let receipt = f.receipt(&manifest, &decision);
    f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
        .unwrap();
    f.b.claim_dispatch(&f.bowner, &f.context(), &manifest.id)
        .unwrap();
    f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
        .unwrap();
    f.c.claim_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, 100)
        .unwrap();
    let context = ApprovalContext {
        actor: &f.a,
        approver: Some(&f.bowner),
        body_authority: Some(&f.proof),
        target_authority: Some(&f.target_proof),
        now: 101,
    };
    f.b.close().unwrap();
    f.c.close().unwrap();
    let b = Store::open(&f._root.path().join("b"), "b").unwrap();
    let c = Store::open(&f._root.path().join("c"), "c").unwrap();
    assert_eq!(
        b.delegation_status(&f.a, &manifest.id).unwrap().phase,
        DelegationPhase::NeedsReconciliation
    );
    assert!(
        !b.begin_dispatch(&f.a, &context, &manifest.id, &decision.id)
            .unwrap()
            .applied
    );
    assert!(b.claim_dispatch(&f.bowner, &context, &manifest.id).is_err());
    assert!(
        !b.dispatch_permit(&f.bowner, &context, &manifest.id)
            .unwrap()
    );
    assert!(
        !b.dispatch_receipt_permit(&f.bowner, &context, &manifest.id)
            .unwrap()
    );
    assert!(matches!(
        c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 101),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 101),
        Err(Error::NotVisible)
    ));
    c.grant_original_receipt(&f.cowner, &f.authority, &manifest, 101, 180)
        .unwrap();
    assert!(matches!(
        c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 101)
            .unwrap()
            .access,
        ReceiptAccess::OriginalOperation
    ));
    assert!(
        c.claim_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, 101)
            .is_err()
    );
    c.complete_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, &receipt)
        .unwrap();
    b.complete_dispatch(&f.bowner, &manifest.id, &receipt)
        .unwrap();
    assert_eq!(
        b.delegation_status(&f.a, &manifest.id).unwrap().receipt,
        Some(receipt)
    );
    assert!(
        !b.approval_current(&f.bowner, &decision.id, &context)
            .unwrap()
            .applicable
    );
    let replaced = principal("b", "new-pairing-b-at-c");
    assert!(matches!(
        c.grant_original_receipt(&f.cowner, &replaced, &manifest, 101, 180),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        c.delegated_effect_observation(&replaced, &manifest, &decision.id, 101),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        c.grant_executor(&f.cowner, &f.authority, &manifest, 101, 180),
        Err(Error::NotVisible)
    ));
}

#[test]
fn pending_is_not_a_legal_completion_and_settled_pending_never_accepts_a_receipt() {
    let f = Fixture::new();
    let (manifest, decision) = f.authorized();
    let receipt = f.receipt(&manifest, &decision);
    f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
        .unwrap();
    f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
        .unwrap();
    assert!(matches!(
        f.b.complete_dispatch(&f.bowner, &manifest.id, &receipt),
        Err(Error::NotReady)
    ));
    assert!(matches!(
        f.c.complete_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, &receipt),
        Err(Error::NotReady)
    ));
    assert_eq!(
        f.b.settle_dispatch(&f.bowner, &manifest.id).unwrap().phase,
        DelegationPhase::Denied
    );
    assert_eq!(
        f.c.settle_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id)
            .unwrap()
            .phase,
        DelegationPhase::Denied
    );
    assert!(matches!(
        f.b.complete_dispatch(&f.bowner, &manifest.id, &receipt),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        f.c.complete_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, &receipt),
        Err(Error::Conflict)
    ));
    f.c.grant_original_receipt(&f.cowner, &f.authority, &manifest, 100, 180)
        .unwrap();
    let observed =
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 100)
            .unwrap();
    assert_eq!(observed.origin.status.phase, DelegationPhase::Denied);
    assert!(observed.origin.status.receipt.is_none());
}
fn filler(extra: usize) -> Definition {
    let count = if extra <= 4096 {
        0
    } else {
        extra.div_ceil(2).min(MAX_INPUT)
    };
    let payload = if count == 0 { 0 } else { 2 * count - 1 };
    Definition {
        goal: "g".repeat(extra - payload),
        input: Some(Input {
            bytes: vec![0; count],
            source: None,
        }),
        ..Default::default()
    }
}
fn fill(store: &Store, actor: &Principal, owner: &Principal) -> TaskRef {
    let before = store.usage(owner).unwrap().logical_bytes;
    let blank = store
        .submit(
            actor,
            &store.identity().generation,
            "fill-00000000",
            &filler(0),
        )
        .unwrap()
        .progress
        .task;
    let base = store.usage(owner).unwrap().logical_bytes - before;
    let maximum = base + (MAX_INPUT * 2 - 1 + 4096) as u64;
    let mut sequence = 0;
    loop {
        let usage = store.usage(owner).unwrap();
        let remaining = usage.capacity - usage.reserved_bytes - usage.logical_bytes;
        if remaining == 0 {
            break;
        }
        let cost = if remaining > maximum + base {
            maximum
        } else if remaining > maximum {
            remaining - base
        } else {
            remaining
        };
        assert!(cost >= base);
        sequence += 1;
        store
            .submit(
                actor,
                &store.identity().generation,
                &format!("fill-{sequence:08}"),
                &filler((cost - base) as usize),
            )
            .unwrap();
    }
    let full = store.usage(owner).unwrap();
    assert_eq!(full.logical_bytes + full.reserved_bytes, full.capacity);
    blank
}
#[test]
fn full_both_authorities_preserves_claim_unknown_completion_and_receipt_only_control() {
    let f = Fixture::new();
    let (manifest, decision) = f.authorized();
    let receipt = f.receipt(&manifest, &decision);
    f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
        .unwrap();
    f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
        .unwrap();
    let (other_b, other_c) = std::thread::scope(|threads| {
        let b = threads.spawn(|| fill(&f.b, &f.a, &f.bowner));
        let c = threads.spawn(|| fill(&f.c, &f.cowner, &f.cowner));
        (b.join().unwrap(), c.join().unwrap())
    });
    f.b.set_progress_access(&f.bowner, &other_b, false).unwrap();
    f.c.set_progress_access(&f.cowner, &other_c, false).unwrap();
    f.b.claim_dispatch(&f.bowner, &f.context(), &manifest.id)
        .unwrap();
    f.c.claim_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, 100)
        .unwrap();
    f.b.settle_dispatch(&f.bowner, &manifest.id).unwrap();
    f.c.settle_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id)
        .unwrap();
    let full = f.c.usage(&f.cowner).unwrap();
    assert_eq!(full.logical_bytes + full.reserved_bytes, full.capacity + 1);
    f.c.revoke_executor(&f.cowner, &manifest.id).unwrap();
    f.c.grant_original_receipt(&f.cowner, &f.authority, &manifest, 101, 180)
        .unwrap();
    let controlled = f.c.usage(&f.cowner).unwrap();
    assert_eq!(controlled.logical_bytes, full.logical_bytes);
    assert_eq!(controlled.reserved_bytes, full.reserved_bytes);
    assert!(matches!(
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 101)
            .unwrap()
            .access,
        ReceiptAccess::OriginalOperation
    ));
    assert!(
        !f.c.delegated_effect_permit(&f.cowner, &f.authority, &manifest, &decision.id, 101)
            .unwrap()
    );
    f.c.complete_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id, &receipt)
        .unwrap();
    f.b.complete_dispatch(&f.bowner, &manifest.id, &receipt)
        .unwrap();
    assert_eq!(f.c.usage(&f.cowner).unwrap().reserved_bytes, 0);
    assert_eq!(f.b.usage(&f.bowner).unwrap().reserved_bytes, 0);
    assert_eq!(
        f.b.delegation_status(&f.a, &manifest.id).unwrap().phase,
        DelegationPhase::Complete
    );
    f.c.revoke_executor(&f.cowner, &manifest.id).unwrap();
    assert!(matches!(
        f.c.delegated_effect_observation(&f.authority, &manifest, &decision.id, 101),
        Err(Error::NotVisible)
    ));
}

fn coordination_snapshot(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    use redb::{ReadableDatabase, ReadableTable};
    let db = redb::Database::open(path.join("tasks.redb")).unwrap();
    let tx = db.begin_read().unwrap();
    let table = tx
        .open_table(redb::TableDefinition::<&str, &[u8]>::new(
            "task_coordination_v1",
        ))
        .unwrap();
    table
        .iter()
        .unwrap()
        .map(|item| {
            let (key, value) = item.unwrap();
            (key.value().into(), value.value().to_vec())
        })
        .collect()
}
#[test]
#[ignore = "requires the frozen P5.1 library with its native writer fixture"]
fn old_writer_preserves_operation_fences_and_reserved_completion_space() {
    let f = Fixture::new();
    let (manifest, decision) = f.authorized();
    f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
        .unwrap();
    f.b.claim_dispatch(&f.bowner, &f.context(), &manifest.id)
        .unwrap();
    let reserved = f.b.usage(&f.bowner).unwrap().reserved_bytes;
    assert!(reserved > 0);
    let path = f._root.path().join("b");
    let file = f._root.path().join("old-writer-task.json");
    std::fs::write(&file, serde_json::to_vec(&f.task).unwrap()).unwrap();
    f.b.close().unwrap();
    let before = coordination_snapshot(&path);
    let output = std::process::Command::new(
        std::env::var_os("KHOR_OLD_TASK_STORE_DRIVER").expect("build old driver"),
    )
    .arg(&path)
    .arg("b")
    .arg(&file)
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(before, coordination_snapshot(&path));
    let b = Store::open(&path, "b").unwrap();
    let context = ApprovalContext {
        actor: &f.a,
        approver: Some(&f.bowner),
        body_authority: Some(&f.proof),
        target_authority: Some(&f.target_proof),
        now: 101,
    };
    assert_eq!(b.usage(&f.bowner).unwrap().reserved_bytes, reserved);
    assert_eq!(
        b.delegation_status(&f.a, &manifest.id).unwrap().phase,
        DelegationPhase::NeedsReconciliation
    );
    assert!(
        !b.dispatch_permit(&f.bowner, &context, &manifest.id)
            .unwrap()
    );
    assert!(b.claim_dispatch(&f.bowner, &context, &manifest.id).is_err());
    assert!(
        !b.begin_dispatch(&f.a, &context, &manifest.id, &decision.id)
            .unwrap()
            .applied
    );
}

#[test]
fn only_correlated_claimed_executor_denial_can_close_an_unknown_dispatch() {
    let f = Fixture::new();
    let (manifest, decision) = f.authorized();
    f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
        .unwrap();
    f.b.claim_dispatch(&f.bowner, &f.context(), &manifest.id)
        .unwrap();
    f.b.settle_dispatch(&f.bowner, &manifest.id).unwrap();
    f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
        .unwrap();
    let denied =
        f.c.settle_delegated_effect(&f.cowner, &f.authority, &manifest, &decision.id)
            .unwrap();
    let mut wrong = denied.clone();
    wrong.decision = digest(b"another decision");
    assert!(matches!(
        f.b.record_executor_denial(&f.bowner, &manifest.id, &wrong),
        Err(Error::Conflict)
    ));
    assert_eq!(
        f.b.delegation_status(&f.a, &manifest.id).unwrap().phase,
        DelegationPhase::NeedsReconciliation
    );
    assert_eq!(
        f.b.record_executor_denial(&f.bowner, &manifest.id, &denied)
            .unwrap()
            .phase,
        DelegationPhase::Denied
    );
    assert_eq!(f.b.usage(&f.bowner).unwrap().reserved_bytes, 0);
    assert!(
        !f.b.begin_dispatch(&f.a, &f.context(), &manifest.id, &decision.id)
            .unwrap()
            .applied
    );
    assert!(
        !f.c.begin_delegated_effect(&f.authority, &manifest, &decision.id, 100)
            .unwrap()
            .applied
    );
    assert_eq!(
        f.c.delegated_effect_owner_origin(&f.cowner, &manifest)
            .unwrap()
            .manifest,
        manifest
    );
    assert!(matches!(
        f.c.delegated_effect_owner_origin(&f.authority, &manifest),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.c.delegated_effect_owner_origin(&f.a, &manifest),
        Err(Error::NotVisible)
    ));
}

#[test]
fn upload_admission_is_exact_and_checked_in_the_acceptance_transaction() {
    let f = Fixture::new();
    let (manifest, decision) = f.authorized();
    let admission =
        f.c.delegated_executor_admission(&f.authority, &manifest, 100)
            .unwrap();
    assert!(matches!(
        f.c.begin_delegated_effect_admitted(
            &f.authority,
            &manifest,
            &decision.id,
            100,
            Some(&"0".repeat(64))
        ),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.c.delegated_effect_owner_origin(&f.cowner, &manifest),
        Err(Error::NotReady)
    ));
    assert!(
        f.c.begin_delegated_effect_admitted(
            &f.authority,
            &manifest,
            &decision.id,
            100,
            Some(&admission)
        )
        .unwrap()
        .applied
    );
    assert!(
        !f.c.begin_delegated_effect_admitted(
            &f.authority,
            &manifest,
            &decision.id,
            100,
            Some(&admission)
        )
        .unwrap()
        .applied
    );
    f.c.revoke_executor(&f.cowner, &manifest.id).unwrap();
    assert!(matches!(
        f.c.begin_delegated_effect_admitted(
            &f.authority,
            &manifest,
            &decision.id,
            100,
            Some(&admission)
        ),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.c.delegated_executor_admission(&f.authority, &manifest, 100),
        Err(Error::NotVisible)
    ));
    let repaired = principal("b", "new-admission-at-c");
    assert!(matches!(
        f.c.delegated_executor_admission(&repaired, &manifest, 100),
        Err(Error::NotVisible)
    ));
    assert!(
        f.c.grant_executor(&f.cowner, &repaired, &manifest, 100, 170)
            .is_err()
    );
}
