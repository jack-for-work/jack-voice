use crate::Locale;
use n2words::{en_us, nb_no, pt_br};
use regex::{Captures, Regex};
use std::{borrow::Cow, sync::LazyLock};

pub const NUMBER_SPACE: char = '\u{a0}';

static MONTHS: LazyLock<Vec<[String; 3]>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/months.json")).expect("valid month names")
});
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    let months: Vec<_> = MONTHS
        .iter()
        .flatten()
        .map(|month| regex::escape(month))
        .collect();
    Regex::new(&format!(
        r"(?i)\b(?P<day>0?[1-9]|[12][0-9]|3[01])\.\s+(?P<month>{})\b",
        months.join("|")
    ))
    .expect("valid date pattern")
});
static ENGLISH: LazyLock<Regex> = LazyLock::new(|| tokens(Locale::En));
static BOKMAL: LazyLock<Regex> = LazyLock::new(|| tokens(Locale::Nb));
static PORTUGUESE: LazyLock<Regex> = LazyLock::new(|| tokens(Locale::Pt));

fn tokens(locale: Locale) -> Regex {
    let hour = r"(?:[01]?[0-9]|2[0-3])";
    let dotted_hour = if locale == Locale::En {
        r"0[0-9]"
    } else {
        hour
    };
    let (group, decimal) = match locale {
        Locale::En => (r"[, \u00a0\u202f]", r"\."),
        Locale::Nb | Locale::Pt => (r"[. \u00a0\u202f]", ","),
    };
    let number = format!(r"(?:[0-9]{{1,3}}(?:{group}[0-9]{{3}})+|[0-9]+)(?:{decimal}[0-9]+)?");
    Regex::new(&format!(
        concat!(
            r"(?i)(?P<clock>\b{hour}[:h][0-5][0-9]\b|\b{dotted_hour}\.[0-5][0-9]\b)",
            r"|(?P<prefix>R\$|\bNOK\b|\bkr\.?)\s*(?P<pref_amount>[-+]?{number})\b",
            r"|(?P<amount>[-+]?\b{number})\b(?:\s*(?P<suffix>kr|NOK)\b)?"
        ),
        hour = hour,
        dotted_hour = dotted_hour,
        number = number
    ))
    .expect("valid number pattern")
}

pub fn protect_dates(text: &str) -> Cow<'_, str> {
    // CommonMark otherwise treats a leading date as an ordered-list marker.
    DATE.replace_all(text, r"${day}\. ${month}")
}

pub fn normalize(text: &str, locale: Locale) -> String {
    let dates = DATE.replace_all(text, |matched: &Captures<'_>| {
        let day = matched["day"].parse::<u32>().expect("matched numeric day");
        let source = matched["month"].to_lowercase();
        let month = MONTHS
            .iter()
            .find(|names| names.iter().any(|name| name.to_lowercase() == source))
            .expect("matched month");
        let spoken = match locale {
            Locale::En => format!("{} of {}", en_us::to_ordinal(day).unwrap(), month[0]),
            Locale::Nb => format!("{} {}", nb_no::to_ordinal(day).unwrap(), month[1]),
            Locale::Pt => {
                let day = if day == 1 {
                    "primeiro".to_owned()
                } else {
                    pt_br::to_cardinal(day).unwrap()
                };
                format!("{day} de {}", month[2])
            }
        };
        bind_words(&spoken)
    });

    let pattern = match locale {
        Locale::En => &*ENGLISH,
        Locale::Nb => &*BOKMAL,
        Locale::Pt => &*PORTUGUESE,
    };
    pattern
        .replace_all(&dates, |matched: &Captures<'_>| {
            if let Some(time) = matched.name("clock") {
                return bind_words(&clock(time.as_str(), locale));
            }
            let (digits, currency) = if let Some(prefix) = matched.name("prefix") {
                (&matched["pref_amount"], Some(prefix.as_str()))
            } else {
                (
                    &matched["amount"],
                    matched.name("suffix").map(|suffix| suffix.as_str()),
                )
            };
            let value = ungroup(digits, locale);
            let spoken = match currency {
                Some(currency) => amount(&value, currency.eq_ignore_ascii_case("R$"), locale),
                None => cardinal(&value, locale),
            };
            bind_words(&spoken)
        })
        .into_owned()
}

fn bind_words(spoken: &str) -> String {
    // Keep amounts, clock readings and dates together when selecting speech chunks.
    spoken.replace(' ', "\u{a0}")
}

fn ungroup(value: &str, locale: Locale) -> String {
    match locale {
        Locale::En => value.replace([',', ' ', '\u{a0}', '\u{202f}'], ""),
        Locale::Nb | Locale::Pt => value
            .replace(['.', ' ', '\u{a0}', '\u{202f}'], "")
            .replace(',', "."),
    }
}

fn cardinal(value: &str, locale: Locale) -> String {
    let spell = |value: &str| match locale {
        Locale::En => en_us::to_cardinal(value),
        Locale::Nb => nb_no::to_cardinal(value),
        Locale::Pt => pt_br::to_cardinal(value),
    };
    // Bound big-integer parsing. Very long identifiers are spoken one digit at a time.
    if value.len() <= 64
        && let Ok(words) = spell(value)
    {
        return words.replace(',', "");
    }
    value
        .chars()
        .map(|digit| spell(digit.encode_utf8(&mut [0; 4])).unwrap_or_else(|_| digit.to_string()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn clock(time: &str, locale: Locale) -> String {
    let (hour, minute) = time
        .split_once([':', '.', 'h', 'H'])
        .expect("matched a clock");
    let hours = cardinal(hour, locale);
    let minutes = cardinal(minute, locale);
    match (locale, minute) {
        (Locale::En, "00") => format!("{hours} o'clock"),
        (Locale::Nb, "00") => hours,
        (Locale::Pt, "00") => format!("{hours} em ponto"),
        (Locale::En, value) if value.starts_with('0') => format!("{hours} oh {minutes}"),
        (Locale::Nb, value) if value.starts_with('0') => format!("{hours} null {minutes}"),
        (Locale::Pt, _) => format!("{hours} e {minutes}"),
        _ => format!("{hours} {minutes}"),
    }
}

fn amount(value: &str, reais: bool, locale: Locale) -> String {
    let (major, fractional) = value.split_once('.').unwrap_or((value, ""));
    let (one, many, minor_one, minor_many, and) = match (locale, reais) {
        (Locale::En, false) => ("krone", "kroner", "ore", "ore", "and"),
        (Locale::Nb, false) => ("krone", "kroner", "øre", "øre", "og"),
        (Locale::Pt, false) => ("coroa norueguesa", "coroas norueguesas", "øre", "øre", "e"),
        (Locale::En, true) => ("real", "reais", "centavo", "centavos", "and"),
        (Locale::Nb, true) => ("real", "reais", "centavo", "centavos", "og"),
        (Locale::Pt, true) => ("real", "reais", "centavo", "centavos", "e"),
    };
    let unit = if major.parse::<i32>().is_ok_and(|n| n == 1 || n == -1) {
        one
    } else {
        many
    };
    if fractional.len() > 2 {
        return format!("{} {unit}", cardinal(value, locale));
    }
    let words = cardinal(major, locale);
    let minor = match fractional.parse::<u8>() {
        Ok(minor) if fractional.len() == 1 => minor * 10,
        Ok(minor) => minor,
        Err(_) => 0,
    };
    if minor == 0 {
        return format!("{words} {unit}");
    }
    let minor_unit = if minor == 1 { minor_one } else { minor_many };
    format!(
        "{words} {unit} {and} {} {minor_unit}",
        cardinal(&minor.to_string(), locale)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_in_each_reply_locale() {
        let cases = [
            (
                Locale::En,
                "11,500 kroner",
                "eleven thousand five hundred kroner",
            ),
            (Locale::En, "2,000", "two thousand"),
            (Locale::En, "1,700", "one thousand seven hundred"),
            (Locale::En, "NOK 20.50", "twenty kroner and fifty ore"),
            (Locale::En, "6:40", "six forty"),
            (Locale::En, "06.40", "six forty"),
            (Locale::En, "6h40", "six forty"),
            (Locale::En, "15. mars", "fifteenth of March"),
            (
                Locale::Nb,
                "11 500 kroner",
                "elleve tusen fem hundre kroner",
            ),
            (
                Locale::Nb,
                "11\u{202f}500 kr",
                "elleve tusen fem hundre kroner",
            ),
            (Locale::Nb, "kr. 2,50", "to kroner og femti øre"),
            (Locale::Nb, "6:40", "seks førti"),
            (Locale::Nb, "06.40", "seks førti"),
            (Locale::Nb, "6h40", "seks førti"),
            (Locale::Nb, "15. mars", "femtende mars"),
            (Locale::Pt, "11.500", "onze mil e quinhentos"),
            (
                Locale::Pt,
                "2 mil e 320 mil",
                "dois mil e trezentos e vinte mil",
            ),
            (
                Locale::Pt,
                "R$ 2.450",
                "dois mil quatrocentos e cinquenta reais",
            ),
            (Locale::Pt, "R$ 1,01", "um real e um centavo"),
            (Locale::Pt, "6:40", "seis e quarenta"),
            (Locale::Pt, "06.40", "seis e quarenta"),
            (Locale::Pt, "6h40", "seis e quarenta"),
            (Locale::Pt, "15. mars", "quinze de março"),
        ];
        for (locale, source, expected) in cases {
            assert_eq!(
                normalize(source, locale).replace(NUMBER_SPACE, " "),
                expected,
                "{locale:?}: {source}"
            );
        }
    }
}
