"""Fixture-scoped language routing and phoneme adapters for the shootout."""

from dataclasses import dataclass
import re
import unicodedata


MIXED = {2, 3, 8, 9, 10}
PHONEME_ENGINES = {"piper", "canora", "kokoro", "kitten"}
ESPEAK = {"en": "en-us", "nb-NO": "nb", "pt-BR": "pt-br"}
ENGLISH = re.compile(
    r"\b(?:we need to rerun the tests|the CI pipeline|pull request|"
    r"pipeline|release|deploy|rebase|merge|commit|HTTPS|VPN|CI)"
    r"(?=\b|(?:en|et)\b)",
    re.IGNORECASE,
)
# Match the complete form for compounds and an explicitly inflected loan.
V2_WORDS = {
    "en": ("quick update", "one-pager", "backup", "teamet", "overview", "Tesla Model Y"),
    "nb-NO": ("Gjensidige", "Altinn", "BankID", "Brukskonto", "Tromsø", "Stavanger",
              "Ingrid", "kroner", "Finn"),
    "pt-BR": ("Rio", "Localiza"),
}
V2_LOCALES = {word.casefold(): locale for locale, words in V2_WORDS.items() for word in words}
V2_MATCH = re.compile(
    r"\b(?:" + "|".join(re.escape(word) for word in sorted(V2_LOCALES, key=len, reverse=True)) + r")\b",
    re.IGNORECASE,
)
SENTENCE_BREAK = re.compile(r"(?<=[.!?])\s+(?=[A-ZÀ-Þ])")
LANGUAGE_FLAG = re.compile(r"\([a-z]{2,3}(?:-[a-z0-9]+)?\)")
TIED_IPA = {
    "a^ɪ": "I", "a^ʊ": "W", "d^z": "ʣ", "d^ʒ": "ʤ", "e^ɪ": "A",
    "o^ʊ": "O", "ə^ʊ": "Q", "s^s": "S", "t^s": "ʦ", "t^ʃ": "ʧ", "ɔ^ɪ": "Y",
}
KITTEN_FOLDS = {"ʣ": "dz", "ʦ": "ts", "g": "ɡ", " ": " ", "\t": " "}


@dataclass(frozen=True)
class Span:
    locale: str
    text: str
    attached: bool = False
    suffix: bool = False


def route_v2(text, locale):
    spans = []
    end = 0
    for match in V2_MATCH.finditer(text):
        word = match.group()
        language = V2_LOCALES[word.casefold()]
        if language == locale:
            continue
        if match.start() > end:
            local = text[end:match.start()]
            spans.append(Span(locale, local, attached=local.startswith(("-", ".", ","))))
        if word.casefold() == "teamet":
            spans.append(Span("en", word[:-2]))
            spans.append(Span(locale, word[-2:], attached=True, suffix=True))
        else:
            spans.append(Span(language, word))
        end = match.end()
    if end < len(text):
        local = text[end:]
        spans.append(Span(locale, local, attached=end > 0 and local.startswith(("-", ".", ","))))
    return spans


def route(text, locale, prompt_set="v1"):
    if prompt_set == "v2":
        return route_v2(text, locale)
    """Longest known English phrase wins. Preserve the source text and suffixes."""
    if locale == "en":
        return [Span(locale, text)]
    spans = []
    end = 0
    for match in ENGLISH.finditer(text):
        start, stop = match.span()
        if locale != "nb-NO" and stop < len(text) and text[stop].isalpha():
            continue
        if (spans and spans[-1].locale == "en" and start == end + 1 and text[end:start] == "-"):
            last = spans.pop()
            spans.append(Span("en", last.text + text[end:stop]))
        else:
            if start > end:
                local = text[end:start]
                spans.append(Span(locale, local, attached=local.startswith("-")))
            spans.append(Span("en", match.group()))
        end = stop
        if locale == "nb-NO":
            suffix = re.match(r"(-?)(en|et)\b", text[end:])
            if suffix:
                spans.append(Span(locale, suffix[0], attached=True, suffix=True))
                end += len(suffix[0])
    if end < len(text):
        spans.append(Span(locale, text[end:], attached=end > 0 and text[end] in "-.,?!;:"))
    # A compound hyphen is part of the orthography and adds no phoneme pause.
    return spans


def english_text(text):
    """Make the three fixture initialisms explicit letter names for eSpeak."""
    names = {"CI": "C I", "HTTPS": "H T T P S", "VPN": "V P N"}
    return re.sub(r"\b(?:CI|HTTPS|VPN)\b", lambda match: names[match[0]], text).replace("-", " ")


def span_input(span, prompt_set, reply_locale):
    words = span.text.strip().lstrip("-")
    prefix = ""
    if prompt_set == "v2" and (leading := re.match(r"^[.,!?;:]+", words)):
        prefix = leading[0]
        words = words[leading.end():].lstrip()
    if span.locale == "en":
        words = english_text(words)
    elif prompt_set == "v2" and span.locale == "nb-NO" and span.locale != reply_locale:
        if words.casefold() == "bankid":
            words = "Bank I D"
    return prefix, words


def join_phones(ps, part, span):
    if not part:
        return ps
    space = "" if span.attached or part[0] in ".,!?;:" else " "
    return ps + space + part if ps else part


def piper_phones(phonemizer, config, text, locale, routed, prompt_set="v1"):
    def one(voice, words):
        return phonemizer.phonemize(voice, words, vowel_clusters=config.vowel_clusters)

    if not routed:
        return one(config.espeak_voice, text)

    result = []
    for sentence in SENTENCE_BREAK.split(text):
        ps = ""
        for span in route(sentence, locale, prompt_set):
            prefix, words = span_input(span, prompt_set, locale)
            if span.suffix:
                phones = suffix_phones(span.text)
            else:
                voice = config.espeak_voice if span.locale == locale else ESPEAK[span.locale]
                phones = " ".join("".join(clause) for clause in one(voice, words)).strip() if words else ""
                if words and not phones and words in ".,?!;:":
                    phones = words
            ps = join_phones(ps, " ".join(filter(None, (prefix, phones))), span)
        result.append(list(ps))
    return result


def suffix_phones(text):
    # Unstressed Bokmål endings, as in eSpeak nb "testen" and "huset".
    return {"en": "ən", "et": "ət"}[text.lstrip("-")]


def espeak_ipa(phonemizer, text, locale, preserve_ties=True):
    """Keep clause punctuation and return eSpeak IPA in NFC."""
    # Internal time/decimal punctuation stays with eSpeak. Terminal marks remain tokens.
    parts = re.split(r"((?<!\d)[.,](?=\s|$)|[.,](?!\d)|[!?;:](?!\d))", text.strip())
    ps = ""
    for words, punct in zip(parts[::2], [*parts[1::2], ""]):
        words = words.strip()
        if words:
            token = LANGUAGE_FLAG.sub("", phonemizer(words, locale, preserve_ties))
            ps = (ps + " " + token).strip()
        ps += punct
    return unicodedata.normalize("NFC", ps)


def fold_ipa(phones, kitten=False):
    for symbol, mapped in TIED_IPA.items():
        phones = phones.replace(symbol, mapped)
    phones = phones.replace("^", "").replace("-", "")
    if kitten:
        for symbol, mapped in KITTEN_FOLDS.items():
            phones = phones.replace(symbol, mapped)
    return phones


def onnx_phones(phonemizer, native_g2p, text, locale, routed, kitten=False, prompt_set="v1", overrides=None):
    def one(words, language):
        if language == locale and native_g2p:
            return native_g2p(words)[0]
        ipa = espeak_ipa(phonemizer, words, language)
        return fold_ipa(ipa, kitten=kitten)

    if not routed and overrides is None:
        return [one(sentence, locale) for sentence in SENTENCE_BREAK.split(text)]

    result = []
    for sentence in SENTENCE_BREAK.split(text):
        ps = ""
        spans = route(sentence, locale, prompt_set) if routed else [Span(locale, sentence)]
        for span in spans:
            parts = overrides(span) if overrides is not None else [(span, None)]
            for part, pronunciation in parts:
                if pronunciation is not None:
                    ps = join_phones(ps, pronunciation, part)
                    continue
                prefix, words = span_input(part, prompt_set, locale)
                if part.suffix:
                    phones = suffix_phones(part.text)
                elif words:
                    phones = one(words, part.locale)
                    if not phones and words in ".,?!;:":
                        phones = words
                else:
                    phones = ""
                ps = join_phones(ps, " ".join(filter(None, (prefix, phones.strip()))), part)
        result.append(ps)
    return result
