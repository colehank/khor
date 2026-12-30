//! One explicit workbench task owns one editor process and one document.
//! Only the host side opens files or network connections.
mod arguments;
pub mod discovery;
mod document;
pub use arguments::{Arguments, Entry, Settings};
use document::Document;
pub use document::{Owner, Selection};
use serde_json::{Value, json};
use std::{
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout, Command},
    sync::oneshot,
    time::timeout,
};

pub type Result<T> = std::result::Result<T, &'static str>;
const CHECK: Duration = Duration::from_secs(12);
const UNCONFIRMED: &str = "未能确认文件权限或连接，已停止读写";
const WRITE: Duration = Duration::from_secs(3);
const REQUEST: u64 = 800 * 1024; // One 128 KiB document with worst-case JSON escaping.

// Fixed vocabulary only: never serialize document content or target identity.
fn observe(exercise: bool, phase: &str) {
    #[cfg(feature = "qa")]
    if exercise {
        eprintln!("khor-editor-qa:{phase}");
    }
    #[cfg(not(feature = "qa"))]
    let _ = (exercise, phase);
}

pub struct Editor {
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(stop) = self.shutdown.take() {
            let _ = stop.send(());
        }
    }
}

#[derive(Clone)]
pub struct Configuration {
    pub selection: Selection,
    pub cache: PathBuf,
    #[cfg(feature = "qa")]
    pub exercise: bool,
}

impl Editor {
    /// Run the same authority and lifecycle boundary for local and remote
    /// documents. No editor or transport work runs on the GPUI thread.
    pub fn start(config: Configuration) -> Result<(Self, oneshot::Receiver<Result<()>>)> {
        let (shutdown, done) = oneshot::channel();
        let (finished, completion) = oneshot::channel();
        std::thread::Builder::new()
            .name("khor-editor".into())
            .spawn(move || {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| "无法初始化编辑器")
                    .and_then(|runtime| runtime.block_on(run(config, done)));
                let _ = finished.send(result);
            })
            .map_err(|_| "无法创建编辑器任务")?;
        Ok((
            Self {
                shutdown: Some(shutdown),
            },
            completion,
        ))
    }
}

fn companion(executable: &Path) -> Result<PathBuf> {
    let file = executable.with_file_name("khor-zed");
    let binary = executable.metadata().map_err(|_| "无法定位工作台")?;
    for path in [file.parent().ok_or("编辑器目录不存在")?, file.as_path()] {
        let info = path
            .symlink_metadata()
            .map_err(|_| "未安装 Khor 的编辑器组件")?;
        if info.uid() != binary.uid()
            || info.mode() & 0o022 != 0
            || if path == file {
                !info.is_file() || info.nlink() != 1 || info.mode() & 0o100 == 0
            } else {
                !info.is_dir()
            }
        {
            return Err("编辑器组件或目录权限不符合要求");
        }
    }
    Ok(file)
}

async fn send(input: &mut ChildStdin, response: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(response).map_err(|_| "无法准备编辑器内容")?;
    bytes.push(b'\n');
    timeout(WRITE, input.write_all(&bytes))
        .await
        .map_err(|_| "编辑器长时间没有响应")?
        .map_err(|_| "编辑器已断开")
}

async fn serve(
    document: &mut Document,
    input: &mut ChildStdin,
    output: &mut ChildStdout,
    initial: Value,
    exercise: bool,
    done: &mut oneshot::Receiver<()>,
) -> Result<()> {
    send(input, &initial).await?;
    observe(exercise, "editor_initial_sent");
    let mut output = BufReader::new(output).take(REQUEST);
    let mut bytes = Vec::new();
    let mut next_check = tokio::time::Instant::now() + CHECK;
    loop {
        let reply = tokio::select! {
            biased;
            _=&mut *done=>return Ok(()),
            _=tokio::time::sleep_until(next_check)=>{
                if !document.check().await { break; }
                next_check=tokio::time::Instant::now()+CHECK;
                continue;
            },
            read=output.read_until(b'\n',&mut bytes)=>{
                let count=read.map_err(|_|"编辑器已断开")?;
                if count==0 && bytes.is_empty() { observe(exercise, "child_stream_closed"); return Ok(()); }
                if bytes.last()!=Some(&b'\n') { return Err("编辑器请求超限"); }
                let request:Value=serde_json::from_slice(&bytes).map_err(|_|"无效编辑器请求")?;
                bytes.clear();
                output.set_limit(REQUEST);
                match document.apply(&request).await {
                    Ok(response)=>{
                        match response["state"].as_str() {
                            Some("saved") => observe(exercise, "save_confirmed"),
                            Some("diff") => observe(exercise, "diff_confirmed"),
                            _ => {},
                        }
                        response
                    },
                    Err(_)=>break,
                }
            }
        };
        send(input, &reply).await?;
    }
    // The editor can still show an unsaved draft for copying. Do not attempt
    // a new grant, repeat a save, or choose a different executor.
    observe(exercise, "unconfirmed_access_draft_kept");
    send(input, &json!({"state":"unconfirmed_access"})).await?;
    Err(UNCONFIRMED)
}

async fn run(config: Configuration, mut done: oneshot::Receiver<()>) -> Result<()> {
    #[cfg(feature = "qa")]
    let exercise = config.exercise;
    #[cfg(not(feature = "qa"))]
    let exercise = false;
    observe(exercise, "opening");
    let binary = companion(&std::env::current_exe().map_err(|_| "无法定位工作台")?)?;
    khor_protocol::private_dir(&config.cache).map_err(|_| "编辑器缓存目录不可用")?;
    let cache = tempfile::Builder::new()
        .prefix("editor-")
        .tempdir_in(&config.cache)
        .map_err(|_| "无法创建编辑器私有目录")?;
    std::fs::set_permissions(cache.path(), std::fs::Permissions::from_mode(0o700))
        .map_err(|_| "无法保护编辑器私有目录")?;
    let root = cache
        .path()
        .canonicalize()
        .map_err(|_| "编辑器私有目录不可用")?;
    let target = config.selection.target.clone();
    let mut document = tokio::select! {
        biased;
        _=&mut done=>return Ok(()),
        opened=timeout(Duration::from_secs(16),Document::open(config.selection))=>
            opened.map_err(|_|"打开文件超时")?.map_err(|_|"无法打开文件，请检查目标、版本与授权")?,
    };
    observe(exercise, "opened");
    let mut initial = document.snapshot("opened");
    initial["file"] = json!(target.resource);
    initial["node"] = json!(target.node);
    #[cfg(feature = "qa")]
    {
        initial["exercise"] = json!(config.exercise);
    }
    let child = Command::new(binary)
        .env_clear()
        .env("HOME", &root)
        .env("TMPDIR", &root)
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let Ok(mut child) = child else {
        document.close().await;
        return Err("编辑器组件无法启动");
    };
    let mut input = child.stdin.take().ok_or("编辑器输入不可用")?;
    let mut output = child.stdout.take().ok_or("编辑器输出不可用")?;
    let result = serve(
        &mut document,
        &mut input,
        &mut output,
        initial,
        exercise,
        &mut done,
    )
    .await;
    observe(exercise, "serve_returned");
    let closed = document.close().await;
    if result == Err(UNCONFIRMED) {
        // The owner endpoint has already been released. Keep the disabled
        // window available so a pending draft can be copied before closing.
        tokio::select! {
            _=&mut done=>{},
            _=child.wait()=>return result,
        }
    }
    drop(input);
    drop(output);
    let status = match timeout(Duration::from_secs(2), child.wait()).await {
        Ok(Ok(status)) => status,
        _ => {
            let _ = child.kill().await;
            return Err("编辑器未正常关闭");
        }
    };
    observe(exercise, "child_exited");
    result?;
    if !status.success() {
        return Err("编辑器异常退出");
    }
    if !closed {
        return Err("编辑器已关闭，尚未确认远端释放");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn companion_requires_a_trusted_private_or_system_sibling() {
        let root = tempfile::tempdir().unwrap();
        let desktop = root.path().join("khor-desktop");
        let view = root.path().join("khor-zed");
        fs::write(&desktop, []).unwrap();
        assert!(companion(&desktop).is_err());
        symlink(&desktop, &view).unwrap();
        assert!(companion(&desktop).is_err());
        fs::remove_file(&view).unwrap();
        fs::hard_link(&desktop, &view).unwrap();
        fs::set_permissions(&desktop, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(companion(&desktop).is_err());
        fs::remove_file(&view).unwrap();
        fs::write(&view, []).unwrap();
        fs::set_permissions(&view, fs::Permissions::from_mode(0o750)).unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(companion(&desktop).unwrap(), view);
        fs::set_permissions(&view, fs::Permissions::from_mode(0o770)).unwrap();
        assert!(companion(&desktop).is_err());
        fs::set_permissions(&view, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o770)).unwrap();
        assert!(companion(&desktop).is_err());
    }
}
