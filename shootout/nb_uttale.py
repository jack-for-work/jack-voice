#!/usr/bin/env python3
"""Audit NB Uttale and measure a compact East Norwegian lookup."""

import argparse
from collections import Counter, defaultdict
import csv
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import unicodedata
from zipfile import ZipFile

from benchmark import run_command, verify, write_json


HERE = Path(__file__).resolve().parent
PINS = HERE / "nb-uttale-pins.json"
WORDS = HERE / "nb-uttale-words.tsv"
COVERAGE = HERE / "nb-uttale-coverage.md"
MEASUREMENTS = HERE / "measurements-nb-uttale.json"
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
FALLBACKS = {"ʉ": "u", "ʏ": "y", "ɭ": "l", "g": "ɡ", "͡": ""}
SYLLABIC = re.compile(r"([lmnɭɳrs])̩")
LANGUAGE_TAG = re.compile(r"\([a-z0-9-]+\)")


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


def fold_for_vocab(ipa, vocab):
    """Preserve distinctions until the selected graph requires a substitution."""
    replacements = {}
    if "̩" not in vocab:
        def spell_syllabic(match):
            nucleus = match[1]
            replacement = "ə" + nucleus
            replacements[match[0]] = replacement.replace("ɭ", "l") if "ɭ" not in vocab else replacement
            return replacement

        ipa = SYLLABIC.sub(spell_syllabic, ipa)
    for phone in dict.fromkeys(ipa):
        if phone not in vocab:
            replacement = FALLBACKS.get(phone)
            if replacement is None or any(char not in vocab for char in replacement):
                raise ValueError(f"No fold for {phone!r} in {ipa!r}")
            replacements[phone] = replacement
    return "".join(replacements.get(phone, phone) for phone in ipa), replacements


def espeak_nb(executable, word):
    process = run_command([executable, "-q", "-v", "nb", "--ipa", "-b", "1"],
                          input=word + "\n", text=True, capture_output=True)
    return nfc(" ".join(LANGUAGE_TAG.sub("", process.stdout).split()))


def load_archive(path, words):
    pin = json.loads(PINS.read_text())["lexicon"]
    verify(path, pin)
    wanted = {nfc(word).casefold() for word in words}
    listed = defaultdict(set)
    records = defaultdict(set)
    with ZipFile(path) as archive:
        members = [file for file in archive.infolist() if not file.is_dir()]
        item = archive.getinfo(pin["member"])
        with archive.open(item) as raw:
            reader = csv.DictReader(io.TextIOWrapper(raw, encoding="utf-8", newline=""))
            count = 0
            for row in reader:
                count += 1
                word = nfc(row["wordform"])
                nofabet = row["nofabet_transcription"]
                archive_ipa = row["ipa_transcription"]
                converted = nofabet_to_ipa(nofabet, archive_ipa)
                records[word].add(converted)
                if word.casefold() in wanted:
                    listed[word.casefold()].add((word, row["pos"], nofabet, archive_ipa, converted))
            fields = reader.fieldnames
    stats = {
        "archive_bytes": path.stat().st_size, "archive_uncompressed_bytes": sum(file.file_size for file in members),
        "members": [file.filename for file in members],
        "east_written_bytes": item.file_size, "east_written_zip_member_bytes": item.compress_size,
        "east_written_rows": count, "east_written_wordforms": len(records),
        "east_written_casefolded_wordforms": len({word.casefold() for word in records}),
        "fields": fields,
    }
    return listed, records, stats


def find_term(listed, term):
    candidates = sorted(listed[nfc(term).casefold()])
    exact = [row for row in candidates if row[0] == nfc(term)]
    preferred = exact or candidates
    # A proper-name row is preferred where the catalogue marks one. Keep all variants in the audit.
    chosen = min(preferred, key=lambda row: (not row[1].startswith("PM"), row)) if preferred else None
    return "exact" if exact else "casefold" if candidates else "missing", candidates, chosen


def write_coverage(rows):
    lines = [
        "# NB Uttale coverage audit", "",
        "East Norwegian written-style IPA is shown as published. `casefold` indicates a capitalization fallback.",
        "A spelling hit can be a homograph. The judgement column compares the attested reading to eSpeak NG nb.",
        "", "| Term | Match | NB Uttale IPA | eSpeak nb IPA | Judgement |",
        "| --- | --- | --- | --- | --- |",
    ]
    for row in rows:
        source = ", ".join(f"`{ipa}`" for ipa in sorted({v["archive_ipa"] for v in row["variants"]})) or "—"
        lines.append(f"| {row['term']} | {row['match']} | {source} | `{row['espeak_ipa']}` | {row['note']} |")
    COVERAGE.write_text("\n".join(lines) + "\n")


def audit(args):
    with WORDS.open(newline="") as source:
        words = list(csv.DictReader(source, delimiter="\t"))
    listed, entries, stats = load_archive(args.archive, [row["term"] for row in words])
    rows = []
    for row in words:
        word = row["term"]
        result, variants, chosen = find_term(listed, word)
        if (chosen is None) != (row["judgement"] == "missing"):
            raise ValueError(f"Coverage judgement disagrees with lookup for {word}")
        rows.append({
            **row, "match": result, "espeak_ipa": espeak_nb(args.espeak, word),
            "variants": [dict(zip(("wordform", "pos", "nofabet", "archive_ipa", "ipa"), item)) for item in variants],
            "selected_ipa": chosen[-1] if chosen else None,
        })

    # Group equal folded keys while preserving case and alternate pronunciations.
    # Estimate a memory-mapped map as UTF-8 records plus a u32 row-start index.
    packed = "".join(f"{word}\t{'|'.join(sorted(entries[word]))}\n"
                     for word in sorted(entries, key=lambda word: (word.casefold(), word))).encode("utf-8")
    (args.scratch / "east-written.tsv").write_bytes(packed)
    compressed = gzip.compress(packed, compresslevel=6, mtime=0)
    stats.update({
        "sorted_tsv_bytes": len(packed), "sorted_tsv_gzip6_bytes": len(compressed),
        "sorted_tsv_sha256": hashlib.sha256(packed).hexdigest(),
        "sorted_tsv_u32_index_bytes": 4 * (len(entries) + 1),
        "converted_ipa_inventory": sorted({char for values in entries.values() for ipa in values for char in ipa}),
    })
    write_json(MEASUREMENTS, {"stats": stats, "coverage": rows})
    write_coverage(rows)
    print(stats, flush=True)
    print(Counter(row["match"] for row in rows), Counter(row["judgement"] for row in rows), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--espeak", type=Path, default=Path("espeak-ng"))
    args = parser.parse_args()
    args.scratch.mkdir(parents=True, exist_ok=True)
    audit(args)


if __name__ == "__main__":
    main()
