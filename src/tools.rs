//! The tool dispatch: the manifest's tools, refusals, the arguments and settings a tool reads.

use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::wire::EventOut;
use crate::{feed, fetch, flow, ingest, nibwright, platforms, profiles, rate, store, words};

/// The tools of `package/plugin.toml`.
pub const TOOLS: [&str; 13] = [
    "side_hustle_ingest",
    "side_hustle_draft",
    "side_hustle_outbox",
    "side_hustle_mark",
    "side_hustle_feed",
    "side_hustle_day",
    "side_hustle_platforms",
    "side_hustle_waiting",
    "side_hustle_profiles",
    "side_hustle_fetch",
    "side_hustle_words",
    "side_hustle_rate",
    "side_hustle_nibwright_session",
];

/// A refusal: its C12 `RefusalCode` and one line for the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    /// The code.
    pub code: &'static str,
    /// The reason.
    pub message: String,
}

/// An `invalid` refusal.
pub fn invalid(message: impl Into<String>) -> Fail {
    Fail {
        code: "invalid",
        message: message.into(),
    }
}

/// A `not_found` refusal.
pub fn not_found(message: impl Into<String>) -> Fail {
    Fail {
        code: "not_found",
        message: message.into(),
    }
}

/// A `conflict` refusal.
pub fn conflict(message: impl Into<String>) -> Fail {
    Fail {
        code: "conflict",
        message: message.into(),
    }
}

/// An `internal` refusal.
pub fn internal(message: impl Into<String>) -> Fail {
    Fail {
        code: "internal",
        message: message.into(),
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Self {
        internal(format!("store: {e}"))
    }
}

/// A tool's answer and the events of its change.
#[derive(Debug, Clone)]
pub struct Done {
    /// The answer.
    pub result: Value,
    /// The events to deliver.
    pub events: Vec<EventOut>,
}

impl Done {
    /// An answer without events.
    pub fn only(result: Value) -> Self {
        Self {
            result,
            events: Vec::new(),
        }
    }
}

/// The request's clock, day, language, caller and the owner's settings as a tool sees them.
#[derive(Debug, Clone)]
pub struct Ctx<'a> {
    /// The host's time, Unix seconds.
    pub now: i64,
    /// The logical day `YYYY-MM-DD`.
    pub day: &'a str,
    /// Whether the asked language is Russian (else English).
    pub ru: bool,
    /// Whether the owner made the call (face `client`), not the assistant.
    pub by_owner: bool,
    /// Whether the host made the call (face `host`): a call of `side_hustle_day` with it is the
    /// run of the `evening = true` schedule.
    pub by_host: bool,
    /// The owner's settings, key to text; the host sends every setting, defaults included.
    pub settings: &'a Map<String, Value>,
    /// The secrets of `rights.secrets` the stash holds, name to value; only the fetch reads them.
    pub secrets: &'a Map<String, Value>,
    /// The run's broker socket, when the host gave one.
    pub broker: Option<&'a str>,
}

impl Ctx<'_> {
    /// The setting `key` as text.
    ///
    /// # Errors
    /// `invalid` when it is missing or not text.
    pub fn setting(&self, key: &str) -> Result<&str, Fail> {
        self.settings
            .get(key)
            .ok_or_else(|| invalid(format!("setting {key} is missing")))?
            .as_str()
            .ok_or_else(|| invalid(format!("setting {key} is not text")))
    }

    /// The setting `key` as a decimal, in hundredths.
    ///
    /// # Errors
    /// `invalid` when it is missing or not a non-negative decimal.
    pub fn decimal_cents(&self, key: &str) -> Result<i64, Fail> {
        let text = self.setting(key)?;
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| (v * 100.0).round() as i64)
            .ok_or_else(|| invalid(format!("setting {key} = {text:?} is not a decimal")))
    }

    /// The setting `key` as an integer.
    ///
    /// # Errors
    /// `invalid` when it is missing or not an integer.
    pub fn int(&self, key: &str) -> Result<i64, Fail> {
        let text = self.setting(key)?;
        text.trim()
            .parse()
            .map_err(|_| invalid(format!("setting {key} = {text:?} is not an integer")))
    }
}

/// The arguments of a tool as `T`.
///
/// # Errors
/// `invalid` naming the field.
pub fn parse<T: DeserializeOwned>(args: &Map<String, Value>) -> Result<T, Fail> {
    serde_json::from_value(Value::Object(args.clone()))
        .map_err(|e| invalid(format!("arguments: {e}")))
}

/// Runs `tool` with `args` over the migrated store.
///
/// # Errors
/// `unknown_tool` for a tool outside the manifest, `unavailable` before `migrate`, else the
/// tool's own refusal.
pub fn call(
    conn: &mut Connection,
    ctx: &Ctx<'_>,
    tool: &str,
    args: &Map<String, Value>,
) -> Result<Done, Fail> {
    if !TOOLS.contains(&tool) {
        return Err(Fail {
            code: "unknown_tool",
            message: format!("no tool {tool}"),
        });
    }
    if store::version(conn).map_err(internal)? == 0 {
        return Err(Fail {
            code: "unavailable",
            message: "the store is not migrated; enable the plugin again".to_owned(),
        });
    }
    match tool {
        "side_hustle_ingest" => ingest::ingest(conn, ctx, &parse(args)?).map(Done::only),
        "side_hustle_draft" => flow::draft(conn, ctx, &parse(args)?).map(Done::only),
        "side_hustle_outbox" => flow::outbox(conn, ctx, &parse(args)?).map(Done::only),
        "side_hustle_mark" => flow::mark(conn, ctx, &parse(args)?),
        "side_hustle_feed" => feed::feed(conn, &parse(args)?).map(Done::only),
        "side_hustle_day" => {
            let result = feed::day(conn, ctx, &parse(args)?)?;
            // Only the host's evening run gives a notify: from an agent's or the owner's call it
            // would wake the agent each time.
            let events = if ctx.by_host {
                feed::evening_line(&result, ctx).map(|text| vec![EventOut::notify(&text)])
            } else {
                None
            };
            Ok(Done {
                result,
                events: events.unwrap_or_default(),
            })
        }
        "side_hustle_platforms" => platforms::platforms(conn, &parse(args)?).map(Done::only),
        "side_hustle_waiting" => flow::waiting(conn, ctx, &parse(args)?).map(Done::only),
        "side_hustle_profiles" => profiles::profiles(conn, ctx, &parse(args)?).map(Done::only),
        "side_hustle_fetch" => fetch::fetch(conn, ctx, &parse(args)?, &mut fetch::broker),
        "side_hustle_words" => words::words(conn, &parse(args)?).map(Done::only),
        "side_hustle_rate" => rate::rate(conn, ctx, &parse(args)?).map(Done::only),
        "side_hustle_nibwright_session" => {
            nibwright::session(conn, ctx.now, &parse(args)?).map(Done::only)
        }
        other => Err(internal(format!("{other} is in TOOLS without a handler"))),
    }
}
