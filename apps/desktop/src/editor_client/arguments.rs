//! Bind one explicit task to a local repository or a published workspace.
//! Missing remote fields must never turn a request into a local edit.
use super::{Owner, Result, Selection, discovery::DiscoverySettings};
use khor_host::peer::DeviceId;
use khor_workbench::editor::DocumentTarget;
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

#[derive(Default)]
pub struct Arguments(BTreeMap<String, String>);

#[derive(Clone)]
pub struct Settings {
    pub entry: Entry,
    #[cfg(feature = "qa")]
    pub exercise: bool,
}

#[derive(Clone)]
pub enum Entry {
    Document(Selection),
    Workspace(DiscoverySettings),
}

impl Arguments {
    pub fn set(&mut self, flag: &str, value: OsString) -> Result<()> {
        let key = flag.strip_prefix("--editor-").ok_or("无效的编辑器选项")?;
        let value = value.into_string().map_err(|_| "编辑器选项需要 UTF-8")?;
        if value.is_empty() || self.0.insert(key.to_owned(), value).is_some() {
            return Err("编辑器选项重复或为空");
        }
        Ok(())
    }

    pub fn finish(self) -> Result<Option<Settings>> {
        let Self(mut args) = self;
        if args.is_empty() {
            return Ok(None);
        }
        let node = args.remove("node").ok_or("请选择编辑设备")?;
        let file = args.remove("file");
        let batch = args.remove("batch");
        let workspace = args.remove("workspace").ok_or("请选择工作区")?;
        #[cfg(feature = "qa")]
        let exercise = match args.remove("exercise").as_deref() {
            None => false,
            Some("true") => true,
            _ => return Err("无效的验收参数"),
        };
        let entry = if node == "local" {
            if batch.is_some() {
                return Err("本机文件不使用远端目录授权");
            }
            Entry::Document(Selection::local(
                workspace.into(),
                file.ok_or("请选择文件")?,
            )?)
        } else {
            node.parse::<DeviceId>().map_err(|_| "无效的编辑设备")?;
            if workspace.contains('/') || workspace == "." || workspace == ".." {
                return Err("请使用已发布的工作区标识");
            }
            let generation = args.remove("generation").ok_or("缺少工作区版本")?;
            let owner = Owner::Remote {
                identity: args.remove("identity").ok_or("缺少本机身份")?.into(),
                network: args.remove("network").map(PathBuf::from),
                bind: args
                    .remove("bind")
                    .ok_or("缺少本机连接地址")?
                    .parse()
                    .map_err(|_| "无效的本机连接地址")?,
                hint: args
                    .remove("hint")
                    .ok_or("缺少目标连接地址")?
                    .parse()
                    .map_err(|_| "无效的目标连接地址")?,
            };
            if let Some(batch) = batch {
                if file.is_some() {
                    return Err("目录选择不能同时指定文件");
                }
                Entry::Workspace(DiscoverySettings::new(
                    owner, node, workspace, generation, batch,
                )?)
            } else {
                let target = DocumentTarget::new(
                    node,
                    format!("{workspace}/{}", file.ok_or("请选择文件")?),
                    generation,
                )
                .ok_or("无效的目标文件")?;
                Entry::Document(Selection { owner, target })
            }
        };
        if !args.is_empty() {
            return Err("无效或多余的编辑器选项");
        }
        Ok(Some(Settings {
            entry,
            #[cfg(feature = "qa")]
            exercise,
        }))
    }
}

impl Selection {
    pub fn local(root: PathBuf, file: String) -> Result<Self> {
        let target =
            DocumentTarget::new("local".into(), file, "local".into()).ok_or("无效的本机文件")?;
        Ok(Self {
            owner: Owner::Local { root },
            target,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_target_or_mixed_authority_never_opens_a_local_path() {
        let local = || {
            let mut args = Arguments::default();
            args.set("--editor-workspace", "/repo".into()).unwrap();
            args.set("--editor-file", "one.txt".into()).unwrap();
            args
        };
        assert!(local().finish().is_err());
        for node in ["local", "remote", ""] {
            let mut args = local();
            args.set("--editor-identity", "identity".into()).unwrap();
            if args.set("--editor-node", node.into()).is_ok() {
                assert!(args.finish().is_err());
            }
        }
        let mut args = local();
        assert!(
            args.set("--editor-workspace", "replacement".into())
                .is_err()
        );
        let mut args = local();
        args.set("--editor-node", "local".into()).unwrap();
        let settings = args.finish().unwrap().unwrap();
        let Entry::Document(selection) = settings.entry else {
            panic!("expected document");
        };
        assert_eq!(selection.target.resource, "one.txt");
        assert!(matches!(selection.owner, Owner::Local { .. }));
    }
    #[test]
    fn discovery_requires_a_complete_remote_target_and_never_a_file() {
        let temp = tempfile::tempdir().unwrap();
        let peer = khor_host::peer::PeerHost::initialize(&temp.path().join("peer")).unwrap();
        let arguments = || {
            let mut args = Arguments::default();
            for (flag, value) in [
                ("--editor-node", peer.id().to_string()),
                ("--editor-workspace", "fixture".into()),
                ("--editor-generation", "generation".into()),
                ("--editor-batch", "batch".into()),
                ("--editor-identity", "identity".into()),
                ("--editor-bind", "127.0.0.1:0".into()),
                ("--editor-hint", "127.0.0.1:1".into()),
            ] {
                args.set(flag, value.into()).unwrap();
            }
            args
        };
        assert!(matches!(
            arguments().finish().unwrap().unwrap().entry,
            Entry::Workspace(_)
        ));
        let mut mixed = arguments();
        mixed.set("--editor-file", "one.txt".into()).unwrap();
        assert!(mixed.finish().is_err());
        let mut incomplete = arguments();
        incomplete.0.remove("generation");
        assert!(incomplete.finish().is_err());
        let mut local = Arguments::default();
        for (flag, value) in [
            ("--editor-node", "local"),
            ("--editor-workspace", "/fixture"),
            ("--editor-file", "one.txt"),
            ("--editor-batch", "batch"),
        ] {
            local.set(flag, value.into()).unwrap();
        }
        assert!(local.finish().is_err());
    }
}
