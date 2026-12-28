//! Offline Khor CLI and local package boundary.
//!
//! Package and helper commands operate only on a caller-selected local
//! catalog. They never fetch a package, load a dynamic library, or publish a
//! network service. The existing `demo` command remains an in-memory smoke
//! test.

use khor_host::{
    Host, Node,
    package::{Catalog, HelperOutput, HelperPolicy, SandboxRequirement},
};
use khor_text_stats::TextStats;
use khor_workbench::Task;
use serde::Serialize;
use serde_json::json;
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const USAGE: &str = "usage: khor-cli [--root PATH] demo [text]\n       khor-cli [--root PATH] package install MANIFEST.json|PACKAGE_DIR\n       khor-cli [--root PATH] package upgrade MANIFEST.json|PACKAGE_DIR\n       khor-cli [--root PATH] package uninstall PACKAGE_ID\n       khor-cli [--root PATH] package list\n       khor-cli [--root PATH] helper install PACKAGE_ID HELPER.json\n       khor-cli [--root PATH] helper inspect PACKAGE_ID\n       khor-cli [--root PATH] helper revoke PACKAGE_ID\n       khor-cli [--root PATH] helper run PACKAGE_ID REQUEST.json [--sandbox-required] [--allow PERMISSION] [--timeout-ms N] [--max-output-bytes N] [--max-memory-bytes N]";
const MAX_CLI_REQUEST_BYTES: usize = 256 * 1024;

fn main() -> Result<(), String> {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    let root = take_root(&mut args)?;
    match args.first().map(String::as_str) {
        Some("demo") => run_demo(&args[1..]),
        Some("package") | Some("plugin") => run_package(&args[1..], &Catalog::at(root)),
        Some("helper") => run_helper(&args[1..], &Catalog::at(root)),
        _ => Err(USAGE.into()),
    }
}

fn run_demo(args: &[String]) -> Result<(), String> {
    let input = match args {
        [] => "Hello, Khor!".to_owned(),
        [input] => input.clone(),
        _ => return Err(USAGE.into()),
    };

    let mut host = Host::default();
    let mut node = Node::new("demo-node");
    let scope = node
        .register::<TextStats>("document")
        .ok_or("duplicate capability")?;
    if !node.grant(
        "demo-user",
        &scope,
        SystemTime::now() + Duration::from_secs(60),
    ) {
        return Err("cannot grant the demo capability".into());
    }
    host.attach(node).map_err(|_| "duplicate node")?;

    let client = host.client("demo-user");
    let task = Task {
        goal: "Measure text".into(),
        capability: scope.capability,
        input,
    };
    let result = task
        .run(&client.discover(), None, &client)
        .map_err(|err| format!("task failed: {err:?}"))?;
    println!(
        "{} @ {}/{} → {}",
        result.goal, result.source.node, result.source.resource, result.content
    );
    Ok(())
}

fn run_package(args: &[String], catalog: &Catalog) -> Result<(), String> {
    match (args.first().map(String::as_str), args.get(1), args.len()) {
        (Some("install"), Some(manifest), 2) => {
            let source = Path::new(manifest);
            let package = catalog
                .install_source(source)
                .map_err(|error| format!("package install failed: {error:?}"))?;
            print_json(&package)
        }
        (Some("upgrade"), Some(manifest), 2) => {
            let source = Path::new(manifest);
            let package = catalog
                .upgrade_source(source)
                .map_err(|error| format!("package upgrade failed: {error:?}"))?;
            print_json(&package)
        }
        (Some("uninstall"), Some(id), 2) => {
            let removed = catalog
                .uninstall(id)
                .map_err(|error| format!("package uninstall failed: {error:?}"))?;
            print_json(&json!({ "id": id, "removed": removed }))
        }
        (Some("list"), _, 1) => {
            let packages = catalog
                .discover()
                .map_err(|error| format!("package list failed: {error:?}"))?;
            print_json(&packages)
        }
        _ => Err(USAGE.into()),
    }
}

fn run_helper(args: &[String], catalog: &Catalog) -> Result<(), String> {
    match (args.first().map(String::as_str), args.get(1), args.get(2)) {
        (Some("install"), Some(id), Some(manifest)) if args.len() == 3 => {
            let helper = catalog
                .install_helper_manifest_file(id, manifest)
                .map_err(|error| format!("helper install failed: {error:?}"))?;
            print_json(&helper)
        }
        (Some("inspect"), Some(id), None) if args.len() == 2 => {
            let helper = catalog
                .read_helper_manifest(id)
                .map_err(|error| format!("helper inspect failed: {error:?}"))?
                .ok_or_else(|| "helper inspect failed: no helper manifest".to_owned())?;
            print_json(&helper)
        }
        (Some("revoke"), Some(id), None) if args.len() == 2 => {
            let revoked = catalog
                .revoke_helper(id)
                .map_err(|error| format!("helper revoke failed: {error:?}"))?;
            print_json(&json!({ "id": id, "revoked": revoked }))
        }
        (Some("run"), Some(id), Some(request)) if args.len() >= 3 => {
            let policy = parse_policy(&args[3..])?;
            let request = read_request(request)?;
            let output = catalog
                .run_helper(id, request, policy)
                .map_err(|error| format!("helper run failed: {error:?}"))?;
            print_helper_output(&output)
        }
        _ => Err(USAGE.into()),
    }
}

fn parse_policy(args: &[String]) -> Result<HelperPolicy, String> {
    let mut policy = HelperPolicy::default();
    let mut index = 0;
    while index < args.len() {
        let name = args[index].as_str();
        if name == "--sandbox-required" {
            policy.sandbox = SandboxRequirement::Required;
            index += 1;
            continue;
        }
        let value = args
            .get(index + 1)
            .filter(|value| *value != "--sandbox-required")
            .ok_or_else(|| format!("missing value for {name}"))?;
        match name {
            "--allow" => {
                policy.allowed_permissions.insert(value.clone());
            }
            "--timeout-ms" => {
                policy.timeout = Duration::from_millis(parse_u64(name, value)?);
            }
            "--max-output-bytes" => {
                policy.max_output_bytes = parse_usize(name, value)?;
            }
            "--max-memory-bytes" => {
                policy.max_memory_bytes = parse_u64(name, value)?;
            }
            _ => return Err(format!("unknown helper run option: {name}\n{USAGE}")),
        }
        index += 2;
    }
    Ok(policy)
}

fn read_request(value: &str) -> Result<serde_json::Value, String> {
    let path = value.strip_prefix('@');
    let bytes = match path {
        Some(path) => {
            let metadata = fs::symlink_metadata(path)
                .map_err(|error| format!("read request metadata: {error}"))?;
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err("request source must be a regular, non-symlink file".into());
            }
            if metadata.len() > MAX_CLI_REQUEST_BYTES as u64 {
                return Err("request exceeds the 256 KiB CLI limit".into());
            }
            fs::read(path).map_err(|error| format!("read request: {error}"))?
        }
        None => value.as_bytes().to_vec(),
    };
    if bytes.len() > MAX_CLI_REQUEST_BYTES {
        return Err("request exceeds the 256 KiB CLI limit".into());
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("invalid request JSON: {error}"))
}

fn print_helper_output(output: &HelperOutput) -> Result<(), String> {
    print_json(&json!({
        "response": output.response,
        "stderr": String::from_utf8_lossy(&output.stderr),
        "exit_code": output.exit_code,
    }))
}

fn print_json<T: Serialize>(value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    println!("{text}");
    Ok(())
}

fn parse_u64(name: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|error| format!("invalid {name} value {value:?}: {error}"))
}

fn parse_usize(name: &str, value: &str) -> Result<usize, String> {
    value
        .parse()
        .map_err(|error| format!("invalid {name} value {value:?}: {error}"))
}

fn take_root(args: &mut Vec<String>) -> Result<PathBuf, String> {
    let mut root = default_root();
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--root" {
            let value = args
                .get(index + 1)
                .filter(|value| *value != "--sandbox-required")
                .ok_or_else(|| "--root requires a path".to_owned())?;
            root = PathBuf::from(value);
            args.drain(index..=index + 1);
            continue;
        }
        if let Some(value) = args[index].strip_prefix("--root=") {
            if value.is_empty() {
                return Err("--root requires a path".into());
            }
            root = PathBuf::from(value);
            args.remove(index);
            continue;
        }
        index += 1;
    }
    Ok(root)
}

fn default_root() -> PathBuf {
    if let Some(root) = env::var_os("KHOR_PACKAGE_ROOT") {
        return PathBuf::from(root);
    }
    env::var_os("HOME")
        .map(|home| Path::new(&home).join(".khor/packages"))
        .unwrap_or_else(|| PathBuf::from(".khor/packages"))
}
