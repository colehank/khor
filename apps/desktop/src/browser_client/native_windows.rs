//! Explicit hardware acceptance, excluded from ordinary headless test runs.
use super::*;
use tokio::io::AsyncReadExt;

fn owned_helpers(root: &std::path::Path) -> Vec<(u32, u64)> {
    let output = std::process::Command::new("ps")
        .args(["-axo", "pid=,ppid=,rss=,command="])
        .output()
        .unwrap();
    assert!(output.status.success());
    let marker = root.to_str().unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let parent: u32 = fields.next()?.parse().ok()?;
            let rss = fields.next()?.parse().ok()?;
            let executable = fields.next()?;
            (parent == std::process::id()
                && executable.starts_with(marker)
                && executable.ends_with("/Browser.app/Contents/MacOS/khor-browser"))
            .then_some((pid, rss))
        })
        .collect()
}

#[tokio::test]
#[ignore = "opens four owned native WebKit windows; run alone on an unlocked macOS build machine"]
async fn four_real_windows_are_bounded_and_drop_reclaims_helpers_and_profiles() {
    let _serial = VIEWS_TEST.lock().await;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(owned_helpers(root.path()).is_empty());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests = std::sync::Arc::new(AtomicUsize::new(0));
    let observed = requests.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                assert!(head.len() < 8192);
                head.push(stream.read_u8().await.unwrap());
            }
            assert!(head.starts_with(b"GET /marker HTTP/1.1\r\n"));
            observed.fetch_add(1, Ordering::AcqRel);
            let body = b"<html><body>isolated four window marker</body></html>";
            stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
        }
    });
    let configuration = || Configuration {
        url: format!("http://{address}/marker"),
        selection: Selection::Local,
        data: root.path().join("unused-host"),
        cache: root.path().to_path_buf(),
        helper: Renderer::Bundled,
    };
    let clients: Vec<_> = (0..4)
        .map(|_| BrowserClient::open(configuration()).unwrap())
        .collect();
    assert!(matches!(
        BrowserClient::open(configuration()),
        Err("browser view capacity")
    ));
    let mut peak_helper_rss_kib = 0;
    let mut samples = 0;
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let helpers = owned_helpers(root.path());
            peak_helper_rss_kib =
                peak_helper_rss_kib.max(helpers.iter().map(|(_, rss)| rss).sum::<u64>());
            samples += 1;
            if clients
                .iter()
                .all(|client| client.observe().borrow().content == Content::Ready)
            {
                assert_eq!(helpers.len(), 4);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(requests.load(Ordering::Acquire), 4);
    let running = owned_helpers(root.path());
    drop(clients);
    tokio::time::timeout(Duration::from_secs(15), async {
        while VIEWS.load(Ordering::Acquire) != 0 || !owned_helpers(root.path()).is_empty() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert!(!root.path().join("unused-host").exists());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    server.abort();
    let _ = server.await;
    println!(
        "{}",
        json!({"native_helpers_ready":running.len(),"requests":4,"fifth_rejected":true,"helpers_after_close":0,"profiles_after_close":0,"sampled_peak_helper_rss_kib":peak_helper_rss_kib,"samples":samples,"webkit_xpc_memory_attributed":false})
    );
}
