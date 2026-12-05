//! `side_hustle_ingest`: digest items become gigs of their platform, de-duplicated by
//! `(platform, id)`, with parsed pay and a score; a gig below `min_score` is skipped. The whole
//! call is one transaction, and every state change is a `gig_event` row.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::budget::{self, Pay, PayKind};
use crate::tools::{Ctx, Fail, internal, invalid};

/// The most items one call takes.
pub const MAX_ITEMS: usize = 200;

/// What a hourly maximum below the owner's rate costs.
const BELOW_RATE: i64 = -3;
/// What a hourly maximum at or above the owner's rate adds.
const AT_RATE: i64 = 1;

/// The arguments of `side_hustle_ingest` (`schema/tools.json`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Args {
    items: Vec<Item>,
    #[serde(default)]
    eur_usd: Option<f64>,
}

/// One digest item.
#[derive(Debug, Deserialize)]
pub struct Item {
    source: String,
    id: String,
    title: String,
    url: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    posted: Option<Value>,
    #[serde(default)]
    budget: String,
    #[serde(default)]
    extra: Option<Map<String, Value>>,
}

struct Platform {
    key: String,
    mode: String,
    sources: Vec<String>,
    enabled: bool,
}

fn check(args: &Args) -> Result<(), Fail> {
    if args.items.len() > MAX_ITEMS {
        return Err(invalid(format!(
            "{} items: a call takes at most {MAX_ITEMS}",
            args.items.len()
        )));
    }
    if let Some(rate) = args.eur_usd
        && !(rate.is_finite() && rate > 0.0)
    {
        return Err(invalid("eur_usd is a positive number"));
    }
    for (i, item) in args.items.iter().enumerate() {
        for (field, value) in [
            ("source", &item.source),
            ("id", &item.id),
            ("title", &item.title),
            ("url", &item.url),
        ] {
            if value.is_empty() {
                return Err(invalid(format!("items[{i}].{field} is empty")));
            }
        }
    }
    Ok(())
}

fn platforms(tx: &Transaction<'_>) -> Result<Vec<Platform>, Fail> {
    let mut stmt = tx.prepare("SELECT key, mode, sources, enabled FROM platform ORDER BY key")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, bool>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (key, mode, sources, enabled) = row?;
        let sources = serde_json::from_str(&sources)
            .map_err(|e| internal(format!("platform {key}: sources: {e}")))?;
        out.push(Platform {
            key,
            mode,
            sources,
            enabled,
        });
    }
    Ok(out)
}

fn keywords(tx: &Transaction<'_>) -> Result<Vec<(String, i64)>, Fail> {
    let mut stmt = tx.prepare("SELECT word, weight FROM keyword ORDER BY word")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// `text` lowercased with every whitespace run as one space.
fn normalize(text: &str) -> String {
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `word` occurs in `hay` as whole words; both are normalized.
fn has_word(hay: &str, word: &str) -> bool {
    !word.is_empty()
        && hay.match_indices(word).any(|(i, _)| {
            !hay[..i].chars().next_back().is_some_and(is_word_char)
                && !hay[i + word.len()..]
                    .chars()
                    .next()
                    .is_some_and(is_word_char)
        })
}

fn dollars(cents: i64) -> String {
    if cents % 100 == 0 {
        format!("${}", cents / 100)
    } else {
        format!("${}.{:02}", cents / 100, cents % 100)
    }
}

/// The score of a gig and one short reason per contribution: the weights of the keywords hit
/// in its title and text, and the hourly maximum against the owner's rate.
fn score(
    title: &str,
    text: &str,
    keywords: &[(String, i64)],
    pay: &Pay,
    rate_cents: i64,
) -> (i64, Vec<String>) {
    let hay = normalize(&format!("{title} {text}"));
    let mut total = 0;
    let mut reasons = Vec::new();
    for (word, weight) in keywords {
        if has_word(&hay, &normalize(word)) {
            total += weight;
            reasons.push(format!("{word} {weight:+}"));
        }
    }
    if let (PayKind::Hourly, Some(max)) = (pay.kind, pay.max_cents) {
        let (points, relation) = if max < rate_cents {
            (BELOW_RATE, "below")
        } else {
            (AT_RATE, "at or above")
        };
        total += points;
        reasons.push(format!(
            "hourly max {}/h {relation} rate {}/h {points:+}",
            dollars(max),
            dollars(rate_cents)
        ));
    }
    (total, reasons)
}

/// Unix seconds of a digest `posted`: a number, or an ISO 8601 date with an optional time and
/// offset; anything else is unknown.
fn posted_at(posted: Option<&Value>) -> Option<i64> {
    match posted? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok().or_else(|| iso_seconds(s.trim())),
        _ => None,
    }
}

fn iso_seconds(s: &str) -> Option<i64> {
    let digits = |from: usize, len: usize| -> Option<i64> {
        let part = s.get(from..from + len)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse::<i64>().ok())?
    };
    let sep = |at: usize, c: u8| s.as_bytes().get(at) == Some(&c);
    if !(sep(4, b'-') && sep(7, b'-')) {
        return None;
    }
    let (y, m, d) = (digits(0, 4)?, digits(5, 2)?, digits(8, 2)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut at = 10;
    let mut seconds = 0;
    if sep(at, b'T') || sep(at, b' ') {
        if !sep(at + 3, b':') {
            return None;
        }
        seconds = digits(at + 1, 2)? * 3600 + digits(at + 4, 2)? * 60;
        at += 6;
        if sep(at, b':') {
            seconds += digits(at + 1, 2)?;
            at += 3;
            if sep(at, b'.') {
                at += 1;
                while s.as_bytes().get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1;
                }
            }
        }
    }
    let offset = match s.get(at..)? {
        "" | "Z" | "z" => 0,
        rest if rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) => {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            if !sep(at + 3, b':') {
                return None;
            }
            sign * (digits(at + 1, 2)? * 3600 + digits(at + 4, 2)? * 60)
        }
        _ => return None,
    };
    Some(days_from_civil(y, m, d) * 86_400 + seconds - offset)
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn move_to(
    tx: &Transaction<'_>,
    gig: i64,
    from: &str,
    to: &str,
    why: &str,
    now: i64,
) -> Result<(), Fail> {
    tx.execute(
        "UPDATE gig SET state = ?2, state_reason = ?3 WHERE id = ?1",
        params![gig, to, why],
    )?;
    tx.execute(
        "INSERT INTO gig_event (gig_id, at, from_state, to_state, why) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![gig, now, from, to, why],
    )?;
    Ok(())
}

/// Ingests `args.items`; answers the counts, the skipped items, the unmapped sources and the
/// gigs that need a draft.
///
/// # Errors
/// `invalid` arguments or settings, or a store failure.
pub fn ingest(conn: &mut Connection, ctx: &Ctx<'_>, args: &Args) -> Result<Value, Fail> {
    check(args)?;
    let rate_cents = ctx.decimal_cents("rate_usd_h")?;
    let min_score = ctx.int("min_score")?;
    let tx = conn.transaction()?;
    let platforms = platforms(&tx)?;
    let keywords = keywords(&tx)?;
    let mut added = 0;
    let mut duplicates = 0;
    let mut skipped = Vec::new();
    let mut unknown_source: Vec<&str> = Vec::new();
    let mut need_draft = Vec::new();
    for item in &args.items {
        let Some(platform) = platforms.iter().find(|p| p.sources.contains(&item.source)) else {
            if !unknown_source.contains(&item.source.as_str()) {
                unknown_source.push(&item.source);
            }
            continue;
        };
        if !platform.enabled {
            skipped.push(json!({
                "source": item.source,
                "id": item.id,
                "why": format!("platform {} is off", platform.key),
            }));
            continue;
        }
        let seen = tx
            .query_row(
                "SELECT 1 FROM gig WHERE platform = ?1 AND external_id = ?2",
                params![platform.key, item.id],
                |_| Ok(()),
            )
            .optional()?;
        if seen.is_some() {
            duplicates += 1;
            continue;
        }
        let pay = budget::parse(&item.budget, args.eur_usd);
        let extra = Value::Object(item.extra.clone().unwrap_or_default()).to_string();
        let found_why = format!("from {}", item.source);
        tx.execute(
            "INSERT INTO gig (platform, external_id, url, title, body, budget_text, pay_kind,
                 pay_min_cents, pay_max_cents, posted_at, found_at, extra, state, state_reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'found', ?13)",
            params![
                platform.key,
                item.id,
                item.url,
                item.title,
                item.text,
                item.budget,
                pay.kind.as_str(),
                pay.min_cents,
                pay.max_cents,
                posted_at(item.posted.as_ref()),
                ctx.now,
                extra,
                found_why
            ],
        )?;
        let gig = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO gig_event (gig_id, at, from_state, to_state, why)
             VALUES (?1, ?2, NULL, 'found', ?3)",
            params![gig, ctx.now, found_why],
        )?;
        added += 1;

        let (points, reasons) = score(&item.title, &item.text, &keywords, &pay, rate_cents);
        let reasons_json = serde_json::to_string(&reasons).map_err(|e| internal(e.to_string()))?;
        tx.execute(
            "UPDATE gig SET score = ?2, score_reasons = ?3 WHERE id = ?1",
            params![gig, points, reasons_json],
        )?;
        let summary = if reasons.is_empty() {
            format!("score {points}")
        } else {
            format!("score {points}: {}", reasons.join("; "))
        };
        move_to(&tx, gig, "found", "scored", &summary, ctx.now)?;
        if points < min_score {
            let why = format!("{summary}; below min_score {min_score}");
            move_to(&tx, gig, "scored", "skipped", &why, ctx.now)?;
            skipped.push(json!({"source": item.source, "id": item.id, "why": why}));
        } else if platform.mode != "notify_only" {
            need_draft.push(json!({
                "gig_id": gig,
                "platform": platform.key,
                "title": item.title,
                "url": item.url,
                "score": points,
                "score_reasons": reasons,
                "mode": platform.mode,
            }));
        }
    }
    tx.commit()?;
    Ok(json!({
        "added": added,
        "duplicates": duplicates,
        "skipped": skipped,
        "unknown_source": unknown_source,
        "need_draft": need_draft,
    }))
}
