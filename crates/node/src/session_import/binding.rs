//! The observation ID predates provider profiles. Keep it stable for existing
//! names and pins, but never use that ID alone to resume a different store.
use super::*;
use crate::session_content::{Observation, read_metadata, write_metadata};

const CONFLICT: &str = "Session import is unavailable: identity_conflict";

#[derive(Serialize, Deserialize)]
struct Source {
    registration: String,
    fingerprint: String,
}

fn path(root: &Path, id: &SessionId) -> PathBuf {
    root.join(".khor/import-sources")
        .join(format!("{}.json", blake3::hash(id.0.as_bytes()).to_hex()))
}

/// Keep both command arguments and configuration paths out of action receipts.
pub(super) fn fingerprint(root: &Path, spec: &AgentSpec) -> Result<String, String> {
    let profile = exclusive::profile(root, spec);
    let key = match &spec.origin {
        Some(khor_sync::agents::Origin::Builtin { id }) => {
            serde_json::to_vec(&("builtin", id, profile))
        }
        _ => serde_json::to_vec(&("command", spec, profile)),
    }
    .map_err(|e| e.to_string())?;
    Ok(blake3::hash(&key).to_hex().to_string())
}

pub(crate) fn registration(
    root: &Path,
    id: &SessionId,
    spec: &AgentSpec,
) -> Result<Option<String>, String> {
    let Some(bytes) = read_metadata(&path(root, id))? else {
        return Ok(None);
    };
    let source: Source = serde_json::from_slice(&bytes).map_err(|_| CONFLICT.to_owned())?;
    if source.fingerprint != fingerprint(root, spec)? || source.registration.is_empty() {
        return Err(CONFLICT.into());
    }
    Ok(Some(source.registration))
}

/// Caller holds the execution home's per-source admission lock. Binding can
/// survive a failed or interrupted start, but never publishes a session.
pub(super) fn bind(
    root: &Path,
    id: &SessionId,
    agent: &str,
    spec: &AgentSpec,
) -> Result<(), String> {
    if registration(root, id, spec)?.is_some() {
        return Ok(());
    }
    let source = Source {
        registration: agent.into(),
        fingerprint: fingerprint(root, spec)?,
    };
    write_metadata(
        &path(root, id),
        &serde_json::to_vec(&source).map_err(|e| e.to_string())?,
    )
}

pub(crate) fn require_native(root: &Path, record: &Observation) -> Result<String, String> {
    let spec = record.import_spec.as_ref().ok_or(CONFLICT)?;
    registration(root, &record.id, spec)?.ok_or_else(|| CONFLICT.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_import_receipts_hide_arguments_and_reject_profile_changes() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let id = SessionId("observe/fake".into());
        let mut spec =
            AgentSpec::from_argv(&["agent".into(), "synthetic-private-argument".into()]).unwrap();
        bind(root, &id, "custom", &spec).unwrap();
        let bytes = std::fs::read_to_string(path(root, &id)).unwrap();
        assert!(!bytes.contains("synthetic-private-argument"));
        assert_eq!(
            registration(root, &id, &spec).unwrap().as_deref(),
            Some("custom")
        );
        spec.args.push("--another-account".into());
        assert!(bind(root, &id, "custom", &spec).is_err());
        assert_eq!(std::fs::read_to_string(path(root, &id)).unwrap(), bytes);
        assert!(Observation::all(root).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn session_import_store_retarget_does_not_transfer_the_original_claim() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let id = SessionId("observe/native".into());
        let spec = crate::agent_registry::builtin("codex-acp")
            .unwrap()
            .spec()
            .unwrap();
        for name in ["one", "two"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        let link = root.join(".codex");
        symlink(root.join("one"), &link).unwrap();
        bind(root, &id, "alias", &spec).unwrap();
        std::fs::remove_file(&link).unwrap();
        symlink(root.join("two"), &link).unwrap();
        assert!(registration(root, &id, &spec).is_err());
    }
}
