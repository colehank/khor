//! One explicit grant mutation, with one absolute confirmation budget and no retry.
use super::*;

impl PeerHost {
    pub(in crate::peer::routing) async fn grant_exit_remote(
        &self,
        id: &str,
        executor: DeviceId,
        actor: DeviceId,
        ttl: u64,
        deadline: tokio::time::Instant,
    ) -> Result<()> {
        let host = self.clone();
        let resource = id.to_owned();
        let selection = self
            .routing_blocking(move || host.exit_admin_selection(&resource, executor, actor))
            .await?;
        let directory = self.routing_root()?.to_path_buf();
        let prepared = tokio::time::timeout_at(deadline, async {
            let check = directory.clone();
            let expected_epoch = selection.epoch.clone();
            let (path, before) = self
                .routing_blocking(move || {
                    let path = Address::resolve(&check, &expected_epoch)?;
                    let metadata = socket(&path)?;
                    Ok((path, metadata))
                })
                .await?;
            let mut stream = UnixStream::connect(&path).await?;
            if stream.peer_cred()?.uid() != before.uid() {
                return error("exit owner UID changed");
            }
            let after = self.routing_blocking(move || socket(&path)).await?;
            if before.dev() != after.dev() || before.ino() != after.ino() {
                return error("exit owner socket changed");
            }
            send(
                &mut stream,
                &Hello {
                    version: VERSION,
                    epoch: selection.epoch.clone(),
                },
            )
            .await?;
            let reply: Reply = receive(&mut stream).await?;
            if !reply.matches(&selection.epoch, Stage::Ready) {
                return error("exit owner readiness not confirmed");
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(stream)
        })
        .await;
        let mut stream = match prepared {
            Ok(Ok(stream)) => stream,
            _ => {
                // Legacy/unreachable owner: withdrawing persistent permission is
                // still useful, but never represents confirmed flow termination.
                if ttl == 0 && tokio::time::Instant::now() < deadline {
                    let host = self.clone();
                    let resource = id.to_owned();
                    let epoch = selection.epoch.clone();
                    let generation = selection.generation.clone();
                    let persisted = tokio::time::timeout_at(
                        deadline,
                        self.routing_blocking(move || {
                            host.grant_route_exit_at(
                                &resource,
                                executor,
                                actor,
                                0,
                                Some((&epoch, &generation)),
                            )
                        }),
                    )
                    .await;
                    if matches!(persisted, Ok(Ok(()))) {
                        return error(
                            "persistent exit revocation saved; active flows unconfirmed; upgrade or restart the owner with matching khor-route",
                        );
                    }
                }
                return error(
                    "exit owner unavailable or incompatible; upgrade or restart matching owner; check TMPDIR length; grant completion unconfirmed",
                );
            }
        };
        let host = self.clone();
        let resource = id.to_owned();
        let epoch = selection.epoch.clone();
        let generation = selection.generation.clone();
        self.routing_blocking(move || {
            host.grant_route_exit_at(&resource, executor, actor, ttl, Some((&epoch, &generation)))
        })
        .await?;
        send(&mut stream, &selection).await?;
        let reply: Reply = receive(&mut stream).await?;
        if !reply.matches(&selection.epoch, Stage::Retired) {
            return error("exit retirement unconfirmed");
        }
        Ok(())
    }
}
