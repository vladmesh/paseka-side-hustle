//! The digest's free-text `budget` as pay: hourly, fixed or unknown, in USD cents. A currency
//! other than USD, or EUR without the request's rate, is unknown: an amount is never guessed.

/// How a gig pays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayKind {
    /// Per hour.
    Hourly,
    /// One price for the job.
    Fixed,
    /// Not stated, or not in a currency the program can convert.
    Unknown,
}

impl PayKind {
    /// The store's and the wire's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hourly => "hourly",
            Self::Fixed => "fixed",
            Self::Unknown => "unknown",
        }
    }
}

/// A parsed budget; the cents are `None` exactly when the kind is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pay {
    /// Hourly, fixed or unknown.
    pub kind: PayKind,
    /// The lower amount, USD cents.
    pub min_cents: Option<i64>,
    /// The upper amount, USD cents.
    pub max_cents: Option<i64>,
}

impl Pay {
    /// Pay the program cannot state.
    pub const UNKNOWN: Self = Self {
        kind: PayKind::Unknown,
        min_cents: None,
        max_cents: None,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Currency {
    Usd,
    Eur,
    Other,
}

const OTHER_SYMBOLS: &[char] = &[
    '£', '¥', '₹', '₽', '₩', '₪', '₱', '₦', '₫', '₴', '₸', '₺', '₣', '฿',
];

const OTHER_CODES: &[&str] = &[
    "aed", "aud", "brl", "cad", "chf", "cny", "czk", "dkk", "gbp", "hkd", "huf", "idr", "ils",
    "inr", "jpy", "krw", "kzt", "mxn", "ngn", "nok", "nzd", "php", "pkr", "pln", "rub", "sek",
    "sgd", "uah", "zar",
];

const HOUR_UNITS: &[&str] = &["h", "hr", "hrs", "hour"];
const OTHER_UNITS: &[&str] = &[
    "d", "day", "w", "wk", "week", "m", "mo", "month", "y", "yr", "year", "annum",
];
const HOUR_PHRASES: &[&str] = &["perhour", "anhour", "hourly"];
const OTHER_PHRASES: &[&str] = &[
    "perday", "perweek", "permonth", "peryear", "perannum", "daily", "weekly", "monthly", "yearly",
    "annual", "salary",
];

/// The pay stated by `text`; `eur_usd` converts an EUR amount, without it EUR is unknown.
pub fn parse(text: &str, eur_usd: Option<f64>) -> Pay {
    let lower = text.to_lowercase();
    let Some((low, high)) = amounts(&lower) else {
        return Pay::UNKNOWN;
    };
    let factor = match (currency(&lower), eur_usd) {
        (Some(Currency::Usd), _) => 1.0,
        (Some(Currency::Eur), Some(rate)) => rate,
        _ => return Pay::UNKNOWN,
    };
    let kind = match period(&lower) {
        Some(true) => PayKind::Hourly,
        None => PayKind::Fixed,
        Some(false) => return Pay::UNKNOWN,
    };
    let cents = |amount: f64| (amount * factor * 100.0).round() as i64;
    Pay {
        kind,
        min_cents: Some(cents(low)),
        max_cents: Some(cents(high)),
    }
}

/// The one currency of `lower`; `None` when there is none, several, or one not USD or EUR.
fn currency(lower: &str) -> Option<Currency> {
    let mut found = Vec::new();
    let chars: Vec<char> = lower.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '€' {
            found.push(Currency::Eur);
        } else if OTHER_SYMBOLS.contains(&c) {
            found.push(Currency::Other);
        } else if c == '$' {
            let prefix: String = chars[..i]
                .iter()
                .rev()
                .take_while(|p| p.is_alphabetic())
                .collect();
            found.push(if prefix.is_empty() || prefix == "su" {
                Currency::Usd
            } else {
                Currency::Other
            });
        }
    }
    for word in lower.split(|c: char| !c.is_alphabetic()) {
        match word {
            "usd" => found.push(Currency::Usd),
            "eur" | "euro" | "euros" => found.push(Currency::Eur),
            w if OTHER_CODES.contains(&w) => found.push(Currency::Other),
            _ => {}
        }
    }
    let first = *found.first()?;
    (first != Currency::Other && found.iter().all(|c| *c == first)).then_some(first)
}

/// `Some(true)` for an hourly rate, `Some(false)` for another period, `None` for a job price.
fn period(lower: &str) -> Option<bool> {
    let compact: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    let units: Vec<String> = compact
        .split('/')
        .skip(1)
        .map(|after| after.chars().take_while(|c| c.is_alphabetic()).collect())
        .collect();
    let hourly = units.iter().any(|u| HOUR_UNITS.contains(&u.as_str()))
        || HOUR_PHRASES.iter().any(|p| compact.contains(p));
    let other = units.iter().any(|u| OTHER_UNITS.contains(&u.as_str()))
        || OTHER_PHRASES.iter().any(|p| compact.contains(p));
    match (hourly, other) {
        (true, false) => Some(true),
        (false, false) => None,
        _ => Some(false),
    }
}

/// One number of `chars` from `start`: its value, whether a `k` follows, and where it ends.
fn number(chars: &[char], start: usize) -> (f64, bool, usize) {
    let mut digits = String::new();
    let mut i = start;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            digits.push(c);
            i += 1;
        } else if c == ','
            && chars.len() >= i + 4
            && chars[i + 1..i + 4].iter().all(char::is_ascii_digit)
            && !chars.get(i + 4).is_some_and(char::is_ascii_digit)
        {
            i += 1;
        } else if c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit) {
            digits.push('.');
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                digits.push(chars[i]);
                i += 1;
            }
            break;
        } else {
            break;
        }
    }
    let kilo = chars.get(i) == Some(&'k') && !chars.get(i + 1).is_some_and(|c| c.is_alphabetic());
    let end = if kilo { i + 1 } else { i };
    (digits.parse().unwrap_or(0.0), kilo, end)
}

fn is_marker(c: char) -> bool {
    c == '$' || c == '€' || OTHER_SYMBOLS.contains(&c)
}

fn is_code(word: &str) -> bool {
    matches!(word, "usd" | "eur" | "euro" | "euros") || OTHER_CODES.contains(&word)
}

/// Whether a currency symbol or code stands right before `start`, spaces aside.
fn marked_before(chars: &[char], start: usize) -> bool {
    let end = chars[..start]
        .iter()
        .rposition(|c| !c.is_whitespace())
        .map_or(0, |i| i + 1);
    if end > 0 && is_marker(chars[end - 1]) {
        return true;
    }
    let word: String = chars[..end]
        .iter()
        .rev()
        .take_while(|c| c.is_alphabetic())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    is_code(&word)
}

/// Whether a currency symbol or code follows an amount ending at `end`, spaces aside, and is
/// not the prefix of a next amount.
fn marked_after(chars: &[char], end: usize) -> bool {
    let skip = |from: usize| {
        (from..chars.len())
            .find(|&i| !chars[i].is_whitespace())
            .unwrap_or(chars.len())
    };
    let at = skip(end);
    let Some(&c) = chars.get(at) else {
        return false;
    };
    let marker_end = if is_marker(c) {
        at + 1
    } else {
        let word: String = chars[at..]
            .iter()
            .take_while(|c| c.is_alphabetic())
            .collect();
        if !is_code(&word) {
            return false;
        }
        at + word.chars().count()
    };
    !chars
        .get(skip(marker_end))
        .is_some_and(char::is_ascii_digit)
}

/// The first amount of `lower` anchored to a currency symbol or code and, when a range follows
/// it, the second; else the first twice.
fn amounts(lower: &str) -> Option<(f64, f64)> {
    let chars: Vec<char> = lower.chars().collect();
    let (first, first_k, end) = (0..chars.len())
        .filter(|&i| {
            chars[i].is_ascii_digit()
                && !(i > 0 && (chars[i - 1].is_ascii_digit() || matches!(chars[i - 1], '.' | ',')))
        })
        .find_map(|i| {
            let found = number(&chars, i);
            (marked_before(&chars, i) || marked_after(&chars, found.2)).then_some(found)
        })?;
    let first_value = if first_k { first * 1000.0 } else { first };
    let Some(next) = (end..chars.len()).find(|&i| chars[i].is_ascii_digit()) else {
        return Some((first_value, first_value));
    };
    let between: String = chars[end..next].iter().collect();
    let joint = between
        .replace("usd", "")
        .replace("eur", "")
        .replace("us", "")
        .replace(['$', '€'], "");
    if !matches!(joint.trim(), "-" | "–" | "—" | "to") {
        return Some((first_value, first_value));
    }
    let (second, second_k, _) = number(&chars, next);
    let second_value = if second_k { second * 1000.0 } else { second };
    let low = if second_k && !first_k && first < second {
        first * 1000.0
    } else {
        first_value
    };
    Some((low.min(second_value), low.max(second_value)))
}
