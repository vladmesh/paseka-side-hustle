//! The read side of the feed: `side_hustle_feed` lists gigs newest first, `side_hustle_day`
//! counts a logical day's changes from the `gig_event` rows.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::tools::{Ctx, Fail, invalid, not_found};

/// The states a feed filter may name (`schema/tools.json`).
const STATES: [&str; 10] = [
    "found",
    "scored",
    "drafted",
    "confirm_send",
    "outbox",
    "waiting_owner",
    "sent",
    "applied_by_owner",
    "skipped",
    "failed",
];

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;

/// The arguments of `side_hustle_feed`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedArgs {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
    /// Only the gigs still open for a decision: scored, drafted, waiting for a send answer, in
    /// the outbox or waiting for the owner (the dashboard's feed; skipped ones stay out of it).
    #[serde(default)]
    open: bool,
}

/// The gigs newest first (by `found_at`, then id), of one state or platform when asked, at most
/// `limit`; each with the dashboard's `text` and `detail` and its latest draft or null.
///
/// # Errors
/// `invalid` for a state outside the feed or a limit outside 1..=200, `not_found` for an
/// unknown platform, or a store failure.
pub fn feed(conn: &Connection, args: &FeedArgs) -> Result<Value, Fail> {
    let limit = args.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(invalid(format!("limit {limit} is outside 1..={MAX_LIMIT}")));
    }
    if let Some(state) = &args.state
        && !STATES.contains(&state.as_str())
    {
        return Err(invalid(format!("no state {state:?}")));
    }
    if let Some(platform) = &args.platform {
        conn.query_row(
            "SELECT 1 FROM platform WHERE key = ?1",
            params![platform],
            |_| Ok(()),
        )
        .optional()?
        .ok_or_else(|| not_found(format!("no platform {platform}")))?;
    }
    let mut stmt = conn.prepare(
        "SELECT g.id, g.found_at,
                (SELECT e.day FROM gig_event e WHERE e.gig_id = g.id AND e.from_state IS NULL),
                g.platform, p.title, g.title, g.url, g.score, g.state,
                (SELECT text FROM draft d WHERE d.gig_id = g.id ORDER BY d.version DESC LIMIT 1)
           FROM gig g JOIN platform p ON p.key = g.platform
          WHERE (?1 IS NULL OR g.state = ?1) AND (?2 IS NULL OR g.platform = ?2)
            AND (?4 = 0 OR g.state IN ('scored', 'drafted', 'confirm_send', 'outbox',
                                       'waiting_owner'))
          ORDER BY g.found_at DESC, g.id DESC
          LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![args.state, args.platform, limit, args.open], |r| {
        let id: i64 = r.get(0)?;
        let platform_title: String = r.get(4)?;
        let title: String = r.get(5)?;
        let url: String = r.get(6)?;
        let score: Option<i64> = r.get(7)?;
        let state: String = r.get(8)?;
        let score_text = score.map_or_else(|| "unknown".to_owned(), |s| s.to_string());
        Ok(json!({
            "gig_id": id,
            "day": r.get::<_, String>(2)?,
            "at": r.get::<_, i64>(1)?,
            "platform": r.get::<_, String>(3)?,
            "title": title,
            "text": format!("{platform_title} · {title}"),
            "detail": format!("{state} · score {score_text} · {url}"),
            "url": url,
            "score": score,
            "state": state,
            "draft": r.get::<_, Option<String>>(9)?,
        }))
    })?;
    Ok(json!({"items": rows.collect::<Result<Vec<_>, _>>()?}))
}

/// The arguments of `side_hustle_day`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayArgs {
    #[serde(default)]
    day: Option<String>,
}

fn is_day(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

/// A count stat: null and unknown without a record, else against `cap` when it has one.
fn stat(value: Option<i64>, cap: Option<i64>) -> Value {
    let state = match (value, cap) {
        (Some(v), Some(c)) if v < c => "under",
        (Some(v), Some(c)) if v == c => "met",
        (Some(_), Some(_)) => "over",
        _ => "unknown",
    };
    json!({
        "value": value,
        "target": cap.map(|c| json!({"max": c})),
        "state": state,
        "unit": "",
    })
}

/// The gigs found, skipped and sent on `args.day` (default the request's day), and those waiting
/// for the owner now; every count is null for a day the store has no record of (before the first
/// ingest, or after the request's day), and `waiting` is null for any day but the request's.
///
/// # Errors
/// `invalid` for a day not `YYYY-MM-DD` or a malformed `daily_send_cap`, or a store failure.
pub fn day(conn: &Connection, ctx: &Ctx<'_>, args: &DayArgs) -> Result<Value, Fail> {
    let day = args.day.as_deref().unwrap_or(ctx.day);
    if !is_day(day) {
        return Err(invalid(format!("day {day:?} is not YYYY-MM-DD")));
    }
    let cap = ctx.int("daily_send_cap")?;
    let first: Option<String> =
        conn.query_row("SELECT min(day) FROM ingest_run", [], |r| r.get(0))?;
    let known = first.is_some_and(|first| first.as_str() <= day) && day <= ctx.day;
    let count = |to: &str| -> Result<Option<i64>, Fail> {
        if !known {
            return Ok(None);
        }
        Ok(Some(conn.query_row(
            "SELECT count(*) FROM gig_event WHERE day = ?1 AND to_state = ?2",
            params![day, to],
            |r| r.get(0),
        )?))
    };
    let found = count("found")?;
    let skipped = count("skipped")?;
    let sent = count("sent")?;
    let waiting = if known && day == ctx.day {
        Some(conn.query_row(
            "SELECT count(*) FROM gig WHERE state IN ('confirm_send', 'waiting_owner')",
            [],
            |r| r.get::<_, i64>(0),
        )?)
    } else {
        None
    };
    let stats = [
        ("found", "Found", "Найдено", stat(found, None)),
        ("skipped", "Skipped", "Пропущено", stat(skipped, None)),
        ("sent", "Sent", "Отправлено", stat(sent, Some(cap))),
        (
            "waiting",
            "Waiting for you",
            "Ждёт вас",
            stat(waiting, None),
        ),
    ]
    .into_iter()
    .map(|(id, en, ru, stat)| json!({"id": id, "title": {"en": en, "ru": ru}, "stat": stat}))
    .collect::<Vec<_>>();
    Ok(json!({
        "day": day,
        "found": found,
        "skipped": skipped,
        "sent": sent,
        "waiting": waiting,
        "stats": stats,
    }))
}

/// The evening summary's line of a `side_hustle_day` answer `day`, in the request's language:
/// each known count, `sent` against `daily_send_cap`; none when every count is unknown or 0, so
/// a quiet day adds no block to the summary.
pub fn evening_line(day: &Value, ctx: &Ctx<'_>) -> Option<String> {
    let count = |key: &str| day[key].as_i64();
    let (found, skipped, sent, waiting) = (
        count("found"),
        count("skipped"),
        count("sent"),
        count("waiting"),
    );
    if [found, skipped, sent, waiting]
        .iter()
        .all(|c| c.unwrap_or(0) == 0)
    {
        return None;
    }
    let cap = ctx.int("daily_send_cap").ok();
    let sent = sent.map(|n| match (cap, ctx.ru) {
        (Some(cap), true) => format!("отправлено {n} из {cap}"),
        (Some(cap), false) => format!("{n} of {cap} sent"),
        (None, true) => format!("отправлено {n}"),
        (None, false) => format!("{n} sent"),
    });
    let parts: Vec<String> = if ctx.ru {
        [
            found.map(|n| format!("найдено {n}")),
            skipped.map(|n| format!("пропущено {n}")),
            sent,
            waiting.map(|n| format!("ждут вашего нажатия {n}")),
        ]
    } else {
        [
            found.map(|n| format!("{n} found")),
            skipped.map(|n| format!("{n} skipped")),
            sent,
            waiting.map(|n| format!("{n} waiting for your tap")),
        ]
    }
    .into_iter()
    .flatten()
    .collect();
    let line = parts.join(", ");
    let mut chars = line.chars();
    let first = chars.next()?.to_uppercase().collect::<String>();
    Some(format!("{first}{}.", chars.as_str()))
}
