"""Norwegian names and vowel/consonant fallbacks for the ONNX demo."""

from dataclasses import replace
import json
from pathlib import Path
import re


LEXICON = Path(__file__).with_name("lexicon-nb.json")
FALLBACKS = {
    "ʉ": ("u", "ʊ"),
    "ç": ("ʃ", "ɕ", "s"),
    "ʊ": ("u",),
    "ø": ("œ", "o"),
    "ɑ": ("ɒ", "a"),
    "ɪ": ("i",),
    "ɛ": ("e",),
    "ŋ": ("n",),
    "ə": ("ɐ", "ʌ", "a"),
    "ː": ("",),
}


class Lexicon:
    def __init__(self, entries=None):
        if entries is None:
            entries = json.loads(LEXICON.read_text())
        self.words = {word.casefold(): ipa for word, ipa in entries.items()}
        words = sorted(self.words, key=len, reverse=True)
        self.pattern = re.compile(r"(?<!\w)(?:" + "|".join(map(re.escape, words)) + r")(?!\w)",
                                  re.IGNORECASE)

    def parts(self, span):
        if span.suffix:
            yield span, False
            return

        offset = 0
        for match in self.pattern.finditer(span.text):
            if match.start() > offset:
                yield self.fragment(span, offset, match.start()), False
            yield self.fragment(span, match.start(), match.end()), True
            offset = match.end()
        if offset < len(span.text):
            yield self.fragment(span, offset, len(span.text)), False

    @staticmethod
    def fragment(span, start, end):
        text = span.text[start:end]
        attached = span.attached if start == 0 else not text[0].isspace() and not span.text[start - 1].isspace()
        return replace(span, text=text, attached=attached)

    def resolve(self, word, vocab):
        ipa = self.words[word.casefold()]
        substitutions = {}
        for symbol in dict.fromkeys(ipa):
            if symbol in vocab:
                continue
            alternatives = FALLBACKS.get(symbol, ())
            for alternative in alternatives:
                if all(char in vocab for char in alternative):
                    substitutions[symbol] = alternative
                    break
            else:
                raise ValueError(f"No vocabulary fallback for {symbol!r} in {word!r}")
        sent = "".join(substitutions.get(char, char) for char in ipa)
        return {"word": word, "ipa": ipa, "phones_sent": sent, "substitutions": substitutions}
