//! Session import contracts shared by the execution owner and every client.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ImportIntent {
    Import,
    Fork,
}

#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionImportAction {
    Read,
    Inventory,
    Refresh {
        agent: String,
    },
    /// Observe a source without resuming it or acquiring its execution slot.
    Observe {
        agent: String,
        native_id: String,
    },
    /// Read history without publishing a session on Khor's list.
    Preview {
        agent: String,
        native_id: String,
    },
    /// Refresh a previously admitted read-only observation on its source home.
    Follow {
        id: String,
    },
    Apply {
        agent: String,
        native_id: String,
        intent: ImportIntent,
        token: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
pub struct ImportAgent {
    /// Execution-home registration provenance: builtin, registry, custom or legacy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source: Option<String>,
    /// Version reported by a successful initialization, if supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<String>,
    /// Presence, vendor version, history and sign-in are independent facts.
    /// Absence of a field means there was no authoritative answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cli: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cli_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub desktop: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub history: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub authenticated: Option<bool>,
    /// An initialized ACP endpoint can receive session/new. Login can still be required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub create: Option<bool>,
    /// The source negotiated session/close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub release: Option<bool>,
    pub agent: String,
    #[ts(type = "number | null")]
    pub at_ms: Option<i64>,
    /// unasked, cannot, sessions, or failed; never collapse these to an empty list.
    pub status: String,
    pub reason: Option<String>,
    pub load: bool,
    pub resume: bool,
    pub fork: bool,
    pub archive: bool,
    #[serde(default)]
    pub read: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
pub struct ImportRow {
    /// Only an explicit true grants selection. Older homes cannot confirm a writable import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub takeover: Option<bool>,
    /// The existing logical row was saved as a read-only observation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub legacy_readonly: Option<bool>,
    /// A qualified read-only route is available independently of takeover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preview: Option<bool>,
    pub agent: String,
    pub native_id: String,
    pub title: String,
    pub cwd: String,
    pub updated_at: Option<String>,
    pub intent: Option<ImportIntent>,
    /// A stable reason code, localized by the face.
    pub reason: Option<String>,
    /// Positive source-owned lifecycle evidence; omission from an older home
    /// is unknown, never permission to resume an external writer.
    #[serde(default)]
    pub execution: Option<crate::recovery::RecoveryExecution>,
    /// Already on this home's Khor list. Opening it must not create a copy.
    #[serde(default)]
    pub existing_id: Option<String>,
    /// Skip automatic excerpts when the first read must unpack a cold history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preview_on_demand: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
pub struct ImportCatalog {
    pub home: String,
    #[ts(type = "number")]
    pub at_ms: i64,
    pub agents: Vec<ImportAgent>,
    pub rows: Vec<ImportRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionImportReply {
    Previewed {
        home: String,
        id: String,
        locator: String,
    },
    Inventory {
        home: String,
        value: AgentFleet,
    },
    Observed {
        home: String,
        id: String,
        changed: bool,
    },
    Catalog {
        value: ImportCatalog,
    },
    Imported {
        home: String,
        id: String,
        intent: ImportIntent,
    },
}

/// Installation facts are owned by the selected machine, not by its viewer.
#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
pub struct FleetAgent {
    pub id: String,
    pub name: String,
    pub program: Option<String>,
    pub config: Option<String>,
    pub road: Option<String>,
    pub said: Option<String>,
    pub capabilities: Vec<String>,
    pub registry: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
pub struct AgentFleet {
    pub runner: Option<String>,
    pub agents: Vec<FleetAgent>,
}
