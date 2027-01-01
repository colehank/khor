use super::*;
use khor_protocol::{Request, private_dir, receive, save, send};
use std::{
    net::TcpListener, os::unix::fs::PermissionsExt, sync::atomic::AtomicUsize, thread::JoinHandle,
};
const LOSE_CREATE: usize = 1;
const DIFFERENT_LABEL: usize = 2;
const MISSING_RECEIPT: usize = 4;
struct Fixture {
    root: tempfile::TempDir,
    runtime: PathBuf,
    source: LocalSessions,
    endpoint: Endpoint,
    creates: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Fixture {
    fn new(mode: usize) -> Self {
        let root = tempfile::tempdir().unwrap();
        let runtime = root.path().join("runtime");
        private_dir(&runtime).unwrap();
        private_dir(&runtime.join("sessions")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = Endpoint {
            version: 1,
            port: listener.local_addr().unwrap().port(),
            cookie: "private-fixture-cookie".into(),
            generation: "fixture-node".into(),
            pid: std::process::id(),
        };
        save(&runtime.join("node.json"), &endpoint).unwrap();
        let source = LocalSessions::open(&runtime).unwrap();
        let creates = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let work_root = runtime.clone();
        let work_endpoint = endpoint.clone();
        let created = creates.clone();
        let stopping = stop.clone();
        let worker = std::thread::spawn(move || {
            let mut saved: Option<(String, CreationKind, serde_json::Value)> = None;
            while !stopping.load(Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        continue;
                    }
                    Err(error) => panic!("owned accept: {error}"),
                };
                stream.set_nonblocking(false).unwrap();
                let request: Request = receive(&mut stream).unwrap();
                assert_eq!(request.cookie, work_endpoint.cookie);
                let reply = match request.op {
                    Op::Ping => {
                        Reply::yes(serde_json::json!({"pid":work_endpoint.pid,"version":1}))
                    }
                    Op::Create(start) => {
                        created.fetch_add(1, Ordering::AcqRel);
                        let resource = publish(&work_root, &work_endpoint, &start, None, false);
                        saved = Some((start.request, CreationKind::Shell, resource.clone()));
                        if mode & LOSE_CREATE != 0 {
                            continue;
                        }
                        Reply::yes(resource)
                    }
                    Op::NativeCreate(native) => {
                        created.fetch_add(1, Ordering::AcqRel);
                        let resource = publish(
                            &work_root,
                            &work_endpoint,
                            &native.start,
                            Some(&native),
                            mode & DIFFERENT_LABEL != 0,
                        );
                        saved =
                            Some((native.start.request, CreationKind::Native, resource.clone()));
                        if mode & LOSE_CREATE != 0 {
                            continue;
                        }
                        Reply::yes(resource)
                    }
                    Op::CreateReceipt { request } | Op::NativeCreateReceipt { request } => {
                        match &saved {
                            Some((original, kind, resource))
                                if *original == request && mode & MISSING_RECEIPT == 0 =>
                            {
                                if *kind == CreationKind::Shell {
                                    Reply::yes(
                                        serde_json::json!({"request":request,"state":"confirmed","session":resource}),
                                    )
                                } else {
                                    Reply::yes(
                                        serde_json::json!({"request":request,"state":"confirmed","resource":resource}),
                                    )
                                }
                            }
                            _ => Reply::yes(
                                serde_json::json!({"request":request,"state":"not_found"}),
                            ),
                        }
                    }
                    _ => panic!("creation client used unrelated operation"),
                };
                send(&mut stream, &reply).unwrap();
            }
        });
        Self {
            root,
            runtime,
            source,
            endpoint,
            creates,
            stop,
            worker: Some(worker),
        }
    }
    fn directory(&self) -> SelectedDirectory {
        SelectedDirectory::choose(self.root.path()).unwrap()
    }
    fn shell(&self) -> Creation {
        self.source.prepare_shell(self.directory()).unwrap()
    }
    fn native(&self) -> Creation {
        let program = self.root.path().join("explicit-fixture");
        std::fs::write(&program, b"#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        self.source
            .prepare_native(
                self.directory(),
                SelectedProgram::choose(&program).unwrap(),
                self.directory(),
            )
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}
fn publish(
    root: &Path,
    endpoint: &Endpoint,
    start: &Start,
    native: Option<&NativeStart>,
    different_label: bool,
) -> serde_json::Value {
    let id = "created-fixture";
    let generation = "fixture-incarnation";
    let directory = root.join("sessions").join(id);
    private_dir(&directory).unwrap();
    let mut host = endpoint.clone();
    host.generation = generation.into();
    let session = Session {
        id: id.into(),
        generation: generation.into(),
        host_pid: host.pid,
        shell_pid: if native.is_some() { 0 } else { host.pid },
        endpoint: host,
    };
    save(&directory.join("session.json"), &session).unwrap();
    save(&directory.join("start.json"), start).unwrap();
    if let Some(native) = native {
        save(&directory.join("native-start.json"), native).unwrap();
        let binding = khor_protocol::NativeBinding {
            version: 1,
            generation: generation.into(),
            native_id: "fixture-conversation".into(),
            agent_name: Some("current display metadata".into()),
            agent_version: Some("2".into()),
        };
        save(&directory.join("native.json"), &binding).unwrap();
        let mut response = binding;
        if different_label {
            response.agent_name = Some("earlier display metadata".into());
            response.agent_version = Some("1".into());
        }
        serde_json::json!({"session":session.public(),"native":response})
    } else {
        session.public()
    }
}
#[test]
fn concurrent_launch_is_one_write_and_read_only_receipt_resolves_lost_reply() {
    let fixture = Fixture::new(LOSE_CREATE);
    let creation = Arc::new(fixture.shell());
    let request = creation.request_id().to_owned();
    std::thread::scope(|scope| {
        let first = scope.spawn(|| creation.launch_once());
        let second = scope.spawn(|| creation.launch_once());
        assert!(matches!(first.join().unwrap(), CreationOutcome::Unknown));
        assert!(matches!(second.join().unwrap(), CreationOutcome::Unknown));
    });
    assert_eq!(fixture.creates.load(Ordering::Acquire), 1);
    assert_eq!(creation.request_id(), request);
    assert!(matches!(creation.check(), CreationOutcome::Ready(_)));
    assert_eq!(fixture.creates.load(Ordering::Acquire), 1);
}
#[test]
fn not_found_does_not_authorize_resending_a_possibly_created_session() {
    let fixture = Fixture::new(LOSE_CREATE | MISSING_RECEIPT);
    let creation = fixture.native();
    assert!(matches!(creation.launch_once(), CreationOutcome::Unknown));
    assert!(matches!(creation.check(), CreationOutcome::Unknown));
    std::fs::write(
        fixture.root.path().join("explicit-fixture"),
        b"changed after uncertain write",
    )
    .unwrap();
    assert!(matches!(creation.launch_once(), CreationOutcome::Unknown));
    assert_eq!(fixture.creates.load(Ordering::Acquire), 1);
}
#[test]
fn display_metadata_change_does_not_change_the_native_target() {
    let fixture = Fixture::new(DIFFERENT_LABEL);
    let creation = fixture.native();
    let CreationOutcome::Ready(handle) = creation.launch_once() else {
        panic!("ordinary native display update rejected creation");
    };
    assert_eq!(
        handle.native().unwrap().binding().native_id,
        "fixture-conversation"
    );
    assert!(!fixture.source.is_retired());
}
#[test]
fn invalid_selection_never_writes_and_does_not_retire_the_runtime() {
    let fixture = Fixture::new(0);
    let creation = fixture.native();
    std::fs::write(
        fixture.root.path().join("explicit-fixture"),
        b"changed before launch",
    )
    .unwrap();
    assert!(matches!(creation.launch_once(), CreationOutcome::NotSent));
    assert!(matches!(creation.check(), CreationOutcome::NotSent));
    assert_eq!(fixture.creates.load(Ordering::Acquire), 0);
    assert!(!fixture.source.is_retired());
}
#[test]
fn ordinary_node_metadata_failure_leaves_an_independently_valid_shell() {
    let fixture = Fixture::new(0);
    let CreationOutcome::Ready(handle) = fixture.shell().launch_once() else {
        panic!("owned shell creation not confirmed");
    };
    std::fs::write(fixture.runtime.join("node.json"), b"{").unwrap();
    let creation = fixture.shell();
    assert!(matches!(creation.launch_once(), CreationOutcome::NotSent));
    assert!(matches!(creation.check(), CreationOutcome::NotSent));
    assert!(handle.validate().is_ok());
    assert!(!fixture.source.is_retired());
    save(&fixture.runtime.join("node.json"), &fixture.endpoint).unwrap();
    assert!(handle.validate().is_ok());
    assert_eq!(fixture.creates.load(Ordering::Acquire), 1);
}
#[test]
fn replaced_runtime_cannot_reactivate_an_old_creation_when_restored() {
    let fixture = Fixture::new(0);
    let creation = fixture.shell();
    let old = fixture.root.path().join("previous-runtime");
    std::fs::rename(&fixture.runtime, &old).unwrap();
    private_dir(&fixture.runtime).unwrap();
    assert!(matches!(creation.launch_once(), CreationOutcome::Revoked));
    std::fs::remove_dir(&fixture.runtime).unwrap();
    std::fs::rename(old, &fixture.runtime).unwrap();
    assert!(matches!(creation.launch_once(), CreationOutcome::Revoked));
    assert!(matches!(creation.check(), CreationOutcome::Revoked));
    assert_eq!(fixture.creates.load(Ordering::Acquire), 0);
}
#[test]
fn original_receipt_survives_a_new_node_incarnation_without_another_create() {
    let fixture = Fixture::new(LOSE_CREATE);
    let creation = fixture.shell();
    assert!(matches!(creation.launch_once(), CreationOutcome::Unknown));
    let mut endpoint = fixture.endpoint.clone();
    endpoint.generation = "restarted-node".into();
    save(&fixture.runtime.join("node.json"), &endpoint).unwrap();
    assert!(matches!(creation.check(), CreationOutcome::Ready(_)));
    assert_eq!(fixture.creates.load(Ordering::Acquire), 1);
}
#[test]
fn ordinary_working_directory_updates_do_not_expire_creation_evidence() {
    let fixture = Fixture::new(0);
    let creation = fixture.native();
    assert!(matches!(creation.launch_once(), CreationOutcome::Ready(_)));
    std::fs::write(
        fixture.root.path().join("ordinary-record"),
        b"updated metadata or CLI history",
    )
    .unwrap();
    assert!(matches!(creation.check(), CreationOutcome::Ready(_)));
    assert!(!fixture.source.is_retired());
}
#[test]
fn changed_program_after_publication_cannot_open_from_an_old_selection() {
    let fixture = Fixture::new(LOSE_CREATE);
    let creation = fixture.native();
    assert!(matches!(creation.launch_once(), CreationOutcome::Unknown));
    let program = fixture.root.path().join("explicit-fixture");
    std::fs::write(&program, b"different executable after publication").unwrap();
    assert!(matches!(creation.check(), CreationOutcome::Revoked));
    std::fs::write(&program, b"#!/bin/sh\nexit 0\n").unwrap();
    assert!(matches!(creation.check(), CreationOutcome::Revoked));
    assert_eq!(fixture.creates.load(Ordering::Acquire), 1);
    assert!(!fixture.source.is_retired());
}

#[test]
fn ghostty_terminfo_is_scoped_to_the_selected_shell_engine() {
    let fixture = Fixture::new(0);
    let shell = fixture.shell();
    let hint = shell.intent.start().ghostty_terminfo.as_deref();
    if crate::terminal_grid::engine_name() == "libghostty-vt" {
        let dir = Path::new(hint.expect("installed terminfo"));
        assert!(dir.is_absolute());
        assert!(dir.join("78/xterm-ghostty").is_file());
        assert!(dir.join("x/xterm-ghostty").is_file());
    } else {
        assert!(hint.is_none());
    }
    assert!(fixture.native().intent.start().ghostty_terminfo.is_none());
}
