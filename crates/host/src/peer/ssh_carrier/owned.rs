//! One owner task retires on actual IO end, fixed expiry or explicit cancellation.
//! Shared capacity is released only after actual child wait and endpoint cleanup.
use super::*;
struct Running {
    cancel: tokio::sync::oneshot::Sender<()>,
    ended: tokio::sync::watch::Receiver<bool>,
    retired: tokio::sync::oneshot::Receiver<()>,
}
struct Resources {
    endpoint: Option<Arc<CarrierEndpoint>>,
    attachment: Option<Attachment>,
    slot: Option<khor_network::p2p::RecordLock>,
    child: Option<tokio::process::Child>,
}
impl Resources {
    async fn finish(mut self, done: tokio::sync::oneshot::Sender<()>) {
        let mut clean = true;
        if let Some(child) = self.child.as_mut() {
            let _ = child.start_kill();
        }
        if let Some(attachment) = self.attachment.take() {
            let _ = attachment.close().await;
        }
        if let Some(endpoint) = self.endpoint.take() {
            clean &= endpoint.finish_close().await.is_ok();
        }
        if let Some(mut child) = self.child.take() {
            clean &= child.wait().await.is_ok();
        }
        if clean {
            drop(self.slot.take());
            let _ = done.send(());
        } else {
            std::future::pending::<()>().await;
            drop(self.slot.take());
        }
    }
}
pub(super) struct Owned {
    pub(super) endpoint: Option<Arc<CarrierEndpoint>>,
    pub(super) attachment: Option<Attachment>,
    pub(super) slot: Option<khor_network::p2p::RecordLock>,
    child: Option<tokio::process::Child>,
    running: Option<Running>,
}
impl Owned {
    pub(super) fn new(endpoint: Arc<CarrierEndpoint>, slot: khor_network::p2p::RecordLock) -> Self {
        Self {
            endpoint: Some(endpoint),
            attachment: None,
            slot: Some(slot),
            child: None,
            running: None,
        }
    }
    pub(super) fn starting(child: Option<tokio::process::Child>) -> Self {
        Self {
            endpoint: None,
            attachment: None,
            slot: None,
            child,
            running: None,
        }
    }
    fn take(&mut self) -> Resources {
        Resources {
            endpoint: self.endpoint.take(),
            attachment: self.attachment.take(),
            slot: self.slot.take(),
            child: self.child.take(),
        }
    }
    pub(super) fn arm(&mut self, until: Instant) -> Result<()> {
        if self.running.is_some()
            || self.endpoint.is_none()
            || self.attachment.is_none()
            || self.slot.is_none()
            || Instant::now() >= until
        {
            return error("SSH carrier owner cannot arm or renew");
        }
        let mut resources = self.take();
        let (cancel, stopped) = tokio::sync::oneshot::channel();
        let (ended, observed) = tokio::sync::watch::channel(false);
        let (done, retired) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            tokio::select! {
                _=stopped=>{},
                _=tokio::time::sleep_until(until.into())=>{},
                _=async {resources.attachment.as_mut().unwrap().closed().await}=>{},
            }
            // Failure notification is separate from actual retirement evidence.
            // Dropping a caller/observer cannot cancel this bounded owner job.
            let _ = ended.send(true);
            resources.finish(done).await;
        });
        self.running = Some(Running {
            cancel,
            ended: observed,
            retired,
        });
        Ok(())
    }
    pub(super) async fn closed(&mut self) -> std::io::Result<()> {
        if let Some(running) = self.running.as_mut() {
            running
                .ended
                .wait_for(|ended| *ended)
                .await
                .map(|_| ())
                .map_err(|_| std::io::Error::other("SSH owner ended without notification"))
        } else {
            self.attachment
                .as_mut()
                .ok_or_else(|| std::io::Error::other("SSH attachment unavailable"))?
                .closed()
                .await
        }
    }
    pub(super) fn launch(
        mut command: tokio::process::Command,
        slot: khor_network::p2p::RecordLock,
    ) -> Result<(
        Self,
        tokio::process::ChildStdout,
        tokio::process::ChildStdin,
    )> {
        let child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut owned = Self::starting(Some(child));
        owned.slot = Some(slot);
        let (reader, writer) = owned.pipes()?;
        Ok((owned, reader, writer))
    }
    pub(super) fn pipes(
        &mut self,
    ) -> Result<(tokio::process::ChildStdout, tokio::process::ChildStdin)> {
        let child = self.child.as_mut().ok_or("SSH owned child unavailable")?;
        let reader = child.stdout.take().ok_or("SSH stdout unavailable")?;
        let writer = child.stdin.take().ok_or("SSH stdin unavailable")?;
        Ok((reader, writer))
    }
    fn retire(&mut self) -> tokio::sync::oneshot::Receiver<()> {
        if let Some(running) = self.running.take() {
            let _ = running.cancel.send(());
            return running.retired;
        }
        let (done, retired) = tokio::sync::oneshot::channel();
        let resources = self.take();
        tokio::spawn(resources.finish(done));
        retired
    }
    pub(super) async fn close(mut self) -> Result<()> {
        tokio::time::timeout(REQUEST, self.retire()).await??;
        Ok(())
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
            let _ = running.cancel.send(());
        } else if self.slot.is_some() || self.endpoint.is_some() || self.child.is_some() {
            drop(self.retire());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    #[tokio::test]
    async fn cancelled_owned_child_is_reaped_before_shared_slot_is_released() {
        let root = tempfile::tempdir().unwrap();
        let store = PrivateStore::initialize(&root.path().join("peer")).unwrap();
        let mut child = tokio::process::Command::new("/bin/sh")
            .args(["-c", "printf R; read held"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let _stdin = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        tokio::time::timeout(REQUEST, output.read_exact(&mut [0]))
            .await
            .unwrap()
            .unwrap();
        let mut owner = Owned::starting(Some(child));
        owner.slot = Some(store.peer_relay_slot().unwrap());
        let others: Vec<_> = (0..7).map(|_| store.peer_relay_slot().unwrap()).collect();
        assert!(store.peer_relay_slot().is_err());
        // This acknowledgement is sent only after the real Child::wait and
        // endpoint/adapter completion, never because the caller dropped.
        tokio::time::timeout(Duration::from_secs(8), owner.retire())
            .await
            .unwrap()
            .unwrap();
        assert!(store.peer_relay_slot().is_ok());
        drop(others);
    }
}

#[cfg(test)]
mod lease_tests {
    use super::*;
    #[tokio::test]
    async fn expired_lease_returns_shared_slot_even_while_view_handle_is_retained() {
        let root = tempfile::tempdir().unwrap();
        let store = PrivateStore::initialize(&root.path().join("peer")).unwrap();
        let peer = PrivateStore::initialize(&root.path().join("other"))
            .unwrap()
            .identity()
            .unwrap()
            .id();
        let endpoint = Arc::new(
            CarrierEndpoint::bind_ssh(&store.identity().unwrap())
                .await
                .unwrap(),
        );
        let mut owner = Owned::new(endpoint.clone(), store.peer_relay_slot().unwrap());
        let (stream, _held) = tokio::io::duplex(1);
        let (reader, writer) = tokio::io::split(stream);
        let lifetime = Duration::from_millis(50);
        let until = Instant::now() + lifetime;
        owner.attachment = Some(
            endpoint
                .links()
                .attach(peer, None, reader, writer, lifetime)
                .unwrap(),
        );
        owner.arm(until).unwrap();
        assert!(
            owner.arm(until + Duration::from_secs(30)).is_err(),
            "a duplicate owner arm renewed its lease"
        );
        let others: Vec<_> = (0..7).map(|_| store.peer_relay_slot().unwrap()).collect();
        tokio::time::timeout(REQUEST, owner.closed())
            .await
            .unwrap()
            .unwrap();
        let resource_deadline = until + Duration::from_secs(8);
        tokio::time::timeout_at(resource_deadline.into(), async {
            loop {
                assert!(
                    Instant::now() < resource_deadline,
                    "owned-slot observation started after original resource gate"
                );
                match store.peer_relay_slot() {
                    Ok(slot) => {
                        assert!(
                            Instant::now() < resource_deadline,
                            "owned-slot observation completed after original resource gate"
                        );
                        drop(slot);
                        break;
                    }
                    Err(error) if error.to_string() == "device peer relay capacity exhausted" => {
                        tokio::time::sleep(Duration::from_millis(10)).await
                    }
                    Err(error) => panic!("unexpected owned-slot observation error: {error}"),
                }
            }
        })
        .await
        .expect("expired carrier retained its node-wide slot while idle handle survived");
        let replacement = store.peer_relay_slot().unwrap();
        owner.close().await.unwrap();
        let error = store
            .peer_relay_slot()
            .err()
            .expect("late old close released the replacement slot");
        assert_eq!(
            error.to_string(),
            "device peer relay capacity exhausted",
            "late old close unlocked the new slot or observation failed"
        );
        drop(replacement);
        drop(others);
    }
}
