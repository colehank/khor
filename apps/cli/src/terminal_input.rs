//! Cancel-safe JSON-line input shared by both terminal controllers.
use khor_host::peer::Result;

pub enum Event {
    Command(Vec<u8>),
    Renew,
    Eof,
}
pub struct Input {
    stdin: tokio::io::Stdin,
    partial: Vec<u8>,
    commands: usize,
    limit: usize,
    empty_ends: bool,
}
impl Input {
    pub fn new(limit: usize, empty_ends: bool) -> Self {
        Self {
            stdin: tokio::io::stdin(),
            partial: Vec::new(),
            commands: 0,
            limit,
            empty_ends,
        }
    }
    pub async fn next(
        &mut self,
        negotiated: bool,
        renewal: Option<tokio::time::Instant>,
    ) -> Result<Event> {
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
                Event::Command(line)
            }
            None => Event::Eof,
        })
    }
}
pub async fn line(
    input: &mut tokio::io::Stdin,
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
