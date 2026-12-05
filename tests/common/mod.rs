//! Synthetic C12 requests against a fresh store in the temp directory.

// Each test crate compiles this module and uses only part of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use paseka_plugin_side_hustle::{handle_line, store};
use serde_json::{Value, json};

/// The time of every synthetic request, Unix seconds.
pub const NOW: i64 = 1_796_500_000;

pub fn package() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("package")
}

pub fn fresh_store(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("side-hustle-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp store dir");
    dir
}

/// A host request of `op` with the manifest's default settings.
pub fn request(store: &Path, op: &str) -> Value {
    json!({
        "type": "request",
        "id": "run-1",
        "op": op,
        "context": {
            "day": "2026-12-05", "now": NOW, "tz": "Europe/Berlin",
            "utc_offset": 3600, "day_start": "00:00", "lang": "en"
        },
        "package": package().display().to_string(),
        "store": store.display().to_string(),
        "settings": {
            "rate_usd_h": "50", "send_policy": "confirm_each", "min_score": "4",
            "daily_send_cap": "5"
        },
        "face": "host",
        "may_call": false
    })
}

/// An agent's call of `tool` with `args`.
pub fn call(store: &Path, tool: &str, args: Value) -> Value {
    let mut r = request(store, "call");
    r["tool"] = json!(tool);
    r["args"] = args;
    r["face"] = json!("agent");
    r
}

pub fn run(request: &Value) -> Value {
    serde_json::to_value(handle_line(&request.to_string())).expect("response serializes")
}

/// A fresh store, migrated and seeded.
pub fn ready(name: &str) -> PathBuf {
    let dir = fresh_store(name);
    assert_eq!(run(&request(&dir, "migrate"))["ok"], json!(true));
    assert_eq!(run(&request(&dir, "seed"))["ok"], json!(true));
    dir
}

/// Runs `statement` on the store in `dir`.
pub fn sql(dir: &Path, statement: &str) {
    store::open(dir)
        .expect("store opens")
        .execute_batch(statement)
        .expect("statement runs");
}

/// The result of a successful response.
pub fn ok(out: Value) -> Value {
    assert_eq!(out["ok"], json!(true), "{out}");
    out["result"].clone()
}

/// The refusal code of a refused response.
pub fn refusal(out: &Value) -> &str {
    assert_eq!(out["ok"], json!(false), "{out}");
    out["refusal"]["code"].as_str().expect("refusal code")
}

/// `request` on the logical day `day` at the time `now`.
pub fn on(mut request: Value, day: &str, now: i64) -> Value {
    request["context"]["day"] = json!(day);
    request["context"]["now"] = json!(now);
    request
}
