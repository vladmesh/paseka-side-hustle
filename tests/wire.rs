//! The skeleton's wire on synthetic requests: migrate, seed once, refuse unknown work.

use std::path::{Path, PathBuf};

use paseka_plugin_side_hustle::{handle_line, store};
use serde_json::{Value, json};

fn package() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("package")
}

fn fresh_store(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("side-hustle-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp store dir");
    dir
}

fn request(store: &Path, op: &str, tool: Option<&str>) -> String {
    let mut r = json!({
        "type": "request",
        "id": "run-1",
        "op": op,
        "context": {
            "day": "2026-12-05", "now": 1_796_500_000, "tz": "Europe/Berlin",
            "utc_offset": 3600, "day_start": "00:00", "lang": "en"
        },
        "package": package().display().to_string(),
        "store": store.display().to_string(),
        "settings": {"rate_usd_h": "50", "send_policy": "confirm_each"},
        "face": "host",
        "may_call": false
    });
    if let Some(tool) = tool {
        r["tool"] = json!(tool);
        r["args"] = json!({});
        r["face"] = json!("agent");
    }
    r.to_string()
}

fn run(line: &str) -> Value {
    serde_json::to_value(handle_line(line)).expect("response serializes")
}

#[test]
fn migrate_then_seed_once_loads_the_platform_table() {
    let dir = fresh_store("seed");
    let migrated = run(&request(&dir, "migrate", None));
    assert_eq!(migrated["ok"], json!(true), "{migrated}");
    assert_eq!(migrated["result"], json!({"from": 0, "to": 1}));

    let seeded = run(&request(&dir, "seed", None));
    assert_eq!(seeded["ok"], json!(true), "{seeded}");
    assert_eq!(seeded["result"]["platforms_added"], json!(2));
    assert!(seeded["result"]["keywords_added"].as_u64().unwrap_or(0) > 10);

    let again = run(&request(&dir, "seed", None));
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
    let early = run(&request(&dir, "call", Some("side_hustle_feed")));
    assert_eq!(early["ok"], json!(false));
    assert_eq!(early["refusal"]["code"], json!("unavailable"));

    run(&request(&dir, "migrate", None));
    let later = run(&request(&dir, "call", Some("side_hustle_feed")));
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
    let out = run("{\"type\":\"nope\"}");
    assert_eq!(out["ok"], json!(false));
    assert_eq!(out["refusal"]["code"], json!("invalid"));
}
