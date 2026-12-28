use khor_runtime::{
    PLUGIN_API_VERSION,
    catalog::{Catalog, Error as CatalogError, PackageManifest},
    helper::{HELPER_PROTOCOL_VERSION, HelperManifest, HelperPolicy},
};
use serde_json::json;
use std::{collections::BTreeSet, fs, path::Path};

fn fixture() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_khor-plugin-helper-fixture"))
}

fn package(version: &str) -> PackageManifest {
    PackageManifest {
        id: "author.directory".into(),
        version: version.into(),
        api_version: PLUGIN_API_VERSION,
        capabilities: vec!["helper.invoke".into()],
    }
}

fn write_package(root: &Path, version: &str, helper_version: &str) -> std::path::PathBuf {
    let source = root.join(format!("package-{version}-{helper_version}"));
    fs::create_dir(&source).unwrap();
    fs::write(
        source.join("manifest.json"),
        serde_json::to_vec_pretty(&package(version)).unwrap(),
    )
    .unwrap();
    let program = source.join("helper-bin");
    fs::copy(fixture(), &program).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let helper = HelperManifest {
        package_id: package(version).id,
        package_version: helper_version.into(),
        api_version: HELPER_PROTOCOL_VERSION,
        program: "helper-bin".into(),
        args: vec!["echo".into()],
        permissions: BTreeSet::new(),
        timeout_ms: 1_000,
        max_output_bytes: 128 * 1024,
        max_memory_bytes: 64 * 1024 * 1024,
    };
    fs::write(
        source.join("helper.json"),
        serde_json::to_vec_pretty(&helper).unwrap(),
    )
    .unwrap();
    source
}

#[test]
fn directory_install_copies_helper_and_runs_without_compiling_the_package() {
    let files = tempfile::tempdir().unwrap();
    let source = write_package(files.path(), "1.0.0", "1.0.0");
    let catalog = Catalog::at(files.path().join("catalog"));

    let installed = catalog.install_package_dir(&source).unwrap();
    assert_eq!(installed.id, "author.directory");
    assert_eq!(installed.version, "1.0.0");
    let output = catalog
        .run_helper(
            &installed.id,
            json!({"from": "directory"}),
            HelperPolicy::default(),
        )
        .unwrap();
    assert_eq!(output.response.output, Some(json!({"from": "directory"})));
}

#[test]
fn invalid_upgrade_keeps_the_previous_package_intact() {
    let files = tempfile::tempdir().unwrap();
    let catalog = Catalog::at(files.path().join("catalog"));
    let first = write_package(files.path(), "1.0.0", "1.0.0");
    catalog.install_package_dir(&first).unwrap();

    // The package version is newer, but the helper still targets the old
    // version. Validation must fail before the installed directory changes.
    let invalid = write_package(files.path(), "2.0.0", "1.0.0");
    assert!(matches!(
        catalog.upgrade_package_dir(&invalid),
        Err(CatalogError::IncompatibleApi)
    ));
    assert_eq!(
        catalog.read("author.directory").unwrap().unwrap().version,
        "1.0.0"
    );

    let valid = write_package(files.path(), "2.0.0", "2.0.0");
    let upgraded = catalog.upgrade_package_dir(&valid).unwrap();
    assert_eq!(upgraded.version, "2.0.0");
    assert_eq!(
        catalog.read("author.directory").unwrap().unwrap().version,
        "2.0.0"
    );
    let catalog_entries = fs::read_dir(files.path().join("catalog"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| !name.to_string_lossy().starts_with('.'))
        .collect::<Vec<_>>();
    assert_eq!(
        catalog_entries,
        vec![std::ffi::OsString::from("author.directory")]
    );
}

#[test]
fn directory_install_rejects_unlisted_files_before_publishing() {
    let files = tempfile::tempdir().unwrap();
    let source = write_package(files.path(), "1.0.0", "1.0.0");
    fs::write(source.join("unexpected.txt"), b"not part of the package").unwrap();
    let catalog = Catalog::at(files.path().join("catalog"));

    assert!(matches!(
        catalog.install_package_dir(&source),
        Err(CatalogError::InvalidManifest)
    ));
    assert!(catalog.read("author.directory").unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn directory_install_rejects_symlinked_programs() {
    let files = tempfile::tempdir().unwrap();
    let source = write_package(files.path(), "1.0.0", "1.0.0");
    let real = source.join("helper-bin");
    let moved = source.join("real-helper");
    fs::rename(&real, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &real).unwrap();
    let catalog = Catalog::at(files.path().join("catalog"));

    assert!(matches!(
        catalog.install_package_dir(&source),
        Err(CatalogError::InvalidManifest)
    ));
}

#[test]
fn directory_upgrade_inherits_explicit_revocation_until_uninstalled() {
    let files = tempfile::tempdir().unwrap();
    let catalog = Catalog::at(files.path().join("catalog"));
    let first = write_package(files.path(), "1.0.0", "1.0.0");
    let next = write_package(files.path(), "1.1.0", "1.1.0");
    let id = catalog.install_package_dir(&first).unwrap().id;
    catalog.revoke_helper(&id).unwrap();
    catalog.upgrade_package_dir(&next).unwrap();
    assert!(matches!(
        catalog.run_helper(&id, json!(null), HelperPolicy::default()),
        Err(khor_runtime::helper::HelperError::Revoked)
    ));
    catalog.uninstall(&id).unwrap();
    catalog.install_package_dir(&next).unwrap();
    assert!(
        catalog
            .run_helper(&id, json!(null), HelperPolicy::default())
            .is_ok()
    );
}

#[test]
fn upgrading_a_legacy_directory_without_a_generation_keeps_it_disabled() {
    let files = tempfile::tempdir().unwrap();
    let catalog = Catalog::at(files.path().join("catalog"));
    let first = write_package(files.path(), "1.0.0", "1.0.0");
    let next = write_package(files.path(), "1.1.0", "1.1.0");
    let id = catalog.install_package_dir(&first).unwrap().id;
    fs::remove_file(
        files
            .path()
            .join("catalog")
            .join(&id)
            .join(".helper-revocation-token"),
    )
    .unwrap();
    catalog.upgrade_package_dir(&next).unwrap();
    assert!(matches!(
        catalog.run_helper(&id, json!(null), HelperPolicy::default()),
        Err(khor_runtime::helper::HelperError::Revoked)
    ));
}
