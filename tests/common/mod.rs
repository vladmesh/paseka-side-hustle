//! Synthetic C12 requests against a fresh store in the temp directory.

// Each test crate compiles this module and uses only part of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use paseka_plugin_side_hustle::{handle_line, store};
use serde_json::{Value, json};

/// The time of every synthetic request, Unix seconds.
pub const NOW: i64 = 1_796_500_000;

/// The logical day of every synthetic request.
pub const DAY: &str = "2026-12-05";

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
            "day": DAY, "now": NOW, "tz": "Europe/Berlin",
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

/// An agent's call of `tool` with `send_policy` set on the logical day `day`; answers the response.
pub fn call_on(dir: &Path, tool: &str, args: Value, send_policy: &str, day: &str) -> Value {
    let mut r = on(call(dir, tool, args), day, NOW);
    r["settings"]["send_policy"] = json!(send_policy);
    run(&r)
}

/// The result of an agent's successful call of `tool` with `args`.
pub fn result(dir: &Path, tool: &str, args: Value) -> Value {
    ok(run(&call(dir, tool, args)))
}

/// A fictional digest item.
pub fn item(source: &str, id: &str, title: &str, text: &str, budget: &str) -> Value {
    json!({
        "source": source, "id": id, "title": title,
        "url": format!("https://gigs.example/{id}"), "text": text, "budget": budget
    })
}

/// A digest item that scores 9, above the default `min_score`, with Himalayas' `extra`.
pub fn strong(source: &str, id: &str) -> Value {
    let mut one = item(
        source,
        id,
        &format!("Rust LLM evals {id}"),
        "Remote contract.",
        "$60-80/hr",
    );
    one["extra"] = json!({"company_slug": "acme-fict", "job_slug": id});
    one
}

/// A digest item that scores 0 and is skipped.
pub fn weak(source: &str, id: &str) -> Value {
    item(
        source,
        id,
        &format!("Logo design {id}"),
        "Remote contract.",
        "",
    )
}

/// Ingests `items` on the logical day `day` at `now`; answers the result.
pub fn ingest(dir: &Path, items: Value, day: &str, now: i64) -> Value {
    ok(run(&on(
        call(dir, "side_hustle_ingest", json!({ "items": items })),
        day,
        now,
    )))
}

/// Ingests one strong item of `source`; answers its gig id.
pub fn new_gig(dir: &Path, source: &str, id: &str) -> i64 {
    ingest(dir, json!([strong(source, id)]), DAY, NOW)["need_draft"][0]["gig_id"]
        .as_i64()
        .expect("a gig that needs a draft")
}

/// Drafts `gig` with a fictional text under `send_policy` on `day`; answers the response.
pub fn draft(dir: &Path, gig: i64, send_policy: &str, day: &str) -> Value {
    call_on(
        dir,
        "side_hustle_draft",
        json!({"gig_id": gig, "text": "Hello, a fictional draft."}),
        send_policy,
        day,
    )
}

/// The open questions of «Ждёт вас».
pub fn open_questions(dir: &Path) -> Vec<Value> {
    result(dir, "side_hustle_waiting", json!({}))["open"]
        .as_array()
        .expect("open[]")
        .clone()
}

/// Answers question `id` with `option`; answers the response.
pub fn answer(dir: &Path, id: &Value, option: &str) -> Value {
    run(&call(
        dir,
        "side_hustle_waiting",
        json!({"answer": {"id": id, "option": option}}),
    ))
}

/// The fictional gold of the eval scenario `name`, `package/evals/<name>/<name>.json`.
pub fn gold(name: &str) -> Value {
    let path = package()
        .join("evals")
        .join(name)
        .join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).expect("gold file reads");
    serde_json::from_str(&text).expect("gold file is JSON")
}
