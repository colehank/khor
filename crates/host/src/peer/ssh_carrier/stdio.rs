//! Safe Tokio pipe/Unix-stream adapters for fixed helper stdin/stdout only.
//! No terminal, ordinary file, TCP socket, arbitrary FD/path, or blocking worker.
use super::*;
use std::{
    io,
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::FileTypeExt,
    },
    pin::Pin,
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{
        UnixStream,
        unix::pipe::{Receiver, Sender},
    },
};
enum Kind {
    Pipe,
    Socket,
}
fn kind(fd: &OwnedFd) -> Result<Kind> {
    let file = std::fs::File::from(fd.try_clone()?);
    let kind = file.metadata()?.file_type();
    if kind.is_fifo() {
        return Ok(Kind::Pipe);
    }
    if kind.is_socket()
        && rustix::net::getsockname(fd)?.address_family() == rustix::net::AddressFamily::UNIX
        && rustix::net::sockopt::socket_type(fd)? == rustix::net::SocketType::STREAM
    {
        return Ok(Kind::Socket);
    }
    error("SSH stdio requires pipes or Unix streams, never terminals/files/TCP")
}
fn socket(fd: OwnedFd) -> Result<UnixStream> {
    let stream = std::os::unix::net::UnixStream::from(fd);
    stream.set_nonblocking(true)?;
    Ok(UnixStream::from_std(stream)?)
}
pub(super) enum Input {
    Pipe(Receiver),
    Socket(UnixStream),
}
impl Input {
    fn new(fd: OwnedFd) -> Result<Self> {
        Ok(match kind(&fd)? {
            Kind::Pipe => Self::Pipe(Receiver::from_owned_fd(fd)?),
            Kind::Socket => Self::Socket(socket(fd)?),
        })
    }
}
pub(super) enum Output {
    Pipe(Sender),
    Socket(UnixStream),
}
impl Output {
    fn new(fd: OwnedFd) -> Result<Self> {
        Ok(match kind(&fd)? {
            Kind::Pipe => Self::Pipe(Sender::from_owned_fd(fd)?),
            Kind::Socket => Self::Socket(socket(fd)?),
        })
    }
}
pub(super) fn streams() -> Result<(Input, Output)> {
    let input = std::io::stdin().as_fd().try_clone_to_owned()?;
    let output = std::io::stdout().as_fd().try_clone_to_owned()?;
    // Validate both before the mature adapters set either status nonblocking.
    kind(&input)?;
    kind(&output)?;
    Ok((Input::new(input)?, Output::new(output)?))
}
impl AsyncRead for Input {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Pipe(io) => Pin::new(io).poll_read(cx, buffer),
            Self::Socket(io) => Pin::new(io).poll_read(cx, buffer),
        }
    }
}
impl AsyncWrite for Output {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Pipe(io) => Pin::new(io).poll_write(cx, bytes),
            Self::Socket(io) => Pin::new(io).poll_write(cx, bytes),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Pipe(io) => Pin::new(io).poll_flush(cx),
            Self::Socket(io) => Pin::new(io).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Pipe(io) => Pin::new(io).poll_shutdown(cx),
            Self::Socket(io) => Pin::new(io).poll_shutdown(cx),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[tokio::test]
    async fn owned_socket_backpressure_is_cancel_safe_and_files_are_rejected() {
        let (left, right) = std::os::unix::net::UnixStream::pair().unwrap();
        rustix::net::sockopt::set_socket_send_buffer_size(&left, 4096).unwrap();
        let mut writer = Output::new(left.into()).unwrap();
        let mut reader = Input::new(right.into()).unwrap();
        writer.write_all(b"R").await.unwrap();
        let mut ready = [0];
        reader.read_exact(&mut ready).await.unwrap();
        assert_eq!(&ready, b"R");
        assert!(
            tokio::time::timeout(
                Duration::from_millis(20),
                writer.write_all(&vec![0; 1024 * 1024])
            )
            .await
            .is_err()
        );
        drop(writer);
        drop(reader);
        assert!(Output::new(tempfile::tempfile().unwrap().into()).is_err());
        assert!(Input::new(tempfile::tempfile().unwrap().into()).is_err());
        assert!(
            Input::new(std::fs::File::open("/dev/null").unwrap().into()).is_err(),
            "character devices must not be treated as a pipe; no real TTY is touched"
        );
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let fd: OwnedFd = tcp.into();
        assert!(kind(&fd).is_err());
    }
}
