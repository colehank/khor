//! Two authenticated outer legs carry opaque inner QUIC datagrams. The middle
//! chooses only the fixed target in its local grant, never a caller-supplied URL.
use super::*;
use crate::peer::peer_relay::diagnostics::{Refusal, checked, refusal};
use khor_network::p2p::{
    Connection, RecvStream, SendStream,
    carrier::{Attachment, CarrierEndpoint},
};
use serde::de::DeserializeOwned;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Closing(Option<Connection>);
impl Drop for Closing {
    fn drop(&mut self) {
        if let Some(c) = &self.0 {
            c.close(0u32.into(), b"forwarding ended");
        }
    }
}

const HEADER: usize = 4096;
const FRAME: usize = 16 * 1024;
const BYTES: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    version: u32,
    grant: String,
    scope: Scope,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    version: u32,
    grant: String,
    scope: Scope,
    remaining_ms: u64,
}
impl Ready {
    fn check(&self, grant: &str, scope: &Scope) -> Result<()> {
        if self.version != 1
            || self.grant != grant
            || self.scope != *scope
            || self.remaining_ms == 0
            || self.remaining_ms > MAX_TTL
        {
            return error("forwarding response mismatch");
        }
        Ok(())
    }
}
async fn read_header<T: DeserializeOwned>(recv: &mut RecvStream) -> Result<T> {
    let length = recv.read_u32().await? as usize;
    if length == 0 || length > HEADER {
        return error("forwarding header limit");
    }
    let mut bytes = vec![0; length];
    recv.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}
async fn write_header<T: Serialize>(send: &mut SendStream, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > HEADER {
        return error("forwarding header limit");
    }
    send.write_u32(bytes.len().try_into()?).await?;
    send.write_all(&bytes).await?;
    Ok(())
}

// A retirement task retains the node-wide slot until actual endpoint cleanup.
// Dropping a waiting caller cannot create additional uncounted endpoints.
struct OwnedCarrier {
    endpoint: Arc<CarrierEndpoint>,
    attachment: Option<Attachment>,
    slot: Option<khor_network::p2p::RecordLock>,
}
impl OwnedCarrier {
    fn retire(&mut self) -> tokio::sync::oneshot::Receiver<()> {
        let (done, stopped) = tokio::sync::oneshot::channel();
        let endpoint = self.endpoint.clone();
        let attachment = self.attachment.take();
        let slot = self.slot.take();
        tokio::spawn(async move {
            if let Some(attachment) = attachment {
                let _ = attachment.close().await;
            }
            // A failed adapter join must retain the scarce slot, not pretend it
            // is reclaimed. No subsequent forwarding can exceed eight slots.
            if endpoint.finish_close().await.is_ok() {
                drop(slot);
                let _ = done.send(());
            } else {
                std::future::pending::<()>().await;
                drop(slot);
            }
        });
        stopped
    }
    async fn close(mut self) -> Result<()> {
        tokio::time::timeout(REQUEST, self.retire()).await??;
        Ok(())
    }
}
impl Drop for OwnedCarrier {
    fn drop(&mut self) {
        if self.slot.is_some() {
            drop(self.retire());
        }
    }
}

// Only actual adapter IO end is a failure signal; no idle/quality timer here.
async fn read_while_carried<T>(
    reading: impl std::future::Future<Output = Result<T>>,
    ended: impl std::future::Future<Output = std::io::Result<()>>,
) -> Result<T> {
    tokio::select! {
        biased;
        result=reading=>result,
        result=ended=>{
            let error=match result {Ok(())=>std::io::Error::new(std::io::ErrorKind::BrokenPipe,"peer relay carrier ended during read"),Err(error)=>error};
            Err(Box::new(error) as _)
        },
    }
}

pub struct RelayedTerminal {
    client: terminal::TerminalClient,
    owned: Option<OwnedCarrier>,
    outer: Connection,
}
impl RelayedTerminal {
    pub(crate) fn client_ref(&self) -> &terminal::TerminalClient {
        &self.client
    }
    /// The carrier's inner terminal connection intentionally has no native
    /// recovery state. Expose a clone of the authenticated outer leg so the
    /// active-carrier controller can hand off as soon as that leg closes
    /// instead of waiting for the business request deadline.
    pub(crate) fn outer_connection(&self) -> Connection {
        self.outer.clone()
    }
    pub fn client(&mut self) -> &mut terminal::TerminalClient {
        &mut self.client
    }
    /// A pending safe Read must learn actual carrier EOF even while its inner
    /// QUIC connection has not reached an idle timeout. Writes keep their API.
    pub async fn read(&mut self, cursor: u64) -> Result<terminal::Reply> {
        self.read_before(
            cursor,
            std::time::Instant::now() + std::time::Duration::from_secs(5),
        )
        .await
    }
    pub async fn read_before(
        &mut self,
        cursor: u64,
        deadline: std::time::Instant,
    ) -> Result<terminal::Reply> {
        let attachment = self
            .owned
            .as_mut()
            .and_then(|owned| owned.attachment.as_mut())
            .ok_or("peer relay carrier unavailable")?;
        read_while_carried(
            self.client
                .act_before(terminal::Action::Read { cursor }, false, deadline),
            attachment.closed(),
        )
        .await
    }
    pub async fn close(mut self) -> Result<()> {
        self.client.close();
        if let Some(owned) = self.owned.take() {
            owned.close().await?;
        }
        self.outer.close(0u32.into(), b"carrier closed");
        Ok(())
    }
}
impl Drop for RelayedTerminal {
    fn drop(&mut self) {
        self.client.close();
        self.outer.close(0u32.into(), b"carrier closed");
    }
}

impl PeerHost {
    async fn forwarding_grant(
        &self,
        actor: DeviceId,
        hello: &Hello,
    ) -> Result<(Grant, String, Instant)> {
        if hello.version != 1 || !khor_protocol::valid_id(&hello.grant) {
            refusal(Refusal::RequestShape);
            return error("invalid forwarding request");
        }
        checked(Refusal::ScopeShape, hello.scope.validate())?;
        let store = self.store.clone();
        let node = self.id;
        let gateway = self
            .forwarding
            .clone()
            .ok_or("forwarding service disabled")
            .inspect_err(|_| refusal(Refusal::ServiceDisabled))?;
        let grant_id = hello.grant.clone();
        let scope = hello.scope.clone();
        let clock = gateway.clock.clone();
        gateway
            .checks
            .run(move || {
                if checked(Refusal::IdentityRead, store.identity())?.id() != node {
                    refusal(Refusal::IdentityChanged);
                    return error("identity changed");
                }
                let record: PairRecord = checked(Refusal::RecordRead, store.read_record())?
                    .ok_or("pairing record missing")
                    .inspect_err(|_| refusal(Refusal::RecordMissing))?;
                checked(Refusal::RecordInvalid, record.validate(node))?;
                let now = checked(Refusal::ClockCheck, clock.check(&record))?;
                let grant = record
                    .forwarding
                    .as_ref()
                    .and_then(|r| r.grants.iter().find(|g| g.id == grant_id))
                    .or_else(|| {
                        refusal(Refusal::GrantMissing);
                        None
                    })
                    .filter(|g| g.allows(&record, actor, &scope, now))
                    .ok_or("forwarding not authorized")?
                    .clone();
                let deadline = Instant::now() + Duration::from_millis(grant.until - now);
                Ok((
                    grant,
                    record.forwarding.ok_or("forwarding disabled")?.epoch,
                    deadline,
                ))
            })
            .await
    }
    async fn forwarding_watch(
        &self,
        actor: DeviceId,
        hello: &Hello,
        epoch: &str,
        until: Instant,
    ) -> Result<()> {
        let mut consecutive_slow_checks = 0u8;
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if Instant::now() >= until {
                return error("forwarding expired");
            }
            match tokio::time::timeout(
                Duration::from_millis(500),
                self.forwarding_grant(actor, hello),
            )
            .await
            {
                Ok(result) => {
                    let (_, current, _) = result?;
                    if current != epoch {
                        return error("forwarding gateway changed");
                    }
                    consecutive_slow_checks = 0;
                }
                // A single slow disk read must not tear down an otherwise
                // authenticated carrier. Repeated timeouts fail closed when
                // authorization can no longer be checked, while the absolute
                // grant deadline remains the upper bound.
                Err(_) => {
                    consecutive_slow_checks = consecutive_slow_checks.saturating_add(1);
                    if consecutive_slow_checks >= 2 {
                        return error("forwarding authorization check timed out");
                    }
                }
            }
        }
    }
    async fn forwarding_slot(&self) -> Result<khor_network::p2p::RecordLock> {
        let store = self.store.clone();
        self.record_io(move || store.peer_relay_slot()).await
    }
    async fn forward_frames(
        &self,
        actor: DeviceId,
        hello: &Hello,
        epoch: &str,
        until: Instant,
        recv: &mut RecvStream,
        send: &mut SendStream,
    ) -> Result<()> {
        let mut total = 0usize;
        let mut frames = 0usize;
        let mut bytes = vec![0u8; FRAME];
        loop {
            let length = recv.read_u16().await? as usize;
            if length == 0 || length > FRAME {
                return error("forwarding frame limit");
            }
            total = total
                .checked_add(length)
                .ok_or("forwarding byte overflow")?;
            frames += 1;
            if frames > 65536 || total > BYTES || Instant::now() >= until {
                return error("forwarding transfer limit");
            }
            recv.read_exact(&mut bytes[..length]).await?;
            let (_, current, _) = self.forwarding_grant(actor, hello).await?;
            if current != epoch || Instant::now() >= until {
                return error("forwarding ended before send");
            }
            send.write_u16(length.try_into()?).await?;
            send.write_all(&bytes[..length]).await?;
            tokio::task::yield_now().await;
        }
    }
    pub(in crate::peer) async fn serve_peer_relay_connection(
        &self,
        outer: &Connection,
    ) -> Result<()> {
        let mut phase = "accept_stream";
        let result: Result<()> = async {
        let actor = outer.remote_id();
        let ready_by = tokio::time::Instant::now() + REQUEST;
        let (mut send, mut recv) = tokio::time::timeout_at(ready_by, outer.accept_bi()).await??;
        phase = "hello_header";
        let hello: Hello = tokio::time::timeout_at(ready_by, read_header(&mut recv)).await??;
        phase = "grant_check";
        let (grant, epoch, until) =
            tokio::time::timeout_at(ready_by, self.forwarding_grant(actor, &hello)).await??;
        let deadline = until.min(Instant::now() + Duration::from_secs(300));
        phase = "slot_admission";
        let slot = tokio::time::timeout_at(ready_by, self.forwarding_slot()).await??;
        match &grant.role {
            Role::Middle { hint, target_grant } => {
                let dialer = self
                    .forwarding
                    .as_ref()
                    .ok_or("forwarding disabled")?
                    .dialer
                    .lock()
                    .map_err(|_| "forwarding dialer poisoned")?
                    .clone()
                    .ok_or("forwarding endpoint not ready")?;
                let target = canonical(&grant.scope.target)?;
                phase = "middle_connect";
                let upstream =
                    tokio::time::timeout_at(ready_by, dialer.connect(target, validate_hint(hint)?))
                        .await??;
                let _closing = Closing(Some(upstream.clone()));
                let result = async {
                    let (mut to_target, mut from_target) = tokio::time::timeout_at(ready_by, upstream.open_bi()).await??;
                    let target_hello=Hello { version:1, grant:target_grant.clone(), scope:hello.scope.clone() };
                    tokio::time::timeout_at(ready_by, write_header(&mut to_target, &target_hello)).await??;
                    phase = "target_ready";
                    let ready: Ready=tokio::time::timeout_at(ready_by, read_header(&mut from_target)).await??;
                    ready.check(target_grant, &hello.scope)?;
                    phase = "middle_grant_recheck";
                    let (_, current, _) = tokio::time::timeout_at(ready_by, self.forwarding_grant(actor, &hello)).await??;
                    if current!=epoch { return error("forwarding epoch changed during connect"); }
                    let deadline=deadline.min(Instant::now()+Duration::from_millis(ready.remaining_ms));
                    tokio::time::timeout_at(ready_by, write_header(&mut send, &Ready { version:1,
                        grant:hello.grant.clone(), scope:hello.scope.clone(), remaining_ms:remaining(deadline)? })).await??;
                    phase = "serving";
                    tokio::select! {
                        result = self.forward_frames(actor,&hello,&epoch,deadline,&mut recv,&mut to_target) => result,
                        result = self.forward_frames(actor,&hello,&epoch,deadline,&mut from_target,&mut send) => result,
                        result = self.forwarding_watch(actor,&hello,&epoch,deadline) => result,
                        _ = tokio::time::sleep_until(deadline.into()) => error("forwarding expired"),
                        _ = outer.closed() => Ok(()),
                        _ = upstream.closed() => Ok(()),
                    }
                }.await;
                upstream.close(0u32.into(), b"forwarding ended");
                drop(slot);
                result
            }
            Role::Target { terminal_grant } => {
                phase = "target_terminal_check";
                // Verify both Node and Host, not just an old session.json.
                let runtime = self
                    .terminal
                    .as_ref()
                    .ok_or("terminal service disabled").inspect_err(|_| refusal(Refusal::TerminalServiceDisabled))?
                    .runtime
                    .clone();
                let scope = hello.scope.clone();
                let permit = self.io.clone().acquire_owned().await?;
                tokio::time::timeout_at(
                    ready_by,
                    tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        let current = checked(Refusal::SessionRead, terminal::session(&runtime, &scope.session))?;
                        if current.generation != scope.generation {
                            refusal(Refusal::SessionGeneration);
                            return error("terminal generation changed");
                        }
                        let endpoint: khor_protocol::Endpoint =
                            checked(Refusal::NodeRecordRead, khor_protocol::load(&runtime.join("node.json")))?;
                        let reply = checked(Refusal::NodeCall, khor_protocol::call(
                            &endpoint,
                            khor_protocol::Op::Read {
                                session: scope.session,
                                generation: scope.generation,
                                cursor: u64::MAX,
                            },
                        ))?;
                        if !reply.ok {
                            refusal(Refusal::NodeRefused);
                            return error("terminal unavailable");
                        }
                        let output: khor_protocol::Output = checked(Refusal::NodeOutputInvalid, serde_json::from_value(reply.value).map_err(Into::into))?;
                        if output.exited {
                            refusal(Refusal::SessionExited);
                            return error("terminal exited");
                        }
                        Ok(())
                    }),
                )
                .await???;
                let identity = tokio::time::timeout_at(ready_by, self.identity()).await??;
                let endpoint = Arc::new(
                    tokio::time::timeout_at(ready_by, CarrierEndpoint::bind(&identity)).await??,
                );
                let mut owned = OwnedCarrier {
                    endpoint: endpoint.clone(),
                    attachment: None,
                    slot: Some(slot),
                };
                let live = Arc::new(AtomicBool::new(true));
                let proof = Arc::new(Proof {
                    grant: grant.id.clone(),
                    scope: grant.scope.clone(),
                    middle: actor,
                    epoch: epoch.clone(),
                    terminal_grant: terminal_grant.clone(),
                    deadline,
                    candidate: Default::default(),
                    live: live.clone(),
                });
                let mut inner = self.clone().with_network(NetworkConfig::default());
                inner.forward_context = Some(proof.clone());
                tokio::time::timeout_at(
                    ready_by,
                    write_header(
                        &mut send,
                        &Ready {
                            version: 1,
                            grant: hello.grant.clone(),
                            scope: hello.scope.clone(),
                            remaining_ms: remaining(deadline)?,
                        },
                    ),
                )
                .await??;
                owned.attachment = Some(endpoint.links().attach(
                    canonical(&hello.scope.source)?,
                    None,
                    recv,
                    send,
                    deadline.saturating_duration_since(Instant::now()),
                )?);
                phase = "target_inner_handshake";
                let result=async {
                    let incoming=tokio::time::timeout_at(ready_by,endpoint.incoming()).await?.ok_or("carrier closed")?;
                    let connection=tokio::time::timeout_at(ready_by,DirectEndpoint::handshake(incoming)).await??;
                    if connection.remote_id()!=canonical(&hello.scope.source)? { return error("inner source mismatch"); }
                    phase = "serving";
                    tokio::select! {
                        result=inner.serve_terminal_connection(&connection,connection.remote_id())=>result,
                        result=self.forwarding_watch(actor,&hello,&epoch,deadline)=>result,
                        _=tokio::time::sleep_until(deadline.into())=>error("forwarding expired"),
                        _=outer.closed()=>Ok(()),
                        _=proof.candidate.expired()=>error("read candidate lease expired"),
                    }
                }.await;
                live.store(false, Ordering::Release);
                owned.close().await?;
                result
            }
        }
        }.await;
        if let Err(error) = &result {
            static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *TRACE
                .get_or_init(|| std::env::var("KHOR_DIAG_TRACE").is_ok_and(|value| value == "1"))
            {
                eprintln!(
                    "{}",
                    serde_json::json!({"peer_candidate_server":{
                        "stage":phase,"outer_closed":outer.close_reason().is_some(),"outcome":if phase == "serving" { "serving_error" } else { "preparation_failed" },"failure":khor_network::p2p::candidate_setup_failure(error.as_ref())
                    }})
                );
            }
        }
        if result.is_ok()
            && phase == "serving"
            && std::env::var("KHOR_DIAG_TRACE").is_ok_and(|value| value == "1")
        {
            eprintln!(
                "{}",
                serde_json::json!({"peer_candidate_server":{
                    "stage":"serving","outcome":"serving_completed"
                }})
            );
        }
        result
    }

    pub async fn terminal_via(
        &self,
        endpoint: &DirectEndpoint,
        middle: DeviceId,
        hint: Address,
        middle_grant: &str,
        scope: Scope,
    ) -> Result<RelayedTerminal> {
        self.terminal_via_observed(endpoint, middle, hint, middle_grant, scope, None)
            .await
    }
    pub async fn terminal_via_observed(
        &self,
        endpoint: &DirectEndpoint,
        middle: DeviceId,
        hint: Address,
        middle_grant: &str,
        scope: Scope,
        report: Option<SetupDiagnostics>,
    ) -> Result<RelayedTerminal> {
        self.terminal_via_with_options(
            endpoint,
            middle,
            hint,
            middle_grant,
            scope,
            ConnectOptions {
                diagnostics: report,
                prefetch_initial: false,
            },
        )
        .await
    }
    pub async fn terminal_via_with_options(
        &self,
        endpoint: &DirectEndpoint,
        middle: DeviceId,
        hint: Address,
        middle_grant: &str,
        scope: Scope,
        options: ConnectOptions,
    ) -> Result<RelayedTerminal> {
        let report = options.diagnostics;
        if endpoint.id() != self.id || !endpoint.policy_matches(&self.network) {
            return error("endpoint identity or policy mismatch");
        }
        scope.validate()?;
        if scope.source != self.id.to_string() || !khor_protocol::valid_id(middle_grant) {
            return error("invalid carrier source or grant");
        }
        let target = canonical(&scope.target)?;
        let until = tokio::time::Instant::now() + REQUEST;
        tokio::time::timeout_at(until, async {
            let admission =
                SetupDiagnostics::measure(report.as_ref(), SetupPhase::LocalAdmission, async {
                    self.authorize(middle).await?;
                    self.authorize(target).await?;
                    let permit = self.io.clone().acquire_owned().await?;
                    let store = self.store.clone();
                    let node = self.id;
                    let scope_copy = scope.clone();
                    let admission = tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        let record: PairRecord = store.read_record()?.ok_or("pairing missing")?;
                        record.validate(node)?;
                        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(ClientAdmission(
                            admissions(&record, node, &scope_copy, &middle.to_string())?,
                        ))
                    })
                    .await??;
                    Ok(admission)
                })
                .await?;
            let (carrier, mut owned) =
                SetupDiagnostics::measure(report.as_ref(), SetupPhase::CarrierPrepare, async {
                    let slot = self.forwarding_slot().await?;
                    let identity = self.identity().await?;
                    let carrier = Arc::new(CarrierEndpoint::bind(&identity).await?);
                    let owned = OwnedCarrier {
                        endpoint: carrier.clone(),
                        attachment: None,
                        slot: Some(slot),
                    };
                    Ok((carrier, owned))
                })
                .await?;
            let outer = SetupDiagnostics::measure(
                report.as_ref(),
                SetupPhase::OuterConnect,
                endpoint.connect_peer_relay_address(middle, hint),
            )
            .await?;
            let connection = (*outer).clone();
            let mut closing = Closing(Some(connection.clone()));
            let result = async {
                if options.prefetch_initial {
                    let (mut send, mut recv) = connection.open_bi().await?;
                    write_header(
                        &mut send,
                        &Hello {
                            version: 1,
                            grant: middle_grant.into(),
                            scope: scope.clone(),
                        },
                    )
                    .await?;
                    let mut host = self.clone();
                    host.carrier_admission = Some(Arc::new(admission));
                    let admitted_host = host.clone();
                    let report_copy = report.clone();
                    let middle_grant = middle_grant.to_owned();
                    let pending = async move {
                        let ready = SetupDiagnostics::measure(
                            report_copy.as_ref(),
                            SetupPhase::UpstreamReady,
                            async {
                                let ready: Ready = read_header(&mut recv).await?;
                                ready.check(&middle_grant, &scope)?;
                                Ok(ready)
                            },
                        )
                        .await?;
                        let until =
                            tokio::time::Instant::now() + Duration::from_millis(ready.remaining_ms);
                        SetupDiagnostics::measure(
                            report_copy.as_ref(),
                            SetupPhase::LocalAdmission,
                            async {
                                admitted_host.authorize(middle).await?;
                                admitted_host.authorize(target).await?;
                                Ok(())
                            },
                        )
                        .await?;
                        Ok((recv, until))
                    };
                    let (reader, writer, mut admitted) = setup_io::prepare(pending, send);
                    // Pending IO is TLS-only and capped at two frames / 4 KiB.
                    // ReadyRead/InitialWrite impose the original grant deadline
                    // before every subsequent read/write/flush, including sleeps.
                    owned.attachment = Some(carrier.links().attach(
                        target,
                        None,
                        reader,
                        writer,
                        Duration::from_millis(MAX_TTL),
                    )?);
                    let connecting = SetupDiagnostics::measure(
                        report.as_ref(),
                        SetupPhase::InnerConnect,
                        host.terminal_connect_carrier(&carrier, target),
                    );
                    tokio::pin!(connecting);
                    let client = tokio::select! {
                        biased;
                        ready=&mut admitted => {ready??;connecting.await?},
                        client=&mut connecting => {let client=client?;admitted.await??;client},
                    };
                    return Ok(RelayedTerminal {
                        client,
                        owned: Some(owned),
                        outer: connection.clone(),
                    });
                }
                let (recv, send, remaining) =
                    SetupDiagnostics::measure(report.as_ref(), SetupPhase::UpstreamReady, async {
                        let (mut send, mut recv) = connection.open_bi().await?;
                        write_header(
                            &mut send,
                            &Hello {
                                version: 1,
                                grant: middle_grant.into(),
                                scope: scope.clone(),
                            },
                        )
                        .await?;
                        let ready: Ready = read_header(&mut recv).await?;
                        ready.check(middle_grant, &scope)?;
                        Ok((recv, send, ready.remaining_ms))
                    })
                    .await?;
                let mut host = self.clone();
                host.carrier_admission = Some(Arc::new(admission));
                SetupDiagnostics::measure(report.as_ref(), SetupPhase::LocalAdmission, async {
                    host.authorize(middle).await?;
                    host.authorize(target).await?;
                    Ok(())
                })
                .await?;
                owned.attachment = Some(carrier.links().attach(
                    target,
                    None,
                    recv,
                    send,
                    Duration::from_millis(remaining),
                )?);
                let client = SetupDiagnostics::measure(
                    report.as_ref(),
                    SetupPhase::InnerConnect,
                    host.terminal_connect_carrier(&carrier, target),
                )
                .await?;
                Ok(RelayedTerminal {
                    client,
                    owned: Some(owned),
                    outer: connection.clone(),
                })
            }
            .await;
            if result.is_ok() {
                closing.0.take();
            }
            result
        })
        .await?
    }
}
fn remaining(deadline: Instant) -> Result<u64> {
    let ms: u64 = deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .try_into()?;
    if ms == 0 {
        return error("forwarding expired");
    }
    Ok(ms.min(MAX_TTL))
}

#[cfg(test)]
mod read_end_tests {
    use super::*;
    #[tokio::test]
    async fn real_carrier_end_interrupts_only_pending_read_and_keeps_original_error() {
        let error = read_while_carried(std::future::pending::<Result<()>>(), async { Ok(()) })
            .await
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::BrokenPipe
        );
        let error = read_while_carried(
            async {
                Err::<(), _>(
                    Box::new(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
                        as Box<dyn std::error::Error + Send + Sync>,
                )
            },
            std::future::pending::<std::io::Result<()>>(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        // A fully validated reply ready with EOF keeps its original result.
        assert_eq!(
            read_while_carried(async { Ok(7) }, async { Ok(()) })
                .await
                .unwrap(),
            7
        );
    }
    #[tokio::test]
    async fn healthy_carrier_does_not_shorten_or_extend_the_original_read_deadline() {
        let original = async {
            tokio::time::timeout(Duration::from_millis(10), std::future::pending::<()>()).await?;
            Result::Ok(())
        };
        let error = read_while_carried(original, std::future::pending::<std::io::Result<()>>())
            .await
            .unwrap_err();
        assert!(error.is::<tokio::time::error::Elapsed>());
        let slow = async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Result::Ok(9)
        };
        assert_eq!(
            read_while_carried(slow, std::future::pending::<std::io::Result<()>>())
                .await
                .unwrap(),
            9
        );
    }
}
