//! One exchange's complete request-body-and-FIN transport acknowledgement.
use super::*;
use std::sync::atomic::AtomicU8;

pub struct RequestAck {
    state: AtomicU8,
    changed: tokio::sync::Notify,
}
impl Default for RequestAck {
    fn default() -> Self {
        Self {
            state: AtomicU8::new(0),
            changed: tokio::sync::Notify::new(),
        }
    }
}
impl RequestAck {
    pub fn acknowledged(&self) -> bool {
        self.state.load(Ordering::Acquire) == 2
    }
    pub async fn wait(&self) {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            let _ = notified.as_mut().enable();
            if self.acknowledged() {
                return;
            }
            notified.await;
        }
    }
    pub(super) fn bind(&self) -> Result<()> {
        self.state
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| "request ACK observer already used".into())
    }
    pub(super) fn complete(&self) {
        if self
            .state
            .compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.changed.notify_waiters();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn acknowledgement_is_single_exchange_and_not_a_reusable_permission() {
        let ack = RequestAck::default();
        assert!(!ack.acknowledged());
        ack.bind().unwrap();
        assert!(!ack.acknowledged());
        assert!(ack.bind().is_err());
        ack.complete();
        ack.wait().await;
        assert!(ack.acknowledged());
        assert!(ack.bind().is_err());
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn complete_fin_ack_allows_cancel_before_server_reads_without_request_reset() -> Result<()>
    {
        let directory = tempfile::tempdir()?;
        let a = PrivateStore::initialize(&directory.path().join("a"))?.identity()?;
        let b = PrivateStore::initialize(&directory.path().join("b"))?.identity()?;
        let caller = DirectEndpoint::bind(&a, "127.0.0.1:0".parse()?).await?;
        let serving = DirectEndpoint::bind(&b, "127.0.0.1:0".parse()?).await?;
        let peer_accept = async {
            let incoming = serving
                .incoming()
                .await
                .ok_or("missing synthetic connection")?;
            DirectEndpoint::handshake(incoming).await
        };
        let (client, server) =
            tokio::join!(caller.connect(b.id(), serving.addresses()[0]), peer_accept);
        let client = client?;
        let server = server?;
        assert!(!client.automatic_recovery());
        let ack = RequestAck::default();
        let accepted = async {
            let (send, recv) = server.accept_bi().await?;
            Result::Ok((send, recv))
        };
        let exchange = client.exchange_until_observed(
            b"synthetic complete request",
            64,
            tokio::time::Instant::now() + Duration::from_secs(5),
            false,
            false,
            || async { Ok(()) },
            None,
            false,
            Some(&ack),
        );
        let mut exchange = Box::pin(exchange);
        let (mut send, mut recv) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::select! {biased;
                _=&mut exchange=>panic!("reply completed before synthetic server read"),
                value=accepted=>value,
            }
        })
        .await??;
        tokio::time::timeout(Duration::from_secs(2), async {
            tokio::select! {biased;
                _=&mut exchange=>panic!("reply completed before synthetic server read"),
                _=ack.wait()=>{},
            }
        })
        .await?;
        // Drop the request future explicitly, then only read the server stream.
        // A pinned reference alone would not drop its underlying future.
        drop(exchange);
        let bytes = recv.read_to_end(64).await?;
        assert_eq!(bytes, b"synthetic complete request");
        assert_eq!(server.stats().frame_rx.reset_stream, 0);
        let _ = send.finish();
        client.close(0u32.into(), b"synthetic done");
        caller.close().await;
        serving.close().await;
        Ok(())
    }
}
