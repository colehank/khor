//! Enforce boundaries across the resolved dependency graph, including external crates.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use cargo_metadata::{CargoOpt, Metadata, MetadataCommand};

enum Profile {
    Core,
    Desktop,
    Headless,
    SessionHost,
}

fn profile(package: &str) -> Option<Profile> {
    match package {
        "khor-desktop" => Some(Profile::Desktop),
        "khor-session-host" => Some(Profile::SessionHost),
        "khor-protocol"
        | "khor-theme"
        | "khor-terminal"
        | "khor-runtime"
        | "khor-trust"
        | "khor-resource-graph"
        | "khor-text-stats"
        | "khor-markdown-export"
        | "khor-task-store"
        | "khor-workbench"
        | "khor-mobile"
        | "khor-mobile-ffi" => Some(Profile::Core),
        "khor-network" | "khor-host" | "khor-node" | "khor-cli" | "khor-mobile-transport" => {
            Some(Profile::Headless)
        }
        "khor-architecture" => None,
        _ => panic!("{package} has no dependency profile"),
    }
}

impl Profile {
    fn forbids(&self, dependency: &str) -> bool {
        // Match package names, never local aliases or Rust library names.
        let family = dependency.split(['-', '_']).next().unwrap();
        let ui = matches!(family, "gpui" | "zed" | "wry" | "tauri");
        let transport = matches!(family, "iroh" | "noq");
        match self {
            Self::Core => ui || transport,
            // notify-rust's Windows notification adapter is not the Tauri app stack.
            Self::Desktop => {
                matches!(family, "wry" | "tauri") && dependency != "tauri-winrt-notification"
            }
            Self::Headless => ui,
            Self::SessionHost => {
                ui || transport
                    || (dependency.starts_with("khor-") && dependency != "khor-protocol")
            }
        }
    }
}

fn violations(graph: &Metadata) -> Vec<String> {
    let nodes: BTreeMap<_, _> = graph
        .resolve
        .as_ref()
        .expect("architecture checks need resolved dependencies")
        .nodes
        .iter()
        .map(|node| (&node.id, node))
        .collect();
    let names: BTreeMap<_, _> = graph
        .packages
        .iter()
        .map(|pkg| (&pkg.id, pkg.name.as_str()))
        .collect();
    let mut errors = Vec::new();
    for root in graph.workspace_packages() {
        let Some(policy) = profile(root.name.as_str()) else {
            continue;
        };
        let mut seen = BTreeSet::from([&root.id]);
        let mut pending = VecDeque::from([(&root.id, root.name.to_string())]);
        while let Some((id, path)) = pending.pop_front() {
            for next in &nodes[id].dependencies {
                if !seen.insert(next) {
                    continue;
                }
                let name = names[next];
                let trace = format!("{path} -> {name}");
                if policy.forbids(name) {
                    errors.push(trace);
                } else {
                    pending.push_back((next, trace));
                }
            }
        }
    }
    errors
}

#[test]
fn lightweight_roles_do_not_pull_in_heavy_stacks() {
    let graph = MetadataCommand::new()
        .manifest_path(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
        .features(CargoOpt::AllFeatures)
        .other_options(vec!["--locked".into()])
        .exec()
        .unwrap();
    let errors = violations(&graph);
    assert!(
        errors.is_empty(),
        "forbidden dependencies:\n{}",
        errors.join("\n")
    );
}

#[test]
fn detects_transitive_packages_behind_aliases_features_and_target_filters() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("footprint");
    // Only the host is a workspace member. Simulate a third-party adapter and its dependencies.
    for (path, name, extra) in [
        (
            "host",
            "khor-session-host",
            r#"
[dependencies]
adapter = { path = "../adapter", optional = true }
"#,
        ),
        (
            "adapter",
            "adapter",
            r#"
[dependencies]
innocent = { path = "../transport", package = "iroh" }
protocol = { path = "../protocol", package = "khor-protocol" }
[target.'cfg(windows)'.build-dependencies]
other = { path = "../ui", package = "gpui_platform" }
"#,
        ),
        ("transport", "iroh", ""),
        ("protocol", "khor-protocol", ""),
        ("ui", "gpui_platform", ""),
    ] {
        let pkg = dir.join(path);
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::write(pkg.join("src/lib.rs"), "").unwrap();
        std::fs::write(
            pkg.join("Cargo.toml"),
            format!("[workspace]\n[package]\nname = {name:?}\nversion = '0.1.0'\nedition = '2024'\n{extra}"),
        )
        .unwrap();
    }
    let graph = MetadataCommand::new()
        .manifest_path(dir.join("host/Cargo.toml"))
        .features(CargoOpt::AllFeatures)
        .other_options(vec!["--offline".into()])
        .exec()
        .unwrap();
    let mut errors = violations(&graph);
    errors.sort();
    assert_eq!(
        errors,
        [
            "khor-session-host -> adapter -> gpui_platform",
            "khor-session-host -> adapter -> iroh",
        ]
    );
}

#[test]
fn each_role_keeps_its_own_boundary() {
    let mobile = profile("khor-mobile-transport").unwrap();
    assert!(!mobile.forbids("iroh"));
    assert!(mobile.forbids("gpui"));
    assert!(profile("khor-mobile").unwrap().forbids("iroh"));
    assert!(profile("khor-mobile-ffi").unwrap().forbids("iroh"));
    let network = profile("khor-network").unwrap();
    let host = profile("khor-session-host").unwrap();
    let desktop = profile("khor-desktop").unwrap();
    assert!(!desktop.forbids("gpui"));
    assert!(!desktop.forbids("tauri-winrt-notification"));
    assert!(desktop.forbids("tauri"));
    assert!(desktop.forbids("tauri-runtime"));
    assert!(desktop.forbids("wry"));
    assert!(network.forbids("tauri-winrt-notification"));
    assert!(!network.forbids("iroh"));
    assert!(network.forbids("zed-editor"));
    assert!(host.forbids("khor-runtime"));
    assert!(host.forbids("khor-host"));
    assert!(!host.forbids("khor-protocol"));
    assert!(profile("khor-workbench").unwrap().forbids("noq"));
}
