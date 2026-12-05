#!/usr/bin/env python3
"""Render the lexicon demo and extend the existing speaking-speed round."""

import argparse
from functools import partial
from pathlib import Path
import platform

from benchmark import MANIFEST, THREADS, audio_digest, measure, read_json, save_mp3, write_json
from pronunciation import LEXICON, Lexicon
from prompt_sets import load_prompts
from speed_round import MEASUREMENTS as SPEED_MEASUREMENTS
from speed_round import SAMPLES as SPEED_SAMPLES
from speed_round import TAKES, clipping_check, open_voice, run_voice
from spot_check import transcribe_file, whisper_model


SPEEDS = (1.35, 1.4)
HERE = Path(__file__).resolve().parent
SAMPLES = HERE / "samples-lexicon"
MEASUREMENTS = HERE / "measurements-lexicon.json"
MODES = {
    "kokoro-fp32-af-heart:en": ("span-only", "lexicon"),
    "canora-fp32-ingrid:nb-NO": ("lexicon",),
    "canora-fp32-beatriz:pt-BR": ("lexicon",),
}


def render_demo(args, key, render, lexicon, prompts):
    import numpy as np

    slug, locale = key.split(":")
    takes = []
    for mode in MODES[key]:
        for speed in SPEEDS:
            chunks = []
            renderer = partial(render, speed=speed, raw_audio=chunks,
                               lexicon=lexicon if mode == "lexicon" else None)
            pcm, rate, metrics = measure(renderer, prompts[locale][1], True)
            path = Path(slug) / locale / f"02-{mode}-s{speed}.mp3"
            save_mp3(args.ffmpeg, pcm, rate, SAMPLES / path)
            take = {
                "candidate": key, "mode": mode, "speed": speed, "prompt": 2, "file": path.as_posix(),
                **metrics, **audio_digest(pcm, rate, np), "clipping": clipping_check(chunks, np),
            }
            takes.append(take)
            print(f"{path}: {take['phones_sent']}", flush=True)
    return takes


def render_all(args):
    args.samples = SPEED_SAMPLES
    prompts = load_prompts("v2")
    lexicon = Lexicon()
    host = {"host": platform.node(), "kernel": platform.release(), "threads": THREADS}
    demo = {**host, "prompt_set": "v2", "takes": [], "vocabulary": {}}
    speed_data = read_json(SPEED_MEASUREMENTS)
    speed_data["added_speed_round"] = {**host, "speeds": list(SPEEDS)}
    speed_data["configurations"] = [row for row in speed_data["configurations"] if row["speed"] not in SPEEDS]
    order = list(TAKES)
    for key in order:
        render, paths = open_voice(args, key)
        config = read_json(paths[MANIFEST["candidates"][key]["config"]])
        vocab = config.get("model", config)["vocab"]
        demo["vocabulary"][key] = [lexicon.resolve(word, vocab) for word in read_json(LEXICON)]
        demo["takes"].extend(render_demo(args, key, render, lexicon, prompts))
        speed_data["configurations"].extend(run_voice(args, key, TAKES[key], prompts, render, SPEEDS))
        del render
        speed_data["configurations"].sort(key=lambda row: (order.index(row["candidate"]), row["speed"]))
        write_json(MEASUREMENTS, demo)
        write_json(SPEED_MEASUREMENTS, speed_data)
        for path in paths.values():
            path.unlink()


def audit_samples(args):
    demo = read_json(MEASUREMENTS)
    speed_data = read_json(SPEED_MEASUREMENTS)
    with whisper_model(args.scratch) as model:
        entries = [(row, row["candidate"].split(":")[1], SAMPLES) for row in demo["takes"]]
        entries.extend((take, row["candidate"].split(":")[1], SPEED_SAMPLES)
                       for row in speed_data["configurations"] if row["speed"] in SPEEDS
                       for take in row["runs"][-1]["takes"])
        for take, locale, root in entries:
            take["transcript"] = transcribe_file(model, args.ffmpeg, root / take["file"], locale)
            print(f"{take['file']}: {take['transcript']}", flush=True)
    write_json(MEASUREMENTS, demo)
    write_json(SPEED_MEASUREMENTS, speed_data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--espeak", type=Path, default=Path("espeak-ng"))
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    parser.add_argument("--audit-only", action="store_true")
    parser.set_defaults(prompt_set="v2", speed=1.0)
    args = parser.parse_args()
    if args.audit_only:
        audit_samples(args)
    else:
        render_all(args)


if __name__ == "__main__":
    main()
