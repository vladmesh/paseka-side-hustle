//! `side_hustle_rate`: the EUR->USD reference rate the feed converts EUR budgets by. The program
//! fetches no rate: the assistant reads the ECB rate the owner's finances keep (`finances_rate`,
//! USD per 1 EUR) and stores it here; the latest one stored is used until a newer one comes.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ingest::day_number;
use crate::tools::{Ctx, Fail, invalid};

/// The rates a sane EUR->USD quote stays within; anything outside is a typo, not a market.
const SANE: (f64, f64) = (0.5, 3.0);

/// The arguments of `side_hustle_rate`: none answers the latest rate.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateArgs {
    #[serde(default)]
    set: Option<RateIn>,
}

/// One day's rate.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RateIn {
    /// USD per 1 EUR, as a number or decimal text.
    eur_usd: Value,
    day: String,
    source: String,
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The latest stored rate as `(day, USD per 1 EUR)`.
///
/// # Errors
/// A store failure.
pub fn latest(conn: &Connection) -> Result<Option<(String, f64)>, Fail> {
    Ok(conn
        .query_row(
            "SELECT day, eur_usd FROM rate ORDER BY day DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Stores a day's rate when asked, and answers the latest one (or null).
///
/// # Errors
/// `invalid` for a rate outside 0.5..3, a day that is not a past `YYYY-MM-DD`, or no source; a
/// store failure.
pub fn rate(conn: &mut Connection, ctx: &Ctx<'_>, args: &RateArgs) -> Result<Value, Fail> {
    if let Some(set) = &args.set {
        let value = number(&set.eur_usd)
            .filter(|v| v.is_finite() && *v > SANE.0 && *v < SANE.1)
            .ok_or_else(|| invalid("eur_usd is USD per 1 EUR, between 0.5 and 3"))?;
        if day_number(&set.day).is_none() || set.day.as_str() > ctx.day {
            return Err(invalid(format!(
                "day {:?} is not a past YYYY-MM-DD",
                set.day
            )));
        }
        let source = set.source.trim();
        if source.is_empty() || source.chars().count() > 60 {
            return Err(invalid(
                "a rate names its source (such as ECB), at most 60 characters",
            ));
        }
        conn.execute(
            "INSERT INTO rate (day, eur_usd, source, stored_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(day) DO UPDATE SET eur_usd = ?2, source = ?3, stored_at = ?4",
            params![set.day, value, source, ctx.now],
        )?;
    }
    let row: Option<(String, f64, String)> = conn
        .query_row(
            "SELECT day, eur_usd, source FROM rate ORDER BY day DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(json!({
        "latest": row.map(|(day, eur_usd, source)| json!({
            "day": day, "eur_usd": eur_usd, "source": source,
        })),
    }))
}
