use khor_node::Node;
use std::{
    fs::{self, OpenOptions},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn local_file_views_share_readers_without_constructor_admission() {
    let fixture = Fixture(std::env::temp_dir().join(format!(
        "khor-file-readers-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    )));
    drop(Node::open(fixture.0.clone()).unwrap());
    let workspace = fixture.0.join("workspace");
    fs::create_dir(&workspace).unwrap();
    let path = workspace.join("sample.txt");
    let body = "one local file\n第二行\n";
    fs::write(&path, body).unwrap();
    // Same platform-neutral OS-lock helper as account_registration.rs. Keep
    // constructor admission unavailable for the entire group of actual reads.
    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(fixture.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.lock().unwrap();
    let path = path.to_str().unwrap();
    let workspace = workspace.to_str().unwrap();
    let (listed, stat, text, preview) = tokio::join!(
        khor_gui_core::files::ls(&fixture.0, "", workspace),
        khor_gui_core::files::stat_text(&fixture.0, "", path),
        khor_gui_core::files::read_text(&fixture.0, "", path),
        khor_gui_core::files::preview(&fixture.0, "", path, false),
    );
    let listed = listed.expect("directory view must not initialize a Node");
    assert!(
        listed
            .entries
            .iter()
            .any(|entry| entry.name == "sample.txt")
    );
    assert!(!listed.truncated);
    let stat = stat.expect("file stat must not initialize a Node");
    assert_eq!(stat.total, body.len() as u64);
    let text = text.expect("text view must not initialize a Node");
    assert_eq!(text.text, body);
    assert_eq!(
        text.digest,
        blake3::hash(body.as_bytes()).to_hex().to_string()
    );
    assert!(!text.cut && !text.binary);
    let preview = preview.expect("preview must not initialize a Node");
    assert_eq!(preview.kind, "text");
    assert_eq!(preview.total, body.len() as u64);
    assert!(!preview.cut);
    drop(gate);
}
