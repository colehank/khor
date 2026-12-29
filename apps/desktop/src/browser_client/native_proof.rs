//! QA-only capability for one synthetic acceptance run. No general capture API.
use super::*;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::{Arc, Mutex},
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Before,
    After,
    Revoked,
}
impl Slot {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "before" => Some(Self::Before),
            "after" => Some(Self::After),
            "revoked" => Some(Self::Revoked),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::After => "after",
            Self::Revoked => "revoked",
        }
    }
}
#[derive(Clone)]
pub struct Capability {
    root: PathBuf,
    port: u16,
    token: String,
    slots: Arc<Mutex<(u8, u8)>>,
}
fn private_read(path: &Path, owner: u32, limit: u64) -> Result<Vec<u8>> {
    let before = fs::symlink_metadata(path).map_err(|_| "proof file unavailable")?;
    let safe = |m: &fs::Metadata| {
        m.is_file()
            && m.uid() == owner
            && m.mode() & 0o777 == 0o600
            && m.nlink() == 1
            && m.len() <= limit
    };
    if !safe(&before) {
        return Err("proof file unsafe");
    }
    let mut file = File::open(path).map_err(|_| "proof file unavailable")?;
    let opened = file.metadata().map_err(|_| "proof file unavailable")?;
    let after = fs::symlink_metadata(path).map_err(|_| "proof file unavailable")?;
    if !safe(&opened)
        || !safe(&after)
        || opened.dev() != before.dev()
        || opened.ino() != before.ino()
        || after.dev() != before.dev()
        || after.ino() != before.ino()
    {
        return Err("proof file changed");
    }
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "proof file read failed")?;
    if bytes.len() as u64 > limit {
        return Err("proof file oversized");
    };
    Ok(bytes)
}
impl Capability {
    pub fn authorize(
        root: PathBuf,
        report: Option<&Path>,
        commands: Option<&Path>,
        manager: Option<&Path>,
        cache: Option<&Path>,
        selected: &[PathBuf],
    ) -> Result<Self> {
        khor_protocol::check_private_dir(&root).map_err(|_| "proof root unsafe")?;
        if !root.is_absolute()
            || root.canonicalize().ok().as_ref() != Some(&root)
            || report != Some(root.join("gui.json").as_path())
            || commands != Some(root.join("commands.json").as_path())
            || manager != Some(root.join("a").as_path())
            || cache != Some(root.join("cache").as_path())
            || selected != [root.join("selected.txt")]
        {
            return Err("proof acceptance binding mismatch");
        }
        let owner = fs::metadata(&root)
            .map_err(|_| "proof root unavailable")?
            .uid();
        if private_read(&root.join("selected.txt"), owner, 64)? != b"synthetic progress task\n" {
            return Err("proof task is not synthetic");
        }
        let manifest: Value = serde_json::from_slice(&private_read(
            &root.join("qa-browser-proof.json"),
            owner,
            512,
        )?)
        .map_err(|_| "proof manifest invalid")?;
        let values = manifest.as_object().ok_or("proof manifest invalid")?;
        let port = manifest["port"]
            .as_u64()
            .filter(|v| *v > 0 && *v <= u64::from(u16::MAX))
            .ok_or("proof manifest invalid")? as u16;
        let token = manifest["nonce"]
            .as_str()
            .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("proof manifest invalid")?
            .to_owned();
        if values.len() != 3 || manifest["version"].as_u64() != Some(1) {
            return Err("proof manifest invalid");
        }
        Ok(Self {
            root,
            port,
            token,
            slots: Arc::new(Mutex::new((0, 0))),
        })
    }
    pub fn permits(&self, configuration: &Configuration, url: &str) -> bool {
        matches!(configuration.helper, Renderer::Bundled)
            && matches!(&configuration.selection, Selection::Borrowed(selected) if selected.exit.target.ip().is_loopback() && selected.exit.target.port()==self.port && selected.authority.eq_ignore_ascii_case(&format!("borrowed.test:{}",self.port)))
            && configuration.data == self.root.join("a")
            && configuration.cache == self.root.join("cache")
            && self.permits_url(url)
    }
    fn permits_url(&self, value: &str) -> bool {
        url::Url::parse(value).is_ok_and(|u| {
            u.scheme() == "http"
                && u.host_str() == Some("borrowed.test")
                && u.port() == Some(self.port)
                && u.username().is_empty()
                && u.password().is_none()
                && u.query().is_none()
                && u.fragment().is_none()
                && u.path() == "/new"
        })
    }
    pub fn claim(&self, slot: Slot) -> Result<()> {
        let mut state = self.slots.lock().map_err(|_| "proof state unavailable")?;
        match slot {
            Slot::Before if state.0 == 0 => state.0 = 1,
            Slot::After if state.0 == 1 && state.1 == 1 => state.0 = 3,
            Slot::Revoked if state.0 == 3 && state.1 == 3 => state.0 = 7,
            _ => return Err("proof slot already used or out of order"),
        };
        Ok(())
    }
    pub fn prepare(&self, rules: &Path) -> Result<()> {
        khor_protocol::check_private_dir(rules).map_err(|_| "proof renderer root unsafe")?;
        let marker = rules.join("qa-native-proof.json");
        let value = json!({"version":1,"port":self.port,"token":self.token});
        if marker.exists() {
            let owner = fs::metadata(rules)
                .map_err(|_| "proof renderer root unavailable")?
                .uid();
            let previous: Value = serde_json::from_slice(&private_read(&marker, owner, 512)?)
                .map_err(|_| "proof marker invalid")?;
            if previous != value {
                return Err("proof marker changed");
            };
            return Ok(());
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(marker)
            .map_err(|_| "proof marker unavailable")?;
        file.write_all(value.to_string().as_bytes())
            .map_err(|_| "proof marker failed")?;
        Ok(())
    }
    pub fn command(&self, slot: Slot, ticket: &str) -> Value {
        json!({"action":"qa_native_proof","ticket":ticket,"proofSlot":slot.name(),"proofPort":self.port,"proofToken":self.token})
    }
    pub fn publish(&self, slot: Slot, rules: &Path, event: &Value) -> Result<Value> {
        if event["slot"] != slot.name() {
            return Err("proof slot mismatch");
        }
        if slot == Slot::Revoked {
            if event["status"] != "revoked" || event["snapshot_taken"] != false {
                return Err("proof revocation not observed");
            }
            return Ok(json!({"slot":"revoked","revoked":true,"snapshot_taken":false}));
        }
        if event["status"] != "captured"
            || event["same_instance"] != true
            || event["same_generation"] != true
            || event["body_verified"] != true
        {
            return Err("proof native eligibility failed");
        }
        let name = format!("qa-native-proof-{}.png", slot.name());
        let owner = fs::metadata(rules)
            .map_err(|_| "proof root unavailable")?
            .uid();
        let bytes = private_read(&rules.join(&name), owner, 8 * 1024 * 1024)?;
        let image = image::load_from_memory(&bytes)
            .map_err(|_| "proof PNG invalid")?
            .into_rgba8();
        let (width, height) = image.dimensions();
        if width == 0
            || height == 0
            || width > 2048
            || height > 2048
            || event["width"] != width
            || event["height"] != height
        {
            return Err("proof image dimensions invalid");
        }
        let ink = image
            .pixels()
            .filter(|p| p.0[3] > 25 && p.0[..3].iter().copied().min().unwrap_or(255) < 199)
            .count();
        if ink <= 100 {
            return Err("proof native pixels blank");
        }
        khor_protocol::check_private_dir(&self.root).map_err(|_| "proof root changed")?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.root.join(&name))
            .map_err(|_| "proof output unavailable")?;
        output
            .write_all(&bytes)
            .and_then(|_| output.sync_all())
            .map_err(|_| "proof output failed")?;
        fs::remove_file(rules.join(name)).map_err(|_| "proof temporary cleanup failed")?;
        let mut state = self.slots.lock().map_err(|_| "proof state unavailable")?;
        state.1 |= if slot == Slot::Before { 1 } else { 2 };
        Ok(
            json!({"slot":slot.name(),"width":width,"height":height,"same_instance":true,"same_generation":true,"body_verified":true,"native_pixels":true}),
        )
    }
}
pub(super) struct Pending {
    pub capability: Capability,
    pub slot: Slot,
    pub ticket: String,
    pub reply: oneshot::Sender<Result<Value>>,
    pub deadline: tokio::time::Instant,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        for (name, text) in [
            ("selected.txt", "synthetic progress task\n".to_owned()),
            (
                "qa-browser-proof.json",
                json!({"version":1,"port":4567,"nonce":"a".repeat(64)}).to_string(),
            ),
        ] {
            let path = root.path().join(name);
            fs::write(&path, text).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        }
        root
    }
    fn authorize(root: &Path) -> Result<Capability> {
        // macOS /var is a symlink; use the same canonical binding as the harness.
        let root = root.canonicalize().unwrap();
        Capability::authorize(
            root.clone(),
            Some(&root.join("gui.json")),
            Some(&root.join("commands.json")),
            Some(&root.join("a")),
            Some(&root.join("cache")),
            &[root.join("selected.txt")],
        )
    }
    #[test]
    fn only_private_exact_synthetic_acceptance_binding() {
        let root = fixture();
        assert!(authorize(root.path()).is_ok());
        assert!(
            Capability::authorize(root.path().to_owned(), None, None, None, None, &[]).is_err()
        );
        fs::write(root.path().join("selected.txt"), "user task").unwrap();
        assert!(authorize(root.path()).is_err());
        fs::write(
            root.path().join("selected.txt"),
            "synthetic progress task\n",
        )
        .unwrap();
        let marker = root.path().join("qa-browser-proof.json");
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(authorize(root.path()).is_err());
        fs::rename(&marker, root.path().join("other.json")).unwrap();
        symlink(root.path().join("other.json"), marker).unwrap();
        assert!(authorize(root.path()).is_err());
    }
    #[test]
    fn manifest_nonce_and_exact_origin_are_required() {
        let root = fixture();
        let cap = authorize(root.path()).unwrap();
        assert!(cap.permits_url("http://borrowed.test:4567/new"));
        for url in [
            "http://borrowed.test:4568/new",
            "http://127.0.0.1:4567/new",
            "https://borrowed.test:4567/new",
            "http://borrowed.test:4567/late",
            "http://borrowed.test:4567/new?x=1",
            "http://u@borrowed.test:4567/new",
            "http://borrowed.test:4567/new#old",
        ] {
            assert!(!cap.permits_url(url));
        }
        for value in [
            json!({"version":1,"port":4567}),
            json!({"version":1,"port":4567,"nonce":"bad"}),
            json!({"version":1,"port":0,"nonce":"a".repeat(64)}),
            json!({"version":1,"port":4567,"nonce":"a".repeat(64),"path":"elsewhere"}),
        ] {
            fs::write(root.path().join("qa-browser-proof.json"), value.to_string()).unwrap();
            assert!(authorize(root.path()).is_err());
        }
    }
    #[test]
    fn local_external_renderer_or_nonloopback_exit_cannot_capture() {
        let root = fixture();
        let cap = authorize(root.path()).unwrap();
        let selected: BrowserOpen = serde_json::from_value(json!({"exit":{"node":"synthetic","resource":"fixture","generation":"one","target":"127.0.0.1:4567"},"hint":"synthetic","authority":"borrowed.test:4567","original_scope":null})).unwrap();
        let mut config = Configuration {
            url: "http://borrowed.test:4567/new".into(),
            selection: Selection::Borrowed(selected.clone()),
            data: cap.root.join("a"),
            cache: cap.root.join("cache"),
            helper: Renderer::Bundled,
        };
        assert!(cap.permits(&config, &config.url));
        config.selection = Selection::Local;
        assert!(!cap.permits(&config, &config.url));
        let mut wrong = selected.clone();
        wrong.exit.target = "192.0.2.1:4567".parse().unwrap();
        config.selection = Selection::Borrowed(wrong);
        assert!(!cap.permits(&config, &config.url));
        config.selection = Selection::Borrowed(selected);
        config.helper = Renderer::Executable("synthetic-other".into());
        assert!(!cap.permits(&config, &config.url));
        config.helper = Renderer::Bundled;
        config.data = cap.root.join("different");
        assert!(!cap.permits(&config, &config.url));
    }
    #[test]
    fn slots_are_shared_ordered_and_never_retried() {
        let root = fixture();
        let cap = authorize(root.path()).unwrap();
        let clone = cap.clone();
        assert!(cap.claim(Slot::After).is_err());
        assert!(cap.claim(Slot::Revoked).is_err());
        cap.claim(Slot::Before).unwrap();
        assert!(clone.claim(Slot::Before).is_err());
        assert!(cap.claim(Slot::After).is_err()); // a failed capture cannot unlock after
        cap.slots.lock().unwrap().1 = 1;
        clone.claim(Slot::After).unwrap();
        assert!(cap.claim(Slot::Revoked).is_err());
        cap.slots.lock().unwrap().1 = 3;
        cap.claim(Slot::Revoked).unwrap();
        assert!(clone.claim(Slot::Revoked).is_err());
        assert!(Slot::parse("arbitrary").is_none());
    }
    #[test]
    fn marker_rebinding_and_unproven_revocation_are_rejected() {
        let root = fixture();
        let cap = authorize(root.path()).unwrap();
        let rules = fixture();
        cap.prepare(rules.path()).unwrap();
        cap.prepare(rules.path()).unwrap();
        fs::write(rules.path().join("qa-native-proof.json"), "{}").unwrap();
        assert!(cap.prepare(rules.path()).is_err());
        assert!(
            cap.publish(
                Slot::Revoked,
                rules.path(),
                &json!({"slot":"revoked","status":"captured","snapshot_taken":true})
            )
            .is_err()
        );
        assert!(cap.publish(Slot::Before,rules.path(),&json!({"slot":"before","status":"captured","same_instance":false,"same_generation":true,"body_verified":true})).is_err());
    }
}
