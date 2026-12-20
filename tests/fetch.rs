//! The program's own fetch on a scripted network: the Himalayas feed by cursor, the job-alert
//! mail through a fictional Google grant, the Nibwright minute poll, dedupe across runs and
//! sources, troubles instead of refusals, the notify of the best new gigs, the Freelancer and
//! Nibwright alert and HTML parsers on fictional mail, and the Upwork links read from Nibwright
//! match pages with a fictional session.

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use common::{DAY, NOW, call, fresh_store, ok, ready, run, sql};
use paseka_plugin_side_hustle::fetch::{self, FetchArgs};
use paseka_plugin_side_hustle::mail::{self, Mail};
use paseka_plugin_side_hustle::net::{self, Https, Reply};
use paseka_plugin_side_hustle::tools::Ctx;
use paseka_plugin_side_hustle::wire::NOTIFY_MAX;
use paseka_plugin_side_hustle::{nibwright, store};
use serde_json::{Map, Value, json};

/// A fictional Freelancer alert in the shape of the real one.
const ALERT: &str = "Hi Fict,\r\n\r\nHere are the latest projects matching your skills.\r\n\r\n========\r\nProjects\r\n========\r\n\r\nRust LLM evals harness\r\nBudget: $30 - $250 USD\r\nSkills: Rust, LLM, Evals\r\nDescription:\r\nWe need an evals harness for a fictional agent ...\r\n/projects/rust/Rust-LLM-evals-harness.html?utm_campaign=x&utm_source=project_url\r\n\r\nLogo for a bakery\r\nFeatured, Urgent\r\nBudget: €15 - €125 EUR\r\nSkills: Logo Design\r\nDescription:\r\nA fictional bakery needs a logo ...\r\n/projects/logo-design/Logo-for-bakery.html?utm_campaign=x\r\n\r\nView more jobs matching your skills at:\r\n/search/projects/?utm_campaign=x\r\n\r\nRegards,\r\nThe Freelancer Team\r\n";

fn b64url(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n =
            chunk.iter().fold(0u32, |acc, b| (acc << 8) | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(char::from(A[((n >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    out
}

fn job(title: &str, kind: &str, posted: i64, places: Value) -> Value {
    let slug = title.to_lowercase().replace(' ', "-");
    json!({
        "title": title, "companyName": "Fict Co", "companySlug": "fict-co",
        "employmentType": kind, "minSalary": 60, "maxSalary": 80, "currency": "USD",
        "salaryPeriod": "hourly", "seniority": ["Senior"], "locationRestrictions": places,
        "description": "<p>Build <b>Rust</b> LLM evals &amp; tests.</p><ul><li>remote</li></ul>",
        "pubDate": posted,
        "applicationLink": format!("https://himalayas.app/companies/fict-co/jobs/{slug}?utm_source=api"),
        "guid": format!("https://himalayas.app/companies/fict-co/jobs/{slug}"),
    })
}

/// The scripted network: one JSON answer per `host path` in `routes` or one whole reply in
/// `pages`, the requests made, and the `Cookie` of each request to Nibwright.
#[derive(Default)]
struct Net {
    routes: BTreeMap<String, (u16, Value)>,
    pages: BTreeMap<String, Reply>,
    log: Vec<String>,
    cookies: Vec<String>,
}

struct Fake(Rc<RefCell<Net>>);

impl Https for Fake {
    fn send(
        &mut self,
        method: &str,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<Reply, String> {
        let mut net = self.0.borrow_mut();
        net.log.push(format!("{method} {host} {path}"));
        if host == fetch::GMAIL {
            assert!(
                headers.contains(&("Authorization", "Bearer at-fict")),
                "{headers:?}"
            );
        }
        if host == fetch::GOOGLE_TOKEN {
            let body = String::from_utf8_lossy(body);
            assert!(body.contains("refresh_token=rt-fict"), "{body}");
            assert!(body.contains("client_id=cid-fict.apps"), "{body}");
        }
        if host == nibwright::HOST {
            let cookie = headers
                .iter()
                .find(|(k, _)| *k == "Cookie")
                .map(|(_, v)| *v);
            net.cookies.push(cookie.unwrap_or_default().to_owned());
        }
        if let Some(reply) = net.pages.get(&format!("{host} {path}")) {
            return Ok(reply.clone());
        }
        let key = format!("{host} {}", path.split("&q=").next().unwrap_or(path));
        let (status, value) = net
            .routes
            .get(&key)
            .cloned()
            .ok_or_else(|| format!("no route {key}"))?;
        Ok(Reply {
            status,
            headers: Vec::new(),
            body: value.to_string().into_bytes(),
        })
    }
}

fn net() -> Rc<RefCell<Net>> {
    let mut n = Net::default();
    let page1 = json!({
        "jobs": [
            job("Rust LLM evals contract", "Contractor", 1000, json!([])),
            job("Office manager", "Full Time", 999, json!([])),
            job("Python backend part time", "Part Time", 998, json!(["Fictland"])),
        ],
        "nextCursor": "c/2=",
    });
    let page2 = json!({
        "jobs": [job("Agentic evals in Europe", "Contractor", 997, json!(["Europe", "Fictland"]))],
        "nextCursor": null,
    });
    n.routes.insert(
        format!("{} /jobs/api?limit=20", fetch::HIMALAYAS),
        (200, page1),
    );
    n.routes.insert(
        format!("{} /jobs/api?limit=20&cursor=c%2F2%3D", fetch::HIMALAYAS),
        (200, page2),
    );
    n.routes.insert(
        format!("{} /token", fetch::GOOGLE_TOKEN),
        (200, json!({"access_token": "at-fict", "expires_in": 3599})),
    );
    n.routes.insert(
        format!("{} /gmail/v1/users/me/messages?maxResults=30", fetch::GMAIL),
        (200, json!({"messages": [{"id": "m-1", "threadId": "t-1"}]})),
    );
    n.routes.insert(
        format!("{} /gmail/v1/users/me/messages/m-1?format=full", fetch::GMAIL),
        (
            200,
            json!({
                "id": "m-1", "internalDate": "1796499000000",
                "payload": {
                    "mimeType": "multipart/alternative",
                    "headers": [
                        {"name": "From", "value": "Freelancer <noreply@notifications.freelancer.com>"},
                        {"name": "Subject", "value": "Fict, these projects might interest you"}
                    ],
                    "parts": [
                        {"mimeType": "text/plain", "body": {"data": b64url(ALERT.as_bytes())}},
                        {"mimeType": "text/html", "body": {"data": b64url(b"<p>html</p>")}}
                    ]
                }
            }),
        ),
    );
    Rc::new(RefCell::new(n))
}

fn settings() -> Map<String, Value> {
    json!({"rate_usd_h": "50", "send_policy": "confirm_each", "min_score": "4", "daily_send_cap": "5"})
        .as_object()
        .cloned()
        .expect("object")
}

fn secrets() -> Map<String, Value> {
    json!({
        "GOOGLE_OAUTH_CLIENT": json!({"web": {"client_id": "cid-fict.apps", "client_secret": "cs-fict"}}).to_string(),
        "GOOGLE_OAUTH_TOKEN": json!({"refresh_token": "rt-fict", "scope": "https://www.googleapis.com/auth/gmail.modify"}).to_string(),
    })
    .as_object()
    .cloned()
    .expect("object")
}

fn fetch_now(
    dir: &Path,
    net: &Rc<RefCell<Net>>,
    broker: Option<&str>,
    by_host: bool,
) -> (Value, Vec<String>) {
    let face = if by_host { "host" } else { "agent" };
    fetch_as(dir, net, broker, face, json!({}), false)
}

/// A run of the fetch with `args` by a caller of `face` (`agent`, `client` or `host`), in Russian
/// when `ru`; answers the result and the text of each notify.
fn fetch_as(
    dir: &Path,
    net: &Rc<RefCell<Net>>,
    broker: Option<&str>,
    face: &str,
    args: Value,
    ru: bool,
) -> (Value, Vec<String>) {
    let settings = settings();
    let secrets = secrets();
    let ctx = Ctx {
        now: NOW,
        day: DAY,
        ru,
        by_owner: face == "client",
        by_host: face == "host",
        settings: &settings,
        secrets: &secrets,
        broker,
    };
    let args: FetchArgs = serde_json::from_value(args).expect("args");
    let mut conn = store::open(dir).expect("store opens");
    let shared = Rc::clone(net);
    let mut connect =
        move |_: &str| -> Result<Box<dyn Https>, String> { Ok(Box::new(Fake(Rc::clone(&shared)))) };
    let done = fetch::fetch(&mut conn, &ctx, &args, &mut connect)
        .unwrap_or_else(|f| panic!("{}: {}", f.code, f.message));
    let notes = done
        .events
        .iter()
        .map(|e| {
            assert_eq!(e.name, "notify");
            e.payload["text"].as_str().expect("notify text").to_owned()
        })
        .collect();
    (done.result, notes)
}

#[test]
fn a_fetch_takes_side_work_from_himalayas_and_projects_from_the_alert_mail() {
    let dir = ready("fetch-both");
    ok(run(&call(
        &dir,
        "side_hustle_words",
        json!({"places": ["Europe"]}),
    )));
    let net = net();
    let (first, events) = fetch_now(&dir, &net, Some("/run/broker.sock"), true);
    assert_eq!(first["troubles"], json!([]), "{first}");
    assert_eq!(
        first["himalayas"],
        json!({"pages": 2, "jobs": 4, "kept": 2}),
        "the full-time job and the one only for Fictland are not kept"
    );
    assert_eq!(first["mail"], json!({"listed": 1, "read": 1, "items": 2}));
    assert_eq!(first["added"], json!(4));
    let drafts: Vec<&str> = first["need_draft"]
        .as_array()
        .expect("need_draft[]")
        .iter()
        .map(|g| g["title"].as_str().expect("title"))
        .collect();
    assert_eq!(
        drafts,
        [
            "Rust LLM evals contract",
            "Agentic evals in Europe",
            "Rust LLM evals harness"
        ]
    );
    assert_eq!(events.len(), 1, "the host's run wakes the assistant once");

    let conn = store::open(&dir).expect("store opens");
    let (url, body, budget, kind): (String, String, String, String) = conn
        .query_row(
            "SELECT url, body, budget_text, pay_kind FROM gig WHERE title = 'Rust LLM evals contract'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("himalayas gig");
    assert!(
        url.ends_with("rust-llm-evals-contract?utm_source=api"),
        "{url}"
    );
    assert!(
        body.contains("Build Rust LLM evals & tests."),
        "the job's own text: {body}"
    );
    assert!(body.contains("- remote"), "{body}");
    assert_eq!((budget.as_str(), kind.as_str()), ("USD 60-80/hr", "hourly"));
    let (id, url, body): (String, String, String) = conn
        .query_row(
            "SELECT external_id, url, body FROM gig WHERE platform = 'freelancer_com'
              ORDER BY id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("freelancer gig");
    assert_eq!(id, "projects/rust/Rust-LLM-evals-harness");
    assert_eq!(
        url,
        "https://www.freelancer.com/projects/rust/Rust-LLM-evals-harness.html"
    );
    assert!(
        body.contains("We need an evals harness for a fictional agent ..."),
        "{body}"
    );
    drop(conn);

    net.borrow_mut().log.clear();
    let (second, events) = fetch_now(&dir, &net, Some("/run/broker.sock"), true);
    assert_eq!(second["added"], json!(0), "{second}");
    assert_eq!(
        second["himalayas"]["pages"],
        json!(1),
        "it stops at the last run's newest job"
    );
    assert_eq!(
        second["mail"]["read"],
        json!(0),
        "a mail read before is not read again"
    );
    assert!(events.is_empty());
    assert!(
        !net.borrow().log.iter().any(|l| l.contains("messages/m-1")),
        "{:?}",
        net.borrow().log
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_broker_or_a_google_grant_the_fetch_answers_its_troubles() {
    let dir = ready("fetch-troubles");
    let net = net();
    let (out, events) = fetch_now(&dir, &net, None, true);
    assert_eq!(out["troubles"][0]["code"], json!("no_network"), "{out}");
    assert_eq!(out["added"], json!(0));
    assert!(events.is_empty());

    let settings = settings();
    let none = Map::new();
    let ctx = Ctx {
        now: NOW,
        day: DAY,
        ru: true,
        by_owner: false,
        by_host: false,
        settings: &settings,
        secrets: &none,
        broker: Some("/run/broker.sock"),
    };
    let mut conn = store::open(&dir).expect("store opens");
    let shared = Rc::clone(&net);
    let mut connect =
        move |_: &str| -> Result<Box<dyn Https>, String> { Ok(Box::new(Fake(Rc::clone(&shared)))) };
    let args: FetchArgs = serde_json::from_value(json!({"sources": ["mail"]})).expect("args");
    let out = fetch::fetch(&mut conn, &ctx, &args, &mut connect)
        .unwrap_or_else(|f| panic!("{}", f.message))
        .result;
    assert_eq!(out["troubles"][0]["code"], json!("no_google"), "{out}");
    assert!(
        out["troubles"][0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("подключите Google")),
        "{out}"
    );
    let bad: Result<FetchArgs, _> = serde_json::from_value(json!({"sources": ["rss"]}));
    let refused = bad.map(|a| fetch::fetch(&mut conn, &ctx, &a, &mut connect));
    assert!(matches!(refused, Ok(Err(ref f)) if f.code == "invalid"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_alert_parser_keeps_each_project_with_its_own_lines() {
    let m = Mail {
        id: "m-9".to_owned(),
        from: "noreply@notifications.freelancer.com".to_owned(),
        subject: "s".to_owned(),
        at: 1_796_499_000,
        text: ALERT.replace("\r\n", "\n"),
        html: String::new(),
    };
    let items = mail::alert("freelancer_com", "mail:Freelancer", &m).items;
    assert_eq!(items.len(), 2);
    assert_eq!(items[1].title, "Logo for a bakery");
    assert_eq!(items[1].budget, "€15 - €125 EUR");
    assert_eq!(
        items[1].text,
        "Logo for a bakery\nFeatured, Urgent\nBudget: €15 - €125 EUR\nSkills: Logo Design\nDescription:\nA fictional bakery needs a logo ..."
    );
    assert_eq!(items[1].extra["skills"], json!("Logo Design"));
    assert!(mail::alert("upwork", "mail:Upwork", &m).items.is_empty());
    assert!(mail::from_domain(&m.from, "freelancer.com"));
    assert!(!mail::from_domain("x@notfreelancer.com", "freelancer.com"));
    assert_eq!(
        mail::html_text("<style>p{}</style><p>a &amp; b&nbsp;c&#39;s</p><br><p>d&#x41;</p>"),
        "a & b c's\n\ndA"
    );
    assert_eq!(
        mail::base64_decode(&b64url(b"fict\xff")),
        Some(b"fict\xff".to_vec())
    );
}

/// A fictional Nibwright alert in the shape of the real one, its match links in the plain text.
const NIB_PLAIN: &str = "3 new job matches\r\n3 matched and waiting for a draft from your \"Fict agents (alert only)\" search. Nothing is sent until you submit it on Upwork yourself.\r\n\r\nRust LLM agent for a fictional bakery\r\n$200 fixed · Fictland · search: Fict agents (alert only)\r\nMatch 0.75\r\nA fictional bakery wants an LLM agent in Rust with RAG over its recipes, answering orders by...\r\nReview and draft › https://app.nibwright.com/dashboard/matches/cfictmatch0001aaaabbbbcc\r\n\r\nPython chatbot with LangGraph\r\n$20-$35/hr · Imaginaria · search: Fict agents (alert only)\r\nMatch 0.62\r\nA fictional shop needs a Python chatbot built on LangGraph for its catalog questions and...\r\nReview and draft › https://app.nibwright.com/dashboard/matches/cfictmatch0002aaaabbbbcc\r\n\r\nUnpaid logo idea\r\n$0 fixed · Fictland · search: Fict agents (alert only)\r\nMatch 0.51\r\nIdeas for a fictional logo...\r\nReview and draft ›\r\n\r\nAnd 4 more waiting in your dashboard.\r\n\r\nReview the matches\r\nhttps://app.nibwright.com/dashboard/matches\r\n";

/// The same alert as HTML: the match links only in the hrefs.
const NIB_HTML: &str = "<html><head><style>p{margin:0}</style></head><body><h1>3 new job matches</h1><p>3 matched and waiting for a draft from your &quot;Fict agents (alert only)&quot; search. Nothing is sent until you submit it on Upwork yourself.</p><div><p><a href=\"https://app.nibwright.com/dashboard/matches/cfictmatch0001aaaabbbbcc?utm_source=email\">Rust LLM agent for a fictional bakery</a></p><p>$200 fixed &middot; Fictland &middot; search: Fict agents (alert only)</p><p>Match 0.75</p><p>A fictional bakery wants an LLM agent in Rust with RAG over its recipes, answering orders by...</p><p><a class=\"btn\" href=\"https://app.nibwright.com/dashboard/matches/cfictmatch0001aaaabbbbcc\">Review and draft &rsaquo;</a></p></div><div><p><a href=\"https://app.nibwright.com/dashboard/matches/cfictmatch0002aaaabbbbcc\">Python chatbot with LangGraph</a></p><p>$20-$35/hr &middot; Imaginaria &middot; search: Fict agents (alert only)</p><p>Match 0.62</p><p>A fictional shop needs a Python chatbot built on LangGraph for its catalog questions and...</p><p><a href=\"https://app.nibwright.com/dashboard/matches/cfictmatch0002aaaabbbbcc\">Review and draft &rsaquo;</a></p></div><div><p>Unpaid logo idea</p><p>$0 fixed &middot; Fictland &middot; search: Fict agents (alert only)</p><p>Match 0.51</p><p>Ideas for a fictional logo...</p><p>Review and draft &rsaquo;</p></div><p>And 4 more waiting in your dashboard.</p><p><a href=\"https://app.nibwright.com/dashboard/matches\">Review the matches</a></p></body></html>";

/// A Gmail `format=full` message of `from` and `subject` with a plain and an HTML part.
fn message(id: &str, from: &str, subject: &str, plain: Option<&str>, html: Option<&str>) -> Value {
    let mut parts = Vec::new();
    if let Some(p) = plain {
        parts.push(json!({"mimeType": "text/plain", "body": {"data": b64url(p.as_bytes())}}));
    }
    if let Some(h) = html {
        parts.push(json!({"mimeType": "text/html", "body": {"data": b64url(h.as_bytes())}}));
    }
    json!({
        "id": id, "internalDate": "1796499000000",
        "payload": {
            "mimeType": "multipart/alternative",
            "headers": [{"name": "From", "value": from}, {"name": "Subject", "value": subject}],
            "parts": parts,
        }
    })
}

const NIB_FROM: &str = "Nibwright <no-reply@nibwright.com>";

fn nib_mail(subject: &str, plain: Option<&str>, html: Option<&str>) -> Mail {
    mail::mail(&message("n-1", NIB_FROM, subject, plain, html)).expect("a mail")
}

/// A scripted network whose Gmail list answers `mails` (id and message) in order.
fn mail_net(mails: &[(&str, Value)]) -> Rc<RefCell<Net>> {
    let mut n = Net::default();
    n.routes.insert(
        format!("{} /token", fetch::GOOGLE_TOKEN),
        (200, json!({"access_token": "at-fict", "expires_in": 3599})),
    );
    let ids: Vec<Value> = mails.iter().map(|(id, _)| json!({"id": id})).collect();
    n.routes.insert(
        format!("{} /gmail/v1/users/me/messages?maxResults=30", fetch::GMAIL),
        (200, json!({ "messages": ids })),
    );
    for (id, m) in mails {
        n.routes.insert(
            format!(
                "{} /gmail/v1/users/me/messages/{id}?format=full",
                fetch::GMAIL
            ),
            (200, m.clone()),
        );
    }
    Rc::new(RefCell::new(n))
}

fn nibwright_only() -> Value {
    json!({"sources": ["nibwright"]})
}

fn count(dir: &Path, query: &str) -> i64 {
    store::open(dir)
        .expect("store opens")
        .query_row(query, [], |r| r.get(0))
        .expect("count")
}

fn fetch_row(dir: &Path, source: &str) -> Option<(Option<String>, Option<i64>, Option<i64>)> {
    store::open(dir)
        .expect("store opens")
        .query_row(
            "SELECT cursor, tried_at, ok_at FROM fetch_state WHERE source = ?1",
            [source],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok()
}

#[test]
fn a_nibwright_alert_gives_the_same_upwork_items_from_either_part() {
    let without_links = NIB_PLAIN.replace(
        " https://app.nibwright.com/dashboard/matches/cfictmatch0001aaaabbbbcc",
        "",
    );
    let without_links = without_links.replace(
        " https://app.nibwright.com/dashboard/matches/cfictmatch0002aaaabbbbcc",
        "",
    );
    let subject = "3 new job matches";
    let mails = [
        nib_mail(subject, Some(NIB_PLAIN), None),
        nib_mail(subject, None, Some(NIB_HTML)),
        nib_mail(subject, Some(&without_links), Some(NIB_HTML)),
    ];
    let alerts: Vec<mail::Alert> = mails
        .iter()
        .map(|m| mail::alert("upwork", "mail:Upwork", m))
        .collect();
    let first = &alerts[0];
    assert_eq!(
        first.items.len(),
        2,
        "the card without a match link is not taken"
    );
    assert_eq!((first.more, first.unlinked, first.reconnect), (4, 1, false));
    let item = &first.items[1];
    assert_eq!(item.source, "mail:Upwork");
    assert_eq!(item.id, "cfictmatch0002aaaabbbbcc");
    assert_eq!(
        item.url,
        "https://app.nibwright.com/dashboard/matches/cfictmatch0002aaaabbbbcc"
    );
    assert_eq!(item.title, "Python chatbot with LangGraph");
    assert_eq!(item.budget, "$20-$35/hr");
    assert_eq!(
        item.text,
        "A fictional shop needs a Python chatbot built on LangGraph for its catalog questions and..."
    );
    assert_eq!(item.extra["mail_id"], json!("n-1"));
    assert_eq!(item.extra["country"], json!("Imaginaria"));
    assert_eq!(item.extra["search"], json!("Fict agents (alert only)"));
    assert_eq!(item.extra["match"], json!("0.62"));
    assert_eq!(first.items[0].budget, "$200 fixed");
    for other in &alerts[1..] {
        let shape = |a: &mail::Alert| {
            a.items
                .iter()
                .map(|i| {
                    (
                        i.id.clone(),
                        i.url.clone(),
                        i.title.clone(),
                        i.budget.clone(),
                        i.text.clone(),
                        Value::Object(i.extra.clone()),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(shape(other), shape(first));
        assert_eq!((other.more, other.unlinked), (4, 1));
    }
    let elsewhere = mail::mail(&message(
        "n-1",
        "Fict <alerts@nibwright.example>",
        subject,
        Some(NIB_PLAIN),
        None,
    ))
    .expect("a mail");
    assert!(
        mail::alert("upwork", "mail:Upwork", &elsewhere)
            .items
            .is_empty(),
        "only a mail from nibwright.com is parsed"
    );
}

#[test]
fn nibwright_test_and_account_mails_give_no_gigs_and_drafts_parse_their_cards() {
    for subject in [
        "Test: 3 new job matches",
        "Nibwright: out of credits",
        "Nibwright: Upwork reconnect needed",
    ] {
        let alert = mail::alert(
            "upwork",
            "mail:Upwork",
            &nib_mail(subject, Some(NIB_PLAIN), None),
        );
        assert!(alert.items.is_empty(), "{subject}");
        assert_eq!(alert.reconnect, subject.contains("reconnect"), "{subject}");
    }
    let draft = mail::alert(
        "upwork",
        "mail:Upwork",
        &nib_mail(
            "Draft ready: Rust LLM agent for a fictional bakery",
            Some(NIB_PLAIN),
            None,
        ),
    );
    assert_eq!(draft.items.len(), 2);
    for subject in [
        "2 proposal drafts ready to review",
        "3 Upwork updates: 2 drafts ready, 1 new matches",
    ] {
        let alert = mail::alert(
            "upwork",
            "mail:Upwork",
            &nib_mail(
                subject,
                Some("Your drafts are ready.\nOpen Nibwright"),
                None,
            ),
        );
        assert!(alert.items.is_empty(), "{subject}");
        assert!(!alert.reconnect);
    }

    let card = |n: usize| {
        format!(
            "Fict gig {n}\n$100 fixed · Fictland · search: Fict\nMatch 0.60\nA fictional gig...\nReview and draft › https://app.nibwright.com/dashboard/matches/cfictmany{n:02}\n\n"
        )
    };
    let many: String = (1..=8).map(card).collect();
    let alert = mail::alert(
        "upwork",
        "mail:Upwork",
        &nib_mail("8 new job matches", Some(&many), None),
    );
    assert_eq!(alert.items.len(), 6, "a mail gives at most six gigs");
    assert_eq!(alert.items[5].id, "cfictmany06");
    assert_eq!(alert.more, 2);
}

#[test]
fn the_nibwright_migration_reads_upwork_alerts_and_keeps_every_fetch_row() {
    let package = fresh_store("v2-package");
    std::fs::create_dir_all(package.join("schema")).expect("schema dir");
    for name in ["0001-init.sql", "0002-cards-fetch.sql"] {
        std::fs::copy(
            common::package().join("schema").join(name),
            package.join("schema").join(name),
        )
        .expect("migration copies");
    }
    let at_two = |name: &str| {
        let dir = fresh_store(name);
        let mut conn = store::open(&dir).expect("store opens");
        assert_eq!(store::migrate(&mut conn, &package), Ok((0, 2)));
        conn.execute_batch(
            "INSERT INTO fetch_state (source, cursor, tried_at, ok_at, trouble, added)
             VALUES ('mail', '1796400000', 1796400100, 1796400050, 'unreachable: fict', 3)",
        )
        .expect("mail row");
        dir
    };
    let mail_row = |dir: &Path| -> Value {
        store::open(dir)
            .expect("store opens")
            .query_row(
                "SELECT cursor, tried_at, ok_at, trouble, added FROM fetch_state WHERE source = 'mail'",
                [],
                |r| {
                    Ok(json!([
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?
                    ]))
                },
            )
            .expect("mail row")
    };
    let upwork = |dir: &Path| -> String {
        store::open(dir)
            .expect("store opens")
            .query_row(
                "SELECT mail_from FROM platform WHERE key = 'upwork'",
                [],
                |r| r.get(0),
            )
            .expect("upwork")
    };

    let dir = at_two("migrate-v2");
    let before = mail_row(&dir);
    let mut conn = store::open(&dir).expect("store opens");
    assert_eq!(store::migrate(&mut conn, &common::package()), Ok((2, 3)));
    conn.execute_batch("INSERT INTO fetch_state (source, cursor) VALUES ('nibwright', '1')")
        .expect("the nibwright row is admitted");
    drop(conn);
    assert_eq!(upwork(&dir), "nibwright.com");
    assert_eq!(mail_row(&dir), before);
    assert_eq!(
        count(
            &dir,
            "SELECT count(*) FROM platform WHERE mail_from = 'nibwright.com'"
        ),
        1,
        "only upwork reads Nibwright"
    );

    let owned = at_two("migrate-v2-owned");
    sql(
        &owned,
        "UPDATE platform SET mail_from = 'alerts.example' WHERE key = 'upwork'",
    );
    let mut conn = store::open(&owned).expect("store opens");
    assert_eq!(store::migrate(&mut conn, &common::package()), Ok((2, 3)));
    drop(conn);
    assert_eq!(
        upwork(&owned),
        "alerts.example",
        "an owner-set sender is kept"
    );
    for d in [dir, owned, package] {
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[test]
fn the_client_poll_reads_only_nibwright_mail_and_wakes_the_assistant_once() {
    let dir = ready("fetch-nibwright");
    sql(
        &dir,
        "INSERT INTO fetch_state (source, cursor, tried_at, ok_at, trouble, added)
         VALUES ('mail', '1796400000', 1796400100, 1796400100, '', 3)",
    );
    let mail_before = fetch_row(&dir, "mail");
    let first = message(
        "n-1",
        NIB_FROM,
        "3 new job matches",
        Some(NIB_PLAIN),
        Some(NIB_HTML),
    );
    let net = mail_net(&[("n-1", first.clone())]);
    let (out, events) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["troubles"], json!([]), "{out}");
    assert_eq!(
        out["nibwright"],
        json!({"listed": 1, "read": 1, "items": 2})
    );
    assert!(
        out.get("mail").is_none() && out.get("himalayas").is_none(),
        "{out}"
    );
    assert_eq!(
        (
            out["added"].clone(),
            out["more"].clone(),
            out["unlinked"].clone()
        ),
        (json!(2), json!(4), json!(1))
    );
    assert_eq!(out["need_draft"].as_array().map(Vec::len), Some(2), "{out}");
    assert_eq!(
        events.len(),
        1,
        "the owner's client run wakes the assistant once"
    );
    let query = fetch::encode(&format!(
        "from:no-reply@nibwright.com after:{}",
        NOW - 2 * 86_400
    ));
    assert!(
        net.borrow()
            .log
            .iter()
            .any(|l| l.ends_with(&format!("&q={query}"))),
        "{:?}",
        net.borrow().log
    );
    assert_eq!(
        count(&dir, "SELECT count(*) FROM gig WHERE platform = 'upwork'"),
        2
    );
    assert_eq!(
        fetch_row(&dir, "mail"),
        mail_before,
        "the hourly mail row is untouched"
    );
    assert_eq!(
        fetch_row(&dir, "nibwright"),
        Some((Some("1796499000".to_owned()), Some(NOW), Some(NOW)))
    );

    net.borrow_mut().log.clear();
    let (out, events) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    let query = fetch::encode(&format!(
        "from:no-reply@nibwright.com after:{}",
        1_796_499_000 - 3_600
    ));
    assert_eq!(
        net.borrow().log,
        [
            format!("POST {} /token", fetch::GOOGLE_TOKEN),
            format!(
                "GET {} /gmail/v1/users/me/messages?maxResults=30&q={query}",
                fetch::GMAIL
            ),
        ],
        "nothing new costs one token refresh and one list"
    );
    assert_eq!((out["added"].clone(), events.len()), (json!(0), 0), "{out}");
    assert_eq!(
        count(&dir, "SELECT count(*) FROM gig WHERE platform = 'upwork'"),
        2
    );
    assert_eq!(fetch_row(&dir, "mail"), mail_before);

    let repeat = NIB_PLAIN
        .replace(
            "Python chatbot with LangGraph",
            "Agentic evals harness in Rust",
        )
        .replace("cfictmatch0002", "cfictmatch0003");
    let second = message("n-2", NIB_FROM, "3 new job matches", Some(&repeat), None);
    let net = mail_net(&[("n-2", second), ("n-1", first)]);
    let (out, events) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "agent",
        nibwright_only(),
        false,
    );
    assert_eq!(out["nibwright"]["read"], json!(1), "{out}");
    assert_eq!(
        (out["added"].clone(), out["duplicates"].clone()),
        (json!(1), json!(1)),
        "a match in two mails is one gig"
    );
    assert_eq!(out["need_draft"].as_array().map(Vec::len), Some(1), "{out}");
    assert!(events.is_empty(), "an agent's run wakes nobody");

    net.borrow_mut().log.clear();
    let (out, _) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "host",
        json!({"sources": ["mail"]}),
        false,
    );
    assert_eq!(
        out["mail"]["read"],
        json!(0),
        "a mail the poll read is not read again: {out}"
    );
    let mail_query = fetch::encode("from:(freelancer.com OR nibwright.com)");
    assert!(
        net.borrow().log.iter().any(|l| l.contains(&mail_query)),
        "{:?}",
        net.borrow().log
    );
    assert!(
        !net.borrow().log.iter().any(|l| l.contains("?format=full")),
        "{:?}",
        net.borrow().log
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_poll_skips_mail_the_hourly_run_read_and_names_a_lost_upwork_connection() {
    let dir = ready("fetch-nibwright-hourly");
    let alert = message("n-1", NIB_FROM, "3 new job matches", Some(NIB_PLAIN), None);
    let net = mail_net(&[("n-1", alert.clone())]);
    let (out, events) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "host",
        json!({"sources": ["mail"]}),
        false,
    );
    assert_eq!((out["added"].clone(), events.len()), (json!(2), 1), "{out}");
    assert_eq!(fetch_row(&dir, "nibwright"), None);

    net.borrow_mut().log.clear();
    let (out, _) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["nibwright"]["read"], json!(0), "{out}");
    assert_eq!(net.borrow().log.len(), 2, "{:?}", net.borrow().log);

    sql(&dir, "DELETE FROM mail_seen");
    let (out, events) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(
        (
            out["nibwright"]["read"].clone(),
            out["added"].clone(),
            out["duplicates"].clone()
        ),
        (json!(1), json!(0), json!(2)),
        "a mail read twice gives no second gig"
    );
    assert!(events.is_empty());

    let lost = message(
        "n-9",
        NIB_FROM,
        "Nibwright: Upwork reconnect needed",
        Some("Reconnect your Upwork account in Nibwright."),
        None,
    );
    let net = mail_net(&[("n-9", lost)]);
    let (out, _) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        true,
    );
    assert_eq!(out["added"], json!(0));
    assert_eq!(out["troubles"][0]["source"], json!("nibwright"), "{out}");
    assert_eq!(out["troubles"][0]["code"], json!("reconnect_needed"));
    assert!(
        out["troubles"][0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("переподключите Upwork")),
        "{out}"
    );

    sql(
        &dir,
        "UPDATE platform SET mail_from = '' WHERE key = 'upwork'",
    );
    net.borrow_mut().log.clear();
    let (out, events) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["nibwright"], json!({"platforms": 0}), "{out}");
    assert!(events.is_empty());
    assert!(net.borrow().log.is_empty(), "{:?}", net.borrow().log);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fictional Upwork gigs in arrival order: title, budget and snippet. With `min_score` 4 they
/// score 5, 0, 9, -1 and 5.
const NOTIFY_GIGS: [(&str, &str, &str); 5] = [
    (
        "Python chatbot on LangGraph for a fictional bookshop's catalogue and its opening hours",
        "$15-$25/hr",
        "A fictional bookshop wants answers about its catalogue...",
    ),
    (
        "Logo and a small set of brand colours for a fictional tea room opening in the old town",
        "$150 fixed",
        "A fictional tea room needs a logo...",
    ),
    (
        "Rust LLM evals harness for a fictional bakery's ordering assistant with nightly reports",
        "$60-$80/hr",
        "A fictional bakery wants nightly reports on its ordering assistant...",
    ),
    (
        "Python script to tidy a fictional bookshop's spreadsheets and export the weekly CSV files",
        "$15-$25/hr",
        "A fictional bookshop keeps its sales in many spreadsheets...",
    ),
    (
        "Claude MCP server for a fictional clinic's appointment book, written in plain TypeScript",
        "$800 fixed",
        "A fictional clinic wants its appointment book reachable from its assistant...",
    ),
];

/// The Nibwright match id of `NOTIFY_GIGS[n]`; its link is 70 characters.
fn notify_id(n: usize) -> String {
    format!("cfictnotify{n:02}aaaabbbbccdde")
}

/// The plain-text card of `NOTIFY_GIGS[n]` found by the Nibwright search `search`.
fn notify_card(n: usize, search: &str) -> String {
    let (title, budget, snippet) = NOTIFY_GIGS[n];
    format!(
        "{title}\n{budget} · Fictland · search: {search}\nMatch 0.70\n{snippet}\nReview and draft › https://app.nibwright.com/dashboard/matches/{}\n\n",
        notify_id(n)
    )
}

/// A network whose one Nibwright alert `id` lists `cards`.
fn notify_net(id: &str, cards: &[String]) -> Rc<RefCell<Net>> {
    let subject = format!("{} new job matches", cards.len());
    let text = format!("{subject}\n\n{}", cards.concat());
    mail_net(&[(id, message(id, NIB_FROM, &subject, Some(&text), None))])
}

#[test]
fn a_poll_notify_lists_the_best_new_gigs_with_whole_links_within_the_limit() {
    let dir = ready("fetch-notify-best");
    let cards: Vec<String> = (0..NOTIFY_GIGS.len())
        .map(|n| notify_card(n, "Fict broad"))
        .collect();
    let net = notify_net("n-5", &cards);
    let (out, notes) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["added"], json!(5), "{out}");
    assert_eq!(notes.len(), 1, "one notify: {notes:?}");
    let text = &notes[0];
    assert!(text.chars().count() <= NOTIFY_MAX, "{text}");
    let mut lines: Vec<&str> = text.lines().collect();
    let more = lines
        .last()
        .and_then(|l| l.strip_prefix('+'))
        .and_then(|l| l.strip_suffix(" more"))
        .map(|n| n.parse::<usize>().expect("the count of +N more"));
    if more.is_some() {
        lines.pop();
    }
    assert!(lines.len() >= 2, "{text}");
    assert_eq!(lines.len() + more.unwrap_or(0), 3, "{text}");
    let best = [(2, 9), (0, 5), (4, 5)];
    for (line, (n, score)) in lines.iter().zip(best) {
        let (title, budget, _) = NOTIFY_GIGS[n];
        let tail = format!(
            " · {budget} · https://app.nibwright.com/dashboard/matches/{}",
            notify_id(n)
        );
        let cut = line
            .strip_prefix(&format!("Upwork, score {score}: "))
            .and_then(|l| l.strip_suffix(&tail))
            .unwrap_or_else(|| panic!("gig {n} with its whole link: {line}\n{text}"));
        assert!(cut.chars().count() <= 80, "{line}");
        let kept = cut
            .strip_suffix('…')
            .expect("a cut title ends with an ellipsis");
        assert!(title.starts_with(kept), "{line}");
    }
    for below in [1, 3] {
        assert!(!text.contains(&notify_id(below)), "below min_score: {text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_nibwright_gig_scores_on_its_title_and_snippet_and_below_min_score_wakes_nobody() {
    let dir = ready("fetch-notify-below");
    let cards = [notify_card(1, "Rust broad"), notify_card(3, "Rust broad")];
    let net = notify_net("n-6", &cards);
    let (out, notes) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["added"], json!(2), "{out}");
    assert_eq!(out["skipped"], json!(2), "{out}");
    assert!(
        notes.is_empty(),
        "no gig at min_score, no notify: {notes:?}"
    );
    let conn = store::open(&dir).expect("store opens");
    for n in [1, 3] {
        let (body, reasons, extra): (String, String, String) = conn
            .query_row(
                "SELECT body, score_reasons, extra FROM gig WHERE external_id = ?1",
                [notify_id(n)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("the gig");
        assert_eq!(body, NOTIFY_GIGS[n].2, "the snippet alone");
        let reasons: Vec<String> = serde_json::from_str(&reasons).expect("reasons");
        assert!(
            !reasons.iter().any(|r| r.starts_with("rust ")),
            "the search name does not score: {reasons:?}"
        );
        let extra: Value = serde_json::from_str(&extra).expect("extra");
        assert_eq!(
            (extra["search"].clone(), extra["match"].clone()),
            (json!("Rust broad"), json!("0.70"))
        );
    }
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_notify_only_gig_at_min_score_is_listed_in_the_owners_language() {
    let dir = ready("fetch-notify-only");
    sql(
        &dir,
        "UPDATE platform SET mode = 'notify_only' WHERE key = 'upwork'",
    );
    let net = notify_net("n-7", &[notify_card(2, "Fict broad")]);
    let (out, notes) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        true,
    );
    assert_eq!(out["need_draft"], json!([]), "{out}");
    assert_eq!(
        notes,
        [
            "Upwork, оценка 9: Rust LLM evals harness for a fictional bakery's ordering assistant with nightly… · $60-$80/hr · https://app.nibwright.com/dashboard/matches/cfictnotify02aaaabbbbccdde"
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The fictional Nibwright session the owner seeds, and the one a match page rolls it to.
const SESSION_ONE: &str = "fixture-session-one";
const SESSION_TWO: &str = "fixture-session-two";
/// The match ids of the two linked cards of `NIB_PLAIN`.
const MATCH_ONE: &str = "cfictmatch0001aaaabbbbcc";
const MATCH_TWO: &str = "cfictmatch0002aaaabbbbcc";

/// The owner's client call of `side_hustle_nibwright_session` with `token`; answers its result.
fn seed_session(dir: &Path, token: &str) -> Value {
    let mut request = call(
        dir,
        "side_hustle_nibwright_session",
        json!({ "token": token }),
    );
    request["face"] = json!("client");
    ok(run(&request))
}

/// The `Cookie` header that carries `token`.
fn session_cookie(token: &str) -> String {
    format!("{}={token}", nibwright::COOKIE)
}

/// A `Set-Cookie` rolling the session to `token`.
fn rolled_cookie(token: &str) -> String {
    format!(
        "{}={token}; Path=/; Expires=Fri, 19 Jan 2029 10:00:00 GMT; HttpOnly; Secure; SameSite=Lax",
        nibwright::COOKIE
    )
}

/// The scripted route of the match page `id`.
fn match_route(id: &str) -> String {
    format!("{} /dashboard/matches/{id}", nibwright::HOST)
}

/// A reply of `status` with `headers` and `body`.
fn page(status: u16, headers: &[(&str, &str)], body: &str) -> Reply {
    Reply {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), (*v).to_owned()))
            .collect(),
        body: body.as_bytes().to_vec(),
    }
}

/// A fictional match page linking the Upwork job `job` (`<slug>_~0<key>`) twice, after a link
/// with no job key and one whose key is too short.
fn match_page(job: &str) -> String {
    format!(
        "<html><body><a href=\"https://www.upwork.com/jobs/search\">Find work</a><p>Draft note: https://www.upwork.com/jobs/Fict-draft_~0123</p><h1>Fictional match</h1><a href=\"https://www.upwork.com/jobs/{job}?referrer=nibwright\">Open on Upwork</a><p>Proposal</p><a href=\"https://www.upwork.com/jobs/{job}\">Upwork</a></body></html>"
    )
}

/// The requests of a run to Nibwright's app.
fn nibwright_requests(net: &Rc<RefCell<Net>>) -> Vec<String> {
    net.borrow()
        .log
        .iter()
        .filter(|l| l.contains(nibwright::HOST))
        .cloned()
        .collect()
}

/// The url and `extra` of the Upwork gig of match `id`.
fn upwork_gig(dir: &Path, id: &str) -> (String, Value) {
    let (url, extra): (String, String) = store::open(dir)
        .expect("store opens")
        .query_row(
            "SELECT url, extra FROM gig WHERE platform = 'upwork' AND external_id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("the gig");
    (url, serde_json::from_str(&extra).expect("extra"))
}

fn match_link(id: &str) -> String {
    format!("https://app.nibwright.com/dashboard/matches/{id}")
}

/// A network whose one Nibwright alert lists the two linked cards of `NIB_PLAIN`.
fn plain_net() -> Rc<RefCell<Net>> {
    let alert = message("n-1", NIB_FROM, "3 new job matches", Some(NIB_PLAIN), None);
    mail_net(&[("n-1", alert)])
}

fn stored_session(dir: &Path) -> bool {
    let conn = store::open(dir).expect("store opens");
    nibwright::load(&conn).expect("session reads").is_some()
}

#[test]
fn a_new_nibwright_gig_links_to_its_upwork_job_and_keeps_the_rolled_session() {
    let dir = ready("nib-resolve");
    assert_eq!(seed_session(&dir, SESSION_ONE), json!({"saved": true}));
    let net = plain_net();
    let rolled = rolled_cookie(SESSION_TWO);
    net.borrow_mut().pages.insert(
        match_route(MATCH_ONE),
        page(
            200,
            &[
                ("Set-Cookie", "fict-pref=compact; Path=/"),
                ("Set-Cookie", &rolled),
            ],
            &match_page("Rust-LLM-agent-for-a-fictional-bakery_~021234567890123456789"),
        ),
    );
    net.borrow_mut().pages.insert(
        match_route(MATCH_TWO),
        page(
            200,
            &[],
            &match_page("Python-chatbot-with-LangGraph_~0abcdefghij12"),
        ),
    );
    let (out, notes) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["troubles"], json!([]), "{out}");
    assert_eq!(out["added"], json!(2), "{out}");
    assert_eq!(
        net.borrow().cookies,
        [session_cookie(SESSION_ONE), session_cookie(SESSION_TWO)],
        "the second page is opened with the rolled session"
    );
    let (url, extra) = upwork_gig(&dir, MATCH_ONE);
    assert_eq!(url, "https://www.upwork.com/jobs/~021234567890123456789");
    assert_eq!(extra["nibwright"], json!(match_link(MATCH_ONE)));
    assert_eq!(extra["search"], json!("Fict agents (alert only)"));
    let (url, extra) = upwork_gig(&dir, MATCH_TWO);
    assert_eq!(url, "https://www.upwork.com/jobs/~0abcdefghij12");
    assert_eq!(extra["nibwright"], json!(match_link(MATCH_TWO)));
    let urls: Vec<&str> = out["need_draft"]
        .as_array()
        .expect("need_draft[]")
        .iter()
        .map(|g| g["url"].as_str().expect("url"))
        .collect();
    assert_eq!(
        urls,
        [
            "https://www.upwork.com/jobs/~021234567890123456789",
            "https://www.upwork.com/jobs/~0abcdefghij12"
        ]
    );
    assert!(
        notes.len() == 1 && notes[0].contains("https://www.upwork.com/jobs/~021234567890123456789"),
        "{notes:?}"
    );

    // A later mail names the first match again and a new one: only the new one is opened, with
    // the session the last run stored.
    let repeat = NIB_PLAIN
        .replace(
            "Python chatbot with LangGraph",
            "Agentic evals harness in Rust",
        )
        .replace("cfictmatch0002", "cfictmatch0003");
    let second = message("n-2", NIB_FROM, "3 new job matches", Some(&repeat), None);
    let net = mail_net(&[("n-2", second)]);
    let (out, _) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(
        (out["added"].clone(), out["duplicates"].clone()),
        (json!(1), json!(1)),
        "{out}"
    );
    assert_eq!(
        nibwright_requests(&net),
        [format!(
            "GET {} /dashboard/matches/cfictmatch0003aaaabbbbcc",
            nibwright::HOST
        )],
        "a known match is not opened"
    );
    assert_eq!(net.borrow().cookies, [session_cookie(SESSION_TWO)]);
    assert_eq!(
        out["troubles"],
        json!([]),
        "a network error is no trouble: {out}"
    );
    assert_eq!(
        upwork_gig(&dir, "cfictmatch0003aaaabbbbcc").0,
        match_link("cfictmatch0003aaaabbbbcc")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_signed_out_session_is_cleared_and_named_once_and_no_page_follows() {
    let dir = ready("nib-signed-out");
    seed_session(&dir, SESSION_ONE);
    let net = plain_net();
    net.borrow_mut().pages.insert(
        match_route(MATCH_ONE),
        page(
            307,
            &[(
                "Location",
                "https://app.nibwright.com/login?callbackUrl=%2Fdashboard%2Fmatches%2Fcfictmatch0001aaaabbbbcc",
            )],
            "",
        ),
    );
    net.borrow_mut().pages.insert(
        match_route(MATCH_TWO),
        page(200, &[], &match_page("Python-chatbot_~0abcdefghij12")),
    );
    let (out, _) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["added"], json!(2), "{out}");
    let troubles = out["troubles"].as_array().expect("troubles[]");
    assert_eq!(troubles.len(), 1, "{out}");
    assert_eq!(
        (troubles[0]["source"].clone(), troubles[0]["code"].clone()),
        (json!("nibwright"), json!("nibwright_session"))
    );
    assert!(
        troubles[0]["message"].as_str().is_some_and(
            |m| m.contains("sign in to Nibwright again") && m.contains("nothing was sent")
        ),
        "{out}"
    );
    assert_eq!(nibwright_requests(&net).len(), 1, "{:?}", net.borrow().log);
    for id in [MATCH_ONE, MATCH_TWO] {
        assert_eq!(upwork_gig(&dir, id).0, match_link(id));
    }
    assert!(!stored_session(&dir), "the session is cleared");
    let trouble: String = store::open(&dir)
        .expect("store opens")
        .query_row(
            "SELECT trouble FROM fetch_state WHERE source = 'nibwright'",
            [],
            |r| r.get(0),
        )
        .expect("the nibwright row");
    assert!(trouble.starts_with("nibwright_session"), "{trouble}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_match_or_a_page_without_a_job_link_keeps_the_nibwright_link() {
    let dir = ready("nib-miss");
    seed_session(&dir, SESSION_ONE);
    let net = plain_net();
    net.borrow_mut()
        .pages
        .insert(match_route(MATCH_ONE), page(404, &[], "Not found"));
    net.borrow_mut().pages.insert(
        match_route(MATCH_TWO),
        page(
            200,
            &[],
            "<html><body><a href=\"https://www.upwork.com/jobs/search\">Find work</a></body></html>",
        ),
    );
    let (out, _) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["troubles"], json!([]), "{out}");
    assert_eq!(nibwright_requests(&net).len(), 2);
    for id in [MATCH_ONE, MATCH_TWO] {
        let (url, extra) = upwork_gig(&dir, id);
        assert_eq!(url, match_link(id));
        assert!(extra.get("nibwright").is_none(), "{extra}");
    }
    assert!(stored_session(&dir), "a miss keeps the session");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_stored_session_no_request_goes_to_nibwright() {
    let dir = ready("nib-no-session");
    assert_eq!(seed_session(&dir, SESSION_ONE), json!({"saved": true}));
    assert_eq!(seed_session(&dir, ""), json!({"saved": false}));
    let net = plain_net();
    let (out, _) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "host",
        json!({"sources": ["mail"]}),
        false,
    );
    assert_eq!(out["added"], json!(2), "{out}");
    assert_eq!(out["troubles"], json!([]), "{out}");
    assert!(
        nibwright_requests(&net).is_empty(),
        "{:?}",
        net.borrow().log
    );
    assert_eq!(upwork_gig(&dir, MATCH_ONE).0, match_link(MATCH_ONE));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A plain-text Nibwright card of a fictional job `n`, its match id unique to `n`.
fn many_card(n: usize) -> String {
    format!(
        "Rust agent job {n}\n$50-$70/hr · Fictland · search: Fict broad\nMatch 0.70\nA fictional job number {n}...\nReview and draft › https://app.nibwright.com/dashboard/matches/cfictmany{n:02}aaaabbbbccdd\n\n"
    )
}

#[test]
fn a_run_opens_at_most_twelve_match_pages() {
    let dir = ready("nib-cap");
    seed_session(&dir, SESSION_ONE);
    let mails: Vec<(String, Value)> = [0..6, 6..12, 12..13]
        .into_iter()
        .enumerate()
        .map(|(m, cards)| {
            let id = format!("n-cap-{m}");
            let text: String = cards.map(many_card).collect();
            let text = format!("New job matches\n\n{text}");
            let mail = message(&id, NIB_FROM, "New job matches", Some(&text), None);
            (id, mail)
        })
        .collect();
    let refs: Vec<(&str, Value)> = mails
        .iter()
        .map(|(id, m)| (id.as_str(), m.clone()))
        .collect();
    let net = mail_net(&refs);
    let (out, _) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["added"], json!(13), "{out}");
    assert_eq!(nibwright_requests(&net).len(), 12);
    assert_eq!(out["troubles"], json!([]), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_session_token_shows_in_no_answer_event_state_or_debug() {
    let dir = ready("nib-secret");
    let mut seen: Vec<String> = vec![seed_session(&dir, SESSION_ONE).to_string()];
    assert_eq!(seen[0], json!({"saved": true}).to_string());
    let debug = {
        let conn = store::open(&dir).expect("store opens");
        format!("{:?}", nibwright::load(&conn).expect("session reads"))
    };
    seen.push(debug);
    let net = plain_net();
    let rolled = rolled_cookie(SESSION_TWO);
    net.borrow_mut().pages.insert(
        match_route(MATCH_ONE),
        page(
            200,
            &[("Set-Cookie", &rolled)],
            &match_page("Rust-agent_~021234567890123456789"),
        ),
    );
    net.borrow_mut().pages.insert(
        match_route(MATCH_TWO),
        page(307, &[("Set-Cookie", &rolled), ("Location", "/login")], ""),
    );
    let (out, notes) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(
        out["troubles"][0]["code"],
        json!("nibwright_session"),
        "{out}"
    );
    assert_eq!(notes.len(), 1, "{notes:?}");
    seen.push(out.to_string());
    seen.extend(notes);
    seen.push(common::result(&dir, "side_hustle_feed", json!({})).to_string());
    let state: String = store::open(&dir)
        .expect("store opens")
        .query_row(
            "SELECT group_concat(source || ' ' || coalesce(cursor, '') || ' ' || trouble, '\n')
               FROM fetch_state",
            [],
            |r| r.get(0),
        )
        .expect("fetch_state");
    seen.push(state);
    let raw = format!("HTTP/1.1 200 OK\r\nSet-Cookie: {rolled}\r\nContent-Length: 2\r\n\r\nok");
    let reply = net::parse(raw.as_bytes()).expect("a reply");
    assert_eq!(reply.set_cookie(nibwright::COOKIE), Some(SESSION_TWO));
    seen.push(format!("{reply:?}"));
    for text in &seen {
        for token in [SESSION_ONE, SESSION_TWO] {
            assert!(!text.contains(token), "{token} in {text}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_notify_of_three_upwork_gigs_keeps_every_link_whole_within_the_limit() {
    let dir = ready("nib-notify");
    seed_session(&dir, SESSION_ONE);
    let gigs = [0, 2, 4];
    let cards: Vec<String> = gigs.iter().map(|&n| notify_card(n, "Fict broad")).collect();
    let net = notify_net("n-8", &cards);
    let key = |n: usize| format!("0221344065814583566{n:02}");
    for n in gigs {
        net.borrow_mut().pages.insert(
            match_route(&notify_id(n)),
            page(
                200,
                &[],
                &match_page(&format!("Fictional-job-{n}_~{}", key(n))),
            ),
        );
    }
    let (out, notes) = fetch_as(
        &dir,
        &net,
        Some("/run/broker.sock"),
        "client",
        nibwright_only(),
        false,
    );
    assert_eq!(out["added"], json!(3), "{out}");
    assert_eq!(notes.len(), 1, "{notes:?}");
    let text = &notes[0];
    assert!(text.chars().count() <= NOTIFY_MAX, "{text}");
    let mut lines: Vec<&str> = text.lines().collect();
    let more = lines
        .last()
        .and_then(|l| l.strip_prefix('+'))
        .and_then(|l| l.strip_suffix(" more"))
        .map(|n| n.parse::<usize>().expect("the count of +N more"));
    if more.is_some() {
        lines.pop();
    }
    assert_eq!(lines.len() + more.unwrap_or(0), 3, "{text}");
    for (line, n) in lines.iter().zip([2, 0, 4]) {
        let link = format!("https://www.upwork.com/jobs/~{}", key(n));
        assert!(line.ends_with(&format!(" · {link}")), "{line}\n{text}");
    }
    assert!(!text.contains("nibwright.com"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
