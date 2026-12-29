//! A versioned approval authorizes one immutable effect, never an arbitrary next step.
use super::*;

pub const MAX_COORDINATION: u64 = 10000;
pub const MAX_MANIFESTS: usize = 128;
pub const APPROVAL_LIFETIME: u64 = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegatedCapability {
    FixturePublish,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DelegatedTarget {
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub capability: DelegatedCapability,
}
impl DelegatedTarget {
    pub fn validate(&self) -> Result<(), Error> {
        if [&self.node, &self.resource, &self.generation]
            .iter()
            .all(|s| valid_id(s))
        {
            Ok(())
        } else {
            Err(Error::Invalid)
        }
    }
}

/// Digests and references only; private Artifact bytes remain separately authorized.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestBinding {
    pub task: TaskRef,
    pub revision: u64,
    pub input_version: String,
    pub artifact: ArtifactRef,
    pub content_digest: String,
    pub byte_len: u64,
    pub initiator: Principal,
    pub source_authority: String,
    pub target: DelegatedTarget,
    /// Absent only in pre-binding historical manifests, which cannot authorize effects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_authority: Option<String>,
    pub operation: String,
}
impl ManifestBinding {
    pub fn validate(&self) -> Result<(), Error> {
        self.task.validate()?;
        self.initiator.validate()?;
        self.target.validate()?;
        if self.artifact.task != self.task
            || !valid_id(&self.artifact.artifact)
            || !valid_digest(&self.artifact.version)
            || self.revision == 0
            || self.revision > MAX_REVISIONS
            || self.byte_len > MAX_BODY as u64
            || [
                &self.input_version,
                &self.content_digest,
                &self.source_authority,
                &self.operation,
            ]
            .iter()
            .any(|s| !valid_digest(s))
            || self
                .target_authority
                .as_ref()
                .is_some_and(|proof| !valid_digest(proof))
            || self.target.node == self.task.node
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub binding: ManifestBinding,
}
impl Manifest {
    pub fn new(binding: ManifestBinding) -> Result<Self, Error> {
        binding.validate()?;
        if binding.target_authority.is_none() {
            return Err(Error::Invalid);
        }
        Ok(Self {
            id: fingerprint(&("delegation-manifest-v1", &binding))?,
            binding,
        })
    }
    pub fn validate(&self) -> Result<(), Error> {
        self.binding.validate()?;
        if !valid_digest(&self.id)
            || fingerprint(&("delegation-manifest-v1", &self.binding))? != self.id
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareManifest {
    pub task: TaskRef,
    pub revision: u64,
    pub artifact: ArtifactRef,
    pub target: DelegatedTarget,
    pub request: String,
}

/// Host constructs this from current authenticated bindings and its monotonic clock.
/// It is deliberately neither Deserialize nor Serialize: callers cannot supply it on wire.
pub struct ApprovalContext<'a> {
    pub actor: &'a Principal,
    pub approver: Option<&'a Principal>,
    pub body_authority: Option<&'a str>,
    pub target_authority: Option<&'a str>,
    pub now: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestSubmission {
    pub applied: bool,
    pub manifest: Manifest,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestStatus {
    pub manifest: Manifest,
    pub applicable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalDecision {
    pub id: String,
    pub manifest: String,
    pub approver: Principal,
    pub until: u64,
    pub applicable: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalSubmission {
    pub applied: bool,
    pub decision: ApprovalDecision,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproveManifest {
    pub manifest: String,
    pub request: String,
    pub until: u64,
}

/// Re-read by the host after admission to the writer. Never supplied over the wire.
pub struct ApprovalBinding {
    pub actor: Principal,
    pub approver: Option<Principal>,
    pub proof: Option<String>,
    pub target_proof: Option<String>,
    pub now: u64,
}
impl ApprovalBinding {
    pub fn context(&self) -> ApprovalContext<'_> {
        ApprovalContext {
            actor: &self.actor,
            approver: self.approver.as_ref(),
            body_authority: self.proof.as_deref(),
            target_authority: self.target_proof.as_deref(),
            now: self.now,
        }
    }
}

/// Only the exact grant holder sees their own decision. No admission proof,
/// private goal, body, credential or permission for another operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewOutcome {
    Pending,
    Approved { decision: String },
    Declined,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalReview {
    pub request: String,
    pub manifest: String,
    pub revision: u64,
    pub artifact: ArtifactRef,
    pub content_digest: String,
    pub byte_len: u64,
    pub target: DelegatedTarget,
    pub operation: String,
    pub until: u64,
    pub checked_at: u64,
    pub outcome: ReviewOutcome,
    /// Pending may be answered, or a past approval is still effective.
    pub applicable: bool,
}
