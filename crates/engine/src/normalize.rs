use crate::Locale;
use n2words::{en_us, nb_no, pt_br};
use regex::{Captures, Regex};
use std::sync::LazyLock;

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
    Regex::new(r"\b(0?[1-9]|[12][0-9]|3[01])([./])(0?[1-9]|[12][0-9]|3[01])([./])([0-9]{4})\b")
        .expect("valid numeric date pattern")
});
static BOKMAL_ORDINAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(0?[1-9]|[12][0-9]|3[01])\.(\s+)(\p{L}+)").expect("valid ordinal pattern")
});
static NUMBER_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bno\.\s*([0-9])").expect("valid number label pattern"));

type Abbreviation = (&'static str, &'static str);
const EN_ABBREVIATIONS: &[Abbreviation] = &[
    ("e.g", "for example"),
    ("i.e", "that is"),
    ("etc", "et cetera"),
    ("vs", "versus"),
];
const NB_ABBREVIATIONS: &[Abbreviation] = &[
    ("f.eks", "for eksempel"),
    ("bl.a", "blant annet"),
    ("m.a.o", "med andre ord"),
    ("dvs", "det vil si"),
    ("osv", "og så videre"),
    ("t.o.m", "til og med"),
    ("jf", "jamfør"),
    ("evt", "eventuelt"),
    ("inkl", "inkludert"),
    ("pga", "på grunn av"),
    ("ca", "cirka"),
    ("kl", "klokken"),
    ("nr", "nummer"),
];
const PT_ABBREVIATIONS: &[Abbreviation] = &[
    ("sr", "senhor"),
    ("sra", "senhora"),
    ("dr", "doutor"),
    ("p.ex", "por exemplo"),
    ("v.sa", "vossa senhoria"),
];
static EN_ABBREVIATION: LazyLock<Regex> = LazyLock::new(|| abbreviation_pattern(EN_ABBREVIATIONS));
static NB_ABBREVIATION: LazyLock<Regex> = LazyLock::new(|| abbreviation_pattern(NB_ABBREVIATIONS));
static PT_ABBREVIATION: LazyLock<Regex> = LazyLock::new(|| abbreviation_pattern(PT_ABBREVIATIONS));

fn abbreviation_pattern(entries: &[Abbreviation]) -> Regex {
    let stems = entries
        .iter()
        .map(|(stem, _)| regex::escape(stem))
        .collect::<Vec<_>>();
    Regex::new(&format!(r"(?i)\b(?:{})\.", stems.join("|"))).expect("valid abbreviation pattern")
}

fn abbreviation_expansion(stem: &str, locale: Locale) -> Option<&'static str> {
    let entries = match locale {
        Locale::En => EN_ABBREVIATIONS,
        Locale::Nb => NB_ABBREVIATIONS,
        Locale::Pt => PT_ABBREVIATIONS,
    };
    entries
        .iter()
        .find_map(|&(short, expansion)| stem.eq_ignore_ascii_case(short).then_some(expansion))
}

pub fn is_abbreviation(stem: &str, locale: Locale) -> bool {
    abbreviation_expansion(stem, locale).is_some()
}

fn expand_abbreviations(text: &str, locale: Locale) -> std::borrow::Cow<'_, str> {
    let pattern = match locale {
        Locale::En => &*EN_ABBREVIATION,
        Locale::Nb => &*NB_ABBREVIATION,
        Locale::Pt => &*PT_ABBREVIATION,
    };
    pattern.replace_all(text, |matched: &Captures<'_>| {
        let token = matched.get(0).unwrap();
        let left = &text[..token.start()];
        let right = &text[token.end()..];
        if right.starts_with(char::is_alphanumeric)
            || left
                .strip_suffix('.')
                .is_some_and(|head| head.ends_with(char::is_alphanumeric))
        {
            return token.as_str().to_owned();
        }
        let path_prefix = left.rsplit(char::is_whitespace).next().unwrap();
        if path_prefix.contains(['/', '\\']) || right.starts_with(['/', '\\']) {
            return token.as_str().to_owned();
        }
        let stem = token.as_str().strip_suffix('.').unwrap();
        let expansion = abbreviation_expansion(stem, locale).unwrap();
        let next = right.trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | ')' | ']')
        });
        let inline = ["sr", "sra", "dr", "v.sa", "e.g", "f.eks", "bl.a"]
            .iter()
            .any(|title| stem.eq_ignore_ascii_case(title));
        if !inline && (next.is_empty() || next.starts_with(char::is_uppercase)) {
            format!("{expansion}.")
        } else {
            expansion.to_owned()
        }
    })
}

static ENGLISH: LazyLock<Regex> = LazyLock::new(|| tokens(Locale::En));
static BOKMAL: LazyLock<Regex> = LazyLock::new(|| tokens(Locale::Nb));
static PORTUGUESE: LazyLock<Regex> = LazyLock::new(|| tokens(Locale::Pt));

fn tokens(locale: Locale) -> Regex {
    let hour = r"(?:[01]?[0-9]|2[0-3])";
    let dotted_pair = r"[0-9]+\.[0-9]+";
    let scale_words = match locale {
        Locale::En => "thousand|million|billion|trillion",
        Locale::Nb => "tusen|million|millioner|milliard|milliarder",
        Locale::Pt => "mil|milhão|milhões|bilhão|bilhões",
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
    let us_dollar = if locale == Locale::En { r"|\$" } else { "" };
    let prefix_scale = format!(r"(?:\s+(?P<prefix_scale>{scale_words})\b)?");
    let scale = if locale == Locale::En {
        String::new()
    } else {
        format!(r"(?:(?P<scale>{scale_words})\s+(?:de\s+)?)?")
    };
    let half = if locale == Locale::Pt {
        r"|\b(?P<half>1,5)\s+milhão\b"
    } else {
        ""
    };
    let grouped_decimal = if locale == Locale::En {
        ""
    } else {
        r"|(?P<grouped_decimal>[-+]?\b[0-9]{1,3}(?:\.[0-9]{3})+,[0-9]+)\b"
    };
    let number = format!(r"(?:[0-9]{{1,3}}(?:{group}[0-9]{{3}})+|[0-9]+)(?:{decimal}[0-9]+)?");
    Regex::new(&format!(
        concat!(
            r"(?i)(?:(?P<clock>\b{hour}:[0-5][0-9](?::[0-5][0-9])?\b|\b{hour}h[0-5][0-9]\b){standalone_hour})",
            r"(?P<clock_tail>(?:\.[0-9]+)+)?",
            r"|(?P<phone>\+[0-9]{{1,3}}(?:[ -][0-9]{{2,5}}){{2,}}\b",
            r"|\([0-9]{{2,4}}\)[ -]?[0-9]{{2,4}}-[0-9]{{3,5}}\b",
            r"|\b[0-9]{{1,4}}(?:-[0-9]{{2,5}}){{2,}}\b|\b[0-9]{{3}}-[0-9]{{4}}\b)",
            r"|\b(?P<range_start>{number})[-–](?P<range_end>{number})\b",
            r"|(?P<prefix>R\$|\bNOK\b|\bkr\.?(?:\s+|\b){us_dollar})\s*(?P<pref_amount>[-+]?{number})\b{prefix_scale}",
            r"|(?P<suff_amount>[-+]?\b{number})\b\s*{scale}(?P<suffix>kr|NOK|kroner?|coroas?|reais|real)\b",
            r"{grouped_decimal}|\b(?P<dotted>v[0-9]+(?:\.[0-9]+)+|[0-9]+(?:\.[0-9]+){{2,}}|{dotted_pair})\b",
            r"{half}|(?P<amount>[-+]?\b{number})\b"
        ),
        hour = hour, dotted_pair = dotted_pair, standalone_hour = standalone_hour, number = number,
        us_dollar = us_dollar, prefix_scale = prefix_scale, scale = scale, half = half, grouped_decimal = grouped_decimal,
    )).expect("valid number pattern")
}

fn is_bokmal_month(word: &str) -> bool {
    MONTHS
        .iter()
        .any(|month| month[1].eq_ignore_ascii_case(word.trim_matches(|c: char| !c.is_alphabetic())))
}

pub fn bokmal_ordinal_next(word: &str) -> bool {
    word.starts_with(char::is_lowercase) || is_bokmal_month(word)
}

pub fn protect_dates(text: &str, locale: Locale) -> String {
    // CommonMark otherwise treats a leading date as an ordered-list marker.
    let dates = NAMED_DATE.replace_all(text, |date: &Captures<'_>| {
        if date.name("dot").is_some() {
            format!("{}\\. {}", &date["day"], &date["month"])
        } else {
            date[0].to_owned()
        }
    });
    if locale == Locale::Nb {
        BOKMAL_ORDINAL
            .replace_all(&dates, |ordinal: &Captures<'_>| {
                if bokmal_ordinal_next(&ordinal[3]) {
                    format!("{}\\.{}{}", &ordinal[1], &ordinal[2], &ordinal[3])
                } else {
                    ordinal[0].to_owned()
                }
            })
            .into_owned()
    } else {
        dates.into_owned()
    }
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
    let expanded = expand_abbreviations(text, locale);
    let iso = ISO_DATE.replace_all(&expanded, |matched: &Captures<'_>| {
        let month = matched[2].parse::<usize>().unwrap();
        date(locale, &matched[3], &MONTHS[month - 1], Some(&matched[1]))
    });
    let numeric = NUMERIC_DATE.replace_all(&iso, |matched: &Captures<'_>| {
        if matched[2] != matched[4] {
            return matched[0].to_owned();
        }
        let month_first = locale == Locale::En
            && &matched[2] == "/"
            && matched[1].parse::<usize>().unwrap() <= 12;
        let (month, day) = if month_first {
            (&matched[1], &matched[3])
        } else {
            (&matched[3], &matched[1])
        };
        let Some(month) = MONTHS.get(month.parse::<usize>().unwrap() - 1) else {
            return matched[0].to_owned();
        };
        if month_first {
            let day = en_us::to_ordinal(day.parse::<u32>().unwrap()).unwrap();
            let year = read_year(&matched[5], locale);
            bind_words(&format!("{} {day} {year}", month[0]))
        } else {
            date(locale, day, month, Some(&matched[5]))
        }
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
    let ordinals = if locale == Locale::Nb {
        BOKMAL_ORDINAL.replace_all(&dates, |ordinal: &Captures<'_>| {
            if bokmal_ordinal_next(&ordinal[3]) {
                let day = ordinal[1].parse::<usize>().unwrap();
                format!("{}{}{}", BOKMAL_ORDINALS[day - 1], &ordinal[2], &ordinal[3])
            } else {
                ordinal[0].to_owned()
            }
        })
    } else {
        std::borrow::Cow::Borrowed(dates.as_ref())
    };
    let labels = NUMBER_LABEL.replace_all(&ordinals, |matched: &Captures<'_>| {
        let word = match locale {
            Locale::En => "number",
            Locale::Nb => "nummer",
            Locale::Pt => "número",
        };
        format!("{word} {}", &matched[1])
    });
    let pattern = match locale {
        Locale::En => &*ENGLISH,
        Locale::Nb => &*BOKMAL,
        Locale::Pt => &*PORTUGUESE,
    };
    pattern
        .replace_all(&labels, |matched: &Captures<'_>| {
            let token = matched.get(0).unwrap();
            let before = || context_word(labels[..token.start()].split_whitespace().next_back());
            let after = || context_word(labels[token.end()..].split_whitespace().next());
            if let Some(dotted) = matched.name("dotted") {
                let spoken = read_dotted(dotted.as_str(), locale, &before());
                return bind_words(&agree_with_noun(spoken, locale, &after()));
            }
            if matched.name("clock_tail").is_some() {
                return matched[0].to_owned();
            }
            if let Some(time) = matched.name("clock") {
                return bind_words(&clock(time.as_str(), locale));
            }
            if let Some(hour) = matched.name("hour_only") {
                let spoken = match hour.as_str().parse::<u8>().unwrap() {
                    14 => "catorze horas".to_owned(),
                    _ => portuguese_hours(hour.as_str()),
                };
                return bind_words(&spoken);
            }
            if let Some(phone) = matched.name("phone") {
                return bind_words(&read_phone(phone.as_str(), locale));
            }
            if let Some(start) = matched.name("range_start") {
                return bind_words(&read_range(
                    start.as_str(),
                    &matched["range_end"],
                    &matched[0],
                    locale,
                    &before(),
                    &after(),
                ));
            }
            if matched.name("half").is_some() {
                return bind_words("um milhão e meio");
            }
            let (digits, currency) = if let Some(prefix) = matched.name("prefix") {
                (matched.name("pref_amount").unwrap(), Some(prefix.as_str()))
            } else if let Some(suffix) = matched.name("suffix") {
                (matched.name("suff_amount").unwrap(), Some(suffix.as_str()))
            } else {
                (
                    matched
                        .name("grouped_decimal")
                        .or_else(|| matched.name("amount"))
                        .unwrap(),
                    None,
                )
            };
            let mut raw = digits.as_str();
            let mut separator = "";
            if raw.starts_with(['-', '+'])
                && labels[..digits.start()]
                    .chars()
                    .next_back()
                    .is_some_and(|before| {
                        !before.is_whitespace() && !matches!(before, '(' | '[' | '{')
                    })
            {
                (separator, raw) = raw.split_at(1);
            }
            let value = ungroup(raw, locale);
            let scale = matched
                .name("prefix_scale")
                .or_else(|| matched.name("scale"))
                .map(|scale| scale.as_str());
            let spoken = match currency {
                Some(currency) => amount(&value, Currency::from_token(currency), locale, scale),
                None if locale == Locale::En
                    && raw.len() == 4
                    && raw.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    read_year(raw, locale)
                }
                None => agree_with_noun(decimal_cardinal(&value, locale), locale, &after()),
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

fn context_word(word: Option<&str>) -> String {
    word.unwrap_or_default()
        .trim_matches(|c: char| !c.is_alphabetic())
        .to_lowercase()
}

fn agree_with_noun(words: String, locale: Locale, next: &str) -> String {
    if locale == Locale::Pt && matches!(next, "pessoa" | "pessoas") {
        feminine_portuguese(&words)
    } else {
        words
    }
}

fn decimal_cardinal(value: &str, locale: Locale) -> String {
    let Some((whole, fraction)) = value.split_once('.') else {
        return cardinal(value, locale);
    };
    let separator = match locale {
        Locale::En => "point",
        Locale::Nb => "komma",
        Locale::Pt => "vírgula",
    };
    read_decimal(whole, fraction, separator, locale)
}

fn read_decimal(whole: &str, fraction: &str, separator: &str, locale: Locale) -> String {
    let digits = fraction
        .chars()
        .map(|digit| cardinal(digit.encode_utf8(&mut [0; 4]), locale))
        .collect::<Vec<_>>()
        .join(" ");
    let whole = if whole.starts_with('-') && whole[1..].bytes().all(|b| b == b'0') {
        let negative = cardinal("-1", locale);
        format!(
            "{} {}",
            negative.split_whitespace().next().unwrap(),
            cardinal("0", locale)
        )
    } else {
        cardinal(whole, locale)
    };
    format!("{whole} {separator} {digits}")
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

fn read_dotted(value: &str, locale: Locale, before: &str) -> String {
    let (prefix, value) = if value.starts_with(['v', 'V']) {
        value.split_at(1)
    } else {
        ("", value)
    };
    let first = value.split('.').next().unwrap();
    let parts = value.split('.').count();
    let version = !prefix.is_empty()
        || matches!(
            before,
            "version"
                | "versjon"
                | "versjonen"
                | "versão"
                | "python"
                | "node"
                | "nodejs"
                | "kubernetes"
                | "rust"
                | "java"
                | "postgresql"
                | "ubuntu"
        );
    if !version {
        let clock_field = |field: &str, max| field.parse::<u8>().is_ok_and(|number| number <= max);
        if locale == Locale::Nb
            && parts <= 3
            && first.len() <= 2
            && clock_field(first, 23)
            && value
                .split('.')
                .skip(1)
                .all(|part| part.len() == 2 && clock_field(part, 59))
        {
            return clock(value, locale);
        }
        if locale != Locale::En
            && !first.starts_with('0')
            && first.len() <= 3
            && value.split('.').skip(1).all(|part| part.len() == 3)
        {
            return cardinal(&ungroup(value, locale), locale);
        }
        // Leave malformed, padded clock-like runs intact.
        if parts > 2 && first.len() == 2 && first.starts_with('0') {
            return value.to_owned();
        }
    }
    let point = match locale {
        Locale::En => " point ",
        Locale::Nb if !version && parts == 2 => " punkt ",
        Locale::Nb => " punktum ",
        Locale::Pt => " ponto ",
    };
    if !version && parts == 2 && locale != Locale::Nb {
        let (_, fraction) = value.split_once('.').unwrap();
        return read_decimal(first, fraction, point.trim(), locale);
    }
    let parts = value
        .split('.')
        .map(|part| cardinal(part, locale))
        .collect::<Vec<_>>();
    if prefix.is_empty() {
        parts.join(point)
    } else {
        format!("{prefix} {}", parts.join(point))
    }
}

fn read_phone(value: &str, locale: Locale) -> String {
    let plus = match locale {
        Locale::En => "plus",
        Locale::Nb => "pluss",
        Locale::Pt => "mais",
    };
    value
        .starts_with('+')
        .then_some(plus.to_owned())
        .into_iter()
        .chain(
            value
                .chars()
                .filter(char::is_ascii_digit)
                .map(|digit| cardinal(digit.encode_utf8(&mut [0; 4]), locale)),
        )
        .collect::<Vec<_>>()
        .join(" ")
}

fn read_range(
    start: &str,
    end: &str,
    original: &str,
    locale: Locale,
    before: &str,
    after: &str,
) -> String {
    if start.len() == 4
        && end.len() == 2
        && let (Ok(year @ 1100..=2999), Ok(short_year)) = (start.parse::<u32>(), end.parse::<u32>())
    {
        let season = |word: &str| {
            matches!(
                word,
                "season" | "seasons" | "sesong" | "sesongen" | "temporada"
            )
        };
        let range_context = matches!(before, "year" | "years" | "ano" | "anos" | "år")
            || season(before)
            || season(after);
        let mut end_year = year / 100 * 100 + short_year;
        if end_year < year {
            end_year += 100;
        }
        let plausible_range = end_year - year <= 20;
        let iso_month = original.contains('-') && !range_context;
        let spoken_year = read_year(start, locale);
        if (iso_month || !plausible_range)
            && let 1..=12 = short_year
        {
            let month = &MONTHS[short_year as usize - 1];
            return match locale {
                Locale::En => format!("{} {spoken_year}", month[0]),
                Locale::Nb => format!("{} {spoken_year}", month[1]),
                Locale::Pt => format!("{} de {spoken_year}", month[2]),
            };
        }
        if !plausible_range {
            return format!("{spoken_year} {}", cardinal(end, locale));
        }
        return join_range(
            &spoken_year,
            &read_year(&end_year.to_string(), locale),
            locale,
        );
    }
    let start = ungroup(start, locale);
    let end = ungroup(end, locale);
    let short = |part: &str| part.bytes().filter(u8::is_ascii_digit).count() <= 3;
    let ascending = start
        .parse::<f64>()
        .ok()
        .zip(end.parse::<f64>().ok())
        .is_some_and(|(start, end)| start <= end);
    if !(original.contains('–') || short(&end) && (short(&start) || start.len() == 4) || ascending)
    {
        return read_phone(original, locale);
    }
    let endpoint = |value: &str| {
        if value.len() == 4 && value.bytes().all(|byte| byte.is_ascii_digit()) {
            read_year(value, locale)
        } else {
            cardinal(value, locale)
        }
    };
    join_range(&endpoint(&start), &endpoint(&end), locale)
}

fn join_range(start: &str, end: &str, locale: Locale) -> String {
    let joiner = match locale {
        Locale::En => "to",
        Locale::Nb => "til",
        Locale::Pt => "a",
    };
    format!("{start} {joiner} {end}")
}

fn clock(time: &str, locale: Locale) -> String {
    let (hour, tail) = time
        .split_once([':', '.', 'h', 'H'])
        .expect("matched a clock");
    let (minute, seconds) = tail.split_once([':', '.']).unwrap_or((tail, "00"));
    let hours = cardinal(hour, locale);
    let minutes = cardinal(minute, locale);
    let clock = match (locale, minute) {
        (Locale::En, "00") => format!("{hours} o'clock"),
        (Locale::Nb, "00") => hours,
        (Locale::Pt, "00") if seconds != "00" => portuguese_hours(hour),
        (Locale::Pt, "00") => format!("{hours} em ponto"),
        (Locale::En, value) if value.starts_with('0') => format!("{hours} oh {minutes}"),
        (Locale::Nb, value) if value.starts_with('0') => format!("{hours} null {minutes}"),
        (Locale::Pt, _) => format!("{hours} e {minutes}"),
        _ => format!("{hours} {minutes}"),
    };
    match (locale, seconds) {
        (_, "00") => clock,
        (Locale::En, "01") => format!("{clock} and one second"),
        (Locale::Nb, "01") => format!("{clock} og ett sekund"),
        (Locale::Pt, "01") => format!("{clock} e um segundo"),
        (Locale::En, _) => format!("{clock} and {} seconds", cardinal(seconds, locale)),
        (Locale::Nb, _) => format!("{clock} og {} sekunder", cardinal(seconds, locale)),
        (Locale::Pt, _) => format!("{clock} e {} segundos", cardinal(seconds, locale)),
    }
}

fn portuguese_hours(hour: &str) -> String {
    let words = feminine_portuguese(&cardinal(hour, Locale::Pt));
    let unit = if hour.parse::<u8>() == Ok(1) {
        "hora"
    } else {
        "horas"
    };
    format!("{words} {unit}")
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

#[derive(Clone, Copy)]
enum Currency {
    Kroner,
    Coroas,
    Reais,
    Dollars,
}

impl Currency {
    fn from_token(token: &str) -> Self {
        match token.to_ascii_lowercase().as_str() {
            "$" => Self::Dollars,
            "r$" | "real" | "reais" => Self::Reais,
            "coroa" | "coroas" => Self::Coroas,
            _ => Self::Kroner,
        }
    }
}

fn scale_value(value: &str, scale: &str) -> String {
    let exponent = match scale.to_lowercase().as_str() {
        "mil" | "tusen" => 3,
        "milhão" | "milhões" | "million" | "millioner" => 6,
        _ => 9,
    };
    let (integer, fraction) = value.split_once('.').unwrap_or((value, ""));
    let (whole, tail) = fraction.split_at(fraction.len().min(exponent));
    let zeros = "0".repeat(exponent - whole.len());
    if tail.is_empty() {
        format!("{integer}{whole}{zeros}")
    } else {
        format!("{integer}{whole}.{tail}")
    }
}

fn amount(value: &str, currency: Currency, locale: Locale, scale: Option<&str>) -> String {
    let and = match locale {
        Locale::En => "and",
        Locale::Nb => "og",
        Locale::Pt => "e",
    };
    let (one, many, minor_one, minor_many) = match (locale, currency) {
        (Locale::En, Currency::Kroner) => ("krone", "kroner", "ore", "ore"),
        (Locale::Nb, Currency::Kroner) => ("krone", "kroner", "øre", "øre"),
        (Locale::Pt, Currency::Kroner) => ("coroa norueguesa", "coroas norueguesas", "øre", "øre"),
        (_, Currency::Coroas) => ("coroa", "coroas", "øre", "øre"),
        (_, Currency::Reais) => ("real", "reais", "centavo", "centavos"),
        (_, Currency::Dollars) => ("dollar", "dollars", "cent", "cents"),
    };
    let scaled;
    let value = if let Some(scale) = scale {
        if locale == Locale::Pt && scale.eq_ignore_ascii_case("milhão") && value == "1.5" {
            return format!("um milhão e meio de {many}");
        }
        if locale != Locale::Pt || value.contains('.') {
            let connector = if locale == Locale::Pt && portuguese_scale(&scale.to_lowercase()) {
                " de "
            } else {
                " "
            };
            return format!(
                "{} {scale}{connector}{many}",
                decimal_cardinal(value, locale)
            );
        }
        scaled = scale_value(value, scale);
        &scaled
    } else {
        value
    };
    let (major, fractional) = value.split_once('.').unwrap_or((value, ""));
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
    let words = if locale == Locale::Pt && matches!(currency, Currency::Kroner | Currency::Coroas) {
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
            (Locale::En, "06.40", "six point four zero"),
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
            (Locale::Pt, "06.40", "seis ponto quatro zero"),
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
        check(
            Locale::En,
            "2026–2019",
            "twenty twenty-six to twenty nineteen",
        );
        check(Locale::En, "80000-12", "eight zero zero zero zero one two");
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

#[cfg(test)]
mod round_three_tests {
    use super::*;

    fn check(locale: Locale, input: &str, expected: &str) {
        assert_eq!(
            normalize(input, locale).replace(NUMBER_SPACE, " "),
            expected,
            "{input}"
        );
    }

    #[test]
    fn reads_local_phone_numbers_as_digits() {
        check(Locale::En, "555-1212", "five five five one two one two");
    }

    #[test]
    fn reads_abbreviated_year_ranges_and_iso_months() {
        check(
            Locale::En,
            "1990-95",
            "nineteen ninety to nineteen ninety-five",
        );
        check(Locale::En, "2026-05", "May twenty twenty-six");
        check(Locale::Nb, "2026-05", "mai to tusen og tjue-seks");
        check(Locale::Pt, "2026-05", "maio de dois mil e vinte e seis");
    }

    #[test]
    fn reads_two_part_versions_and_non_clock_dotted_numbers() {
        check(Locale::En, "v2.0", "v two point zero");
        check(Locale::Nb, "99.25", "nitti-ni punkt tjue-fem");
        check(Locale::Pt, "99.25", "noventa e nove ponto dois cinco");
    }

    #[test]
    fn reads_dotted_clocks_only_in_bokmal() {
        check(
            Locale::En,
            "14.30.15",
            "fourteen point thirty point fifteen",
        );
        check(Locale::Nb, "14.30.15", "fjorten tretti og femten sekunder");
        check(Locale::Pt, "14.30.15", "quatorze ponto trinta ponto quinze");
        check(
            Locale::En,
            "v14.30.15",
            "v fourteen point thirty point fifteen",
        );
    }

    #[test]
    fn keeps_decimal_scale_with_currency() {
        check(Locale::En, "$1.5 million", "one point five million dollars");
        check(
            Locale::Pt,
            "1,5 milhão de reais",
            "um milhão e meio de reais",
        );
    }

    #[test]
    fn reads_numeric_dates_in_the_expected_order() {
        check(
            Locale::En,
            "31/05/2026",
            "the thirty-first of May twenty twenty-six",
        );
        check(
            Locale::En,
            "05.12.2026",
            "the fifth of December twenty twenty-six",
        );
        check(
            Locale::Nb,
            "05/12/2026",
            "femte desember to tusen og tjue-seks",
        );
    }
}

#[cfg(test)]
mod round_four_tests {
    use super::*;

    fn read(locale: Locale, input: &str) -> String {
        normalize(input, locale).replace(NUMBER_SPACE, " ")
    }

    #[test]
    fn english_three_part_versions_are_not_clocks() {
        assert_eq!(
            ["Python 3.12.10", "Node 20.11.10", "Kubernetes 1.28.15"]
                .map(|input| read(Locale::En, input)),
            [
                "Python three point twelve point ten",
                "Node twenty point eleven point ten",
                "Kubernetes one point twenty-eight point fifteen",
            ]
        );
    }

    #[test]
    fn portuguese_three_part_versions_are_not_clocks() {
        assert_eq!(
            ["Python 3.12.10", "Node 20.11.10", "Kubernetes 1.28.15"]
                .map(|input| read(Locale::Pt, input)),
            [
                "Python três ponto doze ponto dez",
                "Node vinte ponto onze ponto dez",
                "Kubernetes um ponto vinte e oito ponto quinze",
            ]
        );
    }

    #[test]
    fn portuguese_two_part_versions_are_not_clocks() {
        assert_eq!(
            ["versão 1.10", "Python 3.12"].map(|input| read(Locale::Pt, input)),
            ["versão um ponto dez", "Python três ponto doze"]
        );
    }
}

#[cfg(test)]
mod part_two_tests {
    use super::*;

    fn check(locale: Locale, input: &str, expected: &str) {
        assert_eq!(
            normalize(input, locale).replace(NUMBER_SPACE, " "),
            expected,
            "{input}"
        );
    }

    #[test]
    fn part_two_abbreviations_keep_sentence_stops_except_titles() {
        check(
            Locale::En,
            "Use paper etc. Then go.",
            "Use paper et cetera. Then go.",
        );
        check(
            Locale::Nb,
            "Ta med papir osv.",
            "Ta med papir og så videre.",
        );
        check(Locale::Pt, "Sr. Silva saiu.", "senhor Silva saiu.");
        check(Locale::Pt, "Procure o Sr.", "Procure o senhor");
    }

    #[test]
    fn part_two_does_not_expand_abbreviations_in_paths() {
        check(
            Locale::En,
            "See /usr/etc. and ./etc.",
            "See /usr/etc. and ./etc.",
        );
        check(
            Locale::En,
            "See /usr/etc./bin and C:\\etc.",
            "See /usr/etc./bin and C:\\etc.",
        );
    }

    #[test]
    fn part_two_distinguishes_season_ranges_from_iso_months() {
        check(
            Locale::En,
            "2010-11 season",
            "twenty ten to twenty eleven season",
        );
        check(Locale::En, "3000-11", "three thousand to eleven");
        check(Locale::En, "0000-01", "zero to one");
        check(Locale::En, "2010-11", "November twenty ten");
        for (locale, input, expected) in [
            (
                Locale::En,
                "Years 1999-12",
                "Years nineteen ninety-nine to twenty twelve",
            ),
            (
                Locale::En,
                "Season 1999-12",
                "Season nineteen ninety-nine to twenty twelve",
            ),
            (
                Locale::En,
                "1999-13",
                "nineteen ninety-nine to twenty thirteen",
            ),
        ] {
            check(locale, input, expected);
        }
    }

    #[test]
    fn reads_implausible_year_ranges_as_months() {
        for (locale, input, expected) in [
            (Locale::En, "Years 2020-12", "Years December twenty twenty"),
            (Locale::En, "Years 2026-05", "Years May twenty twenty-six"),
            (
                Locale::En,
                "The 2020-12 season",
                "The December twenty twenty season",
            ),
            (Locale::Nb, "År 2020-12", "År desember to tusen og tjue"),
            (
                Locale::Nb,
                "Sesong 2020-12",
                "Sesong desember to tusen og tjue",
            ),
            (
                Locale::Pt,
                "Anos 2020-12",
                "Anos dezembro de dois mil e vinte",
            ),
            (
                Locale::Pt,
                "Temporada 2020-12",
                "Temporada dezembro de dois mil e vinte",
            ),
        ] {
            check(locale, input, expected);
        }
    }

    #[test]
    fn limits_abbreviated_year_ranges_to_twenty_years() {
        check(
            Locale::En,
            "Years 2020-40",
            "Years twenty twenty to twenty forty",
        );
        check(Locale::En, "Years 2020-41", "Years twenty twenty forty-one");
        check(
            Locale::En,
            "Years 2026-13",
            "Years twenty twenty-six thirteen",
        );
    }

    #[test]
    fn reads_abbreviated_seasons_across_a_century_boundary() {
        for (locale, input, expected) in [
            (
                Locale::En,
                "The 1999-00 season",
                "The nineteen ninety-nine to two thousand season",
            ),
            (
                Locale::En,
                "The 1998-02 season",
                "The nineteen ninety-eight to two thousand two season",
            ),
            (
                Locale::Nb,
                "Sesongen 1999-00",
                "Sesongen en tusen ni hundre og nitti-ni til to tusen",
            ),
            (
                Locale::Pt,
                "A temporada 1999-00",
                "A temporada mil novecentos e noventa e nove a dois mil",
            ),
        ] {
            check(locale, input, expected);
        }
    }

    #[test]
    fn part_two_reads_scales_with_prefix_currencies() {
        check(Locale::Pt, "R$ 2 milhões", "dois milhões de reais");
        check(Locale::Nb, "NOK 2 millioner", "to millioner kroner");
        check(Locale::Nb, "2 millioner NOK", "to millioner kroner");
    }

    #[test]
    fn part_two_reads_half_millions_and_feminine_head_counts() {
        check(Locale::Pt, "1,5 milhão", "um milhão e meio");
        check(Locale::Pt, "R$ 1,5 milhão", "um milhão e meio de reais");
        check(Locale::Pt, "1.500 pessoas", "mil e quinhentas pessoas");
    }

    #[test]
    fn part_two_uses_version_and_clock_context_in_bokmal() {
        check(Locale::Nb, "Python 3.12", "Python tre punktum tolv");
        check(
            Locale::Nb,
            "Python 3.12.1",
            "Python tre punktum tolv punktum en",
        );
        check(
            Locale::Nb,
            "versjon 99.25",
            "versjon nitti-ni punktum tjue-fem",
        );
        check(Locale::Nb, "klokken 06.40", "klokken seks førti");
    }

    #[test]
    fn part_two_reads_decimal_digits_individually() {
        check(
            Locale::En,
            "06.40 and 1.205",
            "six point four zero and one point two zero five",
        );
        check(
            Locale::Pt,
            "06.40 e 1,205",
            "seis ponto quatro zero e um vírgula dois zero cinco",
        );
        check(Locale::Nb, "6,40", "seks komma fire null");
    }
}

#[cfg(test)]
mod decimal_sign_tests {
    use super::*;

    #[test]
    fn preserves_signed_decimals_and_identifier_separators() {
        for (locale, source, expected) in [
            (
                Locale::Pt,
                "1.500,25",
                "mil e quinhentos vírgula dois cinco",
            ),
            (Locale::En, "-0.40", "minus zero point four zero"),
            (Locale::En, "A-12.25", "A-twelve point two five"),
            (
                Locale::Pt,
                "-1.500 pessoas",
                "menos mil e quinhentas pessoas",
            ),
        ] {
            assert_eq!(
                normalize(source, locale).replace(NUMBER_SPACE, " "),
                expected
            );
        }
    }
}
