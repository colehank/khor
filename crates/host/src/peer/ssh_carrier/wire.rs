//! Fixed-size allocation preamble; no paths, commands or credentials.
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const HEADER: usize = 1024;
pub(super) async fn read<T: serde::de::DeserializeOwned>(
    reader: &mut (impl AsyncRead + Unpin),
) -> Result<T> {
    let size = reader.read_u32().await? as usize;
    if size == 0 || size > HEADER {
        return error("SSH carrier preamble length rejected");
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}
pub(super) async fn write(
    writer: &mut (impl AsyncWrite + Unpin),
    value: &impl Serialize,
) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.is_empty() || bytes.len() > HEADER {
        return error("SSH carrier preamble length rejected");
    }
    writer.write_u32(bytes.len() as u32).await?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn preamble_limit_and_unknown_fields_fail_before_stream_admission() {
        let (mut write_side, mut read_side) = tokio::io::duplex(16);
        write_side.write_u32(1025).await.unwrap();
        assert!(read::<Hello>(&mut read_side).await.is_err());
        let (mut write_side, mut read_side) = tokio::io::duplex(2048);
        write(
            &mut write_side,
            &serde_json::json!({"version":1,"path":"not-an-allowed-field"}),
        )
        .await
        .unwrap();
        assert!(read::<Ready>(&mut read_side).await.is_err());
    }
}
