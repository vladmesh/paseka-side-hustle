//! Job-alert mail as gigs: a Gmail API message (`format=full`) to its sender, subject, time,
//! plain text and HTML, and the alert of a platform to one item per gig with the mail's own text.
//! Only a platform with a parser here reads mail (`platform.mail_from`); any other mail is left.

use serde_json::{Map, Value, json};

use crate::ingest::Item;

/// A mail as the fetch reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mail {
    /// The Gmail message id.
    pub id: String,
    /// The sender's address, lowercased.
    pub from: String,
    /// The subject.
    pub subject: String,
    /// Gmail's `internalDate`, Unix seconds.
    pub at: i64,
    /// The text: the `text/plain` part, else the `text/html` part as text.
    pub text: String,
    /// The raw `text/html` part, empty when there is none.
    pub html: String,
}

/// The bytes of base64url (or standard base64) `text`, padding and line breaks ignored.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn header<'a>(part: &'a Value, name: &str) -> &'a str {
    part["headers"]
        .as_array()
        .and_then(|hs| {
            hs.iter().find(|h| {
                h["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
        })
        .and_then(|h| h["value"].as_str())
        .unwrap_or_default()
}

/// The first part of `mime` type in the tree under `part`, decoded.
fn body_of(part: &Value, mime: &str) -> Option<String> {
    if part["mimeType"]
        .as_str()
        .is_some_and(|m| m.eq_ignore_ascii_case(mime))
        && let Some(data) = part["body"]["data"].as_str()
    {
        return base64_decode(data).map(|b| String::from_utf8_lossy(&b).into_owned());
    }
    part["parts"]
        .as_array()?
        .iter()
        .find_map(|p| body_of(p, mime))
}

/// The address inside `From`: the text between `<` and `>`, else the whole, lowercased.
fn address(from: &str) -> String {
    let inner = match (from.rfind('<'), from.rfind('>')) {
        (Some(a), Some(b)) if a < b => &from[a + 1..b],
        _ => from,
    };
    inner.trim().to_lowercase()
}

/// The mail of a Gmail `format=full` message.
pub fn mail(message: &Value) -> Option<Mail> {
    let payload = &message["payload"];
    let html = body_of(payload, "text/html").unwrap_or_default();
    let text = body_of(payload, "text/plain").unwrap_or_else(|| html_text(&html));
    Some(Mail {
        id: message["id"].as_str()?.to_owned(),
        from: address(header(payload, "From")),
        subject: header(payload, "Subject").trim().to_owned(),
        at: message["internalDate"]
            .as_str()
            .and_then(|t| t.parse::<i64>().ok())
            .map_or(0, |ms| ms / 1000),
        text: text.replace("\r\n", "\n"),
        html,
    })
}

/// Whether `address` is at `domain` or one of its subdomains.
pub fn from_domain(address: &str, domain: &str) -> bool {
    let host = address.rsplit('@').next().unwrap_or_default();
    let domain = domain.trim().to_lowercase();
    !domain.is_empty() && (host == domain || host.ends_with(&format!(".{domain}")))
}

/// `html` as plain text: tags out, line breaks at block ends, the common entities decoded,
/// blank lines folded.
pub fn html_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[open + 1..open + close].trim().to_lowercase();
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let skip_to = match name.as_str() {
            "style" | "script" if !tag.starts_with('/') => {
                let end = format!("</{name}");
                rest[open..].to_lowercase().find(&end).map(|e| open + e)
            }
            _ => None,
        };
        if let Some(at) = skip_to {
            rest = &rest[at..];
            continue;
        }
        if matches!(
            name.as_str(),
            "br" | "p"
                | "div"
                | "li"
                | "tr"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "ul"
                | "ol"
        ) {
            out.push('\n');
        }
        if name == "li" && !tag.starts_with('/') {
            out.push_str("- ");
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    let decoded = entities(&out);
    let mut lines: Vec<&str> = Vec::new();
    for line in decoded.lines().map(str::trim) {
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail.find(';').filter(|e| *e <= 10);
        let decoded = end.and_then(|e| {
            let name = &tail[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "middot" => Some('·'),
                "rsaquo" => Some('›'),
                "zwnj" | "zwj" | "shy" => Some('\u{200b}'),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((c, e))
        });
        match decoded {
            Some((c, e)) => {
                if c != '\u{200b}' && c != '\u{34f}' {
                    out.push(c);
                }
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// What a platform's alert mail holds.
#[derive(Debug, Default)]
pub struct Alert {
    /// One item per gig the mail lists with its link.
    pub items: Vec<Item>,
    /// Gigs the mail counts but does not list.
    pub more: usize,
    /// Gigs the mail lists without a link, not taken.
    pub unlinked: usize,
    /// The mail says the platform's alerts stopped until the owner reconnects the account.
    pub reconnect: bool,
}

/// The parser of a platform's alert mail: what the mail holds.
pub fn alert(platform: &str, source: &str, mail: &Mail) -> Alert {
    match platform {
        "freelancer_com" => Alert {
            items: freelancer(source, mail),
            ..Alert::default()
        },
        "upwork" => nibwright(source, mail),
        _ => Alert::default(),
    }
}

/// A Freelancer.com «projects might interest you» mail: after its `Projects` rule, each project
/// is its title, `Budget:`, `Skills:` and `Description:` lines, ended by its `/projects/` link.
/// The item's text is the project's lines as the mail gives them.
pub fn freelancer(source: &str, mail: &Mail) -> Vec<Item> {
    let mut out = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    for line in mail.text.lines().map(str::trim) {
        if line.starts_with("=====") {
            block.clear();
            continue;
        }
        let path = line
            .strip_prefix("https://www.freelancer.com")
            .unwrap_or(line);
        if !path.starts_with("/projects/") {
            if !(line.is_empty() && block.is_empty()) {
                block.push(line);
            }
            continue;
        }
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let id = path
            .trim_start_matches('/')
            .trim_end_matches(".html")
            .to_owned();
        let lines: Vec<&str> = block.iter().copied().skip_while(|l| l.is_empty()).collect();
        block.clear();
        let Some(title) = lines.first() else {
            continue;
        };
        let Some(budget) = lines
            .iter()
            .find_map(|l| l.strip_prefix("Budget:").map(str::trim))
        else {
            continue;
        };
        let mut extra = Map::new();
        extra.insert("mail_id".to_owned(), json!(mail.id));
        if let Some(skills) = lines.iter().find_map(|l| l.strip_prefix("Skills:")) {
            extra.insert("skills".to_owned(), json!(skills.trim()));
        }
        out.push(Item {
            source: source.to_owned(),
            id,
            title: (*title).to_owned(),
            url: format!("https://www.freelancer.com{path}"),
            text: lines.join("\n").trim().to_owned(),
            posted: (mail.at > 0).then(|| json!(mail.at)),
            budget: budget.to_owned(),
            extra,
        });
    }
    out
}

/// The sender domain of Nibwright's job alerts.
pub const NIBWRIGHT: &str = "nibwright.com";
/// The link of a Nibwright match, before its id.
pub const NIBWRIGHT_MATCH: &str = "https://app.nibwright.com/dashboard/matches/";
/// The cards one Nibwright mail lists at most.
const NIBWRIGHT_CARDS: usize = 6;

/// The match id after the first Nibwright match link in `text`.
fn match_id(text: &str) -> Option<String> {
    let marker = "nibwright.com/dashboard/matches/";
    text.match_indices(marker).find_map(|(at, _)| {
        let id: String = text[at + marker.len()..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        (!id.is_empty()).then_some(id)
    })
}

/// `html` with the match link of each `<a>` written out as a line of its own at the link's end.
fn with_match_links(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(open) = lower[at..].find("<a").map(|i| at + i) {
        let starts_tag = lower[open + 2..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_whitespace() || c == '>');
        let tag_end = lower[open..].find('>').map(|i| open + i);
        let close = lower[open..].find("</a").map(|i| open + i);
        let (true, Some(tag_end), Some(close)) = (starts_tag, tag_end, close) else {
            out.push_str(&html[at..open + 2]);
            at = open + 2;
            continue;
        };
        out.push_str(&html[at..close]);
        if let Some(id) = match_id(&html[open..tag_end]) {
            out.push_str(&format!("<br>{NIBWRIGHT_MATCH}{id}<br>"));
        }
        at = close;
    }
    out.push_str(&html[at..]);
    out
}

/// The parts of a card's `<budget> · <country> · search: <name>` line, when `line` is one.
fn card_head(line: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = line.split('·').map(str::trim).collect();
    (parts.len() >= 2 && parts.iter().any(|p| p.starts_with("search:"))).then_some(parts)
}

/// The count of `And N more waiting in your dashboard.`, when `line` is it.
fn more_waiting(line: &str) -> Option<usize> {
    let rest = line.strip_prefix("And ")?;
    let (n, tail) = rest.split_once(' ')?;
    tail.starts_with("more waiting").then(|| n.parse().ok())?
}

/// A Nibwright alert of Upwork jobs: each card is its title, its `<budget> · <country> ·
/// search: <name>` line, `Match <score>`, a description snippet and the link of its match. The
/// item's text is the snippet alone, so the search name never scores. The match id comes from
/// the `text/plain` part when it carries the links, else from the hrefs of the `text/html` part.
/// Test digests and account alerts list no gig.
pub fn nibwright(source: &str, mail: &Mail) -> Alert {
    let mut out = Alert::default();
    if !from_domain(&mail.from, NIBWRIGHT) || mail.subject.starts_with("Test:") {
        return out;
    }
    if let Some(notice) = mail.subject.strip_prefix("Nibwright:") {
        out.reconnect = notice.to_lowercase().contains("reconnect");
        return out;
    }
    let text = if match_id(&mail.text).is_none() && !mail.html.is_empty() {
        html_text(&with_match_links(&mail.html))
    } else {
        mail.text.clone()
    };
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let is_link = |l: &str| match_id(l).is_some();
    let heads: Vec<(usize, usize, Vec<&str>)> = lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| {
            let parts = card_head(line)?;
            let title = (0..at)
                .rev()
                .find(|&i| !lines[i].is_empty() && !is_link(lines[i]))?;
            Some((title, at, parts))
        })
        .collect();
    let end_of_cards = lines
        .iter()
        .position(|l| more_waiting(l).is_some())
        .unwrap_or(lines.len());
    out.more = lines.iter().filter_map(|l| more_waiting(l)).sum();
    for (n, (title, head, parts)) in heads.iter().enumerate() {
        let (title, head) = (*title, *head);
        if n >= NIBWRIGHT_CARDS {
            out.more += 1;
            continue;
        }
        let end = heads
            .get(n + 1)
            .map_or(end_of_cards.max(head + 1), |next| next.0);
        let Some(id) = lines[title..end].iter().find_map(|l| match_id(l)) else {
            out.unlinked += 1;
            continue;
        };
        let mut snippet = Vec::new();
        let mut extra = Map::new();
        extra.insert("mail_id".to_owned(), json!(mail.id));
        if let Some(country) = parts[1..].iter().find(|p| !p.starts_with("search:")) {
            extra.insert("country".to_owned(), json!(country));
        }
        if let Some(search) = parts.iter().find_map(|p| p.strip_prefix("search:")) {
            extra.insert("search".to_owned(), json!(search.trim()));
        }
        for line in lines[head + 1..end].iter().filter(|l| !l.is_empty()) {
            if line.starts_with("Review and draft") || is_link(line) {
                break;
            }
            match line.strip_prefix("Match ") {
                Some(score) => {
                    extra.insert("match".to_owned(), json!(score.trim()));
                }
                None => snippet.push(*line),
            }
        }
        out.items.push(Item {
            source: source.to_owned(),
            url: format!("{NIBWRIGHT_MATCH}{id}"),
            id,
            title: lines[title].to_owned(),
            text: snippet.join("\n"),
            posted: (mail.at > 0).then(|| json!(mail.at)),
            budget: parts[0].to_owned(),
            extra,
        });
    }
    out
}
