//! Explicit local safe-Read budget; remote Reply and write results are unchanged.
use khor_host::peer::Result;
use std::{
    future::Future,
    time::{Duration, Instant},
};

const BUDGET: Duration = Duration::from_secs(5);
// Local scheduling/output reservation, not a consumer-delivery guarantee.
const PUBLISH_RESERVE: Duration = Duration::from_millis(50);
pub(super) fn deadline(admitted: Instant) -> Instant {
    admitted + BUDGET - PUBLISH_RESERVE
}
pub(super) async fn read<T>(
    admitted: Instant,
    operation: impl Future<Output = Result<T>>,
) -> Result<T> {
    let until: tokio::time::Instant = deadline(admitted).into();
    let expired = || -> Box<dyn std::error::Error + Send + Sync> {
        std::io::Error::new(std::io::ErrorKind::TimedOut, "local Read deadline expired").into()
    };
    if tokio::time::Instant::now() >= until {
        return Err(expired());
    }
    let result = tokio::time::timeout_at(until, operation).await?;
    if tokio::time::Instant::now() >= until {
        return Err(expired());
    }
    result
}
pub(super) fn outcome(
    error: &(dyn std::error::Error + Send + Sync + 'static),
) -> serde_json::Value {
    let cause = if error.is::<tokio::time::error::Elapsed>()
        || error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::TimedOut)
    {
        "deadline"
    } else {
        "carrier_or_local_failure"
    };
    serde_json::json!({"local_read_outcome":{"version":1,"status":"unconfirmed","cause":cause,"remote_result":"unknown","cleanup":"pending"}})
}
#[cfg(feature = "peer-relay")]
pub(super) fn publish(value: serde_json::Value) -> Result<()> {
    use std::io::Write;
    let mut bytes = serde_json::to_vec(&value)?;
    bytes.push(b'\n');
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    output.write_all(&bytes)?;
    output.flush()?;
    Ok(())
}
#[cfg(any(feature = "peer-relay", test))]
pub(super) async fn publish_while_retiring(
    retiring: impl Future<Output = Result<()>> + Send + 'static,
    publish: impl FnOnce() -> Result<()>,
) -> Result<()> {
    // The owned retirement continues on the runtime even if the local stdout
    // consumer applies backpressure. It never changes a remote operation result.
    let retirement = tokio::spawn(retiring);
    let published = publish();
    let retired = retirement.await?;
    published.and(retired)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn now() -> Instant {
        tokio::time::Instant::now().into_std()
    }
    #[test]
    fn publication_reserve_is_inside_original_budget() {
        let admitted = Instant::now();
        assert_eq!(deadline(admitted) - admitted, Duration::from_millis(4950));
    }
    #[tokio::test(start_paused = true)]
    async fn real_read_future_respects_frozen_boundary_samples() {
        for (milliseconds, accepted) in [(4900, true), (4940, true), (4960, false), (5000, false)] {
            let admitted = now();
            let operation = async move {
                tokio::time::sleep_until((admitted + Duration::from_millis(milliseconds)).into())
                    .await;
                Ok(())
            };
            let result = read(admitted, operation).await;
            assert_eq!(result.is_ok(), accepted, "sample={milliseconds}");
        }
    }
    #[tokio::test(start_paused = true)]
    async fn local_failure_publication_does_not_wait_for_retirement() {
        let (release, held) = tokio::sync::oneshot::channel();
        let (published, seen) = tokio::sync::oneshot::channel();
        let operation = tokio::spawn(publish_while_retiring(
            async {
                let _ = held.await;
                Ok(())
            },
            move || {
                let _ = published.send(());
                Ok(())
            },
        ));
        // A held cleanup must not consume the output reservation. The finite
        // watchdog reports red and releases owned cleanup even on the old order.
        let visible = tokio::time::timeout(Duration::from_millis(50), seen)
            .await
            .is_ok();
        let _ = release.send(());
        operation.await.unwrap().unwrap();
        assert!(visible, "local failure was withheld by retirement");
    }
    #[tokio::test(start_paused = true)]
    async fn already_queued_time_is_charged_and_expired_work_is_not_polled() {
        let admitted = now();
        tokio::time::advance(Duration::from_millis(4951)).await;
        let result = read(admitted, async { Ok(()) }).await;
        assert!(result.is_err(), "old queued Read received a new budget");
    }
    #[test]
    fn local_failure_cannot_be_mistaken_for_remote_reply_or_receipt() {
        let value = outcome(&std::io::Error::from(std::io::ErrorKind::BrokenPipe));
        assert!(value.get("ok").is_none());
        assert!(value.get("value").is_none());
        assert_eq!(value["local_read_outcome"]["remote_result"], "unknown");
        assert_eq!(value["local_read_outcome"]["status"], "unconfirmed");
    }
}
