#!/usr/bin/env python3
"""Run the #4973 candidates on CPU, one candidate process at a time."""

import argparse
import contextlib
import hashlib
import http.client
import importlib.util
import io
import json
import math
import os
from pathlib import Path
import platform
import re
import resource
import shutil
import socket
import subprocess
import time
from urllib.request import Request, urlopen
import wave

from frontend import ESPEAK, onnx_phones, piper_phones, route
from prompt_sets import has_routed_take, load_prompts, run_directory, sample_directory

HERE = Path(__file__).resolve().parent
MANIFEST = json.loads((HERE / "models.json").read_text())
THREADS = 4
SEED = 42
SPEED_ENGINES = {"kokoro", "canora"}


def verify(path, entry):
    if path.stat().st_size != entry["bytes"]:
        raise ValueError(f"Size mismatch: {path}")
    with path.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != entry["sha256"]:
            raise ValueError(f"SHA-256 mismatch: {path}")


def file_path(cache, key):
    entry = MANIFEST["files"][key]
    path = cache / key
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        url = entry["url"]
        if "asset_id" in entry:
            with urlopen(url, timeout=60) as response:
                row = json.load(response)["rows"][0]["row"]
            if row["id"] != entry["asset_id"]:
                raise ValueError("Unexpected reference clip")
            url = row["audio"][0]["src"]
            if f'/--/{entry["asset_revision"]}/--/' not in url:
                raise ValueError("Unexpected reference revision")
        partial = path.with_name(path.name + ".part")
        try:
            request = Request(url, headers={"User-Agent": "jack-voice-shootout/1.0"})
            with urlopen(request, timeout=120) as source, partial.open("wb") as target:
                shutil.copyfileobj(source, target, length=1024 * 1024)
            verify(partial, entry)
            partial.replace(path)
        finally:
            partial.unlink(missing_ok=True)
    else:
        verify(path, entry)
    return path


def peak_rss():
    rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    return rss if platform.system() == "Darwin" else rss * 1024


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def write_json(path, data):
    temp = path.with_suffix(".part")
    temp.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    temp.replace(path)


def run_command(command, **kwargs):
    return subprocess.run([str(arg) for arg in command], timeout=240, check=True, **kwargs)


def onnx_options(ort):
    options = ort.SessionOptions()
    options.intra_op_num_threads = THREADS
    options.inter_op_num_threads = 1
    return options


def onnx_session(ort, model):
    return ort.InferenceSession(str(model), sess_options=onnx_options(ort), providers=["CPUExecutionProvider"])


def wav_bytes(pcm, rate):
    output = io.BytesIO()
    with wave.open(output, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(rate)
        wav.writeframes(pcm)
    return output.getvalue()


def save_mp3(ffmpeg, pcm, rate, output):
    output.parent.mkdir(parents=True, exist_ok=True)
    temp = output.with_suffix(".part.mp3")
    try:
        run_command([ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-threads", "1",
                     "-i", "pipe:0", "-ac", "1", "-c:a", "libmp3lame", "-b:a", "64k",
                     "-threads", "1", temp], input=wav_bytes(pcm, rate), stdout=subprocess.DEVNULL)
        temp.replace(output)
    finally:
        temp.unlink(missing_ok=True)


def measure(renderer, text, routed):
    start = time.perf_counter()
    blocks, rate, diagnostics = renderer(text, routed)
    first = next(blocks)
    if not first:
        raise ValueError("First PCM block is empty")
    ttfa = time.perf_counter() - start
    pcm = first + b"".join(blocks)
    elapsed = time.perf_counter() - start
    duration = len(pcm) / (2 * rate)
    if preview := diagnostics.pop("normalizer_preview", None):
        diagnostics["normalized_text"] = preview()
    return pcm, rate, {
        "ttfa_s": ttfa, "audio_s": duration, "synthesis_s": elapsed, "rtf": elapsed / duration,
        **diagnostics,
    }


def module_from_file(path):
    spec = importlib.util.spec_from_file_location("canora_frontend", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def audio_digest(pcm, rate, np):
    signal = np.frombuffer(pcm, dtype="<i2").astype(np.float32) / 32768
    audible = np.flatnonzero(np.abs(signal) >= 0.003)
    peak = float(np.max(np.abs(signal)))
    return {
        "leading_silence_s": float(audible[0] / rate) if audible.size else len(signal) / rate,
        "trailing_silence_s": float((len(signal) - 1 - audible[-1]) / rate) if audible.size else len(signal) / rate,
        "peak_dbfs": float(20 * np.log10(peak)) if peak else None,
    }


def run_set(args, key, candidate, renderer, load_s, memory, run_folder, delivery):
    import numpy as np

    slug, locale = key.split(":")
    prompts = load_prompts(args.prompt_set)[locale]
    results_path = run_folder / "results.json"
    details = read_json(results_path) if args.resume and results_path.exists() else None
    reuse_pcm = None
    if details is None:
        rows = []
        for iteration in range(1, args.repeat + 1):
            pcm, rate, row = measure(renderer, prompts[0], False)
            rows.append({"iteration": iteration, **row})
            print(f"{key} prompt 01 run {iteration}: {row['ttfa_s']:.3f}s TTFA, {row['rtf']:.3f} RTF",
                  flush=True)
        reuse_pcm = (pcm, rate, rows[-1])
        details = {
            "candidate": key, "name": candidate["name"], "locale": locale, "delivery": delivery,
            "host": platform.node(), "kernel": platform.release(), "threads": THREADS,
            "download_bytes": sum(MANIFEST["files"][file]["bytes"] for file in candidate["files"]
                                  if MANIFEST["files"][file]["role"] not in {"G2P", "runtime helper"}),
            "load_s": load_s, "peak_rss_bytes": memory(),
            "host_load_average": os.getloadavg(), "benchmark": rows, "samples": [],
        }
        if args.speed != 1.0:
            details["speed"] = args.speed
        write_json(results_path, details)
    elif (details["candidate"] != key or len(details["benchmark"]) != args.repeat
          or details.get("speed", 1.0) != args.speed):
        raise ValueError("Saved measurements use a different candidate, repetition count, or speed")
    samples = {row["file"]: row for row in details["samples"]}
    for number, text in enumerate(prompts, 1):
        routed_enabled = has_routed_take(candidate, args.prompt_set, number, text)
        for routed in ([False, True] if routed_enabled else [False]):
            filename = f"{number:02d}" + ("-routed" if routed else "") + ".mp3"
            take_path = Path(slug) / locale / filename
            output = args.samples / take_path
            sample_key = take_path.as_posix()
            if sample_key in samples and output.is_file() and output.stat().st_size > 0:
                continue
            if reuse_pcm is not None and number == 1 and not routed:
                sample_pcm, sample_rate, row = reuse_pcm
            else:
                sample_pcm, sample_rate, row = measure(renderer, text, routed)
            save_mp3(args.ffmpeg, sample_pcm, sample_rate, output)
            samples[sample_key] = {
                "file": sample_key, "prompt": number, "routed": routed,
                **row, **audio_digest(sample_pcm, sample_rate, np),
            }
            if routed and args.prompt_set == "v2":
                samples[sample_key]["foreign_spans"] = [
                    {"locale": span.locale, "text": span.text}
                    for span in route(text, locale, "v2") if span.locale != locale
                ]
            details["samples"] = sorted(samples.values(), key=lambda take: (take["prompt"], take["routed"]))
            write_json(results_path, details)
    return details


def piper_renderer(candidate, paths, prompt_set):
    import numpy as np
    import onnxruntime as ort
    from piper_tts.config import PiperConfig
    from piper_tts.phonemize_espeak import EspeakPhonemizer
    from piper_tts.voice import PiperVoice

    config = PiperConfig.from_dict(read_json(paths[candidate["config"]]))
    voice = PiperVoice(session=onnx_session(ort, paths[candidate["model"]]), config=config)
    phonemizer = EspeakPhonemizer(voice.espeak_data_dir)

    def render(text, routed):
        phones = piper_phones(phonemizer, config, text, candidate["locale"], routed, prompt_set)

        def blocks():
            for phrase in phones:
                audio = voice.phoneme_ids_to_audio(voice.phonemes_to_ids(phrase))
                maximum = np.max(np.abs(audio))
                if maximum > 1e-8:
                    audio = audio / maximum
                yield to_pcm(audio)

        dropped = sorted({phoneme for phrase in phones for phoneme in phrase
                          if phoneme not in config.phoneme_id_map})
        return blocks(), config.sample_rate, {"phonemes": ["".join(phrase) for phrase in phones],
                                               "out_of_vocab": dropped}
    return render


def to_pcm(audio):
    import numpy as np

    return (np.clip(audio, -1, 1) * 32767).astype("<i2").tobytes()


def onnx_renderer(args, candidate, paths):
    import numpy as np
    import onnxruntime as ort

    engine = candidate["engine"]
    locale = candidate["locale"]
    session = onnx_session(ort, paths[candidate["model"]])
    config = read_json(paths[candidate["config"]])
    voice_path = paths[candidate["voice"]]
    kitten = engine == "kitten"
    if kitten:
        vocab = config
        with np.load(voice_path) as styles:
            style = styles[candidate["voice_name"]].astype(np.float32)
    else:
        vocab = config["model"]["vocab"] if engine == "kokoro" else config["vocab"]
        style = np.fromfile(voice_path, dtype="<f4").reshape(-1, 256)

    g2p = None
    normalize = None
    if engine == "canora":
        os.environ["ESPEAK_NG_BIN"] = str(args.espeak)
        module = module_from_file(paths[candidate["frontend"]])
        g2p = module.NorwegianG2P() if locale == "nb-NO" else module.PortugueseG2P()
        normalize = getattr(module, "normalize", None)

    def espeak(text, language, ties):
        voice = ESPEAK[language]
        if language == locale:
            voice = candidate.get("espeak_voice", voice)
        command = [args.espeak, "-q", "--ipa", "-v", voice, "-b", "1"]
        if ties:
            command.append("--tie=^")
        output = run_command(command, input=text + "\n", capture_output=True, text=True)
        return " ".join(output.stdout.split())

    def render(text, routed, *, speed=args.speed, lexicon=None, raw_audio=None):
        lexicon_hits = []

        def overrides(span):
            for part, matched in lexicon.parts(span):
                pronunciation = None
                if matched:
                    hit = lexicon.resolve(part.text, vocab)
                    lexicon_hits.append(hit)
                    pronunciation = hit["phones_sent"]
                yield part, pronunciation

        speed_tensor = np.array([speed], dtype=np.float32)
        phones = onnx_phones(espeak, g2p, text, locale, routed, kitten, args.prompt_set,
                             overrides if lexicon is not None else None)
        sent = ["".join(char for char in phrase if char in vocab) for phrase in phones]

        def blocks():
            for position, phrase in enumerate(phones):
                tokens = [vocab[char] for char in sent[position]]
                if not tokens:
                    raise ValueError(f"No usable phonemes in {phrase!r}")
                ids = [0, *tokens, 10, 0] if kitten else [0, *tokens, 0]
                style_index = len(ids) - 1 if kitten else len(phrase) - 1
                inputs = {"input_ids": np.array([ids], dtype=np.int64),
                          "style": style[min(style_index, len(style) - 1)][None, :],
                          "speed": speed_tensor}
                output = session.run(None, inputs)
                audio = output[0].reshape(-1)
                if kitten:
                    durations = output[1].reshape(-1)
                    samples_per_frame = max(1, round(len(audio) / max(int(durations.sum()), 1)))
                    lead = max(0, int(durations[0]) - 1) * samples_per_frame if position else 0
                    tail = max(0, int(durations[-1]) - 1) * samples_per_frame
                    if lead + tail + samples_per_frame < len(audio):
                        audio = audio[lead:len(audio) - tail]
                    fade = min(120, len(audio) // 8)
                    if fade:
                        audio[:fade] *= np.linspace(0, 1, fade, dtype=np.float32)
                        audio[-fade:] *= np.linspace(1, 0, fade, dtype=np.float32)
                if raw_audio is not None:
                    raw_audio.append(audio)
                yield to_pcm(audio)

        diagnostics = {"phonemes": phones, "out_of_vocab": sorted(set("".join(phones)).difference(vocab))}
        if raw_audio is not None or lexicon is not None:
            diagnostics.update(phones_sent=sent, lexicon_hits=lexicon_hits)
        if args.prompt_set == "v2" and normalize and not routed:
            diagnostics["normalizer_preview"] = lambda: normalize(text)
        return blocks(), 24000, diagnostics
    return render


def phonon_renderer(candidate, paths, prompt_set):
    import ptts

    ptts.set_num_threads(THREADS)
    model = ptts.TTS(str(paths[candidate["model"]].parent), lang="en", quant="q8", device="cpu")

    def render(text, _routed):
        def blocks():
            with model.stream(text, voice="default") as audio:
                for samples in audio:
                    if len(samples):
                        yield to_pcm(samples)

        diagnostics = {"normalizer_preview": lambda: ptts.normalize(text, lang="en")} if prompt_set == "v2" else {}
        return blocks(), model.sample_rate, diagnostics
    return render


def supertonic_renderer(candidate, paths, prompt_set):
    import numpy as np
    import onnxruntime as ort

    runtime = module_from_file(paths[candidate["frontend"]])
    folder = paths[candidate["model"]].parent
    sessions = runtime.load_onnx_all(folder, onnx_options(ort), ["CPUExecutionProvider"])
    model = runtime.TextToSpeech(runtime.load_cfgs(folder), runtime.load_text_processor(folder), *sessions)
    voice = runtime.load_voice_style([str(paths[candidate["voice"]])])
    language = {"en": "en", "pt-BR": "pt"}[candidate["locale"]]

    def render(text, _routed):
        def blocks():
            np.random.seed(SEED)
            wav, duration = model(text, language, voice, total_step=8, speed=1.05)
            yield to_pcm(wav[0, :int(model.sample_rate * duration[0].item())])

        diagnostics = {"model_language": language, "denoising_steps": 8}
        if prompt_set == "v2":
            diagnostics["normalizer_preview"] = lambda: model.text_processor._preprocess_text(text, language)
        return blocks(), model.sample_rate, diagnostics
    return render


def connection(port, method, path, payload=None):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=240)
    try:
        conn.request(method, path, json.dumps(payload) if payload is not None else None,
                     {"Content-Type": "application/json"} if payload is not None else {})
        return conn, conn.getresponse()
    except BaseException:
        conn.close()
        raise


@contextlib.contextmanager
def audio_server(args, model, voice, voice_option, run_folder):
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    config = {
        "host": "127.0.0.1", "port": port, "backend": "cpu", "threads": THREADS,
        "lazy_load": False,
        "models": [{"id": "zonos-ptq", "family": "zonos3", "path": str(model),
                    "task": "tts", "mode": "streaming",
                    "default_request_options": {voice_option: str(voice), "text_normalization": False}}],
    }
    config_path = run_folder / "audio-config.json"
    write_json(config_path, config)
    command = [args.audio_bin / "audiocpp_server", "--config", config_path, "--no-ui",
               "--model-spec-override", args.audio_bin / "model_specs", "--log"]
    with (run_folder / "server.log").open("wb") as log:
        start = time.perf_counter()
        with subprocess.Popen(command, stdout=log, stderr=log) as process:
            try:
                while time.perf_counter() - start < 180:
                    if process.poll() is not None:
                        raise RuntimeError(f"audio.cpp exited early. See {log.name}")
                    try:
                        conn, response = connection(port, "GET", "/health")
                        conn.close()
                        if response.status == 200:
                            break
                    except OSError:
                        pass
                    time.sleep(0.05)
                else:
                    raise TimeoutError(f"audio.cpp readiness timeout. See {log.name}")

                def memory():
                    status = Path(f"/proc/{process.pid}/status").read_text()
                    return int(re.search(r"^VmHWM:\s+(\d+) kB", status, re.MULTILINE)[1]) * 1024

                yield port, time.perf_counter() - start, memory
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait()


def zonos_renderer(args, port, locale):
    def render(text, routed):
        normalized = text
        if locale != "en":
            grammar = {"nb-NO": "nb", "pt-BR": "pt"}[locale]
            normalized = run_command([args.textnorm, grammar, text],
                                     capture_output=True, text=True).stdout.strip()

        def blocks():
            conn, response = connection(port, "POST", "/v1/audio/speech",
                                        {"input": normalized, "model": "zonos-ptq", "seed": SEED,
                                         "response_format": "pcm", "stream_format": "audio"})
            try:
                if response.status != 200:
                    raise RuntimeError(f"audio.cpp HTTP {response.status}: {response.read()!r}")
                first = response.read(2)
                if not first:
                    raise ValueError("audio.cpp produced no PCM")
                yield first
                while block := response.read(8192):
                    yield block
            finally:
                conn.close()

        return blocks(), 44100, {"normalized_text": normalized}
    return render


def run(args):
    candidate = MANIFEST["candidates"][args.candidate]
    cache = args.scratch / "models"
    paths = {key: file_path(cache, key) for key in candidate["files"]}
    run_folder = run_directory(args.scratch, args.prompt_set) / args.candidate.replace(":", "--")
    if args.speed != 1.0:
        run_folder = run_folder.with_name(f"{run_folder.name}-s{args.speed}")
    run_folder.mkdir(parents=True, exist_ok=True)
    engine = candidate["engine"]
    if engine == "zonos":
        model = paths[candidate["model"]]
        voice = paths[candidate["voice"]]
        voice_option = "reference_codes_file"
        if voice.suffix == ".mp3":
            ref_wav = run_folder / "reference.wav"
            run_command([args.ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-threads", "1",
                         "-i", voice, "-ac", "1", "-ar", "44100", ref_wav])
            with (run_folder / "reference.log").open("wb") as log:
                run_command([args.audio_bin / "audiocpp_cli", "--task", "clon", "--family", "zonos3",
                             "--model", model, "--backend", "cpu", "--threads", THREADS,
                             "--model-spec-override", args.audio_bin / "model_specs",
                             "--voice-ref", ref_wav, "--request-option", "encode_reference_only=true",
                             "--out-dir", run_folder], stdout=log, stderr=log)
            voice = run_folder / "zonos3_speaker_embedding.npy"
            voice_option = "speaker_embedding_file"
            with voice.open("rb") as embedding:
                print(f"Bokmål embedding SHA-256: {hashlib.file_digest(embedding, 'sha256').hexdigest()}",
                      flush=True)
        with audio_server(args, model, voice, voice_option, run_folder) as (port, load, memory):
            renderer = zonos_renderer(args, port, candidate["locale"])
            run_set(args, args.candidate, candidate, renderer, load, memory, run_folder, "streamed PCM")
        if voice_option == "speaker_embedding_file":
            voice.unlink()
            ref_wav.unlink()
    else:
        start = time.perf_counter()
        delivery = "complete sentence PCM"
        if engine == "piper":
            renderer = piper_renderer(candidate, paths, args.prompt_set)
        elif engine == "phonon":
            renderer = phonon_renderer(candidate, paths, args.prompt_set)
            delivery = "streamed PCM"
        elif engine == "supertonic":
            renderer = supertonic_renderer(candidate, paths, args.prompt_set)
            delivery = "complete request PCM"
        else:
            renderer = onnx_renderer(args, candidate, paths)
        load = time.perf_counter() - start
        run_set(args, args.candidate, candidate, renderer, load, peak_rss, run_folder, delivery)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", choices=MANIFEST["candidates"])
    parser.add_argument("--scratch", type=lambda path: Path(path).resolve(), required=True)
    parser.add_argument("--prompt-set", choices=("v1", "v2"), default="v1")
    parser.add_argument("--samples", type=Path)
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    parser.add_argument("--espeak", type=Path, default=Path("espeak-ng"))
    parser.add_argument("--audio-bin", type=Path)
    parser.add_argument("--textnorm", type=Path)
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--speed", type=float, default=1.0,
                        help="Speaking-speed multiplier for Kokoro and Canora")
    parser.add_argument("--resume", action="store_true", help="Reuse recorded takes and timings")
    args = parser.parse_args()
    if args.repeat < 1:
        parser.error("--repeat must be positive")
    if args.candidate.startswith("zonos-ptq:") and not (args.audio_bin and args.textnorm):
        parser.error("ZONOS requires --audio-bin and --textnorm")
    if not math.isfinite(args.speed) or args.speed <= 0:
        parser.error("--speed must be finite and positive")
    if args.speed != 1.0 and MANIFEST["candidates"][args.candidate]["engine"] not in SPEED_ENGINES:
        parser.error("--speed is only supported by Kokoro and Canora")
    if args.samples is None:
        args.samples = sample_directory(args.prompt_set)
        if args.speed != 1.0:
            args.samples = args.samples.with_name(f"{args.samples.name}-s{args.speed}")
    run(args)


if __name__ == "__main__":
    main()
