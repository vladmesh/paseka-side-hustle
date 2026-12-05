//! The read side and the platform table on fictional gigs: feed, day and platforms.

mod common;

use std::path::Path;

use common::{NOW, call, ok, on, ready, refusal, run, sql};
use serde_json::{Value, json};

const FEED: &str = "side_hustle_feed";
const DAY: &str = "side_hustle_day";
const PLATFORMS: &str = "side_hustle_platforms";
const DAY_SECONDS: i64 = 86_400;

/// A digest item; `strong` scores above `min_score`, else it scores 0 and is skipped.
fn item(source: &str, id: &str, strong: bool) -> Value {
    let (title, budget) = if strong {
        (format!("Rust LLM evals {id}"), "$60-80/hr")
    } else {
        (format!("Logo design {id}"), "")
    };
    json!({
        "source": source, "id": id, "title": title,
        "url": format!("https://gigs.example/{id}"), "text": "Remote contract.", "budget": budget
    })
}

/// Ingests `items` on `day` at `now`; answers the ingest result.
fn ingest(dir: &Path, items: Value, day: &str, now: i64) -> Value {
    ok(run(&on(
        call(dir, "side_hustle_ingest", json!({ "items": items })),
        day,
        now,
    )))
}

/// The gig id of the digest item `id`.
fn gig_id(dir: &Path, id: &str) -> i64 {
    paseka_plugin_side_hustle::store::open(dir)
        .expect("store opens")
        .query_row("SELECT id FROM gig WHERE external_id = ?1", [id], |r| {
            r.get(0)
        })
        .expect("gig row")
}

fn draft(dir: &Path, id: &str, send_policy: &str, day: &str) -> Value {
    let mut r = on(
        call(
            dir,
            "side_hustle_draft",
            json!({"gig_id": gig_id(dir, id), "text": format!("Draft for {id}.")}),
        ),
        day,
        NOW,
    );
    r["settings"]["send_policy"] = json!(send_policy);
    ok(run(&r))
}

fn feed(dir: &Path, args: Value) -> Vec<Value> {
    ok(run(&call(dir, FEED, args)))["items"]
        .as_array()
        .expect("items[]")
        .clone()
}

/// The digest ids of feed items, in order.
fn ids(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|i| {
            i["url"]
                .as_str()
                .and_then(|u| u.rsplit('/').next())
                .expect("url")
                .to_owned()
        })
        .collect()
}

#[test]
fn the_feed_lists_newest_first_with_filters_a_limit_and_the_latest_draft() {
    let dir = ready("feed-list");
    ingest(
        &dir,
        json!([
            item("himalayas", "h-1", true),
            item("mail:Freelancer", "f-1", true)
        ]),
        "2026-12-04",
        NOW - DAY_SECONDS,
    );
    ingest(
        &dir,
        json!([
            item("himalayas", "h-2", true),
            item("himalayas", "h-3", false)
        ]),
        "2026-12-05",
        NOW,
    );
    draft(&dir, "h-2", "confirm_each", "2026-12-05");

    let all = feed(&dir, json!({}));
    assert_eq!(ids(&all), ["h-3", "h-2", "f-1", "h-1"]);
    assert_eq!(
        all[1],
        json!({
            "gig_id": gig_id(&dir, "h-2"), "day": "2026-12-05", "at": NOW,
            "platform": "himalayas", "title": "Rust LLM evals h-2",
            "text": "Himalayas · Rust LLM evals h-2",
            "detail": "confirm_send · score 9 · https://gigs.example/h-2",
            "url": "https://gigs.example/h-2", "score": 9, "state": "confirm_send",
            "draft": "Draft for h-2.",
        })
    );
    assert_eq!(all[3]["day"], json!("2026-12-04"));
    assert_eq!(all[3]["draft"], Value::Null);
    assert_eq!(all[2]["text"], json!("Freelancer.com · Rust LLM evals f-1"));
    assert_eq!(
        all[0]["detail"],
        json!("skipped · score 0 · https://gigs.example/h-3")
    );

    assert_eq!(ids(&feed(&dir, json!({"state": "skipped"}))), ["h-3"]);
    assert_eq!(
        ids(&feed(&dir, json!({"platform": "freelancer_com"}))),
        ["f-1"]
    );
    assert_eq!(
        ids(&feed(
            &dir,
            json!({"platform": "himalayas", "state": "scored"})
        )),
        ["h-1"]
    );
    assert_eq!(ids(&feed(&dir, json!({"limit": 2}))), ["h-3", "h-2"]);
    assert_eq!(
        refusal(&run(&call(&dir, FEED, json!({"platform": "upwork"})))),
        "not_found"
    );
    for args in [
        json!({"limit": 0}),
        json!({"limit": 201}),
        json!({"state": "archived"}),
    ] {
        assert_eq!(
            refusal(&run(&call(&dir, FEED, args.clone()))),
            "invalid",
            "{args}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_feed_shows_an_unknown_score_as_unknown_never_zero() {
    let dir = ready("feed-unknown-score");
    ingest(
        &dir,
        json!([item("himalayas", "h-1", true)]),
        "2026-12-05",
        NOW,
    );
    sql(&dir, "UPDATE gig SET score = NULL");
    let item = &feed(&dir, json!({}))[0];
    assert_eq!(item["score"], Value::Null);
    assert_eq!(
        item["detail"],
        json!("scored · score unknown · https://gigs.example/h-1")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn day(dir: &Path, args: Value) -> Value {
    ok(run(&call(dir, DAY, args)))
}

/// `(id, value, state)` of each stat.
fn stats(answer: &Value) -> Vec<(String, Value, String)> {
    answer["stats"]
        .as_array()
        .expect("stats[]")
        .iter()
        .map(|s| {
            (
                s["id"].as_str().expect("id").to_owned(),
                s["stat"]["value"].clone(),
                s["stat"]["state"].as_str().expect("state").to_owned(),
            )
        })
        .collect()
}

fn unknown_stats() -> Vec<(String, Value, String)> {
    ["found", "skipped", "sent", "waiting"]
        .iter()
        .map(|id| ((*id).to_owned(), Value::Null, "unknown".to_owned()))
        .collect()
}

#[test]
fn a_day_counts_its_own_changes_and_null_before_the_first_ingest() {
    let dir = ready("day");
    let before_any = day(&dir, json!({}));
    assert_eq!(before_any["found"], Value::Null);
    assert_eq!(stats(&before_any), unknown_stats());

    ingest(
        &dir,
        json!([
            item("himalayas", "h-1", true),
            item("himalayas", "h-2", false)
        ]),
        "2026-12-03",
        NOW - 2 * DAY_SECONDS,
    );
    ingest(
        &dir,
        json!([
            item("mail:Freelancer", "f-1", true),
            item("himalayas", "h-3", true)
        ]),
        "2026-12-05",
        NOW,
    );
    draft(&dir, "h-3", "confirm_each", "2026-12-05");
    draft(&dir, "f-1", "confirm_each", "2026-12-05");
    draft(&dir, "h-1", "immediate", "2026-12-05");
    ok(run(&call(
        &dir,
        "side_hustle_mark",
        json!({"gig_id": gig_id(&dir, "h-1"), "outcome": "sent", "ref": "msg-fict-1"}),
    )));

    let today = day(&dir, json!({}));
    assert_eq!(
        (
            &today["day"],
            &today["found"],
            &today["skipped"],
            &today["sent"],
            &today["waiting"]
        ),
        (
            &json!("2026-12-05"),
            &json!(2),
            &json!(0),
            &json!(1),
            &json!(2)
        )
    );
    assert_eq!(
        today["stats"][2],
        json!({
            "id": "sent", "title": {"en": "Sent"},
            "stat": {"value": 1, "target": {"max": 5}, "state": "under", "unit": ""},
        })
    );
    assert_eq!(
        today["stats"][0]["stat"],
        json!({"value": 2, "target": null, "state": "unknown", "unit": ""})
    );

    let first = day(&dir, json!({"day": "2026-12-03"}));
    assert_eq!(
        (&first["found"], &first["skipped"], &first["sent"]),
        (&json!(2), &json!(1), &json!(0))
    );
    assert_eq!(first["waiting"], Value::Null, "waiting is today's snapshot");

    let quiet = day(&dir, json!({"day": "2026-12-04"}));
    assert_eq!(
        stats(&quiet),
        [
            ("found".to_owned(), json!(0), "unknown".to_owned()),
            ("skipped".to_owned(), json!(0), "unknown".to_owned()),
            ("sent".to_owned(), json!(0), "under".to_owned()),
            ("waiting".to_owned(), Value::Null, "unknown".to_owned()),
        ]
    );

    let earlier = day(&dir, json!({"day": "2026-12-02"}));
    assert_eq!(
        (
            &earlier["found"],
            &earlier["skipped"],
            &earlier["sent"],
            &earlier["waiting"]
        ),
        (&Value::Null, &Value::Null, &Value::Null, &Value::Null)
    );
    assert_eq!(stats(&earlier), unknown_stats());

    assert_eq!(
        refusal(&run(&call(&dir, DAY, json!({"day": "5 Dec"})))),
        "invalid"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn platforms(dir: &Path, args: Value) -> Value {
    run(&call(dir, PLATFORMS, args))
}

/// The platform `key` of a table answer.
fn platform<'a>(answer: &'a Value, key: &str) -> &'a Value {
    answer["items"]
        .as_array()
        .expect("items[]")
        .iter()
        .find(|p| p["key"] == json!(key))
        .expect("platform listed")
}

#[test]
fn platforms_list_every_platform_with_its_rules_and_list_text() {
    let dir = ready("platforms-list");
    let table = ok(platforms(&dir, json!({})));
    let keys: Vec<&str> = table["items"]
        .as_array()
        .expect("items[]")
        .iter()
        .map(|p| p["key"].as_str().expect("key"))
        .collect();
    assert_eq!(keys, ["freelancer_com", "himalayas"]);
    let himalayas = platform(&table, "himalayas");
    assert_eq!(himalayas["text"], json!("Himalayas"));
    assert_eq!(
        himalayas["detail"],
        json!("on · auto_send (max auto_send) · channel himalayas_apply_link")
    );
    assert_eq!(
        (
            &himalayas["mode"],
            &himalayas["max_mode"],
            &himalayas["enabled"],
            &himalayas["tos_url"]
        ),
        (
            &json!("auto_send"),
            &json!("auto_send"),
            &json!(true),
            &json!("https://himalayas.app/terms")
        )
    );
    assert!(
        himalayas["tos_clause"]
            .as_str()
            .is_some_and(|c| c.starts_with("30A"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mode_above_max_mode_is_refused_and_an_unknown_key_is_not_found() {
    let dir = ready("platforms-refuse");
    let out = platforms(
        &dir,
        json!({"set": {"key": "freelancer_com", "mode": "auto_send", "enabled": false}}),
    );
    assert_eq!(refusal(&out), "invalid");
    let freelancer = ok(platforms(&dir, json!({})));
    let freelancer = platform(&freelancer, "freelancer_com");
    assert_eq!(
        (&freelancer["mode"], &freelancer["enabled"]),
        (&json!("draft_and_link"), &json!(true)),
        "a refused set changes nothing"
    );
    assert_eq!(
        refusal(&platforms(
            &dir,
            json!({"set": {"key": "upwork", "enabled": false}})
        )),
        "not_found"
    );
    assert_eq!(
        refusal(&platforms(&dir, json!({"set": {"key": "himalayas"}}))),
        "invalid"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mode_change_applies_to_the_next_draft() {
    let dir = ready("platforms-mode");
    ingest(
        &dir,
        json!([
            item("himalayas", "h-1", true),
            item("himalayas", "h-2", true)
        ]),
        "2026-12-05",
        NOW,
    );
    assert_eq!(
        draft(&dir, "h-1", "confirm_each", "2026-12-05")["gig"]["state"],
        json!("confirm_send")
    );
    let table = ok(platforms(
        &dir,
        json!({"set": {"key": "himalayas", "mode": "draft_and_link"}}),
    ));
    assert_eq!(
        platform(&table, "himalayas")["mode"],
        json!("draft_and_link")
    );
    let drafted = draft(&dir, "h-2", "confirm_each", "2026-12-05");
    assert_eq!(drafted["gig"]["state"], json!("waiting_owner"));
    assert_eq!(drafted["asked"]["options"], json!(["Applied", "Skip"]));
    assert_eq!(
        feed(&dir, json!({"state": "confirm_send"}))[0]["title"],
        json!("Rust LLM evals h-1"),
        "a gig drafted before the change keeps its state"
    );
    let table = ok(platforms(
        &dir,
        json!({"set": {"key": "himalayas", "mode": "auto_send"}}),
    ));
    assert_eq!(platform(&table, "himalayas")["mode"], json!("auto_send"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_disabled_platform_is_skipped_by_ingest_until_it_is_on_again() {
    let dir = ready("platforms-enabled");
    let table = ok(platforms(
        &dir,
        json!({"set": {"key": "freelancer_com", "enabled": false}}),
    ));
    let freelancer = platform(&table, "freelancer_com");
    assert_eq!(freelancer["enabled"], json!(false));
    assert_eq!(
        freelancer["detail"],
        json!("off · draft_and_link (max draft_and_link) · channel none")
    );
    let off = ingest(
        &dir,
        json!([item("mail:Freelancer", "f-1", true)]),
        "2026-12-05",
        NOW,
    );
    assert_eq!(off["added"], json!(0));
    assert_eq!(
        off["skipped"],
        json!([{"source": "mail:Freelancer", "id": "f-1", "why": "platform freelancer_com is off"}])
    );
    ok(platforms(
        &dir,
        json!({"set": {"key": "freelancer_com", "enabled": true}}),
    ));
    let on_again = ingest(
        &dir,
        json!([item("mail:Freelancer", "f-1", true)]),
        "2026-12-05",
        NOW,
    );
    assert_eq!(on_again["added"], json!(1));
    let _ = std::fs::remove_dir_all(&dir);
}
