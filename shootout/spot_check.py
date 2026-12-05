#!/usr/bin/env python3
"""Transcribe selected takes with the same Whisper base pin as #4869."""

import argparse
from contextlib import contextmanager
import json
from pathlib import Path
import shutil
from urllib.request import urlopen

from benchmark import MANIFEST, THREADS, run_command, verify, write_json
from frontend import PHONEME_ENGINES
from prompt_sets import has_routed_take, load_prompts, sample_directory


HERE = Path(__file__).resolve().parent
PANEL = {
    "en": ("zonos-ptq", "phonon-31m", "kokoro-fp32-af-heart", "supertonic-3"),
    "nb-NO": ("zonos-ptq", "piper-vox", "piper-nvcc", "canora-fp32-ingrid"),
    "pt-BR": ("zonos-ptq", "piper-jeff", "canora-fp32-beatriz", "kitten-nano", "supertonic-3"),
}


V2_PANEL = {
    "en": ("zonos-ptq", "phonon-31m", "piper-kathleen", "kokoro-fp32-af-heart", "kitten-nano", "supertonic-3"),
    "nb-NO": ("zonos-ptq", "piper-vox", "canora-fp32-ingrid"),
    "pt-BR": ("zonos-ptq", "piper-jeff", "kokoro-fp32-pf-dora", "canora-fp32-beatriz",
              "kitten-nano", "kitten-pico", "supertonic-3"),
}
V2_NUMBERS = {"en": {2, 4, 6, 7, 9, 10}, "nb-NO": {3, 5, 6, 9}, "pt-BR": {2, 4, 5, 7, 8}}
V2_MIXED_PANEL = {
    "en": ("piper-kathleen", "kokoro-fp32-af-heart", "kitten-nano"),
    "nb-NO": ("piper-vox", "canora-fp32-ingrid"),
    "pt-BR": ("canora-fp32-beatriz", "kitten-nano", "kitten-pico"),
}


def cases(prompt_set):
    panel = PANEL if prompt_set == "v1" else V2_PANEL
    prompts = load_prompts(prompt_set)
    for locale, candidates in panel.items():
        for candidate in candidates:
            config = MANIFEST["candidates"][f"{candidate}:{locale}"]
            if prompt_set == "v1":
                for number in ((1, 2, 5) if locale == "en" else (2, 3, 9)):
                    yield locale, Path(candidate) / locale / f"{number:02d}.mp3"
                    if locale != "en" and config["engine"] in PHONEME_ENGINES:
                        yield locale, Path(candidate) / locale / f"{number:02d}-routed.mp3"
            else:
                for number, text in enumerate(prompts[locale], 1):
                    baseline = number in V2_NUMBERS[locale]
                    routed = candidate in V2_MIXED_PANEL[locale] and has_routed_take(
                        config, prompt_set, number, text
                    )
                    if baseline or routed:
                        yield locale, Path(candidate) / locale / f"{number:02d}.mp3"
                    if routed:
                        yield locale, Path(candidate) / locale / f"{number:02d}-routed.mp3"


@contextmanager
def whisper_model(scratch):
    from faster_whisper import WhisperModel

    assets = json.loads((HERE / "pins" / "whisper.json").read_text())["files"]
    model_dir = scratch / "models" / "whisper-base"
    model_dir.mkdir(parents=True, exist_ok=True)
    for asset in assets:
        path = model_dir / asset["name"]
        if not path.exists():
            partial = path.with_name(path.name + ".part")
            try:
                with urlopen(asset["url"], timeout=120) as source, partial.open("wb") as target:
                    shutil.copyfileobj(source, target)
                verify(partial, asset)
                partial.replace(path)
            finally:
                partial.unlink(missing_ok=True)
        else:
            verify(path, asset)

    model = WhisperModel(str(model_dir), device="cpu", cpu_threads=THREADS, compute_type="int8",
                         local_files_only=True)
    try:
        yield model
    finally:
        del model
        for asset in assets:
            (model_dir / asset["name"]).unlink()
        model_dir.rmdir()


def transcribe_file(model, ffmpeg, path, locale):
    import numpy as np

    decoded = run_command([ffmpeg, "-v", "error", "-threads", "1",
                           "-i", path, "-f", "f32le", "-ar", "16000",
                           "-ac", "1", "pipe:1"], capture_output=True)
    audio = np.frombuffer(decoded.stdout, dtype="<f4")
    segments, _ = model.transcribe(audio, language={"en": "en", "nb-NO": "no", "pt-BR": "pt"}[locale],
                                   beam_size=1, temperature=0.0, condition_on_previous_text=False)
    return " ".join(segment.text.strip() for segment in segments)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scratch", type=Path)
    parser.add_argument("--prompt-set", choices=("v1", "v2"), default="v1")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    args = parser.parse_args()
    if args.output is None:
        filename = "transcripts.json" if args.prompt_set == "v1" else "transcripts-v2.json"
        args.output = HERE / filename
    samples = sample_directory(args.prompt_set)

    results = []
    with whisper_model(args.scratch) as model:
        for locale, path in cases(args.prompt_set):
            transcript = transcribe_file(model, args.ffmpeg, samples / path, locale)
            results.append({"file": path.as_posix(), "transcript": transcript})
            print(f"{path}: {transcript}", flush=True)
    write_json(args.output, results)


if __name__ == "__main__":
    main()
