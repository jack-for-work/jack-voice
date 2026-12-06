"""Install the model weights and voice styles pinned in models.json."""

import hashlib
import json
import os
from pathlib import Path
import tempfile
from urllib.request import urlopen


ROOT = Path(__file__).resolve().parents[1]


def matches(file, asset):
    if not file.is_file() or file.stat().st_size != asset["bytes"]:
        return False
    with file.open("rb") as data:
        return hashlib.file_digest(data, "sha256").hexdigest() == asset["sha256"]


def install_models(voices, cache):
    assets = {asset["path"]: asset for voice in voices for asset in (voice["model"], voice["voice"])}
    for name, asset in assets.items():
        file = cache / name
        if matches(file, asset):
            continue
        file.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=file.parent) as temp:
            staged = Path(temp) / file.name
            with urlopen(asset["url"], timeout=60) as response, staged.open("wb") as data:
                remaining = asset["bytes"] + 1
                while remaining and (chunk := response.read(min(1 << 20, remaining))):
                    data.write(chunk)
                    remaining -= len(chunk)
            if not matches(staged, asset):
                raise ValueError(f"{name} failed size or SHA-256 verification")
            staged.replace(file)


if __name__ == "__main__":
    manifest = json.loads((ROOT / "models.json").read_bytes())
    default_cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "jack-voice/models"
    cache = Path(os.environ.get("JACK_VOICE_MODEL_CACHE") or default_cache)
    try:
        install_models(manifest["voices"], cache)
    except (OSError, ValueError) as error:
        raise SystemExit(str(error)) from None
    print(cache.resolve())
