//! Explicit hardware acceptance, excluded from ordinary headless test runs.
use super::*;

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
    let mut site = super::native_site::Site::bind().await;
    let address = site.address;
    let idle = tokio::net::TcpStream::connect(address).await.unwrap();
    site.wait_accepted(1).await;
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
    let ready = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let helpers = owned_helpers(root.path());
            peak_helper_rss_kib =
                peak_helper_rss_kib.max(helpers.iter().map(|(_, rss)| rss).sum::<u64>());
            samples += 1;
            if samples % 40 == 1 {
                println!("{}", json!({"site":site.snapshot(),"content":clients.iter().map(|client| format!("{:?}",client.observe().borrow().content)).collect::<Vec<_>>(),"helpers":helpers.len()}));
            }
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
    .await;
    println!(
        "{}",
        json!({"site":site.snapshot(),"content":clients.iter().map(|client| format!("{:?}",client.observe().borrow().content)).collect::<Vec<_>>() })
    );
    assert!(ready.is_ok(), "four native windows did not become Ready");
    assert_eq!(site.requests(), 4);
    assert_eq!(site.responses(), 4);
    drop(idle);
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
    site.stop().await;
    println!(
        "{}",
        json!({"native_helpers_ready":running.len(),"requests":4,"fifth_rejected":true,"helpers_after_close":0,"profiles_after_close":0,"sampled_peak_helper_rss_kib":peak_helper_rss_kib,"samples":samples,"webkit_xpc_memory_attributed":false})
    );
}
