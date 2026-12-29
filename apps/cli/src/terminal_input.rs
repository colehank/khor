//! Cancel-safe JSON-line input shared by both terminal controllers.
use khor_host::peer::Result;

pub struct Command {
    bytes: Vec<u8>,
    admitted: std::time::Instant,
}
impl Command {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            admitted: std::time::Instant::now(),
        }
    }
    pub fn admitted(&self) -> std::time::Instant {
        self.admitted
    }
    pub fn deadline(&self) -> std::time::Instant {
        self.admitted() + std::time::Duration::from_secs(5)
    }
}
impl std::ops::Deref for Command {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}
pub enum Event {
    Command(Command),
    Renew,
    Eof,
}
// A complete result is handled before a pending renewal may be interrupted.
pub enum Renewal {
    Command(Command),
    Eof,
    Completed(bool),
}
async fn renewal_or_input(
    renewal: impl std::future::Future<Output = Result<bool>>,
    input: impl std::future::Future<Output = Result<Event>>,
    acknowledged: impl std::future::Future<Output = ()>,
) -> Result<(Renewal, Option<Command>)> {
    tokio::pin!(renewal);
    let event = tokio::select! {biased;
        result=&mut renewal=>return Ok((Renewal::Completed(result?),None)),
        event=input=>event?,
    };
    match event {
        Event::Eof => Ok((Renewal::Eof, None)),
        Event::Renew => Err("unexpected nested terminal renewal".into()),
        Event::Command(command) => {
            let deadline = tokio::time::Instant::from_std(command.deadline());
            tokio::select! {biased;
                result=&mut renewal=>Ok((Renewal::Completed(result?),Some(command))),
                _=tokio::time::sleep_until(deadline)=>Err("terminal command expired while renewal was pending".into()),
                _=acknowledged=>Ok((Renewal::Command(command),None)),
            }
        }
    }
}
pub struct Input<R = tokio::io::Stdin> {
    stdin: R,
    queued: Option<Command>,
    partial: Vec<u8>,
    commands: usize,
    limit: usize,
    empty_ends: bool,
}
impl Input<tokio::io::Stdin> {
    pub fn new(limit: usize, empty_ends: bool) -> Self {
        Self::with_reader(tokio::io::stdin(), limit, empty_ends)
    }
}
impl<R: tokio::io::AsyncRead + Unpin> Input<R> {
    pub fn with_reader(stdin: R, limit: usize, empty_ends: bool) -> Self {
        Self {
            stdin,
            queued: None,
            partial: Vec::new(),
            commands: 0,
            limit,
            empty_ends,
        }
    }
    pub async fn during_renewal(
        &mut self,
        negotiated: bool,
        ack: &khor_host::peer::RequestAck,
        renewal: impl std::future::Future<Output = Result<bool>>,
    ) -> Result<Renewal> {
        let (decision, queued) =
            renewal_or_input(renewal, self.next(negotiated, None), ack.wait()).await?;
        self.queued = queued;
        Ok(decision)
    }
    pub async fn next(
        &mut self,
        negotiated: bool,
        renewal: Option<tokio::time::Instant>,
    ) -> Result<Event> {
        if let Some(command) = self.queued.take() {
            return Ok(Event::Command(command));
        }
        if !negotiated && self.commands == 127 {
            return Ok(Event::Eof);
        }
        let line = tokio::select! { biased;
            line=line(&mut self.stdin, &mut self.partial, self.limit)=>line?,
            _=async { match renewal {Some(at)=>tokio::time::sleep_until(at).await,None=>std::future::pending::<()>().await} }=>return Ok(Event::Renew),
        };
        Ok(match line {
            Some(line) if line.is_empty() && self.empty_ends => Event::Eof,
            Some(line) => {
                self.commands = self.commands.saturating_add(1);
                Event::Command(Command::new(line))
            }
            None => Event::Eof,
        })
    }
}
pub async fn line<R: tokio::io::AsyncRead + Unpin>(
    input: &mut R,
    partial: &mut Vec<u8>,
    limit: usize,
) -> Result<Option<Vec<u8>>> {
    use tokio::io::AsyncReadExt;
    loop {
        let mut byte = [0];
        if input.read(&mut byte).await? == 0 {
            return Ok((!partial.is_empty()).then(|| std::mem::take(partial)));
        }
        if byte[0] == b'\n' {
            return Ok(Some(std::mem::take(partial)));
        }
        if partial.len() >= limit {
            return Err("terminal command too large".into());
        }
        partial.push(byte[0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        future::{pending, ready},
        sync::atomic::{AtomicUsize, Ordering},
    };
    use tokio::io::AsyncWriteExt;
    #[tokio::test(start_paused = true)]
    async fn complete_read_must_not_wait_for_pending_idle_renewal() {
        let next = async {
            Ok(Event::Command(Command::new(
                br#"{"op":"read","cursor":0}"#.to_vec(),
            )))
        };
        let got = tokio::time::timeout(
            std::time::Duration::from_millis(1),
            renewal_or_input(pending(), next, ready(())),
        )
        .await;
        assert!(
            matches!(got, Ok(Ok((Renewal::Command(_), None)))),
            "ACKed renewal blocked queued Read"
        );
    }
    #[tokio::test(start_paused = true)]
    async fn eof_must_cancel_pending_idle_renewal_without_waiting() {
        let got = tokio::time::timeout(
            std::time::Duration::from_millis(1),
            renewal_or_input(pending(), async { Ok(Event::Eof) }, pending()),
        )
        .await;
        assert!(matches!(got, Ok(Ok((Renewal::Eof, None)))));
    }
    #[tokio::test]
    async fn completed_denial_and_error_are_not_hidden_and_no_renewal_is_retried() {
        let denied = renewal_or_input(
            async { Ok(false) },
            async { Ok(Event::Command(Command::new(Vec::new()))) },
            ready(()),
        )
        .await;
        assert!(matches!(denied, Ok((Renewal::Completed(false), None))));
        let attempts = AtomicUsize::new(0);
        let failed = renewal_or_input(
            async {
                attempts.fetch_add(1, Ordering::Relaxed);
                Err("synthetic denied renewal".into())
            },
            async { Ok(Event::Eof) },
            ready(()),
        )
        .await;
        assert!(failed.is_err());
        assert_eq!(attempts.load(Ordering::Relaxed), 1);
    }
    #[tokio::test(start_paused = true)]
    async fn unacknowledged_body_and_fin_cannot_be_cancelled_for_a_command() {
        let got = tokio::time::timeout(
            std::time::Duration::from_millis(1),
            renewal_or_input(
                pending(),
                async { Ok(Event::Command(Command::new(Vec::new()))) },
                pending(),
            ),
        )
        .await;
        assert!(got.is_err(), "unacknowledged renewal was cancelled");
        let expired = Command {
            bytes: Vec::new(),
            admitted: std::time::Instant::now() - std::time::Duration::from_secs(6),
        };
        assert!(
            renewal_or_input(pending(), async { Ok(Event::Command(expired)) }, ready(()))
                .await
                .is_err(),
            "expired command was given a new budget"
        );
    }
    #[tokio::test]
    async fn completed_renewal_preserves_the_queued_commands_original_deadline() {
        let command = Command::new(vec![1]);
        let deadline = command.deadline();
        let (send, receive) = tokio::sync::oneshot::channel();
        let call = renewal_or_input(
            async { Ok(receive.await.unwrap()) },
            async { Ok(Event::Command(command)) },
            pending(),
        );
        let finish = async {
            tokio::task::yield_now().await;
            send.send(false).unwrap();
        };
        let (result, ()) = tokio::join!(call, finish);
        let (decision, queued) = result.unwrap();
        assert!(matches!(decision, Renewal::Completed(false)));
        assert_eq!(queued.unwrap().deadline(), deadline);
    }
    #[tokio::test]
    async fn interrupting_acknowledged_renewal_drops_its_only_future_without_restarting_it() {
        struct Guard<'a>(&'a AtomicUsize);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let calls = AtomicUsize::new(0);
        let drops = AtomicUsize::new(0);
        let renewal = async {
            calls.fetch_add(1, Ordering::Relaxed);
            let _guard = Guard(&drops);
            pending::<Result<bool>>().await
        };
        let result = renewal_or_input(
            renewal,
            async { Ok(Event::Command(Command::new(vec![1]))) },
            ready(()),
        )
        .await
        .unwrap();
        assert!(matches!(result, (Renewal::Command(_), None)));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }
    #[tokio::test]
    async fn owned_pipe_reader_preserves_partial_line_across_renewal_cancellation() {
        let (mut writer, reader) = tokio::io::duplex(128);
        let mut input = Input::with_reader(reader, 8192, false);
        writer.write_all(b"{\"op\":").await.unwrap();
        let event = input
            .next(
                true,
                Some(tokio::time::Instant::now() + std::time::Duration::from_millis(1)),
            )
            .await
            .unwrap();
        assert!(matches!(event, Event::Renew));
        writer.write_all(b"\"read\",\"cursor\":0}\n").await.unwrap();
        let Event::Command(line) = input.next(true, None).await.unwrap() else {
            panic!("original command missing");
        };
        assert_eq!(&*line, b"{\"op\":\"read\",\"cursor\":0}");
        drop(writer);
        assert!(matches!(input.next(true, None).await.unwrap(), Event::Eof));
    }
}
