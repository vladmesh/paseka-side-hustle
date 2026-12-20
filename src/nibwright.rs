//! The owner's Nibwright session and the Upwork job links it reads: `side_hustle_nibwright_session`
//! keeps one session token in the store, and the fetch opens the Nibwright match page of each new
//! Nibwright gig with it to link the gig to its job on upwork.com. Upwork itself is never read.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ingest::Item;
use crate::mail::NIBWRIGHT_MATCH;
use crate::net::{Https, Reply};
use crate::tools::{Fail, invalid};

/// Nibwright's app host.
pub const HOST: &str = "app.nibwright.com";
/// The cookie of an Auth.js session on Nibwright.
pub const COOKIE: &str = "__Secure-authjs.session-token";
/// The match pages one run opens at most.
pub const MAX_LOOKUPS: usize = 12;
/// The path of a match page, before its id.
const MATCH_PATH: &str = "/dashboard/matches/";
/// An Upwork job link, before its slug and key.
const UPWORK_JOBS: &str = "https://www.upwork.com/jobs/";
/// The longest token the seeding tool takes, bytes.
const MAX_TOKEN: usize = 16 * 1024;

/// The stored session token; its `Debug` never shows the value.
pub struct Session(String);

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Session(<redacted>)")
    }
}

/// The arguments of `side_hustle_nibwright_session`; no `Debug`, it holds the token.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionArgs {
    token: String,
}

/// The stored session, none when the owner has not seeded one or it was cleared.
///
/// # Errors
/// A store failure.
pub fn load(conn: &Connection) -> Result<Option<Session>, Fail> {
    Ok(conn
        .query_row(
            "SELECT token FROM nibwright_session WHERE id = 1",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(Session))
}

/// Stores `token` in place of the session, or clears the session when `token` is empty.
fn keep(conn: &Connection, token: &str, now: i64) -> Result<(), Fail> {
    if token.is_empty() {
        conn.execute("DELETE FROM nibwright_session", [])?;
    } else {
        conn.execute(
            "INSERT INTO nibwright_session (id, token, saved_at) VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET token = ?1, saved_at = ?2",
            params![token, now],
        )?;
    }
    Ok(())
}

/// Whether `token` is a cookie value (RFC 6265 `cookie-octet`s).
fn cookie_value(token: &str) -> bool {
    token
        .bytes()
        .all(|b| (0x21..=0x7e).contains(&b) && !matches!(b, b'"' | b',' | b';' | b'\\'))
}

/// `side_hustle_nibwright_session`: a token replaces the stored session, `""` clears it. The
/// answer says only whether a session is stored.
///
/// # Errors
/// `invalid` for a token that is not a cookie value, or a store failure.
pub fn session(conn: &Connection, now: i64, args: &SessionArgs) -> Result<Value, Fail> {
    if args.token.len() > MAX_TOKEN || !cookie_value(&args.token) {
        return Err(invalid(format!(
            "token is the value of the {COOKIE} cookie, up to {MAX_TOKEN} bytes"
        )));
    }
    keep(conn, &args.token, now)?;
    Ok(json!({"saved": load(conn)?.is_some()}))
}

/// The short Upwork link `https://www.upwork.com/jobs/~<key>` of the first job link in `page`
/// whose key matches `~0[0-9A-Za-z]{10,32}`.
fn upwork_link(page: &str) -> Option<String> {
    page.match_indices(UPWORK_JOBS).find_map(|(at, _)| {
        let rest = &page[at + UPWORK_JOBS.len()..];
        let segment = rest
            .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '~' | '.')))
            .next()
            .unwrap_or_default();
        let key = &segment[segment.rfind('~')? + 1..];
        (key.starts_with('0')
            && (11..=33).contains(&key.len())
            && key.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| format!("{UPWORK_JOBS}~{key}"))
    })
}

/// Whether `reply` sends the browser to Nibwright's login: the session is gone.
fn signed_out(reply: &Reply) -> bool {
    match reply.status {
        401 | 403 => true,
        307 => reply.header("location").is_some_and(|location| {
            location
                .strip_prefix(&format!("https://{HOST}"))
                .unwrap_or(location)
                .starts_with("/login")
        }),
        _ => false,
    }
}

/// Links each new Nibwright item of `items` (its match id not a gig yet) to its Upwork job, by
/// the match page opened with the stored session, at most [`MAX_LOOKUPS`] pages. Every rotated
/// session cookie is stored; a miss keeps the match link. Answers whether Nibwright signed the
/// session out, which clears it and ends the lookups.
///
/// # Errors
/// A store failure.
pub fn resolve(
    conn: &Connection,
    https: &mut dyn Https,
    now: i64,
    items: &mut [Item],
) -> Result<bool, Fail> {
    let Some(Session(mut token)) = load(conn)? else {
        return Ok(false);
    };
    let mut found: BTreeMap<String, Option<String>> = BTreeMap::new();
    for item in items.iter_mut() {
        if item.url.strip_prefix(NIBWRIGHT_MATCH) != Some(item.id.as_str()) {
            continue;
        }
        if !found.contains_key(&item.id) {
            let known = conn
                .query_row(
                    "SELECT 1 FROM gig WHERE platform = 'upwork' AND external_id = ?1",
                    params![item.id],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if known || found.len() >= MAX_LOOKUPS || token.is_empty() {
                continue;
            }
            let cookie = format!("{COOKIE}={token}");
            let path = format!("{MATCH_PATH}{}", item.id);
            let link = match https.request(
                "GET",
                HOST,
                &path,
                &[("Cookie", cookie.as_str()), ("Accept", "text/html")],
            ) {
                Err(_) => None,
                Ok(reply) => {
                    if let Some(rotated) = reply.set_cookie(COOKIE) {
                        rotated.clone_into(&mut token);
                        keep(conn, &token, now)?;
                    }
                    if signed_out(&reply) {
                        keep(conn, "", now)?;
                        return Ok(true);
                    }
                    (reply.status == 200)
                        .then(|| upwork_link(&String::from_utf8_lossy(&reply.body)))
                        .flatten()
                }
            };
            found.insert(item.id.clone(), link);
        }
        if let Some(Some(link)) = found.get(&item.id) {
            item.extra
                .insert("nibwright".to_owned(), json!(item.url.clone()));
            item.url.clone_from(link);
        }
    }
    Ok(false)
}
