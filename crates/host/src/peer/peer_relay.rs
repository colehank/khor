//! Explicit forwarding permission intersected with the original terminal grant.
//! Records remain in PairRecord; forwarding is never implied by status pairing.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const MAX_GRANTS: usize = 8;
const MAX_TTL: u64 = 300_000;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub source: String,
    pub target: String,
    pub session: String,
    pub generation: String,
}
impl Scope {
    fn validate(&self) -> Result<()> {
        canonical(&self.source)?;
        canonical(&self.target)?;
        if self.source == self.target
            || !khor_protocol::valid_id(&self.session)
            || !khor_protocol::valid_id(&self.generation)
        {
            return error("invalid peer relay scope");
        }
        Ok(())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    pub source: String,
    pub middle: String,
    pub session: String,
    pub generation: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MiddleConfig {
    pub source: String,
    pub target: String,
    pub target_hint: String,
    pub target_grant: String,
    pub session: String,
    pub generation: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
enum Role {
    Target { terminal_grant: String },
    Middle { hint: String, target_grant: String },
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    id: String,
    scope: Scope,
    middle: String,
    admissions: BTreeMap<String, String>,
    issued: u64,
    until: u64,
    role: Role,
}
impl Grant {
    fn validate(&self, node: DeviceId) -> Result<()> {
        self.scope.validate()?;
        canonical(&self.middle)?;
        let node = node.to_string();
        if self.middle == self.scope.source
            || self.middle == self.scope.target
            || !khor_protocol::valid_id(&self.id)
            || self.until <= self.issued
            || self.until - self.issued > MAX_TTL
        {
            return error("invalid forwarding grant");
        }
        let expected: BTreeSet<_> = [&self.scope.source, &self.scope.target, &self.middle]
            .into_iter()
            .filter(|id| **id != node)
            .cloned()
            .collect();
        if expected.len() != 2
            || self.admissions.keys().cloned().collect::<BTreeSet<_>>() != expected
            || self
                .admissions
                .values()
                .any(|nonce| !khor_protocol::valid_id(nonce))
        {
            return error("invalid forwarding admissions");
        }
        match &self.role {
            Role::Target { terminal_grant } => {
                if node != self.scope.target || !khor_protocol::valid_id(terminal_grant) {
                    return error("forwarding target mismatch");
                }
            }
            Role::Middle { hint, target_grant } => {
                if node != self.middle || !khor_protocol::valid_id(target_grant) {
                    return error("forwarding middle mismatch");
                }
                validate_hint(hint)?;
            }
        }
        Ok(())
    }
    pub(super) fn involves(&self, peer: DeviceId) -> bool {
        let id = peer.to_string();
        [&self.scope.source, &self.scope.target, &self.middle].contains(&&id)
    }
    pub(super) fn locked_session(&self, node: DeviceId, peer: DeviceId) -> Option<&str> {
        (matches!(self.role, Role::Target { .. })
            && self.scope.target == node.to_string()
            && self.involves(peer))
        .then_some(self.scope.session.as_str())
    }
    #[cfg(feature = "peer-relay")]
    fn allows(&self, record: &PairRecord, actor: DeviceId, scope: &Scope, now: u64) -> bool {
        use diagnostics::{Refusal, allowed};
        let expected_actor = match self.role {
            Role::Middle { .. } => &self.scope.source,
            Role::Target { .. } => &self.middle,
        };
        allowed(Refusal::ActorMismatch, actor.to_string() == *expected_actor)
            && allowed(
                if self.scope != *scope {
                    Refusal::ScopeMismatch
                } else if now < self.issued {
                    Refusal::GrantNotYetValid
                } else if now >= self.until {
                    Refusal::GrantExpired
                } else {
                    Refusal::ScopeMismatch
                },
                khor_trust::TimedAccess {
                    subject: &self.scope.source,
                    node: &self.scope.target,
                    resource: &self.scope.session,
                    generation: &self.scope.generation,
                    operation: "forward_terminal",
                    issued_ms: self.issued,
                    until_ms: self.until,
                }
                .allows(
                    &scope.source,
                    &scope.target,
                    &scope.session,
                    &scope.generation,
                    "forward_terminal",
                    now,
                ),
            )
            && allowed(
                Refusal::AdmissionChanged,
                self.admissions.iter().all(|(id, nonce)| {
                    record.peers.contains(id) && record.admissions.get(id) == Some(nonce)
                }),
            )
            && allowed(
                Refusal::TerminalGrantChanged,
                match &self.role {
                    Role::Middle { .. } => true,
                    Role::Target { terminal_grant } => record.terminals.iter().any(|g| {
                        g.id == *terminal_grant
                            && g.subject == self.scope.source
                            && g.session == self.scope.session
                            && g.generation == self.scope.generation
                    }),
                },
            )
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    epoch: String,
    clock: u64,
    pub(super) grants: Vec<Grant>,
}
impl Record {
    pub(super) fn validate(&self, node: DeviceId) -> Result<()> {
        if !khor_protocol::valid_id(&self.epoch) || self.grants.len() > MAX_GRANTS {
            return error("invalid forwarding record");
        }
        let mut ids = BTreeSet::new();
        for grant in &self.grants {
            if !ids.insert(&grant.id) {
                return error("duplicate forwarding grant");
            }
            grant.validate(node)?;
        }
        Ok(())
    }
}
fn canonical(value: &str) -> Result<DeviceId> {
    let id: DeviceId = value.parse()?;
    if id.to_string() != value {
        return error("noncanonical forwarding identity");
    }
    Ok(id)
}
fn validate_hint(value: &str) -> Result<Address> {
    let hint: Address = value.parse()?;
    if let Address::Ip(address) = hint
        && (address.port() == 0
            || address.ip().is_unspecified()
            || address.ip().is_multicast()
            || matches!(address.ip(), std::net::IpAddr::V4(ip) if ip.is_broadcast()))
    {
        return error("forwarding needs an explicit unicast target hint");
    }
    Ok(hint)
}

#[cfg(feature = "peer-relay")]
mod service;
#[cfg(feature = "peer-relay")]
pub(in crate::peer) use service::read_lease;
#[cfg(feature = "peer-relay")]
pub(super) use service::{ClientAdmission, Gateway, Proof};
#[cfg(feature = "peer-relay")]
pub use service::{GrantInfo, RelayedTerminal};

#[cfg(feature = "peer-relay")]
mod diagnostics;
#[cfg(feature = "peer-relay")]
pub use diagnostics::{SetupDiagnostics, SetupPhase};
#[cfg(feature = "peer-relay")]
mod setup_io;
#[cfg(feature = "peer-relay")]
#[derive(Default)]
pub struct ConnectOptions {
    pub diagnostics: Option<SetupDiagnostics>,
    pub prefetch_initial: bool,
}
