//! `side_hustle_profiles`: one card per platform the owner has an account on: its status, what
//! the profile holds, which checks passed, the blockers with their due dates, the rating and the
//! link. The owner's records come in through `put`; the program ranks the cards (what is due
//! soon or blocks the account first) and writes each card's lines for the dashboard. An archived
//! card (a refusal, a closed account) is listed only on its own, so it makes no noise.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ingest::day_number;
use crate::tools::{Ctx, Fail, internal, invalid};

/// A confirmed due date this many days away or nearer makes a card urgent.
pub const URGENT_DAYS: i64 = 14;
/// The most cards one `put` takes.
const MAX_PUT: usize = 50;
/// The longest label, action or note, in characters.
const MAX_TEXT: usize = 300;
/// The longest short badge of a blocker, in characters.
const MAX_SHORT: usize = 32;
/// A blocker's badge cut from its `what` when it has no `short`, in characters.
const CUT_SHORT: usize = 26;
/// The most badges on a card's face; the rest are counted in one more badge.
const MAX_BADGES: usize = 4;
/// A confirmed due date this many days away or nearer is drawn amber when not yet urgent.
const SOON_DAYS: i64 = 30;
/// The longest step on a card's face, in characters, before its due day is added.
const MAX_STEP: usize = 48;

const STATUSES: [&str; 4] = ["active", "in_progress", "blocked", "archived"];

/// The arguments of `side_hustle_profiles`: none lists the live cards, `archived: true` the
/// archive, `with_archive: true` the live cards and then the archive; `put` writes cards first,
/// `remove` drops them.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilesArgs {
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    with_archive: bool,
    #[serde(default)]
    put: Vec<ProfileIn>,
    #[serde(default)]
    remove: Vec<String>,
}

/// One card as the owner's records give it; a `put` replaces the card of its key whole.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileIn {
    key: String,
    title: String,
    #[serde(default)]
    url: String,
    status: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    checklist: Vec<Check>,
    #[serde(default)]
    blockers: Vec<Blocker>,
    #[serde(default)]
    rating: String,
    #[serde(default)]
    archived_why: String,
    #[serde(default)]
    archived_until: Option<String>,
    #[serde(default)]
    checked_at: String,
}

fn yes() -> bool {
    true
}

/// What a checklist line is about: the profile's content, or a check of the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    /// Something the profile holds (headline, bio, portfolio).
    Profile,
    /// A verification or review of the account (e-mail, phone, identity, a test).
    Check,
}

/// One line of a card's checklist.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    label: String,
    kind: CheckKind,
    /// Done, not done, or not known.
    done: Option<bool>,
    /// Whether a mail or the live page shows it; an unconfirmed line is only «to check».
    #[serde(default = "yes")]
    confirmed: bool,
}

/// What stands in the way on a platform.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Blocker {
    what: String,
    /// A few words for the badge on the card's face, such as «no ID»; absent, `what` cut short.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    short: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    url: String,
    /// The day it must be done by, `YYYY-MM-DD`.
    #[serde(default)]
    due: Option<String>,
    /// Whether only the owner can clear it.
    #[serde(default)]
    owner: bool,
    /// Whether a mail or the live page shows it; an unconfirmed blocker never ranks a card.
    #[serde(default = "yes")]
    confirmed: bool,
}

fn text(field: &str, value: &str, required: bool) -> Result<(), Fail> {
    let n = value.trim().chars().count();
    if (required && n == 0) || n > MAX_TEXT {
        return Err(invalid(format!(
            "{field}: {} to {MAX_TEXT} characters",
            usize::from(required)
        )));
    }
    Ok(())
}

fn link(field: &str, value: &str) -> Result<(), Fail> {
    if value.is_empty() || value.starts_with("https://") {
        Ok(())
    } else {
        Err(invalid(format!("{field}: an https:// link or empty")))
    }
}

fn day(field: &str, value: Option<&String>) -> Result<(), Fail> {
    match value {
        Some(d) if day_number(d).is_none() => Err(invalid(format!("{field}: a YYYY-MM-DD day"))),
        _ => Ok(()),
    }
}

fn check(p: &ProfileIn) -> Result<(), Fail> {
    if p.key.is_empty()
        || p.key.len() > 40
        || !p
            .key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(invalid(format!(
            "key {:?}: 1 to 40 of a-z, 0-9 and _",
            p.key
        )));
    }
    let k = &p.key;
    text(&format!("{k}.title"), &p.title, true)?;
    if !STATUSES.contains(&p.status.as_str()) {
        return Err(invalid(format!(
            "{k}.status: one of {}",
            STATUSES.join(", ")
        )));
    }
    link(&format!("{k}.url"), &p.url)?;
    text(&format!("{k}.note"), &p.note, false)?;
    text(&format!("{k}.rating"), &p.rating, false)?;
    text(&format!("{k}.archived_why"), &p.archived_why, false)?;
    day(&format!("{k}.archived_until"), p.archived_until.as_ref())?;
    if p.checklist.len() > 30 || p.blockers.len() > 15 {
        return Err(invalid(format!(
            "{k}: at most 30 checklist lines and 15 blockers"
        )));
    }
    for (i, c) in p.checklist.iter().enumerate() {
        text(&format!("{k}.checklist[{i}].label"), &c.label, true)?;
    }
    for (i, b) in p.blockers.iter().enumerate() {
        text(&format!("{k}.blockers[{i}].what"), &b.what, true)?;
        if b.short.trim().chars().count() > MAX_SHORT {
            return Err(invalid(format!(
                "{k}.blockers[{i}].short: at most {MAX_SHORT} characters"
            )));
        }
        text(&format!("{k}.blockers[{i}].action"), &b.action, false)?;
        link(&format!("{k}.blockers[{i}].url"), &b.url)?;
        day(&format!("{k}.blockers[{i}].due"), b.due.as_ref())?;
    }
    Ok(())
}

fn put(conn: &Connection, ctx: &Ctx<'_>, p: &ProfileIn) -> Result<(), Fail> {
    let checklist = serde_json::to_string(&p.checklist).map_err(|e| internal(e.to_string()))?;
    let blockers = serde_json::to_string(&p.blockers).map_err(|e| internal(e.to_string()))?;
    conn.execute(
        "INSERT INTO profile (key, title, url, status, note, checklist, blockers, rating,
             archived_why, archived_until, checked_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(key) DO UPDATE SET title = ?2, url = ?3, status = ?4, note = ?5,
             checklist = ?6, blockers = ?7, rating = ?8, archived_why = ?9,
             archived_until = ?10, checked_at = ?11, updated_at = ?12",
        params![
            p.key,
            p.title.trim(),
            p.url,
            p.status,
            p.note.trim(),
            checklist,
            blockers,
            p.rating.trim(),
            p.archived_why.trim(),
            p.archived_until,
            p.checked_at.trim(),
            ctx.now
        ],
    )?;
    Ok(())
}

/// A stored card.
struct Card {
    key: String,
    title: String,
    url: String,
    status: String,
    note: String,
    checklist: Vec<Check>,
    blockers: Vec<Blocker>,
    rating: String,
    archived_why: String,
    archived_until: Option<String>,
    checked_at: String,
    mode: Option<String>,
}

fn cards(conn: &Connection, archived: bool) -> Result<Vec<Card>, Fail> {
    let mut stmt = conn.prepare(
        "SELECT p.key, p.title, p.url, p.status, p.note, p.checklist, p.blockers, p.rating,
                p.archived_why, p.archived_until, p.checked_at, f.mode
           FROM profile p LEFT JOIN platform f ON f.key = p.key
          WHERE (p.status = 'archived') = ?1
          ORDER BY p.title",
    )?;
    let rows = stmt.query_map(params![archived], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, Option<String>>(9)?,
            r.get::<_, String>(10)?,
            r.get::<_, Option<String>>(11)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (key, title, url, status, note, checklist, blockers, rating, why, until, checked, mode) =
            row?;
        let checklist = serde_json::from_str(&checklist)
            .map_err(|e| internal(format!("profile {key}: checklist: {e}")))?;
        let blockers = serde_json::from_str(&blockers)
            .map_err(|e| internal(format!("profile {key}: blockers: {e}")))?;
        out.push(Card {
            key,
            title,
            url,
            status,
            note,
            checklist,
            blockers,
            rating,
            archived_why: why,
            archived_until: until,
            checked_at: checked,
            mode,
        });
    }
    Ok(out)
}

/// `DD.MM` of a `YYYY-MM-DD` day, with the year when it is not `this_year`.
fn short_day(day: &str, this_year: &str) -> String {
    let (y, m, d) = (&day[..4], &day[5..7], &day[8..10]);
    if y == this_year {
        format!("{d}.{m}")
    } else {
        format!("{d}.{m}.{y}")
    }
}

/// How a card ranks: 0 a confirmed due date within [`URGENT_DAYS`] (or past), 1 a blocked account
/// the owner can clear, 2 another step only the owner can take, 3 nothing for the owner to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// Due soon or overdue.
    Due = 0,
    /// The account is blocked until the owner acts.
    Blocked = 1,
    /// The owner has a step to take.
    OwnerStep = 2,
    /// Waiting on the platform, or in order.
    Calm = 3,
}

struct Ranked<'a> {
    rank: Rank,
    /// The blocker the card's head line names.
    head: Option<&'a Blocker>,
    /// Days to the nearest confirmed due date.
    days_left: Option<i64>,
}

fn rank<'a>(card: &'a Card, today: i64) -> Ranked<'a> {
    let confirmed = || card.blockers.iter().filter(|b| b.confirmed);
    let due = confirmed()
        .filter_map(|b| Some((b, b.due.as_deref().and_then(day_number)? - today)))
        .min_by_key(|(_, left)| *left);
    if let Some((b, left)) = due
        && left <= URGENT_DAYS
    {
        return Ranked {
            rank: Rank::Due,
            head: Some(b),
            days_left: Some(left),
        };
    }
    let days_left = due.map(|(_, left)| left);
    let owner = confirmed().find(|b| b.owner);
    match owner {
        Some(b) if card.status == "blocked" => Ranked {
            rank: Rank::Blocked,
            head: Some(b),
            days_left,
        },
        Some(b) => Ranked {
            rank: Rank::OwnerStep,
            head: Some(b),
            days_left,
        },
        None => Ranked {
            rank: Rank::Calm,
            head: confirmed().next(),
            days_left,
        },
    }
}

/// The words of one language: Russian when `ru`.
struct Words {
    ru: bool,
}

impl Words {
    fn pick<'a>(&self, en: &'a str, ru: &'a str) -> &'a str {
        if self.ru { ru } else { en }
    }

    fn status(&self, status: &str) -> &'static str {
        match (status, self.ru) {
            ("active", false) => "active",
            ("active", true) => "активна",
            ("in_progress", false) => "in progress",
            ("in_progress", true) => "в процессе",
            ("blocked", false) => "blocked",
            ("blocked", true) => "заблокирована",
            (_, false) => "archived",
            (_, true) => "в архиве",
        }
    }

    fn mode(&self, mode: &str) -> &'static str {
        match (mode, self.ru) {
            ("auto_send", false) => "the assistant sends after your tap",
            ("auto_send", true) => "ассистент отправляет после вашего «да»",
            ("draft_and_link", false) => "draft + link, you apply",
            ("draft_and_link", true) => "черновик + ссылка, откликаетесь вы",
            (_, false) => "notices only",
            (_, true) => "только уведомления",
        }
    }

    /// The status chip's words and tone.
    fn chip(&self, status: &str) -> (&'static str, &'static str) {
        let tone = match status {
            "active" => "good",
            "in_progress" => "warn",
            "blocked" => "bad",
            _ => "neutral",
        };
        let text = match (status, self.ru) {
            ("in_progress", false) => "in progress",
            ("in_progress", true) => "в работе",
            (s, _) => self.status(s),
        };
        (text, tone)
    }

    /// The short days-left of a due label: `9 d` («9 дн.»), `today`, `3 d overdue`.
    fn left_short(&self, days: i64) -> String {
        match (days, self.ru) {
            (0, false) => "today".to_owned(),
            (0, true) => "сегодня".to_owned(),
            (d, false) if d < 0 => format!("{} d overdue", -d),
            (d, true) if d < 0 => format!("просрочено {} дн.", -d),
            (d, false) => format!("{d} d"),
            (d, true) => format!("{d} дн."),
        }
    }

    fn left(&self, days: i64) -> String {
        match (days, self.ru) {
            (0, false) => "today".to_owned(),
            (0, true) => "сегодня".to_owned(),
            (d, false) if d < 0 => format!("{} days overdue", -d),
            (d, true) if d < 0 => format!("просрочено на {} дн.", -d),
            (d, false) => format!("in {d} days"),
            (d, true) => format!("через {d} дн."),
        }
    }
}

/// `✓ a, b; ✗ c; ? d` of the confirmed lines of `kind` (unknown ones as `?`); empty when none.
fn marks(card: &Card, kind: CheckKind) -> String {
    let of = |done: Option<bool>| -> Vec<&str> {
        card.checklist
            .iter()
            .filter(|c| c.kind == kind && c.confirmed && c.done == done)
            .map(|c| c.label.as_str())
            .collect()
    };
    let mut parts = Vec::new();
    for (mark, done) in [("✓", Some(true)), ("✗", Some(false)), ("?", None)] {
        let labels = of(done);
        if !labels.is_empty() {
            parts.push(format!("{mark} {}", labels.join(", ")));
        }
    }
    parts.join("; ")
}

/// The badge words of a blocker: its `short`, else its `what` cut to [`CUT_SHORT`] characters.
fn badge_text(b: &Blocker) -> String {
    let short = b.short.trim();
    if !short.is_empty() {
        return short.to_owned();
    }
    let what = b.what.trim();
    if what.chars().count() <= CUT_SHORT {
        return what.to_owned();
    }
    let cut: String = what.chars().take(CUT_SHORT - 1).collect();
    format!("{}…", cut.trim_end())
}

/// A step cut to [`MAX_STEP`] characters for the card's face: a long text loses its trailing
/// parenthesis first, then ends at a word with `…`. The full words stay in the blocker's `what`.
fn short_step(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= MAX_STEP {
        return text.to_owned();
    }
    if let Some(open) = text.rfind(" (")
        && text.ends_with(')')
    {
        let head = text[..open].trim_end();
        if !head.is_empty() && head.chars().count() <= MAX_STEP {
            return head.to_owned();
        }
    }
    let cut: String = text.chars().take(MAX_STEP - 1).collect();
    let cut = match cut.rfind(' ') {
        Some(at) if at > MAX_STEP / 2 => &cut[..at],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end())
}

/// The keys of the dashboard's `cards` component (C12 1.1.0 `CardItem`) for a live card: the
/// status chip, the profile's progress (lines done of all lines), a badge per confirmed blocker
/// (red when only the owner can clear it), the nearest confirmed due date, and, opened by a tap,
/// the steps with their links, the checklist and the facts.
fn card_keys(card: &Card, ranked: &Ranked<'_>, ctx: &Ctx<'_>, w: &Words) -> Value {
    let year = &ctx.day[..4];
    let (chip, tone) = w.chip(&card.status);
    let mut out = serde_json::Map::new();
    out.insert("chip".into(), json!({"text": chip, "tone": tone}));
    if !card.checklist.is_empty() {
        let done = card
            .checklist
            .iter()
            .filter(|c| c.confirmed && c.done == Some(true))
            .count();
        out.insert(
            "progress".into(),
            json!({"value": done, "max": card.checklist.len()}),
        );
    }
    // On a blocked platform every blocker is red: the account is stuck, not merely behind.
    let blocked = card.status == "blocked";
    let tone_of = |b: &Blocker| if b.owner || blocked { "bad" } else { "warn" };
    let confirmed: Vec<&Blocker> = card.blockers.iter().filter(|b| b.confirmed).collect();
    let mut badges: Vec<Value> = confirmed
        .iter()
        .take(MAX_BADGES)
        .map(|b| json!({"text": badge_text(b), "tone": tone_of(b)}))
        .collect();
    if confirmed.len() > MAX_BADGES {
        badges
            .push(json!({"text": format!("+{}", confirmed.len() - MAX_BADGES), "tone": "neutral"}));
    }
    out.insert("badges".into(), Value::Array(badges));
    if let (Some(left), Some(day)) = (
        ranked.days_left,
        confirmed.iter().filter_map(|b| b.due.as_deref()).min(),
    ) {
        let tone = if left <= URGENT_DAYS {
            "bad"
        } else if left <= SOON_DAYS {
            "warn"
        } else {
            "neutral"
        };
        out.insert(
            "due".into(),
            json!({"text": format!("{} · {}", short_day(day, year), w.left_short(left)), "tone": tone}),
        );
    }
    let mut ordered: Vec<&Blocker> = confirmed.iter().filter(|b| b.owner).copied().collect();
    ordered.extend(confirmed.iter().filter(|b| !b.owner).copied());
    ordered.extend(card.blockers.iter().filter(|b| !b.confirmed));
    let steps: Vec<Value> = ordered
        .iter()
        .map(|b| {
            let what = if b.action.trim().is_empty() {
                b.what.trim().to_owned()
            } else {
                b.action.trim().to_owned()
            };
            let what = short_step(&what);
            let text = if b.confirmed {
                what
            } else {
                format!("{}: {what}", w.pick("to check", "проверить"))
            };
            let text = match &b.due {
                Some(due) => format!("{text} ({} {})", w.pick("by", "до"), short_day(due, year)),
                None => text,
            };
            let tone = if b.confirmed { tone_of(b) } else { "neutral" };
            let mut step = json!({"text": text, "tone": tone});
            if b.url.starts_with("https://") {
                step["url"] = json!(b.url);
            }
            step
        })
        .collect();
    out.insert("steps".into(), Value::Array(steps));
    let checks: Vec<Value> = card
        .checklist
        .iter()
        .map(|c| json!({"text": c.label, "done": if c.confirmed { c.done } else { None }}))
        .collect();
    out.insert("checks".into(), Value::Array(checks));
    let mut facts = Vec::new();
    if !card.rating.is_empty() {
        facts.push(json!({"label": w.pick("rating", "рейтинг"), "value": card.rating}));
    }
    if let Some(mode) = &card.mode {
        facts.push(json!({"label": w.pick("replies", "отклики"), "value": w.mode(mode)}));
    }
    if !card.note.is_empty() {
        facts.push(json!({"label": w.pick("note", "заметка"), "value": card.note}));
    }
    if card.checked_at.len() >= 10 {
        facts.push(json!({"label": w.pick("checked", "сверено"), "value": short_day(&card.checked_at[..10], year)}));
    }
    out.insert("facts".into(), Value::Array(facts));
    Value::Object(out)
}

fn live_item(card: &Card, ranked: &Ranked<'_>, ctx: &Ctx<'_>, w: &Words) -> Value {
    let year = &ctx.day[..4];
    let urgent = ranked.rank <= Rank::Blocked;
    let head = match (ranked.rank, ranked.head) {
        (Rank::Due, Some(b)) => {
            let due = b.due.as_deref().unwrap_or_default();
            format!(
                "{} {} {} ({})",
                b.what,
                w.pick("by", "до"),
                short_day(due, year),
                w.left(ranked.days_left.unwrap_or_default())
            )
        }
        (_, Some(b)) => b.what.clone(),
        (_, None) => w.pick("nothing to do", "делать ничего не нужно").to_owned(),
    };
    let mut detail = vec![w.status(&card.status).to_owned()];
    if let Some(b) = ranked.head
        && !b.action.is_empty()
    {
        detail.push(format!("{}: {}", w.pick("to do", "что сделать"), b.action));
    }
    let profile = marks(card, CheckKind::Profile);
    if !profile.is_empty() {
        detail.push(format!("{}: {profile}", w.pick("profile", "профиль")));
    }
    let checks = marks(card, CheckKind::Check);
    if !checks.is_empty() {
        detail.push(format!("{}: {checks}", w.pick("checks", "проверки")));
    }
    if !card.rating.is_empty() {
        detail.push(format!("{}: {}", w.pick("rating", "рейтинг"), card.rating));
    }
    let others: Vec<String> = card
        .blockers
        .iter()
        .filter(|b| b.confirmed && !ranked.head.is_some_and(|h| std::ptr::eq(h, *b)))
        .map(|b| match &b.due {
            Some(due) => format!(
                "{} ({} {})",
                b.what,
                w.pick("by", "до"),
                short_day(due, year)
            ),
            None => b.what.clone(),
        })
        .collect();
    if !others.is_empty() {
        detail.push(format!("{}: {}", w.pick("also", "ещё"), others.join("; ")));
    }
    let unsure: Vec<String> = card
        .blockers
        .iter()
        .filter(|b| !b.confirmed)
        .map(|b| match &b.due {
            Some(due) => format!(
                "{} ({} {})",
                b.what,
                w.pick("by", "до"),
                short_day(due, year)
            ),
            None => b.what.clone(),
        })
        .chain(
            card.checklist
                .iter()
                .filter(|c| !c.confirmed)
                .map(|c| c.label.clone()),
        )
        .collect();
    if !unsure.is_empty() {
        detail.push(format!(
            "{}: {}",
            w.pick("to check, not confirmed", "проверить, не подтверждено"),
            unsure.join("; ")
        ));
    }
    if let Some(mode) = &card.mode {
        detail.push(format!(
            "{}: {}",
            w.pick("replies", "отклики"),
            w.mode(mode)
        ));
    }
    if !card.note.is_empty() {
        detail.push(card.note.clone());
    }
    if card.checked_at.len() >= 10 {
        detail.push(format!(
            "{} {}",
            w.pick("checked", "сверено"),
            short_day(&card.checked_at[..10], year)
        ));
    }
    let mark = if urgent { "⚠ " } else { "" };
    let mut item = json!({
        "key": card.key,
        "text": format!("{mark}{} — {head}", card.title),
        "detail": detail.join(" · "),
        "url": card.url,
        "title": card.title,
        "status": card.status,
        "rank": ranked.rank as i64,
        "urgent": urgent,
        "days_left": ranked.days_left,
        "checklist": card.checklist,
        "blockers": card.blockers,
        "rating": card.rating,
        "mode": card.mode,
        "checked_at": card.checked_at,
    });
    merge(&mut item, card_keys(card, ranked, ctx, w));
    item
}

/// Adds the keys of `extra` to the object `item`.
fn merge(item: &mut Value, extra: Value) {
    if let (Some(item), Value::Object(extra)) = (item.as_object_mut(), extra) {
        item.extend(extra);
    }
}

fn archived_item(card: &Card, ctx: &Ctx<'_>, w: &Words) -> Value {
    let why = if card.archived_why.is_empty() {
        w.pick("archived", "в архиве").to_owned()
    } else {
        card.archived_why.clone()
    };
    let mut detail = Vec::new();
    if let Some(until) = &card.archived_until {
        let again = if until.as_str() <= ctx.day {
            w.pick("may apply again now", "можно подаваться снова")
                .to_owned()
        } else {
            format!(
                "{} {}",
                w.pick("may apply again from", "снова можно с"),
                short_day(until, "")
            )
        };
        detail.push(again);
    }
    if !card.note.is_empty() {
        detail.push(card.note.clone());
    }
    let mut facts = Vec::new();
    if !card.archived_why.is_empty() {
        facts.push(json!({"label": w.pick("why", "почему"), "value": card.archived_why}));
    }
    if !card.note.is_empty() {
        facts.push(json!({"label": w.pick("note", "заметка"), "value": card.note}));
    }
    let mut item = json!({
        "key": card.key,
        "text": format!("{} — {why}", card.title),
        "detail": detail.join(" · "),
        "url": card.url,
        "title": card.title,
        "status": card.status,
        "archived_why": card.archived_why,
        "archived_until": card.archived_until,
        "archived": true,
        "chip": {"text": w.status("archived"), "tone": "neutral"},
        "facts": facts,
    });
    if let Some(until) = &card.archived_until {
        let text = if until.as_str() <= ctx.day {
            w.pick("may apply again", "можно снова").to_owned()
        } else {
            format!(
                "{} {}",
                w.pick("again from", "снова с"),
                short_day(until, "")
            )
        };
        item["due"] = json!({"text": text, "tone": "neutral"});
    }
    item
}

/// Writes the `put` cards and drops the `remove` ones in one transaction, then answers the live
/// cards (urgent first) or, with `archived`, the archive.
///
/// # Errors
/// `invalid` for a malformed card or more than 50 of them, `not_found` for a key to remove that
/// has no card; a store failure.
pub fn profiles(conn: &mut Connection, ctx: &Ctx<'_>, args: &ProfilesArgs) -> Result<Value, Fail> {
    if args.put.len() > MAX_PUT {
        return Err(invalid(format!("a put takes at most {MAX_PUT} cards")));
    }
    for p in &args.put {
        check(p)?;
    }
    let today = day_number(ctx.day).ok_or_else(|| invalid("context.day is not YYYY-MM-DD"))?;
    let tx = conn.transaction()?;
    for p in &args.put {
        put(&tx, ctx, p)?;
    }
    for key in &args.remove {
        tx.query_row("SELECT 1 FROM profile WHERE key = ?1", params![key], |_| {
            Ok(())
        })
        .optional()?
        .ok_or_else(|| crate::tools::not_found(format!("no card {key}")))?;
        tx.execute("DELETE FROM profile WHERE key = ?1", params![key])?;
    }
    let w = Words { ru: ctx.ru };
    let cards = cards(&tx, args.archived)?;
    let mut items: Vec<Value> = if args.archived {
        cards.iter().map(|c| archived_item(c, ctx, &w)).collect()
    } else {
        let mut ranked: Vec<(&Card, Ranked<'_>)> =
            cards.iter().map(|c| (c, rank(c, today))).collect();
        ranked.sort_by(|(a, ra), (b, rb)| {
            ra.rank
                .cmp(&rb.rank)
                .then(
                    ra.days_left
                        .unwrap_or(i64::MAX)
                        .cmp(&rb.days_left.unwrap_or(i64::MAX)),
                )
                .then(a.title.cmp(&b.title))
        });
        ranked
            .iter()
            .map(|(c, r)| live_item(c, r, ctx, &w))
            .collect()
    };
    let urgent = items.iter().filter(|i| i["urgent"] == json!(true)).count();
    if args.with_archive && !args.archived {
        let gone = self::cards(&tx, true)?;
        items.extend(gone.iter().map(|c| archived_item(c, ctx, &w)));
    }
    tx.commit()?;
    Ok(json!({"items": items, "urgent": urgent, "written": args.put.len()}))
}
