//! Bounded cancellation-safe private pipe records. No URL, body or credentials are logged.
use super::*;
use tokio::io::{AsyncBufRead, AsyncWrite};
pub(super) struct Records<R> {
    reader: R,
    pending: Vec<u8>,
}
impl<R: AsyncBufRead + Unpin> Records<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            pending: Vec::new(),
        }
    }
    pub async fn next(&mut self) -> Result<Value> {
        loop {
            let bytes = self
                .reader
                .fill_buf()
                .await
                .map_err(|_| "renderer pipe failed")?;
            if bytes.is_empty() {
                return Err("renderer closed");
            }
            let newline = bytes.iter().position(|b| *b == b'\n');
            let length = newline.unwrap_or(bytes.len());
            if self.pending.len() + length > 16384 {
                return Err("renderer record too large");
            }
            self.pending.extend_from_slice(&bytes[..length]);
            self.reader.consume(length + usize::from(newline.is_some()));
            if newline.is_some() {
                let value =
                    serde_json::from_slice(&self.pending).map_err(|_| "invalid renderer record")?;
                self.pending.clear();
                return Ok(value);
            }
        }
    }
}
pub(super) async fn send(
    writer: &mut (impl AsyncWrite + Unpin),
    value: &Value,
    done: &mut oneshot::Receiver<()>,
) -> Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| "invalid private renderer message")?;
    if bytes.len() > 16384 {
        return Err("renderer record too large");
    }
    bytes.push(b'\n');
    tokio::select! {biased; _=done=>Err("closed"), result=tokio::time::timeout(WAIT,writer.write_all(&bytes))=>result.map_err(|_|"renderer input deadline")?.map_err(|_|"renderer input failed"), }
}
