//! Explicit discovery consent, bound to one existing edit grant.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Discovery {
    version: u32,
    node: String,
    entries: Vec<Consent>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Consent {
    workspace: String,
    generation: String,
    grant: Access,
    batch: String,
    root: (u64, u64),
}
fn load_discovery(root: &Path, node: DeviceId) -> Result<Discovery> {
    let path = root.join("workspace-discovery.json");
    let record = match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Discovery {
            version: 1,
            node: node.to_string(),
            entries: Vec::new(),
        },
        Err(e) => return Err(e.into()),
        Ok(m) if !m.is_file() || m.file_type().is_symlink() || m.len() > 1024 * 1024 => {
            return error("invalid discovery record");
        }
        Ok(_) => khor_protocol::load(&path)?,
    };
    if record.version != 1 || record.node != node.to_string() || record.entries.len() > 512 {
        return error("invalid discovery record");
    }
    Ok(record)
}
impl PeerHost {
    /// Owner consent for one currently valid edit grant. Disabling is symmetric
    /// and remains available after expiry, revocation, or gateway shutdown.
    pub fn set_workspace_discovery(
        &self,
        id: &str,
        subject: DeviceId,
        enabled: bool,
    ) -> Result<Option<String>> {
        if !khor_protocol::valid_id(id) {
            return error("invalid workspace");
        }
        let root = self.catalog_root.as_ref().ok_or("catalog disabled")?;
        let deadline = std::time::Instant::now() + REQUEST;
        let _lock = loop {
            match khor_protocol::lock(&root.join("catalog-admin.lock")) {
                Ok(lock) => break lock,
                Err(e)
                    if terminal::contended(e.as_ref()) && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(e) => return Err(e),
            }
        };
        let record = load(root, self.id)?;
        let mut discovery = load_discovery(root, self.id)?;
        discovery
            .entries
            .retain(|e| e.workspace != id || e.grant.subject != subject.to_string());
        let batch = if enabled {
            require_live_gateway(root)?;
            let pairing: PairRecord = self.store.read_record()?.ok_or("not paired")?;
            pairing.validate(self.id)?;
            let admission = pairing
                .admissions
                .get(&subject.to_string())
                .ok_or("not admitted")?;
            let publication = record
                .publications
                .iter()
                .find(|p| p.kind == "workspace" && p.id == id)
                .ok_or("workspace not published")?;
            let now = authorization_time(now_ms()?, self.catalog_minimum()?)?;
            if !pairing.peers.contains(&subject.to_string())
                || !allowed(publication, self.id, subject, admission, now)
            {
                return error("workspace edit grant unavailable");
            }
            let grant = publication
                .grants
                .iter()
                .find(|g| g.subject == subject.to_string())
                .ok_or("grant unavailable")?;
            let identity = crate::peer::routing::discovery::identity(&publication.source)?;
            let batch = khor_protocol::token()?;
            discovery.entries.push(Consent {
                workspace: id.into(),
                generation: publication.generation.clone(),
                grant: grant.clone(),
                batch: batch.clone(),
                root: identity,
            });
            Some(batch)
        } else {
            None
        };
        if discovery.entries.len() > 512 || serde_json::to_vec(&discovery)?.len() > 1024 * 1024 {
            return error("discovery capacity");
        }
        khor_protocol::save(&root.join("workspace-discovery.json"), &discovery)?;
        Ok(batch)
    }
}

/// Revalidate consent against the live catalog; callers must repeat after I/O.
pub(crate) fn authorize(
    host: &PeerHost,
    subject: DeviceId,
    workspace: &str,
    generation: &str,
    batch: &str,
) -> Result<(PathBuf, (u64, u64))> {
    let root = host.catalog_root.as_ref().ok_or("catalog disabled")?;
    let record = load(root, host.id)?;
    require_live_gateway(root)?;
    if host
        .catalog_gateway
        .lock()
        .map_err(|_| "catalog gateway poisoned")?
        .as_deref()
        != Some(record.gateway.as_str())
    {
        return error("catalog gateway changed");
    }
    let discovery = load_discovery(root, host.id)?;
    let publication = record
        .publications
        .iter()
        .find(|p| p.kind == "workspace" && p.id == workspace && p.generation == generation)
        .ok_or("workspace unavailable")?;
    let pairing: PairRecord = host.store.read_record()?.ok_or("not paired")?;
    pairing.validate(host.id)?;
    let admission = pairing
        .admissions
        .get(&subject.to_string())
        .ok_or("not admitted")?;
    let now = authorization_time(now_ms()?, host.catalog_minimum()?)?;
    if !pairing.peers.contains(&subject.to_string())
        || !allowed(publication, host.id, subject, admission, now)
    {
        return error("workspace edit grant unavailable");
    }
    let consent = discovery
        .entries
        .iter()
        .find(|e| {
            e.workspace == workspace
                && e.generation == generation
                && e.batch == batch
                && e.grant.subject == subject.to_string()
                && publication.grants.contains(&e.grant)
        })
        .ok_or("workspace discovery disabled")?;
    Ok((publication.source.clone(), consent.root))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consent_requires_exact_grant_identity() {
        let grant = Access {
            subject: "peer".into(),
            admission: "admission".into(),
            gateway: "gateway".into(),
            issued_ms: 1,
            until_ms: 2,
            id: "original".into(),
        };
        let mut reissued = grant.clone();
        reissued.id = "replacement".into();
        assert!(grant != reissued);
        reissued = grant.clone();
        reissued.admission = "replacement".into();
        assert!(grant != reissued);
        reissued = grant.clone();
        reissued.gateway = "replacement".into();
        assert!(grant != reissued);
    }
    #[test]
    fn unknown_sidecar_versions_are_not_current() {
        let record: Discovery =
            serde_json::from_str(r#"{"version":2,"node":"node","entries":[]}"#).unwrap();
        assert_ne!(record.version, 1);
        assert!(
            serde_json::from_str::<Discovery>(
                r#"{"version":1,"node":"node","entries":[],"extra":true}"#
            )
            .is_err()
        );
    }
}
