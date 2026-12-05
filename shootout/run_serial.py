#!/usr/bin/env python3
"""Run one inference process at a time and retire artefacts after their final take."""

import argparse
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys

from prompt_sets import has_routed_take, load_prompts, run_directory, sample_directory


HERE = Path(__file__).resolve().parent


def complete(args, key, config, prompts):
    record = run_directory(args.scratch, args.prompt_set) / key.replace(":", "--") / "results.json"
    if not record.is_file():
        return False
    data = json.loads(record.read_text())
    lines = prompts[config["locale"]]
    count = len(lines) + sum(has_routed_take(config, args.prompt_set, i, text)
                             for i, text in enumerate(lines, 1))
    samples = data["samples"]
    return (data["candidate"] == key and len(data["benchmark"]) == args.repeat
            and len(samples) == count and all((args.samples / row["file"]).is_file() for row in samples))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--group", choices=["all", "zonos", "piper", "kokoro", "canora", "kitten", "phonon", "supertonic"],
                        default="all")
    parser.add_argument("--only", action="append", default=[], help="Run this candidate:locale")
    parser.add_argument("--keep-models", action="store_true")
    parser.add_argument("--resume", action="store_true")
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--prompt-set", choices=("v1", "v2"), default="v1")
    parser.add_argument("--samples", type=Path)
    args, benchmark_args = parser.parse_known_args()
    args.samples = args.samples or sample_directory(args.prompt_set)
    manifest = json.loads((HERE / "models.json").read_text())
    candidates = [(key, config) for key, config in manifest["candidates"].items()
                  if args.group in {"all", config["engine"]} and (not args.only or key in args.only)]
    if not candidates:
        parser.error("No candidates matched")
    if args.resume:
        prompts = load_prompts(args.prompt_set)
        candidates = [(key, config) for key, config in candidates
                      if not complete(args, key, config, prompts)]
        benchmark_args.append("--resume")
    uses = Counter(file for _, config in candidates for file in config["files"])
    for key, config in candidates:
        subprocess.run([sys.executable, str(HERE / "benchmark.py"), key, "--scratch", str(args.scratch),
                        "--prompt-set", args.prompt_set, "--samples", str(args.samples), "--repeat", str(args.repeat),
                        *benchmark_args], check=True)
        for file in config["files"]:
            uses[file] -= 1
            if uses[file] == 0 and not args.keep_models:
                (args.scratch / "models" / file).unlink()


if __name__ == "__main__":
    main()
