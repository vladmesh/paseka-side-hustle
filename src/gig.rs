//! A gig's state changes and its open question («Ждёт вас»), shared by every tool that moves a gig.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};

use crate::tools::{Ctx, Fail, internal, not_found};

/// The states a gig leaves no more.
pub const CLOSED: [&str; 4] = ["sent", "applied_by_owner", "skipped", "failed"];

/// The fields of a gig the tools read.
#[derive(Debug, Clone)]
pub struct Gig {
    /// Its id.
    pub id: i64,
    /// Its platform's key.
    pub platform: String,
    /// The title as the digest gave it.
    pub title: String,
    /// The link to apply through.
    pub url: String,
    /// Its state.
    pub state: String,
    /// Why it is in its state.
    pub state_reason: String,
}

/// The gig `id`.
///
/// # Errors
/// `not_found` for an unknown id, or a store failure.
pub fn load(conn: &Connection, id: i64) -> Result<Gig, Fail> {
    conn.query_row(
        "SELECT id, platform, title, url, state, state_reason FROM gig WHERE id = ?1",
        params![id],
        |r| {
            Ok(Gig {
                id: r.get(0)?,
                platform: r.get(1)?,
                title: r.get(2)?,
                url: r.get(3)?,
                state: r.get(4)?,
                state_reason: r.get(5)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| not_found(format!("no gig {id}")))
}

/// Moves `gig` from `from` to `to` with `why`, and writes its `gig_event` row at the request's
/// time and logical day.
///
/// # Errors
/// `internal` when the gig is not in `from`, or a store failure.
pub fn move_to(
    conn: &Connection,
    ctx: &Ctx<'_>,
    gig: i64,
    from: &str,
    to: &str,
    why: &str,
) -> Result<(), Fail> {
    let changed = conn.execute(
        "UPDATE gig SET state = ?3, state_reason = ?4 WHERE id = ?1 AND state = ?2",
        params![gig, from, to, why],
    )?;
    if changed != 1 {
        return Err(internal(format!("gig {gig} is not {from}")));
    }
    conn.execute(
        "INSERT INTO gig_event (gig_id, at, day, from_state, to_state, why)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![gig, ctx.now, ctx.day, from, to, why],
    )?;
    Ok(())
}

/// What a question asks: confirm a send, or apply by hand through the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// «Send» or «Skip».
    ConfirmSend,
    /// «Applied» or «Skip».
    ApplyByHand,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::ConfirmSend => "confirm_send",
            Self::ApplyByHand => "apply_by_hand",
        }
    }

    /// The options in English and in Russian; the first is the kind's own answer, the second skips.
    fn options(self) -> [[&'static str; 2]; 2] {
        match self {
            Self::ConfirmSend => [["Send", "Skip"], ["Отправить", "Пропустить"]],
            Self::ApplyByHand => [["Applied", "Skip"], ["Откликнулся", "Пропустить"]],
        }
    }

    fn question(self, ctx: &Ctx<'_>, title: &str, url: &str) -> String {
        match (self, ctx.ru) {
            (Self::ConfirmSend, false) => format!("Send the reply: {title} {url}?"),
            (Self::ConfirmSend, true) => format!("Отправить отклик: {title} {url}?"),
            (Self::ApplyByHand, false) => format!("Apply by hand: {title} {url}"),
            (Self::ApplyByHand, true) => format!("Откликнитесь сами: {title} {url}"),
        }
    }
}

impl FromSql for Kind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "confirm_send" => Ok(Self::ConfirmSend),
            "apply_by_hand" => Ok(Self::ApplyByHand),
            other => Err(FromSqlError::Other(
                format!("question kind {other:?}").into(),
            )),
        }
    }
}

/// What an answer chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The kind's own answer: «Send» or «Applied».
    Yes,
    /// «Skip».
    Skip,
}

/// An open or answered question with its gig.
#[derive(Debug, Clone)]
pub struct Question {
    /// Its id.
    pub id: i64,
    /// What it asks.
    pub kind: Kind,
    /// Its gig.
    pub gig: Gig,
    /// When it was asked, Unix seconds.
    pub created_at: i64,
    /// Whether it is answered or closed.
    pub answered: bool,
}

impl Question {
    /// The host's `open[]` entry in the asked language.
    pub fn entry(&self, ctx: &Ctx<'_>) -> Value {
        json!({
            "id": self.id.to_string(),
            "question": self.kind.question(ctx, &self.gig.title, &self.gig.url),
            "options": self.kind.options()[usize::from(ctx.ru)],
            "created_at": self.created_at,
        })
    }

    /// The choice `option` makes, in either language; `None` when the question does not offer it.
    pub fn choice(&self, option: &str) -> Option<Choice> {
        self.kind
            .options()
            .iter()
            .find_map(|lang| lang.iter().position(|o| *o == option))
            .map(|i| if i == 0 { Choice::Yes } else { Choice::Skip })
    }
}

/// Opens a question of `kind` on `gig`; answers its `{id, question, options}`.
///
/// # Errors
/// A store failure.
pub fn ask(conn: &Connection, ctx: &Ctx<'_>, gig: &Gig, kind: Kind) -> Result<Value, Fail> {
    conn.execute(
        "INSERT INTO waiting (gig_id, kind, created_at) VALUES (?1, ?2, ?3)",
        params![gig.id, kind.as_str(), ctx.now],
    )?;
    Ok(json!({
        "id": conn.last_insert_rowid().to_string(),
        "question": kind.question(ctx, &gig.title, &gig.url),
        "options": kind.options()[usize::from(ctx.ru)],
    }))
}

/// Closes the open questions of `gig` with `answer`.
///
/// # Errors
/// A store failure.
pub fn close_questions(conn: &Connection, gig: i64, answer: &str, now: i64) -> Result<(), Fail> {
    conn.execute(
        "UPDATE waiting SET answered_at = ?2, answer = ?3 WHERE gig_id = ?1 AND answered_at IS NULL",
        params![gig, now, answer],
    )?;
    Ok(())
}

const QUESTION: &str = "SELECT w.id, w.kind, w.created_at, w.answered_at IS NOT NULL, g.id,
        g.platform, g.title, g.url, g.state, g.state_reason
   FROM waiting w JOIN gig g ON g.id = w.gig_id";

fn question_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Question> {
    Ok(Question {
        id: r.get(0)?,
        kind: r.get(1)?,
        created_at: r.get(2)?,
        answered: r.get(3)?,
        gig: Gig {
            id: r.get(4)?,
            platform: r.get(5)?,
            title: r.get(6)?,
            url: r.get(7)?,
            state: r.get(8)?,
            state_reason: r.get(9)?,
        },
    })
}

/// The question `id`.
///
/// # Errors
/// `not_found` for an unknown id, or a store failure.
pub fn question(conn: &Connection, id: i64) -> Result<Question, Fail> {
    conn.query_row(
        &format!("{QUESTION} WHERE w.id = ?1"),
        params![id],
        question_row,
    )
    .optional()?
    .ok_or_else(|| not_found(format!("no question {id}")))
}

/// The open questions, oldest first.
///
/// # Errors
/// A store failure.
pub fn open_questions(conn: &Connection) -> Result<Vec<Question>, Fail> {
    let mut stmt = conn.prepare(&format!(
        "{QUESTION} WHERE w.answered_at IS NULL ORDER BY w.created_at, w.id"
    ))?;
    let rows = stmt.query_map([], question_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}
