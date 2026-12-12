//! The store `store.sqlite`: opened in the directory the host names, migrated forward from the
//! package's `schema/NNNN-<slug>.sql`, seeded once from `seed/platforms.json` and
//! `seed/keywords.json`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use serde::Deserialize;

/// The store's file name in the plugin's state directory.
pub const FILE: &str = "store.sqlite";

fn sql(e: &rusqlite::Error) -> String {
    format!("store: {e}")
}

/// Opens (creating) the store in `dir`.
///
/// # Errors
/// The file cannot be opened.
pub fn open(dir: &Path) -> Result<Connection, String> {
    let conn = Connection::open(dir.join(FILE)).map_err(|e| sql(&e))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| sql(&e))?;
    conn.execute_batch(
        "PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;",
    )
    .map_err(|e| sql(&e))?;
    Ok(conn)
}

/// The migrations of `package` as `(number, path)`, by number.
///
/// # Errors
/// The directory cannot be read, or a file name is not `NNNN-<slug>.sql` or repeats a number.
pub fn migrations(package: &Path) -> Result<Vec<(i64, PathBuf)>, String> {
    let dir = package.join("schema");
    let entries = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".sql") else {
            continue;
        };
        let number = stem
            .get(..4)
            .filter(|n| {
                n.bytes().all(|b| b.is_ascii_digit()) && stem.as_bytes().get(4) == Some(&b'-')
            })
            .and_then(|n| n.parse::<i64>().ok())
            .ok_or_else(|| format!("{name}: a migration is named NNNN-<slug>.sql"))?;
        out.push((number, path));
    }
    out.sort();
    if let Some(pair) = out.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!("two migrations numbered {}", pair[0].0));
    }
    Ok(out)
}

/// The store's schema version.
///
/// # Errors
/// A database error.
pub fn version(conn: &Connection) -> Result<i64, String> {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| sql(&e))
}

/// Applies every migration of `package` above the store's version, each in its own
/// transaction; answers the versions before and after.
///
/// # Errors
/// A migration failed; the store keeps the versions applied before it.
pub fn migrate(conn: &mut Connection, package: &Path) -> Result<(i64, i64), String> {
    let before = version(conn)?;
    let mut now = before;
    for (number, path) in migrations(package)? {
        if number <= now {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let tx = conn.transaction().map_err(|e| sql(&e))?;
        tx.execute_batch(&text)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        tx.execute_batch(&format!("PRAGMA user_version = {number}"))
            .map_err(|e| sql(&e))?;
        tx.commit().map_err(|e| sql(&e))?;
        now = number;
    }
    Ok((before, now))
}

/// One platform of the seed table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeedPlatform {
    key: String,
    title: String,
    mode: String,
    max_mode: String,
    channel: String,
    sources: Vec<String>,
    tos_url: String,
    tos_clause: String,
    #[serde(default)]
    mail_from: String,
}

const MODES: [&str; 3] = ["notify_only", "draft_and_link", "auto_send"];

/// The strength of `mode`: `notify_only` < `draft_and_link` < `auto_send`.
///
/// # Errors
/// An unknown mode.
pub fn rank(mode: &str) -> Result<usize, String> {
    MODES
        .iter()
        .position(|m| *m == mode)
        .ok_or_else(|| format!("unknown mode {mode:?}"))
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Loads the seed platforms and keywords of `package`, skipping a key the store has; answers
/// how many platforms and keywords were added. `_now` is kept for the seed's audit later.
///
/// # Errors
/// A seed file is unreadable or malformed, a mode is above its platform's `max_mode`, or the
/// database failed.
pub fn seed(conn: &mut Connection, package: &Path, _now: i64) -> Result<(usize, usize), String> {
    let platforms: Vec<SeedPlatform> =
        read_json(&package.join("seed").join("platforms.json"))?.unwrap_or_default();
    let keywords: BTreeMap<String, i64> =
        read_json(&package.join("seed").join("keywords.json"))?.unwrap_or_default();
    let tx = conn.transaction().map_err(|e| sql(&e))?;
    let mut added_platforms = 0;
    for p in &platforms {
        if rank(&p.mode)? > rank(&p.max_mode)? {
            return Err(format!(
                "seed platform {}: mode {} is above what its terms allow ({})",
                p.key, p.mode, p.max_mode
            ));
        }
        let sources = serde_json::to_string(&p.sources).map_err(|e| e.to_string())?;
        added_platforms += tx
            .execute(
                "INSERT INTO platform (key, title, mode, max_mode, channel, sources, tos_url,
                     tos_clause, enabled, origin, mail_from)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 'seed', ?9)
                 ON CONFLICT(key) DO NOTHING",
                params![
                    p.key,
                    p.title,
                    p.mode,
                    p.max_mode,
                    p.channel,
                    sources,
                    p.tos_url,
                    p.tos_clause,
                    p.mail_from
                ],
            )
            .map_err(|e| sql(&e))?;
    }
    let mut added_keywords = 0;
    for (word, weight) in &keywords {
        added_keywords += tx
            .execute(
                "INSERT INTO keyword (word, weight) VALUES (?1, ?2) ON CONFLICT(word) DO NOTHING",
                params![word.trim().to_lowercase(), weight],
            )
            .map_err(|e| sql(&e))?;
    }
    tx.commit().map_err(|e| sql(&e))?;
    Ok((added_platforms, added_keywords))
}
