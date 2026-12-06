use crate::{Locale, espeak::Espeak, nb_uttale::NbUttale, normalize};
use anyhow::Result;
use caseless::default_case_fold_str;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use regex::{Captures, Regex};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::net::Ipv6Addr;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

static URL: LazyLock<Regex> = LazyLock::new(|| {
    let label = r"[\p{L}\p{N}](?:[\p{L}\p{N}-]*[\p{L}\p{N}])?";
    let ipv4 = r"(?:[0-9]{1,3}\.){3}[0-9]{1,3}";
    let ipv6 = format!(r"(?:[a-f0-9]{{0,4}}:){{2,7}}(?:{ipv4}|[a-f0-9]{{0,4}})(?:%[a-z0-9_.-]+)?");
    Regex::new(&format!(
        concat!(
            r"(?i)\b(?:[a-z][a-z0-9+.-]*://|www\.|mailto:)[^\s<>]+",
            r"|[\p{{L}}\p{{N}}.!#$%&'*+/=?^_\x60{{|}}~-]+@(?:{label}\.)+{label}\b",
            r"|\[(?P<bracket_ip>{ipv6})\](?::[0-9]+)?(?:[/?#][^\s<>]*)?",
            r"|(?P<bare_ip>{ipv6})",
            r"|\b(?P<host>(?:{label}\.)+{label})\b(?::[0-9]+\b)?(?:[/?#][^\s<>]*)?",
            r"|\blocalhost(?::[0-9]+\b(?:[/?#][^\s<>]*)?|/[^\s<>]*)",
        ),
        label = label,
        ipv6 = ipv6,
    ))
    .expect("valid URL pattern")
});

static TLDS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    include_str!("../data/iana-tlds.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect()
});

static REAL_SIGN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\br\$").expect("valid real currency symbol"));

static LEXICON: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let entries: HashMap<String, String> =
        serde_json::from_str(include_str!("../data/lexicon-nb.json")).expect("valid lexicon");
    entries
        .into_iter()
        .map(|(name, ipa)| (name.to_lowercase(), ipa))
        .collect()
});
static NAME: LazyLock<Regex> = LazyLock::new(|| {
    let mut names: Vec<_> = LEXICON.keys().map(|name| regex::escape(name)).collect();
    names.sort_unstable();
    Regex::new(&format!(
        r"(?i)\A(?P<name>{})(?:-?(?P<definite>ene|en|et|a))?(?P<suffix>[-'’]?s)?\z",
        names.join("|")
    ))
    .expect("valid lexicon names")
});

static WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{L}\p{N}\p{M}]+(?:[.'’/-][\p{L}\p{N}\p{M}]+)*").expect("valid word pattern")
});
static EN_WORDS: LazyLock<HashSet<&str>> =
    LazyLock::new(|| include_str!("../data/common-en.txt").lines().collect());
static PT_WORDS: LazyLock<HashSet<&str>> =
    LazyLock::new(|| include_str!("../data/common-pt-BR.txt").lines().collect());

static INITIALISM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:CI|HTTPS|VPN)\b").expect("valid initialisms"));
static SWITCH_MARK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\((?:\^?[a-z0-9-]){2,12}\^?\)").expect("valid eSpeak switch marker")
});

static KOKORO_VOCAB: LazyLock<HashMap<char, i64>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/kokoro-vocab.json"))
        .expect("valid Kokoro vocabulary")
});
static CANORA_VOCAB: LazyLock<HashMap<char, i64>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/canora-vocab.json"))
        .expect("valid Canora vocabulary")
});

const PUNCTUATION: &str = ".,!?;:…—";
const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "fig", "no", "etc", "e.g", "i.e",
    "d.c", "bl.a", "f.eks", "ca", "kl", "n.º", "ex",
];
const FILE_EXTENSIONS: &[&str] = &[
    "md", "py", "sh", "pl", "pm", "cc", "so", "rs", "ps", "am", "ml", "ai", "js", "ts", "go",
    "zip", "mov", "tf", "mk", "ac", "in", "pro", "gd", "nc",
];
const TIED_IPA: &[(&str, &str)] = &[
    ("a^ɪ", "I"),
    ("a^ʊ", "W"),
    ("d^z", "ʣ"),
    ("d^ʒ", "ʤ"),
    ("e^ɪ", "A"),
    ("o^ʊ", "O"),
    ("ə^ʊ", "Q"),
    ("s^s", "S"),
    ("t^s", "ʦ"),
    ("t^ʃ", "ʧ"),
    ("ɔ^ɪ", "Y"),
];

fn vocabulary(locale: Locale) -> &'static HashMap<char, i64> {
    match locale {
        Locale::En => &KOKORO_VOCAB,
        Locale::Nb | Locale::Pt => &CANORA_VOCAB,
    }
}

pub fn speech_ready(text: &str, locale: Locale) -> String {
    let text = normalize::protect_dates(text, locale);
    // Escaping the dollar sign keeps R$ amounts out of the Markdown math parser.
    let text = REAL_SIGN.replace_all(&text, |matched: &Captures<'_>| {
        format!("{}\\$", &matched[0][..1])
    });
    let mut reader = String::new();
    let mut skip = 0;
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH;
    for event in Parser::new_ext(&text, options) {
        match event {
            Event::Start(tag) => {
                if skip > 0
                    || matches!(
                        tag,
                        Tag::CodeBlock(_)
                            | Tag::Table(_)
                            | Tag::HtmlBlock
                            | Tag::Image { .. }
                            | Tag::Strikethrough
                            | Tag::FootnoteDefinition(_)
                            | Tag::Link {
                                link_type: LinkType::Autolink | LinkType::Email,
                                ..
                            }
                    )
                {
                    skip += 1;
                }
            }
            Event::End(_) if skip > 0 => {
                skip -= 1;
                if skip == 0 {
                    reader.push(' ');
                }
            }
            Event::Text(text) if skip == 0 => reader.push_str(&text),
            Event::SoftBreak
            | Event::HardBreak
            | Event::Code(_)
            | Event::Rule
            | Event::FootnoteReference(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
                if skip == 0 =>
            {
                reader.push(' ');
            }
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) if skip == 0 => {
                reader.push(' ');
            }
            _ => {}
        }
    }
    let without_urls = URL.replace_all(&reader, |captures: &Captures<'_>| {
        let url = &captures[0];
        if let Some(ip) = captures
            .name("bracket_ip")
            .or_else(|| captures.name("bare_ip"))
        {
            let address = ip.as_str().split('%').next().unwrap();
            let embedded = captures.name("bare_ip").is_some()
                && (reader[..ip.start()].ends_with(char::is_alphanumeric)
                    || reader[ip.end()..]
                        .strip_prefix('.')
                        .is_some_and(|tail| tail.starts_with(|c: char| c.is_ascii_digit())));
            if embedded || address.parse::<Ipv6Addr>().is_err() {
                return url.to_owned();
            }
            return " ".to_owned();
        }
        let trimmed = url.trim_end_matches(|symbol| ".,!?;:)".contains(symbol));
        let punctuation = &url[trimmed.len()..];
        if trimmed.eq_ignore_ascii_case("finn.no") {
            return format!("FINN{punctuation}");
        }
        if let Some(host) = captures.name("host") {
            let name = host.as_str();
            let label = name.rsplit('.').next().unwrap().to_ascii_lowercase();
            let qualified = trimmed
                .get(host.end() - captures.get(0).unwrap().start()..)
                .is_some_and(|tail| !tail.is_empty());
            if name.parse::<std::net::Ipv4Addr>().is_err()
                && ((!qualified && name != name.to_lowercase())
                    || named_abbreviation(name, locale)
                    || FILE_EXTENSIONS.contains(&label.as_str())
                    || !TLDS.contains(label.as_str()))
            {
                return url.to_owned();
            }
        }
        format!(" {punctuation}")
    });
    let plain: String = without_urls
        .chars()
        .filter(|symbol| !symbol.is_control() || symbol.is_whitespace())
        .nfc()
        .collect();
    normalize::normalize(
        &plain.split_whitespace().collect::<Vec<_>>().join(" "),
        locale,
    )
}

pub fn chunks(text: &str, locale: Locale) -> impl Iterator<Item = &str> {
    let mut remainder = text.trim();
    let mut first = true;
    std::iter::from_fn(move || {
        if remainder.is_empty() {
            return None;
        }
        let soft = if first { 42 } else { 105 };
        let mut end = remainder.len();
        let mut last_space = None;
        let mut last_word_start = 0;
        for (index, symbol) in remainder.char_indices() {
            if index >= soft + 24 {
                end = last_space.unwrap_or(index);
                break;
            }
            if symbol.is_ascii_whitespace() {
                let word = &remainder[last_word_start..index];
                last_word_start = index + symbol.len_utf8();
                if abbreviation(word, &remainder[last_word_start..], locale) {
                    continue;
                }
                let sentence = word.ends_with(['.', '!', '?', '…']);
                let clause = index >= 16 && word.ends_with([';', ':', ',', '—']);
                if index >= soft || sentence || clause {
                    end = index;
                    break;
                }
                last_space = Some(index);
            }
        }
        let chunk = remainder[..end].trim();
        remainder = remainder[end..].trim_start();
        first = false;
        Some(chunk)
    })
}

fn named_abbreviation(stem: &str, locale: Locale) -> bool {
    ABBREVIATIONS
        .iter()
        .any(|short| stem.eq_ignore_ascii_case(short))
        || normalize::is_abbreviation(stem, locale)
}

fn abbreviation(word: &str, following: &str, locale: Locale) -> bool {
    let Some(stem) = word.strip_suffix('.') else {
        return false;
    };
    if stem.is_empty() {
        return false;
    }
    let next = following.split_whitespace().next().unwrap_or_default();
    if stem.eq_ignore_ascii_case("no") {
        return next.starts_with(|c: char| c.is_ascii_digit());
    }
    named_abbreviation(stem, locale)
        || (locale == Locale::Nb
            && stem.bytes().all(|byte| byte.is_ascii_digit())
            && normalize::bokmal_ordinal_next(next))
        || (stem.contains('.')
            && stem
                .split('.')
                .all(|part| part.len() == 1 && part.as_bytes()[0].is_ascii_alphabetic()))
}

pub struct Phones {
    pub ids: Vec<i64>,
}

pub fn phonemize(
    espeak: &Espeak,
    nb: &NbUttale,
    text: &str,
    locale: Locale,
    debug: bool,
) -> Result<Phones> {
    let text = text.replace(normalize::NUMBER_SPACE, " ");
    let mut ipa = String::new();
    let mut start = 0;
    let mut language = locale;
    for hit in WORD.find_iter(&text) {
        let word = hit.as_str();
        let route = route_word(nb, word, locale);
        if debug {
            eprintln!(
                "jack-voice: debug word {word:?} -> {:?} ({})",
                route.language, route.reason
            );
        }
        if let Some(phones) = route.phones {
            spell(espeak, &text[start..hit.start()], language, &mut ipa)?;
            append(&mut ipa, &phones, text[..hit.start()].ends_with('-'));
            start = hit.end();
            language = locale;
        } else if route.language != language {
            spell(espeak, &text[start..hit.start()], language, &mut ipa)?;
            start = hit.start();
            language = route.language;
        }
    }
    spell(espeak, &text[start..], language, &mut ipa)?;

    let ids = encode(&ipa, locale, |from, to| {
        if let Some(to) = to {
            eprintln!("jack-voice: {locale:?} phoneme substitution {from} -> {to}");
        } else {
            eprintln!("jack-voice: {locale:?} unsupported phoneme {from:?}");
        }
    });
    Ok(Phones { ids })
}

struct Route<'a> {
    language: Locale,
    phones: Option<Cow<'a, str>>,
    reason: &'static str,
}

impl<'a> Route<'a> {
    fn speak(language: Locale, reason: &'static str) -> Self {
        Self {
            language,
            reason,
            phones: None,
        }
    }

    fn norwegian(phones: impl Into<Cow<'a, str>>, reason: &'static str) -> Self {
        Self {
            language: Locale::Nb,
            reason,
            phones: Some(phones.into()),
        }
    }
}

fn route_word<'a>(nb: &'a NbUttale, word: &str, reply: Locale) -> Route<'a> {
    // The normalized brand spelling is intentionally case-sensitive.
    if word == "FINN" {
        return Route::norwegian("fˈɪn", "Finn brand override");
    }
    let folded = default_case_fold_str(word);
    let in_english = EN_WORDS.contains(folded.as_str());
    if (reply == Locale::En && in_english)
        || (reply == Locale::Pt && PT_WORDS.contains(folded.as_str()))
    {
        return Route::speak(reply, "common reply-locale word");
    }

    let override_phones = override_phones(word);
    let dictionary = nb.lookup_folded(word, &folded);
    let norwegian_form = word.starts_with(char::is_uppercase) || folded.contains(['æ', 'ø', 'å']);
    let compound = if (reply != Locale::Nb && !norwegian_form)
        || (override_phones.is_none() && dictionary.is_none())
    {
        nb.compound(word)
    } else {
        None
    };
    if reply == Locale::Nb || norwegian_form || compound.is_some() {
        if let Some(phones) = override_phones {
            return Route::norwegian(phones, "hand override");
        }
        if let Some((phones, exact)) = dictionary {
            let reason = if exact {
                "NB Uttale exact"
            } else {
                "NB Uttale case-folded"
            };
            return Route::norwegian(phones, reason);
        }
        if let Some(phones) = compound {
            return Route::norwegian(phones, "NB Uttale compound");
        }
    }

    if in_english && (reply == Locale::Pt || reply == Locale::Nb && nb.is_available()) {
        return Route::speak(Locale::En, "common English word absent from reply lexicon");
    }
    Route::speak(reply, "reply-locale eSpeak fallback")
}

fn override_phones(word: &str) -> Option<Cow<'static, str>> {
    let entry = NAME.captures(word)?;
    let base = &LEXICON[&entry["name"].to_lowercase()];
    let definite = entry.name("definite");
    let possessive = entry.name("suffix").is_some();
    if definite.is_none() && !possessive {
        return Some(Cow::Borrowed(base));
    }
    let mut phones = base.clone();
    if let Some(ending) = definite {
        phones.push_str(match ending.as_str().to_ascii_lowercase().as_str() {
            "en" => "ən",
            "et" => "ət",
            "a" => "ɑ",
            _ => "ənə",
        });
    }
    if possessive {
        phones.push('s');
    }
    Some(Cow::Owned(phones))
}

fn spell(espeak: &Espeak, text: &str, language: Locale, ipa: &mut String) -> Result<()> {
    let text = text.trim();
    let mut word_start = 0;
    let mut attached = text.starts_with('-');
    for (index, symbol) in text.char_indices() {
        if symbol == '.'
            && text[..index].ends_with(char::is_alphanumeric)
            && text[index + 1..].starts_with(char::is_alphanumeric)
        {
            // Let eSpeak pronounce the complete dotted identifier or abbreviation.
            continue;
        }
        if PUNCTUATION.contains(symbol) {
            spell_words(espeak, &text[word_start..index], language, ipa, attached)?;
            if !ipa.is_empty() {
                ipa.push(symbol);
            }
            word_start = index + symbol.len_utf8();
            attached = false;
        }
    }
    spell_words(espeak, &text[word_start..], language, ipa, attached)
}

fn spell_words(
    espeak: &Espeak,
    text: &str,
    language: Locale,
    ipa: &mut String,
    attached: bool,
) -> Result<()> {
    let words = text.trim().trim_start_matches('-');
    if !words.chars().any(char::is_alphanumeric) {
        return Ok(());
    }
    let words = if language == Locale::En {
        INITIALISM
            .replace_all(words, |matched: &Captures<'_>| {
                matched[0]
                    .chars()
                    .map(|letter| letter.to_ascii_uppercase().to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .replace('-', " ")
    } else {
        words.to_owned()
    };
    let spoken = espeak.phonemes(&words, language)?;
    let spoken = SWITCH_MARK.replace_all(&spoken, "");
    let mut phones = spoken.split_whitespace().collect::<Vec<_>>().join(" ");
    for &(from, to) in TIED_IPA {
        phones = phones.replace(from, to);
    }
    if language == Locale::Nb {
        phones = phones
            .replace("sʂ", "ʃ")
            .replace(['ʂ', 'x'], "ç")
            .replace('ɹ', "r");
    }
    let folded: String = phones
        .replace(['^', '-'], "")
        .replace('g', "ɡ")
        .nfc()
        .collect();
    append(ipa, &folded, attached);
    Ok(())
}

fn append(output: &mut String, phones: &str, attached: bool) {
    if !phones.is_empty() {
        if !output.is_empty() && !attached {
            output.push(' ');
        }
        output.push_str(phones);
    }
}

fn encode(phones: &str, locale: Locale, mut log: impl FnMut(char, Option<char>)) -> Vec<i64> {
    let vocab = vocabulary(locale);
    let mut ids = Vec::with_capacity(phones.len());
    let mut symbols = phones.chars().peekable();
    while let Some(phone) = symbols.next() {
        if !vocab.contains_key(&'̩')
            && matches!(phone, 'l' | 'm' | 'n' | 'ɭ' | 'ɳ' | 'r' | 's')
            && symbols.next_if_eq(&'̩').is_some()
        {
            log('̩', Some('ə'));
            ids.push(vocab[&'ə']);
        }
        if let Some(&id) = vocab.get(&phone).filter(|&&id| id != 0) {
            ids.push(id);
            continue;
        }
        let substitute = match phone {
            'ʉ' => Some('u'),
            'ʏ' => Some('y'),
            'ɭ' => Some('l'),
            'ʂ' | 'ɕ' => Some('ç'),
            'ʈ' => Some('t'),
            'ɖ' => Some('d'),
            'ɳ' => Some('n'),
            'ɻ' | 'ɽ' => Some('ɾ'),
            'ɝ' => Some('ɚ'),
            _ => None,
        }
        .filter(|phone| vocab.contains_key(phone));
        log(phone, substitute);
        if let Some(phone) = substitute {
            ids.push(vocab[&phone]);
        }
    }
    ids
}

#[cfg(test)]
fn phonemize_test(espeak: &Espeak, word: &str, locale: Locale) -> Result<Phones> {
    static TEST_NB: LazyLock<NbUttale> = LazyLock::new(|| {
        NbUttale::from_text(
            concat!(
                "dekk\tdˈɛk\n",
                "dette\tdˈɛtə\n",
                "Finn\tˈfɪn\n",
                "for\tfˈɔr\n",
                "hotell\thʊtˈɛl\n",
                "Husbanken\tˈhʉːsbɑŋkən\n",
                "kommune\tkʊˈmʉːnə\n",
                "Lånekassen\tˈloːnəˌkɑsn̩\n",
                "man\tmˈɑn\n",
                "plan\tplˈɑːn\n",
                "team\ttˈiːm\n",
            )
            .into(),
        )
        .unwrap()
    });
    phonemize(espeak, &TEST_NB, word, locale, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_markup_and_omits_code_urls_and_tables() {
        let input = concat!(
            "**Give me a moment**, I'm reading the *contract* and the ",
            "[summary](https://example.com) `ignore_me()`.\n\n",
            "```text\nDo not speak the fence.\n```\n\n",
            "| Private | Column |\n| --- | --- |\n| Hidden | Cells |\n\n",
            "See <https://example.net>, https://example.org/path, and www.example.no.\n",
            "15. mars."
        );
        let spoken = speech_ready(input, Locale::Nb);
        assert_eq!(
            spoken.replace(normalize::NUMBER_SPACE, " "),
            "Give me a moment, I'm reading the contract and the summary . See , , and . femtende mars."
        );
    }

    #[test]
    fn routes_words_and_substitutes_lexicon_phones_for_every_voice() {
        let espeak = Espeak::new().unwrap();
        let english = phonemize_test(&espeak, "quick update", Locale::En)
            .unwrap()
            .ids;
        let bokmal = phonemize_test(&espeak, "quick update", Locale::Nb)
            .unwrap()
            .ids;
        let portuguese = phonemize_test(&espeak, "quick update", Locale::Pt)
            .unwrap()
            .ids;
        assert_eq!(english, bokmal);
        assert_eq!(english, portuguese);
        for locale in [Locale::En, Locale::Nb, Locale::Pt] {
            let actual = phonemize_test(&espeak, "BRUKSKONTO", locale).unwrap().ids;
            let expected = encode("bruːkskʊntʊ", locale, |_, _| {
                panic!("unexpected substitution")
            });
            assert_eq!(actual, expected);
            assert_ne!(
                phonemize_test(&espeak, "brukskontoen", locale).unwrap().ids,
                actual
            );
            let mut substitutions = Vec::new();
            assert_eq!(
                encode("ʉʉ", locale, |from, to| substitutions.push((from, to))),
                [vocabulary(locale)[&'u']; 2],
            );
            assert_eq!(substitutions, vec![('ʉ', Some('u')); 2]);
        }
    }

    #[test]
    fn splits_clauses_and_bounds_long_chunks_at_character_boundaries() {
        assert_eq!(
            chunks("Give me a moment, I'm reading the contract.", Locale::En).collect::<Vec<_>>(),
            ["Give me a moment,", "I'm reading the contract."]
        );
        let long = "å".repeat(200);
        let parts = chunks(&long, Locale::Nb).collect::<Vec<_>>();
        assert!(parts[0].len() <= 66);
        assert!(
            parts
                .iter()
                .all(|part| part.len() <= 130 && !part.is_empty())
        );
        assert_eq!(parts.concat(), long);

        let amount = speech_ready(
            "O seguro na Gjensidige fica em torno de 11.500 coroas por ano.",
            Locale::Pt,
        );
        assert!(chunks(&amount, Locale::Pt).any(|chunk| {
            chunk
                .replace(normalize::NUMBER_SPACE, " ")
                .contains("onze mil e quinhentas coroas")
        }));
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn skips_hostnames_whole_emails_ip_addresses_and_ports() {
        let plain = speech_ready(
            "Keep paper.berlin public.xn--p1ai paper.dev/path private.dev:8080 ash.smith+notes@example.travel localhost:8080 192.0.2.12 [2001:db8::1]:443 2001:db8::2 here.",
            Locale::En,
        );
        assert_eq!(plain, "Keep here.");
    }

    #[test]
    fn skips_strikethrough_footnotes_and_both_math_forms() {
        let plain = speech_ready(
            "Keep ~~deleted words~~ **these words**[^note] with $inline math$.\n\n$$display math$$\n\n[^note]: Do not say this.",
            Locale::En,
        );
        assert_eq!(plain, "Keep these words with .");
        assert_eq!(
            speech_ready("R$2.450 e R$1", Locale::Pt).replace(normalize::NUMBER_SPACE, " "),
            "dois mil quatrocentos e cinquenta reais e um real"
        );
    }

    #[test]
    fn uses_lexicon_for_inflected_names_and_keeps_the_s() {
        let espeak = Espeak::new().unwrap();
        for locale in [Locale::En, Locale::Nb, Locale::Pt] {
            for name in ["Gjensidige", "Elkjøp", "Tromsø"] {
                let mut expected = phonemize_test(&espeak, name, locale).unwrap().ids;
                expected.push(vocabulary(locale)[&'s']);
                for suffix in ["s", "-s", "'s", "’s"] {
                    let inflected = format!("{name}{suffix}");
                    assert_eq!(
                        phonemize_test(&espeak, &inflected, locale).unwrap().ids,
                        expected,
                        "{inflected}"
                    );
                }
            }
        }
    }

    #[test]
    fn finn_stays_english_except_for_the_norwegian_brand() {
        let espeak = Espeak::new().unwrap();
        let ids = |language| {
            let mut ipa = String::new();
            spell(&espeak, "Finn", language, &mut ipa).unwrap();
            encode(&ipa, Locale::En, |_, _| {})
        };
        assert_eq!(
            phonemize_test(&espeak, "Finn", Locale::En).unwrap().ids,
            ids(Locale::En)
        );
        assert_eq!(
            phonemize_test(&espeak, "FINN", Locale::En).unwrap().ids,
            ids(Locale::Nb)
        );
        assert_eq!(speech_ready("finn.no", Locale::En), "FINN");
    }

    #[test]
    fn abbreviations_and_ordinals_do_not_end_a_chunk() {
        for (locale, text) in [
            (Locale::En, "Mr. Finn spoke. He left."),
            (Locale::En, "Use e.g. paper. Keep it."),
            (Locale::En, "Try D.C. first. Then go."),
            (Locale::Nb, "On 1. Mars we left. It rained."),
            (Locale::Nb, "Den 1. dagen gikk vi. Det regnet."),
        ] {
            let parts: Vec<_> = chunks(text, locale).collect();
            assert_eq!(parts.len(), 2, "{parts:?}");
            assert!(parts[0].matches('.').count() > 1, "{parts:?}");
        }
    }
}

#[cfg(test)]
mod round_two_tests {
    use super::*;

    #[test]
    fn retains_abbreviations_code_names_and_prose_with_colons() {
        assert_eq!(
            speech_ready("Ring f.eks. Gjensidige", Locale::Nb),
            "Ring for eksempel. Gjensidige"
        );
        let identifiers = "Node.js ASP.NET Vue.js main.rs package.json";
        for locale in [Locale::En, Locale::Nb, Locale::Pt] {
            assert_eq!(speech_ready(identifiers, locale), identifiers);
        }
        assert_eq!(
            speech_ready("Note:5 and ratio:3", Locale::En).replace(normalize::NUMBER_SPACE, " "),
            "Note:five and ratio:three"
        );
        assert_eq!(
            speech_ready("It costs $5.", Locale::En).replace(normalize::NUMBER_SPACE, " "),
            "It costs five dollars."
        );
    }

    #[test]
    fn keeps_real_sentence_boundaries_after_numbers_and_no() {
        for (text, first) in [
            (
                "It launched in 2026. Then we moved to another city.",
                "It launched in 2026.",
            ),
            (
                "The answer was no. Then we moved to another city.",
                "The answer was no.",
            ),
        ] {
            assert_eq!(chunks(text, Locale::En).next(), Some(first));
        }
        assert_eq!(
            chunks("Read No. 5 first. Then go.", Locale::En).next(),
            Some("Read No. 5 first.")
        );
        let clean = speech_ready("Read No. 5 first. Then go.", Locale::En);
        assert_eq!(
            chunks(&clean, Locale::En).next(),
            Some("Read number five first.")
        );
        assert_eq!(
            chunks("Han ble nummer 1. Så gikk vi.", Locale::Nb).next(),
            Some("Han ble nummer 1.")
        );
    }

    #[test]
    fn appends_bokmal_definite_endings_to_lexicon_entries() {
        let espeak = Espeak::new().unwrap();
        for (word, stem, ending) in [
            ("Brukskontoen", "Brukskonto", "ən"),
            ("BankIDen", "BankID", "ən"),
            ("BankID-et", "BankID", "ət"),
            ("Altinna", "Altinn", "ɑ"),
            ("Altinnene", "Altinn", "ənə"),
        ] {
            for locale in [Locale::Nb, Locale::En, Locale::Pt] {
                let mut expected = phonemize_test(&espeak, stem, locale).unwrap().ids;
                expected.extend(encode(ending, locale, |_, _| {}));
                assert_eq!(
                    phonemize_test(&espeak, word, locale).unwrap().ids,
                    expected,
                    "{word}"
                );
            }
        }
    }
}

#[cfg(test)]
mod round_three_tests {
    use super::*;

    #[test]
    fn keeps_bare_code_names_even_when_the_extension_is_a_tld() {
        for text in [
            "VB.NET, ADO.NET and Socket.IO",
            "README.md, setup.py, install.sh, script.pl, main.cc and lib.so",
            "Node.js/Express … README.md#setup",
            "main.rs file.ps tool.am data.ml model.ai app.pm types.ts app.go",
        ] {
            assert_eq!(speech_ready(text, Locale::En), text);
        }
    }

    #[test]
    fn keeps_prose_that_resembles_hosts() {
        let prose = "Is.it fine? I agree.It works. Hello.World and end.Now.";
        assert_eq!(speech_ready(prose, Locale::En), prose);
    }

    #[test]
    fn requires_a_real_tld_for_a_bare_host_even_with_a_path_or_port() {
        assert_eq!(
            speech_ready(
                "before paper.x7/path unknown.invalid:8080 office.dev:8080 after",
                Locale::En
            )
            .replace(normalize::NUMBER_SPACE, " "),
            "before paper.x7/path unknown.invalid:eight thousand eighty after"
        );
        assert_eq!(
            speech_ready(
                "before https://NODE.JS/docs www.Socket.IO x@example.ai 192.0.2.12 localhost:8080 after",
                Locale::En
            ),
            "before after"
        );
    }

    #[test]
    fn ipv4_must_be_the_entire_dotted_run() {
        assert_eq!(
            speech_ready("Use 1.2.3.4.5 instead of 192.0.2.12 here.", Locale::En)
                .replace(normalize::NUMBER_SPACE, " "),
            "Use one point two point three point four point five instead of here."
        );
    }

    #[test]
    fn abbreviations_have_the_same_phones_as_their_expansions() {
        let espeak = Espeak::new().unwrap();
        for (locale, short, expanded) in [
            (Locale::Nb, "f.eks.", "for eksempel"),
            (Locale::Nb, "bl.a.", "blant annet"),
            (Locale::Nb, "m.a.o.", "med andre ord"),
            (Locale::Nb, "dvs.", "det vil si"),
            (Locale::Nb, "osv.", "og så videre"),
            (Locale::Nb, "t.o.m.", "til og med"),
            (Locale::Nb, "jf.", "jamfør"),
            (Locale::Nb, "evt.", "eventuelt"),
            (Locale::Nb, "inkl.", "inkludert"),
            (Locale::Nb, "pga.", "på grunn av"),
            (Locale::Nb, "ca.", "cirka"),
            (Locale::Nb, "kl.", "klokken"),
            (Locale::Nb, "nr.", "nummer"),
            (Locale::En, "e.g.", "for example"),
            (Locale::En, "i.e.", "that is"),
            (Locale::En, "etc.", "et cetera"),
            (Locale::En, "vs.", "versus"),
            (Locale::Pt, "Sr.", "senhor"),
            (Locale::Pt, "Sra.", "senhora"),
            (Locale::Pt, "Dr.", "doutor"),
            (Locale::Pt, "p.ex.", "por exemplo"),
            (Locale::Pt, "V.Sa.", "vossa senhoria"),
        ] {
            let spoken = speech_ready(short, locale);
            let expanded = if matches!(short, "Sr." | "Sra." | "Dr." | "V.Sa.") {
                expanded.to_owned()
            } else {
                format!("{expanded}.")
            };
            assert_eq!(
                phonemize_test(&espeak, &spoken, locale).unwrap().ids,
                phonemize_test(&espeak, &expanded, locale).unwrap().ids,
                "{short} became {spoken:?}"
            );
        }
    }

    #[test]
    fn keeps_portuguese_honorific_for_expansion() {
        assert_eq!(speech_ready("V.Sa.", Locale::Pt), "vossa senhoria");
        assert_eq!(
            speech_ready("Ring f.eks. Gjensidige", Locale::Nb),
            "Ring for eksempel. Gjensidige"
        );
    }
}

#[cfg(test)]
mod part_two_tests {
    use super::*;

    #[test]
    fn part_two_recognizes_mixed_case_hosts_and_the_bare_brand() {
        for locale in [Locale::En, Locale::Nb, Locale::Pt] {
            assert_eq!(
                speech_ready("See GitHub.com/docs GitHub.com?q=test and Finn.no.", locale),
                "See and FINN."
            );
        }
    }

    #[test]
    fn part_two_preserves_more_file_extensions() {
        let files = "archive.zip clip.mov main.tf rules.mk configure.ac config.in app.pro script.gd grid.nc";
        for locale in [Locale::En, Locale::Nb, Locale::Pt] {
            assert_eq!(speech_ready(files, locale), files);
        }
    }

    #[test]
    fn part_two_routes_lexicon_entries_beyond_the_fixed_word_list() {
        let espeak = Espeak::new().unwrap();
        for (word, locale, same_as_locale) in [
            ("Finn", Locale::En, true),
            ("kommune", Locale::En, true),
            ("man", Locale::En, true),
            ("for", Locale::En, true),
            ("plan", Locale::En, true),
            ("team", Locale::En, true),
            ("deck", Locale::En, true),
            ("for", Locale::Pt, true),
            ("dette", Locale::Nb, false),
            ("deck", Locale::Nb, false),
            ("dekk", Locale::Nb, false),
            ("Husbanken", Locale::En, false),
            ("Lånekassen", Locale::Pt, false),
            ("dekkhotell", Locale::En, false),
        ] {
            let mut ipa = String::new();
            spell(&espeak, word, locale, &mut ipa).unwrap();
            let baseline = encode(&ipa, locale, |_, _| {});
            assert_eq!(
                phonemize_test(&espeak, word, locale).unwrap().ids == baseline,
                same_as_locale,
                "{locale:?}: {word}"
            );
        }
    }

    #[test]
    fn part_two_folds_syllabic_consonants_for_each_voice() {
        for locale in [Locale::En, Locale::Nb, Locale::Pt] {
            assert_eq!(
                encode("ʉʏɭl̩n̩ɭ̩ɳ̩", locale, |_, _| {}),
                encode("uylələnələɳ", locale, |_, _| {}),
                "{locale:?}"
            );
        }
    }
}

#[cfg(test)]
#[path = "lexicon_tests.rs"]
mod lexicon_tests;

#[cfg(test)]
mod round_one_language_tests {
    use super::*;

    #[test]
    fn handles_english_phrases_as_a_span_in_bokmal() {
        let espeak = Espeak::new().unwrap();
        let lexicon = NbUttale::from_text(
            concat!(
                "code\tˈkɔdə\n",
                "merge\tˈmɛrɡə\n",
                "pull\tˈpʉl\n",
                "review\trɪvˈjʉː\n",
                "stand\tˈstɑn\n"
            )
            .into(),
        )
        .unwrap();
        for phrase in ["pull request", "Merge request", "stand-up", "code review"] {
            let mut ipa = String::new();
            spell(&espeak, phrase, Locale::En, &mut ipa).unwrap();
            assert_eq!(
                phonemize(&espeak, &lexicon, phrase, Locale::Nb, false)
                    .unwrap()
                    .ids,
                encode(&ipa, Locale::Nb, |_, _| {}),
                "{phrase}"
            );
        }
    }

    #[test]
    fn routes_each_part_of_a_hyphenated_word() {
        let espeak = Espeak::new().unwrap();
        let lexicon = NbUttale::from_text("møtet\tˈmøːtə\nteam\tˈtiːm\n".into()).unwrap();
        let actual = phonemize(&espeak, &lexicon, "Team-møtet", Locale::Nb, false).unwrap();
        assert_eq!(actual.ids, encode("ˈtiːmˈmøːtə", Locale::Nb, |_, _| {}));
    }

    #[test]
    fn does_not_end_a_sentence_after_introductory_abbreviations() {
        for (locale, input, output) in [
            (Locale::En, "Try e.g. London", "Try for example London"),
            (
                Locale::Nb,
                "Ring f.eks. Gjensidige",
                "Ring for eksempel Gjensidige",
            ),
            (Locale::Nb, "Les bl.a. Oslo", "Les blant annet Oslo"),
            (Locale::Nb, "Les bl.a.", "Les blant annet"),
        ] {
            assert_eq!(speech_ready(input, locale), output);
        }
    }
}
