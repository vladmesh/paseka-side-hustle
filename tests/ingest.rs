//! `side_hustle_ingest` and the tool dispatch on fictional digest items.

mod common;

use std::path::Path;

use common::{NOW, call, fresh_store, ok, ready, refusal, run, sql};
use paseka_plugin_side_hustle::store;
use serde_json::{Value, json};

const INGEST: &str = "side_hustle_ingest";

fn ingest(dir: &Path, items: Value) -> Value {
    ok(run(&call(dir, INGEST, json!({ "items": items }))))
}

fn item(source: &str, id: &str, title: &str, text: &str, budget: &str) -> Value {
    json!({
        "source": source, "id": id, "title": title,
        "url": format!("https://gigs.example/{id}"), "text": text, "budget": budget
    })
}

/// `(from_state, to_state, why, at)` of a gig's events, oldest first.
fn events(dir: &Path, platform: &str, id: &str) -> Vec<(Option<String>, String, String, i64)> {
    store::open(dir)
        .expect("store opens")
        .prepare(
            "SELECT e.from_state, e.to_state, e.why, e.at FROM gig_event e
               JOIN gig g ON g.id = e.gig_id
              WHERE g.platform = ?1 AND g.external_id = ?2 ORDER BY e.id",
        )
        .expect("query")
        .query_map([platform, id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("collect")
}

/// `(state, pay_kind, pay_min_cents, pay_max_cents)` of a gig.
fn gig(dir: &Path, platform: &str, id: &str) -> (String, String, Option<i64>, Option<i64>) {
    store::open(dir)
        .expect("store opens")
        .query_row(
            "SELECT state, pay_kind, pay_min_cents, pay_max_cents FROM gig
              WHERE platform = ?1 AND external_id = ?2",
            [platform, id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("gig row")
}

#[test]
fn a_tool_outside_the_manifest_is_unknown_tool() {
    let dir = ready("unknown-tool");
    let out = run(&call(&dir, "side_hustle_launch", json!({})));
    assert_eq!(refusal(&out), "unknown_tool");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ingest_before_migrate_is_unavailable() {
    let dir = fresh_store("ingest-early");
    let out = run(&call(&dir, INGEST, json!({"items": []})));
    assert_eq!(refusal(&out), "unavailable");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arguments_outside_the_input_schema_are_invalid() {
    let dir = ready("invalid");
    let one = item("himalayas", "h-1", "Rust tool", "", "");
    let too_many: Vec<Value> = (0..201)
        .map(|i| item("himalayas", &format!("h-{i}"), "Rust tool", "", ""))
        .collect();
    let no_url = json!([{"source": "himalayas", "id": "h-2", "title": "Rust tool"}]);
    for args in [
        json!({}),
        json!({ "items": too_many }),
        json!({ "items": no_url }),
        json!({ "items": [one], "eur_usd": 0 }),
        json!({ "items": [], "since": "yesterday" }),
    ] {
        let out = run(&call(&dir, INGEST, args.clone()));
        assert_eq!(refusal(&out), "invalid", "{args}");
    }
    let count: i64 = store::open(&dir)
        .expect("store opens")
        .query_row("SELECT count(*) FROM gig", [], |r| r.get(0))
        .expect("count");
    assert_eq!(count, 0, "a refused call stores nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn posted_and_extra_outside_their_types_are_invalid() {
    let dir = ready("posted-extra");
    let with = |field: &str, value: Value| {
        let mut one = item("himalayas", "h-1", "Rust tool", "", "");
        one[field] = value;
        json!({ "items": [one] })
    };
    for args in [
        with("posted", json!(true)),
        with("posted", json!([1_796_500_000])),
        with("posted", json!({"at": "2026-12-01"})),
        with("extra", json!(null)),
        with("extra", json!("acme-fict")),
        with("extra", json!(["acme-fict"])),
    ] {
        let out = run(&call(&dir, INGEST, args.clone()));
        assert_eq!(refusal(&out), "invalid", "{args}");
    }
    for posted in [
        json!(null),
        json!(1_796_500_000),
        json!("2026-12-01T09:30:00Z"),
    ] {
        let out = run(&call(&dir, INGEST, with("posted", posted.clone())));
        assert_eq!(out["ok"], json!(true), "posted {posted}: {out}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_malformed_setting_is_invalid() {
    let dir = ready("settings");
    for (key, value) in [("rate_usd_h", "fifty"), ("min_score", "4.5")] {
        let mut r = call(
            &dir,
            INGEST,
            json!({"items": [item("himalayas", "h-1", "Rust tool", "", "")]}),
        );
        r["settings"][key] = json!(value);
        assert_eq!(refusal(&run(&r)), "invalid", "{key} = {value}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ingest_scores_skips_dedupes_and_lists_unknown_sources() {
    let dir = ready("feed");
    let strong = item(
        "himalayas",
        "h-100",
        "Rust backend for an LLM evals harness",
        "Contract work, remote.",
        "$60-80/hr",
    );
    let result = ingest(
        &dir,
        json!([
            strong,
            item(
                "mail:Freelancer",
                "f-200",
                "Python script fixes",
                "Small tasks.",
                "$20-30/hr"
            ),
            item("mail:Elsewhere", "e-1", "Anything", "", ""),
            item(
                "himalayas",
                "h-300",
                "Pythonic trust tooling",
                "AI\nAGENT work",
                ""
            ),
            item("himalayas", "h-400", "Claude MCP server", "", "$2k-3k"),
            item("mail:Elsewhere", "e-2", "Anything else", "", ""),
            strong,
        ]),
    );

    assert_eq!(result["added"], json!(4));
    assert_eq!(result["duplicates"], json!(1));
    assert_eq!(result["unknown_source"], json!(["mail:Elsewhere"]));
    assert_eq!(
        result["skipped"],
        json!([
            {"source": "mail:Freelancer", "id": "f-200",
             "why": "score -1: python +2; hourly max $30/h below rate $50/h -3; below min_score 4"},
            {"source": "himalayas", "id": "h-300",
             "why": "score 3: ai agent +3; below min_score 4"},
        ])
    );
    let need_draft = result["need_draft"].as_array().expect("need_draft");
    assert_eq!(need_draft.len(), 2);
    assert_eq!(need_draft[0]["platform"], json!("himalayas"));
    assert_eq!(
        need_draft[0]["title"],
        json!("Rust backend for an LLM evals harness")
    );
    assert_eq!(need_draft[0]["url"], json!("https://gigs.example/h-100"));
    assert_eq!(need_draft[0]["mode"], json!("auto_send"));
    assert_eq!(need_draft[0]["score"], json!(10));
    assert_eq!(
        need_draft[0]["score_reasons"],
        json!([
            "backend +1",
            "evals +3",
            "llm +3",
            "rust +2",
            "hourly max $80/h at or above rate $50/h +1"
        ])
    );
    assert_eq!(need_draft[1]["score"], json!(5), "fixed pay adds nothing");
    assert_eq!(
        need_draft[1]["score_reasons"],
        json!(["claude +3", "mcp +2"])
    );
    assert!(need_draft[0]["gig_id"].as_i64().is_some_and(|id| id > 0));

    assert_eq!(
        gig(&dir, "himalayas", "h-400"),
        (
            "scored".to_owned(),
            "fixed".to_owned(),
            Some(200_000),
            Some(300_000)
        )
    );
    assert_eq!(
        events(&dir, "himalayas", "h-100"),
        vec![
            (None, "found".to_owned(), "from himalayas".to_owned(), NOW),
            (
                Some("found".to_owned()),
                "scored".to_owned(),
                "score 10: backend +1; evals +3; llm +3; rust +2; \
                 hourly max $80/h at or above rate $50/h +1"
                    .to_owned(),
                NOW
            ),
        ]
    );
    let skipped = events(&dir, "freelancer_com", "f-200");
    assert_eq!(skipped.len(), 3);
    assert_eq!(
        skipped[2],
        (
            Some("scored".to_owned()),
            "skipped".to_owned(),
            "score -1: python +2; hourly max $30/h below rate $50/h -3; below min_score 4"
                .to_owned(),
            NOW
        )
    );
    assert_eq!(gig(&dir, "freelancer_com", "f-200").0, "skipped");

    let again = ingest(
        &dir,
        json!([item(
            "mail:Himalayas",
            "h-100",
            "Rust backend, reposted",
            "",
            "$10/hr"
        )]),
    );
    assert_eq!(again["added"], json!(0));
    assert_eq!(again["duplicates"], json!(1));
    assert_eq!(again["need_draft"], json!([]));
    assert_eq!(
        events(&dir, "himalayas", "h-100").len(),
        2,
        "a duplicate changes nothing"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_disabled_platform_skips_and_notify_only_needs_no_draft() {
    let dir = ready("modes");
    sql(
        &dir,
        "UPDATE platform SET enabled = 0 WHERE key = 'freelancer_com';
         UPDATE platform SET mode = 'notify_only' WHERE key = 'himalayas';",
    );
    let result = ingest(
        &dir,
        json!([
            item(
                "mail:Freelancer",
                "f-1",
                "Rust and Python agent",
                "",
                "$90/hr"
            ),
            item(
                "himalayas",
                "h-1",
                "Rust and Python LLM agent",
                "",
                "$90/hr"
            ),
        ]),
    );
    assert_eq!(result["added"], json!(1));
    assert_eq!(
        result["skipped"],
        json!([{"source": "mail:Freelancer", "id": "f-1", "why": "platform freelancer_com is off"}])
    );
    assert_eq!(result["need_draft"], json!([]));
    assert_eq!(gig(&dir, "himalayas", "h-1").0, "scored");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_eur_budget_converts_only_with_the_calls_rate() {
    let dir = ready("eur");
    ingest(&dir, json!([item("himalayas", "h-1", "Rust", "", "€90/h")]));
    let with_rate = run(&call(
        &dir,
        INGEST,
        json!({"items": [item("himalayas", "h-2", "Rust", "", "€90/h")], "eur_usd": 1.1}),
    ));
    assert_eq!(with_rate["ok"], json!(true), "{with_rate}");
    assert_eq!(
        gig(&dir, "himalayas", "h-1"),
        ("skipped".to_owned(), "unknown".to_owned(), None, None)
    );
    assert_eq!(
        gig(&dir, "himalayas", "h-2"),
        (
            "skipped".to_owned(),
            "hourly".to_owned(),
            Some(9_900),
            Some(9_900)
        )
    );
    let _ = std::fs::remove_dir_all(&dir);
}
