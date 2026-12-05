#!/usr/bin/env python3
"""Render a controlled Norwegian eSpeak versus NB Uttale comparison."""

import argparse
from collections import Counter
from functools import partial
from pathlib import Path
import platform

from benchmark import MANIFEST, THREADS, audio_digest, measure, read_json, save_mp3, write_json
from male_voice_round import NORMAL
from nb_uttale import MEASUREMENTS, SYLLABIC, fold_for_vocab
from pronunciation import LEXICON, Lexicon
from speed_round import clipping_check, open_voice


HERE = Path(__file__).resolve().parent
PROMPTS = HERE / "nb-uttale-prompts.json"
SAMPLES = HERE / "samples-nb-uttale"
PANEL = ("kokoro-fp32-af-heart:en", "canora-fp32-ingrid:nb-NO", "canora-fp32-beatriz:pt-BR")
MODES = {"espeak": "eSpeak NG nb", "nb-uttale": "NB Uttale"}


class AuditionLexicon(Lexicon):
    def __init__(self, entries, mode):
        super().__init__(entries)
        self.mode = mode

    def resolve(self, word, vocab):
        source = self.words[word.casefold()]
        phones, changes = fold_for_vocab(source, vocab)
        return {"word": word, "source": self.mode, "ipa": source, "phones_sent": phones,
                "substitutions": changes}


def layered_lookup(rows):
    hand = {word.casefold(): ipa for word, ipa in read_json(LEXICON).items()}
    result = {}
    for row in rows:
        word = row["term"]
        if word.casefold() in hand:
            source, ipa = "hand-override", hand[word.casefold()]
        elif row["selected_ipa"] is not None:
            source, ipa = "nb-uttale", row["selected_ipa"]
        else:
            source, ipa = "espeak", row["espeak_ipa"]
        result[word] = {"source": source, "ipa": ipa}
    return result


def render_voice(args, key, prompts, lexica, inventory, syllabic):
    import numpy as np

    renderer, paths = open_voice(args, key)
    config, locale = key.split(":")
    candidate = MANIFEST["candidates"][key]
    model_config = read_json(paths[candidate["config"]])
    vocab = model_config.get("model", model_config)["vocab"]
    missing = sorted(set(inventory).difference(vocab, {"̩"}))
    graph_folds = {phone: fold_for_vocab(phone, vocab)[0] for phone in missing}
    if "̩" not in vocab:
        graph_folds.update({segment: fold_for_vocab(segment, vocab)[0] for segment in syllabic})

    clips = []
    for mode, lexicon in lexica.items():
        text = prompts["sentences"][locale]
        chunks = []
        # Both modes inject Norwegian phones at the same boundaries. Surrounding
        # text follows the usual reply-locale phonemizer in each mode.
        pcm, rate, measures = measure(partial(renderer, speed=NORMAL[locale], lexicon=lexicon,
                                              raw_audio=chunks), text, False)
        if [hit["word"] for hit in measures["lexicon_hits"]] != prompts["terms"]:
            raise ValueError(f"Unexpected target spans for {locale} {mode}")
        file = Path(config) / locale / f"{mode}.mp3"
        save_mp3(args.ffmpeg, pcm, rate, args.samples / file)
        clips.append({
            "candidate": key, "locale": locale, "speed": NORMAL[locale], "mode": mode, "text": text,
            "file": file.as_posix(), **measures, **audio_digest(pcm, rate, np),
            "clipping": clipping_check(chunks, np),
        })
        print(f"{locale} {mode}: {measures['audio_s']:.2f}s", flush=True)
    del renderer
    return clips, graph_folds, paths


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--samples", type=Path, default=SAMPLES)
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    parser.add_argument("--espeak", type=Path, default=Path("espeak-ng"))
    parser.set_defaults(prompt_set="v2", speed=1.0)
    args = parser.parse_args()

    measurements = read_json(MEASUREMENTS)
    prompts = read_json(PROMPTS)
    coverage = {row["term"]: row for row in measurements["coverage"]}
    if not all(coverage[word]["judgement"] == "material" for word in prompts["terms"]):
        raise ValueError("Audition terms must have a material difference in the audit")
    lexica = {
        mode: AuditionLexicon({word: coverage[word][column] for word in prompts["terms"]}, mode)
        for mode, column in (("espeak", "espeak_ipa"), ("nb-uttale", "selected_ipa"))
    }
    syllabic = sorted({match[0] for match in SYLLABIC.finditer((args.scratch / "east-written.tsv").read_text())})
    measurements.update(host=platform.node(), threads=THREADS, clips=[], graph_folds={},
                        layered_lookup=layered_lookup(measurements["coverage"]))
    remaining = Counter(file for key in PANEL for file in MANIFEST["candidates"][key]["files"])
    for key in PANEL:
        clips, folds, paths = render_voice(args, key, prompts, lexica,
                                           measurements["stats"]["converted_ipa_inventory"], syllabic)
        measurements["clips"].extend(clips)
        measurements["graph_folds"][key] = folds
        write_json(MEASUREMENTS, measurements)
        for file, path in paths.items():
            remaining[file] -= 1
            if remaining[file] == 0:
                path.unlink()


if __name__ == "__main__":
    main()
