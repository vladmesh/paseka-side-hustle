//! The platform cards on fictional platforms: ranking (urgent first), the card's lines, the
//! archive apart, and the refusals of a malformed card.

mod common;

use common::{DAY, call, ok, ready, refusal, run};
use serde_json::{Value, json};

const PROFILES: &str = "side_hustle_profiles";

fn card(key: &str, title: &str, status: &str, blockers: Value) -> Value {
    json!({
        "key": key, "title": title, "status": status,
        "url": format!("https://platform.example/{key}"),
        "blockers": blockers, "checked_at": "2026-12-04T10:00:00Z",
    })
}

fn keys(answer: &Value) -> Vec<String> {
    answer["items"]
        .as_array()
        .expect("items[]")
        .iter()
        .map(|i| i["key"].as_str().expect("key").to_owned())
        .collect()
}

fn item<'a>(answer: &'a Value, key: &str) -> &'a Value {
    answer["items"]
        .as_array()
        .expect("items[]")
        .iter()
        .find(|i| i["key"] == json!(key))
        .expect("card listed")
}

fn put(dir: &std::path::Path, cards: Value) -> Value {
    ok(run(&call(dir, PROFILES, json!({ "put": cards }))))
}

#[test]
fn cards_rank_due_soon_then_blocked_then_owner_steps_and_the_archive_stays_apart() {
    let dir = ready("cards-rank");
    let mut due = card(
        "fict_due",
        "Fict Due",
        "active",
        json!([{"what": "ID check", "action": "upload a passport", "due": "2026-12-14",
                "owner": true, "url": "https://platform.example/id"}]),
    );
    due["checklist"] = json!([
        {"label": "bio", "kind": "profile", "done": true},
        {"label": "photo", "kind": "profile", "done": false},
        {"label": "email", "kind": "check", "done": true},
        {"label": "identity", "kind": "check", "done": false},
        {"label": "gig live", "kind": "profile", "done": null, "confirmed": false}
    ]);
    due["rating"] = json!("new seller, 0 reviews");
    let mut gone = card("fict_gone", "Fict Gone", "archived", json!([]));
    gone["archived_why"] = json!("refused after the interview");
    gone["archived_until"] = json!("2027-06-04");
    let answer = put(
        &dir,
        json!([
            card("fict_calm", "Fict Calm", "active", json!([])),
            card(
                "fict_unsure",
                "Fict Unsure",
                "active",
                json!([{"what": "tax form", "due": "2026-12-06", "owner": true, "confirmed": false}])
            ),
            card(
                "fict_step",
                "Fict Step",
                "in_progress",
                json!([{"what": "take the test", "owner": true}])
            ),
            card(
                "fict_far",
                "Fict Far",
                "active",
                json!([{"what": "renew", "due": "2027-03-01", "owner": true}])
            ),
            card(
                "fict_blocked",
                "Fict Blocked",
                "blocked",
                json!([{"what": "account suspended until the address is checked", "owner": true}])
            ),
            due,
            gone
        ]),
    );
    assert_eq!(answer["written"], json!(7));
    assert_eq!(
        keys(&answer),
        [
            "fict_due",
            "fict_blocked",
            "fict_far",
            "fict_step",
            "fict_calm",
            "fict_unsure"
        ],
        "urgent first, the archive not among the live cards"
    );
    assert_eq!(answer["urgent"], json!(2));

    let first = item(&answer, "fict_due");
    assert_eq!(
        first["text"],
        json!("⚠ Fict Due — ID check by 14.12 (in 9 days)")
    );
    assert_eq!(first["days_left"], json!(9));
    assert_eq!(first["url"], json!("https://platform.example/fict_due"));
    let detail = first["detail"].as_str().expect("detail");
    for part in [
        "active",
        "to do: upload a passport",
        "profile: ✓ bio; ✗ photo",
        "checks: ✓ email; ✗ identity",
        "rating: new seller, 0 reviews",
        "to check, not confirmed: gig live",
        "checked 04.12",
    ] {
        assert!(detail.contains(part), "{part:?} in {detail:?}");
    }
    assert_eq!(
        item(&answer, "fict_blocked")["text"],
        json!("⚠ Fict Blocked — account suspended until the address is checked")
    );
    assert_eq!(item(&answer, "fict_far")["urgent"], json!(false));
    assert_eq!(
        item(&answer, "fict_calm")["text"],
        json!("Fict Calm — nothing to do")
    );
    let unsure = item(&answer, "fict_unsure");
    assert_eq!(
        unsure["urgent"],
        json!(false),
        "an unconfirmed due date never ranks"
    );
    assert!(
        unsure["detail"]
            .as_str()
            .is_some_and(|d| d.contains("to check, not confirmed: tax form (by 06.12)")),
        "{unsure}"
    );

    let archive = ok(run(&call(&dir, PROFILES, json!({"archived": true}))));
    assert_eq!(keys(&archive), ["fict_gone"]);
    assert_eq!(
        archive["items"][0]["text"],
        json!("Fict Gone — refused after the interview")
    );
    assert_eq!(
        archive["items"][0]["detail"],
        json!("may apply again from 04.06.2027")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_of_a_known_platform_shows_its_reply_mode_and_a_put_replaces_it_whole() {
    let dir = ready("cards-mode");
    put(
        &dir,
        json!([card(
            "fiverr",
            "Fiverr",
            "active",
            json!([{"what": "ID", "due": "2026-12-21", "owner": true}])
        )]),
    );
    let answer = put(&dir, json!([card("fiverr", "Fiverr", "active", json!([]))]));
    let fiverr = item(&answer, "fiverr");
    assert_eq!(
        fiverr["urgent"],
        json!(false),
        "the second put dropped the blocker"
    );
    assert_eq!(fiverr["mode"], json!("notify_only"));
    assert!(
        fiverr["detail"]
            .as_str()
            .is_some_and(|d| d.contains("replies: notices only")),
        "{fiverr}"
    );
    let mut ru = call(&dir, PROFILES, json!({}));
    ru["context"]["lang"] = json!("ru");
    let ru = ok(run(&ru));
    assert_eq!(
        ru["items"][0]["text"],
        json!("Fiverr — делать ничего не нужно")
    );
    let removed = ok(run(&call(&dir, PROFILES, json!({"remove": ["fiverr"]}))));
    assert_eq!(removed["items"], json!([]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_malformed_card_is_invalid_and_nothing_is_written() {
    let dir = ready("cards-invalid");
    let good = card("fict_ok", "Fict Ok", "active", json!([]));
    for bad in [
        card("fict_bad", "Fict Bad", "gone", json!([])),
        card("Fict-Bad", "Fict Bad", "active", json!([])),
        card("fict_bad", "", "active", json!([])),
        card(
            "fict_bad",
            "Fict Bad",
            "active",
            json!([{"what": "x", "due": "21.12"}]),
        ),
        card(
            "fict_bad",
            "Fict Bad",
            "active",
            json!([{"what": "x", "url": "http://plain.example"}]),
        ),
        json!({"key": "fict_bad", "title": "T", "status": "active", "url": "ftp://x"}),
    ] {
        let out = run(&call(
            &dir,
            PROFILES,
            json!({"put": [good.clone(), bad.clone()]}),
        ));
        assert_eq!(refusal(&out), "invalid", "{bad}");
    }
    assert_eq!(
        ok(run(&call(&dir, PROFILES, json!({}))))["items"],
        json!([]),
        "a refused put writes no card"
    );
    assert_eq!(
        refusal(&run(&call(
            &dir,
            PROFILES,
            json!({"remove": ["fict_none"]})
        ))),
        "not_found"
    );
    assert_eq!(DAY, "2026-12-05");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_carries_the_dashboards_card_keys_and_the_archive_comes_last_with_archive() {
    let dir = ready("cards-grid");
    let mut due = card(
        "fict_due",
        "Fict Due",
        "active",
        json!([
            {"what": "identity check", "short": "no ID", "due": "2026-12-14", "owner": true,
             "url": "https://platform.example/id"},
            {"what": "old text in the profile about the author", "owner": true},
            {"what": "waiting list"},
            {"what": "tax form", "action": "open the tax page", "confirmed": false}
        ]),
    );
    due["checklist"] = json!([
        {"label": "bio", "kind": "profile", "done": true},
        {"label": "photo", "kind": "profile", "done": false},
        {"label": "gig live", "kind": "profile", "done": true, "confirmed": false}
    ]);
    due["rating"] = json!("4.9, 12 reviews");
    let many: Vec<Value> = (1..=6)
        .map(|n| json!({"what": format!("step {n}"), "owner": true}))
        .collect();
    let mut gone = card("fict_gone", "Fict Gone", "archived", json!([]));
    gone["archived_why"] = json!("refused after the interview");
    gone["archived_until"] = json!("2027-06-04");
    put(
        &dir,
        json!([
            due,
            card("fict_many", "Fict Many", "blocked", Value::Array(many)),
            card("fict_calm", "Fict Calm", "in_progress", json!([])),
            gone
        ]),
    );
    let answer = ok(run(&call(&dir, PROFILES, json!({"with_archive": true}))));
    assert_eq!(
        keys(&answer),
        ["fict_due", "fict_many", "fict_calm", "fict_gone"],
        "the live cards ranked, then the archive"
    );
    assert_eq!(answer["urgent"], json!(2), "only the live cards count");

    let first = item(&answer, "fict_due");
    assert_eq!(first["chip"], json!({"text": "active", "tone": "good"}));
    assert_eq!(first["progress"], json!({"value": 1, "max": 3}));
    assert_eq!(
        first["badges"],
        json!([
            {"text": "no ID", "tone": "bad"},
            {"text": "old text in the profile a…", "tone": "bad"},
            {"text": "waiting list", "tone": "warn"}
        ]),
        "one badge per confirmed blocker, its short words or its what cut"
    );
    assert_eq!(first["due"], json!({"text": "14.12 · 9 d", "tone": "bad"}));
    assert_eq!(
        first["steps"],
        json!([
            {"text": "identity check (by 14.12)", "tone": "bad", "url": "https://platform.example/id"},
            {"text": "old text in the profile about the author", "tone": "bad"},
            {"text": "waiting list", "tone": "warn"},
            {"text": "to check: open the tax page", "tone": "neutral"}
        ]),
        "the owner's steps first, the unconfirmed last"
    );
    assert_eq!(
        first["checks"],
        json!([
            {"text": "bio", "done": true},
            {"text": "photo", "done": false},
            {"text": "gig live", "done": null}
        ])
    );
    assert_eq!(
        first["facts"],
        json!([
            {"label": "rating", "value": "4.9, 12 reviews"},
            {"label": "checked", "value": "04.12"}
        ])
    );
    assert!(
        first["text"]
            .as_str()
            .is_some_and(|t| t.starts_with("⚠ Fict Due")),
        "the list keys stay"
    );

    let blocked = item(&answer, "fict_many");
    assert_eq!(blocked["chip"], json!({"text": "blocked", "tone": "bad"}));
    let badges = blocked["badges"].as_array().expect("badges[]");
    assert_eq!(badges.len(), 5, "four badges and the count of the rest");
    assert_eq!(badges[4], json!({"text": "+2", "tone": "neutral"}));
    assert!(
        blocked.get("progress").is_none(),
        "no checklist, no progress"
    );
    assert!(blocked.get("due").is_none(), "no due date, no due label");
    assert_eq!(
        item(&answer, "fict_calm")["chip"],
        json!({"text": "in progress", "tone": "warn"})
    );

    let archived = item(&answer, "fict_gone");
    assert_eq!(archived["archived"], json!(true));
    assert_eq!(
        archived["chip"],
        json!({"text": "archived", "tone": "neutral"})
    );
    assert_eq!(
        archived["due"],
        json!({"text": "again from 04.06.2027", "tone": "neutral"})
    );
    assert_eq!(
        archived["facts"],
        json!([{"label": "why", "value": "refused after the interview"}])
    );

    let long = card(
        "fict_long",
        "Fict Long",
        "active",
        json!([{"what": "x", "short": "a badge far longer than thirty-two characters"}]),
    );
    assert_eq!(
        refusal(&run(&call(&dir, PROFILES, json!({"put": [long]})))),
        "invalid"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_blocked_platforms_badges_are_all_red_and_a_long_step_is_cut_for_the_face() {
    let dir = ready("cards-blocked-tone");
    let blockers = json!([
        {"what": "waiting list", "short": "waiting list"},
        {"what": "sign in", "short": "needs sign-in", "owner": true},
    ]);
    let mut long = card(
        "fict_long",
        "Fict Long",
        "active",
        json!([
            {"what": "x", "action": "press «Complete verification» (a foreign passport may fail)",
             "due": "2026-12-14", "owner": true},
            {"what": "x", "action": "paste the approved text into the profile and save it twice over"},
        ]),
    );
    long["checklist"] = json!([]);
    put(
        &dir,
        json!([card("fict_stuck", "Fict Stuck", "blocked", blockers), long]),
    );
    let answer = ok(run(&call(&dir, PROFILES, json!({}))));
    assert_eq!(
        item(&answer, "fict_stuck")["badges"],
        json!([
            {"text": "waiting list", "tone": "bad"},
            {"text": "needs sign-in", "tone": "bad"}
        ]),
        "red whether or not only the owner can clear it"
    );
    assert_eq!(
        item(&answer, "fict_long")["steps"],
        json!([
            {"text": "press «Complete verification» (by 14.12)", "tone": "bad"},
            {"text": "paste the approved text into the profile and…", "tone": "warn"}
        ]),
        "the trailing parenthesis goes first, then the cut ends at a word"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
