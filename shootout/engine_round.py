#!/usr/bin/env python3
"""Render the pinned engine through stdio and check an independent diagnostic replay."""

import argparse
from array import array
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import platform
import struct
import subprocess
import sys

from benchmark import MANIFEST, file_path, read_json, run_command, save_mp3, write_json
from prompt_sets import load_prompts
from spot_check import transcribe_file, whisper_model


HERE = Path(__file__).resolve().parent
COMMIT = "3ad2e9eb260d8310eecce144c8e222069ba78250"
SAMPLES = HERE / "samples-engine"
MEASUREMENTS = HERE / "measurements-engine.json"
PANEL = {
    "pm_alex": ("pt-BR", 1.35, (5, 8, 2)),
    "am_puck": ("en", 1.3, (2, 5)),
}
KOKORO = "Kokoro-82M-v1.0-ONNX"
MODEL = f"{KOKORO}/onnx/model.onnx"
TOKENIZER = f"{KOKORO}/tokenizer.json"
RATE = 24_000
LIMIT = 32_112
TRACE_PREFIX = "jack-voice audit "


def require(condition, message):
    if not condition:
        raise ValueError(message)


def file_sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


@contextmanager
def engine_process(binary, log_path):
    with log_path.open("wb") as log, subprocess.Popen(
        [str(binary.resolve())], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log,
    ) as process:
        try:
            yield process
        finally:
            process.stdin.close()
            try:
                result = process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
                raise
        require(result == 0, f"Engine exited with {result}. See {log_path}")


def send(process, request):
    process.stdin.write((json.dumps({"version": 1, **request}, ensure_ascii=False) + "\n").encode())
    process.stdin.flush()


def receive(process):
    line = process.stdout.readline()
    require(line, "Unexpected EOF from the engine")
    response = json.loads(line)
    require(response.get("version") == 1 and response.get("type") != "error", str(response))
    return response


def speak(process, ident, locale, text):
    send(process, {"type": "speak", "id": ident, "locale": locale, "text": text, "speed": "normal"})
    pcm = bytearray()
    seq = 0
    while True:
        response = receive(process)
        require(response.get("id") == ident, str(response))
        if response.get("type") == "done":
            require(pcm, f"No PCM for {ident}")
            return bytes(pcm), seq
        require(response.get("type") == "audio" and response.get("seq") == seq
                and response.get("sample_rate") == RATE, str(response))
        length_bytes = process.stdout.read(4)
        require(len(length_bytes) == 4, f"Incomplete frame header for {ident}")
        length, = struct.unpack("<I", length_bytes)
        require(2 <= length <= 1920 and length % 2 == 0, f"Invalid PCM frame length {length}")
        frame = process.stdout.read(length)
        require(len(frame) == length, f"Incomplete PCM frame for {ident}")
        pcm.extend(frame)
        seq += 1


def take_audio(pcm, frames):
    samples = array("h")
    samples.frombytes(pcm)
    if sys.byteorder != "little":
        samples.byteswap()
    peak = max(map(abs, samples))
    return {
        "sample_rate": RATE, "frames": frames, "total_samples": len(samples),
        "peak_pcm16": peak, "peak_full_scale": peak / 32767,
        "full_scale_samples": sum(abs(sample) >= 32767 for sample in samples),
        "pcm_sha256": hashlib.sha256(pcm).hexdigest(),
    }


def mp3_peak(ffmpeg, path):
    decoded = run_command([ffmpeg, "-v", "error", "-threads", "1", "-i", path,
                           "-f", "f32le", "-ac", "1", "pipe:1"], capture_output=True)
    samples = array("f")
    samples.frombytes(decoded.stdout)
    if sys.byteorder != "little":
        samples.byteswap()
    require(samples, f"No decoded MP3 audio for {path}")
    return {"mp3_float_peak": max(map(abs, samples)),
            "mp3_over_range_samples": sum(abs(sample) > 1.0 for sample in samples)}


def read_trace(log, offset, id_to_phone):
    with log.open("rb") as source:
        source.seek(offset)
        lines = source.read()
        offset = source.tell()
    messages = lines.decode("utf-8").splitlines()
    events = [json.loads(line.removeprefix(TRACE_PREFIX)) for line in messages if line.startswith(TRACE_PREFIX)]
    normalized, = [event["text"] for event in events if event["event"] == "normalized"]
    chunks = [event for event in events if event["event"] == "phonemes"]
    raw = [event for event in events if event["event"] == "raw_pcm"]
    require(chunks and len(chunks) == len(raw), f"Missing trace chunks in {log}")
    return offset, {
        "normalized_text": normalized,
        "phoneme_chunks": [
            {"ipa": chunk["ipa"], "tokens": chunk["ids"],
             "graph_phones": "".join(id_to_phone[token] for token in chunk["ids"])}
            for chunk in chunks
        ],
        "diagnostics": [line for line in messages if not line.startswith(TRACE_PREFIX)],
        "pre_limiter_peak": max(event["float_peak"] for event in raw),
        "pre_limiter_over_range_samples": sum(event["over_range_samples"] for event in raw),
    }


def render_pass(args, binary, model, voices, prompts, measurements, id_to_phone=None):
    tracing = id_to_phone is not None
    log_path = args.scratch / ("trace-stderr.log" if tracing else "engine-stderr.log")
    offset = 0
    with engine_process(binary, log_path) as process:
        for voice, (locale, speed, numbers) in PANEL.items():
            ident = f"load-{voice}"
            send(process, {"type": "load", "id": ident, "locale": locale,
                           "model_path": str(model.resolve()), "voice_path": str(voices[voice].resolve())})
            require(receive(process) == {"version": 1, "type": "ready", "id": ident, "locale": locale},
                    f"Missing ready response for {voice}")
            for number in numbers:
                ident = f"{voice}-{number:02d}"
                text = prompts[locale][number - 1]
                pcm, frames = speak(process, ident, locale, text)
                audio = take_audio(pcm, frames)
                require(audio["peak_pcm16"] <= LIMIT and audio["full_scale_samples"] == 0,
                        f"Returned PCM exceeded the {LIMIT} ceiling for {ident}")
                if tracing:
                    row = measurements["takes"][ident]
                    offset, trace = read_trace(log_path, offset, id_to_phone)
                    row.update(trace)
                    row["trace_pcm_sha256"] = audio["pcm_sha256"]
                    row["trace_matches_pcm"] = row["trace_pcm_sha256"] == row["pcm_sha256"]
                else:
                    relative = Path(voice) / locale / f"{number:02d}.mp3"
                    save_mp3(args.ffmpeg, pcm, RATE, SAMPLES / relative)
                    measurements["takes"][ident] = {
                        "voice": voice, "locale": locale, "speed": speed, "prompt": number,
                        "text": text, "file": relative.as_posix(), **audio,
                        **mp3_peak(args.ffmpeg, SAMPLES / relative),
                    }
                print(f"{ident} {'trace' if tracing else 'engine'} PCM peak {audio['peak_pcm16']}", flush=True)


def render(args):
    paths = {key: file_path(args.scratch / "models", key) for key in (
        MODEL, TOKENIZER, *(f"{KOKORO}/voices/{voice}.bin" for voice in PANEL)
    )}
    vocab = read_json(paths[TOKENIZER])["model"]["vocab"]
    id_to_phone = {number: phone for phone, number in vocab.items() if number}
    voices = {voice: paths[f"{KOKORO}/voices/{voice}.bin"] for voice in PANEL}
    prompts = load_prompts("v2")
    measurements = {
        "engine_commit": COMMIT, "build_task": "moon run :build", "host": platform.node(),
        "engine_binary_sha256": file_sha256(args.engine),
        "trace_binary_sha256": file_sha256(args.trace_engine),
        "model": MODEL, "model_sha256": MANIFEST["files"][MODEL]["sha256"], "takes": {},
    }
    render_pass(args, args.engine, paths[MODEL], voices, prompts, measurements)
    write_json(MEASUREMENTS, measurements)
    render_pass(args, args.trace_engine, paths[MODEL], voices, prompts, measurements, id_to_phone)
    write_json(MEASUREMENTS, measurements)
    for path in paths.values():
        path.unlink()
    require(all(take["trace_matches_pcm"] for take in measurements["takes"].values()),
            "At least one trace replay produced different PCM. See the recorded hashes.")


def audit(args):
    measurements = read_json(MEASUREMENTS)
    with whisper_model(args.scratch) as model:
        for take in measurements["takes"].values():
            take["transcript"] = transcribe_file(model, args.ffmpeg, SAMPLES / take["file"], take["locale"])
            print(f"{take['file']}: {take['transcript']}", flush=True)
    write_json(MEASUREMENTS, measurements)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--engine", type=Path)
    parser.add_argument("--trace-engine", type=Path)
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    parser.add_argument("--audit-only", action="store_true")
    args = parser.parse_args()
    args.scratch.mkdir(parents=True, exist_ok=True)
    if args.audit_only:
        audit(args)
    else:
        if not (args.engine and args.trace_engine):
            parser.error("--engine and --trace-engine are required to render")
        render(args)


if __name__ == "__main__":
    main()
