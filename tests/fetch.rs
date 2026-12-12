//! The program's own fetch on a scripted network: the Himalayas feed by cursor, the job-alert
//! mail through a fictional Google grant, dedupe across runs, troubles instead of refusals, and
//! the Freelancer alert and HTML parsers on fictional mail.

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use common::{DAY, NOW, call, ok, ready, run};
use paseka_plugin_side_hustle::fetch::{self, FetchArgs};
use paseka_plugin_side_hustle::mail::{self, Mail};
use paseka_plugin_side_hustle::net::{Https, Reply};
use paseka_plugin_side_hustle::store;
use paseka_plugin_side_hustle::tools::Ctx;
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

/// The scripted network: one answer per `host path`, and the requests made.
#[derive(Default)]
struct Net {
    routes: BTreeMap<String, (u16, Value)>,
    log: Vec<String>,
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
        let key = format!("{host} {}", path.split("&q=").next().unwrap_or(path));
        let (status, value) = net
            .routes
            .get(&key)
            .cloned()
            .ok_or_else(|| format!("no route {key}"))?;
        Ok(Reply {
            status,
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
) -> (Value, usize) {
    let settings = settings();
    let secrets = secrets();
    let ctx = Ctx {
        now: NOW,
        day: DAY,
        ru: false,
        by_owner: false,
        by_host,
        settings: &settings,
        secrets: &secrets,
        broker,
    };
    let mut conn = store::open(dir).expect("store opens");
    let shared = Rc::clone(net);
    let mut connect =
        move |_: &str| -> Result<Box<dyn Https>, String> { Ok(Box::new(Fake(Rc::clone(&shared)))) };
    let done = fetch::fetch(&mut conn, &ctx, &FetchArgs::default(), &mut connect)
        .unwrap_or_else(|f| panic!("{}: {}", f.code, f.message));
    (done.result, done.events.len())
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
    assert_eq!(events, 1, "the host's run wakes the assistant once");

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
    assert_eq!(events, 0);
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
    assert_eq!(events, 0);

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
    };
    let items = mail::items("freelancer_com", "mail:Freelancer", &m);
    assert_eq!(items.len(), 2);
    assert_eq!(items[1].title, "Logo for a bakery");
    assert_eq!(items[1].budget, "€15 - €125 EUR");
    assert_eq!(
        items[1].text,
        "Logo for a bakery\nFeatured, Urgent\nBudget: €15 - €125 EUR\nSkills: Logo Design\nDescription:\nA fictional bakery needs a logo ..."
    );
    assert_eq!(items[1].extra["skills"], json!("Logo Design"));
    assert!(mail::items("upwork", "mail:Upwork", &m).is_empty());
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
