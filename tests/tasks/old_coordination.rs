//! Built only against frozen pre-target-binding Core, outside the current workspace.
use khor_task_store::{Output,Store,durable::*};
fn main() {
    let args:Vec<_>=std::env::args().collect();
    let path=std::path::Path::new(&args[2]);
    let actor=Principal {device:"initiator".into(),admission:"original-admission".into()};
    let owner=Principal {device:"home".into(),admission:"owner".into()};
    let proof=digest(b"trusted original authority");
    let context=ApprovalContext {actor:&actor,approver:Some(&owner),body_authority:Some(&proof),now:100};
    if args[1]=="write" {
        let store=Store::initialize(path,"home").unwrap();
        let definition=Definition {goal:"legacy fixture".into(),criteria:vec!["preserve".into()],input:Some(Input {bytes:b"private input".to_vec(),source:None}),execution:Some(Execution {node:"home".into(),capability:"http-get".into()})};
        let task=store.submit(&actor,&store.identity().generation,"task",&definition).unwrap().progress.task;
        let run=store.begin_run(&actor,&task,1,"build-one","build-one",&proof).unwrap().run;
        store.claim_run(&actor,&task,&run.id,&proof).unwrap();
        let artifact=store.complete_run(&actor,&task,&run.id,&proof,&[Output {kind:ArtifactKind::TextReport,bytes:b"version-one".to_vec()}]).unwrap().artifacts[0].reference.clone();
        store.initialize_coordination(&owner).unwrap();
        let request=PrepareManifest {task,revision:1,artifact,target:DelegatedTarget {node:"execution-c".into(),resource:"publisher".into(),generation:"generation-one".into(),capability:DelegatedCapability::FixturePublish},request:"scope".into()};
        let manifest=store.prepare_manifest(&actor,&context,&request).unwrap().manifest;
        let approval=ApproveManifest {manifest:manifest.id.clone(),request:"decision".into(),until:150};
        let decision=store.approve_manifest(&owner,&context,&approval).unwrap().decision;
        assert!(store.manifest_current(&actor,&manifest.id,&context).unwrap());
        assert!(decision.applicable);
        println!("{}",serde_json::json!({"request":request,"manifest":manifest,"decision":decision}));
        store.close().unwrap();
    } else if args[1]=="read" {
        let store=Store::open(path,"home").unwrap();
        let request:PrepareManifest=serde_json::from_slice(&std::fs::read(&args[3]).unwrap()).unwrap();
        assert!(store.lookup(&actor,"task").unwrap().is_some());
        assert!(matches!(store.lookup_manifest(&actor,&request.request,&context),Err(Error::Corrupt)));
        assert!(matches!(store.prepare_manifest(&actor,&context,&request),Err(Error::Corrupt)));
        println!("{{\"unknown_target_binding_refused\":true,\"recreated\":false}}");
        store.close().unwrap();
    }else {panic!("unknown fixture mode");}
}
