use super::*;
use std::os::unix::fs::PermissionsExt;
use tokio::io::AsyncWriteExt;

#[tokio::test]
async fn cancelled_record_keeps_prefix_and_oversize_is_rejected() {
    let (mut writer, reader) = tokio::io::duplex(32768);
    let mut records = Records::new(BufReader::new(reader));
    writer.write_all(b"{\"ticket\":\"ori").await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(20), records.next())
            .await
            .is_err()
    );
    writer.write_all(b"ginal\"}\n").await.unwrap();
    assert_eq!(records.next().await.unwrap()["ticket"], "original");
    writer.write_all(&vec![b'x'; 16385]).await.unwrap();
    assert_eq!(
        records.next().await.unwrap_err(),
        "renderer record too large"
    );
    let (mut writer, _reader) = tokio::io::duplex(1);
    let (close, mut done) = oneshot::channel();
    close.send(()).unwrap();
    assert_eq!(
        send(&mut writer, &json!({"private":"not logged"}), &mut done).await,
        Err("closed")
    );
}

#[tokio::test]
async fn helper_exit_keeps_choice_until_explicit_retry_and_drop_reaps_all_helpers() {
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let helper = root.path().join("renderer.py");
    std::fs::write(&helper, r#"#!/usr/bin/env python3
import json, os, sys
for line in sys.stdin:
    c = json.loads(line)
    if c['action'] == 'transport_lost': continue
    if c['action'] == 'mount':
        with open(os.path.join(os.path.dirname(__file__), 'starts'), 'a') as f: f.write(str(os.getpid())+'\n')
    if 'crash' in c.get('url', ''): sys.exit(2)
    print(json.dumps(dict(event='location', ticket=c['ticket'], url=c['url'])), flush=True)
    print(json.dumps(dict(event='loaded', ticket=c['ticket'])), flush=True)
"#).unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = || Configuration {
        url: "http://fixture.test/crash".into(),
        selection: Selection::Local,
        data: root.path().join("unused"),
        cache: root.path().into(),
        helper: helper.clone(),
    };
    let client = BrowserClient::start(config()).unwrap();
    let mut state = client.observe();
    async fn wait(state: &mut watch::Receiver<State>, predicate: impl Fn(&State) -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if predicate(&state.borrow()) {
                    break;
                }
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
    }
    wait(&mut state, |s| {
        s.problem == Some(Problem::RendererUnavailable)
    })
    .await;
    let starts = root.path().join("starts");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        std::fs::read_to_string(&starts).unwrap().lines().count(),
        1,
        "no automatic renderer restart or navigation"
    );
    client
        .command(Command::Navigate("http://fixture.test/ready".into()))
        .unwrap();
    wait(&mut state, |s| s.content == Content::Ready).await;
    assert_eq!(state.borrow().url, "http://fixture.test/ready");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 2);
    let extra: Vec<_> = (0..3)
        .map(|_| BrowserClient::start(config()).unwrap())
        .collect();
    assert!(BrowserClient::start(config()).is_err());
    drop(extra);
    drop(client);
    tokio::time::timeout(Duration::from_secs(10), async {
        while VIEWS.load(Ordering::Acquire) != 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    for pid in std::fs::read_to_string(&starts).unwrap().lines() {
        #[cfg(target_os = "linux")]
        assert!(
            !std::path::Path::new(&format!("/proc/{pid}")).exists(),
            "helper must be reaped before view capacity is released"
        );
    }
    assert!(
        !root.path().join("unused").exists(),
        "local rendering never starts a Host"
    );
    assert!(
        same_origin(
            "http://other.test/",
            &parsed("http://fixture.test/").unwrap(),
            true
        )
        .is_err()
    );
}
