//! A minimal effect receipt contains no Artifact body or reusable execution authority.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegationPhase {
    Pending,
    Working,
    NeedsReconciliation,
    Complete,
    Denied,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationReceipt {
    pub operation: String,
    pub manifest: String,
    pub decision: String,
    pub content_digest: String,
    pub publisher: String,
    pub publication: String,
}
impl PublicationReceipt {
    pub fn validate(&self, manifest: &Manifest, decision: &str) -> Result<(), Error> {
        if self.decision != decision
            || !valid_digest(&self.decision)
            || self.operation != manifest.binding.operation
            || self.manifest != manifest.id
            || self.content_digest != manifest.binding.content_digest
            || !valid_digest(&self.publisher)
            || !valid_digest(&self.publication)
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DelegationStatus {
    pub manifest: String,
    pub decision: String,
    pub operation: String,
    pub phase: DelegationPhase,
    pub receipt: Option<PublicationReceipt>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DelegationSubmission {
    pub applied: bool,
    pub status: DelegationStatus,
}
