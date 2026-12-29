//! Explicit test-only raw HTTP adapter. No environment proxy, DNS, redirect or POST retry.
use super::*;
use khor_task_store::{EffectOrigin, FixtureTarget};
use tokio::net::TcpStream;
fn target(target: &FixtureTarget, manifest: &Manifest) -> Result<()> {
    if target.selection != manifest.binding.target
        || !target.address.ip().is_loopback()
        || target.address.port() == 0
        || !durable::valid_digest(&target.publisher)
    {
        return Err(durable::Error::Invalid.into());
    }
    Ok(())
}
fn parse(
    bytes: &[u8],
    target: &FixtureTarget,
    manifest: &Manifest,
    decision: &str,
) -> Result<PublicationReceipt> {
    let receipt: PublicationReceipt =
        serde_json::from_slice(bytes).map_err(|_| durable::Error::Corrupt)?;
    receipt.validate(manifest, decision)?;
    if receipt.publisher != target.publisher {
        return Err(durable::Error::Corrupt.into());
    }
    Ok(receipt)
}
pub(super) async fn lookup(
    worker: &super::super::execution::Worker,
    peer: Option<DeviceId>,
    observed: &EffectObservation,
    manifest: &Manifest,
    decision: &str,
) -> Result<Option<PublicationReceipt>> {
    let selected = &observed.origin.target;
    target(selected, manifest)?;
    tokio::time::timeout(REQUEST, async {
        let current = worker
            .effect_observation(peer, manifest.clone(), decision.into())
            .await?;
        if current.access != observed.access || current.authorization != observed.authorization {
            return Err(durable::Error::NotVisible.into());
        }
        let stream = TcpStream::connect(selected.address).await?;
        let (mut sender, driver) =
            hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
        let _driver = ScopedTask(tokio::spawn(driver));
        let current = worker
            .effect_observation(peer, manifest.clone(), decision.into())
            .await?;
        if current.access != observed.access || current.authorization != observed.authorization {
            return Err(durable::Error::NotVisible.into());
        }
        let request = Request::get(format!("/receipt/{}", manifest.binding.operation))
            .header("host", "fixture")
            .header("connection", "close")
            .header("x-khor-fixture", &selected.publisher)
            .body(Full::new(Bytes::new()))?;
        let reply = sender.send_request(request).await?;
        if reply.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if reply.status() != StatusCode::OK {
            return Err(durable::Error::NotReady.into());
        }
        let bytes = Limited::new(reply.into_body(), 4096)
            .collect()
            .await?
            .to_bytes();
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Some(parse(
            &bytes, selected, manifest, decision,
        )?))
    })
    .await?
}
pub(super) async fn publish(
    worker: &super::super::execution::Worker,
    peer: Option<DeviceId>,
    origin: &EffectOrigin,
    authority: &RoutingClient,
    bytes: Vec<u8>,
) -> Result<PublicationReceipt> {
    target(&origin.target, &origin.manifest)?;
    if bytes.len() as u64 != origin.manifest.binding.byte_len
        || durable::digest(&bytes) != origin.manifest.binding.content_digest
    {
        return Err(durable::Error::Invalid.into());
    }
    worker.local_effect_permit(peer, origin).await?;
    let trace = Trace::new(&origin.manifest, "publisher.connect.start");
    let stream = tokio::time::timeout(REQUEST, TcpStream::connect(origin.target.address)).await??;
    trace.at("publisher.connect.complete");
    let (mut sender, driver) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    let _driver = ScopedTask(tokio::spawn(driver));
    let request = Request::post("/publish")
        .header("host", "fixture")
        .header("connection", "close")
        .header("content-type", "application/octet-stream")
        .header("x-khor-fixture", &origin.target.publisher)
        .header("x-khor-operation", &origin.manifest.binding.operation)
        .header("x-khor-manifest", &origin.manifest.id)
        .header("x-khor-approval", &origin.decision)
        .header(
            "x-khor-content-sha256",
            &origin.manifest.binding.content_digest,
        )
        .body(Full::new(Bytes::from(bytes)))?;
    trace.at("publisher.source_permit.start");
    let remote = async {
        worker
            .remote_permit(authority, &origin.manifest, &origin.decision, false)
            .await?;
        trace.at("publisher.source_permit.complete");
        Ok(())
    };
    remote_then_local(worker, peer, origin, remote).await?;
    let exchange = async {
        // The request is already built: no logging or network wait separates the
        // final local permission check from handing this one request to Hyper.
        let reply = sender.send_request(request).await?;
        trace.at("publisher.response_headers");
        if reply.status() != StatusCode::OK && reply.status() != StatusCode::CREATED {
            return Err(durable::Error::NotReady.into());
        }
        let bytes = Limited::new(reply.into_body(), 4096)
            .collect()
            .await?
            .to_bytes();
        parse(&bytes, &origin.target, &origin.manifest, &origin.decision)
    };
    tokio::pin!(exchange);
    loop {
        tokio::select! {
            result=&mut exchange=>return result,
            _=tokio::time::sleep(CHECK)=> {
                remote_then_local(worker,peer,origin,worker.remote_permit(authority,&origin.manifest,&origin.decision,false)).await?;
            }
        }
    }
}

// Local withdrawal stays responsive during a slow source callback. The last
// local proof follows its answer; no further network wait precedes the POST.
async fn remote_then_local(
    worker: &super::super::execution::Worker,
    peer: Option<DeviceId>,
    origin: &EffectOrigin,
    remote: impl std::future::Future<Output = Result<()>>,
) -> Result<()> {
    tokio::pin!(remote);
    loop {
        tokio::select! {
            result=&mut remote=>{result?;return worker.local_effect_permit(peer,origin).await;},
            _=tokio::time::sleep(CHECK)=>worker.local_effect_permit(peer,origin).await?,
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
