//! ConPTY startup only. Adapted from Khor's existing InitialCursor handshake.
//! Finish before publishing the session so no user Input can race the reply.

/// Covers every pre-publication failure, including a stalled cursor query,
/// reader/writer setup and durable record publication.
#[cfg(windows)]
pub(super) struct Pending<'a>(Option<&'a mut dyn portable_pty::Child>);

#[cfg(windows)]
impl<'a> Pending<'a> {
    pub(super) fn new(child: &'a mut dyn portable_pty::Child) -> Self {
        Self(Some(child))
    }
    pub(super) fn published(mut self) {
        self.0.take();
    }
}

#[cfg(windows)]
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        use std::time::{Duration, Instant};
        if let Some(child) = self.0.take() {
            let _ = child.kill();
            let until = Instant::now() + Duration::from_millis(500);
            while Instant::now() < until {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            eprintln!("ConPTY cleanup unconfirmed after startup failure");
        }
    }
}

#[cfg(windows)]
type Reader = Box<dyn std::io::Read + Send>;
#[cfg(windows)]
type Writer = Box<dyn std::io::Write + Send>;

#[cfg(windows)]
pub(super) fn attach(
    mut reader: Reader,
    mut writer: Writer,
) -> khor_protocol::Result<(Reader, Writer)> {
    use std::io::{Cursor, Read, Write};
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let result = (|| -> khor_protocol::Result<(Reader, Writer)> {
            let mut cursor = InitialCursor::default();
            let mut bytes = [0; 4096];
            loop {
                let n = reader.read(&mut bytes)?;
                if n == 0 {
                    return khor_protocol::fail("ConPTY lost during startup");
                }
                let (output, respond) = cursor.feed(&bytes[..n]);
                if respond {
                    writer.write_all(b"\x1b[1;1R")?;
                    writer.flush()?;
                }
                if cursor.done {
                    return Ok((Box::new(Cursor::new(output).chain(reader)), writer));
                }
            }
        })();
        let _ = tx.send(result);
    });
    rx.recv_timeout(std::time::Duration::from_secs(2))?
}

/// portable-pty creates ConPTY with INHERIT_CURSOR. A new managed screen
/// starts at its origin; consume this one bootstrap query before replay so a
/// later viewer cannot answer it again. Subsequent child queries stay intact.
#[derive(Default)]
struct InitialCursor {
    pending: Vec<u8>,
    done: bool,
}

impl InitialCursor {
    fn feed(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        const REQUEST: &[u8] = b"\x1b[6n";
        if self.done {
            return (bytes.to_vec(), false);
        }
        self.pending.extend_from_slice(bytes);
        if self.pending.starts_with(REQUEST) {
            self.done = true;
            (self.pending.split_off(REQUEST.len()), true)
        } else if REQUEST.starts_with(&self.pending) {
            (Vec::new(), false)
        } else {
            self.done = true;
            (std::mem::take(&mut self.pending), false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conpty_initial_cursor_query_is_consumed_once_across_reads() {
        let request = b"\x1b[6n";
        for split in 0..=request.len() {
            let mut cursor = InitialCursor::default();
            let (mut output, first) = cursor.feed(&request[..split]);
            let mut rest = request[split..].to_vec();
            rest.extend_from_slice(b"prompt\x1b[6n");
            let (tail, second) = cursor.feed(&rest);
            output.extend(tail);
            assert_eq!(usize::from(first) + usize::from(second), 1);
            assert_eq!(output, b"prompt\x1b[6n");
            assert_eq!(cursor.feed(request), (request.to_vec(), false));
        }
    }

    #[test]
    fn cursor_bootstrap_preserves_output_that_is_not_the_initial_query() {
        for output in [b"hello".as_slice(), b"\x1b[5n", b"\x1b]133;B\x07"] {
            let mut cursor = InitialCursor::default();
            let mut seen = Vec::new();
            for byte in output {
                let (bytes, reply) = cursor.feed(&[*byte]);
                assert!(!reply);
                seen.extend(bytes);
            }
            assert_eq!(seen, output);
            assert_eq!(cursor.feed(b"\x1b[6n"), (b"\x1b[6n".to_vec(), false));
        }
    }

    #[cfg(windows)]
    #[test]
    fn blocked_start_reaps_real_conpty_child() {
        use std::{
            io::Read,
            sync::mpsc,
            time::{Duration, Instant},
        };
        // Withhold the real cursor query from the handshake until it times out.
        struct Gate(Reader, mpsc::Receiver<()>);
        impl Read for Gate {
            fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
                let _ = self.1.recv();
                self.0.read(bytes)
            }
        }
        let pty = portable_pty::native_pty_system()
            .openpty(Default::default())
            .unwrap();
        let mut command = portable_pty::CommandBuilder::new(std::env::var_os("ComSpec").unwrap());
        command.args(["/d", "/q"]);
        let mut child = pty.slave.spawn_command(command).unwrap();
        drop(pty.slave);
        let (tx, rx) = mpsc::channel();
        let start = Instant::now();
        {
            let _pending = Pending::new(child.as_mut());
            let reader = Gate(pty.master.try_clone_reader().unwrap(), rx);
            let err = attach(Box::new(reader), pty.master.take_writer().unwrap())
                .err()
                .unwrap();
            assert!(matches!(
                err.downcast_ref::<mpsc::RecvTimeoutError>(),
                Some(mpsc::RecvTimeoutError::Timeout)
            ));
        }
        assert!(start.elapsed() >= Duration::from_secs(2));
        assert!(child.try_wait().unwrap().is_some());
        drop(tx);
    }
}
