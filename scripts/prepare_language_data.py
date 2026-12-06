#!/usr/bin/env python3
"""Prepare the pinned English, Brazilian Portuguese and Norwegian language data."""

import argparse
from collections import defaultdict
import csv
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unicodedata
from zipfile import ZipFile
import zlib


ROOT = Path(__file__).resolve().parents[1]
PINS = json.loads((ROOT / "models.json").read_text(encoding="utf-8"))

# Published IPA values from the NB Uttale 1.0 equivalence table.
PUBLISHER = {
    "AA": "ɑː", "AE": "æː", "AEH": "æ", "AEJ": "æ͡ɪ", "AEW": "æ͡ʉ",
    "AH": "ɑ", "AJ": "ɑ͡ɪ", "AX": "ə", "B": "b", "D": "d",
    "EE": "eː", "EH": "ɛ", "F": "f", "G": "g", "H": "h",
    "IH": "ɪ", "II": "ɪː", "J": "j", "K": "k", "KJ": "ç", "L": "l",
    "LX": "l̩", "M": "m", "MX": "m̩", "N": "n", "NG": "ŋ", "NX": "n̩",
    "OA": "oː", "OAH": "ɔ", "OAJ": "ɔ͡ʏ", "OE": "øː", "OEH": "œ",
    "OEJ": "œ͡ʏ", "OH": "ʊ", "OO": "uː", "OU": "o͡ʊ", "P": "p",
    "R": "r", "RD": "ɖ", "RL": "ɭ", "RLX": "ɭ̩", "RN": "ɳ", "RNX": "ɳ̩",
    "RS": "ʂ", "RT": "ʈ", "RX": "r̩", "S": "s", "SJ": "ʃ", "SX": "s̩",
    "T": "t", "UH": "ʉ", "UU": "ʉː", "V": "v", "W": "w", "YH": "ʏ",
    "YY": "yː", "_": "_",
}
NB_PHONE_FORMS = {"II": "iː", "G": "ɡ", "_": " "}
STRESS = {"'": "ˈ", '"': "ˈ", "ˌ": "ˌ", ".": ""}


def nfc(text):
    return unicodedata.normalize("NFC", text)


def nofabet_to_ipa(text, archive_ipa):
    """Convert NoFAbet phones with the published IPA's syllable/stress placement."""
    parts = []
    cursor = 0
    for token in text.split():
        while cursor < len(archive_ipa) and archive_ipa[cursor] in STRESS:
            parts.append(STRESS[archive_ipa[cursor]])
            cursor += 1
        symbol = token.rstrip("0123")
        published = PUBLISHER[symbol]
        if not archive_ipa.startswith(published, cursor):
            raise ValueError(f"NoFAbet/IPA mismatch in {text!r} / {archive_ipa!r} at {token!r}")
        cursor += len(published)
        phone = NB_PHONE_FORMS.get(symbol, published)
        parts.append(phone.replace("͡", ""))
    if cursor != len(archive_ipa):
        raise ValueError(f"Trailing IPA in {text!r} / {archive_ipa!r}")
    return nfc("".join(parts))


# NB Uttale uses PP and DT where other tag sets use PREP and DET.
FUNCTION_POS = {"KN", "PN", "PP", "DT", "PREP", "ADV", "DET"}
PREFERRED_CONTENT_POS = {"VB", "JJ", "VERB", "ADJ"}


def remove_expansions(entries):
    """Remove short spellings' pronunciations that are readings of their full words."""
    short_forms = defaultdict(list)
    for spelling, readings in entries.items():
        if 1 <= len(spelling) <= 5 and spelling.isalpha():
            for ipa in readings:
                short_forms[ipa].append(spelling)
    for full, readings in entries.items():
        for ipa in list(readings):
            for short in short_forms.get(ipa, ()):
                if len(full) < max(2 * len(short), len(short) + 3):
                    continue
                # Abbreviations keep the initial and may omit medial letters (nr. → nummer).
                if full[0].casefold() != short[0].casefold():
                    continue
                letters = iter(full.casefold())
                if all(letter in letters for letter in short.casefold()):
                    entries[short].pop(ipa, None)


def packed_entries(archive, member):
    """Yield sorted UTF-8 rows with a preferred reading followed by distinct alternates."""
    entries = defaultdict(dict)
    with ZipFile(archive) as zipped, zipped.open(member) as raw:
        rows = csv.DictReader(io.TextIOWrapper(raw, encoding="utf-8", newline=""))
        for row in rows:
            pos = row["pos"].split("|", 1)[0]
            if pos == "AB":
                continue
            spelling = nfc(row["wordform"])
            ipa = nofabet_to_ipa(row["nofabet_transcription"], row["ipa_transcription"])
            priority = 2 if pos in FUNCTION_POS else int(pos in PREFERRED_CONTENT_POS)
            previous_priority, frequency = entries[spelling].get(ipa, (0, 0))
            entries[spelling][ipa] = (max(priority, previous_priority), frequency + 1)
    remove_expansions(entries)
    for spelling in sorted(entries, key=lambda word: (word.casefold(), word)):
        readings = entries[spelling]
        if readings:
            # Python's stable sort uses the CSV order to resolve otherwise equal readings.
            ranked = sorted(readings, key=readings.__getitem__, reverse=True)
            yield f"{spelling}\t{'|'.join(ranked)}\n".encode()


def verify(stream, sha256, size):
    try:
        digest = hashlib.sha256()
        count = 0
        while block := stream.read(1 << 20):
            count += len(block)
            if count > size:
                return False
            digest.update(block)
        return count == size and digest.hexdigest() == sha256
    except (OSError, EOFError, zlib.error):
        return False


def fetch(cache, pin):
    path = cache / pin["source_path"]
    if path.is_file():
        with path.open("rb") as source:
            if verify(source, pin["sha256"], pin["bytes"]):
                return path
    with tempfile.TemporaryDirectory(dir=path.parent) as directory:
        temporary = Path(directory) / "download"
        subprocess.run(
            [
                "curl", "--http1.1", "--fail", "--location", "--silent", "--show-error",
                "--retry", "2", "--retry-all-errors", "--max-time", "100",
                "--max-filesize", str(pin["bytes"]), "--output", str(temporary), pin["url"],
            ],
            check=True,
        )
        with temporary.open("rb") as source:
            if not verify(source, pin["sha256"], pin["bytes"]):
                raise ValueError(f"Size or SHA-256 mismatch for {pin['url']}")
        os.replace(temporary, path)
    return path


def prepare_nb(cache, pin):
    output = cache / pin["path"]
    if output.is_file():
        with gzip.open(output, "rb") as records:
            if verify(records, pin["tsv_sha256"], pin["tsv_bytes"]):
                return output
    archive = fetch(cache, pin)
    output.parent.mkdir(parents=True, exist_ok=True)
    hash_ = hashlib.sha256()
    size = 0
    with tempfile.NamedTemporaryFile(dir=output.parent, delete=False) as temporary:
        try:
            with gzip.GzipFile(filename="", mode="wb", fileobj=temporary, mtime=0, compresslevel=6) as records:
                for row in packed_entries(archive, pin["member"]):
                    hash_.update(row)
                    size += len(row)
                    records.write(row)
            if size != pin["tsv_bytes"] or hash_.hexdigest() != pin["tsv_sha256"]:
                raise ValueError("Packed NB Uttale rows do not match the pinned output")
            temporary.close()
            os.chmod(temporary.name, 0o644)
            os.replace(temporary.name, output)
        finally:
            Path(temporary.name).unlink(missing_ok=True)
    return output


def english_lemmas(stream, max_rank):
    for row in csv.DictReader(stream, delimiter="\t"):
        if int(row["rank"]) > max_rank:
            break
        lemma = row["lemma"]
        if lemma and not any(letter.isupper() for letter in lemma):
            yield lemma


def prepare_frequencies(cache):
    for locale, pin in PINS["frequency_lists"].items():
        source = fetch(cache, pin)
        with source.open(encoding="utf-8") as stream:
            if locale == "en":
                words = english_lemmas(stream, pin["max_rank"])
            else:
                words = (line.strip() for line in stream)
            folded = {nfc(word).casefold() for word in words if word}
        result = ("\n".join(sorted(folded)) + "\n").encode()
        if hashlib.sha256(result).hexdigest() != pin["list_sha256"]:
            raise ValueError(f"Generated word list for {locale} differs from the pin")
        output = ROOT / pin["list_path"]
        if output.suffix == ".gz":
            with output.open("wb") as file, gzip.GzipFile(
                filename="", mode="wb", fileobj=file, mtime=0, compresslevel=6
            ) as compressed:
                compressed.write(result)
        else:
            output.write_bytes(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    default = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "jack-voice/models"
    parser.add_argument("--cache", type=Path, default=os.environ.get("JACK_VOICE_MODEL_CACHE", default))
    parser.add_argument("--frequency-lists", action="store_true", help="refresh only the checked-in word lists")
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)
    if args.frequency_lists:
        prepare_frequencies(args.cache)
    else:
        print(prepare_nb(args.cache, PINS["nb_uttale"]).resolve())


if __name__ == "__main__":
    main()
