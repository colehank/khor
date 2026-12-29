//! Bind one explicit task to a local repository or a published workspace.
//! Missing remote fields must never turn a request into a local edit.
use super::{Owner, Result, Selection};
use khor_host::peer::DeviceId;
use khor_workbench::editor::DocumentTarget;
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

#[derive(Default)]
pub struct Arguments(BTreeMap<String, String>);

#[derive(Clone)]
pub struct Settings {
    pub selection: Selection,
    #[cfg(feature = "qa")]
    pub exercise: bool,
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
        let file = args.remove("file").ok_or("请选择文件")?;
        let workspace = args.remove("workspace").ok_or("请选择工作区")?;
        #[cfg(feature = "qa")]
        let exercise = match args.remove("exercise").as_deref() {
            None => false,
            Some("true") => true,
            _ => return Err("无效的验收参数"),
        };
        let selection = if node == "local" {
            Selection::local(workspace.into(), file)?
        } else {
            node.parse::<DeviceId>().map_err(|_| "无效的编辑设备")?;
            if workspace.contains('/') || workspace == "." || workspace == ".." {
                return Err("请使用已发布的工作区标识");
            }
            let target = DocumentTarget::new(
                node,
                format!("{workspace}/{file}"),
                args.remove("generation").ok_or("缺少工作区版本")?,
            )
            .ok_or("无效的目标文件")?;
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
            Selection { owner, target }
        };
        if !args.is_empty() {
            return Err("无效或多余的编辑器选项");
        }
        Ok(Some(Settings {
            selection,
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
        assert_eq!(settings.selection.target.resource, "one.txt");
        assert!(matches!(settings.selection.owner, Owner::Local { .. }));
    }
}
