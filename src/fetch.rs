//! `side_hustle_fetch`: the program fetches gigs itself, through the run's network broker
//! (`rights.network`), and ingests them as `side_hustle_ingest` does:
//!
//! - **Himalayas**, the public feed `GET https://himalayas.app/jobs/api` (Terms 30A allow the
//!   public API and a personal agent), newest first, paged by `nextCursor` until a job older
//!   than the last run's newest; only contract, part-time and temporary jobs, and only those
//!   open to one of the owner's places (`side_hustle_words`), are kept. The gig's text is the
//!   job's own description, its link the `applicationLink` Himalayas gives (Terms 113(a)).
//! - **Job-alert mail** in the owner's Gmail (the built-in Google connector's secrets, read
//!   only): the mails since the last run from the senders of `platform.mail_from`, each parsed
//!   by its platform's parser into one gig per project with the mail's own text.
//! - **Nibwright** (`nibwright`), the same mail read for the Upwork platform only, from
//!   Nibwright's sender alone: a cheap source an external caller polls every 1-2 minutes over the
//!   host's client socket. Its run with nothing new is one token refresh and one list.
//!
//! A new Nibwright gig of `mail` or `nibwright` links to its job on upwork.com when the owner's
//! Nibwright session is stored (`crate::nibwright`), else to its Nibwright match.
//!
//! The host runs `himalayas` and `mail` every hour (`[[schedule]]`); a run of the host or the
//! owner's client that adds gigs at or above `min_score` wakes the assistant with one `notify`
//! listing the best of them. A source that fails is recorded and tried again on the next run; the
//! answer says why in `troubles`, it is not a refusal.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::ingest::{self, Item, MAX_ITEMS, Qualified};
use crate::mail;
use crate::net::{self, Https};
use crate::nibwright;
use crate::tools::{Ctx, Done, Fail, internal, invalid};
use crate::wire::{EventOut, NOTIFY_MAX};
use crate::words;

/// The Himalayas feed's host.
pub const HIMALAYAS: &str = "himalayas.app";
/// Google's token host.
pub const GOOGLE_TOKEN: &str = "oauth2.googleapis.com";
/// The Gmail API's host.
pub const GMAIL: &str = "gmail.googleapis.com";
/// The stash name of the Google OAuth client (the built-in `google` connector).
pub const CLIENT_SECRET: &str = "GOOGLE_OAUTH_CLIENT";
/// The stash name of the owner's Google grant (`{"refresh_token", "scope"}`).
pub const TOKEN_SECRET: &str = "GOOGLE_OAUTH_TOKEN";
/// The sender of Nibwright's job alerts.
const NIBWRIGHT_SENDER: &str = "no-reply@nibwright.com";

/// Pages of the Himalayas feed one run reads by default, and at most.
const DEFAULT_PAGES: u32 = 8;
const MAX_PAGES: u32 = 20;
/// Mails one run reads at most.
const MAX_MAILS: usize = 30;
/// How far back the first mail run looks, seconds.
const FIRST_MAIL_SPAN: i64 = 2 * 86_400;
/// The overlap of a mail run with the last one, seconds (Gmail's `after:` is coarse).
const MAIL_OVERLAP: i64 = 3_600;
/// The sources that read mail, each with its own cursor.
const MAIL_SOURCES: [&str; 2] = ["mail", "nibwright"];

/// The gigs a fetch's notify lists at most.
const NOTICE_GIGS: usize = 3;
/// The longest title a notify line carries, characters.
const NOTICE_TITLE: usize = 80;
/// The shortest a title is cut to before its line moves into `+N more`, but for the best gig.
const NOTICE_TITLE_MIN: usize = 16;

/// The Himalayas employment types kept: side work, not a full-time job.
const KEPT_TYPES: [&str; 5] = [
    "contractor",
    "part time",
    "temporary",
    "freelance",
    "freelancer",
];

/// The arguments of `side_hustle_fetch`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchArgs {
    /// `himalayas`, `mail` and `nibwright`; default `himalayas` and `mail`.
    #[serde(default)]
    sources: Option<Vec<String>>,
    /// Himalayas pages to read at most, 1 to 20 (default 8, 20 jobs a page).
    #[serde(default)]
    max_pages: Option<u32>,
}

/// Opens the HTTPS client of a run from the broker socket path.
pub type Connect<'a> = dyn FnMut(&str) -> Result<Box<dyn Https>, String> + 'a;

/// The program's [`Connect`]: the run's broker.
///
/// # Errors
/// The broker socket cannot be reached, or TLS cannot be configured.
pub fn broker(path: &str) -> Result<Box<dyn Https>, String> {
    net::Broker::connect(path).map(|c| Box::new(c) as Box<dyn Https>)
}

/// A trouble of one source: its code and the owner's words.
#[derive(Debug, Clone)]
struct Trouble {
    source: &'static str,
    code: &'static str,
    detail: String,
}

impl Trouble {
    fn new(source: &'static str, code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            source,
            code,
            detail: detail.into(),
        }
    }

    fn words(&self, ctx: &Ctx<'_>) -> String {
        let (en, ru) = match self.code {
            "no_network" => (
                "the server gave the plugin no network; update Paseka or reinstall the plugin"
                    .to_owned(),
                "сервер не дал плагину сеть; обновите Пасеку или переустановите плагин".to_owned(),
            ),
            "no_google" => (
                "no Google connection: connect Google (Gmail) in Settings, or send /secret GOOGLE_OAUTH_CLIENT"
                    .to_owned(),
                "нет подключения Google: подключите Google (Gmail) в Настройках или отправьте /secret GOOGLE_OAUTH_CLIENT"
                    .to_owned(),
            ),
            "google_refused" => (
                format!("Google refused the token: {}", self.detail),
                format!("Google не принял токен: {}", self.detail),
            ),
            "reconnect_needed" => (
                "Nibwright lost its Upwork connection: reconnect Upwork in Nibwright; no Upwork alerts come until then"
                    .to_owned(),
                "Nibwright потерял подключение к Upwork: переподключите Upwork в Nibwright; до этого письма об Upwork не придут"
                    .to_owned(),
            ),
            "nibwright_session" => (
                "the Nibwright session ended: sign in to Nibwright again and re-seed the session; until then Upwork gigs link to Nibwright. No money is involved and nothing was sent"
                    .to_owned(),
                "сессия Nibwright закончилась: войдите в Nibwright заново и снова передайте сессию плагину; до этого заказы Upwork ведут на Nibwright. Деньги не затронуты, ничего не отправлено"
                    .to_owned(),
            ),
            _ => (
                format!("{} unreachable: {}", self.source, self.detail),
                format!("{} недоступен: {}", self.source, self.detail),
            ),
        };
        if ctx.ru { ru } else { en }
    }

    fn json(&self, ctx: &Ctx<'_>) -> Value {
        json!({"source": self.source, "code": self.code, "message": self.words(ctx)})
    }
}

/// Percent-encodes `text` for a URL query or a form body.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn state(conn: &Connection, source: &str) -> Result<Option<String>, Fail> {
    Ok(conn
        .query_row(
            "SELECT cursor FROM fetch_state WHERE source = ?1",
            params![source],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

fn record(
    conn: &Connection,
    ctx: &Ctx<'_>,
    source: &str,
    cursor: Option<&str>,
    trouble: Option<&Trouble>,
    added: i64,
) -> Result<(), Fail> {
    let ok_at = trouble.is_none().then_some(ctx.now);
    conn.execute(
        "INSERT INTO fetch_state (source, cursor, tried_at, ok_at, trouble, added)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(source) DO UPDATE SET cursor = coalesce(?2, cursor), tried_at = ?3,
             ok_at = coalesce(?4, ok_at), trouble = ?5, added = ?6",
        params![
            source,
            cursor,
            ctx.now,
            ok_at,
            trouble.map_or_else(String::new, |t| format!("{}: {}", t.code, t.detail)),
            added
        ],
    )?;
    Ok(())
}

/// The text of a JSON value that may be a string or a number.
fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().filter_map(text_of).collect())
        .unwrap_or_default()
}

/// The budget text of a Himalayas job: `USD 50-70/hr`, or empty without a salary.
fn himalayas_budget(job: &Value) -> String {
    let (Some(min), currency) = (
        text_of(&job["minSalary"]).or_else(|| text_of(&job["maxSalary"])),
        job["currency"].as_str().unwrap_or_default(),
    ) else {
        return String::new();
    };
    if currency.is_empty() {
        return String::new();
    }
    let max = text_of(&job["maxSalary"]).unwrap_or_else(|| min.clone());
    let period = match job["salaryPeriod"].as_str().unwrap_or_default() {
        "hourly" | "hour" => "/hr",
        "daily" | "day" => "/day",
        "weekly" | "week" => "/week",
        "monthly" | "month" => "/month",
        _ => "/year",
    };
    format!("{currency} {min}-{max}{period}")
}

/// Whether a Himalayas job is side work open to one of `places` (none: any place).
pub fn himalayas_keeps(job: &Value, places: &[String]) -> bool {
    let kind = job["employmentType"]
        .as_str()
        .unwrap_or_default()
        .to_lowercase();
    if !KEPT_TYPES.contains(&kind.as_str()) {
        return false;
    }
    let restrictions = strings(&job["locationRestrictions"]);
    restrictions.is_empty()
        || places.is_empty()
        || restrictions.iter().any(|r| {
            let r = r.to_lowercase();
            places.iter().any(|p| r.contains(p.as_str()))
        })
}

/// The gig of a Himalayas job, its text the job's own description.
pub fn himalayas_item(job: &Value) -> Option<Item> {
    let url = job["applicationLink"]
        .as_str()
        .filter(|u| u.starts_with("https://"))?;
    let id = job["guid"]
        .as_str()
        .filter(|g| !g.is_empty())
        .unwrap_or(url);
    let title = job["title"].as_str().filter(|t| !t.trim().is_empty())?;
    let company = job["companyName"].as_str().unwrap_or_default();
    let kind = job["employmentType"].as_str().unwrap_or_default();
    let places = strings(&job["locationRestrictions"]);
    let seniority = strings(&job["seniority"]);
    let mut head = vec![company.to_owned(), kind.to_owned()];
    if !seniority.is_empty() {
        head.push(seniority.join(", "));
    }
    head.push(if places.is_empty() {
        "anywhere".to_owned()
    } else {
        places.join(", ")
    });
    let head: Vec<String> = head.into_iter().filter(|h| !h.is_empty()).collect();
    let description = mail::html_text(job["description"].as_str().unwrap_or_default());
    let mut extra = Map::new();
    let path = id.split(['?', '#']).next().unwrap_or_default();
    if let Some(slug) = job["companySlug"].as_str() {
        extra.insert("company_slug".to_owned(), json!(slug));
    }
    if let Some(job_slug) = path.rsplit('/').next().filter(|s| !s.is_empty()) {
        extra.insert("job_slug".to_owned(), json!(job_slug));
    }
    extra.insert("company".to_owned(), json!(company));
    extra.insert("employment_type".to_owned(), json!(kind));
    extra.insert("location_restrictions".to_owned(), json!(places));
    Some(Item {
        source: "himalayas".to_owned(),
        id: id.to_owned(),
        title: title.trim().to_owned(),
        url: url.to_owned(),
        text: format!("{}\n\n{description}", head.join(" · ")),
        posted: job.get("pubDate").cloned().filter(|p| !p.is_null()),
        budget: himalayas_budget(job),
        extra,
    })
}

/// What the Himalayas part of a run found.
#[derive(Debug, Default)]
struct Found {
    items: Vec<Item>,
    pages: u32,
    jobs: usize,
    newest: Option<i64>,
}

fn himalayas(
    https: &mut dyn Https,
    high: Option<i64>,
    places: &[String],
    max_pages: u32,
) -> Result<Found, String> {
    let mut found = Found {
        newest: high,
        ..Found::default()
    };
    let mut cursor: Option<String> = None;
    while found.pages < max_pages {
        let path = match &cursor {
            Some(c) => format!("/jobs/api?limit=20&cursor={}", encode(c)),
            None => "/jobs/api?limit=20".to_owned(),
        };
        let reply = https.request("GET", HIMALAYAS, &path, &[("Accept", "application/json")])?;
        if reply.status != 200 {
            return Err(format!("HTTP {} on {path}", reply.status));
        }
        found.pages += 1;
        let page: Value = serde_json::from_slice(&reply.body)
            .map_err(|e| format!("the feed is not JSON: {e}"))?;
        let jobs = page["jobs"].as_array().cloned().unwrap_or_default();
        let mut older = false;
        for job in &jobs {
            let posted = job["pubDate"]
                .as_i64()
                .or_else(|| job["pubDate"].as_str().and_then(|p| p.parse().ok()));
            if let Some(p) = posted {
                found.newest = Some(found.newest.map_or(p, |n| n.max(p)));
                if high.is_some_and(|h| p < h) {
                    older = true;
                    continue;
                }
            }
            found.jobs += 1;
            if himalayas_keeps(job, places)
                && let Some(item) = himalayas_item(job)
            {
                found.items.push(item);
            }
        }
        cursor = page["nextCursor"]
            .as_str()
            .filter(|c| !c.is_empty())
            .map(str::to_owned);
        if older || jobs.is_empty() || cursor.is_none() {
            break;
        }
    }
    Ok(found)
}

/// A Google access token from the stash's client and grant.
fn google_token(
    https: &mut dyn Https,
    ctx: &Ctx<'_>,
    source: &'static str,
) -> Result<String, Trouble> {
    let secret = |name: &str| -> Option<Value> {
        let text = ctx.secrets.get(name)?.as_str()?;
        serde_json::from_str(text).ok()
    };
    let (Some(client), Some(grant)) = (secret(CLIENT_SECRET), secret(TOKEN_SECRET)) else {
        return Err(Trouble::new(source, "no_google", ""));
    };
    let client = if client["web"].is_object() {
        &client["web"]
    } else if client["installed"].is_object() {
        &client["installed"]
    } else {
        &client
    };
    let field = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let id = field(client, "client_id");
    let key = field(client, "client_secret");
    let refresh = field(&grant, "refresh_token");
    if id.is_empty() || key.is_empty() || refresh.is_empty() {
        return Err(Trouble::new(source, "no_google", ""));
    }
    let body = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        encode(&id),
        encode(&key),
        encode(&refresh)
    );
    let reply = https
        .send(
            "POST",
            GOOGLE_TOKEN,
            "/token",
            &[
                ("Content-Type", "application/x-www-form-urlencoded"),
                ("Accept", "application/json"),
            ],
            body.as_bytes(),
        )
        .map_err(|e| Trouble::new(source, "unreachable", e))?;
    let answer: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
    if reply.status != 200 {
        let why = answer["error"].as_str().unwrap_or("no reason").to_owned();
        return Err(Trouble::new(
            source,
            "google_refused",
            format!("HTTP {} {why}", reply.status),
        ));
    }
    answer["access_token"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Trouble::new(source, "google_refused", "no access_token"))
}

/// A mail platform: its key, its source name and its sender domains.
struct MailPlatform {
    key: String,
    source: String,
    domains: Vec<String>,
}

/// The mail platforms `source` reads and its Gmail `from:` term: every mail platform for
/// `mail`, the Upwork platform read through Nibwright for `nibwright`.
fn mail_source(conn: &Connection, source: &str) -> Result<(Vec<MailPlatform>, String), Fail> {
    let platforms = mail_platforms(conn)?;
    if source == "nibwright" {
        let upwork: Vec<MailPlatform> = platforms
            .into_iter()
            .filter(|p| p.key == "upwork" && p.domains.iter().any(|d| d == mail::NIBWRIGHT))
            .collect();
        return Ok((upwork, NIBWRIGHT_SENDER.to_owned()));
    }
    let domains: Vec<&str> = platforms
        .iter()
        .flat_map(|p| p.domains.iter().map(String::as_str))
        .collect();
    let from = format!("({})", domains.join(" OR "));
    Ok((platforms, from))
}

fn mail_platforms(conn: &Connection) -> Result<Vec<MailPlatform>, Fail> {
    let mut stmt = conn.prepare(
        "SELECT key, sources, mail_from FROM platform
          WHERE enabled = 1 AND mail_from != '' ORDER BY key",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (key, sources, from) = row?;
        let sources: Vec<String> = serde_json::from_str(&sources)
            .map_err(|e| internal(format!("platform {key}: sources: {e}")))?;
        let Some(source) = sources.into_iter().find(|s| s.starts_with("mail:")) else {
            continue;
        };
        out.push(MailPlatform {
            key,
            source,
            domains: from
                .split(',')
                .map(|d| d.trim().to_lowercase())
                .filter(|d| !d.is_empty())
                .collect(),
        });
    }
    Ok(out)
}

/// What a mail source of a run found.
#[derive(Debug, Default)]
struct Mails {
    items: Vec<Item>,
    read: Vec<(String, usize)>,
    newest: Option<i64>,
    listed: usize,
    more: usize,
    unlinked: usize,
    troubles: Vec<Trouble>,
}

/// The mails of `source` from `from` after `after` not read before, parsed by their platform.
fn gmail(
    conn: &Connection,
    https: &mut dyn Https,
    ctx: &Ctx<'_>,
    source: &'static str,
    platforms: &[MailPlatform],
    from: &str,
    after: i64,
) -> Result<Mails, Trouble> {
    let token = google_token(https, ctx, source)?;
    let bearer = format!("Bearer {token}");
    let headers = [
        ("Authorization", bearer.as_str()),
        ("Accept", "application/json"),
    ];
    let query = format!("from:{from} after:{after}");
    let path = format!(
        "/gmail/v1/users/me/messages?maxResults={MAX_MAILS}&q={}",
        encode(&query)
    );
    let fail = |e: String| Trouble::new(source, "unreachable", e);
    let reply = https.request("GET", GMAIL, &path, &headers).map_err(fail)?;
    if reply.status != 200 {
        return Err(Trouble::new(
            source,
            if reply.status == 401 || reply.status == 403 {
                "google_refused"
            } else {
                "unreachable"
            },
            format!("Gmail HTTP {}", reply.status),
        ));
    }
    let list: Value = serde_json::from_slice(&reply.body)
        .map_err(|e| Trouble::new(source, "unreachable", format!("Gmail list: {e}")))?;
    let ids: Vec<String> = list["messages"]
        .as_array()
        .map(|m| {
            m.iter()
                .filter_map(|x| x["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let mut out = Mails {
        listed: ids.len(),
        ..Mails::default()
    };
    for id in ids {
        let seen = conn
            .query_row("SELECT 1 FROM mail_seen WHERE id = ?1", params![id], |_| {
                Ok(())
            })
            .optional()
            .map_err(|e| Trouble::new(source, "store", e.to_string()))?;
        if seen.is_some() {
            continue;
        }
        let path = format!("/gmail/v1/users/me/messages/{}?format=full", encode(&id));
        let reply = https.request("GET", GMAIL, &path, &headers).map_err(fail)?;
        if reply.status != 200 {
            return Err(fail(format!("Gmail HTTP {} on a message", reply.status)));
        }
        let message: Value =
            serde_json::from_slice(&reply.body).map_err(|e| fail(format!("Gmail message: {e}")))?;
        let Some(m) = mail::mail(&message) else {
            continue;
        };
        out.newest = Some(out.newest.map_or(m.at, |n| n.max(m.at)));
        let found = platforms
            .iter()
            .find(|p| p.domains.iter().any(|d| mail::from_domain(&m.from, d)))
            .map(|p| mail::alert(&p.key, &p.source, &m))
            .unwrap_or_default();
        if found.reconnect {
            out.troubles.push(Trouble::new(
                "nibwright",
                "reconnect_needed",
                m.subject.clone(),
            ));
        }
        out.more += found.more;
        out.unlinked += found.unlinked;
        out.read.push((m.id.clone(), found.items.len()));
        out.items.extend(found.items);
    }
    Ok(out)
}

/// `title` with its whitespace folded, cut to `cap` characters by a trailing ellipsis.
fn cut_title(title: &str, cap: usize) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.chars().count() <= cap {
        return title;
    }
    if cap == 0 {
        return String::new();
    }
    let mut out: String = title.chars().take(cap - 1).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// The notify line of `gig`, its title cut to `cap`: platform, score, title, budget and url.
fn notice_line(gig: &Qualified, cap: usize, ru: bool) -> String {
    let score = if ru { "оценка" } else { "score" };
    let parts: Vec<String> = [cut_title(&gig.title, cap), gig.budget.trim().to_owned()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .chain([gig.url.clone()])
        .collect();
    format!(
        "{}, {score} {}: {}",
        gig.platform,
        gig.score,
        parts.join(" · ")
    )
}

/// The notify text of a run's `gigs` at or above `min_score`, none without one: the best
/// [`NOTICE_GIGS`] (ties in arrival order) a line each, then `+N more` for the rest, within
/// [`NOTIFY_MAX`] characters with every url whole. To fit, titles are cut down to
/// [`NOTICE_TITLE_MIN`], then the lowest lines move into `+N more`; the best gig stays.
fn notice(gigs: &[Qualified], ru: bool) -> Option<String> {
    let mut best: Vec<&Qualified> = gigs.iter().collect();
    best.sort_by_key(|g| std::cmp::Reverse(g.score));
    let most = best.len().min(NOTICE_GIGS);
    if most == 0 {
        return None;
    }
    let text = |listed: usize, cap: usize| {
        let mut lines: Vec<String> = best[..listed]
            .iter()
            .map(|g| notice_line(g, cap, ru))
            .collect();
        let more = best.len() - listed;
        if more > 0 {
            lines.push(if ru {
                format!("+{more} ещё")
            } else {
                format!("+{more} more")
            });
        }
        lines.join("\n")
    };
    for listed in (1..=most).rev() {
        let floor = if listed == 1 { 0 } else { NOTICE_TITLE_MIN };
        if let Some(fit) = (floor..=NOTICE_TITLE)
            .rev()
            .map(|cap| text(listed, cap))
            .find(|t| t.chars().count() <= NOTIFY_MAX)
        {
            return Some(fit);
        }
    }
    Some(text(1, 0))
}

/// Fetches the asked sources and ingests what they hold; see the module.
///
/// # Errors
/// `invalid` arguments or settings, or a store failure; a source that cannot be reached is a
/// trouble in the answer, not a refusal.
pub fn fetch(
    conn: &mut Connection,
    ctx: &Ctx<'_>,
    args: &FetchArgs,
    connect: &mut Connect<'_>,
) -> Result<Done, Fail> {
    let sources = args
        .sources
        .clone()
        .unwrap_or_else(|| vec!["himalayas".to_owned(), "mail".to_owned()]);
    if sources.is_empty()
        || sources
            .iter()
            .any(|s| s != "himalayas" && !MAIL_SOURCES.contains(&s.as_str()))
    {
        return Err(invalid("sources are himalayas, mail and nibwright"));
    }
    let max_pages = args.max_pages.unwrap_or(DEFAULT_PAGES);
    if !(1..=MAX_PAGES).contains(&max_pages) {
        return Err(invalid(format!("max_pages is 1 to {MAX_PAGES}")));
    }
    let want = |s: &str| sources.iter().any(|x| x == s);
    let mut troubles: Vec<Trouble> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    let mut report = json!({});
    let mut https = match ctx.broker {
        None => {
            troubles.push(Trouble::new("plugin", "no_network", ""));
            None
        }
        Some(path) => match connect(path) {
            Ok(h) => Some(h),
            Err(e) => {
                troubles.push(Trouble::new("plugin", "no_network", e));
                None
            }
        },
    };
    let mut himalayas_cursor: Option<String> = None;
    let mut mail_done: Vec<(&'static str, Mails)> = Vec::new();
    if let Some(https) = https.as_mut() {
        if want("himalayas") {
            let high = state(conn, "himalayas")?.and_then(|c| c.parse::<i64>().ok());
            let places = words::places(conn)?;
            match himalayas(https.as_mut(), high, &places, max_pages) {
                Ok(found) => {
                    report["himalayas"] = json!({
                        "pages": found.pages, "jobs": found.jobs, "kept": found.items.len(),
                    });
                    himalayas_cursor = found.newest.map(|n| n.to_string());
                    items.extend(found.items);
                }
                Err(e) => troubles.push(Trouble::new("himalayas", "unreachable", e)),
            }
        }
        for source in MAIL_SOURCES {
            if !want(source) {
                continue;
            }
            let (platforms, from) = mail_source(conn, source)?;
            if platforms.is_empty() {
                report[source] = json!({"platforms": 0});
                continue;
            }
            let after = state(conn, source)?
                .and_then(|c| c.parse::<i64>().ok())
                .map_or(ctx.now - FIRST_MAIL_SPAN, |c| c - MAIL_OVERLAP);
            match gmail(conn, https.as_mut(), ctx, source, &platforms, &from, after) {
                Ok(mut found) => {
                    report[source] = json!({
                        "listed": found.listed, "read": found.read.len(),
                        "items": found.items.len(),
                    });
                    items.extend(found.items.iter().cloned());
                    troubles.append(&mut found.troubles);
                    mail_done.push((source, found));
                }
                Err(t) => troubles.push(t),
            }
        }
        if nibwright::resolve(conn, https.as_mut(), ctx.now, &mut items)? {
            troubles.push(Trouble::new("nibwright", "nibwright_session", ""));
        }
    }
    ingest::check_items(&items)?;
    let mut added = 0;
    let mut duplicates = 0;
    let mut skipped = 0;
    let mut need_draft: Vec<Value> = Vec::new();
    let mut qualified: Vec<Qualified> = Vec::new();
    // A run that reached an hourly source records the day's feed even when it found nothing
    // new; the minute poll of `nibwright` alone writes no `ingest_run` row for nothing.
    let reached = report.get("himalayas").is_some() || mail_done.iter().any(|m| m.0 == "mail");
    let chunks: Vec<&[Item]> = if items.is_empty() && reached {
        vec![&[]]
    } else {
        items.chunks(MAX_ITEMS).collect()
    };
    for chunk in chunks {
        let (out, worthy) = ingest::ingest_items(conn, ctx, chunk, None)?;
        qualified.extend(worthy);
        added += out["added"].as_i64().unwrap_or_default();
        duplicates += out["duplicates"].as_i64().unwrap_or_default();
        skipped += out["skipped"].as_array().map_or(0, Vec::len);
        need_draft.extend(out["need_draft"].as_array().cloned().unwrap_or_default());
    }
    let trouble_of = |source: &str| troubles.iter().find(|t| t.source == source);
    if want("himalayas") && ctx.broker.is_some() {
        let kept = report["himalayas"]["kept"].as_i64().unwrap_or_default();
        record(
            conn,
            ctx,
            "himalayas",
            himalayas_cursor.as_deref(),
            trouble_of("himalayas").or_else(|| trouble_of("plugin")),
            kept,
        )?;
    }
    for source in MAIL_SOURCES {
        if !want(source) || report[source]["platforms"] == json!(0) {
            continue;
        }
        let found = mail_done.iter().find(|m| m.0 == source).map(|m| &m.1);
        for (id, n) in found.iter().flat_map(|f| &f.read) {
            conn.execute(
                "INSERT INTO mail_seen (id, at, items) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO NOTHING",
                params![id, ctx.now, i64::try_from(*n).unwrap_or(i64::MAX)],
            )?;
        }
        let cursor = found.and_then(|f| f.newest).map(|n| n.to_string());
        record(
            conn,
            ctx,
            source,
            cursor.as_deref(),
            trouble_of(source).or_else(|| trouble_of("plugin")),
            i64::try_from(found.map_or(0, |f| f.items.len())).unwrap_or(0),
        )?;
    }
    let more: usize = mail_done.iter().map(|m| m.1.more).sum();
    let unlinked: usize = mail_done.iter().map(|m| m.1.unlinked).sum();
    let mut events = Vec::new();
    if (ctx.by_host || ctx.by_owner)
        && let Some(text) = notice(&qualified, ctx.ru)
    {
        events.push(EventOut::notify(&text));
    }
    let troubles: Vec<Value> = troubles.iter().map(|t| t.json(ctx)).collect();
    report["added"] = json!(added);
    report["duplicates"] = json!(duplicates);
    report["skipped"] = json!(skipped);
    report["more"] = json!(more);
    report["unlinked"] = json!(unlinked);
    report["need_draft"] = Value::Array(need_draft);
    report["troubles"] = Value::Array(troubles);
    Ok(Done {
        result: report,
        events,
    })
}

/// Where each fetch source stands, for `side_hustle_day` and the agent.
///
/// # Errors
/// A store failure.
pub fn status(conn: &Connection) -> Result<Value, Fail> {
    let mut stmt = conn.prepare(
        "SELECT source, tried_at, ok_at, trouble, added FROM fetch_state ORDER BY source",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "source": r.get::<_, String>(0)?,
            "tried_at": r.get::<_, Option<i64>>(1)?,
            "ok_at": r.get::<_, Option<i64>>(2)?,
            "trouble": r.get::<_, String>(3)?,
            "added": r.get::<_, i64>(4)?,
        }))
    })?;
    Ok(Value::Array(rows.collect::<Result<_, _>>()?))
}
