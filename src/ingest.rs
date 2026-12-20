//! `side_hustle_ingest`: digest items become gigs of their platform, de-duplicated by
//! `(platform, id)`, with parsed pay and a score; a gig below `min_score` is skipped. The whole
//! call is one transaction, and every state change is a `gig_event` row.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::budget::{self, Pay, PayKind};
use crate::gig::move_to;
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

/// One digest item: from the assistant's call, or made by the program's own fetch.
#[derive(Debug, Clone, Deserialize)]
pub struct Item {
    /// The source, such as `himalayas` or `mail:Freelancer`; it names the platform.
    pub source: String,
    /// The source's id of the gig.
    pub id: String,
    /// The title as the source gives it.
    pub title: String,
    /// The link to the gig.
    pub url: String,
    /// The gig's original text.
    #[serde(default)]
    pub text: String,
    /// When it was posted: Unix seconds or an ISO 8601 text.
    #[serde(default)]
    pub posted: Option<Value>,
    /// The budget as the source writes it.
    #[serde(default)]
    pub budget: String,
    /// What else the source gives (Himalayas: `company_slug`, `job_slug`).
    #[serde(default)]
    pub extra: Map<String, Value>,
}

/// A new gig at or above `min_score`, on a platform of any mode.
#[derive(Debug, Clone)]
pub struct Qualified {
    /// The platform's title.
    pub platform: String,
    /// The gig's title.
    pub title: String,
    /// The budget as the source writes it.
    pub budget: String,
    /// The score.
    pub score: i64,
    /// The link to the gig.
    pub url: String,
}

struct Platform {
    key: String,
    title: String,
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
    check_items(&args.items)
}

/// Each item names its source, id, title and url, and its `posted` is a number, a text or null.
///
/// # Errors
/// `invalid` naming the first bad field.
pub fn check_items(items: &[Item]) -> Result<(), Fail> {
    for (i, item) in items.iter().enumerate() {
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
        if item
            .posted
            .as_ref()
            .is_some_and(|p| !(p.is_number() || p.is_string() || p.is_null()))
        {
            return Err(invalid(format!(
                "items[{i}].posted is a number, a text or null"
            )));
        }
    }
    Ok(())
}

fn platforms(tx: &Transaction<'_>) -> Result<Vec<Platform>, Fail> {
    let mut stmt =
        tx.prepare("SELECT key, title, mode, sources, enabled FROM platform ORDER BY key")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, bool>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (key, title, mode, sources, enabled) = row?;
        let sources = serde_json::from_str(&sources)
            .map_err(|e| internal(format!("platform {key}: sources: {e}")))?;
        out.push(Platform {
            key,
            title,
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
pub fn normalize(text: &str) -> String {
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `word` occurs in `hay` as whole words; both are normalized.
pub fn has_word(hay: &str, word: &str) -> bool {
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
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Days since 1970-01-01 of a `YYYY-MM-DD` day; none for another text.
pub fn day_number(day: &str) -> Option<i64> {
    let b = day.as_bytes();
    if day.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let part = |from: usize, len: usize| -> Option<i64> {
        let text = day.get(from..from + len)?;
        text.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| text.parse().ok())?
    };
    let (y, m, d) = (part(0, 4)?, part(5, 2)?, part(8, 2)?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days_from_civil(y, m, d))
}

/// Ingests `args.items`; answers the counts, the skipped items, the unmapped sources and the
/// gigs that need a draft. An EUR budget is converted by the request's `eur_usd`, else by the
/// latest stored rate (`side_hustle_rate`), else it stays unknown.
///
/// # Errors
/// `invalid` arguments or settings, or a store failure.
pub fn ingest(conn: &mut Connection, ctx: &Ctx<'_>, args: &Args) -> Result<Value, Fail> {
    check(args)?;
    Ok(ingest_items(conn, ctx, &args.items, args.eur_usd)?.0)
}

/// Ingests checked `items` in one transaction, converting EUR by `eur_usd` or the stored rate;
/// answers as [`ingest`] does, and the new gigs at or above `min_score` in the items' order.
///
/// # Errors
/// `invalid` settings, or a store failure.
pub fn ingest_items(
    conn: &mut Connection,
    ctx: &Ctx<'_>,
    items: &[Item],
    eur_usd: Option<f64>,
) -> Result<(Value, Vec<Qualified>), Fail> {
    let eur_usd = match eur_usd {
        Some(rate) => Some(rate),
        None => crate::rate::latest(conn)?.map(|(_, rate)| rate),
    };
    let rate_cents = ctx.decimal_cents("rate_usd_h")?;
    let min_score = ctx.int("min_score")?;
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO ingest_run (day, at) VALUES (?1, ?2)",
        params![ctx.day, ctx.now],
    )?;
    let platforms = platforms(&tx)?;
    let keywords = keywords(&tx)?;
    let mut added = 0;
    let mut duplicates = 0;
    let mut skipped = Vec::new();
    let mut unknown_source: Vec<&str> = Vec::new();
    let mut need_draft = Vec::new();
    let mut qualified = Vec::new();
    for item in items {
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
        let pay = budget::parse(&item.budget, eur_usd);
        let extra = Value::Object(item.extra.clone()).to_string();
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
            "INSERT INTO gig_event (gig_id, at, day, from_state, to_state, why)
             VALUES (?1, ?2, ?3, NULL, 'found', ?4)",
            params![gig, ctx.now, ctx.day, found_why],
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
        move_to(&tx, ctx, gig, "found", "scored", &summary)?;
        if points < min_score {
            let why = format!("{summary}; below min_score {min_score}");
            move_to(&tx, ctx, gig, "scored", "skipped", &why)?;
            skipped.push(json!({"source": item.source, "id": item.id, "why": why}));
            continue;
        }
        qualified.push(Qualified {
            platform: platform.title.clone(),
            title: item.title.clone(),
            budget: item.budget.clone(),
            score: points,
            url: item.url.clone(),
        });
        if platform.mode != "notify_only" {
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
    let answer = json!({
        "added": added,
        "duplicates": duplicates,
        "skipped": skipped,
        "unknown_source": unknown_source,
        "need_draft": need_draft,
    });
    Ok((answer, qualified))
}
