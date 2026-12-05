use crate::Locale;
use n2words::{en_us, nb_no, pt_br};
use regex::{Captures, Regex};
use std::{borrow::Cow, sync::LazyLock};

pub const NUMBER_SPACE: char = '\u{a0}';

const BOKMAL_ORDINALS: [&str; 31] = [
    "første",
    "andre",
    "tredje",
    "fjerde",
    "femte",
    "sjette",
    "sjuende",
    "åttende",
    "niende",
    "tiende",
    "ellevte",
    "tolvte",
    "trettende",
    "fjortende",
    "femtende",
    "sekstende",
    "syttende",
    "attende",
    "nittende",
    "tjuende",
    "tjueførste",
    "tjueandre",
    "tjuetredje",
    "tjuefjerde",
    "tjuefemte",
    "tjuesjette",
    "tjuesjuende",
    "tjueåttende",
    "tjueniende",
    "trettiende",
    "trettiførste",
];

static MONTHS: LazyLock<Vec<[String; 3]>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/months.json")).expect("valid month names")
});
static NAMED_DATE: LazyLock<Regex> = LazyLock::new(|| {
    let months: Vec<_> = MONTHS
        .iter()
        .flatten()
        .map(|month| regex::escape(month))
        .collect();
    Regex::new(&format!(
        r"(?i)\b(?P<day>0?[1-9]|[12][0-9]|3[01])(?P<dot>\.)?\s+(?P<month>{})\b",
        months.join("|")
    ))
    .expect("valid date pattern")
});
static ISO_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([0-9]{4})-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])\b")
        .expect("valid ISO date pattern")
});
static NUMERIC_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(0?[1-9]|[12][0-9]|3[01])([./])(0?[1-9]|1[0-2])([./])([0-9]{4})\b")
        .expect("valid numeric date pattern")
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
        Locale::En => (",", r"\."),
        Locale::Nb | Locale::Pt => (r"[. \u00a0\u202f]", ","),
    };
    let standalone_hour = if locale == Locale::Pt {
        r"|(?P<hour_only>\b[0-9]{1,2})h\b"
    } else {
        ""
    };
    let number = format!(r"(?:[0-9]{{1,3}}(?:{group}[0-9]{{3}})+|[0-9]+)(?:{decimal}[0-9]+)?");
    Regex::new(&format!(
        concat!(
            r"(?i)(?:(?P<clock>\b{hour}[:h][0-5][0-9]\b|\b{dotted_hour}\.[0-5][0-9]\b){standalone_hour})",
            r"(?P<clock_tail>(?:\.[0-9]+)+)?",
            r"|\b(?P<range_start>{number})[-–](?P<range_end>{number})\b",
            r"|(?P<prefix>R\$|\bNOK\b|\bkr\.?(?:\s+|\b))\s*(?P<pref_amount>[-+]?{number})\b",
            r"|(?P<amount>[-+]?\b{number})\b(?:\s*(?P<suffix>kr|NOK)\b)?"
        ),
        hour = hour, dotted_hour = dotted_hour, standalone_hour = standalone_hour, number = number
    )).expect("valid number pattern")
}

pub fn protect_dates(text: &str) -> Cow<'_, str> {
    // CommonMark otherwise treats a leading date as an ordered-list marker.
    NAMED_DATE.replace_all(text, |date: &Captures<'_>| {
        if date.name("dot").is_some() {
            format!("{}\\. {}", &date["day"], &date["month"])
        } else {
            date[0].to_owned()
        }
    })
}

fn date(locale: Locale, day: &str, month: &[String; 3], year: Option<&str>) -> String {
    let day = day.parse::<u32>().expect("matched numeric day");
    let mut spoken = match locale {
        Locale::En => format!("the {} of {}", en_us::to_ordinal(day).unwrap(), month[0]),
        Locale::Nb => format!("{} {}", BOKMAL_ORDINALS[day as usize - 1], month[1]),
        Locale::Pt => {
            let day = if day == 1 {
                "primeiro".to_owned()
            } else {
                pt_br::to_cardinal(day).unwrap()
            };
            format!("{day} de {}", month[2])
        }
    };
    if let Some(year) = year {
        spoken.push_str(if locale == Locale::Pt { " de " } else { " " });
        spoken.push_str(&read_year(year, locale));
    }
    bind_words(&spoken)
}

pub fn normalize(text: &str, locale: Locale) -> String {
    let iso = ISO_DATE.replace_all(text, |matched: &Captures<'_>| {
        let month = matched[2].parse::<usize>().unwrap();
        date(locale, &matched[3], &MONTHS[month - 1], Some(&matched[1]))
    });
    let numeric = NUMERIC_DATE.replace_all(&iso, |matched: &Captures<'_>| {
        if matched[2] != matched[4] || (&matched[2] == "/" && locale != Locale::Pt) {
            return matched[0].to_owned();
        }
        let month = matched[3].parse::<usize>().unwrap();
        date(locale, &matched[1], &MONTHS[month - 1], Some(&matched[5]))
    });
    let dates = NAMED_DATE.replace_all(&numeric, |matched: &Captures<'_>| {
        if locale != Locale::En && matched.name("dot").is_none() {
            return matched[0].to_owned();
        }
        let source = matched["month"].to_lowercase();
        let month = MONTHS
            .iter()
            .find(|names| names.iter().any(|name| name.to_lowercase() == source))
            .expect("matched month");
        date(locale, &matched["day"], month, None)
    });
    let pattern = match locale {
        Locale::En => &*ENGLISH,
        Locale::Nb => &*BOKMAL,
        Locale::Pt => &*PORTUGUESE,
    };
    pattern
        .replace_all(&dates, |matched: &Captures<'_>| {
            if matched.name("clock_tail").is_some() {
                return matched[0].to_owned();
            }
            if let Some(time) = matched.name("clock") {
                return bind_words(&clock(time.as_str(), locale));
            }
            if let Some(hour) = matched.name("hour_only") {
                let spoken = match hour.as_str().parse::<u8>().unwrap() {
                    1 => "uma hora".to_owned(),
                    2 => "duas horas".to_owned(),
                    14 => "catorze horas".to_owned(),
                    _ => format!("{} horas", cardinal(hour.as_str(), locale)),
                };
                return bind_words(&spoken);
            }
            if let Some(start) = matched.name("range_start") {
                let joiner = match locale {
                    Locale::En => "to",
                    Locale::Nb => "til",
                    Locale::Pt => "a",
                };
                let left = cardinal(&ungroup(start.as_str(), locale), locale);
                let right = cardinal(&ungroup(&matched["range_end"], locale), locale);
                return bind_words(&format!("{left} {joiner} {right}"));
            }
            let (digits, currency) = if let Some(prefix) = matched.name("prefix") {
                (matched.name("pref_amount").unwrap(), Some(prefix.as_str()))
            } else {
                (
                    matched.name("amount").unwrap(),
                    matched.name("suffix").map(|suffix| suffix.as_str()),
                )
            };
            let mut raw = digits.as_str();
            let mut separator = "";
            if raw.starts_with(['-', '+'])
                && dates[..digits.start()]
                    .chars()
                    .next_back()
                    .is_some_and(|before| {
                        !before.is_whitespace() && !matches!(before, '(' | '[' | '{')
                    })
            {
                (separator, raw) = raw.split_at(1);
            }
            let value = ungroup(raw, locale);
            let spoken = match currency {
                Some(currency) => amount(&value, currency.eq_ignore_ascii_case("R$"), locale),
                None if locale == Locale::En
                    && raw.len() == 4
                    && raw.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    read_year(raw, locale)
                }
                None => cardinal(&value, locale),
            };
            format!("{separator}{}", bind_words(&spoken))
        })
        .into_owned()
}

fn bind_words(spoken: &str) -> String {
    // Keep amounts, clock readings and dates together when selecting speech chunks.
    spoken.replace(' ', "\u{a0}")
}

fn ungroup(value: &str, locale: Locale) -> String {
    match locale {
        Locale::En => value.replace(',', ""),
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

fn read_year(value: &str, locale: Locale) -> String {
    let Ok(year @ 1100..=2999) = value.parse::<u32>() else {
        return cardinal(value, locale);
    };
    if locale != Locale::En || (2000..=2009).contains(&year) {
        return cardinal(value, locale);
    }
    let century = en_us::to_cardinal(year / 100).unwrap();
    let year_in_century = year % 100;
    match year_in_century {
        0 => format!("{century} hundred"),
        1..=9 => format!(
            "{century} oh {}",
            en_us::to_cardinal(year_in_century).unwrap()
        ),
        _ => format!("{century} {}", en_us::to_cardinal(year_in_century).unwrap()),
    }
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

fn portuguese_scale(word: &str) -> bool {
    word.ends_with("lhão") || word.ends_with("lhões")
}

fn feminine_portuguese(words: &str) -> String {
    // Million and larger scales are masculine nouns. Agreement resumes after the last one.
    let masculine_end = words
        .split_whitespace()
        .enumerate()
        .filter(|(_, word)| portuguese_scale(word))
        .last()
        .map(|(index, _)| index);
    words
        .split_whitespace()
        .enumerate()
        .map(|(index, word)| {
            if masculine_end.is_some_and(|end| index <= end) {
                return word.to_owned();
            }
            match word {
                "um" => "uma".into(),
                "dois" => "duas".into(),
                word if word.ends_with("entos") => format!("{}as", word.trim_end_matches("os")),
                word => word.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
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
    let words = cardinal(if fractional.len() > 2 { value } else { major }, locale);
    let scaled = locale == Locale::Pt
        && words
            .split_whitespace()
            .last()
            .is_some_and(portuguese_scale);
    let words = if locale == Locale::Pt && !reais {
        feminine_portuguese(&words)
    } else {
        words
    };
    let major_spoken = if scaled {
        format!("{words} de {unit}")
    } else {
        format!("{words} {unit}")
    };
    let minor = match fractional.parse::<u8>() {
        Ok(minor) if fractional.len() == 1 => minor * 10,
        Ok(minor) if fractional.len() == 2 => minor,
        _ => 0,
    };
    if minor == 0 {
        return major_spoken;
    }
    let only_minor = major
        .trim_start_matches(['+', '-'])
        .bytes()
        .all(|byte| byte == b'0');
    let minor_unit = if minor == 1 { minor_one } else { minor_many };
    let minor_value = if only_minor && major.starts_with('-') {
        format!("-{minor}")
    } else {
        minor.to_string()
    };
    let minor_spoken = format!("{} {minor_unit}", cardinal(&minor_value, locale));
    if only_minor {
        minor_spoken
    } else {
        format!("{major_spoken} {and} {minor_spoken}")
    }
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
            (Locale::En, "15. mars", "the fifteenth of March"),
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

#[cfg(test)]
mod review_tests {
    use super::*;

    fn check(locale: Locale, input: &str, expected: &str) {
        assert_eq!(
            normalize(input, locale).replace(NUMBER_SPACE, " "),
            expected,
            "{input}"
        );
    }

    #[test]
    fn bokmal_ordinals_through_the_end_of_the_month() {
        for (day, spoken) in [
            (20, "tjuende"),
            (21, "tjueførste"),
            (30, "trettiende"),
            (31, "trettiførste"),
        ] {
            check(
                Locale::Nb,
                &format!("{day}. mars"),
                &format!("{spoken} mars"),
            );
        }
    }

    #[test]
    fn distinguishes_signs_and_numeric_ranges() {
        check(Locale::En, "10-12", "ten to twelve");
        check(Locale::Nb, "10–12", "ti til tolv");
        check(Locale::Pt, "10-12", "dez a doze");
        check(Locale::En, "-12 and (-5)", "minus twelve and (minus five)");
        check(Locale::En, "A-12", "A-twelve");
    }

    #[test]
    fn reads_iso_dates() {
        check(
            Locale::En,
            "2026-12-05",
            "the fifth of December twenty twenty-six",
        );
        check(
            Locale::Nb,
            "2026-12-05",
            "femte desember to tusen og tjue-seks",
        );
        check(
            Locale::Pt,
            "2026-12-05",
            "cinco de dezembro de dois mil e vinte e seis",
        );
    }

    #[test]
    fn recognizes_dotted_and_slashed_dates_before_times() {
        check(
            Locale::Nb,
            "05.12.2026",
            "femte desember to tusen og tjue-seks",
        );
        for input in ["05.12.2026", "05/12/2026"] {
            check(
                Locale::Pt,
                input,
                "cinco de dezembro de dois mil e vinte e seis",
            );
        }
        check(Locale::Nb, "06.40.7", "06.40.7");
        check(Locale::Pt, "6:40.5", "6:40.5");
    }

    #[test]
    fn reads_portuguese_hours_without_minutes() {
        check(Locale::Pt, "14h", "catorze horas");
        check(Locale::Pt, "1h", "uma hora");
    }

    #[test]
    fn agrees_with_portuguese_currency_and_omits_zero_major_units() {
        check(Locale::Pt, "1 kr", "uma coroa norueguesa");
        check(Locale::Pt, "2 NOK", "duas coroas norueguesas");
        check(Locale::Pt, "R$ 1.000.000", "um milhão de reais");
        check(Locale::Pt, "R$ 0,99", "noventa e nove centavos");
        check(Locale::Nb, "0,5 kr", "femti øre");
    }

    #[test]
    fn reads_english_dates_and_years_and_keeps_separate_numbers() {
        check(Locale::En, "15 March", "the fifteenth of March");
        check(Locale::En, "2026", "twenty twenty-six");
        check(Locale::En, "12 500", "twelve five hundred");
    }
}

#[cfg(test)]
mod round_two_tests {
    use super::*;

    fn check(locale: Locale, input: &str, expected: &str) {
        assert_eq!(
            normalize(input, locale).replace(NUMBER_SPACE, " "),
            expected,
            "{input}"
        );
    }

    #[test]
    fn portuguese_composite_hours_are_feminine() {
        check(Locale::Pt, "21h", "vinte e uma horas");
        check(Locale::Pt, "22h", "vinte e duas horas");
    }

    #[test]
    fn reads_clock_seconds() {
        check(Locale::En, "10:30:45", "ten thirty and forty-five seconds");
        check(Locale::En, "12:00:00", "twelve o'clock");
        check(Locale::Nb, "10:30:01", "ti tretti og ett sekund");
        check(Locale::Pt, "12:00:00", "doze em ponto");
    }

    #[test]
    fn separates_year_ranges_from_phone_numbers() {
        check(
            Locale::En,
            "2019-2026",
            "twenty nineteen to twenty twenty-six",
        );
        check(Locale::En, "980-5", "nine hundred eighty to five");
        check(Locale::En, "8000-12", "eight zero zero zero one two");
        check(
            Locale::En,
            "202-555-0198",
            "two zero two five five five zero one nine eight",
        );
        check(
            Locale::En,
            "(202) 555-0198",
            "two zero two five five five zero one nine eight",
        );
    }

    #[test]
    fn uses_us_order_for_english_numeric_dates() {
        check(Locale::En, "12/05/2026", "December fifth twenty twenty-six");
        check(
            Locale::En,
            "05/31/2026",
            "May thirty-first twenty twenty-six",
        );
    }

    #[test]
    fn recognizes_spelled_currencies_and_portuguese_scales() {
        check(Locale::Pt, "2 coroas", "duas coroas");
        check(Locale::Pt, "21 coroa", "vinte e uma coroas");
        check(Locale::Pt, "1 reais", "um real");
        check(Locale::Pt, "2 real", "dois reais");
        check(Locale::Nb, "1 kroner", "en krone");
        check(Locale::Pt, "1 milhão kr", "um milhão de coroas norueguesas");
    }

    #[test]
    fn reads_each_version_component() {
        check(Locale::En, "1.2.3", "one point two point three");
        check(Locale::En, "v1.2.3", "v one point two point three");
        check(Locale::Nb, "v1.2.3", "v en punktum to punktum tre");
        check(Locale::Pt, "v1.2.3", "v um ponto dois ponto três");
    }
}
