//! The feed after scoring: `side_hustle_draft`, `side_hustle_waiting`, `side_hustle_mark` and
//! `side_hustle_outbox`. Each call is one transaction; every state change goes through
//! [`gig::move_to`].

use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::gig::{self, CLOSED, Choice, Gig, Kind, move_to};
use crate::tools::{Ctx, Done, Fail, conflict, internal, invalid};

/// The longest draft text, in characters (`schema/tools.json`).
const MAX_DRAFT_CHARS: usize = 8000;

/// The states in which a gig takes a new draft version without moving.
const DRAFTED: [&str; 4] = ["drafted", "confirm_send", "waiting_owner", "outbox"];

/// The arguments of `side_hustle_draft`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftArgs {
    gig_id: i64,
    text: String,
    #[serde(default)]
    author: Option<Author>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Author {
    Agent,
    Owner,
}

impl Author {
    fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Owner => "owner",
        }
    }
}

struct Platform {
    mode: String,
    channel: String,
}

fn platform(conn: &Connection, key: &str) -> Result<Platform, Fail> {
    Ok(conn.query_row(
        "SELECT mode, channel FROM platform WHERE key = ?1",
        params![key],
        |r| {
            Ok(Platform {
                mode: r.get(0)?,
                channel: r.get(1)?,
            })
        },
    )?)
}

fn refuse_closed(gig: &Gig) -> Result<(), Fail> {
    if CLOSED.contains(&gig.state.as_str()) {
        return Err(conflict(format!("gig {} is closed: {}", gig.id, gig.state)));
    }
    Ok(())
}

/// Where a freshly drafted gig goes, and the question it asks there.
fn next(ctx: &Ctx<'_>, platform: &Platform) -> Result<(&'static str, Option<Kind>), Fail> {
    if platform.mode != "auto_send" || platform.channel == "none" {
        return Ok(("waiting_owner", Some(Kind::ApplyByHand)));
    }
    match ctx.setting("send_policy")? {
        "confirm_each" => Ok(("confirm_send", Some(Kind::ConfirmSend))),
        "immediate" => Ok(("outbox", None)),
        other => Err(invalid(format!(
            "setting send_policy = {other:?} is not confirm_each or immediate"
        ))),
    }
}

/// Stores a draft version of a gig; a `scored` gig moves on by its platform's mode and
/// `send_policy`, a gig already drafted, skipped, failed or applied by the owner only gains the
/// version (so a draft that breaks the owner's rules can be rewritten). A text that holds a
/// banned word (`side_hustle_words`) is refused, from the assistant and the owner alike.
///
/// # Errors
/// `not_found` for an unknown gig, `conflict` for a sent or unscored one, `invalid` for an empty
/// or too long text, a text with a banned word or a `notify_only` platform.
pub fn draft(conn: &mut Connection, ctx: &Ctx<'_>, args: &DraftArgs) -> Result<Value, Fail> {
    if args.text.trim().is_empty() {
        return Err(invalid("a draft text is not empty"));
    }
    let chars = args.text.chars().count();
    if chars > MAX_DRAFT_CHARS {
        return Err(invalid(format!(
            "a draft text of {chars} characters: at most {MAX_DRAFT_CHARS}"
        )));
    }
    let author = args.author.unwrap_or(if ctx.by_owner {
        Author::Owner
    } else {
        Author::Agent
    });
    let tx = conn.transaction()?;
    let mut gig = gig::load(&tx, args.gig_id)?;
    if gig.state == "sent" {
        return Err(conflict(format!(
            "gig {} is sent: its reply is history",
            gig.id
        )));
    }
    let hits = crate::words::banned_in(&tx, &args.text)?;
    if !hits.is_empty() {
        return Err(invalid(format!(
            "the draft holds banned words: {}; write it again from the owner's approved pitch",
            hits.join(", ")
        )));
    }
    let platform = platform(&tx, &gig.platform)?;
    if platform.mode == "notify_only" {
        return Err(invalid(format!(
            "platform {} is notify_only: its gigs keep no draft",
            gig.platform
        )));
    }
    if gig.state != "scored"
        && !DRAFTED.contains(&gig.state.as_str())
        && !CLOSED.contains(&gig.state.as_str())
    {
        return Err(conflict(format!(
            "gig {} is {}, not scored",
            gig.id, gig.state
        )));
    }
    let version: i64 = tx.query_row(
        "SELECT coalesce(max(version), 0) + 1 FROM draft WHERE gig_id = ?1",
        params![gig.id],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO draft (gig_id, version, text, author, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![gig.id, version, args.text, author.as_str(), ctx.now],
    )?;
    let mut asked = None;
    if gig.state == "scored" {
        let why = format!("draft v{version} by {}", author.as_str());
        move_to(&tx, ctx, gig.id, "scored", "drafted", &why)?;
        let (to, question) = next(ctx, &platform)?;
        let why = match (to, platform.mode.as_str()) {
            ("waiting_owner", "auto_send") => "no send channel: apply by hand".to_owned(),
            ("waiting_owner", mode) => format!("{mode}: apply by hand"),
            _ => format!("send_policy {}", ctx.setting("send_policy")?),
        };
        move_to(&tx, ctx, gig.id, "drafted", to, &why)?;
        to.clone_into(&mut gig.state);
        if let Some(kind) = question {
            asked = Some(gig::ask(&tx, ctx, &gig, kind)?);
        }
    }
    tx.commit()?;
    let mut out = json!({
        "gig": {
            "id": gig.id, "platform": gig.platform, "title": gig.title, "url": gig.url,
            "state": gig.state, "draft_version": version,
        },
    });
    if let Some(asked) = asked {
        out["asked"] = asked;
    }
    Ok(out)
}

/// The arguments of `side_hustle_waiting`: none lists the open questions.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitingArgs {
    #[serde(default)]
    answer: Option<Answer>,
}

/// The owner's answer to one question.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    id: Value,
    option: String,
}

/// The open questions, oldest first; with an answer, applies it first (the first answer counts).
///
/// # Errors
/// `not_found` for an unknown question, `conflict` for an answered one, `invalid` for an
/// option the question does not offer.
pub fn waiting(conn: &mut Connection, ctx: &Ctx<'_>, args: &WaitingArgs) -> Result<Value, Fail> {
    let tx = conn.transaction()?;
    let mut out = json!({});
    if let Some(answer) = &args.answer {
        let id = match &answer.id {
            Value::String(text) => text.trim().parse::<i64>().ok(),
            Value::Number(n) => n.as_i64(),
            _ => None,
        }
        .ok_or_else(|| invalid("answer.id is a question id"))?;
        let question = gig::question(&tx, id)?;
        if question.answered {
            return Err(conflict(format!("question {id} is already answered")));
        }
        let choice = question.choice(&answer.option).ok_or_else(|| {
            invalid(format!(
                "{:?} is not an option of question {id}",
                answer.option
            ))
        })?;
        let gig = &question.gig;
        let (to, why) = match (question.kind, choice) {
            (Kind::ConfirmSend, Choice::Yes) => ("outbox", "the owner confirmed the send"),
            (Kind::ApplyByHand, Choice::Yes) => ("applied_by_owner", "the owner applied by hand"),
            (_, Choice::Skip) => ("skipped", "the owner skipped it"),
        };
        if question.kind == Kind::ConfirmSend
            && choice == Choice::Yes
            && gig.state != "confirm_send"
        {
            return Err(conflict(format!(
                "gig {} is {}, not confirm_send",
                gig.id, gig.state
            )));
        }
        move_to(&tx, ctx, gig.id, &gig.state, to, why)?;
        gig::close_questions(&tx, gig.id, &answer.option, ctx.now)?;
        out["answered"] = json!({
            "id": id.to_string(),
            "answer": answer.option,
            "gig": {"id": gig.id, "state": to},
        });
    }
    let open: Vec<Value> = gig::open_questions(&tx)?
        .iter()
        .map(|q| q.entry(ctx))
        .collect();
    out["open"] = Value::Array(open);
    tx.commit()?;
    Ok(out)
}

/// The arguments of `side_hustle_mark`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkArgs {
    gig_id: i64,
    outcome: Outcome,
    #[serde(default)]
    r#ref: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Sent,
    Failed,
    AppliedByOwner,
    Skipped,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::Failed => "failed",
            Self::AppliedByOwner => "applied_by_owner",
            Self::Skipped => "skipped",
        }
    }
}

fn required<'a>(value: Option<&'a String>, field: &str, outcome: Outcome) -> Result<&'a str, Fail> {
    value
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid(format!("{} needs a {field}", outcome.as_str())))
}

/// Records what happened to a gig and closes its open question: `sent` from the outbox keeps the
/// channel's reference and the day, `failed` returns an outbox gig to the owner with the link
/// question, `applied_by_owner` and `skipped` close any open gig. It emits no event: C12 1.0.0
/// has no plugin events but `notify` and `data.<type>`.
///
/// # Errors
/// `invalid` without a required `ref` or `reason`, `not_found` for an unknown gig, `conflict`
/// for a closed gig or a `sent`/`failed` gig outside the outbox.
pub fn mark(conn: &mut Connection, ctx: &Ctx<'_>, args: &MarkArgs) -> Result<Done, Fail> {
    let outcome = args.outcome;
    let (to, why) = match outcome {
        Outcome::Sent => (
            "sent",
            format!(
                "sent, ref {}",
                required(args.r#ref.as_ref(), "ref", outcome)?
            ),
        ),
        Outcome::Failed => (
            "waiting_owner",
            required(args.reason.as_ref(), "reason", outcome)?.to_owned(),
        ),
        Outcome::Skipped => (
            "skipped",
            required(args.reason.as_ref(), "reason", outcome)?.to_owned(),
        ),
        Outcome::AppliedByOwner => (
            "applied_by_owner",
            required(args.reason.as_ref(), "reason", outcome)
                .map_or_else(|_| "the owner applied by hand".to_owned(), str::to_owned),
        ),
    };
    let tx = conn.transaction()?;
    let mut gig = gig::load(&tx, args.gig_id)?;
    refuse_closed(&gig)?;
    if matches!(outcome, Outcome::Sent | Outcome::Failed) && gig.state != "outbox" {
        return Err(conflict(format!(
            "gig {} is {}: only an outbox gig is {}",
            gig.id,
            gig.state,
            outcome.as_str()
        )));
    }
    gig::close_questions(&tx, gig.id, outcome.as_str(), ctx.now)?;
    move_to(&tx, ctx, gig.id, &gig.state, to, &why)?;
    if outcome == Outcome::Sent {
        tx.execute(
            "UPDATE gig SET sent_ref = ?2, sent_day = ?3 WHERE id = ?1",
            params![
                gig.id,
                required(args.r#ref.as_ref(), "ref", outcome)?,
                ctx.day
            ],
        )?;
    }
    to.clone_into(&mut gig.state);
    gig.state_reason = why;
    let mut result = json!({
        "gig": {"id": gig.id, "state": gig.state, "state_reason": gig.state_reason},
    });
    if outcome == Outcome::Failed {
        result["asked"] = gig::ask(&tx, ctx, &gig, Kind::ApplyByHand)?;
    }
    tx.commit()?;
    Ok(Done::only(result))
}

/// The arguments of `side_hustle_outbox`: none.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutboxArgs {}

/// The outbox gigs, oldest in the outbox first, at most `cap_left` of them: `daily_send_cap`
/// minus the gigs sent on the request's day.
///
/// # Errors
/// `invalid` for a malformed `daily_send_cap`, or a store failure.
pub fn outbox(conn: &mut Connection, ctx: &Ctx<'_>, _args: &OutboxArgs) -> Result<Value, Fail> {
    let cap = ctx.int("daily_send_cap")?;
    let sent: i64 = conn.query_row(
        "SELECT count(*) FROM gig WHERE sent_day = ?1",
        params![ctx.day],
        |r| r.get(0),
    )?;
    let cap_left = (cap - sent).max(0);
    let mut stmt = conn.prepare(
        "SELECT g.id, g.platform, p.channel, g.url, g.title, g.extra,
                (SELECT text FROM draft d WHERE d.gig_id = g.id ORDER BY d.version DESC LIMIT 1),
                (SELECT max(e.at) FROM gig_event e WHERE e.gig_id = g.id AND e.to_state = 'outbox')
                    AS queued_at
           FROM gig g JOIN platform p ON p.key = g.platform
          WHERE g.state = 'outbox'
          ORDER BY queued_at, g.id
          LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![cap_left], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (id, platform, channel, url, title, extra, draft) = row?;
        let extra: Value =
            serde_json::from_str(&extra).map_err(|e| internal(format!("gig {id}: extra: {e}")))?;
        items.push(json!({
            "gig_id": id, "platform": platform, "channel": channel, "url": url,
            "title": title, "draft": draft, "extra": extra,
        }));
    }
    Ok(json!({"items": items, "cap_left": cap_left}))
}
