//! Private corruption fixtures exercise the real indexed APIs; no production injection.
use super::*;

fn redirected_indexes(mode: u8) {
    let root = tempfile::tempdir().unwrap();
    let store = Store::initialize(&root.path().join("store"), "home").unwrap();
    let owner = Principal {
        device: "home".into(),
        admission: "owner".into(),
    };
    let actor = Principal {
        device: "actor".into(),
        admission: "admission".into(),
    };
    let definition = Definition {
        goal: "goal".into(),
        criteria: vec!["evidence".into()],
        input: Some(Input {
            bytes: vec![],
            source: None,
        }),
        execution: Some(Execution {
            node: "home".into(),
            capability: "http-get".into(),
        }),
    };
    let task = store
        .submit(&actor, &store.identity().generation, "task", &definition)
        .unwrap()
        .progress
        .task;
    let proof = digest(b"private fixture");
    let run = store
        .begin_run(&actor, &task, 1, "build", "build", &proof)
        .unwrap()
        .run;
    store.claim_run(&actor, &task, &run.id, &proof).unwrap();
    let artifact = store
        .complete_run(
            &actor,
            &task,
            &run.id,
            &proof,
            &[Output {
                kind: ArtifactKind::TextReport,
                bytes: b"body".to_vec(),
            }],
        )
        .unwrap()
        .artifacts[0]
        .reference
        .clone();
    store.initialize_coordination(&owner).unwrap();
    let context = ApprovalContext {
        actor: &actor,
        approver: Some(&owner),
        body_authority: Some(&proof),
        target_authority: Some(&proof),
        now: 100,
    };
    let first = PrepareManifest {
        task,
        revision: 1,
        artifact,
        target: DelegatedTarget {
            node: "executor".into(),
            resource: "publisher".into(),
            generation: "generation".into(),
            capability: DelegatedCapability::FixturePublish,
        },
        request: "first".into(),
    };
    let a = store
        .prepare_manifest(&actor, &context, &first)
        .unwrap()
        .manifest;
    let other = PrepareManifest {
        request: "other".into(),
        ..first.clone()
    };
    let b = store
        .prepare_manifest(&actor, &context, &other)
        .unwrap()
        .manifest;
    let approve = ApproveManifest {
        manifest: a.id.clone(),
        request: "decision-a".into(),
        until: 150,
    };
    let da = store
        .approve_manifest(&owner, &context, &approve)
        .unwrap()
        .decision;
    let db = store
        .approve_manifest(
            &owner,
            &context,
            &ApproveManifest {
                request: "decision-b".into(),
                ..approve.clone()
            },
        )
        .unwrap()
        .decision;
    assert_ne!(da.id, db.id);
    assert!(matches!(
        store.approval_origin(&actor, &da.id),
        Err(Error::NotVisible)
    ));
    assert_eq!(
        store.approval_origin(&owner, &da.id).unwrap().manifest,
        a.id
    );

    if mode == 9 {
        let tx = store.db.begin_read().unwrap();
        let records = tx.open_table(ROWS).unwrap();
        let meta = tx.open_table(META).unwrap();
        let coord = tx.open_table(COORD).unwrap();
        let mut legacy = manifest_record(&coord, &a.id).unwrap();
        legacy.manifest.binding.target_authority = None;
        legacy.manifest.id =
            fingerprint(&("delegation-manifest-v1", &legacy.manifest.binding)).unwrap();
        legacy.manifest.validate().unwrap();
        assert!(matches!(
            Manifest::new(legacy.manifest.binding.clone()),
            Err(Error::Invalid)
        ));
        let context = ApprovalContext {
            target_authority: None,
            ..context
        };
        assert!(matches!(
            store.current_manifest(&records, &meta, &coord, &legacy, &context),
            Err(Error::NotVisible)
        ));
        return;
    }
    let manifest_key = format!("prepare:{}", fingerprint(&(&actor, "first")).unwrap());
    let decision_key = format!(
        "decision-request:{}",
        fingerprint(&(&owner, "decision-a")).unwrap()
    );
    store
        .grant_approver(&owner, &a.id, &actor, 100, Some(200))
        .unwrap();
    let tx = store.db.begin_write().unwrap();
    let mut saved = Vec::new();
    {
        let mut table = open_coord(&tx).unwrap();
        let entries = match mode {
            1 | 3 | 5 | 7 => vec![(&manifest_key, &b.id)],
            2 | 4 | 6 | 8 => vec![(&decision_key, &db.id)],
            _ => vec![(&manifest_key, &b.id), (&decision_key, &db.id)],
        };
        for (key, id) in entries {
            let keys = if mode == 5 || mode == 6 {
                vec![fence_key(key)]
            } else if mode == 7 || mode == 8 {
                vec![key.clone(), fence_key(key)]
            } else {
                vec![key.clone()]
            };
            for key in keys {
                let old = table.get(key.as_str()).unwrap().unwrap().value().to_vec();
                saved.push((key.clone(), old));
                if (3..=6).contains(&mode) {
                    table.remove(key.as_str()).unwrap();
                } else {
                    let mut index: Index = get(&table, &key).unwrap().unwrap();
                    index.id = id.clone();
                    let bytes = serde_json::to_vec(&index).unwrap();
                    table.insert(key.as_str(), bytes.as_slice()).unwrap();
                }
            }
        }
    }
    tx.commit().unwrap();
    if matches!(mode, 2 | 4 | 6 | 8) {
        assert!(store.manifest_current(&actor, &a.id, &context).unwrap());
    } else {
        assert!(matches!(
            store.manifest_current(&actor, &a.id, &context),
            Err(Error::Corrupt)
        ));
        assert!(matches!(
            store.manifest_origin(&owner, &a.id),
            Err(Error::Corrupt)
        ));
        assert!(matches!(
            store.prepare_manifest(&actor, &context, &first),
            Err(Error::Corrupt)
        ));
        assert!(matches!(
            store.lookup_manifest(&actor, "first", &context),
            Err(Error::Corrupt)
        ));
    }
    assert!(matches!(
        store.approval_origin(&owner, &da.id),
        Err(Error::Corrupt)
    ));
    assert!(matches!(
        store.approval_current(&actor, &da.id, &context),
        Err(Error::Corrupt)
    ));
    assert!(matches!(
        store.approve_manifest(&owner, &context, &approve),
        Err(Error::Corrupt)
    ));
    assert!(matches!(
        store.lookup_approval(&owner, "decision-a", &context),
        Err(Error::Corrupt)
    ));
    // Inconsistent authorization must not prevent a trusted owner from making
    // the original valid records inactive. Repairing an index cannot revive them.
    store.revoke_approval(&owner, &da.id).unwrap();
    store
        .grant_approver(&owner, &a.id, &actor, 100, None)
        .unwrap();
    store.revoke_manifest(&owner, &a.id).unwrap();
    let tx = store.db.begin_write().unwrap();
    {
        let mut table = open_coord(&tx).unwrap();
        for (key, bytes) in saved {
            table.insert(key.as_str(), bytes.as_slice()).unwrap();
        }
    }
    tx.commit().unwrap();
    assert!(!store.manifest_current(&actor, &a.id, &context).unwrap());
    assert!(
        !store
            .approval_current(&actor, &da.id, &context)
            .unwrap()
            .applicable
    );
    assert!(store.manifest_current(&actor, &b.id, &context).unwrap());
}
#[test]
fn redirected_manifest_index_cannot_authorize_by_id() {
    redirected_indexes(1)
}
#[test]
fn redirected_decision_index_cannot_authorize_by_id() {
    redirected_indexes(2)
}
#[test]
fn redirecting_both_indexes_cannot_authorize_by_id() {
    redirected_indexes(0)
}

#[test]
fn missing_manifest_index_cannot_create_a_new_intent() {
    redirected_indexes(3)
}
#[test]
fn missing_decision_index_cannot_create_a_new_decision() {
    redirected_indexes(4)
}
#[test]
fn missing_manifest_fence_is_corrupt() {
    redirected_indexes(5)
}
#[test]
fn missing_decision_fence_is_corrupt() {
    redirected_indexes(6)
}
#[test]
fn redirected_manifest_pair_still_must_point_back_to_record() {
    redirected_indexes(7)
}
#[test]
fn redirected_decision_pair_still_must_point_back_to_record() {
    redirected_indexes(8)
}

#[test]
fn legacy_target_absence_never_matches_an_absent_current_context() {
    redirected_indexes(9)
}
