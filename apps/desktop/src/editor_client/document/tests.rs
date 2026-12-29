use super::*;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

fn request(action: &str, text: &str) -> Value {
    json!({"action":action,"text":text})
}

fn run(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

#[test]
fn draft_survives_an_external_update_and_only_an_explicit_save_writes() {
    run(async {
        let temp = tempfile::tempdir().unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(temp.path())
                .status()
                .unwrap()
                .success()
        );
        let file = temp.path().join("one.txt");
        std::fs::write(&file, "base").unwrap();
        let mut doc =
            Document::open(Selection::local(temp.path().into(), "one.txt".into()).unwrap())
                .await
                .unwrap();
        assert!(
            doc.apply(&json!({"action":"save","text":"x","target":"elsewhere"}))
                .await
                .is_err()
        );
        std::fs::write(&file, "outside").unwrap();
        let stale = doc.apply(&request("save", "draft")).await.unwrap();
        assert_eq!(stale["conflict"], "outside");
        assert_eq!(stale["text"], "draft");
        let keep = doc.apply(&request("keep", "draft")).await.unwrap();
        assert_eq!(keep["dirty"], true);
        assert_eq!(doc.view.buffer().base(), "outside");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "outside");
        assert_eq!(
            doc.apply(&request("save", "draft")).await.unwrap()["state"],
            "saved"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "draft");
        std::fs::write(&file, "outside again").unwrap();
        let next = doc.apply(&request("refresh", "new draft")).await.unwrap();
        assert_eq!(next["conflict"], "outside again");
        let accepted = doc.apply(&request("accept", "new draft")).await.unwrap();
        assert_eq!(accepted["text"], "outside again");
        assert_eq!(accepted["dirty"], false);
        assert!(doc.close().await);
    });
}

async fn step(root: &Path, name: &str) {
    println!("waiting {name}");
    let ready = root.join(format!("{name}.ready"));
    std::fs::File::create_new(&ready).unwrap();
    let completed = root.join(format!("{name}.done"));
    tokio::time::timeout(Duration::from_secs(60), async {
        while !completed.exists() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("executor control did not resume the test");
}

/// See tests/editor/README.md. Only a disposable publisher, synthetic files
/// and a fresh test client identity are permitted for this ignored check.
#[test]
#[ignore = "requires a second device and explicit synthetic executor actions"]
fn peer_workspace_lifecycle() {
    run(async {
        let root =
            PathBuf::from(std::env::var_os("KHOR_EDITOR_TEST_ROOT").expect("private peer lab"));
        khor_protocol::check_private_dir(&root).unwrap();
        let catalog: Value =
            serde_json::from_slice(&std::fs::read(root.join("catalog.json")).unwrap()).unwrap();
        assert_eq!(catalog["sources_confirmed"], true);
        let entries = catalog["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry["kind"], "workspace");
        assert_eq!(entry["capability"], "edit");
        assert_eq!(entry["resource"], "repo");
        assert_eq!(entry["availability"], "available");
        assert_eq!(entry["node"], catalog["node"]);
        let selection = Selection {
            owner: Owner::Remote {
                identity: root.join("identity"),
                network: Some(root.join("network.json")),
                bind: Address::Relay,
                hint: Address::Relay,
            },
            target: DocumentTarget::new(
                entry["node"].as_str().unwrap().into(),
                "repo/one.txt".into(),
                entry["generation"].as_str().unwrap().into(),
            )
            .unwrap(),
        };
        let opened = Instant::now();
        let mut doc = Document::open(selection.clone()).await.unwrap();
        assert_eq!(
            doc.view.buffer().content(),
            "界面验收\nkhor-editor-sample\n"
        );
        println!("open_ms={}", opened.elapsed().as_millis());
        step(&root, "change").await;
        let start = Instant::now();
        let stale = doc.apply(&request("save", "draft\n")).await.unwrap();
        assert_eq!(stale["conflict"], "outside\n");
        assert_eq!(stale["text"], "draft\n");
        println!("conflict_ms={}", start.elapsed().as_millis());
        let retained = doc.apply(&request("keep", "draft\n")).await.unwrap();
        assert_eq!(retained["dirty"], true);
        step(&root, "verify").await;
        let start = Instant::now();
        assert_eq!(
            doc.apply(&request("save", "draft\n")).await.unwrap()["state"],
            "saved"
        );
        println!("save_ms={}", start.elapsed().as_millis());
        let start = Instant::now();
        let diff = doc.apply(&request("diff", "draft\n")).await.unwrap();
        let patch = diff["patch"].as_str().unwrap();
        assert!(patch.contains("+draft"));
        println!("diff_ms={}", start.elapsed().as_millis());
        std::fs::File::create_new(root.join("owner.patch"))
            .unwrap()
            .write_all(patch.as_bytes())
            .unwrap();
        step(&root, "revoke").await;
        assert!(!doc.check().await);
        assert!(doc.apply(&request("save", "unauthorized")).await.is_err());
        assert_eq!(doc.view.buffer().content(), "unauthorized");
        let _ = doc.close().await;
        println!("revoke_denied=true");
        assert!(Document::open(selection.clone()).await.is_err());
        step(&root, "grant").await;
        let mut doc = Document::open(selection).await.unwrap();
        assert_eq!(doc.view.buffer().content(), "draft\n");
        step(&root, "disconnect").await;
        assert!(doc.apply(&request("save", "unconfirmed")).await.is_err());
        assert_eq!(doc.view.buffer().content(), "unconfirmed");
        let _ = doc.close().await;
        println!("disconnected_draft_preserved=true");
    });
}
