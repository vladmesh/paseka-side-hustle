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
    assert_eq!(migrated["result"], json!({"from": 0, "to": 1}));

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
    assert_eq!(
        modes,
        vec![
            (
                "freelancer_com".to_owned(),
                "draft_and_link".to_owned(),
                "draft_and_link".to_owned()
            ),
            (
                "himalayas".to_owned(),
                "auto_send".to_owned(),
                "auto_send".to_owned()
            ),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_call_before_migrate_and_an_unbuilt_tool_are_refused_not_crashed() {
    let dir = fresh_store("call");
    let early = run(&call(&dir, "side_hustle_feed", json!({})));
    assert_eq!(early["ok"], json!(false));
    assert_eq!(early["refusal"]["code"], json!("unavailable"));

    run(&request(&dir, "migrate"));
    let later = run(&call(&dir, "side_hustle_feed", json!({})));
    assert_eq!(later["ok"], json!(false));
    assert_eq!(later["type"], json!("response"));
    assert!(
        later["refusal"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("side_hustle_feed")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_line_that_is_not_a_request_is_an_invalid_refusal() {
    let out =
        serde_json::to_value(handle_line("{\"type\":\"nope\"}")).expect("response serializes");
    assert_eq!(out["ok"], json!(false));
    assert_eq!(out["refusal"]["code"], json!("invalid"));
}
