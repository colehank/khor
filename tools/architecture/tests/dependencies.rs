//! Check declared edges, including disabled features, target and build/dev dependencies.
//! A resolved feature graph would silently omit optional edges.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cargo_metadata::{Metadata, MetadataCommand};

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
