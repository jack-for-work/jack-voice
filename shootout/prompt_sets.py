"""Select prompts and output paths without modifying earlier results."""

import json
from pathlib import Path

from frontend import MIXED, PHONEME_ENGINES, route

HERE = Path(__file__).resolve().parent


def load_prompts(prompt_set):
    name = "prompts.json" if prompt_set == "v1" else "prompts-v2.json"
    return json.loads((HERE / name).read_text())


def sample_directory(prompt_set):
    return HERE / ("samples" if prompt_set == "v1" else "samples-v2")


def run_directory(scratch, prompt_set):
    return scratch / ("runs" if prompt_set == "v1" else "runs-v2")


def is_mixed(prompt_set, locale, number, text):
    if prompt_set == "v1":
        return locale != "en" and number in MIXED
    return any(span.locale != locale for span in route(text, locale, prompt_set))


def has_routed_take(candidate, prompt_set, number, text):
    return candidate["engine"] in PHONEME_ENGINES and is_mixed(
        prompt_set, candidate["locale"], number, text
    )
