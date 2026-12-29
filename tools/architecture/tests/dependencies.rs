//! Check declared edges, including disabled features, target and build/dev dependencies.
//! A resolved feature graph would silently omit optional edges.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cargo_metadata::{Dependency, DependencyKind, Metadata, MetadataCommand, Package};

// Direct local dependencies only. Keep entries in dependency-first order.
const RULES: &[(&str, &[&str])] = &[
    ("khor-theme", &[]),
    ("khor-terminal", &[]),
    ("khor-protocol", &[]),
    ("khor-node", &["khor-protocol"]),
    ("khor-session-host", &["khor-protocol"]),
    ("khor-runtime", &[]),
    ("khor-trust", &[]),
    ("khor-network", &[]),
    ("khor-resource-graph", &["khor-trust"]),
    ("khor-workbench", &["khor-resource-graph"]),
    ("khor-mobile", &["khor-theme", "khor-terminal"]),
    ("khor-mobile-ffi", &["khor-mobile"]),
    ("khor-task-store", &["khor-workbench"]),
    (
        "khor-host",
        &[
            "khor-protocol",
            "khor-runtime",
            "khor-trust",
            "khor-network",
            "khor-resource-graph",
            "khor-workbench",
            "khor-task-store",
        ],
    ),
    (
        "khor-mobile-transport",
        &[
            "khor-host",
            "khor-workbench",
            "khor-protocol",
            "khor-mobile-ffi",
        ],
    ),
    ("khor-text-stats", &["khor-runtime"]),
    ("khor-markdown-export", &["khor-runtime"]),
    (
        "khor-cli",
        &["khor-host", "khor-workbench", "khor-text-stats"],
    ),
    (
        "khor-desktop",
        &[
            "khor-theme",
            "khor-terminal",
            "khor-protocol",
            "khor-host",
            "khor-workbench",
            "khor-text-stats",
        ],
    ),
    ("khor-architecture", &[]),
];

fn read_workspace(manifest: &Path) -> Metadata {
    MetadataCommand::new()
        .manifest_path(manifest)
        .no_deps()
        .other_options(vec!["--offline".into()])
        .exec()
        .expect("cargo metadata must report declared dependencies")
}

// ADR 0018. This is a Windows ACL adapter exception, not a general domain edge.
fn windows_private_records(caller: &Package, dep: &Dependency, target: &str) -> bool {
    caller.name.as_str() == "khor-network"
        && target == "khor-protocol"
        && dep.name == "khor-protocol"
        && dep.kind == DependencyKind::Normal
        && dep.rename.as_deref() == Some("khor-private-files")
        && dep.optional
        && !dep.uses_default_features
        && dep.features.is_empty()
        && dep
            .target
            .as_ref()
            .is_some_and(|t| t.to_string() == "cfg(windows)")
        && caller.features.get("default").is_none_or(Vec::is_empty)
        && caller
            .features
            .get("p2p")
            .is_some_and(|deps| deps.iter().any(|d| d == "dep:khor-private-files"))
        && caller.features.iter().all(|(feature, deps)| {
            deps.iter().all(|d| {
                !d.contains("khor-private-files")
                    || (feature == "p2p" && d == "dep:khor-private-files")
            })
        })
}

fn violations(metadata: &Metadata, rules: &[(&str, &[&str])]) -> Vec<String> {
    let packages = metadata.workspace_packages();
    let mut allowed = BTreeMap::new();
    for &(name, deps) in rules {
        for dep in deps {
            assert!(
                allowed.contains_key(dep),
                "{name} references an unknown or later layer {dep}"
            );
        }
        assert!(
            allowed.insert(name, deps).is_none(),
            "duplicate rule for {name}"
        );
    }

    let mut errors = Vec::new();
    let members: BTreeMap<PathBuf, &str> = packages
        .iter()
        .map(|p| {
            (
                p.manifest_path.parent().unwrap().canonicalize().unwrap(),
                p.name.as_str(),
            )
        })
        .collect();
    for name in allowed.keys() {
        if !members.values().any(|member| member == name) {
            errors.push(format!("stale rule for {name}"));
        }
    }
    for pkg in packages {
        let name = pkg.name.as_str();
        let Some(deps) = allowed.get(name) else {
            errors.push(format!("{name} has no architecture rule"));
            continue;
        };
        for dep in &pkg.dependencies {
            let Some(path) = &dep.path else {
                if dep.name.starts_with("khor-") {
                    errors.push(format!("{name} must use a local path for {}", dep.name));
                }
                continue;
            };
            let path = path.canonicalize().expect("local dependency must exist");
            match members.get(&path) {
                None => errors.push(format!("{name} -> {} outside this workspace", dep.name)),
                Some(target) if windows_private_records(pkg, dep, target) => {}
                Some(target) if !deps.contains(target) => {
                    errors.push(format!("{name} -> {target} forbidden ({:?})", dep.kind));
                }
                _ => {}
            }
        }
    }
    errors
}

#[test]
fn workspace_respects_domain_boundaries() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let errors = violations(&read_workspace(&manifest), RULES);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn checks_manifest_edges_even_when_they_are_not_resolved() {
    // Exercise real Cargo metadata. No compilation, registry or live workspace edits.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("forbidden-edges");
    for (relative, name, extra) in [
        (
            "caller",
            "caller",
            r#"
[workspace]
members = ["internal"]

[dependencies]
alias = { package = "internal", path = "internal", optional = true }

[target.'cfg(windows)'.build-dependencies]
external = { path = "../external" }
"#,
        ),
        ("caller/internal", "internal", ""),
        ("external", "external", "[workspace]"),
    ] {
        let dir = root.join(relative);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        let manifest = format!(
            "[package]\nname = {name:?}\nversion = \"0.1.0\"\nedition = \"2024\"\n{extra}\n"
        );
        std::fs::write(dir.join("Cargo.toml"), manifest).unwrap();
    }
    let metadata = read_workspace(&root.join("caller/Cargo.toml"));
    let errors = violations(&metadata, &[("internal", &[]), ("caller", &[])]);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("caller -> internal forbidden")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.contains("caller -> external outside this workspace")),
        "{errors:?}"
    );
}

#[test]
fn only_optional_windows_private_records_are_permitted() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("windows-files");
    let manifest = root.join("Cargo.toml");
    for dir in ["network", "protocol"] {
        let package = root.join(dir);
        std::fs::create_dir_all(package.join("src")).unwrap();
        std::fs::write(package.join("src/lib.rs"), "").unwrap();
    }
    std::fs::write(
        &manifest,
        "[workspace]\nmembers=['network','protocol']\nresolver='3'",
    )
    .unwrap();
    let header =
        |name: &str| format!("[package]\nname='khor-{name}'\nversion='0.1.0'\nedition='2024'\n");
    let check = |extra: &str, reverse: &str| {
        std::fs::write(root.join("network/Cargo.toml"), header("network") + extra).unwrap();
        std::fs::write(
            root.join("protocol/Cargo.toml"),
            header("protocol") + reverse,
        )
        .unwrap();
        violations(
            &read_workspace(&manifest),
            &[("khor-protocol", &[]), ("khor-network", &[])],
        )
    };
    let ok = r#"[features]
p2p=['dep:khor-private-files']
[target.'cfg(windows)'.dependencies]
khor-private-files={package='khor-protocol',path='../protocol',optional=true,default-features=false}"#;
    assert!(check(ok, "").is_empty());
    let required = ok
        .replace("p2p=['dep:khor-private-files']", "p2p=[]")
        .replace("optional=true", "optional=false");
    for forbidden in [
        ok.replace("windows", "unix"),
        ok.replace("target.'cfg(windows)'.", ""),
        ok.replace(".dependencies]", ".build-dependencies]"),
        required.replace(".dependencies]", ".dev-dependencies]"),
        required,
        ok.replace("khor-private-files", "alias"),
        ok.replace("default-features=false", "default-features=true"),
        ok.replace("[features]", "[features]\ndefault=['p2p']"),
        ok.replace("[features]", "[features]\nother=['dep:khor-private-files']"),
    ] {
        let errors = check(&forbidden, "");
        assert!(
            errors
                .iter()
                .any(|e| e.contains("khor-network -> khor-protocol forbidden")),
            "{forbidden}: {errors:?}"
        );
    }
    let reverse = check("", "[dependencies]\nkhor-network={path='../network'}");
    assert!(
        reverse
            .iter()
            .any(|e| e.contains("khor-protocol -> khor-network forbidden"))
    );
}

// Enforce a single, reviewable import of the private-files facade. Cargo's
// package-level edges alone cannot distinguish Session/IPC imports.
fn valid_network_source(adapter: bool, source: &str) -> bool {
    let imports = source
        .lines()
        .filter(|l| l.contains("khor_private_files") || l.contains("khor_protocol"))
        .map(str::trim);
    if adapter {
        imports.eq(["use khor_private_files::private_records;"])
    } else {
        imports.count() == 0
    }
}

#[test]
fn network_does_not_import_sessions_or_runtime_ipc() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/network/src");
    let adapter = root.join("p2p/windows_io.rs");
    assert!(adapter.is_file());
    let mut paths = vec![root];
    while let Some(dir) = paths.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let file = entry.unwrap().path();
            if file.is_dir() {
                paths.push(file);
            } else if file.extension().is_some_and(|e| e == "rs") {
                let source = std::fs::read_to_string(&file).unwrap();
                assert!(
                    valid_network_source(file == adapter, &source),
                    "out-of-scope Protocol import in {file:?}"
                );
            }
        }
    }
    let ok = "use khor_private_files::private_records;";
    assert!(!valid_network_source(false, ok));
    for invalid in [
        "use khor_protocol::Session;",
        "use khor_private_files::Session;",
        "extern crate khor_private_files as ipc;",
        "use khor_private_files::{private_records, Op};",
    ] {
        assert!(!valid_network_source(true, &format!("{ok}\n{invalid}")));
        assert!(!valid_network_source(false, invalid));
    }
}
