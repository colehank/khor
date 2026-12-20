//! These tests require the actual unmodified previous Core, never a second new build.
use khor_task_store::{Store, durable::*};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::{path::Path, process::Command};
fn principal(device: &str, admission: &str) -> Principal {
    Principal {
        device: device.into(),
        admission: admission.into(),
    }
}
fn driver(mode: &str, path: &Path, request: Option<&Path>) -> serde_json::Value {
    let mut command = Command::new(
        std::env::var_os("KHOR_OLD_COORDINATION_DRIVER")
            .expect("build the frozen Core driver first"),
    );
    command.arg(mode).arg(path);
    if let Some(request) = request {
        command.arg(request);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "old Core failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn snapshot(path: &Path) -> Vec<(String, Vec<u8>)> {
    let db = Database::open(path.join("tasks.redb")).unwrap();
    let tx = db.begin_read().unwrap();
    let table = tx
        .open_table(TableDefinition::<&str, &[u8]>::new("task_coordination_v1"))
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
#[ignore = "requires the actual frozen pre-target-binding Core driver"]
fn legacy_manifest_remains_queryable_but_cannot_be_authorized_or_recreated() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("store");
    let legacy = driver("write", &path, None);
    let request: PrepareManifest = serde_json::from_value(legacy["request"].clone()).unwrap();
    let manifest: Manifest = serde_json::from_value(legacy["manifest"].clone()).unwrap();
    let decision: ApprovalDecision = serde_json::from_value(legacy["decision"].clone()).unwrap();
    assert!(manifest.binding.target_authority.is_none());
    manifest.validate().unwrap();
    let actor = principal("initiator", "original-admission");
    let owner = principal("home", "owner");
    let proof = digest(b"trusted original authority");
    let target = digest(b"current authenticated target");
    let context = ApprovalContext {
        actor: &actor,
        approver: Some(&owner),
        body_authority: Some(&proof),
        target_authority: Some(&target),
        now: 100,
    };
    let store = Store::open(&path, "home").unwrap();
    let historical = store
        .lookup_manifest(&actor, "scope", &context)
        .unwrap()
        .unwrap();
    assert_eq!(historical.manifest, manifest);
    assert!(!historical.applicable);
    assert_eq!(
        store
            .lookup_approval(&owner, "decision", &context)
            .unwrap()
            .unwrap()
            .id,
        decision.id
    );
    assert!(
        !store
            .approval_current(&actor, &decision.id, &context)
            .unwrap()
            .applicable
    );
    assert!(matches!(
        store.prepare_manifest(&actor, &context, &request),
        Err(Error::NotVisible)
    ));
    assert!(matches!(
        store.approve_manifest(
            &owner,
            &context,
            &ApproveManifest {
                manifest: manifest.id.clone(),
                request: "cannot-authorize-legacy".into(),
                until: 150
            }
        ),
        Err(Error::NotVisible)
    ));
    let fresh_request = PrepareManifest {
        request: "bound-new-target".into(),
        ..request.clone()
    };
    let fresh = store
        .prepare_manifest(&actor, &context, &fresh_request)
        .unwrap()
        .manifest;
    assert_eq!(
        fresh.binding.target_authority.as_deref(),
        Some(target.as_str())
    );
    assert!(matches!(
        store.approve_manifest(
            &owner,
            &context,
            &ApproveManifest {
                manifest: fresh.id.clone(),
                request: "decision".into(),
                until: 150
            }
        ),
        Err(Error::Conflict)
    ));
    assert!(
        store
            .approve_manifest(
                &owner,
                &context,
                &ApproveManifest {
                    manifest: fresh.id,
                    request: "fresh-decision".into(),
                    until: 150
                }
            )
            .unwrap()
            .decision
            .applicable
    );
    store.revoke_approval(&owner, &decision.id).unwrap();
    store.revoke_manifest(&owner, &manifest.id).unwrap();
    assert_eq!(
        store
            .lookup_manifest(&actor, "scope", &context)
            .unwrap()
            .unwrap()
            .manifest
            .id,
        manifest.id
    );
}
#[test]
#[ignore = "requires the actual frozen pre-target-binding Core driver"]
fn previous_core_refuses_new_binding_without_recreating_or_modifying_records() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("store");
    let legacy = driver("write", &path, None);
    let request: PrepareManifest = serde_json::from_value(legacy["request"].clone()).unwrap();
    let actor = principal("initiator", "original-admission");
    let owner = principal("home", "owner");
    let proof = digest(b"trusted original authority");
    let target = digest(b"new authenticated target");
    let context = ApprovalContext {
        actor: &actor,
        approver: Some(&owner),
        body_authority: Some(&proof),
        target_authority: Some(&target),
        now: 100,
    };
    let store = Store::open(&path, "home").unwrap();
    let request = PrepareManifest {
        request: "new-bound-scope".into(),
        ..request
    };
    let manifest = store
        .prepare_manifest(&actor, &context, &request)
        .unwrap()
        .manifest;
    store.close().unwrap();
    let before = snapshot(&path);
    let file = root.path().join("private-request.json");
    std::fs::write(&file, serde_json::to_vec(&request).unwrap()).unwrap();
    assert_eq!(
        driver("read", &path, Some(&file))["unknown_target_binding_refused"],
        true
    );
    assert_eq!(before, snapshot(&path));
    let store = Store::open(&path, "home").unwrap();
    assert_eq!(
        store
            .lookup_manifest(&actor, "new-bound-scope", &context)
            .unwrap()
            .unwrap()
            .manifest,
        manifest
    );
}
