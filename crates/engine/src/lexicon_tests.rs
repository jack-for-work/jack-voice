use super::*;
use std::{env, fs, hint::black_box, path::PathBuf, time::Instant};

const CASES: &str = include_str!("../data/nb-names.tsv");

#[test]
#[ignore = "requires the real NB Uttale map; run moon run :test-nb-lexicon"]
fn nb_names() {
    let path = PathBuf::from(env::var_os("JACK_VOICE_NB_LEXICON").expect("prepared NB Uttale map"));
    let before = resident_kib();
    let start = Instant::now();
    let lexicon = NbUttale::load(&path).unwrap();
    let load = start.elapsed();
    let rss_delta = resident_kib() - before;

    let espeak = Espeak::new().unwrap();
    let mut words = Vec::new();
    for line in CASES.lines().skip(1) {
        let [word, source, expected]: [&str; 3] =
            line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        words.push(word);
        let route = route_word(&lexicon, word, Locale::Nb, false);
        assert_eq!(route.language, Locale::Nb, "{word}");
        assert_eq!(route.reason, source, "{word}");
        assert_eq!(route.phones.as_deref(), Some(expected), "{word}");
        for locale in [Locale::En, Locale::Nb, Locale::Pt] {
            let voice_route = route_word(&lexicon, word, locale, false);
            if voice_route.language == Locale::Nb {
                let expected = if locale == Locale::Nb && voice_route.nb_uttale {
                    bokmal_timing(&lexicon, word, expected, false)
                } else {
                    Cow::Borrowed(expected)
                };
                assert_eq!(
                    phonemize(
                        &espeak,
                        &lexicon,
                        word,
                        locale,
                        crate::frontend::PhonemeLogging::Substitutions,
                        false
                    )
                    .unwrap()
                    .ids,
                    encode(&expected, locale, |phone, substitute| {
                        assert!(substitute.is_some(), "{word}: unsupported {phone}");
                    }),
                    "{word} in {locale:?}"
                );
            }
        }
    }

    for (reply, word, expected, reason) in [
        (Locale::En, "Finn", Locale::En, "common reply-locale word"),
        (Locale::En, "FINN", Locale::Nb, "Finn brand override"),
        (Locale::En, "kommune", Locale::Nb, "NB Uttale exact"),
        (Locale::En, "Kommune", Locale::Nb, "NB Uttale case-folded"),
        (Locale::En, "man", Locale::En, "common reply-locale word"),
        (Locale::En, "for", Locale::En, "common reply-locale word"),
        (Locale::En, "plan", Locale::En, "common reply-locale word"),
        (Locale::En, "team", Locale::En, "common reply-locale word"),
        (Locale::En, "deck", Locale::En, "common reply-locale word"),
        (Locale::Pt, "for", Locale::Pt, "common reply-locale word"),
        (Locale::Pt, "Lånekassen", Locale::Nb, "NB Uttale exact"),
        (Locale::Pt, "dekkhotell", Locale::Nb, "NB Uttale compound"),
        (
            Locale::Pt,
            "update",
            Locale::En,
            "common English word absent from reply lexicon",
        ),
        (Locale::Nb, "man", Locale::Nb, "NB Uttale exact"),
        (Locale::Nb, "for", Locale::Nb, "NB Uttale exact"),
        (Locale::Nb, "plan", Locale::Nb, "NB Uttale exact"),
        (Locale::Nb, "team", Locale::Nb, "NB Uttale exact"),
        (Locale::Nb, "dekk", Locale::Nb, "NB Uttale exact"),
        (
            Locale::Nb,
            "deck",
            Locale::En,
            "common English word absent from reply lexicon",
        ),
        (
            Locale::Nb,
            "quick",
            Locale::En,
            "common English word absent from reply lexicon",
        ),
        (
            Locale::Nb,
            "update",
            Locale::En,
            "common English word absent from reply lexicon",
        ),
        (
            Locale::Nb,
            "xyzyxyza",
            Locale::Nb,
            "reply-locale eSpeak fallback",
        ),
    ] {
        let route = route_word(&lexicon, word, reply, word == "Finn");
        assert_eq!(
            (route.language, route.reason),
            (expected, reason),
            "{reply:?}: {word}"
        );
    }

    if env::var_os("JACK_VOICE_BENCH").is_some() {
        let start = Instant::now();
        let repetitions = 3_000;
        for _ in 0..repetitions {
            for word in &words {
                black_box(route_word(
                    black_box(&lexicon),
                    black_box(word),
                    Locale::Nb,
                    false,
                ));
            }
        }
        let nanos = start.elapsed().as_nanos() as f64 / (words.len() * repetitions) as f64;
        println!(
            "{} words, load {:.2} ms, allocated {} bytes, RSS delta {} KiB, mean layered lookup {:.0} ns/word",
            words.len(),
            load.as_secs_f64() * 1000.0,
            lexicon.allocated_bytes(),
            rss_delta,
            nanos,
        );
    }
}

fn resident_kib() -> i64 {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let rss = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .unwrap();
    rss.split_whitespace().next().unwrap().parse().unwrap()
}

#[test]
#[ignore = "requires the real NB Uttale map; run moon run :test-nb-lexicon"]
fn nb_names_function_word_readings() {
    let path = PathBuf::from(env::var_os("JACK_VOICE_NB_LEXICON").unwrap());
    let lexicon = NbUttale::load(&path).unwrap();
    let mut mismatches = Vec::new();
    for (word, expected) in [
        ("for", "ˈfɔr"),
        ("meg", "ˈmæɪ"),
        ("seg", "ˈsæɪ"),
        ("deg", "ˈdæɪ"),
        ("den", "ˈdɛn"),
        ("det", "də"),
        ("hos", "ˈhʊs"),
        ("om", "ˈɔm"),
        ("når", "ˈnɔr"),
        ("der", "ˈdæːr"),
        ("er", "ˈæːr"),
        ("kan", "ˈkɑn"),
        ("ser", "ˈseːr"),
        ("log", "ˈloːɡ"),
    ] {
        let route = route_word(&lexicon, word, Locale::Nb, false);
        if route.phones.as_deref() != Some(expected) {
            mismatches.push((word, route.phones, expected));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:?}");
}

#[test]
#[ignore = "requires the real NB Uttale map; run moon run :test-nb-lexicon"]
fn nb_names_compounds_keep_later_stress_as_secondary() {
    let path = PathBuf::from(env::var_os("JACK_VOICE_NB_LEXICON").unwrap());
    let lexicon = NbUttale::load(&path).unwrap();
    for (word, expected) in [
        ("Fremtind", "ˈfrɛmˌtɪn"),
        ("Brukskontoen", "ˈbrʉːksˌkɔntʊən"),
    ] {
        assert_eq!(lexicon.compound(word).unwrap().phones, expected, "{word}");
    }
}

#[test]
#[ignore = "requires the real NB Uttale map; run moon run :test-nb-lexicon"]
fn nb_names_does_not_switch_english_and_portuguese_words_to_norwegian() {
    let path = PathBuf::from(env::var_os("JACK_VOICE_NB_LEXICON").unwrap());
    let lexicon = NbUttale::load(&path).unwrap();
    let espeak = Espeak::new().unwrap();
    let mut mismatches = Vec::new();
    for word in [
        "codebase",
        "timestamps",
        "webhook",
        "frontend",
        "backend",
        "dataset",
        "dashboards",
        "changelog",
        "Microsoft",
        "Grafana",
        "Sauna",
        "Slalom",
        "Troll",
    ] {
        let mut expected = String::new();
        spell(&espeak, word, Locale::En, &mut expected).unwrap();
        if phonemize(
            &espeak,
            &lexicon,
            word,
            Locale::En,
            crate::frontend::PhonemeLogging::Substitutions,
            true,
        )
        .unwrap()
        .ids != encode(&expected, Locale::En, |_, _| {})
        {
            mismatches.push(word);
        }
    }
    for word in ["Pull", "Deadline"] {
        if route_word(&lexicon, word, Locale::Pt, false).language == Locale::Nb {
            mismatches.push(word);
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:?}");
}

#[test]
#[ignore = "requires the real NB Uttale map; run moon run :test-nb-lexicon"]
fn nb_names_applies_the_norwegian_reading_to_lowercase_kommune() {
    let path = PathBuf::from(env::var_os("JACK_VOICE_NB_LEXICON").unwrap());
    let lexicon = NbUttale::load(&path).unwrap();
    for locale in [Locale::En, Locale::Pt] {
        let route = route_word(&lexicon, "kommune", locale, false);
        assert_eq!(route.phones.as_deref(), Some("kʊˈmʉːnə"));
    }
}

#[test]
#[ignore = "requires the real NB Uttale map; run moon run :test-nb-lexicon"]
fn nb_names_routes_the_entire_fixture_and_norwegian_names_in_foreign_replies() {
    let path = PathBuf::from(env::var_os("JACK_VOICE_NB_LEXICON").unwrap());
    let lexicon = NbUttale::load(&path).unwrap();
    let names = ["Kiwi", "Rema"];
    let mut mismatches = Vec::new();
    for word in CASES
        .lines()
        .skip(1)
        .map(|line| line.split_once('\t').unwrap().0)
        .chain(names)
    {
        for reply in [Locale::En, Locale::Pt] {
            let route = route_word(&lexicon, word, reply, false);
            if route.language != Locale::Nb || route.phones.is_none() {
                mismatches.push((word, reply, route.reason));
            }
        }
    }
    for (reply, sentence, expected) in [
        (
            Locale::En,
            "Storebrand paid.",
            ("Storebrand", "NB Uttale exact"),
        ),
        (
            Locale::En,
            "Vipps works.",
            ("Vipps", "NB Uttale case-folded"),
        ),
        (
            Locale::En,
            "Posten is late.",
            ("Posten", "NB Uttale case-folded"),
        ),
        (Locale::En, "Skarnes paid.", ("Skarnes", "NB Uttale exact")),
        (
            Locale::Pt,
            "Lars e Kari chegaram.",
            ("Lars", "NB Uttale exact"),
        ),
    ] {
        let mut spans = routed_spans(&lexicon, sentence, reply, true).into_iter();
        let (span, route) = spans.next().unwrap();
        let actual = (&sentence[span], route.reason);
        if route.language != Locale::Nb || actual != expected {
            mismatches.push((actual.0, reply, route.reason));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:?}");
}

#[test]
#[ignore = "requires the real NB Uttale map; run moon run :test-nb-lexicon"]
fn nb_names_protects_english_prose_with_norwegian_names() {
    let path = PathBuf::from(env::var_os("JACK_VOICE_NB_LEXICON").unwrap());
    let lexicon = NbUttale::load(&path).unwrap();
    let text = concat!(
        "Today Jack is running the AI review, and later Henrik opened PR 12 in Windows ",
        "before November. The team called it Done and asked Lars to test HTML with Claude ",
        "and Microsoft. The next day Ingrid heard Ask, Try, Pick, and Back during the demo. ",
        "Then Kari, Bergen, Oslo, Kiwi, and Finn appeared on the slide."
    );
    let norwegian: Vec<_> = routed_spans(&lexicon, text, Locale::En, true)
        .into_iter()
        .filter(|(_, route)| route.language == Locale::Nb)
        .map(|(span, _)| &text[span])
        .collect();
    assert_eq!(
        norwegian,
        [
            "Henrik", "Lars", "Ingrid", "Kari", "Bergen", "Oslo", "Kiwi", "Finn"
        ]
    );
}

#[test]
#[ignore = "requires the real NB Uttale map; run moon run :test-nb-lexicon"]
fn nb_names_routes_capitalized_english_in_portuguese() {
    let path = PathBuf::from(env::var_os("JACK_VOICE_NB_LEXICON").unwrap());
    let lexicon = NbUttale::load(&path).unwrap();
    let text = "o Deadline do Budget, o Pull e o Quick";
    let routes: Vec<_> = routed_spans(&lexicon, text, Locale::Pt, true)
        .into_iter()
        .map(|(span, route)| (&text[span], route.language))
        .collect();
    assert_eq!(
        routes,
        [
            ("o", Locale::Pt),
            ("Deadline", Locale::En),
            ("do", Locale::Pt),
            ("Budget", Locale::En),
            ("o", Locale::Pt),
            ("Pull", Locale::En),
            ("e", Locale::Pt),
            ("o", Locale::Pt),
            ("Quick", Locale::En),
        ]
    );
}

#[test]
fn stresses_phrase_final_bokmal_function_words() {
    let espeak = Espeak::new().unwrap();
    let lexicon = NbUttale::from_text("det\tdə|ˈdeː\ngår\tˈɡoːr\nom\tˈɔm\n".into()).unwrap();
    for (text, expected) in [("om det.", "ɔm dˈeː."), ("om det går.", "ɔm də ɡˈoːr.")] {
        assert_eq!(
            phonemize(
                &espeak,
                &lexicon,
                text,
                Locale::Nb,
                crate::frontend::PhonemeLogging::Substitutions,
                true
            )
            .unwrap()
            .ids,
            encode(expected, Locale::Nb, |_, _| {}),
            "{text}"
        );
    }
}

#[test]
fn kiwi_and_rema_have_case_sensitive_data_overrides() {
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../data/lexicon-nb.json")).unwrap();
    let nb = NbUttale::default();
    for (word, phones) in [
        ("Kiwi", "ˈkiːvɪ"),
        ("KIWI", "ˈkiːvɪ"),
        ("Rema", "ˈreːmɑ"),
        ("REMA", "ˈreːmɑ"),
    ] {
        assert_eq!(
            data["case_sensitive"][word].as_str(),
            Some(phones),
            "{word}"
        );
        let route = route_word(&nb, word, Locale::En, false);
        assert_eq!(route.language, Locale::Nb, "{word}");
        assert_eq!(route.phones.as_deref(), Some(phones), "{word}");
    }
    for word in ["kiwi", "rema", "kIwI", "rEmA", "Kiwis", "Rema-en"] {
        let route = route_word(&nb, word, Locale::En, false);
        assert_eq!(route.language, Locale::En, "{word}");
    }
}
