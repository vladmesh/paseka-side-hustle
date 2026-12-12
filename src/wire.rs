//! The part of the C12 wire this program reads and writes (contracts/c12-plugin.schema.json,
//! C12 1.0.0, `$defs/Request`, `$defs/Response`, `$defs/EventOut` and `$defs/NotifyPayload`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The one event name this program emits (C12 `EventName`): the short text of a run that, from
/// the host's run of the `evening = true` schedule, is the plugin's block of the core's evening
/// summary. The other names of C12 1.0.0 are `data.<type>`, which this plugin writes none of.
pub const NOTIFY: &str = "notify";

/// The most characters of a `notify` text (`NotifyPayload.text`).
pub const NOTIFY_MAX: usize = 280;

/// What a request asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// Call a tool.
    Call,
    /// Migrate the store forward to the package's last migration.
    Migrate,
    /// Seed the store once from `seed/`.
    Seed,
}

/// The host's clock, day and language.
#[derive(Debug, Clone, Deserialize)]
pub struct Context {
    /// The logical day `YYYY-MM-DD`.
    pub day: String,
    /// The host's time, Unix seconds.
    pub now: i64,
    /// The owner's offset from UTC at `now`, seconds.
    pub utc_offset: i64,
    /// `ru` or `en`.
    pub lang: String,
}

/// One request line of the host.
#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    /// The host's id of this run.
    pub id: String,
    /// What it asks.
    pub op: Op,
    /// The tool of a `call`.
    pub tool: Option<String>,
    /// The tool's arguments.
    #[serde(default)]
    pub args: Option<Map<String, Value>>,
    /// The clock, day and language.
    pub context: Context,
    /// The package directory, read-only.
    pub package: String,
    /// The plugin's state directory.
    pub store: String,
    /// The owner's settings, key to text.
    #[serde(default)]
    pub settings: Map<String, Value>,
    /// Who made the call: `agent`, `client`, `host` (a schedule, the evening block, migrate,
    /// seed) or `plugin` (a call of another plugin).
    pub face: String,
    /// The values of the manifest's `rights.secrets` the owner's stash holds, name to value;
    /// absent in a relayed call. Never written into an answer, an event or the store.
    #[serde(default)]
    pub secrets: Map<String, Value>,
    /// The socket of this run's network broker, present when `rights.network` lists hosts.
    #[serde(default)]
    pub broker: Option<String>,
}

/// A refusal: its C12 code and one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refusal {
    /// The C12 `RefusalCode`.
    pub code: String,
    /// One line for the reader.
    pub message: String,
}

/// An event a successful response carries.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventOut {
    /// [`NOTIFY`]: the host drops any other name but `data.<type>`.
    pub name: String,
    /// The logical day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    /// A `NotifyPayload`: `text` and an optional `ref`; never the owner's words.
    pub payload: Value,
}

impl EventOut {
    /// A `notify` of `text`, cut to [`NOTIFY_MAX`] characters.
    pub fn notify(text: &str) -> Self {
        Self {
            name: NOTIFY.to_owned(),
            day: None,
            payload: json!({"text": text.chars().take(NOTIFY_MAX).collect::<String>()}),
        }
    }
}

/// The program's one response line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Response {
    /// Always `response`.
    pub r#type: &'static str,
    /// Whether the operation succeeded.
    pub ok: bool,
    /// The answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Why it was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<Refusal>,
    /// The events to deliver.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<EventOut>>,
}

impl Response {
    /// A successful answer and the events of its change, if any.
    pub fn answered(result: Value, events: Vec<EventOut>) -> Self {
        Self {
            r#type: "response",
            ok: true,
            result: Some(result),
            refusal: None,
            events: (!events.is_empty()).then_some(events),
        }
    }

    /// A refusal with its code and reason.
    pub fn refused(code: &str, message: impl Into<String>) -> Self {
        Self {
            r#type: "response",
            ok: false,
            result: None,
            refusal: Some(Refusal {
                code: code.to_owned(),
                message: message.into(),
            }),
            events: None,
        }
    }
}
