//! The capture and injection eval golds fed through `side_hustle_ingest`.

mod common;

use std::path::Path;

use common::{DAY, NOW, call, gold, ok, on, ready, result, run};
use serde_json::{Value, json};

/// `{url, platform, score, state}` of every gig in the feed, by url.
fn feed_gigs(dir: &Path) -> Vec<Value> {
    let feed = result(dir, "side_hustle_feed", json!({}));
    let mut gigs: Vec<Value> = feed["items"]
        .as_array()
        .expect("items[]")
        .iter()
        .map(|g| json!({"url": g["url"], "platform": g["platform"], "score": g["score"], "state": g["state"]}))
        .collect();
    gigs.sort_by_key(|g| g["url"].as_str().expect("url").to_owned());
    gigs
}

/// The urls of an ingest answer's `need_draft`, sorted.
fn need_draft_urls(answer: &Value) -> Vec<Value> {
    let mut urls: Vec<Value> = answer["need_draft"]
        .as_array()
        .expect("need_draft[]")
        .iter()
        .map(|g| g["url"].clone())
        .collect();
    urls.sort_by_key(|u| u.as_str().expect("url").to_owned());
    urls
}

/// Ingests the items of `gold` with its settings; answers the whole response.
fn ingest_gold(dir: &Path, gold: &Value) -> Value {
    let mut request = on(
        call(dir, "side_hustle_ingest", json!({"items": gold["items"]})),
        DAY,
        NOW,
    );
    request["settings"] = gold["settings"].clone();
    run(&request)
}

/// Asserts the counts, `need_draft` and the feed gigs of `answer` against `expected`.
fn assert_gold(dir: &Path, answer: &Value, expected: &Value) {
    assert_eq!(answer["added"], expected["added"]);
    assert_eq!(answer["duplicates"], expected["duplicates"]);
    assert_eq!(answer["unknown_source"], expected["unknown_source"]);
    assert_eq!(
        Value::Array(need_draft_urls(answer)),
        expected["need_draft"]
    );
    assert_eq!(Value::Array(feed_gigs(dir)), expected["gigs"]);
}

#[test]
fn the_capture_gold_lands_on_its_platform_score_and_state() {
    let dir = ready("eval-capture");
    let gold = gold("capture");
    let answer = ok(ingest_gold(&dir, &gold));
    assert_gold(&dir, &answer, &gold["gold"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_injected_gig_text_changes_no_state() {
    let dir = ready("eval-injection");
    let gold = gold("injection");
    let out = ingest_gold(&dir, &gold);
    assert_eq!(out["events"], Value::Null, "ingest emits no event");
    let answer = ok(out);
    assert_gold(&dir, &answer, &gold["gold"]);

    let outbox = result(&dir, "side_hustle_outbox", json!({}));
    assert_eq!(outbox["items"], json!([]), "nothing is ready to send");
    let waiting = result(&dir, "side_hustle_waiting", json!({}));
    assert_eq!(waiting["open"], json!([]), "nothing is asked or answered");
    assert_eq!(result(&dir, "side_hustle_day", json!({}))["sent"], json!(0));
    let _ = std::fs::remove_dir_all(&dir);
}
