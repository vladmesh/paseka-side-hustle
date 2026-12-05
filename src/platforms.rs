//! `side_hustle_platforms`: the platform table, and the owner's change of a platform's mode or
//! whether it is on. A mode never goes above the platform's `max_mode`.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::store::rank;
use crate::tools::{Fail, internal, invalid, not_found};

/// The arguments of `side_hustle_platforms`: none lists the table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Args {
    #[serde(default)]
    set: Option<Set>,
}

/// A change of one platform.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    key: String,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
}

fn change(conn: &Connection, set: &Set) -> Result<(), Fail> {
    if set.mode.is_none() && set.enabled.is_none() {
        return Err(invalid("set changes a mode or enabled"));
    }
    let max_mode: String = conn
        .query_row(
            "SELECT max_mode FROM platform WHERE key = ?1",
            params![set.key],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| not_found(format!("no platform {}", set.key)))?;
    if let Some(mode) = &set.mode {
        if rank(mode).map_err(invalid)? > rank(&max_mode).map_err(internal)? {
            return Err(invalid(format!(
                "platform {}: mode {mode} is above what its terms allow ({max_mode})",
                set.key
            )));
        }
        conn.execute(
            "UPDATE platform SET mode = ?2 WHERE key = ?1",
            params![set.key, mode],
        )?;
    }
    if let Some(enabled) = set.enabled {
        conn.execute(
            "UPDATE platform SET enabled = ?2 WHERE key = ?1",
            params![set.key, enabled],
        )?;
    }
    Ok(())
}

fn table(conn: &Connection) -> Result<Value, Fail> {
    let mut stmt = conn.prepare(
        "SELECT key, title, mode, max_mode, channel, enabled, tos_url, tos_clause
           FROM platform ORDER BY key",
    )?;
    let rows = stmt.query_map([], |r| {
        let title: String = r.get(1)?;
        let mode: String = r.get(2)?;
        let max_mode: String = r.get(3)?;
        let channel: String = r.get(4)?;
        let enabled: bool = r.get(5)?;
        Ok(json!({
            "key": r.get::<_, String>(0)?,
            "text": &title,
            "detail": format!(
                "{} · {mode} (max {max_mode}) · channel {channel}",
                if enabled { "on" } else { "off" }
            ),
            "title": title,
            "mode": mode,
            "max_mode": max_mode,
            "channel": channel,
            "enabled": enabled,
            "tos_url": r.get::<_, String>(6)?,
            "tos_clause": r.get::<_, String>(7)?,
        }))
    })?;
    Ok(json!({"items": rows.collect::<Result<Vec<_>, _>>()?}))
}

/// The platform table by key; with `set`, applies it first in one transaction.
///
/// # Errors
/// `not_found` for an unknown key, `invalid` for a set that changes nothing or a mode above the
/// platform's `max_mode` (the platform stays as it was), or a store failure.
pub fn platforms(conn: &mut Connection, args: &Args) -> Result<Value, Fail> {
    let tx = conn.transaction()?;
    if let Some(set) = &args.set {
        change(&tx, set)?;
    }
    let out = table(&tx)?;
    tx.commit()?;
    Ok(out)
}
