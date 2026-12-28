use khor_runtime::{
    PLUGIN_API_VERSION,
    catalog::{Catalog, Error as CatalogError, PackageManifest},
    helper::{HelperError, HelperManifest, HelperPolicy},
    sandbox::SandboxRequirement,
};
use serde_json::json;
use std::{collections::BTreeSet, fs, sync::Arc, thread, time::Duration};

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
        timeout_ms: 1_000,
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
    let policy =
        HelperPolicy::default().with_limits(Duration::from_secs(2), 4 * 1024, 64 * 1024 * 1024);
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
    let policy =
        HelperPolicy::default().with_limits(Duration::from_secs(2), 128 * 1024, 16 * 1024 * 1024);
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
    for program in ["/bin/sh", "../helper", "nested/../../helper"] {
        let mut helper = helper("echo");
        helper.program = program.into();
        assert!(matches!(
            catalog.install_helper_manifest(&package().id, &serde_json::to_vec(&helper).unwrap()),
            Err(CatalogError::InvalidManifest)
        ));
    }
}
