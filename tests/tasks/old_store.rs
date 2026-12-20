//! This fixture is compiled against the unmodified P5.1 library, not the candidate.
use khor_task_store::{Store,durable::*};
fn main() {
    let path=std::path::PathBuf::from(std::env::args_os().nth(1).expect("private store path"));
    let store=Store::open(&path,"home").unwrap();
    let actor=Principal {device:"initiator".into(),admission:"original-admission".into()};
    let owner=Principal {device:"home".into(),admission:"owner".into()};
    let original=store.lookup(&actor,"task").unwrap().unwrap();
    assert_eq!(original.phase,TaskPhase::ResultsAvailable);
    let artifact=&original.latest_run.as_ref().unwrap().artifacts[0].reference;
    assert_eq!(store.body(&owner,artifact,None,100).unwrap(),b"version-one");
    store.set_progress_access(&owner,&original.task,false).unwrap();
    store.set_progress_access(&owner,&original.task,true).unwrap();
    assert!(store.submit(&actor,&store.identity().generation,"old-reader-add",&Definition::default()).unwrap().applied);
    store.close().unwrap();
    println!("unmodified P5.1 library read and mutated only its original records");
}
