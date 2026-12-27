use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn run(root: &Path, args: &[&str]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_khor-cli"));
    command.arg("--root").arg(root).args(args);
    let output = command.output().unwrap();
    if !output.status.success() {
        panic!(
            "khor-cli {:?} failed\nstdout={}\nstderr={}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    output
}

fn write_json(root: &Path, name: &str, value: Value) -> std::path::PathBuf {
    let path = root.join(name);
    fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    path
}

#[test]
fn package_and_helper_lifecycle_is_a_local_auditable_cli_surface() {
    let files = tempfile::tempdir().unwrap();
    let catalog = files.path().join("catalog");
    let package = write_json(
        files.path(),
        "package.json",
        json!({
            "id": "author.local",
            "version": "1.0.0",
            "api_version": 1,
            "capabilities": ["author.run"]
        }),
    );
    let helper = write_json(
        files.path(),
        "helper.json",
        json!({
            "package_id": "author.local",
            "package_version": "1.0.0",
            "api_version": 1,
            "program": "helper-bin",
            "permissions": ["network.connect"],
            "timeout_ms": 1000,
            "max_output_bytes": 4096,
            "max_memory_bytes": 16_777_216
        }),
    );

    let package_path = package.to_str().unwrap();
    let helper_path = helper.to_str().unwrap();
    let root_path = catalog.to_str().unwrap();
    let installed = run(&catalog, &["package", "install", package_path]);
    assert_eq!(
        serde_json::from_slice::<Value>(&installed.stdout).unwrap()["id"],
        "author.local"
    );
    let listed = run(&catalog, &["package", "list"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&listed.stdout).unwrap()[0]["version"],
        "1.0.0"
    );

    let helper_output = run(
        &catalog,
        &["helper", "install", "author.local", helper_path],
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&helper_output.stdout).unwrap()["package_id"],
        "author.local"
    );
    let inspected = run(&catalog, &["helper", "inspect", "author.local"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&inspected.stdout).unwrap()["permissions"][0],
        "network.connect"
    );

    let denied = Command::new(env!("CARGO_BIN_EXE_khor-cli"))
        .args(["--root", root_path, "helper", "run", "author.local", "{}"])
        .output()
        .unwrap();
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("PermissionDenied"));

    let revoked = run(&catalog, &["helper", "revoke", "author.local"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&revoked.stdout).unwrap()["revoked"],
        true
    );

    let upgraded = write_json(
        files.path(),
        "package-upgrade.json",
        json!({
            "id": "author.local",
            "version": "1.1.0",
            "api_version": 1,
            "capabilities": ["author.run"]
        }),
    );
    run(
        &catalog,
        &["package", "upgrade", upgraded.to_str().unwrap()],
    );
    run(&catalog, &["package", "uninstall", "author.local"]);
    let listed = run(&catalog, &["package", "list"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&listed.stdout).unwrap(),
        json!([])
    );
}
