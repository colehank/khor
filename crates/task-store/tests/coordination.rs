//! Transaction and authorization tests only; real delegation is a separate Host slice.
use khor_task_store::{Output, Store, durable::*};

struct Fixture {
    _root: tempfile::TempDir,
    path: std::path::PathBuf,
    store: Store,
    owner: Principal,
    actor: Principal,
    approver: Principal,
    task: TaskRef,
    artifact: ArtifactRef,
    proof: String,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("store");
        let store = Store::initialize(&path, "home").unwrap();
        let owner = Principal {
            device: "home".into(),
            admission: "owner".into(),
        };
        let actor = Principal {
            device: "initiator".into(),
            admission: "original-admission".into(),
        };
        let approver = Principal {
            device: "approver".into(),
            admission: "approver-admission".into(),
        };
        let definition = definition();
        let proof = digest(b"trusted original authority");
        let task = store
            .submit(&actor, &store.identity().generation, "task", &definition)
            .unwrap()
            .progress
            .task;
        let artifact = complete(&store, &actor, &task, "build-one", b"version-one", &proof);
        Self {
            _root: root,
            path,
            store,
            owner,
            actor,
            approver,
            task,
            artifact,
            proof,
        }
    }
    fn context<'a>(&'a self, approver: Option<&'a Principal>) -> ApprovalContext<'a> {
        ApprovalContext {
            actor: &self.actor,
            approver,
            body_authority: Some(&self.proof),
            target_authority: Some(&self.proof),
            now: 100,
        }
    }
    fn request(&self, id: &str) -> PrepareManifest {
        PrepareManifest {
            task: self.task.clone(),
            revision: 1,
            artifact: self.artifact.clone(),
            target: DelegatedTarget {
                node: "execution-c".into(),
                resource: "publisher".into(),
                generation: "generation-one".into(),
                capability: DelegatedCapability::FixturePublish,
            },
            request: id.into(),
        }
    }
    fn prepare(&self, id: &str) -> Manifest {
        self.store
            .prepare_manifest(&self.actor, &self.context(None), &self.request(id))
            .unwrap()
            .manifest
    }
}
fn definition() -> Definition {
    Definition {
        goal: "private goal".into(),
        criteria: vec!["actual artifact".into()],
        input: Some(Input {
            bytes: b"private input".to_vec(),
            source: None,
        }),
        execution: Some(Execution {
            node: "home".into(),
            capability: "http-get".into(),
        }),
    }
}
fn complete(
    store: &Store,
    actor: &Principal,
    task: &TaskRef,
    request: &str,
    body: &[u8],
    proof: &str,
) -> ArtifactRef {
    let run = store
        .begin_run(actor, task, 1, request, request, proof)
        .unwrap()
        .run;
    store.claim_run(actor, task, &run.id, proof).unwrap();
    store
        .complete_run(
            actor,
            task,
            &run.id,
            proof,
            &[Output {
                kind: ArtifactKind::TextReport,
                bytes: body.to_vec(),
            }],
        )
        .unwrap()
        .artifacts[0]
        .reference
        .clone()
}
#[test]
fn explicit_activation_separate_approver_rights_and_original_request_queries() {
    let f = Fixture::new();
    let ctx = f.context(Some(&f.approver));
    assert!(matches!(
        f.store
            .prepare_manifest(&f.actor, &ctx, &f.request("scope")),
        Err(Error::Unsupported)
    ));
    assert!(matches!(
        f.store.initialize_coordination(&f.actor),
        Err(Error::NotVisible)
    ));
    assert!(f.store.initialize_coordination(&f.owner).unwrap());
    assert!(!f.store.initialize_coordination(&f.owner).unwrap());
    let first = f
        .store
        .prepare_manifest(&f.actor, &ctx, &f.request("scope"))
        .unwrap();
    assert!(first.applied);
    let manifest = first.manifest;
    assert_eq!(manifest.binding.content_digest, digest(b"version-one"));
    assert!(
        !f.store
            .prepare_manifest(&f.actor, &ctx, &f.request("scope"))
            .unwrap()
            .applied
    );
    let decision = ApproveManifest {
        manifest: manifest.id.clone(),
        request: "decision".into(),
        until: 150,
    };
    // Owning or viewing the Task never grants approval.
    let actor_ctx = f.context(Some(&f.actor));
    assert!(matches!(
        f.store.approve_manifest(&f.actor, &actor_ctx, &decision),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.store.approve_manifest(&f.approver, &ctx, &decision),
        Err(Error::NotVisible)
    ));
    f.store
        .grant_approver(&f.owner, &manifest.id, &f.approver, 100, Some(200))
        .unwrap();
    let accepted = f
        .store
        .approve_manifest(&f.approver, &ctx, &decision)
        .unwrap();
    assert!(accepted.applied && accepted.decision.applicable);
    // Approval alone does not grant progress or artifact body access. The
    // owner must explicitly enable progress visibility for this paired viewer.
    assert!(matches!(
        f.store.inspect(&f.approver, &f.task),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        f.store.body(&f.approver, &f.artifact, None, 100),
        Err(Error::NotVisible)
    ));
    assert!(
        !f.store
            .approve_manifest(&f.approver, &ctx, &decision)
            .unwrap()
            .applied
    );
    assert_eq!(
        f.store
            .lookup_approval(&f.approver, "decision", &ctx)
            .unwrap(),
        Some(accepted.decision.clone())
    );
    let mut changed = decision.clone();
    changed.until = 151;
    assert!(matches!(
        f.store.approve_manifest(&f.approver, &ctx, &changed),
        Err(Error::Conflict)
    ));
    let mut expired = f.context(Some(&f.approver));
    expired.now = 150;
    assert!(
        !f.store
            .approval_current(&f.actor, &accepted.decision.id, &expired)
            .unwrap()
            .applicable
    );
    assert_eq!(
        f.store
            .lookup_manifest(&f.actor, "scope", &expired)
            .unwrap()
            .unwrap()
            .manifest,
        manifest
    );
    assert!(
        !f.store
            .lookup_approval(&f.approver, "decision", &expired)
            .unwrap()
            .unwrap()
            .applicable
    );
    assert!(
        f.store
            .lookup_manifest(&f.actor, "not-observed", &ctx)
            .unwrap()
            .is_none()
    );
    assert!(
        f.store
            .lookup_approval(&f.approver, "not-observed", &ctx)
            .unwrap()
            .is_none()
    );
}
#[test]
fn revoke_and_same_subject_regrant_never_revive_an_old_approval() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let manifest = f.prepare("scope");
    let ctx = f.context(Some(&f.approver));
    f.store
        .grant_approver(&f.owner, &manifest.id, &f.approver, 100, Some(200))
        .unwrap();
    let request = ApproveManifest {
        manifest: manifest.id.clone(),
        request: "decision".into(),
        until: 150,
    };
    let decision = f
        .store
        .approve_manifest(&f.approver, &ctx, &request)
        .unwrap()
        .decision;
    f.store
        .grant_approver(&f.owner, &manifest.id, &f.approver, 100, None)
        .unwrap();
    assert!(
        !f.store
            .approval_current(&f.actor, &decision.id, &ctx)
            .unwrap()
            .applicable
    );
    f.store
        .grant_approver(&f.owner, &manifest.id, &f.approver, 100, Some(200))
        .unwrap();
    assert!(
        !f.store
            .approval_current(&f.actor, &decision.id, &ctx)
            .unwrap()
            .applicable
    );
    let original = f
        .store
        .approve_manifest(&f.approver, &ctx, &request)
        .unwrap();
    assert!(!original.applied && !original.decision.applicable);
    let fresh = ApproveManifest {
        request: "fresh-decision".into(),
        ..request
    };
    let approved = f
        .store
        .approve_manifest(&f.approver, &ctx, &fresh)
        .unwrap()
        .decision;
    assert!(approved.applicable);
    f.store
        .set_progress_access(&f.owner, &f.task, false)
        .unwrap();
    assert!(
        !f.store
            .approval_current(&f.owner, &approved.id, &ctx)
            .unwrap()
            .applicable
    );
    // Progress revocation does not silently revoke independent Artifact body access.
    assert!(
        f.store
            .body(&f.actor, &f.artifact, Some(&f.proof), 100)
            .is_ok()
    );
    f.store
        .set_progress_access(&f.owner, &f.task, true)
        .unwrap();
    assert!(
        !f.store
            .approval_current(&f.actor, &approved.id, &ctx)
            .unwrap()
            .applicable
    );
    assert!(matches!(
        f.store
            .prepare_manifest(&f.actor, &ctx, &f.request("scope")),
        Err(Error::NotVisible)
    ));
    let current = f.prepare("after-view-regrant");
    assert_ne!(current.id, manifest.id);
    assert_ne!(current.binding.operation, manifest.binding.operation);
    assert!(matches!(
        f.store.approve_manifest(
            &f.approver,
            &ctx,
            &ApproveManifest {
                manifest: current.id,
                request: "new-scope".into(),
                until: 150
            }
        ),
        Err(Error::NotVisible)
    ));
}
#[test]
fn body_scope_regrant_artifact_replacement_and_pairing_bindings_are_current() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    f.store
        .set_body_access(&f.owner, &f.artifact, false)
        .unwrap();
    f.store
        .grant_body(&f.owner, &f.actor, &f.artifact, 100, Some(200))
        .unwrap();
    let manifest = f.prepare("body-scope");
    let ctx = f.context(Some(&f.owner));
    let approved = f
        .store
        .approve_manifest(
            &f.owner,
            &ctx,
            &ApproveManifest {
                manifest: manifest.id.clone(),
                request: "owner-approval".into(),
                until: 150,
            },
        )
        .unwrap()
        .decision;
    f.store
        .grant_body(&f.owner, &f.actor, &f.artifact, 100, None)
        .unwrap();
    assert!(
        !f.store
            .approval_current(&f.actor, &approved.id, &ctx)
            .unwrap()
            .applicable
    );
    f.store
        .grant_body(&f.owner, &f.actor, &f.artifact, 100, Some(200))
        .unwrap();
    // Exactly the old expiry in the same second still cannot resurrect approval.
    assert!(f.store.body(&f.actor, &f.artifact, None, 100).is_ok());
    assert!(
        !f.store
            .approval_current(&f.actor, &approved.id, &ctx)
            .unwrap()
            .applicable
    );
    let current = f.prepare("new-body-scope");
    assert!(
        f.store
            .manifest_current(&f.actor, &current.id, &ctx)
            .unwrap()
    );
    let current_approved = f
        .store
        .approve_manifest(
            &f.owner,
            &ctx,
            &ApproveManifest {
                manifest: current.id.clone(),
                request: "current-body-approval".into(),
                until: 150,
            },
        )
        .unwrap()
        .decision;
    assert!(current_approved.applicable);
    let repaired = Principal {
        admission: "new-admission".into(),
        ..f.actor.clone()
    };
    let replaced = ApprovalContext {
        actor: &repaired,
        approver: Some(&f.owner),
        body_authority: Some(&f.proof),
        target_authority: Some(&f.proof),
        now: 100,
    };
    assert!(
        !f.store
            .manifest_current(&f.owner, &current.id, &replaced)
            .unwrap()
    );
    assert!(matches!(
        f.store.manifest_current(&repaired, &current.id, &replaced),
        Err(Error::NotVisible)
    ));
    let next = complete(
        &f.store,
        &f.actor,
        &f.task,
        "build-two",
        b"version-two",
        &f.proof,
    );
    assert!(
        !f.store
            .manifest_current(&f.actor, &current.id, &ctx)
            .unwrap()
    );
    assert!(
        !f.store
            .approval_current(&f.actor, &current_approved.id, &ctx)
            .unwrap()
            .applicable
    );
    let mut new_request = f.request("artifact-two");
    new_request.artifact = next;
    let new_manifest = f
        .store
        .prepare_manifest(&f.actor, &ctx, &new_request)
        .unwrap()
        .manifest;
    assert_ne!(
        new_manifest.binding.artifact.version,
        current.binding.artifact.version
    );
    let mut edited = definition();
    edited.goal = "new criterion needs new approval".into();
    f.store
        .revise(&f.actor, &f.task, 1, "edit", &edited)
        .unwrap();
    assert!(
        !f.store
            .manifest_current(&f.actor, &new_manifest.id, &ctx)
            .unwrap()
    );
}
#[test]
fn target_admission_loss_and_replacement_invalidate_original_scope() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let manifest = f.prepare("target-scope");
    let mut context = f.context(Some(&f.owner));
    let request = ApproveManifest {
        manifest: manifest.id.clone(),
        request: "target-approval".into(),
        until: 150,
    };
    let decision = f
        .store
        .approve_manifest(&f.owner, &context, &request)
        .unwrap()
        .decision;
    assert!(decision.applicable);
    let replaced = durable_target_proof();
    for target in [None, Some(replaced.as_str())] {
        context.target_authority = target;
        assert!(
            !f.store
                .manifest_current(&f.actor, &manifest.id, &context)
                .unwrap()
        );
        assert!(
            !f.store
                .approval_current(&f.owner, &decision.id, &context)
                .unwrap()
                .applicable
        );
        assert!(
            !f.store
                .lookup_manifest(&f.actor, "target-scope", &context)
                .unwrap()
                .unwrap()
                .applicable
        );
        assert!(
            !f.store
                .lookup_approval(&f.owner, "target-approval", &context)
                .unwrap()
                .unwrap()
                .applicable
        );
        assert!(matches!(
            f.store
                .prepare_manifest(&f.actor, &context, &f.request("target-scope")),
            Err(Error::NotVisible)
        ));
        assert!(matches!(
            f.store.approve_manifest(&f.owner, &context, &request),
            Err(Error::NotVisible)
        ));
    }
    let fresh = f
        .store
        .prepare_manifest(&f.actor, &context, &f.request("new-target-scope"))
        .unwrap()
        .manifest;
    assert_eq!(
        fresh.binding.target_authority.as_deref(),
        Some(replaced.as_str())
    );
    assert_ne!(fresh.id, manifest.id);
    let approved = f
        .store
        .approve_manifest(
            &f.owner,
            &context,
            &ApproveManifest {
                manifest: fresh.id,
                request: "new-target-approval".into(),
                until: 150,
            },
        )
        .unwrap();
    assert!(approved.decision.applicable);
}
fn durable_target_proof() -> String {
    digest(b"a different authenticated target admission")
}
#[test]
fn changing_input_invalidates_a_previously_applicable_approval() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let manifest = f.prepare("input-scope");
    let context = f.context(Some(&f.owner));
    let decision = f
        .store
        .approve_manifest(
            &f.owner,
            &context,
            &ApproveManifest {
                manifest: manifest.id,
                request: "input-approval".into(),
                until: 150,
            },
        )
        .unwrap()
        .decision;
    assert!(decision.applicable);
    let mut edited = definition();
    edited.input.as_mut().unwrap().bytes = b"changed immutable input".to_vec();
    f.store
        .revise(&f.actor, &f.task, 1, "changed-input", &edited)
        .unwrap();
    assert!(
        !f.store
            .approval_current(&f.actor, &decision.id, &context)
            .unwrap()
            .applicable
    );
}
#[test]
fn concurrent_approval_and_different_targets_do_not_share_decisions() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let manifest = f.prepare("scope");
    let ctx = f.context(Some(&f.owner));
    let request = ApproveManifest {
        manifest: manifest.id.clone(),
        request: "approve".into(),
        until: 150,
    };
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..20)
            .map(|_| scope.spawn(|| f.store.approve_manifest(&f.owner, &ctx, &request).unwrap()))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|r| r.applied).count(), 1);
    assert!(results.iter().all(|r| r.decision == results[0].decision));
    for field in 0..3 {
        let mut changed = f.request("scope");
        match field {
            0 => changed.target.node = "different-node".into(),
            1 => changed.target.resource = "different-resource".into(),
            _ => changed.target.generation = "different-generation".into(),
        }
        assert!(matches!(
            f.store.prepare_manifest(&f.actor, &ctx, &changed),
            Err(Error::Conflict)
        ));
        changed.request = format!("different-scope-{field}");
        let new = f
            .store
            .prepare_manifest(&f.actor, &ctx, &changed)
            .unwrap()
            .manifest;
        assert_ne!(new.id, manifest.id);
        assert!(matches!(
            f.store.approve_manifest(
                &f.owner,
                &ctx,
                &ApproveManifest {
                    manifest: new.id,
                    request: "approve".into(),
                    until: 150
                }
            ),
            Err(Error::Conflict)
        ));
    }
}
#[test]
fn reopening_preserves_the_original_intent_but_expires_its_execution_permission() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let manifest = f.prepare("scope");
    let ctx = f.context(Some(&f.owner));
    let decision = f
        .store
        .approve_manifest(
            &f.owner,
            &ctx,
            &ApproveManifest {
                manifest: manifest.id.clone(),
                request: "approval".into(),
                until: 150,
            },
        )
        .unwrap()
        .decision;
    let Fixture {
        _root,
        path,
        store,
        owner,
        actor,
        approver: _,
        task: _,
        artifact: _,
        proof,
    } = f;
    store.close().unwrap();
    let store = Store::open(&path, "home").unwrap();
    let context = ApprovalContext {
        actor: &actor,
        approver: Some(&owner),
        body_authority: Some(&proof),
        target_authority: Some(&proof),
        now: 100,
    };
    let original = store
        .lookup_manifest(&actor, "scope", &context)
        .unwrap()
        .unwrap();
    assert_eq!(original.manifest, manifest);
    assert!(!original.applicable);
    assert!(
        !store
            .approval_current(&actor, &decision.id, &context)
            .unwrap()
            .applicable
    );
    assert!(!store.initialize_coordination(&owner).unwrap());
}

fn extension_snapshot(path: &std::path::Path) -> (Vec<(String, Vec<u8>)>, Vec<u8>) {
    use redb::{ReadableDatabase, ReadableTable};
    let database = redb::Database::open(path.join("tasks.redb")).unwrap();
    let tx = database.begin_read().unwrap();
    let rows = tx
        .open_table(redb::TableDefinition::<&str, &[u8]>::new(
            "task_coordination_v1",
        ))
        .unwrap();
    let snapshot = rows
        .iter()
        .unwrap()
        .map(|r| {
            let (key, value) = r.unwrap();
            (key.value().to_owned(), value.value().to_vec())
        })
        .collect();
    let meta = tx
        .open_table(redb::TableDefinition::<&str, &[u8]>::new("task_meta_v1"))
        .unwrap();
    let header = meta
        .get("coordination-v1")
        .unwrap()
        .unwrap()
        .value()
        .to_vec();
    (snapshot, header)
}

#[test]
#[ignore = "requires KHOR_OLD_TASK_STORE_DRIVER built against the frozen P5.1 source"]
fn p51_reader_preserves_extension_bytes_and_cannot_revive_old_approvals() {
    let driver = std::env::var_os("KHOR_OLD_TASK_STORE_DRIVER")
        .expect("provide the unmodified old library fixture");
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let manifest = f.prepare("scope");
    let decision = f
        .store
        .approve_manifest(
            &f.owner,
            &f.context(Some(&f.owner)),
            &ApproveManifest {
                manifest: manifest.id.clone(),
                request: "approval".into(),
                until: 150,
            },
        )
        .unwrap()
        .decision;
    let Fixture {
        _root,
        path,
        store,
        owner,
        actor,
        approver: _,
        task,
        artifact,
        proof,
    } = f;
    let usage = store.usage(&owner).unwrap();
    store.close().unwrap();
    let before = extension_snapshot(&path);
    let output = std::process::Command::new(driver)
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "old library fixture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(before, extension_snapshot(&path));
    let store = Store::open(&path, "home").unwrap();
    let context = ApprovalContext {
        actor: &actor,
        approver: Some(&owner),
        body_authority: Some(&proof),
        target_authority: Some(&proof),
        now: 100,
    };
    assert_eq!(store.identity().version, 2);
    assert_eq!(store.usage(&owner).unwrap().tasks, usage.tasks + 1);
    assert_eq!(store.lookup(&actor, "task").unwrap().unwrap().task, task);
    assert_eq!(
        store.body(&actor, &artifact, Some(&proof), 100).unwrap(),
        b"version-one"
    );
    let original = store
        .lookup_manifest(&actor, "scope", &context)
        .unwrap()
        .unwrap();
    assert_eq!(original.manifest, manifest);
    assert!(!original.applicable);
    assert!(
        !store
            .approval_current(&actor, &decision.id, &context)
            .unwrap()
            .applicable
    );
}

#[test]
fn missing_extension_table_is_not_silently_recreated() {
    use redb::ReadableDatabase;
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    let _ = f.prepare("scope");
    let Fixture {
        _root,
        path,
        store,
        owner,
        actor,
        approver: _,
        task: _,
        artifact: _,
        proof: _,
    } = f;
    store.close().unwrap();
    {
        let db = redb::Database::open(path.join("tasks.redb")).unwrap();
        let tx = db.begin_write().unwrap();
        assert!(
            tx.delete_table(redb::TableDefinition::<&str, &[u8]>::new(
                "task_coordination_v1"
            ))
            .unwrap()
        );
        tx.commit().unwrap();
    }
    let store = Store::open(&path, "home").unwrap();
    assert!(matches!(
        store.initialize_coordination(&owner),
        Err(Error::Corrupt)
    ));
    assert!(store.lookup(&actor, "task").unwrap().is_some());
    store.close().unwrap();
    let db = redb::Database::open(path.join("tasks.redb")).unwrap();
    let read = db.begin_read().unwrap();
    assert!(matches!(
        read.open_table(redb::TableDefinition::<&str, &[u8]>::new(
            "task_coordination_v1"
        )),
        Err(redb::TableError::TableDoesNotExist(_))
    ));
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
#[test]
fn full_shared_budget_still_revokes_approvals_and_source_permissions() {
    let f = Fixture::new();
    f.store.initialize_coordination(&f.owner).unwrap();
    f.store
        .set_body_access(&f.owner, &f.artifact, false)
        .unwrap();
    f.store
        .grant_body(&f.owner, &f.actor, &f.artifact, 100, Some(200))
        .unwrap();
    let manifest = f.prepare("scope");
    let ctx = f.context(Some(&f.approver));
    f.store
        .grant_approver(&f.owner, &manifest.id, &f.approver, 100, Some(200))
        .unwrap();
    let decision = f
        .store
        .approve_manifest(
            &f.approver,
            &ctx,
            &ApproveManifest {
                manifest: manifest.id.clone(),
                request: "approval".into(),
                until: 150,
            },
        )
        .unwrap()
        .decision;
    let before = f.store.usage(&f.owner).unwrap().logical_bytes;
    f.store
        .submit(
            &f.actor,
            &f.store.identity().generation,
            "blank",
            &filler(0),
        )
        .unwrap();
    let base = f.store.usage(&f.owner).unwrap().logical_bytes - before;
    let maximum = base + (MAX_INPUT * 2 - 1 + 4096) as u64;
    let mut sequence = 0;
    loop {
        let usage = f.store.usage(&f.owner).unwrap();
        let remaining = usage.capacity - usage.logical_bytes;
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
        f.store
            .submit(
                &f.actor,
                &f.store.identity().generation,
                &format!("fill-{sequence}"),
                &filler((cost - base) as usize),
            )
            .unwrap();
    }
    let full = f.store.usage(&f.owner).unwrap();
    assert_eq!(full.logical_bytes, full.capacity);
    f.store
        .set_progress_access(&f.owner, &f.task, false)
        .unwrap();
    assert!(
        !f.store
            .approval_current(&f.owner, &decision.id, &ctx)
            .unwrap()
            .applicable
    );
    f.store
        .set_progress_access(&f.owner, &f.task, true)
        .unwrap();
    assert!(
        !f.store
            .approval_current(&f.actor, &decision.id, &ctx)
            .unwrap()
            .applicable
    );
    assert_eq!(
        f.store.usage(&f.owner).unwrap().logical_bytes,
        full.capacity
    );
    f.store.revoke_approval(&f.owner, &decision.id).unwrap();
    f.store
        .grant_approver(&f.owner, &manifest.id, &f.approver, 100, None)
        .unwrap();
    f.store.revoke_manifest(&f.actor, &manifest.id).unwrap();
    f.store
        .set_body_access(&f.owner, &f.artifact, false)
        .unwrap();
    assert_eq!(
        f.store.usage(&f.owner).unwrap().logical_bytes,
        full.capacity
    );
    f.store
        .grant_body(&f.owner, &f.actor, &f.artifact, 100, None)
        .unwrap();
    f.store
        .set_progress_access(&f.owner, &f.task, false)
        .unwrap();
    let Fixture {
        _root,
        path,
        store,
        owner,
        actor,
        approver,
        task,
        artifact,
        proof,
    } = f;
    store.close().unwrap();
    let store = Store::open(&path, "home").unwrap();
    assert!(matches!(
        store.inspect(&actor, &task),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        store.body(&actor, &artifact, Some(&proof), 100),
        Err(Error::NotVisible)
    ));
    let ctx = ApprovalContext {
        actor: &actor,
        approver: Some(&approver),
        body_authority: Some(&proof),
        target_authority: Some(&proof),
        now: 100,
    };
    assert!(
        !store
            .approval_current(&owner, &decision.id, &ctx)
            .unwrap()
            .applicable
    );
}

#[path = "coordination/inbox.rs"]
mod inbox;
