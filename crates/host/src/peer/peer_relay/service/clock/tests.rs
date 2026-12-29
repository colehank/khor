//! Unit tests use value-level clocks and private records. No endpoints,
//! simulated operating-system clocks or running services are needed.
use super::*;
use std::path::PathBuf;

#[test]
fn ordinary_suspend_advances_both_clocks_but_a_jump_or_reboot_is_untrusted() {
    let clock = Anchor {
        epoch: "expected".into(),
        boot: "A".into(),
        wall: 50_000,
        elapsed: 25_000,
        fenced: false,
    };
    assert_eq!(clock.logical_time("A", 410_000, 385_000), Some(410_000));
    assert_eq!(clock.logical_time("A", 53_000, 26_000), Some(51_000));
    // Smaller corrections may straddle a wall-time expiry. The grant lifetime
    // still advances exactly as far as the continuous OS clock.
    assert_eq!(clock.logical_time("A", 50_500, 26_001), Some(51_001));
    assert_eq!(clock.logical_time("A", 53_001, 26_000), None);
    assert_eq!(clock.logical_time("A", 48_999, 26_000), None);
    assert_eq!(clock.logical_time("B", 51_000, 26_000), None);
    assert_eq!(clock.logical_time("A", 49_999, 24_999), None);
    assert_eq!(clock.logical_time("A", u64::MAX, u64::MAX), None);
}

struct Lab {
    _root: tempfile::TempDir,
    path: PathBuf,
    source: String,
    target: String,
}

impl Lab {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("middle");
        let host = PeerHost::initialize(&path).unwrap();
        let pair = |name: &str| {
            let id = PeerHost::initialize(&root.path().join(name)).unwrap().id;
            host.set_pair(id, true).unwrap();
            id.to_string()
        };
        let source = pair("source");
        let target = pair("target");
        host.store
            .update_record::<PairRecord>(|record| {
                record.terminals.push(terminal::Grant {
                    subject: source.clone(),
                    session: "fixture".into(),
                    generation: "original".into(),
                    writable: true,
                    id: "original-terminal-grant".into(),
                    attachment: Some("attached".into()),
                });
                Ok(())
            })
            .unwrap();
        Self {
            _root: root,
            path,
            source,
            target,
        }
    }

    fn admin(&self) -> PeerHost {
        PeerHost::open(&self.path).unwrap()
    }

    fn gateway(&self) -> PeerHost {
        self.admin().with_peer_relay().unwrap()
    }

    fn restart_gateway(&self) -> PeerHost {
        self.wait_gateway(|| {})
    }

    fn wait_gateway(&self, mut on_contention: impl FnMut()) -> PeerHost {
        // CheckIo shuts down in the background, retaining both owner locks until
        // even idle pool threads have exited. Drop is not a completion barrier.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        loop {
            match self.admin().with_peer_relay() {
                Ok(gateway) => return gateway,
                Err(error) if terminal::contended(error.as_ref()) => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "gateway owner did not drain: {error}"
                    );
                    on_contention();
                    std::thread::yield_now();
                }
                Err(error) => panic!("gateway restart failed: {error}"),
            }
        }
    }

    fn grant(&self) -> Result<GrantInfo> {
        self.admin().grant_forward_middle(
            MiddleConfig {
                source: self.source.clone(),
                target: self.target.clone(),
                target_hint: "127.0.0.1:7777".into(),
                target_grant: "target-grant".into(),
                session: "fixture".into(),
                generation: "original".into(),
            },
            60_000,
        )
    }

    fn target_grant(&self) -> Result<GrantInfo> {
        self.admin().grant_forward_target(
            TargetConfig {
                source: self.source.clone(),
                middle: self.target.clone(),
                session: "fixture".into(),
                generation: "original".into(),
            },
            60_000,
        )
    }
    fn snapshot(&self) -> PairRecord {
        self.admin().store.read_record().unwrap().unwrap()
    }

    fn other_authority(&self) -> serde_json::Value {
        let mut record = self.snapshot();
        record.forwarding = None;
        serde_json::to_value(record).unwrap()
    }

    fn permits(&self, id: &str) -> bool {
        self.snapshot()
            .forwarding
            .unwrap()
            .grants
            .iter()
            .any(|grant| grant.id == id)
    }
}

#[test]
fn clean_restart_preserves_authority_but_reset_fences_late_observations() {
    let lab = Lab::new();
    let gateway = lab.gateway();
    let old = lab.grant().unwrap().grant;
    let old_target = lab.target_grant().unwrap().grant;
    let record = lab.snapshot();
    let previous = &record.forwarding.as_ref().unwrap().epoch;
    let other = lab.other_authority();
    drop(gateway);
    let gateway = lab.restart_gateway();
    let guard = &gateway.forwarding.as_ref().unwrap().clock;
    assert!(guard.check(&lab.snapshot()).is_ok());
    assert!(lab.permits(&old) && lab.permits(&old_target));
    guard.simulate_jump();
    assert!(guard.check(&record).is_err());
    assert!(guard.check(&record).is_err());
    assert!(!lab.permits(&old) && !lab.permits(&old_target));
    assert!(lab.grant().is_err());
    assert!(lab.target_grant().is_err());
    drop(gateway);
    let gateway = lab.restart_gateway();
    assert!(lab.grant().is_err());
    lab.admin().revoke_forward(&old).unwrap();
    lab.admin().reset_forward_epoch().unwrap_or_else(|error| {
        panic!(
            "reset_forward_epoch failed in {}: {error}",
            lab.path.display()
        )
    });
    let fresh = lab
        .grant()
        .unwrap_or_else(|error| panic!("fresh grant failed in {}: {error}", lab.path.display()))
        .grant;
    let fresh_target = lab.target_grant().unwrap().grant;
    let guard = &gateway.forwarding.as_ref().unwrap().clock;
    assert!(guard.check(&lab.snapshot()).is_ok());
    retire(&gateway.store, gateway.id, previous).unwrap();
    assert!(guard.check(&record).is_err());
    assert!(guard.check(&lab.snapshot()).is_ok());
    assert!(!lab.permits(&old) && lab.permits(&fresh));
    assert!(!lab.permits(&old_target) && lab.permits(&fresh_target));
    assert_eq!(lab.other_authority(), other);
}

#[test]
fn missing_legacy_or_incomplete_evidence_never_resurrects_grants() {
    for kind in [
        "missing",
        "truncated",
        "old_boot",
        "torn_reset",
        "invalid_digest",
    ] {
        let lab = Lab::new();
        let gateway = lab.gateway();
        let old = lab.grant().unwrap().grant;
        let other = lab.other_authority();
        let path = lab.path.join("peer-relay-clock.json");
        drop(gateway);
        match kind {
            "missing" => std::fs::remove_file(&path).unwrap(),
            "truncated" => std::fs::write(&path, b"{").unwrap(),
            _ => {
                let mut anchor = Anchor::new(false).unwrap();
                if kind != "torn_reset" {
                    anchor.epoch = lab.snapshot().forwarding.unwrap().epoch;
                }
                if kind == "old_boot" {
                    anchor.boot = "other".into();
                }
                let mut evidence = anchor.evidence().unwrap();
                if kind == "invalid_digest" {
                    evidence.digest.clear();
                }
                std::fs::write(&path, serde_json::to_vec(&evidence).unwrap()).unwrap();
            }
        }
        let _gateway = lab.restart_gateway();
        assert!(!lab.permits(&old), "{kind}");
        assert!(lab.grant().is_err(), "{kind}");
        lab.admin().reset_forward_epoch().unwrap_or_else(|error| {
            panic!(
                "reset_forward_epoch failed in {}: {error}",
                lab.path.display()
            )
        });
        let fresh = lab
            .grant()
            .unwrap_or_else(|error| panic!("fresh grant failed in {}: {error}", lab.path.display()))
            .grant;
        assert!(lab.permits(&fresh) && !lab.permits(&old));
        assert_eq!(lab.other_authority(), other);
    }
}

#[test]
fn issuance_refuses_a_legacy_owner_or_invalid_evidence_and_preserves_revoke() {
    let lab = Lab::new();
    let gateway = lab.gateway();
    let old = lab.grant().unwrap().grant;
    drop(gateway);
    let admin = lab.admin();
    let legacy = admin.store.peer_relay_gateway_lock().unwrap();
    assert!(lab.grant().is_err());
    assert!(!lab.permits(&old));
    drop(legacy);
    let _gateway = lab.restart_gateway();
    admin.reset_forward_epoch().unwrap();
    let fresh = lab
        .grant()
        .unwrap_or_else(|error| panic!("fresh grant failed in {}: {error}", lab.path.display()))
        .grant;
    std::fs::write(lab.path.join("peer-relay-clock.json"), b"{}").unwrap();
    assert!(lab.grant().is_err());
    assert!(!lab.permits(&fresh));
    admin.revoke_forward(&fresh).unwrap();
}

#[test]
fn restart_waits_for_both_owner_locks_without_admitting_a_second_instance() {
    let lab = Lab::new();
    let mut owner = Some(Arc::new(
        super::super::GatewayOwner::acquire(&lab.admin().store).unwrap(),
    ));
    let error = match lab.admin().with_peer_relay() {
        Ok(_) => panic!("second gateway acquired a live owner"),
        Err(error) => error,
    };
    assert!(terminal::contended(error.as_ref()));
    let mut attempts = 0;
    let gateway = lab.wait_gateway(|| {
        attempts += 1;
        // Deterministic release only after the retry path observed contention.
        assert!(lab.admin().store.peer_relay_clock_lock().is_err());
        drop(owner.take());
    });
    assert_eq!(attempts, 1);
    assert!(lab.admin().store.peer_relay_gateway_lock().is_err());
    assert!(lab.admin().store.peer_relay_clock_lock().is_err());
    assert!(!terminal::contended(&std::io::Error::from(
        std::io::ErrorKind::PermissionDenied
    )));
    drop(gateway);
    let _restarted = lab.restart_gateway();
}
