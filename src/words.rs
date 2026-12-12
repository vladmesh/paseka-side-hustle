//! `side_hustle_words`: the owner's word lists the program applies by itself. Keywords score a
//! gig (a hit adds its weight); banned words refuse a draft that holds one (the owner's rule on
//! what a reply never says); places keep a Himalayas job restricted to one of them. C12 has no
//! free-text list setting, so they live in the store and change through this tool.

use rusqlite::{Connection, Transaction, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::ingest::{has_word, normalize};
use crate::tools::{Fail, invalid};

/// The longest word or phrase, in characters.
const MAX_WORD: usize = 60;
/// The most changes one call takes.
const MAX_CHANGES: usize = 100;

/// The arguments of `side_hustle_words`: none lists the three lists.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordsArgs {
    /// Keyword to its weight (an integer from -10 to 10), or null to drop it.
    #[serde(default)]
    keywords: Map<String, Value>,
    #[serde(default)]
    ban: Vec<String>,
    #[serde(default)]
    unban: Vec<String>,
    #[serde(default)]
    places: Vec<String>,
    #[serde(default)]
    unplace: Vec<String>,
}

fn word(text: &str) -> Result<String, Fail> {
    let word = normalize(text);
    if word.is_empty() || word.chars().count() > MAX_WORD {
        return Err(invalid(format!(
            "{text:?}: a word or phrase of 1 to {MAX_WORD} characters"
        )));
    }
    Ok(word)
}

fn list(tx: &Transaction<'_>, sql: &str) -> Result<Vec<String>, Fail> {
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Applies the asked changes in one transaction and answers the three lists.
///
/// # Errors
/// `invalid` for more than 100 changes, an empty or long word, or a weight that is not an
/// integer from -10 to 10; a store failure.
pub fn words(conn: &mut Connection, args: &WordsArgs) -> Result<Value, Fail> {
    let changes = args.keywords.len()
        + args.ban.len()
        + args.unban.len()
        + args.places.len()
        + args.unplace.len();
    if changes > MAX_CHANGES {
        return Err(invalid(format!(
            "{changes} changes: a call takes at most {MAX_CHANGES}"
        )));
    }
    let tx = conn.transaction()?;
    for (text, weight) in &args.keywords {
        let w = word(text)?;
        match weight {
            Value::Null => {
                tx.execute("DELETE FROM keyword WHERE word = ?1", params![w])?;
            }
            other => {
                let weight = other
                    .as_i64()
                    .filter(|n| (-10..=10).contains(n))
                    .ok_or_else(|| {
                        invalid(format!(
                            "keyword {text:?}: a weight from -10 to 10, or null"
                        ))
                    })?;
                tx.execute(
                    "INSERT INTO keyword (word, weight) VALUES (?1, ?2)
                     ON CONFLICT(word) DO UPDATE SET weight = ?2",
                    params![w, weight],
                )?;
            }
        }
    }
    for text in &args.ban {
        tx.execute(
            "INSERT INTO banned (word) VALUES (?1) ON CONFLICT(word) DO NOTHING",
            params![word(text)?],
        )?;
    }
    for text in &args.unban {
        tx.execute("DELETE FROM banned WHERE word = ?1", params![word(text)?])?;
    }
    for text in &args.places {
        tx.execute(
            "INSERT INTO place (name) VALUES (?1) ON CONFLICT(name) DO NOTHING",
            params![word(text)?],
        )?;
    }
    for text in &args.unplace {
        tx.execute("DELETE FROM place WHERE name = ?1", params![word(text)?])?;
    }
    let keywords: Vec<Value> = {
        let mut stmt = tx.prepare("SELECT word, weight FROM keyword ORDER BY weight DESC, word")?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({"word": r.get::<_, String>(0)?, "weight": r.get::<_, i64>(1)?}))
        })?;
        rows.collect::<Result<_, _>>()?
    };
    let banned = list(&tx, "SELECT word FROM banned ORDER BY word")?;
    let places = list(&tx, "SELECT name FROM place ORDER BY name")?;
    tx.commit()?;
    Ok(json!({"keywords": keywords, "banned": banned, "places": places}))
}

/// The banned words and phrases `text` holds, as whole words in any case.
///
/// # Errors
/// A store failure.
pub fn banned_in(conn: &Connection, text: &str) -> Result<Vec<String>, Fail> {
    let hay = normalize(text);
    let mut stmt = conn.prepare("SELECT word FROM banned ORDER BY word")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut hits = Vec::new();
    for row in rows {
        let word = row?;
        if has_word(&hay, &normalize(&word)) {
            hits.push(word);
        }
    }
    Ok(hits)
}

/// The places a Himalayas job may be restricted to and still be kept.
///
/// # Errors
/// A store failure.
pub fn places(conn: &Connection) -> Result<Vec<String>, Fail> {
    let mut stmt = conn.prepare("SELECT name FROM place ORDER BY name")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}
