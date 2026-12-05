//! The feed after scoring on fictional gigs: draft, waiting, mark and outbox.

mod common;

use std::path::{Path, PathBuf};

use common::{NOW, call, fresh_store, request, run};
use paseka_plugin_side_hustle::store;
use serde_json::{Value, json};

const DRAFT: &str = "side_hustle_draft";
const WAITING: &str = "side_hustle_waiting";
const MARK: &str = "side_hustle_mark";
const OUTBOX: &str = "side_hustle_outbox";

fn ready(name: &str) -> PathBuf {
    let dir = fresh_store(&format!("flow-{name}"));
    assert_eq!(run(&request(&dir, "migrate"))["ok"], json!(true));
    assert_eq!(run(&request(&dir, "seed"))["ok"], json!(true));
    dir
}

fn sql(dir: &Path, statement: &str) {
    store::open(dir)
        .expect("store opens")
        .execute_batch(statement)
        .expect("statement runs");
}

fn ok(out: Value) -> Value {
    assert_eq!(out["ok"], json!(true), "{out}");
    out["result"].clone()
}

fn refusal(out: &Value) -> String {
    assert_eq!(out["ok"], json!(false), "{out}");
    out["refusal"]["code"]
        .as_str()
        .expect("refusal code")
        .to_owned()
}

/// A call of `tool` with `send_policy` set and the logical day `day`.
fn call_on(dir: &Path, tool: &str, args: Value, send_policy: &str, day: &str) -> Value {
    let mut r = call(dir, tool, args);
    r["settings"]["send_policy"] = json!(send_policy);
    r["context"]["day"] = json!(day);
    run(&r)
}

/// Ingests one strong fictional gig of `source`; answers its id.
fn gig(dir: &Path, source: &str, id: &str) -> i64 {
    let result = ok(run(&call(
        dir,
        "side_hustle_ingest",
        json!({"items": [{
            "source": source, "id": id, "title": format!("Rust LLM evals {id}"),
            "url": format!("https://gigs.example/{id}"), "text": "Remote contract.",
            "budget": "$60-80/hr", "extra": {"company_slug": "acme-fict", "job_slug": id}
        }]}),
    )));
    result["need_draft"][0]["gig_id"]
        .as_i64()
        .expect("a gig that needs a draft")
}

fn draft(dir: &Path, gig: i64, policy: &str) -> Value {
    call_on(
        dir,
        DRAFT,
        json!({"gig_id": gig, "text": "Hello, a fictional draft."}),
        policy,
        "2026-12-05",
    )
}

fn state(dir: &Path, gig: i64) -> (String, String) {
    store::open(dir)
        .expect("store opens")
        .query_row(
            "SELECT state, state_reason FROM gig WHERE id = ?1",
            [gig],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("gig row")
}

/// `(from_state, to_state)` of a gig's events, oldest first.
fn moves(dir: &Path, gig: i64) -> Vec<(Option<String>, String)> {
    store::open(dir)
        .expect("store opens")
        .prepare("SELECT from_state, to_state FROM gig_event WHERE gig_id = ?1 ORDER BY id")
        .expect("query")
        .query_map([gig], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("collect")
}

fn path(states: &[&str]) -> Vec<(Option<String>, String)> {
    states
        .iter()
        .enumerate()
        .map(|(i, to)| {
            (
                i.checked_sub(1).map(|p| states[p].to_owned()),
                (*to).to_owned(),
            )
        })
        .collect()
}

fn open(dir: &Path) -> Vec<Value> {
    ok(run(&call(dir, WAITING, json!({}))))["open"]
        .as_array()
        .expect("open[]")
        .clone()
}

fn answer(dir: &Path, id: &Value, option: &str) -> Value {
    run(&call(
        dir,
        WAITING,
        json!({"answer": {"id": id, "option": option}}),
    ))
}

fn mark(dir: &Path, args: Value) -> Value {
    call_on(dir, MARK, args, "confirm_each", "2026-12-05")
}

#[test]
fn every_mode_and_send_policy_lands_in_its_state_with_its_question() {
    let send = json!(["Send", "Skip"]);
    let by_hand = json!(["Applied", "Skip"]);
    let cases = [
        (
            "auto_send",
            "himalayas_apply_link",
            "confirm_each",
            "confirm_send",
            Some(&send),
        ),
        (
            "auto_send",
            "himalayas_apply_link",
            "immediate",
            "outbox",
            None,
        ),
        (
            "auto_send",
            "none",
            "confirm_each",
            "waiting_owner",
            Some(&by_hand),
        ),
        (
            "auto_send",
            "none",
            "immediate",
            "waiting_owner",
            Some(&by_hand),
        ),
        (
            "draft_and_link",
            "none",
            "confirm_each",
            "waiting_owner",
            Some(&by_hand),
        ),
        (
            "draft_and_link",
            "none",
            "immediate",
            "waiting_owner",
            Some(&by_hand),
        ),
    ];
    for (i, (mode, channel, policy, to, options)) in cases.into_iter().enumerate() {
        let dir = ready(&format!("modes-{i}"));
        sql(
            &dir,
            &format!(
                "UPDATE platform SET mode = '{mode}', channel = '{channel}' WHERE key = 'himalayas'"
            ),
        );
        let id = gig(&dir, "himalayas", "h-1");
        let result = ok(draft(&dir, id, policy));
        let case = format!("{mode} {channel} {policy}");
        assert_eq!(result["gig"]["state"], json!(to), "{case}");
        assert_eq!(result["gig"]["draft_version"], json!(1), "{case}");
        assert_eq!(state(&dir, id).0, to, "{case}");
        assert_eq!(
            moves(&dir, id),
            path(&["found", "scored", "drafted", to]),
            "{case}"
        );
        let open = open(&dir);
        match options {
            Some(options) => {
                assert_eq!(result["asked"]["options"], *options, "{case}");
                assert_eq!(open.len(), 1, "{case}");
                assert_eq!(open[0]["options"], *options, "{case}");
                assert_eq!(open[0]["id"], result["asked"]["id"], "{case}");
                let question = open[0]["question"].as_str().expect("question");
                assert!(
                    question.contains("Rust LLM evals h-1"),
                    "{case}: {question}"
                );
                assert!(
                    question.contains("https://gigs.example/h-1"),
                    "{case}: {question}"
                );
                if to == "waiting_owner" {
                    assert_eq!(
                        question,
                        "Apply by hand: Rust LLM evals h-1 https://gigs.example/h-1"
                    );
                }
            }
            None => {
                assert!(result.get("asked").is_none(), "{case}: {result}");
                assert!(open.is_empty(), "{case}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_notify_only_gig_is_refused_a_draft_under_either_policy() {
    for policy in ["confirm_each", "immediate"] {
        let dir = ready(&format!("notify-{policy}"));
        let id = gig(&dir, "himalayas", "h-1");
        sql(
            &dir,
            "UPDATE platform SET mode = 'notify_only' WHERE key = 'himalayas'",
        );
        assert_eq!(refusal(&draft(&dir, id, policy)), "invalid", "{policy}");
        assert_eq!(state(&dir, id).0, "scored");
        let drafts: i64 = store::open(&dir)
            .expect("store opens")
            .query_row("SELECT count(*) FROM draft", [], |r| r.get(0))
            .expect("count");
        assert_eq!(drafts, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_redraft_adds_a_version_and_asks_nothing_more() {
    let dir = ready("redraft");
    let id = gig(&dir, "mail:Freelancer", "f-1");
    let first = ok(draft(&dir, id, "confirm_each"));
    assert_eq!(first["gig"]["state"], json!("waiting_owner"));
    let mut by_owner = call(
        &dir,
        DRAFT,
        json!({"gig_id": id, "text": "Owner's fictional edit."}),
    );
    by_owner["face"] = json!("client");
    let second = ok(run(&by_owner));
    assert_eq!(second["gig"]["state"], json!("waiting_owner"));
    assert_eq!(second["gig"]["draft_version"], json!(2));
    assert!(second.get("asked").is_none(), "{second}");
    assert_eq!(open(&dir).len(), 1);
    let versions: Vec<(i64, String, String)> = store::open(&dir)
        .expect("store opens")
        .prepare("SELECT version, text, author FROM draft WHERE gig_id = ?1 ORDER BY version")
        .expect("query")
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("collect");
    assert_eq!(
        versions,
        vec![
            (
                1,
                "Hello, a fictional draft.".to_owned(),
                "agent".to_owned()
            ),
            (2, "Owner's fictional edit.".to_owned(), "owner".to_owned()),
        ]
    );
    assert_eq!(moves(&dir, id).len(), 4, "a redraft changes no state");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_closed_or_unknown_gig_takes_no_draft() {
    let dir = ready("draft-closed");
    let id = gig(&dir, "mail:Freelancer", "f-1");
    ok(draft(&dir, id, "confirm_each"));
    ok(mark(
        &dir,
        json!({"gig_id": id, "outcome": "skipped", "reason": "too far"}),
    ));
    assert_eq!(refusal(&draft(&dir, id, "confirm_each")), "conflict");
    assert_eq!(refusal(&draft(&dir, 999, "confirm_each")), "not_found");
    assert_eq!(
        refusal(&call_on(
            &dir,
            DRAFT,
            json!({"gig_id": id, "text": "  "}),
            "confirm_each",
            "2026-12-05"
        )),
        "invalid"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn waiting_lists_open_questions_oldest_first_in_the_host_shape() {
    let dir = ready("waiting-list");
    let first = gig(&dir, "himalayas", "h-1");
    let second = gig(&dir, "mail:Freelancer", "f-1");
    ok(draft(&dir, first, "confirm_each"));
    let mut later = call(&dir, DRAFT, json!({"gig_id": second, "text": "Fictional."}));
    later["context"]["now"] = json!(NOW + 60);
    ok(run(&later));
    let open = open(&dir);
    assert_eq!(open.len(), 2);
    assert_eq!(
        open[0],
        json!({
            "id": open[0]["id"].clone(),
            "question": "Send the reply: Rust LLM evals h-1 https://gigs.example/h-1?",
            "options": ["Send", "Skip"],
            "created_at": NOW,
        })
    );
    assert!(open[0]["id"].is_string());
    assert_eq!(open[1]["created_at"], json!(NOW + 60));
    assert_eq!(open[1]["options"], json!(["Applied", "Skip"]));

    let mut ru = call(&dir, WAITING, json!({}));
    ru["context"]["lang"] = json!("ru");
    let ru = ok(run(&ru));
    assert_eq!(ru["open"][0]["options"], json!(["Отправить", "Пропустить"]));
    assert_eq!(
        ru["open"][1]["options"],
        json!(["Откликнулся", "Пропустить"])
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn send_moves_to_the_outbox_and_a_second_answer_is_a_conflict() {
    let dir = ready("waiting-send");
    let id = gig(&dir, "himalayas", "h-1");
    let asked = ok(draft(&dir, id, "confirm_each"))["asked"]["id"].clone();
    assert_eq!(refusal(&answer(&dir, &asked, "Applied")), "invalid");
    assert_eq!(refusal(&answer(&dir, &json!("999"), "Send")), "not_found");
    let result = ok(answer(&dir, &asked, "Send"));
    assert_eq!(
        result["answered"],
        json!({"id": asked, "answer": "Send", "gig": {"id": id, "state": "outbox"}})
    );
    assert_eq!(result["open"], json!([]));
    assert_eq!(refusal(&answer(&dir, &asked, "Skip")), "conflict");
    assert_eq!(
        state(&dir, id).0,
        "outbox",
        "a second answer changes nothing"
    );
    assert_eq!(
        moves(&dir, id),
        path(&["found", "scored", "drafted", "confirm_send", "outbox"])
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn skip_and_applied_close_the_gig() {
    let dir = ready("waiting-close");
    let skipped = gig(&dir, "himalayas", "h-1");
    let applied = gig(&dir, "mail:Freelancer", "f-1");
    let skip_q = ok(draft(&dir, skipped, "confirm_each"))["asked"]["id"].clone();
    let applied_q = ok(draft(&dir, applied, "confirm_each"))["asked"]["id"].clone();
    let numeric: i64 = skip_q.as_str().expect("id").parse().expect("number");
    ok(answer(&dir, &json!(numeric), "Skip"));
    let mut ru = call(
        &dir,
        WAITING,
        json!({"answer": {"id": applied_q, "option": "Откликнулся"}}),
    );
    ru["context"]["lang"] = json!("ru");
    ok(run(&ru));
    assert_eq!(state(&dir, skipped).0, "skipped");
    assert_eq!(state(&dir, applied).0, "applied_by_owner");
    assert_eq!(
        moves(&dir, applied),
        path(&[
            "found",
            "scored",
            "drafted",
            "waiting_owner",
            "applied_by_owner"
        ])
    );
    assert!(open(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mark_sent_needs_a_ref_and_the_outbox_and_emits_ids_only() {
    let dir = ready("mark-sent");
    let id = gig(&dir, "himalayas", "h-1");
    ok(draft(&dir, id, "confirm_each"));
    assert_eq!(
        refusal(&mark(
            &dir,
            json!({"gig_id": id, "outcome": "sent", "ref": "m-1"})
        )),
        "conflict"
    );
    let asked = open(&dir)[0]["id"].clone();
    ok(answer(&dir, &asked, "Send"));
    assert_eq!(
        refusal(&mark(&dir, json!({"gig_id": id, "outcome": "sent"}))),
        "invalid"
    );
    assert_eq!(
        refusal(&mark(
            &dir,
            json!({"gig_id": id, "outcome": "sent", "ref": " "})
        )),
        "invalid"
    );
    assert_eq!(
        refusal(&mark(
            &dir,
            json!({"gig_id": 999, "outcome": "sent", "ref": "m-1"})
        )),
        "not_found"
    );

    let out = call_on(
        &dir,
        MARK,
        json!({"gig_id": id, "outcome": "sent", "ref": "msg-fict-1"}),
        "confirm_each",
        "2026-12-06",
    );
    let result = ok(out.clone());
    assert_eq!(result["gig"]["state"], json!("sent"));
    assert_eq!(
        out["events"],
        json!([{
            "name": "side_hustle.gig_sent",
            "day": "2026-12-06",
            "payload": {"gig_id": id, "platform": "himalayas", "day": "2026-12-06"}
        }])
    );
    let (sent_ref, sent_day): (String, String) = store::open(&dir)
        .expect("store opens")
        .query_row(
            "SELECT sent_ref, sent_day FROM gig WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("gig row");
    assert_eq!(
        (sent_ref.as_str(), sent_day.as_str()),
        ("msg-fict-1", "2026-12-06")
    );
    assert_eq!(
        refusal(&mark(
            &dir,
            json!({"gig_id": id, "outcome": "skipped", "reason": "late"})
        )),
        "conflict"
    );
    assert_eq!(
        moves(&dir, id),
        path(&[
            "found",
            "scored",
            "drafted",
            "confirm_send",
            "outbox",
            "sent"
        ])
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mark_failed_reopens_with_the_link_question() {
    let dir = ready("mark-failed");
    let id = gig(&dir, "himalayas", "h-1");
    ok(draft(&dir, id, "immediate"));
    assert_eq!(
        refusal(&mark(&dir, json!({"gig_id": id, "outcome": "failed"}))),
        "invalid"
    );
    let result = ok(mark(
        &dir,
        json!({"gig_id": id, "outcome": "failed", "reason": "ats_form"}),
    ));
    assert_eq!(
        result["gig"],
        json!({"id": id, "state": "waiting_owner", "state_reason": "ats_form"})
    );
    assert_eq!(
        result["asked"]["question"],
        json!("Apply by hand: Rust LLM evals h-1 https://gigs.example/h-1")
    );
    assert_eq!(result["asked"]["options"], json!(["Applied", "Skip"]));
    let open = open(&dir);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["id"], result["asked"]["id"]);
    assert_eq!(
        state(&dir, id),
        ("waiting_owner".to_owned(), "ats_form".to_owned())
    );
    assert_eq!(
        refusal(&mark(
            &dir,
            json!({"gig_id": id, "outcome": "failed", "reason": "again"})
        )),
        "conflict",
        "only an outbox gig fails"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mark_applied_and_skipped_close_the_gig_and_its_question() {
    let dir = ready("mark-close");
    let applied = gig(&dir, "himalayas", "h-1");
    let skipped = gig(&dir, "mail:Freelancer", "f-1");
    let applied_q = ok(draft(&dir, applied, "confirm_each"))["asked"]["id"].clone();
    ok(draft(&dir, skipped, "confirm_each"));
    assert_eq!(
        refusal(&mark(
            &dir,
            json!({"gig_id": skipped, "outcome": "skipped"})
        )),
        "invalid"
    );
    ok(mark(
        &dir,
        json!({"gig_id": applied, "outcome": "applied_by_owner"}),
    ));
    let result = ok(mark(
        &dir,
        json!({"gig_id": skipped, "outcome": "skipped", "reason": "not a fit"}),
    ));
    assert_eq!(
        result["gig"],
        json!({"id": skipped, "state": "skipped", "state_reason": "not a fit"})
    );
    assert_eq!(state(&dir, applied).0, "applied_by_owner");
    assert!(
        open(&dir).is_empty(),
        "every mark closes the gig's question"
    );
    assert_eq!(refusal(&answer(&dir, &applied_q, "Send")), "conflict");
    assert_eq!(
        refusal(&mark(
            &dir,
            json!({"gig_id": applied, "outcome": "applied_by_owner"})
        )),
        "conflict"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_daily_send_cap_holds_within_a_day_and_resets_on_the_next() {
    let dir = ready("outbox");
    let ids: Vec<i64> = (1..=3)
        .map(|i| gig(&dir, "himalayas", &format!("h-{i}")))
        .collect();
    for (i, id) in ids.iter().enumerate() {
        let mut r = call(
            &dir,
            DRAFT,
            json!({"gig_id": id, "text": format!("Draft {i}")}),
        );
        r["settings"]["send_policy"] = json!("immediate");
        r["context"]["now"] = json!(NOW + i64::try_from(i).expect("small"));
        ok(run(&r));
    }
    let outbox = |day: &str| {
        let mut r = call(&dir, OUTBOX, json!({}));
        r["settings"]["daily_send_cap"] = json!("2");
        r["context"]["day"] = json!(day);
        ok(run(&r))
    };
    let first = outbox("2026-12-05");
    assert_eq!(first["cap_left"], json!(2));
    assert_eq!(
        first["items"][0],
        json!({
            "gig_id": ids[0], "platform": "himalayas", "channel": "himalayas_apply_link",
            "url": "https://gigs.example/h-1", "title": "Rust LLM evals h-1", "draft": "Draft 0",
            "extra": {"company_slug": "acme-fict", "job_slug": "h-1"}
        })
    );
    assert_eq!(first["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(first["items"][1]["gig_id"], json!(ids[1]));

    for id in &ids[..2] {
        ok(mark(
            &dir,
            json!({"gig_id": id, "outcome": "sent", "ref": format!("m-{id}")}),
        ));
    }
    let capped = outbox("2026-12-05");
    assert_eq!(capped, json!({"items": [], "cap_left": 0}));

    let next = outbox("2026-12-06");
    assert_eq!(next["cap_left"], json!(2));
    assert_eq!(next["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(next["items"][0]["gig_id"], json!(ids[2]));
    let _ = std::fs::remove_dir_all(&dir);
}
