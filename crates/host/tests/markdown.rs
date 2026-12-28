//! Exercise the same host API as the desktop. All catalog roots, helper
//! processes and destination files belong to a fresh temporary directory.
#![cfg(all(unix, feature = "markdown-export"))]
use khor_host::{
    markdown::{Access, Error, Execution, Export, MAX_SELECTION, Owner, Preview, Source},
    package::Catalog,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const ID: &str = "markdown.export";
const OK: &str = r##"printf '%s\n' '{"ok":true,"protocol_version":1,"output":"# Khor export\n\n````\nselected\n````\n"}'"##;

#[derive(Clone)]
struct View {
    access: Arc<Mutex<Option<Access>>>,
    reads: Arc<AtomicUsize>,
    content: String,
    deny_when_staged: Option<PathBuf>,
}

impl Source for View {
    fn confirm(&self) -> Option<Access> {
        if self
            .deny_when_staged
            .as_ref()
            .is_some_and(|dir| fs::read_dir(dir).unwrap().next().is_some())
        {
            return None;
        }
        self.access.lock().unwrap().clone()
    }
    fn selection(&self) -> Option<String> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        Some(self.content.clone())
    }
}

struct Lab {
    _temp: TempDir,
    catalog: Catalog,
    root: PathBuf,
    target: PathBuf,
    program: [u8; 32],
    view: View,
}

impl Lab {
    fn new(package: &Path) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("catalog");
        let target = temp.path().join("output");
        fs::create_dir(&target).unwrap();
        let catalog = Catalog::at(&root);
        let program = Sha256::digest(fs::read(package.join("export")).unwrap()).into();
        catalog.install_source(package).unwrap();
        let view = View {
            access: Arc::new(Mutex::new(Some(Access::Owner(Owner {
                subject: "local-owner".into(),
                source: "device".into(),
                session: "shell".into(),
                generation: "generation".into(),
                grant: "single-selection".into(),
            })))),
            reads: Arc::new(AtomicUsize::new(0)),
            content: "selected".into(),
            deny_when_staged: None,
        };
        Self {
            _temp: temp,
            catalog,
            root,
            target,
            program,
            view,
        }
    }

    fn script(body: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("manifest.json"), r#"{"id":"markdown.export","version":"0.1.0","api_version":1,"capabilities":["markdown.export"]}"#).unwrap();
        fs::write(dir.path().join("helper.json"), r#"{"package_id":"markdown.export","package_version":"0.1.0","api_version":1,"program":"export","timeout_ms":5000,"max_output_bytes":131072,"max_memory_bytes":67108864}"#).unwrap();
        let program = dir.path().join("export");
        fs::write(&program, format!("#!/bin/sh\nset -eu\nIFS= read -r input\nprintf '%s' \"$input\" > request.json\n: > started\n{body}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        Self::new(dir.path())
    }

    fn prepare(&self) -> Result<Export<View>, Error> {
        Export::prepare(
            self.view.clone(),
            &self.root,
            Execution::TrustedLocal(self.program),
        )
    }

    fn preview(&self) -> Preview<View> {
        self.prepare().unwrap().preview().unwrap()
    }

    fn started(&self) -> bool {
        self.root.join(ID).join("started").exists()
    }

    fn check_empty(&self) {
        assert!(fs::read_dir(&self.target).unwrap().next().is_none());
    }
}

#[test]
fn menu_checks_do_not_start_or_read_and_bypassing_them_does_not_grant_export() {
    let lab = Lab::script(OK);
    let action = lab.prepare().unwrap();
    assert!(!lab.started());
    assert_eq!(lab.view.reads.load(Ordering::Relaxed), 0);
    assert!(matches!(
        Export::prepare(
            lab.view.clone(),
            &lab.root,
            Execution::TrustedLocal([0; 32])
        ),
        Err(Error::Denied)
    ));
    *lab.view.access.lock().unwrap() = Some(Access::ReadOnly);
    assert!(matches!(lab.prepare(), Err(Error::Denied)));
    assert!(matches!(action.preview(), Err(Error::Denied)));
    *lab.view.access.lock().unwrap() = None;
    assert!(matches!(lab.prepare(), Err(Error::Denied)));
    assert_eq!(lab.view.reads.load(Ordering::Relaxed), 0);
    assert!(!lab.started());
    lab.check_empty();
}

#[test]
fn wire_contains_only_the_confirmed_selection_and_saving_is_a_separate_operation() {
    let lab = Lab::script(OK);
    let preview = lab.preview();
    let wire = fs::read(lab.root.join(ID).join("request.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&wire).unwrap(),
        serde_json::json!({"protocol_version":1,"package_id":ID,"request":"selected"})
    );
    let content = preview.text().unwrap().to_owned();
    drop(preview);
    lab.check_empty();
    let output = lab.target.join("owner.md");
    lab.preview().save_new(&output).unwrap();
    assert_eq!(fs::read_to_string(&output).unwrap(), content);
    assert_eq!(
        fs::metadata(&output).unwrap().permissions().mode() & 0o077,
        0
    );
    fs::write(&output, "keep").unwrap();
    assert_eq!(lab.preview().save_new(&output), Err(Error::Destination));
    let link = lab.target.join("link.md");
    symlink(&output, &link).unwrap();
    assert_eq!(lab.preview().save_new(&link), Err(Error::Destination));
    assert_eq!(fs::read_to_string(&output).unwrap(), "keep");
    for path in [
        lab.target.join("not.txt"),
        lab.root.join(ID).join("extra.md"),
        PathBuf::from("relative.md"),
    ] {
        assert_eq!(lab.preview().save_new(&path), Err(Error::Destination));
    }
    assert_eq!(fs::read_dir(&lab.target).unwrap().count(), 2);
}

#[test]
fn invalid_or_injected_document_never_becomes_a_preview() {
    let mut lab = Lab::script(&OK.replace("selected", "selected\\n````\\n# injected"));
    for text in [String::new(), "a".repeat(MAX_SELECTION + 1)] {
        lab.view.content = text;
        assert!(matches!(
            lab.prepare().unwrap().preview(),
            Err(Error::InvalidSelection)
        ));
        assert!(!lab.started());
    }
    lab.view.content = "selected".into();
    assert!(matches!(
        lab.prepare().unwrap().preview(),
        Err(Error::InvalidDocument)
    ));
    lab.check_empty();
}

#[test]
fn stale_actor_grant_or_owner_cannot_publish_even_if_it_has_new_permission() {
    let mut lab = Lab::script(OK);
    let Some(Access::Owner(owner)) = lab.view.confirm() else {
        panic!()
    };
    for replacement in [
        None,
        Some(Access::ReadOnly),
        Some(Access::Owner(Owner {
            subject: "second".into(),
            ..owner.clone()
        })),
        Some(Access::Owner(Owner {
            grant: "again".into(),
            ..owner.clone()
        })),
        Some(Access::Owner(Owner {
            generation: "next".into(),
            ..owner.clone()
        })),
        Some(Access::Owner(Owner {
            session: "other".into(),
            ..owner.clone()
        })),
        Some(Access::Owner(Owner {
            source: "different".into(),
            ..owner.clone()
        })),
    ] {
        let preview = lab.preview();
        *lab.view.access.lock().unwrap() = replacement;
        assert_eq!(preview.text(), Err(Error::Denied));
        assert_eq!(
            preview.save_new(&lab.target.join("miss.md")),
            Err(Error::Denied)
        );
        lab.check_empty();
        *lab.view.access.lock().unwrap() = Some(Access::Owner(owner.clone()));
    }
    // Lose confirmation *after* staging. No publication and no residual file.
    lab.view.deny_when_staged = Some(lab.target.clone());
    assert_eq!(
        lab.preview().save_new(&lab.target.join("miss.md")),
        Err(Error::Denied)
    );
    lab.check_empty();
}

#[test]
fn revocation_during_execution_discards_late_result_and_never_reads_new_data() {
    enum Loss {
        Package,
        Unconfirmed,
        ReadOnly,
    }
    for loss in [Loss::Package, Loss::Unconfirmed, Loss::ReadOnly] {
        let lab = Lab::script(&format!("while [ ! -f release ]; do :; done\n{OK}"));
        let action = lab.prepare().unwrap();
        let next = lab.prepare().unwrap();
        let worker = thread::spawn(move || action.preview());
        let deadline = Instant::now() + Duration::from_secs(8);
        while !lab.started() {
            assert!(Instant::now() < deadline && !worker.is_finished());
            thread::sleep(Duration::from_millis(5));
        }
        let started = Instant::now();
        if matches!(loss, Loss::Package) {
            assert!(lab.catalog.revoke_helper(ID).unwrap());
            assert!(matches!(worker.join().unwrap(), Err(Error::Unavailable)));
        } else {
            *lab.view.access.lock().unwrap() = match loss {
                Loss::ReadOnly => Some(Access::ReadOnly),
                Loss::Unconfirmed => None,
                Loss::Package => unreachable!(),
            };
            // The helper is allowed to finish normally. Its valid document
            // must still be rejected by the live authorization check.
            fs::write(lab.root.join(ID).join("release"), "").unwrap();
            assert!(matches!(worker.join().unwrap(), Err(Error::Denied)));
        }
        assert!(started.elapsed() < Duration::from_secs(4));
        assert!(next.preview().is_err());
        assert!(lab.prepare().is_err());
        assert_eq!(lab.view.reads.load(Ordering::Relaxed), 1);
        lab.check_empty();
    }
}

#[cfg(not(feature = "linux-sandbox"))]
#[test]
fn missing_backend_never_falls_back_to_trusted_execution() {
    let lab = Lab::script(OK);
    let action = Export::prepare(
        lab.view.clone(),
        &lab.root,
        Execution::Required(lab.program),
    )
    .unwrap();
    assert!(matches!(action.preview(), Err(Error::Unavailable)));
    assert!(!lab.started());
}

#[test]
#[ignore = "requires separately built packages via tests/plugins/markdown.py"]
fn standalone_package_lifecycle() {
    let path = PathBuf::from(std::env::var_os("KHOR_MARKDOWN_PACKAGE").unwrap());
    let next = PathBuf::from(std::env::var_os("KHOR_MARKDOWN_UPGRADE").unwrap());
    let mut lab = Lab::new(&path);
    lab.view.content = "选中 🌐\n   `````\n# kept literal".into();
    let mode = if cfg!(feature = "linux-sandbox") {
        Execution::Required(lab.program)
    } else {
        Execution::TrustedLocal(lab.program)
    };
    let render = || {
        Export::prepare(lab.view.clone(), &lab.root, mode)
            .unwrap()
            .preview()
            .unwrap()
    };
    let output = lab.target.join("final.md");
    let preview = render();
    assert_eq!(
        preview.text().unwrap(),
        format!("# Khor export\n\n``````\n{}\n``````\n", lab.view.content)
    );
    lab.catalog.upgrade_source(&next).unwrap();
    assert!(preview.text().is_err());
    assert!(preview.save_new(&output).is_err());
    let upgraded = render();
    assert!(lab.catalog.uninstall(ID).unwrap());
    lab.catalog.install_source(&next).unwrap();
    assert!(upgraded.save_new(&output).is_err());
    let revoked = render();
    assert!(lab.catalog.revoke_helper(ID).unwrap());
    assert!(revoked.save_new(&output).is_err());
    assert!(Export::prepare(lab.view.clone(), &lab.root, mode).is_err());
    lab.check_empty();
    assert!(lab.catalog.uninstall(ID).unwrap());
    lab.catalog.install_source(&next).unwrap();
    let fresh = render();
    let approved = fresh.text().unwrap().to_owned();
    fresh.save_new(&output).unwrap();
    assert_eq!(fs::read_to_string(output).unwrap(), approved);
    assert!(lab.catalog.uninstall(ID).unwrap());
    assert!(!lab.root.join(ID).exists());
    assert!(fs::read_dir(&lab.root).unwrap().all(|e| {
        !e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".helper-run-")
    }));
}
