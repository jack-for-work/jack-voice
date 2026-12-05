#!/usr/bin/env python3
"""Compare FP32 voices at D1508 Normal speed with the Norwegian lexicon."""

import argparse
from collections import Counter
from functools import partial
import os
from pathlib import Path
import platform

from benchmark import MANIFEST, THREADS, file_path, onnx_renderer, read_json, write_json
from frontend import ESPEAK
from pronunciation import Lexicon
from prompt_sets import has_routed_take, load_prompts
from speed_round import audit_samples, run_voice


HERE = Path(__file__).resolve().parent
SAMPLES = HERE / "samples-male-voices"
MEASUREMENTS = HERE / "measurements-male-voices.json"
DECISION = "https://github.com/jack-for-work/apps/issues/693#issuecomment-7445472380"
GRADE_SOURCE = "https://huggingface.co/hexgrad/Kokoro-82M/blob/f3ff3571791e39611d31c381e3a41a3af07b4987/VOICES.md"
NORMAL = {"en": 1.3, "nb-NO": 1.4, "pt-BR": 1.35}
PROMPTS = (2, 5, 8)
PANEL = (
    ("kokoro-fp32-af-heart:en", "am_michael", "C+", False),
    ("kokoro-fp32-af-heart:en", "am_fenrir", "C+", False),
    ("kokoro-fp32-af-heart:en", "am_puck", "C+", False),
    ("kokoro-fp32-af-heart:en", "bm_george", "C", False),
    ("kokoro-fp32-af-heart:en", "af_heart", "A", True),
    ("kokoro-fp32-pf-dora:pt-BR", "pm_alex", None, False),
    ("canora-fp32-ingrid:nb-NO", "lars", None, False),
    ("canora-fp32-ingrid:nb-NO", "ingrid", None, True),
    ("canora-fp32-beatriz:pt-BR", "rafael", None, False),
    ("canora-fp32-beatriz:pt-BR", "beatriz", None, True),
)


def configurations():
    for template, voice, grade, reference in PANEL:
        base = MANIFEST["candidates"][template]
        engine, locale = base["engine"], base["locale"]
        path = Path(base["voice"]).with_name(f"{voice}.bin").as_posix()
        key = f"{engine}-fp32-{voice.replace('_', '-')}:{locale}"
        candidate = {
            **base,
            "voice": path,
            "files": [path if file == base["voice"] else file for file in base["files"]],
        }
        if voice == "bm_george":
            candidate["espeak_voice"] = "en-gb"
        yield key, candidate, voice, grade, reference


def render(args):
    prompts = load_prompts("v2")
    lexicon = Lexicon()
    panel = list(configurations())
    measurements = {
        "host": platform.node(), "kernel": platform.release(), "threads": THREADS,
        "host_load_average_start": os.getloadavg(), "prompt_set": "v2", "lexicon": "lexicon-nb.json",
        "normal_speed_decision": DECISION, "kokoro_grade_source": GRADE_SOURCE, "configurations": [],
    }
    if args.resume and args.output.is_file():
        measurements = read_json(args.output)
        completed = {row["candidate"] for row in measurements["configurations"]
                     if all((args.samples / take["file"]).is_file() for take in row["runs"][-1]["takes"])}
        measurements["configurations"] = [row for row in measurements["configurations"]
                                          if row["candidate"] in completed]
        panel = [entry for entry in panel if entry[0] not in completed]

    uses = Counter(file for _, candidate, *_ in panel for file in candidate["files"])
    for key, candidate, voice, grade, reference in panel:
        locale = candidate["locale"]
        files = {file: file_path(args.scratch / "models", file) for file in candidate["files"]}
        takes = [f"{number:02d}-routed" if has_routed_take(candidate, "v2", number, prompts[locale][number - 1])
                 else f"{number:02d}" for number in PROMPTS]
        renderer = onnx_renderer(args, candidate, files)
        row, = run_voice(args, key, takes, prompts, partial(renderer, lexicon=lexicon), (NORMAL[locale],))
        del renderer
        pin = MANIFEST["files"][candidate["voice"]]
        row.update(
            voice=voice, voice_file=candidate["voice"], voice_bytes=files[candidate["voice"]].stat().st_size,
            voice_sha256=pin["sha256"], voice_url=pin["url"], license=pin["license"], license_url=pin["license_url"],
            graph=candidate["model"], publisher_grade=grade, reference=reference, locale=locale,
            espeak_voice=candidate.get("espeak_voice", ESPEAK[locale]), host_load_average=os.getloadavg(),
        )
        measurements["configurations"].append(row)
        write_json(args.output, measurements)
        for file, path in files.items():
            uses[file] -= 1
            if not uses[file]:
                path.unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--samples", type=Path, default=SAMPLES)
    parser.add_argument("--output", type=Path, default=MEASUREMENTS)
    parser.add_argument("--espeak", type=Path, default=Path("espeak-ng"))
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    parser.add_argument("--audit-only", action="store_true")
    parser.add_argument("--resume", action="store_true")
    parser.set_defaults(prompt_set="v2", speed=1.0)
    args = parser.parse_args()
    if args.audit_only:
        audit_samples(args)
    else:
        render(args)


if __name__ == "__main__":
    main()
