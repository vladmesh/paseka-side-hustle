//! The owner's word lists and rate on fictional gigs: banned words refuse a draft, keywords
//! score, the stored EUR->USD rate converts an EUR budget, and a sent gig takes no new draft.

mod common;

use common::{
    DAY, answer, call, call_on, draft, ingest, item, new_gig, ok, open_questions, ready, refusal,
    run,
};
use paseka_plugin_side_hustle::store;
use serde_json::json;

const WORDS: &str = "side_hustle_words";
const RATE: &str = "side_hustle_rate";
const DRAFT: &str = "side_hustle_draft";

#[test]
fn a_draft_with_a_banned_word_is_refused_until_it_is_written_again() {
    let dir = ready("words-banned");
    let lists = ok(run(&call(&dir, WORDS, json!({}))));
    assert!(
        lists["banned"]
            .as_array()
            .is_some_and(|b| b.contains(&json!("author of"))),
        "{lists}"
    );
    let lists = ok(run(&call(
        &dir,
        WORDS,
        json!({"ban": ["FictCorp", "  Old  Employer "]}),
    )));
    assert!(
        lists["banned"].as_array().is_some_and(|b| {
            b.contains(&json!("fictcorp")) && b.contains(&json!("old employer"))
        })
    );
    let id = new_gig(&dir, "mail:Freelancer", "f-1");
    for text in [
        "Hello. I am the Author Of a fictional tool.",
        "Hello, I led a team at FICTCORP.",
        "Hello, my old\nemployer was fictional.",
        "Two merged PRs in a fictional repo.",
    ] {
        let out = call_on(
            &dir,
            DRAFT,
            json!({"gig_id": id, "text": text}),
            "confirm_each",
            DAY,
        );
        assert_eq!(refusal(&out), "invalid", "{text}");
    }
    let owner = {
        let mut r = call(
            &dir,
            DRAFT,
            json!({"gig_id": id, "text": "I am the author of it."}),
        );
        r["face"] = json!("client");
        run(&r)
    };
    assert_eq!(
        refusal(&owner),
        "invalid",
        "the rule holds for the owner too"
    );
    assert_eq!(
        ok(call_on(
            &dir,
            DRAFT,
            json!({"gig_id": id, "text": "Hello, a fictional draft from the approved pitch. FictCorpus is fine."}),
            "confirm_each",
            DAY
        ))["gig"]["state"],
        json!("waiting_owner")
    );
    ok(run(&call(&dir, WORDS, json!({"unban": ["fictcorp"]}))));
    ok(call_on(
        &dir,
        DRAFT,
        json!({"gig_id": id, "text": "Hello, at FictCorp."}),
        "confirm_each",
        DAY,
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keywords_change_the_score_and_a_bad_weight_is_invalid() {
    let dir = ready("words-keywords");
    let lists = ok(run(&call(
        &dir,
        WORDS,
        json!({"keywords": {"Fictional Stack": 5, "rust": null}}),
    )));
    let keywords = lists["keywords"].as_array().expect("keywords[]");
    assert!(keywords.contains(&json!({"word": "fictional stack", "weight": 5})));
    assert!(!keywords.iter().any(|k| k["word"] == json!("rust")));
    let out = ingest(
        &dir,
        json!([item("himalayas", "h-1", "Fictional stack in Rust", "", "")]),
        DAY,
        common::NOW,
    );
    assert_eq!(out["need_draft"][0]["score"], json!(5));
    for bad in [
        json!({"keywords": {"x": 11}}),
        json!({"keywords": {"x": "3"}}),
        json!({"ban": [""]}),
    ] {
        assert_eq!(
            refusal(&run(&call(&dir, WORDS, bad.clone()))),
            "invalid",
            "{bad}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_stored_rate_converts_an_eur_budget_and_a_bad_rate_is_invalid() {
    let dir = ready("rate");
    assert_eq!(ok(run(&call(&dir, RATE, json!({}))))["latest"], json!(null));
    let set = ok(run(&call(
        &dir,
        RATE,
        json!({"set": {"eur_usd": "1.08", "day": "2026-12-04", "source": "ECB"}}),
    )));
    assert_eq!(
        set["latest"],
        json!({"day": "2026-12-04", "eur_usd": 1.08, "source": "ECB"})
    );
    for bad in [
        json!({"set": {"eur_usd": 108, "day": "2026-12-04", "source": "ECB"}}),
        json!({"set": {"eur_usd": 1.1, "day": "2026-12-06", "source": "ECB"}}),
        json!({"set": {"eur_usd": 1.1, "day": "4 Dec", "source": "ECB"}}),
        json!({"set": {"eur_usd": 1.1, "day": "2026-12-04", "source": " "}}),
    ] {
        assert_eq!(
            refusal(&run(&call(&dir, RATE, bad.clone()))),
            "invalid",
            "{bad}"
        );
    }
    ingest(
        &dir,
        json!([item(
            "mail:Freelancer",
            "f-eur",
            "Rust evals",
            "",
            "€40-60 EUR/hr"
        )]),
        DAY,
        common::NOW,
    );
    let (kind, min, max): (String, Option<i64>, Option<i64>) = store::open(&dir)
        .expect("store opens")
        .query_row(
            "SELECT pay_kind, pay_min_cents, pay_max_cents FROM gig WHERE external_id = 'f-eur'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("gig row");
    assert_eq!(
        (kind.as_str(), min, max),
        ("hourly", Some(4320), Some(6480))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sent_gig_takes_no_new_draft() {
    let dir = ready("draft-sent");
    let id = new_gig(&dir, "himalayas", "h-1");
    ok(draft(&dir, id, "confirm_each", DAY));
    let asked = open_questions(&dir)[0]["id"].clone();
    ok(answer(&dir, &asked, "Send"));
    ok(run(&call(
        &dir,
        "side_hustle_mark",
        json!({"gig_id": id, "outcome": "sent", "ref": "m-1"}),
    )));
    assert_eq!(refusal(&draft(&dir, id, "confirm_each", DAY)), "conflict");
    let _ = std::fs::remove_dir_all(&dir);
}
