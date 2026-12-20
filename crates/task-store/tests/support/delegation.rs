//! Shared native Core fixture; it never performs network IO.
use super::*;
pub(crate) struct Fixture {
    pub(crate) _root: tempfile::TempDir,
    pub(crate) b: Store,
    pub(crate) c: Store,
    pub(crate) a: Principal,
    pub(crate) bowner: Principal,
    pub(crate) cowner: Principal,
    pub(crate) authority: Principal,
    pub(crate) proof: String,
    pub(crate) target_proof: String,
    pub(crate) task: TaskRef,
    pub(crate) artifact: ArtifactRef,
    pub(crate) target: DelegatedTarget,
    pub(crate) publisher: String,
}
pub(crate) fn principal(device: &str, admission: &str) -> Principal {
    Principal {
        device: device.into(),
        admission: admission.into(),
    }
}
impl Fixture {
    pub(crate) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let bpath = root.path().join("b");
        let cpath = root.path().join("c");
        let b = Store::initialize(&bpath, "b").unwrap();
        let c = Store::initialize(&cpath, "c").unwrap();
        let a = principal("a", "paired-a-at-b");
        let bowner = principal("b", "owner");
        let cowner = principal("c", "owner");
        let authority = principal("b", "paired-b-at-c");
        b.initialize_coordination(&bowner).unwrap();
        c.initialize_coordination(&cowner).unwrap();
        let publisher = digest(b"isolated fixture namespace");
        let target = c
            .configure_fixture(
                &cowner,
                "publisher",
                "127.0.0.1:9".parse().unwrap(),
                &publisher,
            )
            .unwrap();
        let definition = Definition {
            goal: "goal".into(),
            criteria: vec!["exact version".into()],
            input: Some(Input {
                bytes: b"input".to_vec(),
                source: None,
            }),
            execution: Some(Execution {
                node: "b".into(),
                capability: "http-get".into(),
            }),
        };
        let task = b
            .submit(&a, &b.identity().generation, "task", &definition)
            .unwrap()
            .progress
            .task;
        let proof = digest(b"current body authority");
        let target_proof = digest(b"current target pairing");
        let run = b.begin_run(&a, &task, 1, "run", "1", &proof).unwrap().run;
        b.claim_run(&a, &task, &run.id, &proof).unwrap();
        let artifact = b
            .complete_run(
                &a,
                &task,
                &run.id,
                &proof,
                &[Output {
                    kind: ArtifactKind::TextReport,
                    bytes: b"private artifact".to_vec(),
                }],
            )
            .unwrap()
            .artifacts[0]
            .reference
            .clone();
        Self {
            _root: root,
            b,
            c,
            a,
            bowner,
            cowner,
            authority,
            proof,
            target_proof,
            task,
            artifact,
            target,
            publisher,
        }
    }
    pub(crate) fn context(&self) -> ApprovalContext<'_> {
        ApprovalContext {
            actor: &self.a,
            approver: Some(&self.bowner),
            body_authority: Some(&self.proof),
            target_authority: Some(&self.target_proof),
            now: 100,
        }
    }
    pub(crate) fn manifest(&self, request: &str) -> Manifest {
        self.b
            .prepare_manifest(
                &self.a,
                &self.context(),
                &PrepareManifest {
                    task: self.task.clone(),
                    revision: 1,
                    artifact: self.artifact.clone(),
                    target: self.target.clone(),
                    request: request.into(),
                },
            )
            .unwrap()
            .manifest
    }
    pub(crate) fn approve(&self, manifest: &Manifest, request: &str) -> ApprovalDecision {
        self.b
            .approve_manifest(
                &self.bowner,
                &self.context(),
                &ApproveManifest {
                    manifest: manifest.id.clone(),
                    request: request.into(),
                    until: 150,
                },
            )
            .unwrap()
            .decision
    }
    pub(crate) fn authorized(&self) -> (Manifest, ApprovalDecision) {
        let manifest = self.manifest("manifest");
        self.b
            .grant_dispatch(&self.bowner, &self.context(), &manifest.id, 160)
            .unwrap();
        let decision = self.approve(&manifest, "decision");
        self.c
            .grant_executor(&self.cowner, &self.authority, &manifest, 100, 170)
            .unwrap();
        (manifest, decision)
    }
    pub(crate) fn receipt(
        &self,
        manifest: &Manifest,
        decision: &ApprovalDecision,
    ) -> PublicationReceipt {
        PublicationReceipt {
            operation: manifest.binding.operation.clone(),
            manifest: manifest.id.clone(),
            decision: decision.id.clone(),
            content_digest: manifest.binding.content_digest.clone(),
            publisher: self.publisher.clone(),
            publication: digest(b"external fixture effect"),
        }
    }
}
