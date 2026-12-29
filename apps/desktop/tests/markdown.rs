//! Invoked by tests/plugins/desktop.py with a fresh real Unix PTY.
#![cfg(all(unix, feature = "markdown-export"))]
#[path = "markdown/pressure.rs"]
mod pressure;

use khor_desktop::{
    local_sessions::{
        LocalSessions,
        markdown::{Lifetime, Lines, Package},
    },
    text_output,
};
use khor_host::package::Catalog;
use std::{env, fs, path::PathBuf};

#[test]
#[ignore = "requires an isolated lab via tests/plugins/desktop.py"]
fn markdown_live_session() {
    let base = PathBuf::from(env::var_os("KHOR_MARKDOWN_LAB").unwrap());
    let owner = LocalSessions::open(&base.join("runtime")).unwrap();
    let handle = owner
        .attach(&env::var("KHOR_MARKDOWN_ID").unwrap())
        .unwrap();
    let root = base.join("catalog");
    khor_protocol::private_dir(&root).unwrap();
    let catalog = Catalog::at(&root);
    catalog.install_source(base.join("package")).unwrap();
    let config = Package::trusted_local(root, &env::var("KHOR_MARKDOWN_DIGEST").unwrap()).unwrap();
    let output = handle.read(0).unwrap();
    let text = text_output::project(&output.bytes);
    let mut lines = Lines::snapshot(&text);
    let line = (0..lines.count())
        .find(|index| lines.row(*index) == Some("EXPORT-THIS"))
        .unwrap();
    lines.select(line);
    assert!(text.contains("NEVER-EXPORT"));
    let destination = base.join("approved.md");
    let render = |ticket: &Lifetime| {
        ticket
            .bind(handle.clone(), config.clone())
            .authorize()
            .unwrap()
            .preview(&lines)
            .unwrap()
    };
    let cancelled = Lifetime::default();
    let (doc, _) = render(&cancelled);
    drop(cancelled);
    assert!(doc.save_new(&destination).is_err());

    // Taking then releasing controller authority invalidates the old preview.
    let held = Lifetime::default();
    let (doc, _) = render(&held);
    let intent = handle
        .prepare_controller(&handle.terminal_info().unwrap())
        .unwrap();
    let controller = handle.acquire_controller(&intent).unwrap();
    assert!(
        Lifetime::default()
            .bind(handle.clone(), config.clone())
            .authorize()
            .is_err()
    );
    handle.release_controller(&controller).unwrap();
    assert!(doc.save_new(&destination).is_err());
    assert!(!destination.exists());

    let fresh = Lifetime::default();
    let (doc, preview) = render(&fresh);
    assert_eq!(preview, "# Khor export\n\n````\nEXPORT-THIS\n````\n");
    doc.save_new(&destination).unwrap();
    assert_eq!(fs::read_to_string(&destination).unwrap(), preview);
    let final_action = Lifetime::default();
    let (doc, _) = render(&final_action);
    assert!(catalog.revoke_helper("markdown.export").unwrap());
    assert!(doc.save_new(&base.join("revoked.md")).is_err());
    assert!(!base.join("revoked.md").exists());
    assert!(catalog.uninstall("markdown.export").unwrap());
    if let Ok(digest) = env::var("KHOR_MARKDOWN_FAULT_DIGEST") {
        pressure::verify(&base, &handle, &lines, &digest);
    }
}
