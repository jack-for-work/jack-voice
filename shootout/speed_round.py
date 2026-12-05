#!/usr/bin/env python3
"""Verify the graph speed input and render the selected v2 takes on CPU."""

import argparse
from collections import defaultdict
from functools import partial
import json
import os
from pathlib import Path
import platform
from statistics import median

from benchmark import (
    MANIFEST, THREADS, audio_digest, file_path, measure, onnx_renderer, save_mp3, write_json,
)
from frontend import route
from prompt_sets import load_prompts
from spot_check import transcribe_file, whisper_model


HERE = Path(__file__).resolve().parent
SPEEDS = (1.0, 1.15, 1.3, 1.35, 1.4, 1.45)
TAKES = {
    "canora-fp32-ingrid:nb-NO": ("02-routed", "05", "08-routed"),
    "kokoro-fp32-af-heart:en": ("02", "05", "07"),
    "canora-fp32-beatriz:pt-BR": ("02-routed", "05", "08-routed"),
}
SAMPLES = HERE / "samples-speed"
MEASUREMENTS = HERE / "measurements-speed.json"


def open_voice(args, key):
    candidate = MANIFEST["candidates"][key]
    paths = {file: file_path(args.scratch / "models", file) for file in candidate["files"]}
    return onnx_renderer(args, candidate, paths), paths


def prompt_for(key, take, prompts):
    number = int(take.split("-")[0])
    candidate = MANIFEST["candidates"][key]
    text = prompts[candidate["locale"]][number - 1]
    routed = take.endswith("-routed")
    return text, routed


def speed_check(args, prompts):
    checks = {}
    for key, takes in TAKES.items():
        render, _ = open_voice(args, key)
        text, routed = prompt_for(key, takes[0], prompts)
        seconds = [measure(partial(render, speed=speed), text, routed)[2]["audio_s"]
                   for speed in (SPEEDS[0], SPEEDS[-1])]
        del render
        print(f"{key} {takes[0]}: {seconds[0]:.3f}s at 1.0, {seconds[1]:.3f}s at 1.45", flush=True)
        if seconds[1] >= seconds[0] * 0.98:
            raise SystemExit(f"Speed input did not meaningfully shorten {key}. Stop before rendering.")
        checks[key] = {"take": takes[0], "audio_s_at_1.0": seconds[0], "audio_s_at_1.45": seconds[1]}
    return checks


def summarize(rows):
    return {f"median_{metric}": median(row[metric] for row in rows)
            for metric in ("ttfa_s", "rtf", "audio_s")}


def clipping_check(chunks, np):
    over_range = 0
    peak = 0.0
    total = 0
    for chunk in chunks:
        amplitude = np.abs(chunk)
        over_range += int(np.count_nonzero(amplitude > 1.0))
        peak = max(peak, float(amplitude.max(initial=0)))
        total += len(chunk)
    return {"float_peak": peak, "over_range_samples": over_range, "total_samples": total}


def run_voice(args, key, takes, prompts, render, speeds=SPEEDS):
    import numpy as np

    config, locale = key.split(":")
    selected = {take: prompt_for(key, take, prompts) for take in takes}
    records = defaultdict(list)
    for run in range(3):
        # Rotate speed order across rounds to reduce sensitivity to host drift.
        offset = run % len(speeds)
        for speed in (*speeds[offset:], *speeds[:offset]):
            for take, (text, routed) in selected.items():
                chunks = []
                pcm, rate, metrics = measure(partial(render, speed=speed, raw_audio=chunks), text, routed)
                record = {"take": take, **metrics, "clipping": clipping_check(chunks, np)}
                if run == 2:
                    relative = Path(config) / locale / f"{take}-s{speed}.mp3"
                    save_mp3(args.ffmpeg, pcm, rate, args.samples / relative)
                    record.update(file=relative.as_posix(), **audio_digest(pcm, rate, np))
                    if routed:
                        record["route_locales"] = [span.locale for span in route(text, locale, "v2")]
                records[speed].append(record)
    rows = []
    for speed in speeds:
        measurements = records[speed]
        runs = []
        for i in range(3):
            batch = measurements[i * len(takes):(i + 1) * len(takes)]
            runs.append({"run": i + 1, "takes": batch})
        medians_by_run = [summarize(run["takes"]) for run in runs]
        summary = {metric: median(run[metric] for run in medians_by_run)
                   for metric in medians_by_run[0]}
        rows.append({"candidate": key, "speed": speed, **summary, "runs": runs})
        print(f"{key} {speed:g}x: TTFA {summary['median_ttfa_s']:.3f}s, RTF {summary['median_rtf']:.3f}, "
              f"audio {summary['median_audio_s']:.3f}s", flush=True)
    return rows


def audit_samples(args):
    measurements = json.loads(args.output.read_text())
    with whisper_model(args.scratch) as model:
        for row in measurements["configurations"]:
            locale = row["candidate"].split(":")[1]
            for take in row["runs"][-1]["takes"]:
                take["transcript"] = transcribe_file(model, args.ffmpeg, args.samples / take["file"], locale)
                print(f"{take['file']}: {take['transcript']}", flush=True)
    write_json(args.output, measurements)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--samples", type=Path, default=SAMPLES)
    parser.add_argument("--output", type=Path, default=MEASUREMENTS)
    parser.add_argument("--espeak", type=Path, default=Path("espeak-ng"))
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    parser.add_argument("--audit-only", action="store_true", help="Transcribe the rendered MP3s for comparison")
    parser.set_defaults(prompt_set="v2", speed=1.0)
    args = parser.parse_args()
    if args.audit_only:
        audit_samples(args)
        return

    prompts = load_prompts("v2")
    checks = speed_check(args, prompts)
    measurements = {
        "host": platform.node(), "kernel": platform.release(), "threads": THREADS,
        "host_load_average_start": os.getloadavg(), "prompt_set": "v2",
        "graph_speed_checks": checks, "configurations": [],
    }
    for key, takes in TAKES.items():
        render, paths = open_voice(args, key)
        measurements["configurations"].extend(run_voice(args, key, takes, prompts, render))
        del render
        write_json(args.output, measurements)
        for path in paths.values():
            path.unlink()


if __name__ == "__main__":
    main()
