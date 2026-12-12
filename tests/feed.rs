//! The read side and the platform table on fictional gigs: feed, day and platforms.

mod common;

use std::path::Path;

use common::{NOW, call, draft, ingest, ok, ready, refusal, result, run, sql, strong, weak};
use serde_json::{Value, json};

const FEED: &str = "side_hustle_feed";
const DAY_TOOL: &str = "side_hustle_day";
const PLATFORMS: &str = "side_hustle_platforms";
const DAY_SECONDS: i64 = 86_400;

/// The gig id of the digest item `id`.
fn gig_id(dir: &Path, id: &str) -> i64 {
    paseka_plugin_side_hustle::store::open(dir)
        .expect("store opens")
        .query_row("SELECT id FROM gig WHERE external_id = ?1", [id], |r| {
            r.get(0)
        })
        .expect("gig row")
}

/// The digest ids of feed items, in order.
fn ids(items: &Value) -> Vec<String> {
    items
        .as_array()
        .expect("items[]")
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
        json!([strong("himalayas", "h-1"), strong("mail:Freelancer", "f-1")]),
        "2026-12-04",
        NOW - DAY_SECONDS,
    );
    ingest(
        &dir,
        json!([strong("himalayas", "h-2"), weak("himalayas", "h-3")]),
        "2026-12-05",
        NOW,
    );
    ok(draft(
        &dir,
        gig_id(&dir, "h-2"),
        "confirm_each",
        "2026-12-05",
    ));

    let all = result(&dir, FEED, json!({}))["items"].clone();
    assert_eq!(ids(&all), ["h-3", "h-2", "f-1", "h-1"]);
    assert_eq!(
        all[1],
        json!({
            "gig_id": gig_id(&dir, "h-2"), "day": "2026-12-05", "at": NOW,
            "platform": "himalayas", "title": "Rust LLM evals h-2",
            "text": "Himalayas · Rust LLM evals h-2",
            "detail": "confirm_send · score 9 · https://gigs.example/h-2",
            "url": "https://gigs.example/h-2", "score": 9, "state": "confirm_send",
            "draft": "Hello, a fictional draft.",
        })
    );
    assert_eq!(all[3]["day"], json!("2026-12-04"));
    assert_eq!(all[3]["draft"], Value::Null);
    assert_eq!(all[2]["text"], json!("Freelancer.com · Rust LLM evals f-1"));
    assert_eq!(
        all[0]["detail"],
        json!("skipped · score 0 · https://gigs.example/h-3")
    );

    assert_eq!(
        ids(&result(&dir, FEED, json!({"state": "skipped"}))["items"]),
        ["h-3"]
    );
    assert_eq!(
        ids(&result(&dir, FEED, json!({"platform": "freelancer_com"}))["items"]),
        ["f-1"]
    );
    assert_eq!(
        ids(&result(
            &dir,
            FEED,
            json!({"platform": "himalayas", "state": "scored"})
        )["items"]),
        ["h-1"]
    );
    assert_eq!(
        ids(&result(&dir, FEED, json!({"limit": 2}))["items"]),
        ["h-3", "h-2"]
    );
    assert_eq!(
        ids(&result(&dir, FEED, json!({"open": true}))["items"]),
        ["h-2", "f-1", "h-1"],
        "the open feed leaves the skipped gig out"
    );
    assert_eq!(
        refusal(&run(&call(
            &dir,
            FEED,
            json!({"platform": "no_such_platform"})
        ))),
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
    ingest(&dir, json!([strong("himalayas", "h-1")]), "2026-12-05", NOW);
    sql(&dir, "UPDATE gig SET score = NULL");
    let item = &result(&dir, FEED, json!({}))["items"][0];
    assert_eq!(item["score"], Value::Null);
    assert_eq!(
        item["detail"],
        json!("scored · score unknown · https://gigs.example/h-1")
    );
    let _ = std::fs::remove_dir_all(&dir);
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

/// The host's run of the `evening = true` schedule: `side_hustle_day` with face `host` and
/// `{"day": <the logical day>}` (C12 `Schedule.evening`), in `lang`.
fn evening_run(dir: &Path, lang: &str) -> Value {
    let mut r = call(dir, DAY_TOOL, json!({"day": common::DAY}));
    r["face"] = json!("host");
    r["context"]["lang"] = json!(lang);
    run(&r)
}

#[test]
fn the_evening_run_gives_one_notify_and_no_other_call_does() {
    let dir = ready("evening");
    let before_any = evening_run(&dir, "en");
    assert_eq!(before_any["ok"], json!(true), "{before_any}");
    assert_eq!(
        before_any.get("events"),
        None,
        "a day with no record gives no block"
    );

    ingest(
        &dir,
        json!([strong("himalayas", "h-1"), weak("himalayas", "h-2")]),
        common::DAY,
        NOW,
    );
    ok(draft(
        &dir,
        gig_id(&dir, "h-1"),
        "confirm_each",
        common::DAY,
    ));

    let by_agent = run(&call(&dir, DAY_TOOL, json!({"day": common::DAY})));
    assert_eq!(by_agent.get("events"), None, "an agent's call wakes nobody");

    let en = evening_run(&dir, "en");
    assert_eq!(en["result"], by_agent["result"], "the same answer");
    assert_eq!(
        en["events"],
        json!([{
            "name": "notify",
            "payload": {"text": "2 found, 1 skipped, 0 of 5 sent, 1 waiting for your tap."}
        }])
    );
    let ru = evening_run(&dir, "ru");
    assert_eq!(
        ru["events"],
        json!([{
            "name": "notify",
            "payload": {"text": "Найдено 2, пропущено 1, отправлено 0 из 5, ждут вашего нажатия 1."}
        }])
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_day_counts_its_own_changes_and_null_before_the_first_ingest() {
    let dir = ready("day");
    let before_any = result(&dir, DAY_TOOL, json!({}));
    assert_eq!(before_any["found"], Value::Null);
    assert_eq!(stats(&before_any), unknown_stats());

    ingest(
        &dir,
        json!([strong("himalayas", "h-1"), weak("himalayas", "h-2")]),
        "2026-12-03",
        NOW - 2 * DAY_SECONDS,
    );
    ingest(
        &dir,
        json!([strong("mail:Freelancer", "f-1"), strong("himalayas", "h-3")]),
        "2026-12-05",
        NOW,
    );
    ok(draft(
        &dir,
        gig_id(&dir, "h-3"),
        "confirm_each",
        "2026-12-05",
    ));
    ok(draft(
        &dir,
        gig_id(&dir, "f-1"),
        "confirm_each",
        "2026-12-05",
    ));
    ok(draft(&dir, gig_id(&dir, "h-1"), "immediate", "2026-12-05"));
    ok(run(&call(
        &dir,
        "side_hustle_mark",
        json!({"gig_id": gig_id(&dir, "h-1"), "outcome": "sent", "ref": "msg-fict-1"}),
    )));

    let today = result(&dir, DAY_TOOL, json!({}));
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
            "id": "sent", "title": {"en": "Sent", "ru": "Отправлено"},
            "stat": {"value": 1, "target": {"max": 5}, "state": "under", "unit": ""},
        })
    );
    assert_eq!(
        today["stats"][0]["stat"],
        json!({"value": 2, "target": null, "state": "unknown", "unit": ""})
    );

    let first = result(&dir, DAY_TOOL, json!({"day": "2026-12-03"}));
    assert_eq!(
        (&first["found"], &first["skipped"], &first["sent"]),
        (&json!(2), &json!(1), &json!(0))
    );
    assert_eq!(first["waiting"], Value::Null, "waiting is today's snapshot");

    let quiet = result(&dir, DAY_TOOL, json!({"day": "2026-12-04"}));
    assert_eq!(
        stats(&quiet),
        [
            ("found".to_owned(), json!(0), "unknown".to_owned()),
            ("skipped".to_owned(), json!(0), "unknown".to_owned()),
            ("sent".to_owned(), json!(0), "under".to_owned()),
            ("waiting".to_owned(), Value::Null, "unknown".to_owned()),
        ]
    );

    let earlier = result(&dir, DAY_TOOL, json!({"day": "2026-12-02"}));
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
        refusal(&run(&call(&dir, DAY_TOOL, json!({"day": "5 Dec"})))),
        "invalid"
    );
    let _ = std::fs::remove_dir_all(&dir);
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
    let table = ok(run(&call(&dir, PLATFORMS, json!({}))));
    let keys: Vec<&str> = table["items"]
        .as_array()
        .expect("items[]")
        .iter()
        .map(|p| p["key"].as_str().expect("key"))
        .collect();
    assert_eq!(keys.len(), 16, "{keys:?}");
    assert!(keys.contains(&"freelancer_com") && keys.contains(&"himalayas"));
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted, "by key");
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
    let out = run(&call(
        &dir,
        PLATFORMS,
        json!({"set": {"key": "freelancer_com", "mode": "auto_send", "enabled": false}}),
    ));
    assert_eq!(refusal(&out), "invalid");
    let freelancer = ok(run(&call(&dir, PLATFORMS, json!({}))));
    let freelancer = platform(&freelancer, "freelancer_com");
    assert_eq!(
        (&freelancer["mode"], &freelancer["enabled"]),
        (&json!("draft_and_link"), &json!(true)),
        "a refused set changes nothing"
    );
    assert_eq!(
        refusal(&run(&call(
            &dir,
            PLATFORMS,
            json!({"set": {"key": "no_such_platform", "enabled": false}})
        ))),
        "not_found"
    );
    assert_eq!(
        refusal(&run(&call(
            &dir,
            PLATFORMS,
            json!({"set": {"key": "himalayas"}})
        ))),
        "invalid"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mode_change_applies_to_the_next_draft() {
    let dir = ready("platforms-mode");
    ingest(
        &dir,
        json!([strong("himalayas", "h-1"), strong("himalayas", "h-2")]),
        "2026-12-05",
        NOW,
    );
    assert_eq!(
        ok(draft(
            &dir,
            gig_id(&dir, "h-1"),
            "confirm_each",
            "2026-12-05"
        ))["gig"]["state"],
        json!("confirm_send")
    );
    let table = ok(run(&call(
        &dir,
        PLATFORMS,
        json!({"set": {"key": "himalayas", "mode": "draft_and_link"}}),
    )));
    assert_eq!(
        platform(&table, "himalayas")["mode"],
        json!("draft_and_link")
    );
    let drafted = ok(draft(
        &dir,
        gig_id(&dir, "h-2"),
        "confirm_each",
        "2026-12-05",
    ));
    assert_eq!(drafted["gig"]["state"], json!("waiting_owner"));
    assert_eq!(drafted["asked"]["options"], json!(["Applied", "Skip"]));
    assert_eq!(
        result(&dir, FEED, json!({"state": "confirm_send"}))["items"][0]["title"],
        json!("Rust LLM evals h-1"),
        "a gig drafted before the change keeps its state"
    );
    let table = ok(run(&call(
        &dir,
        PLATFORMS,
        json!({"set": {"key": "himalayas", "mode": "auto_send"}}),
    )));
    assert_eq!(platform(&table, "himalayas")["mode"], json!("auto_send"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_disabled_platform_is_skipped_by_ingest_until_it_is_on_again() {
    let dir = ready("platforms-enabled");
    let table = ok(run(&call(
        &dir,
        PLATFORMS,
        json!({"set": {"key": "freelancer_com", "enabled": false}}),
    )));
    let freelancer = platform(&table, "freelancer_com");
    assert_eq!(freelancer["enabled"], json!(false));
    assert_eq!(
        freelancer["detail"],
        json!("off · draft_and_link (max draft_and_link) · channel none")
    );
    let off = ingest(
        &dir,
        json!([strong("mail:Freelancer", "f-1")]),
        "2026-12-05",
        NOW,
    );
    assert_eq!(off["added"], json!(0));
    assert_eq!(
        off["skipped"],
        json!([{"source": "mail:Freelancer", "id": "f-1", "why": "platform freelancer_com is off"}])
    );
    ok(run(&call(
        &dir,
        PLATFORMS,
        json!({"set": {"key": "freelancer_com", "enabled": true}}),
    )));
    let on_again = ingest(
        &dir,
        json!([strong("mail:Freelancer", "f-1")]),
        "2026-12-05",
        NOW,
    );
    assert_eq!(on_again["added"], json!(1));
    let _ = std::fs::remove_dir_all(&dir);
}
