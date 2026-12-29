//! Only local terminal owners can offer an immutable text selection. A CLI
//! observer, remote guest or native session has no conversion to this scope.
use super::{SessionHandle, check_private_dir};
use khor_host::markdown::{
    Access, Error, Execution, Export, MAX_SELECTION, Owner, Preview, Source,
};
use std::{
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone)]
pub struct Package {
    root: PathBuf,
    digest: [u8; 32],
}
impl Package {
    /// The reviewed hash must be provided independently of the catalog.
    pub fn trusted_local(root: PathBuf, hash: &str) -> Option<Self> {
        if !root.is_absolute() || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut digest = [0u8; 32];
        for (i, byte) in digest.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Self { root, digest })
    }
}

/// A frozen projection of logical lines. Viewport wrapping, terminal refreshes
/// and output eviction cannot move a selection to a different range.
pub struct Lines {
    text: String,
    starts: Vec<usize>,
    anchor: Option<usize>,
    extent: Option<usize>,
}
impl Lines {
    pub fn snapshot(text: &str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self {
            text: text.to_owned(),
            starts,
            anchor: None,
            extent: None,
        }
    }
    pub fn count(&self) -> usize {
        self.starts.len()
    }
    pub fn row(&self, index: usize) -> Option<&str> {
        let start = *self.starts.get(index)?;
        Some(&self.text[start..self.end(index)])
    }
    fn end(&self, index: usize) -> usize {
        self.starts
            .get(index + 1)
            .map_or(self.text.len(), |next| next - 1)
    }
    pub fn select(&mut self, index: usize) {
        if index >= self.count() {
            return;
        }
        if self.anchor.is_none() || self.extent.is_some() {
            self.anchor = Some(index);
            self.extent = None;
        } else {
            self.extent = Some(index);
        }
    }
    pub fn range(&self) -> Option<std::ops::RangeInclusive<usize>> {
        let start = self.anchor?;
        let end = self.extent.unwrap_or(start);
        Some(start.min(end)..=start.max(end))
    }
    pub fn selected(&self) -> Option<&str> {
        let range = self.range()?;
        let text = &self.text[self.starts[*range.start()]..self.end(*range.end())];
        (!text.is_empty() && text.len() <= MAX_SELECTION).then_some(text)
    }
}

/// Keep this in the view, never the worker. Changing tabs, revoking, closing
/// or cancelling the view invalidates pending results and pending saves.
#[derive(Default)]
pub struct Lifetime(Arc<AtomicBool>);
impl Drop for Lifetime {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}
impl Lifetime {
    pub fn bind(&self, handle: SessionHandle, package: Package) -> Request {
        Request {
            handle,
            package,
            closed: self.0.clone(),
        }
    }
}
pub struct Request {
    handle: SessionHandle,
    package: Package,
    closed: Arc<AtomicBool>,
}

struct LocalSource {
    request: Request,
    grant: String,
    selection: Arc<OnceLock<String>>,
}

impl Source for LocalSource {
    fn confirm(&self) -> Option<Access> {
        let request = &self.request;
        let key = request.handle.key();
        if request.closed.load(Ordering::Acquire)
            || key.native_id.is_some()
            || request.handle.is_retired()
        {
            return None;
        }
        check_private_dir(&request.package.root).ok()?;
        // This non-mutating call revalidates the private owner, source inode,
        // session, generation and authenticated endpoint before and after IPC.
        let info = request.handle.terminal_info().ok()?;
        if request.closed.load(Ordering::Acquire) || info.held || !info.can_claim {
            return None;
        }
        Some(Access::Owner(Owner {
            subject: key.source.owner.to_string(),
            source: format!("{}-{}", key.source.device, key.source.inode),
            session: key.id,
            generation: key.generation,
            grant: format!("{}-{}", self.grant, info.controller_epoch),
        }))
    }
    fn selection(&self) -> Option<String> {
        if self.request.closed.load(Ordering::Acquire) {
            return None;
        }
        self.selection.get().cloned()
    }
}

pub struct Draft {
    export: Export<LocalSource>,
    selection: Arc<OnceLock<String>>,
}
pub struct Document(Preview<LocalSource>);
impl Request {
    /// Called on a worker before enabling selection. No helper is started.
    pub fn authorize(self) -> Result<Draft, Error> {
        let selection = Arc::new(OnceLock::new());
        let package = self.package.clone();
        let source = LocalSource {
            request: self,
            grant: khor_protocol::token().map_err(|_| Error::Unavailable)?,
            selection: selection.clone(),
        };
        let export = Export::prepare(
            source,
            &package.root,
            Execution::TrustedLocal(package.digest),
        )?;
        Ok(Draft { export, selection })
    }
}
impl Draft {
    pub fn preview(self, lines: &Lines) -> Result<(Document, String), Error> {
        let text = lines.selected().ok_or(Error::InvalidSelection)?;
        self.selection
            .set(text.to_owned())
            .map_err(|_| Error::InvalidSelection)?;
        let preview = self.export.preview()?;
        let document = preview.text()?.to_owned();
        Ok((Document(preview), document))
    }
}
impl Document {
    pub fn save_new(self, path: &std::path::Path) -> Result<(), Error> {
        self.0.save_new(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use khor_protocol::{Op, Reply, TerminalGeometry, TerminalInfo, receive, send};
    use std::net::{Ipv4Addr, TcpListener};

    #[test]
    fn selection_is_explicit_frozen_exact_and_bounded() {
        let mut text = String::from("secret\n标题\n\n🌐\nother");
        let mut lines = Lines::snapshot(&text);
        text.clear();
        assert_eq!(lines.selected(), None);
        lines.select(3);
        assert_eq!(lines.selected(), Some("🌐"));
        lines.select(1);
        assert_eq!(lines.selected(), Some("标题\n\n🌐"));
        lines.select(2);
        assert_eq!(lines.selected(), None);
        let mut large = Lines::snapshot(&"a".repeat(MAX_SELECTION + 1));
        large.select(0);
        assert_eq!(large.selected(), None);
    }

    #[test]
    fn both_explicit_trust_and_live_controller_authority_are_required() {
        let (dir, sessions, mut session) = super::super::tests::fixture();
        let digest = "0a".repeat(32);
        assert!(Package::trusted_local("relative".into(), &digest).is_none());
        assert!(Package::trusted_local(dir.path().into(), "invalid").is_none());
        let package = Package::trusted_local(dir.path().into(), &digest).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        session.endpoint.port = listener.local_addr().unwrap().port();
        khor_protocol::save(
            &dir.path().join("sessions/session-one/session.json"),
            &session,
        )
        .unwrap();
        let handle = sessions.attach(&session.id).unwrap();
        let lifetime = Lifetime::default();
        let source = LocalSource {
            request: lifetime.bind(handle, package),
            grant: "action".into(),
            selection: Arc::new(OnceLock::new()),
        };
        let worker = std::thread::spawn(move || {
            for (epoch, held, can_claim) in [
                (0, false, true),
                (1, false, true),
                (1, true, false),
                (1, false, false),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let frame: khor_protocol::Request = receive(&mut stream).unwrap();
                assert!(frame.cookie == session.endpoint.cookie);
                assert!(
                    matches!(frame.op,Op::TerminalInfo {session: id, generation} if id == session.id && generation == session.generation)
                );
                send(
                    &mut stream,
                    &Reply::yes(TerminalInfo {
                        generation: session.generation.clone(),
                        controller_epoch: epoch,
                        held,
                        can_claim,
                        geometry: TerminalGeometry {
                            columns: 80,
                            rows: 24,
                        },
                    }),
                )
                .unwrap();
            }
        });
        let first = source.confirm().unwrap();
        let next = source.confirm().unwrap();
        assert_ne!(first, next);
        assert_eq!(source.confirm(), None);
        assert_eq!(source.confirm(), None);
        worker.join().unwrap();
        source.selection.set("selected".into()).unwrap();
        assert!(source.selection().is_some());
        drop(lifetime);
        assert_eq!(source.selection(), None);
        assert_eq!(source.confirm(), None);
    }
}
