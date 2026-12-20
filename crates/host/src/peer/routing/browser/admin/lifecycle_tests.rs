//! Hold an inherited lock description in a real child, using only safe std I/O.
use super::*;
use std::{
    io::{Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream as BlockingStream},
    process::{Child, Command, Stdio},
};

struct Inherited {
    child: Child,
    release: BlockingStream,
}
impl Inherited {
    fn ready(owner: &File) -> Self {
        let (mut ready, signal) = BlockingStream::pair().unwrap();
        let (release, wait) = BlockingStream::pair().unwrap();
        ready
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        // A normal fork also inherits the same open file description before
        // CLOEXEC takes effect. Explicit stdin inheritance holds exactly that
        // kernel lock state past exec, making the window deterministic.
        let child = Command::new("python3")
            .args(["-c", "import os; os.write(1,b'R'); os.read(2,1)"])
            .stdin(Stdio::from(owner.try_clone().unwrap()))
            .stdout(Stdio::from(OwnedFd::from(signal)))
            .stderr(Stdio::from(OwnedFd::from(wait)))
            .spawn()
            .unwrap();
        let inherited = Self { child, release };
        let mut byte = [0];
        ready.read_exact(&mut byte).unwrap();
        assert_eq!(&byte, b"R");
        inherited
    }
    fn finish(mut self) {
        self.release.write_all(b"X").unwrap();
        assert!(self.child.wait().unwrap().success());
    }
}
impl Drop for Inherited {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[tokio::test]
async fn inherited_description_cannot_delay_rebind_or_unlock_its_successor() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("host");
    let host = PeerHost::initialize(&directory)
        .unwrap()
        .with_catalog(&directory)
        .unwrap();
    let endpoint = Arc::new(
        host.bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap()
            .enable_routing(),
    );
    let host = host.with_routing(endpoint.clone()).unwrap();
    let admin = BrowserAdmin::bind(host.clone(), &directory).unwrap();
    let mut inherited = Inherited::ready(&admin._owner);
    assert!(inherited.child.try_wait().unwrap().is_none());
    assert!(
        BrowserAdmin::bind(host.clone(), &directory).is_err(),
        "the live owner must exclude a second owner"
    );
    drop(admin);
    let path = directory.join("browser.sock");
    assert!(!path.exists());
    let replacement = BrowserAdmin::bind(host.clone(), &directory).unwrap();
    let metadata = std::fs::symlink_metadata(&path).unwrap();
    assert!(BrowserAdmin::bind(host.clone(), &directory).is_err());
    inherited.finish();
    // Late close of the old inherited description must neither unlink the new
    // socket nor unlock the new owner's independent file description.
    let current = std::fs::symlink_metadata(&path).unwrap();
    assert_eq!(
        (current.dev(), current.ino()),
        (metadata.dev(), metadata.ino())
    );
    assert!(BrowserAdmin::bind(host.clone(), &directory).is_err());
    drop(replacement);
    let last = BrowserAdmin::bind(host, &directory).unwrap();
    // A replaced pathname must survive the old owner's Drop too. This private
    // listener deliberately replaces only our own socket while its FD is open.
    std::fs::remove_file(&path).unwrap();
    let replaced = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let before = std::fs::symlink_metadata(&path).unwrap();
    drop(last);
    let after = std::fs::symlink_metadata(&path).unwrap();
    assert_eq!((before.dev(), before.ino()), (after.dev(), after.ino()));
    drop(replaced);
    std::fs::remove_file(&path).unwrap();
    endpoint.close().await;
}
