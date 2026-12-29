//! Independent real two-origin pool control; single-Relay red samples stay intact.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated_prefix.py owned namespace and UDP gate"]
async fn same_native_pool_endpoint_crosses_families_without_redial() -> super::Result<()> {
    super::dual_stack::run(true).await
}

use super::*;
use std::sync::atomic::AtomicBool;
use tokio::sync::Notify;

// The transport's permission callback is a reauthorization barrier, not the
// Host's initial authorization. Exercise each real boundary separately.
pub(super) async fn permission_controls(
    connection: &mut OpenedConnection,
    received: &AtomicU64,
    dispatches: &AtomicU64,
    held: &Notify,
    delivered: &Notify,
    directory: &std::path::Path,
) -> Result<serde_json::Value> {
    let before = received.load(Ordering::Acquire);
    let dispatched = dispatches.load(Ordering::Acquire);
    {
        let live = AtomicBool::new(true);
        let exchange = connection.exchange_until(
            b"held",
            128,
            tokio::time::Instant::now() + Duration::from_secs(5),
            true,
            true,
            || async {
                if live.load(Ordering::Acquire) {
                    Ok(())
                } else {
                    error("owned reply permission revoked")
                }
            },
        );
        tokio::pin!(exchange);
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                std::future::poll_fn(|cx| {
                    assert!(std::future::Future::poll(exchange.as_mut(), cx).is_pending());
                    std::task::Poll::Ready(())
                })
                .await;
                if dispatches.load(Ordering::Acquire) == dispatched + 1 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        // Stop polling after dispatch. The actual send ACK establishes that the
        // response is ready before permission is removed, as in the existing race.
        held.notify_one();
        tokio::time::timeout(Duration::from_secs(1), delivered.notified()).await?;
        live.store(false, Ordering::Release);
        if exchange.await.is_ok() {
            return error("ready pool reply bypassed permission");
        }
        if received.load(Ordering::Acquire) != before + 1
            || dispatches.load(Ordering::Acquire) != dispatched + 1
        {
            return error("pool permission control replayed its one original request");
        }
    }
    // A real allowed-route mismatch is checked by wire() before opening a stream.
    // This is a transport policy control, never a claim about a revoked user grant.
    let profile = directory.join("denied-route.json");
    std::fs::write(
        &profile,
        serde_json::to_vec(&serde_json::json!({
            "mode":"relay_only","relay_url":"http://127.0.0.1:1/"
        }))?,
    )?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o600))?;
    let denied = NetworkConfig::load(&profile)?;
    let original = std::mem::replace(&mut connection.config, denied);
    let policy_rejected = connection.check_policy().is_err();
    let refused = connection
        .exchange_until(
            b"must-not-dispatch-under-denied-policy",
            128,
            tokio::time::Instant::now() + Duration::from_secs(5),
            true,
            true,
            || async { Ok(()) },
        )
        .await;
    connection.config = original;
    if !policy_rejected || refused.is_ok() || received.load(Ordering::Acquire) != before + 1 {
        return error("disallowed pool route dispatched a request");
    }
    Ok(
        serde_json::json!({"reply_control_requests":1,"reply_control_dispatches":1,
        "reply_delivery_denied":true,"policy_control_requests":0,"policy_precheck_denied":true,
        "user_grant_revocation":"separate_host_client_control"}),
    )
}
