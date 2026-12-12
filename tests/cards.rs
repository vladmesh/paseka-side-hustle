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
