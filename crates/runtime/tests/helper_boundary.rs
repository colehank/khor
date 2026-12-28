use khor_runtime::{
    PLUGIN_API_VERSION,
    catalog::{Catalog, Error as CatalogError, PackageManifest},
    helper::{HelperError, HelperManifest, HelperPolicy},
    sandbox::SandboxRequirement,
};
use serde_json::json;
use std::{collections::BTreeSet, fs, sync::Arc, thread, time::Duration};

// Each test installs a fresh executable. Parallel cold launches on macOS can
// exceed two seconds before the fixture runs. Keep real copies and give those
// launches headroom; the timeout test sets its own 50 ms deadline below.
const FIXTURE_TIMEOUT_MS: u64 = if cfg!(target_os = "macos") {
    5_000
} else {
    1_000
};

fn package() -> PackageManifest {
    PackageManifest {
        id: "fixture.helper".into(),
        version: "1.0.0".into(),
        api_version: PLUGIN_API_VERSION,
        capabilities: vec!["helper.invoke".into()],
    }
}

fn helper(mode: &str) -> HelperManifest {
    HelperManifest {
        package_id: "fixture.helper".into(),
        package_version: "1.0.0".into(),
        api_version: PLUGIN_API_VERSION,
        program: helper_program().into(),
        args: vec![mode.into()],
        permissions: BTreeSet::new(),
        timeout_ms: FIXTURE_TIMEOUT_MS,
        max_output_bytes: 128 * 1024,
        max_memory_bytes: 64 * 1024 * 1024,
    }
}

fn helper_program() -> &'static str {
    if cfg!(windows) {
        "helper-bin.exe"
    } else {
        "helper-bin"
    }
}

fn fixture() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_khor-plugin-helper-fixture"))
}

fn setup() -> (tempfile::TempDir, Arc<Catalog>) {
    let root = tempfile::tempdir().unwrap();
    let catalog = Arc::new(Catalog::at(root.path().join("packages")));
    let package = package();
    catalog.install(&package).unwrap();
    fs::copy(
        fixture(),
        root.path()
            .join("packages")
            .join(&package.id)
            .join(helper_program()),
    )
    .unwrap();
    (root, catalog)
}

fn install_helper(catalog: &Catalog, helper: &HelperManifest) {
    let bytes = serde_json::to_vec(helper).unwrap();
    catalog
        .install_helper_manifest(&package().id, &bytes)
        .unwrap();
}

#[test]
fn installs_and_runs_json_helper_with_explicit_permissions() {
    let (_root, catalog) = setup();
    let helper = helper("echo");
    install_helper(&catalog, &helper);
    let output = catalog
        .run_helper(
            &package().id,
            json!({"text": "hello"}),
            HelperPolicy::default(),
        )
        .unwrap();
    assert!(output.response.ok);
    assert_eq!(output.response.output, Some(json!({"text": "hello"})));
    assert_eq!(output.exit_code, Some(0));
}

#[test]
fn rejects_undeclared_permissions_before_starting_helper() {
    let (_root, catalog) = setup();
    let mut helper = helper("echo");
    helper.permissions.insert("network.connect".into());
    install_helper(&catalog, &helper);
    assert!(matches!(
        catalog.run_helper(&package().id, json!(null), HelperPolicy::default()),
        Err(HelperError::PermissionDenied(permission)) if permission == "network.connect"
    ));
}

#[test]
fn explicitly_granted_permissions_are_checked_before_spawn() {
    let (_root, catalog) = setup();
    let mut helper = helper("echo");
    helper.permissions.insert("package.read".into());
    install_helper(&catalog, &helper);
    let policy = HelperPolicy::default().with_permission("package.read");
    let output = catalog
        .run_helper(&package().id, json!("allowed"), policy)
        .unwrap();
    assert_eq!(output.response.output, Some(json!("allowed")));
}

#[test]
fn required_sandbox_fails_closed_before_spawning_a_helper() {
    let (_root, catalog) = setup();
    let mut manifest = helper("sleep");
    manifest.permissions.insert("network.connect".into());
    install_helper(&catalog, &manifest);
    let result = catalog.run_helper(
        &package().id,
        json!(null),
        HelperPolicy::default()
            .with_permission("network.connect")
            .with_sandbox(SandboxRequirement::Required),
    );
    assert!(matches!(result, Err(HelperError::PermissionDenied(_))));
}

#[cfg(not(all(
    feature = "linux-sandbox",
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
)))]
#[test]
fn no_compiled_backend_must_never_fall_back_to_a_plain_helper() {
    let (_root, catalog) = setup();
    install_helper(&catalog, &helper("sleep"));
    let started = std::time::Instant::now();
    let result = catalog.run_helper(
        &package().id,
        json!(null),
        HelperPolicy::default().with_sandbox(SandboxRequirement::Required),
    );
    assert!(matches!(result, Err(HelperError::SandboxUnavailable(_))));
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn rejects_incompatible_helper_package_version() {
    let (_root, catalog) = setup();
    let mut helper = helper("echo");
    helper.package_version = "2.0.0".into();
    assert!(matches!(
        catalog.install_helper_manifest(&package().id, &serde_json::to_vec(&helper).unwrap()),
        Err(CatalogError::IncompatibleApi)
    ));
}

#[test]
fn package_upgrade_requires_a_matching_new_helper_declaration() {
    let (_root, catalog) = setup();
    install_helper(&catalog, &helper("echo"));
    let upgraded = PackageManifest {
        version: "1.1.0".into(),
        ..package()
    };
    catalog.upgrade(&upgraded).unwrap();
    assert!(matches!(
        catalog.run_helper(&upgraded.id, json!(null), HelperPolicy::default()),
        Err(HelperError::IncompatiblePackage)
    ));
}

#[test]
fn timeout_kills_helper_and_returns_bounded_error() {
    let (_root, catalog) = setup();
    let mut helper = helper("sleep");
    helper.timeout_ms = 50;
    install_helper(&catalog, &helper);
    let policy =
        HelperPolicy::default().with_limits(Duration::from_secs(1), 128 * 1024, 64 * 1024 * 1024);
    assert!(matches!(
        catalog.run_helper(&package().id, json!(null), policy),
        Err(HelperError::TimedOut)
    ));
}

#[test]
fn output_limit_kills_helper_before_unbounded_capture() {
    let (_root, catalog) = setup();
    let mut helper = helper("spam");
    helper.max_output_bytes = 4 * 1024;
    install_helper(&catalog, &helper);
    let policy = HelperPolicy::default().with_limits(
        Duration::from_millis(FIXTURE_TIMEOUT_MS),
        4 * 1024,
        64 * 1024 * 1024,
    );
    assert!(matches!(
        catalog.run_helper(&package().id, json!(null), policy),
        Err(HelperError::OutputLimit)
    ));
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn memory_limit_kills_helper_when_rss_exceeds_budget() {
    let (_root, catalog) = setup();
    let mut helper = helper("memory");
    helper.max_memory_bytes = 16 * 1024 * 1024;
    install_helper(&catalog, &helper);
    let policy = HelperPolicy::default().with_limits(
        Duration::from_millis(FIXTURE_TIMEOUT_MS),
        128 * 1024,
        16 * 1024 * 1024,
    );
    let result = catalog.run_helper(&package().id, json!(null), policy);
    assert!(
        matches!(result, Err(HelperError::MemoryLimit)),
        "result: {result:?}"
    );
}

#[test]
fn revocation_stops_a_running_helper_and_blocks_future_calls() {
    let (_root, catalog) = setup();
    let helper = helper("sleep");
    install_helper(&catalog, &helper);
    let running = Arc::clone(&catalog);
    let join = thread::spawn(move || {
        running.run_helper(
            "fixture.helper",
            json!(null),
            HelperPolicy::default().with_limits(
                Duration::from_secs(10),
                128 * 1024,
                64 * 1024 * 1024,
            ),
        )
    });
    thread::sleep(Duration::from_millis(100));
    assert!(catalog.revoke_helper("fixture.helper").unwrap());
    assert!(matches!(join.join().unwrap(), Err(HelperError::Revoked)));
    assert!(matches!(
        catalog.run_helper("fixture.helper", json!(null), HelperPolicy::default()),
        Err(HelperError::Revoked)
    ));
}

#[test]
fn uninstall_removes_helper_and_execution_boundary() {
    let (_root, catalog) = setup();
    install_helper(&catalog, &helper("echo"));
    assert!(catalog.uninstall("fixture.helper").unwrap());
    assert!(matches!(
        catalog.run_helper("fixture.helper", json!(null), HelperPolicy::default()),
        Err(HelperError::NotInstalled)
    ));
}

#[test]
fn uninstall_stops_running_helper_and_fresh_install_gets_a_new_revocation_token() {
    let (root, catalog) = setup();
    install_helper(&catalog, &helper("sleep"));
    let running = Arc::clone(&catalog);
    let join = thread::spawn(move || {
        running.run_helper(
            "fixture.helper",
            json!(null),
            HelperPolicy::default().with_limits(
                Duration::from_secs(10),
                128 * 1024,
                64 * 1024 * 1024,
            ),
        )
    });
    thread::sleep(Duration::from_millis(100));

    assert!(catalog.uninstall("fixture.helper").unwrap());
    assert!(matches!(join.join().unwrap(), Err(HelperError::Revoked)));

    let package = package();
    catalog.install(&package).unwrap();
    fs::copy(
        fixture(),
        root.path()
            .join("packages")
            .join(&package.id)
            .join(helper_program()),
    )
    .unwrap();
    install_helper(&catalog, &helper("echo"));
    let output = catalog
        .run_helper(&package.id, json!("fresh"), HelperPolicy::default())
        .unwrap();
    assert_eq!(output.response.output, Some(json!("fresh")));
}

#[test]
fn uninstall_revokes_even_if_helper_manifest_becomes_corrupt() {
    let (root, catalog) = setup();
    install_helper(&catalog, &helper("sleep"));
    let running = Arc::clone(&catalog);
    let join = thread::spawn(move || {
        running.run_helper(
            "fixture.helper",
            json!(null),
            HelperPolicy::default().with_limits(
                Duration::from_secs(10),
                128 * 1024,
                64 * 1024 * 1024,
            ),
        )
    });
    thread::sleep(Duration::from_millis(100));

    fs::write(
        root.path()
            .join("packages")
            .join("fixture.helper")
            .join("helper.json"),
        b"{not-json",
    )
    .unwrap();
    assert!(catalog.uninstall("fixture.helper").unwrap());
    assert!(matches!(join.join().unwrap(), Err(HelperError::Revoked)));
}

#[test]
fn rejects_absolute_and_parent_helper_program_paths() {
    let (_root, catalog) = setup();
    for program in [
        "/bin/sh",
        "../helper",
        "nested/../../helper",
        "nested/helper",
        "helper.revoked",
        "HELPER.JSON",
        ".helper-revocation-token",
        "helper.json.tmp",
    ] {
        let mut helper = helper("echo");
        helper.program = program.into();
        assert!(matches!(
            catalog.install_helper_manifest(&package().id, &serde_json::to_vec(&helper).unwrap()),
            Err(CatalogError::InvalidManifest)
        ));
    }
}

fn start_barrier(
    catalog: &Arc<Catalog>,
    target: &std::path::Path,
) -> thread::JoinHandle<Result<khor_runtime::helper::HelperOutput, HelperError>> {
    let mut manifest = helper("barrier");
    manifest.timeout_ms = 10_000;
    install_helper(catalog, &manifest);
    let running = catalog.clone();
    let join = thread::spawn(move || {
        running.run_helper(&package().id, json!("selected"), HelperPolicy::default())
    });
    let started = std::time::Instant::now();
    while !target.join("entered").exists() {
        assert!(started.elapsed() < Duration::from_secs(4));
        thread::sleep(Duration::from_millis(5));
    }
    join
}

#[test]
fn removing_the_declaration_cannot_defeat_revoke_or_uninstall() {
    for uninstall in [false, true] {
        let (root, catalog) = setup();
        let target = root.path().join("packages").join(package().id);
        let running = start_barrier(&catalog, &target);
        fs::remove_file(target.join("helper.json")).unwrap();
        if uninstall {
            assert!(catalog.uninstall(&package().id).unwrap());
        } else {
            assert!(catalog.revoke_helper(&package().id).unwrap());
            fs::write(target.join("release"), b"done").unwrap();
        }
        assert!(matches!(running.join().unwrap(), Err(HelperError::Revoked)));
    }
}

#[test]
fn revocation_survives_failed_and_successful_manifest_replacements() {
    let (root, catalog) = setup();
    let target = root.path().join("packages").join(package().id);
    install_helper(&catalog, &helper("echo"));
    catalog.revoke_helper(&package().id).unwrap();
    fs::create_dir(target.join("helper.json.tmp")).unwrap();
    let bytes = serde_json::to_vec(&helper("echo")).unwrap();
    assert!(
        catalog
            .install_helper_manifest(&package().id, &bytes)
            .is_err()
    );
    let denied = || {
        assert!(matches!(
            catalog.run_helper(&package().id, json!(null), HelperPolicy::default()),
            Err(HelperError::Revoked)
        ))
    };
    denied();
    fs::remove_dir(target.join("helper.json.tmp")).unwrap();
    catalog
        .install_helper_manifest(&package().id, &bytes)
        .unwrap();
    denied();
    let next = PackageManifest {
        version: "1.1.0".into(),
        ..package()
    };
    catalog.upgrade(&next).unwrap();
    let mut declaration = helper("echo");
    declaration.package_version = next.version;
    install_helper(&catalog, &declaration);
    denied();
}

#[test]
fn missing_generation_cannot_reauthorize_or_publish_a_running_result() {
    let (root, catalog) = setup();
    let target = root.path().join("packages").join(package().id);
    let running = start_barrier(&catalog, &target);
    fs::remove_file(target.join(".helper-revocation-token")).unwrap();
    fs::write(target.join("release"), b"done").unwrap();
    assert!(matches!(running.join().unwrap(), Err(HelperError::Revoked)));
    assert!(
        catalog
            .run_helper(&package().id, json!(null), HelperPolicy::default())
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn dangling_marker_denies_invocation_and_is_never_followed_for_writes() {
    use std::os::unix::fs::symlink;
    let (root, catalog) = setup();
    install_helper(&catalog, &helper("echo"));
    let target = root.path().join("packages").join(package().id);
    let outside = root.path().join("untouched");
    symlink(&outside, target.join("helper.revoked")).unwrap();
    assert!(
        catalog
            .run_helper(&package().id, json!(null), HelperPolicy::default())
            .is_err()
    );
    assert!(catalog.revoke_helper(&package().id).is_err());
    assert!(!outside.exists());
}

#[test]
fn replacing_a_declaration_retires_the_running_generation() {
    let (root, catalog) = setup();
    let target = root.path().join("packages").join(package().id);
    let running = start_barrier(&catalog, &target);
    install_helper(&catalog, &helper("echo"));
    fs::write(target.join("release"), b"done").unwrap();
    assert!(matches!(running.join().unwrap(), Err(HelperError::Revoked)));
    assert!(
        catalog
            .run_helper(&package().id, json!(null), HelperPolicy::default())
            .is_ok()
    );
}

#[test]
fn reserved_components_cannot_name_a_package() {
    // Parsing only. Never issue a destructive command with a parent path.
    for id in [".", "..", ".lock", "alias."] {
        let mut invalid = package();
        invalid.id = id.into();
        assert!(matches!(
            PackageManifest::from_json(&serde_json::to_vec(&invalid).unwrap()),
            Err(CatalogError::InvalidId)
        ));
    }
}

#[test]
fn result_handoff_waits_for_the_same_catalog_lock_and_rechecks_revoke() {
    let (root, catalog) = setup();
    let packages = root.path().join("packages");
    let target = packages.join(package().id);
    let running = start_barrier(&catalog, &target);
    // Emulate an administrator holding the per-id transaction lock while
    // the fixture finishes. Output must stay private until authorization.
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(packages.join(".fixture.helper.lock"))
        .unwrap();
    lock.lock().unwrap();
    fs::write(target.join("release"), b"done").unwrap();
    thread::sleep(Duration::from_millis(100));
    assert!(!running.is_finished());
    fs::write(target.join("helper.revoked"), b"revoked").unwrap();
    drop(lock);
    assert!(matches!(running.join().unwrap(), Err(HelperError::Revoked)));
}

#[test]
fn concurrent_revoke_and_replacement_cannot_resurrect_authority() {
    let (root, catalog) = setup();
    let target = root.path().join("packages").join(package().id);
    let running = start_barrier(&catalog, &target);
    let other = Catalog::at(root.path().join("packages"));
    let replacing = thread::spawn(move || install_helper(&other, &helper("echo")));
    assert!(catalog.revoke_helper(&package().id).unwrap());
    replacing.join().unwrap();
    assert!(matches!(running.join().unwrap(), Err(HelperError::Revoked)));
    assert!(matches!(
        catalog.run_helper(&package().id, json!(null), HelperPolicy::default()),
        Err(HelperError::Revoked)
    ));
}

#[test]
fn helper_receives_clean_environment_and_package_working_directory() {
    const SENTINEL: &str = "KHOR_HELPER_TEST_PARENT_SENTINEL";
    // Set only the child test runner's environment. This leaves parallel
    // tests alone and avoids assuming a platform injects no other variables.
    if std::env::var_os(SENTINEL).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "helper_receives_clean_environment_and_package_working_directory",
            ])
            .env(SENTINEL, "present")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let (root, catalog) = setup();
    let mut declaration = helper("context");
    declaration
        .args
        .extend(["fixture-argument".into(), "two words".into()]);
    install_helper(&catalog, &declaration);
    let result = catalog
        .run_helper(&package().id, json!(null), HelperPolicy::default())
        .unwrap();
    let context = result.response.output.unwrap();
    assert_eq!(context["inherited_sentinel"], false);
    assert_eq!(
        context["arguments"],
        json!(["fixture-argument", "two words"])
    );
    assert_eq!(context["package"], package().id);
    let actual = std::path::Path::new(context["cwd"].as_str().unwrap())
        .canonicalize()
        .unwrap();
    let expected = root
        .path()
        .join("packages")
        .join(package().id)
        .canonicalize()
        .unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn tokenless_legacy_install_is_manageable_but_never_implicitly_enabled() {
    for revoke_first in [false, true] {
        let (root, catalog) = setup();
        install_helper(&catalog, &helper("echo"));
        let target = root.path().join("packages").join(package().id);
        let token = target.join(".helper-revocation-token");
        fs::remove_file(&token).unwrap();
        let invoke = || catalog.run_helper(&package().id, json!(null), HelperPolicy::default());
        assert!(invoke().is_err());
        assert!(!token.exists());
        if revoke_first {
            assert!(catalog.revoke_helper(&package().id).unwrap());
            assert!(!token.exists());
            assert!(target.join("helper.revoked").exists());
        }
        let next = PackageManifest {
            version: "1.1.0".into(),
            ..package()
        };
        catalog.upgrade(&next).unwrap();
        let mut declaration = helper("echo");
        declaration.package_version = next.version;
        install_helper(&catalog, &declaration);
        assert!(matches!(invoke(), Err(HelperError::Revoked)));
        assert!(catalog.uninstall(&package().id).unwrap());

        catalog.install(&package()).unwrap();
        fs::copy(fixture(), target.join(helper_program())).unwrap();
        install_helper(&catalog, &helper("echo"));
        assert!(invoke().is_ok());
        fs::remove_file(&token).unwrap();
        assert!(catalog.uninstall(&package().id).unwrap());
        assert!(!target.exists());
    }
}

#[test]
fn relative_catalog_root_resolves_executable_once_in_the_callers_directory() {
    let root = tempfile::Builder::new()
        .prefix("relative-catalog-")
        .tempdir_in(".")
        .unwrap();
    let relative = std::path::Path::new(".")
        .join(root.path().file_name().unwrap())
        .join("catalog");
    let catalog = Catalog::at(&relative);
    catalog.install(&package()).unwrap();
    let target = relative.join(package().id);
    fs::copy(fixture(), target.join(helper_program())).unwrap();
    install_helper(&catalog, &helper("context"));
    let result = catalog
        .run_helper(&package().id, json!(null), HelperPolicy::default())
        .unwrap();
    let context = result.response.output.unwrap();
    let actual = std::path::Path::new(context["cwd"].as_str().unwrap())
        .canonicalize()
        .unwrap();
    assert_eq!(actual, target.canonicalize().unwrap());
    assert_eq!(context["package"], package().id);
}

#[cfg(all(
    feature = "linux-sandbox",
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
))]
mod linux {
    use super::*;
    use khor_runtime::sandbox::{SandboxBackend, availability};
    use std::{os::unix::fs::MetadataExt, path::Path, time::Instant};

    fn required() -> HelperPolicy {
        assert_eq!(
            availability().backend,
            Some(SandboxBackend::LinuxBubblewrap)
        );
        HelperPolicy::default().with_sandbox(SandboxRequirement::Required)
    }

    #[test]
    #[ignore = "requires a Linux host with user namespaces, bubblewrap and prlimit"]
    fn sandbox_enforces_json_only_isolation_and_resource_limits() {
        let (root, catalog) = setup();
        let secret = root.path().join("host-only");
        fs::write(&secret, b"private").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::net::TcpStream::connect(address).unwrap();
        listener.accept().unwrap();
        let mut manifest = helper("isolation");
        manifest.timeout_ms = 3_000;
        install_helper(&catalog, &manifest);
        let input = json!({"secret": secret, "port": address.port()});
        // Prove that the identical fixture can see the temporary host secret,
        // open the loopback listener, create files and start its own child.
        let control = catalog
            .run_helper(&package().id, input.clone(), HelperPolicy::default())
            .unwrap()
            .response
            .output
            .unwrap();
        assert_eq!(control["spawned"], true);
        for field in [
            "secret_hidden",
            "package_hidden",
            "proc_hidden",
            "read_only",
            "host_loopback_hidden",
            "fork_limited",
            "allocation_limited",
        ] {
            assert_eq!(control[field], false, "fixture control {field}");
        }
        let result = catalog
            .run_helper(
                &package().id,
                input,
                required().with_limits(Duration::from_secs(4), 128 * 1024, 16 * 1024 * 1024),
            )
            .unwrap();
        assert_eq!(
            result.response.output,
            Some(json!({
                "cwd": "/", "secret_hidden": true, "package_hidden": true, "proc_hidden": true,
                "read_only": true, "host_loopback_hidden": true, "fork_limited": true, "spawned": false,
                "allocation_limited": true,
            }))
        );
        assert_eq!(fs::read(&secret).unwrap(), b"private");
        let mut manifest = helper("spam");
        manifest.max_output_bytes = 4096;
        install_helper(&catalog, &manifest);
        assert!(matches!(
            catalog.run_helper(&package().id, json!(null), required()),
            Err(HelperError::OutputLimit)
        ));
    }

    // Only inspect descendants of this test process and match the exact
    // temporary fixture inode. A live bwrap supervisor alone proves nothing.
    fn children(task: &Path) -> Vec<u32> {
        fs::read_to_string(task.join("children"))
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|id| id.parse().ok())
            .collect()
    }

    fn installed_process(program: &Path) -> u32 {
        let inode = fs::metadata(program).unwrap();
        let start = Instant::now();
        loop {
            let mut pending: Vec<u32> = fs::read_dir("/proc/self/task")
                .unwrap()
                .flat_map(|entry| children(&entry.unwrap().path()))
                .collect();
            while let Some(pid) = pending.pop() {
                if fs::metadata(format!("/proc/{pid}/exe"))
                    .is_ok_and(|m| m.ino() == inode.ino() && m.dev() == inode.dev())
                {
                    return pid;
                }
                pending.extend(children(Path::new(&format!("/proc/{pid}/task/{pid}"))));
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "isolated helper never started"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "requires a Linux host with user namespaces, bubblewrap and prlimit"]
    fn sandbox_revocation_and_timeout_stop_the_actual_workload() {
        for revoke in [true, false] {
            let (root, catalog) = setup();
            let mut manifest = helper("sleep");
            manifest.timeout_ms = if revoke { 4_000 } else { 1_000 };
            install_helper(&catalog, &manifest);
            let active = catalog.clone();
            let join =
                thread::spawn(move || active.run_helper(&package().id, json!(null), required()));
            let program = root
                .path()
                .join("packages")
                .join(package().id)
                .join(helper_program());
            let pid = installed_process(&program);
            if revoke {
                catalog.revoke_helper(&package().id).unwrap();
            }
            let result = join.join().unwrap();
            if revoke {
                assert!(matches!(result, Err(HelperError::Revoked)));
            } else {
                assert!(matches!(result, Err(HelperError::TimedOut)));
            }
            let start = Instant::now();
            while Path::new(&format!("/proc/{pid}/exe")).exists() {
                assert!(
                    start.elapsed() < Duration::from_secs(1),
                    "workload survived"
                );
                thread::sleep(Duration::from_millis(5));
            }
            assert!(
                !fs::read_dir(root.path().join("packages"))
                    .unwrap()
                    .any(|entry| entry
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".helper-run-"))
            );
        }
    }
}
