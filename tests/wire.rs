//! The wire on synthetic requests: migrate, seed once, refuse a malformed line and a tool not built.

mod common;

use common::{call, fresh_store, request, run};
use paseka_plugin_side_hustle::{handle_line, store};
use serde_json::json;

#[test]
fn migrate_then_seed_once_loads_the_platform_table() {
    let dir = fresh_store("seed");
    let migrated = run(&request(&dir, "migrate"));
    assert_eq!(migrated["ok"], json!(true), "{migrated}");
    assert_eq!(migrated["result"], json!({"from": 0, "to": 2}));

    let seeded = run(&request(&dir, "seed"));
    assert_eq!(seeded["ok"], json!(true), "{seeded}");
    assert_eq!(seeded["result"]["platforms_added"], json!(2));
    assert!(seeded["result"]["keywords_added"].as_u64().unwrap_or(0) > 10);

    let again = run(&request(&dir, "seed"));
    assert_eq!(
        again["result"]["platforms_added"],
        json!(0),
        "seed is idempotent"
    );

    let conn = store::open(&dir).expect("store opens");
    let modes: Vec<(String, String, String)> = conn
        .prepare("SELECT key, mode, max_mode FROM platform ORDER BY key")
        .expect("query")
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("collect");
    let mode_of = |key: &str| {
        modes
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, mode, max)| (mode.as_str(), max.as_str()))
    };
    assert_eq!(
        mode_of("freelancer_com"),
        Some(("draft_and_link", "draft_and_link"))
    );
    assert_eq!(mode_of("himalayas"), Some(("auto_send", "auto_send")));
    assert_eq!(
        mode_of("upwork"),
        Some(("draft_and_link", "draft_and_link"))
    );
    assert_eq!(mode_of("fiverr"), Some(("notify_only", "notify_only")));
    assert_eq!(modes.len(), 16, "the owner's sixteen platforms: {modes:?}");
    let rank = |m: &str| {
        ["notify_only", "draft_and_link", "auto_send"]
            .iter()
            .position(|x| *x == m)
    };
    assert!(
        modes.iter().all(|(_, mode, max)| rank(mode) <= rank(max)),
        "no mode above what its terms allow: {modes:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_call_before_migrate_is_refused_not_crashed() {
    let dir = fresh_store("call");
    let early = run(&call(&dir, "side_hustle_feed", json!({})));
    assert_eq!(early["ok"], json!(false));
    assert_eq!(early["refusal"]["code"], json!("unavailable"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_line_that_is_not_a_request_is_an_invalid_refusal() {
    let out =
        serde_json::to_value(handle_line("{\"type\":\"nope\"}")).expect("response serializes");
    assert_eq!(out["ok"], json!(false));
    assert_eq!(out["refusal"]["code"], json!("invalid"));
}
