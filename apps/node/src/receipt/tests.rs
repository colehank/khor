use super::*;
use khor_protocol::{fail, lock, token};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::PathBuf,
    time::Instant,
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("receipt-{}", token().unwrap()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> PathBuf {
        self.0.join("host.lock")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn concurrent_reconciliation_readers_never_call_a_stale_listener() {
    let dir = Scratch::new();
    let path = dir.path();
    drop(lock(&path).unwrap());
    fs::write(&path, b"owner").unwrap();
    let read = || source(&dir.0, || panic!("observer mistaken for host")).unwrap();
    let first = read();
    let second = read();
    assert!(matches!(first, Source::Retained(Some(_))));
    assert!(matches!(second, Source::Retained(Some(_))));
    assert!(lock(&path).is_err());
    drop(first);
    assert!(lock(&path).is_err());
    drop(second);
    assert!(lock(&path).is_ok());
    assert_eq!(fs::read(path).unwrap(), b"owner");
}

#[test]
fn missing_or_unsafe_owner_never_creates_or_contacts_a_listener() {
    let dir = Scratch::new();
    let path = dir.path();
    let reject = || assert!(source(&dir.0, || panic!("unverified listener")).is_err());
    reject();
    assert!(!path.exists());
    let file = dir.0.join("private");
    drop(lock(&file).unwrap());
    symlink(&file, &path).unwrap();
    reject();
    fs::remove_file(&path).unwrap();
    fs::hard_link(&file, &path).unwrap();
    reject();
    fs::remove_file(&file).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    reject();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    reject();
}

#[test]
fn live_publisher_retains_authority_over_a_visible_record() {
    let dir = Scratch::new();
    let path = dir.path();
    let host = lock(&path).unwrap();
    for reply in [Reply::no("denied"), Reply::yes("unknown")] {
        let mut probes = 0;
        let mut calls = 0;
        let result = lookup(
            || {
                probes += 1;
                probe(&path)
            },
            || {
                calls += 1;
                Ok(reply.clone())
            },
        )
        .unwrap();
        let Source::Live(actual) = result else {
            panic!("bypassed live publisher")
        };
        assert_eq!((actual.ok, actual.value), (reply.ok, reply.value));
        assert_eq!((probes, calls), (1, 1));
    }
    let mut probes = 0;
    let result = lookup(
        || {
            probes += 1;
            probe(&path)
        },
        || fail("listener closing"),
    )
    .unwrap();
    assert!(matches!(result, Source::Retained(None)));
    assert_eq!(probes, 2);
    let result = source(&dir.0, || {
        drop(host);
        fail("host exited")
    })
    .unwrap();
    assert!(matches!(result, Source::Retained(Some(_))));
}

#[test]
fn failed_ownership_recheck_cannot_publish() {
    let mut probes = 0;
    let result = lookup(
        || {
            probes += 1;
            if probes == 1 {
                Ok(None)
            } else {
                fail("filesystem error")
            }
        },
        || fail("lost reply"),
    );
    assert!(result.is_err());
    assert_eq!(probes, 2);
}

#[test]
#[ignore = "manual paired measurement of live-owner reads on the test volume"]
fn owner_cost() {
    let dir = Scratch::new();
    let path = dir.path();
    let _host = lock(&path).unwrap();
    let mut samples = [Vec::new(), Vec::new()];
    for round in 0..64 {
        for pass in 0..2 {
            let kind = (round + pass) % 2;
            let start = Instant::now();
            if kind == 0 {
                let old = lock(&path).unwrap_err();
                assert!(matches!(
                    old.downcast_ref::<fs::TryLockError>(),
                    Some(fs::TryLockError::WouldBlock)
                ));
            } else {
                assert!(probe(&path).unwrap().is_none());
            }
            samples[kind].push(start.elapsed().as_nanos());
        }
    }
    for (name, mut ns) in ["original", "candidate"].into_iter().zip(samples) {
        ns.sort_unstable();
        println!(
            "{name} n={} median_ns={} p95_ns={} max_ns={}",
            ns.len(),
            ns[32],
            ns[60],
            ns[63]
        );
    }
}
