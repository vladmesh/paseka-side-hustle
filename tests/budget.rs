//! The budget parser on the digest's free-text budgets.

use paseka_plugin_side_hustle::budget::{self, Pay, PayKind};

fn pay(kind: PayKind, min: i64, max: i64) -> Pay {
    Pay {
        kind,
        min_cents: Some(min),
        max_cents: Some(max),
    }
}

#[test]
fn budgets_parse_into_pay_kind_and_usd_cents() {
    use PayKind::{Fixed, Hourly};
    let table: &[(&str, Option<f64>, Pay)] = &[
        ("$40-60/hr", None, pay(Hourly, 4_000, 6_000)),
        ("$500 - $1,500", None, pay(Fixed, 50_000, 150_000)),
        ("€90/h", None, Pay::UNKNOWN),
        ("€90/h", Some(1.1), pay(Hourly, 9_900, 9_900)),
        ("USD 50 per hour", None, pay(Hourly, 5_000, 5_000)),
        ("$2k-3k", None, pay(Fixed, 200_000, 300_000)),
        ("$2-3K", None, pay(Fixed, 200_000, 300_000)),
        ("$750", None, pay(Fixed, 75_000, 75_000)),
        ("US$ 1,200.50", None, pay(Fixed, 120_050, 120_050)),
        ("$45 / hour", None, pay(Hourly, 4_500, 4_500)),
        ("Hourly: $35", None, pay(Hourly, 3_500, 3_500)),
        ("$30 - 250 USD", None, pay(Fixed, 3_000, 25_000)),
        ("", None, Pay::UNKNOWN),
        ("Negotiable, depends on scope", None, Pay::UNKNOWN),
        ("£40/hr", None, Pay::UNKNOWN),
        ("$30 - 250 AUD", None, Pay::UNKNOWN),
        ("40-60/hr", None, Pay::UNKNOWN),
        ("$5,000/month", None, Pay::UNKNOWN),
        ("Team of 5, $40-60/hr", None, pay(Hourly, 4_000, 6_000)),
        ("3 devs, 50 USD per hour", None, pay(Hourly, 5_000, 5_000)),
        (
            "Budget for 2 pages: 300€",
            Some(1.1),
            pay(Fixed, 33_000, 33_000),
        ),
        ("Phase 2 of 3, $1.5k", None, pay(Fixed, 150_000, 150_000)),
        ("12 screens, rate open", None, Pay::UNKNOWN),
        ("$200 fixed", None, pay(Fixed, 20_000, 20_000)),
        ("$20-$35/hr", None, pay(Hourly, 2_000, 3_500)),
        ("$0 fixed", None, pay(Fixed, 0, 0)),
    ];
    for (text, eur_usd, want) in table {
        assert_eq!(budget::parse(text, *eur_usd), *want, "budget {text:?}");
    }
}
