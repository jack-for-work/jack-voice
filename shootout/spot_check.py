#!/usr/bin/env python3
"""Transcribe selected mixed takes with the same Whisper base pin as #4869."""

import argparse
import json
from pathlib import Path
import shutil
from urllib.request import urlopen

from benchmark import MANIFEST, THREADS, run_command, verify, write_json
from frontend import PHONEME_ENGINES


HERE = Path(__file__).resolve().parent
PANEL = {
    "en": ("zonos-ptq", "phonon-31m", "kokoro-fp32-af-heart", "supertonic-3"),
    "nb-NO": ("zonos-ptq", "piper-vox", "piper-nvcc", "canora-fp32-ingrid"),
    "pt-BR": ("zonos-ptq", "piper-jeff", "canora-fp32-beatriz", "kitten-nano", "supertonic-3"),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scratch", type=Path)
    parser.add_argument("--output", type=Path, default=HERE / "transcripts.json")
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    args = parser.parse_args()

    import numpy as np
    from faster_whisper import WhisperModel

    assets = json.loads((HERE / "pins" / "whisper.json").read_text())["files"]
    model_dir = args.scratch / "models" / "whisper-base"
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
    results = []
    for locale, candidates in PANEL.items():
        for candidate in candidates:
            engine = MANIFEST["candidates"][f"{candidate}:{locale}"]["engine"]
            supports_routing = locale != "en" and engine in PHONEME_ENGINES
            for number in ((1, 2, 5) if locale == "en" else (2, 3, 9)):
                editions = ["", "-routed"] if supports_routing else [""]
                for edition in editions:
                    path = Path(candidate) / locale / f"{number:02d}{edition}.mp3"
                    decoded = run_command([args.ffmpeg, "-v", "error", "-threads", "1",
                                           "-i", HERE / "samples" / path, "-f", "f32le",
                                           "-ar", "16000", "-ac", "1", "pipe:1"], capture_output=True)
                    audio = np.frombuffer(decoded.stdout, dtype="<f4")
                    segments, _ = model.transcribe(audio,
                                                   language={"en": "en", "nb-NO": "no", "pt-BR": "pt"}[locale],
                                                   beam_size=1, temperature=0.0,
                                                   condition_on_previous_text=False)
                    transcript = " ".join(segment.text.strip() for segment in segments)
                    results.append({"file": path.as_posix(), "transcript": transcript})
                    print(f"{path}: {transcript}", flush=True)
    write_json(args.output, results)
    del model
    for asset in assets:
        (model_dir / asset["name"]).unlink()
    model_dir.rmdir()


if __name__ == "__main__":
    main()
