//! Explicit pipe-only JSON controller. Never an SSH shell or general proxy.
use super::*;
use khor_host::peer::{
    ssh_carrier::{SshTerminal, Target},
    terminal,
};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
const WITHIN: Duration = Duration::from_secs(5);
pub fn validate_args(args: &[String]) -> Result<()> {
    if args.len() != 8
        || args[0] != "terminal-ssh"
        || !matches!(args[7].as_str(), "read" | "write" | "resume")
    {
        return Err("terminal-ssh DATA SSH_ALIAS TARGET_ID SESSION GENERATION ATTACHMENT read|write|resume (pipe/Unix-stream JSON only; no TTY)".into());
    }
    args[3].parse::<DeviceId>()?;
    Ok(())
}
async fn publish(
    output: &mut (impl AsyncWrite + Unpin),
    value: serde_json::Value,
    until: tokio::time::Instant,
) -> Result<()> {
    if tokio::time::Instant::now() >= until {
        return Err("local SSH result publication deadline expired".into());
    }
    let mut bytes = serde_json::to_vec(&value)?;
    if bytes.len() > 262144 {
        return Err("local SSH result exceeded output bound".into());
    }
    bytes.push(b'\n');
    tokio::time::timeout_at(until, async {
        output.write_all(&bytes).await?;
        output.flush().await
    })
    .await??;
    if tokio::time::Instant::now() >= until {
        return Err("local SSH result publication deadline expired".into());
    }
    Ok(())
}
async fn attached(
    flow: &mut SshTerminal,
    args: &[String],
    output: &mut (impl AsyncWrite + Unpin),
    until: tokio::time::Instant,
    started: Instant,
) -> Result<()> {
    if tokio::time::Instant::now() >= until {
        return Err("SSH setup deadline expired before Attach".into());
    }
    let reply = tokio::time::timeout_at(
        until,
        flow.client().attach(
            terminal::Scope {
                session: args[4].clone(),
                generation: args[5].clone(),
                attachment: args[6].clone(),
            },
            args[7] != "read",
            args[7] == "resume",
        ),
    )
    .await??;
    let permitted = reply.ok;
    let mut value = serde_json::to_value(reply)?;
    value["_network"] = serde_json::json!({"carrier":"ssh","inner":flow.client().diagnostics(),"connect_and_attach_ms":started.elapsed().as_secs_f64()*1000.});
    publish(output, value, until).await?;
    if !permitted {
        return Err("SSH terminal attachment denied or busy".into());
    }
    Ok(())
}
async fn idle_renewal<R: AsyncRead + Unpin>(
    input: &mut terminal_input::Input<R>,
    negotiated: bool,
    ack: &khor_host::peer::RequestAck,
    renewal: impl std::future::Future<Output = Result<bool>>,
) -> Result<terminal_input::Renewal> {
    input.during_renewal(negotiated, ack, renewal).await
}
fn command_deadline(command: &terminal_input::Command) -> std::time::Instant {
    command.deadline()
}
pub async fn run<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    host: PeerHost,
    args: &[String],
    local_v1: bool,
    reader: R,
    mut output: W,
) -> Result<()> {
    validate_args(args)?;
    let started = tokio::time::Instant::now().into_std();
    let setup = (started + WITHIN).into();
    let target = Target {
        device: args[3].clone(),
        session: args[4].clone(),
        generation: args[5].clone(),
    };
    let mut flow =
        tokio::time::timeout_at(setup, host.terminal_over_ssh(&args[2], target)).await??;
    let mut local_failure = None;
    let result: Result<()> = tokio::select! {
        result=async {
            attached(&mut flow,args,&mut output,setup,started).await?;
            let mut input=terminal_input::Input::with_reader(reader,8192,false);
            loop {
                let negotiated=flow.client().supports_renewal();let renewal=flow.client().keep_alive_at();
                let event=tokio::select! {
                    result=flow.closed()=>{result?;return Err("SSH carrier ended or expired; input may be unknown".into());},
                    event=input.next(negotiated,renewal)=>event?,
                };
                let event=match event {
                    terminal_input::Event::Renew=>{
                        let ack=khor_host::peer::RequestAck::default();
                        match idle_renewal(&mut input,negotiated,&ack,flow.keep_alive_with_ack(&ack)).await? {
                            terminal_input::Renewal::Command(line)=>terminal_input::Event::Command(line),
                            terminal_input::Renewal::Eof=>terminal_input::Event::Eof,
                            terminal_input::Renewal::Completed(alive)=>{if !alive {return Err("SSH view renewal denied".into());}continue;}
                        }
                    },event=>event,
                };
                match event {
                    terminal_input::Event::Eof=>return Ok(()),
                    terminal_input::Event::Renew=>return Err("unexpected nested SSH renewal".into()),
                    terminal_input::Event::Command(line)=>{
                        let admitted=line.admitted();let until=command_deadline(&line).into();
                        let action:terminal::Action=serde_json::from_slice(&line)?;
                        if tokio::time::Instant::now()>=until {return Err("SSH command expired before dispatch; input was not resent".into());}
                        let reply=tokio::time::timeout_at(until,async {Result::<terminal::Reply>::Ok(match action {
                            terminal::Action::Read{cursor} if local_v1=>{
                                let result=peer_local_read::read(admitted,flow.read_before(cursor,line.deadline())).await;
                                if let Err(error)=&result {local_failure=Some((peer_local_read::outcome(error.as_ref()),until));}
                                result?
                            },
                            terminal::Action::Read{cursor}=>flow.read_before(cursor,line.deadline()).await?,
                            action=>flow.client().act_before(action,false,line.deadline()).await?,
                        })}).await??;
                        let mut value=serde_json::to_value(reply)?;
                        value["_network"]=serde_json::json!({"carrier":"ssh","inner":flow.client().diagnostics(),"response_ms":admitted.elapsed().as_secs_f64()*1000.});
                        publish(&mut output,value,until).await?;
                    },
                }
            }
        }=>result,
        _=tokio::signal::ctrl_c()=>Err("SSH terminal cancelled; input outcome may be unknown".into()),
    };
    if let Some((value, until)) = local_failure {
        let retirement = tokio::spawn(flow.close());
        let published = publish(&mut output, value, until).await;
        let retired = retirement.await?;
        result.and(published).and(retired)
    } else {
        let retired = flow.close().await;
        result.and(retired)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ssh_json_role_rejects_wrong_mode_role_and_extra_arguments() {
        let id = "00".repeat(32);
        let valid = vec![
            "terminal-ssh".into(),
            "owned-data".into(),
            "explicit-host".into(),
            id,
            "s".into(),
            "g".into(),
            "v".into(),
            "read".into(),
        ];
        // DeviceId rejects invalid public-key encodings; use a real owned Host id.
        let root = tempfile::tempdir().unwrap();
        let host = PeerHost::initialize(&root.path().join("peer")).unwrap();
        let mut valid = valid;
        valid[3] = host.id().to_string();
        assert!(validate_args(&valid).is_ok());
        let mut extra = valid.clone();
        extra.push("unapproved".into());
        assert!(validate_args(&extra).is_err());
        let mut bad = valid.clone();
        bad[7] = "shell".into();
        assert!(validate_args(&bad).is_err());
        bad = valid;
        bad[0] = "terminal".into();
        assert!(validate_args(&bad).is_err());
    }
}
#[cfg(test)]
mod publication_tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    #[tokio::test]
    async fn expired_or_backpressured_local_frame_is_never_a_complete_result() {
        let (mut output, mut reader) = tokio::io::duplex(1);
        assert!(
            publish(
                &mut output,
                serde_json::json!({"synthetic":1}),
                tokio::time::Instant::now()
            )
            .await
            .is_err()
        );
        assert!(
            publish(
                &mut output,
                serde_json::json!({"synthetic":1}),
                tokio::time::Instant::now() + Duration::from_millis(20)
            )
            .await
            .is_err()
        );
        drop(output);
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await.unwrap();
        assert!(bytes.len() <= 1);
        assert!(!bytes.contains(&b'\n'));
    }
}

#[cfg(test)]
mod idle_tests {
    use super::*;
    use tokio::io::AsyncWriteExt;
    #[tokio::test(start_paused = true)]
    async fn eof_is_not_blocked_by_pending_ssh_renewal() {
        let (writer, reader) = tokio::io::duplex(64);
        drop(writer);
        let mut input = terminal_input::Input::with_reader(reader, 8192, false);
        let ack = khor_host::peer::RequestAck::default();
        let result = tokio::time::timeout(
            Duration::from_millis(1),
            idle_renewal(&mut input, true, &ack, std::future::pending()),
        )
        .await;
        assert!(matches!(result, Ok(Ok(terminal_input::Renewal::Eof))));
    }
    #[tokio::test]
    async fn admitted_ssh_command_does_not_get_a_new_budget() {
        let (mut writer, reader) = tokio::io::duplex(64);
        writer
            .write_all(b"{\"op\":\"read\",\"cursor\":0}\n")
            .await
            .unwrap();
        let mut input = terminal_input::Input::with_reader(reader, 8192, false);
        let terminal_input::Event::Command(line) = input.next(true, None).await.unwrap() else {
            panic!("command missing")
        };
        assert_eq!(command_deadline(&line), line.deadline());
    }
}
