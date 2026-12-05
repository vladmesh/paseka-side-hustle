//! The tool dispatch: the manifest's tools, refusals, the arguments and settings a tool reads.

use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::{ingest, store};

/// The tools of `package/plugin.toml`.
pub const TOOLS: [&str; 8] = [
    "side_hustle_ingest",
    "side_hustle_draft",
    "side_hustle_outbox",
    "side_hustle_mark",
    "side_hustle_feed",
    "side_hustle_day",
    "side_hustle_platforms",
    "side_hustle_waiting",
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

/// The request's clock and the owner's settings as a tool sees them.
#[derive(Debug, Clone)]
pub struct Ctx<'a> {
    /// The host's time, Unix seconds.
    pub now: i64,
    /// The owner's settings, key to text; the host sends every setting, defaults included.
    pub settings: &'a Map<String, Value>,
}

impl Ctx<'_> {
    fn setting(&self, key: &str) -> Result<&str, Fail> {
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
/// `unknown_tool` for a tool outside the manifest, `unavailable` before `migrate` or for a tool
/// not built yet, else the tool's own refusal.
pub fn call(
    conn: &mut Connection,
    ctx: &Ctx<'_>,
    tool: &str,
    args: &Map<String, Value>,
) -> Result<Value, Fail> {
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
        "side_hustle_ingest" => ingest::ingest(conn, ctx, &parse(args)?),
        other => Err(Fail {
            code: "unavailable",
            message: format!("{other} is not built yet"),
        }),
    }
}
