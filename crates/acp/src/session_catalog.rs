//! Capability-qualified history discovery. Raw envelopes retain the optional
//! archive fields which predate the pinned SDK's typed schema; the wire methods
//! and fields are ACP's, not vendor-specific heuristics.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogCapabilities {
    pub list: bool,
    pub load: bool,
    pub resume: bool,
    pub fork: bool,
    pub archive: bool,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub initialized: bool,
    #[serde(default)]
    pub close: bool,
    #[serde(default)]
    pub writer_guard: bool,
}

/// The client declares AIR in clientCapabilities. An agent accepts it
/// in the top-level initialize response metadata.
pub fn writer_guard_meta() -> serde_json::Map<String, Value> {
    serde_json::Map::from_iter([(
        "jetbrains".into(),
        json!({"air":{"version":1,"capabilities":["sessionWriterGuard"]}}),
    )])
}

pub fn supports_writer_guard(declaration: &Value) -> bool {
    let air = &declaration["_meta"]["jetbrains"]["air"];
    air["version"].as_u64().is_some_and(|version| version >= 1)
        && air["capabilities"]
            .as_array()
            .is_some_and(|caps| caps.iter().any(|v| v == "sessionWriterGuard"))
}

impl CatalogCapabilities {
    pub fn from_initialize(hello: &Value) -> Result<Self, Refusal> {
        if hello["protocolVersion"].as_u64() != Some(1) {
            return Err(Refusal::Version(hello["protocolVersion"].to_string()));
        }
        let caps = &hello["agentCapabilities"];
        let session = &caps["sessionCapabilities"];
        Ok(Self {
            initialized: true,
            writer_guard: supports_writer_guard(hello),
            version: hello["agentInfo"]["version"]
                .as_str()
                .filter(|v| {
                    !v.is_empty()
                        && v.len() <= 64
                        && v.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
                })
                .map(str::to_owned),
            close: session["close"].is_object(),
            list: session["list"].is_object(),
            load: caps["loadSession"].as_bool() == Some(true),
            resume: session["resume"].is_object(),
            fork: session["fork"].is_object(),
            archive: session["archive"].is_object(),
            read: hello["_meta"]["sessionRead"]["supported"].as_bool() == Some(true),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSession {
    #[serde(rename = "sessionId")]
    pub id: String,
    pub cwd: PathBuf,
    pub title: Option<String>,
    pub updated_at: Option<String>,
    /// Unknown is not unarchived. Only the source can answer this.
    pub archived: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionCatalog {
    pub capabilities: CatalogCapabilities,
    pub sessions: Vec<CatalogSession>,
    /// Ambiguous IDs remain explainable but must never reach lookup or replay.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub conflicts: std::collections::BTreeSet<String>,
}

pub(crate) async fn raw_request(
    connection: &ConnectionTo<Agent>,
    method: &str,
    params: Value,
) -> Result<Value, Refusal> {
    connection
        .send_request(agent_client_protocol::UntypedMessage::new(method, params).map_err(refusal)?)
        .block_task()
        .await
        .map_err(refusal)
}

pub async fn session_catalog(
    command: &str,
    cwd: Option<PathBuf>,
) -> Result<SessionCatalog, Refusal> {
    match probe_catalog(command, cwd).await? {
        CatalogProbe::Available { catalog, .. } => Ok(catalog),
        CatalogProbe::Unavailable(error) => Err(error),
    }
}

/// Only a missing handshake permits trying a separate native history reader.
/// Never reinterpret login, protocol or session/list failures as an empty list.
#[derive(Debug)]
pub enum CatalogProbe {
    Available {
        catalog: SessionCatalog,
        agent_name: Option<String>,
        agent_version: Option<String>,
    },
    Unavailable(Refusal),
}

pub async fn probe_catalog(command: &str, cwd: Option<PathBuf>) -> Result<CatalogProbe, Refusal> {
    probe(command, cwd, false).await
}

/// Atlas needs archived rows for read-only previews. Ordinary discovery and
/// recovery must keep their unarchived-only contract.
pub async fn probe_import_catalog(
    command: &str,
    cwd: Option<PathBuf>,
) -> Result<CatalogProbe, Refusal> {
    probe(command, cwd, true).await
}

async fn probe(
    command: &str,
    cwd: Option<PathBuf>,
    include_archived: bool,
) -> Result<CatalogProbe, Refusal> {
    let agent = AcpAgent::from_str(command).map_err(|error| Refusal::Wont(error.to_string()))?;
    let (tx, rx) = oneshot::channel();
    let (hello, mut acknowledged) = oneshot::channel();
    // Await the connection owner as well as the answer. Cancellation drops
    // this owner; a discovery request never leaves a detached listing task.
    let connected = Client
        .builder()
        .connect_with(agent, move |connection: ConnectionTo<Agent>| async move {
            let answer = discover(&connection, cwd, hello, include_archived).await;
            let _ = tx.send(answer);
            Ok(())
        })
        .await;
    match rx.await {
        Ok(Err(error)) => Err(error),
        Ok(Ok(answer)) => {
            connected.map_err(|error| Refusal::Wont(error.to_string()))?;
            Ok(answer)
        }
        Err(_) => {
            let problem = Refusal::Wont(
                connected
                    .err()
                    .map(|error| error.to_string())
                    .unwrap_or_else(|| "The agent ended before listing sessions".into()),
            );
            if acknowledged.try_recv().is_ok() {
                Err(problem)
            } else {
                Ok(CatalogProbe::Unavailable(problem))
            }
        }
    }
}

async fn discover(
    connection: &ConnectionTo<Agent>,
    cwd: Option<PathBuf>,
    acknowledged: oneshot::Sender<()>,
    include_archived: bool,
) -> Result<CatalogProbe, Refusal> {
    let hello = match raw_request(
        connection,
        "initialize",
        serde_json::to_value(
            InitializeRequest::new(ProtocolVersion::V1).client_capabilities(client_capabilities()),
        )
        .map_err(|error| Refusal::Wont(error.to_string()))?,
    )
    .await
    {
        Ok(hello) => hello,
        Err(error @ Refusal::Wont(_)) => return Ok(CatalogProbe::Unavailable(error)),
        Err(error) => return Err(error),
    };
    let _ = acknowledged.send(());
    let catalog = list_sessions(connection, cwd, &hello, include_archived).await?;
    Ok(CatalogProbe::Available {
        catalog,
        agent_name: hello["agentInfo"]["name"].as_str().map(str::to_owned),
        agent_version: hello["agentInfo"]["version"].as_str().map(str::to_owned),
    })
}

async fn list_sessions(
    connection: &ConnectionTo<Agent>,
    cwd: Option<PathBuf>,
    hello: &Value,
    include_archived: bool,
) -> Result<SessionCatalog, Refusal> {
    let capabilities = CatalogCapabilities::from_initialize(hello)?;
    let mut catalog = SessionCatalog {
        capabilities,
        sessions: Vec::new(),
        conflicts: Default::default(),
    };
    if !catalog.capabilities.list {
        return Ok(catalog);
    }
    let mut cursor = None;
    let mut cursors = std::collections::HashSet::new();
    let mut ids = std::collections::HashMap::<String, usize>::new();
    let mut archived = std::collections::HashSet::new();
    let mut bytes = 0;
    for _ in 0..64 {
        let mut params = json!({});
        if let Some(cwd) = &cwd {
            params["cwd"] = json!(cwd);
        }
        if let Some(cursor) = cursor.take() {
            params["cursor"] = cursor;
        }
        if catalog.capabilities.archive {
            params["archived"] = json!(if include_archived {
                "include"
            } else {
                "exclude"
            });
        }
        let answer = raw_request(connection, "session/list", params).await?;
        bytes += answer.to_string().len();
        if bytes > 3 * 1024 * 1024 {
            return Err(Refusal::Wont(
                "Session metadata exceeds its byte budget".into(),
            ));
        }
        let rows = answer["sessions"]
            .as_array()
            .ok_or_else(|| Refusal::Wont("Invalid ACP session list".into()))?;
        for value in rows {
            let mut row: CatalogSession = serde_json::from_value(value.clone())
                .map_err(|error| Refusal::Wont(error.to_string()))?;
            if row.id.is_empty() || row.id.len() > 4096 || row.id.chars().any(char::is_control) {
                return Err(Refusal::Wont("Invalid ACP session identity".into()));
            }
            // An inclusive page says nothing about a missing per-row flag.
            if !include_archived {
                if row.archived == Some(true) {
                    archived.insert(row.id.clone());
                    catalog.conflicts.remove(&row.id);
                    continue;
                }
                if archived.contains(&row.id) {
                    continue;
                }
                if row.archived.is_none() && catalog.capabilities.archive {
                    row.archived = Some(false);
                }
            }
            if let Some(&index) = ids.get(&row.id) {
                let first = &mut catalog.sessions[index];
                if first.cwd != row.cwd {
                    catalog.conflicts.insert(row.id);
                } else if row.archived == Some(true) || first.archived.is_none() {
                    // A page boundary must never resurrect an archived row.
                    first.archived = row.archived;
                }
            } else {
                ids.insert(row.id.clone(), catalog.sessions.len());
                catalog.sessions.push(row);
            }
            if ids.len() > 4096 {
                return Err(Refusal::Wont(
                    "Too many sessions in one import catalog".into(),
                ));
            }
        }
        let Some(next) = answer.get("nextCursor").filter(|value| !value.is_null()) else {
            catalog
                .sessions
                .retain(|row| !archived.contains(&row.id) && !catalog.conflicts.contains(&row.id));
            return Ok(catalog);
        };
        let next = next
            .as_str()
            .filter(|value| !value.is_empty() && value.len() <= 4096)
            .ok_or_else(|| Refusal::Wont("Invalid session-list cursor".into()))?;
        if !cursors.insert(next.to_owned()) {
            return Err(Refusal::Wont(
                "The agent repeated a session-list cursor".into(),
            ));
        }
        cursor = Some(json!(next));
    }
    Err(Refusal::Wont(
        "Session list exceeded its page budget".into(),
    ))
}
