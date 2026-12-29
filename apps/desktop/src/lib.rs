//! Desktop presentation state. Connection observations never own navigation.
use khor_host::{Host, Node};
use khor_workbench::{Artifact, Task};
use std::{fs::File, io::Read, path::Path, time::SystemTime};
#[cfg(all(unix, feature = "browser"))]
pub mod browser_client;
#[cfg(all(unix, feature = "editor"))]
pub mod editor_client;
#[cfg(unix)]
pub mod local_sessions;
#[cfg(all(unix, feature = "task-results"))]
pub mod receipt_client;
pub mod terminal_grid;
#[cfg(all(test, unix))]
mod test_process;
pub mod text_output;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeSummary {
    pub pid: u32,
    pub version: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Connection {
    Loading,
    Online,
    Disconnected,
    Unknown,
}
#[derive(Debug)]
pub enum TaskState {
    Running,
    Finished(Artifact),
    Failed(String),
}
#[derive(Debug)]
pub struct TaskRecord {
    pub id: u64,
    pub title: String,
    pub state: TaskState,
}
#[derive(Debug)]
pub struct Workspace {
    pub connection: Connection,
    pub last_node: Option<NodeSummary>,
    pub active_task: Option<u64>,
    pub tasks: Vec<TaskRecord>,
    pub refreshing: bool,
    refresh_generation: u64,
    next_task: u64,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            connection: Connection::Loading,
            last_node: None,
            active_task: None,
            tasks: Vec::new(),
            refreshing: false,
            refresh_generation: 0,
            next_task: 0,
        }
    }
}
impl Workspace {
    pub fn begin_refresh(&mut self) -> Option<u64> {
        if self.refreshing {
            return None;
        }
        self.refreshing = true;
        self.refresh_generation += 1;
        Some(self.refresh_generation)
    }
    pub fn finish_refresh(
        &mut self,
        generation: u64,
        result: Result<NodeSummary, Connection>,
    ) -> bool {
        if generation != self.refresh_generation {
            return false;
        }
        self.refreshing = false;
        match result {
            Ok(summary) => {
                self.connection = Connection::Online;
                self.last_node = Some(summary);
            }
            Err(state) => self.connection = state,
        }
        true
    }
    pub fn begin_task(&mut self, title: String) -> u64 {
        self.next_task += 1;
        let id = self.next_task;
        self.tasks.push(TaskRecord {
            id,
            title,
            state: TaskState::Running,
        });
        self.active_task = Some(id);
        id
    }
    pub fn finish_task(&mut self, id: u64, result: Result<Artifact, String>) {
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) {
            task.state = match result {
                Ok(artifact) => TaskState::Finished(artifact),
                Err(error) => TaskState::Failed(error),
            };
        }
    }
}

/// Presentation only; the Artifact retains the capability's original response.
pub fn text_summary(content: &str) -> Option<String> {
    let mut fields = content.split_whitespace();
    let lines = fields.next()?.strip_prefix("lines=")?.parse::<u64>().ok()?;
    let chars = fields.next()?.strip_prefix("chars=")?.parse::<u64>().ok()?;
    let bytes = fields.next()?.strip_prefix("bytes=")?.parse::<u64>().ok()?;
    if fields.next().is_some() {
        return None;
    }
    Some(format!("{lines} 行 · {chars} 字符 · {bytes} B"))
}

/// Explicitly selected local input; bounded, UTF-8, no network or shell dispatch.
pub fn task_from_file(path: &Path) -> Result<Artifact, String> {
    if !std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return Err("请选择普通文本文件".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(1024 * 1024 + 1).read_to_end(&mut bytes))
        .map_err(|_| "无法读取所选文件".to_owned())?;
    if bytes.len() > 1024 * 1024 {
        return Err("此任务支持不超过 1 MiB 的文本文件".into());
    }
    let input = String::from_utf8(bytes).map_err(|_| "请选择 UTF-8 文本文件".to_owned())?;
    let mut node = Node::new(&format!("desktop-{}", std::process::id()));
    let scope = node
        .register::<khor_text_stats::TextStats>("selected-text")
        .ok_or("文本能力不可用")?;
    if !node.grant(
        "desktop-user",
        &scope,
        SystemTime::now() + std::time::Duration::from_secs(60),
    ) {
        return Err("文本任务未获授权".into());
    }
    let mut host = Host::default();
    host.attach(node)
        .map_err(|_| "文本处理器不可用".to_owned())?;
    let client = host.client("desktop-user");
    Task {
        goal: format!(
            "统计 {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ),
        capability: "text.stats".into(),
        input,
    }
    .run(&client.discover(), Some(&scope), &client)
    .map_err(|_| "任务未完成".into())
}

#[cfg(unix)]
pub fn observe_node(root: &Path) -> Result<NodeSummary, Connection> {
    use khor_protocol::{Endpoint, Op, VERSION};
    let endpoint: Endpoint = khor_protocol::load(&root.join("node.json")).map_err(|error| {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            Connection::Disconnected
        } else {
            Connection::Unknown
        }
    })?;
    let reply = khor_protocol::call(&endpoint, Op::Ping).map_err(|_| Connection::Unknown)?;
    if !reply.ok
        || reply.value.get("pid").and_then(|v| v.as_u64()) != Some(endpoint.pid.into())
        || reply.value.get("version").and_then(|v| v.as_u64()) != Some(VERSION.into())
    {
        return Err(Connection::Unknown);
    }
    Ok(NodeSummary {
        pid: endpoint.pid,
        version: VERSION,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observations_cannot_replace_active_work_and_old_results_cannot_win() {
        let mut state = Workspace::default();
        let task = state.begin_task("chosen file".into());
        let first = state.begin_refresh().unwrap();
        assert!(state.begin_refresh().is_none());
        state.finish_refresh(
            first,
            Ok(NodeSummary {
                pid: 42,
                version: 1,
            }),
        );
        let next = state.begin_refresh().unwrap();
        state.finish_refresh(
            first,
            Ok(NodeSummary {
                pid: 99,
                version: 1,
            }),
        );
        assert_eq!(state.last_node.as_ref().unwrap().pid, 42);
        assert!(state.refreshing);
        state.finish_refresh(next, Err(Connection::Unknown));
        assert_eq!(state.active_task, Some(task));
        assert_eq!(state.tasks.len(), 1);
        assert_eq!(state.connection, Connection::Unknown);
        assert_eq!(state.last_node.as_ref().unwrap().pid, 42);
        let final_refresh = state.begin_refresh().unwrap();
        state.finish_refresh(final_refresh, Err(Connection::Disconnected));
        assert_eq!(state.active_task, Some(task));
    }
    #[test]
    fn selected_real_file_runs_existing_authorized_workbench_task() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("input.txt");
        std::fs::write(&file, "A\n中").unwrap();
        let artifact = task_from_file(&file).unwrap();
        assert_eq!(artifact.content, "lines=2 chars=3 bytes=5");
        assert_eq!(
            text_summary(&artifact.content).as_deref(),
            Some("2 行 · 3 字符 · 5 B")
        );
        assert_eq!(artifact.source.capability, "text.stats");
        std::fs::write(&file, [0xff]).unwrap();
        assert!(task_from_file(&file).is_err());
        assert!(task_from_file(directory.path()).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn a_missing_node_is_read_only_and_does_not_create_a_directory() {
        let directory = tempfile::tempdir().unwrap();
        let absent = directory.path().join("absent");
        assert_eq!(observe_node(&absent), Err(Connection::Disconnected));
        assert!(!absent.exists());
    }
}
