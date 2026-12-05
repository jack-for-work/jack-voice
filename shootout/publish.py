#!/usr/bin/env python3
"""Collect full measurements and build the offline comparison page."""

import argparse
from html import escape
import json
from pathlib import Path

from engine_round import MEASUREMENTS as ENGINE_MEASUREMENTS
from engine_round import PANEL as ENGINE_PANEL
from engine_round import SAMPLES as ENGINE_SAMPLES
from frontend import PHONEME_ENGINES
from lexicon_round import MEASUREMENTS as LEXICON_MEASUREMENTS
from lexicon_round import MODES as LEXICON_MODES
from lexicon_round import SAMPLES as LEXICON_SAMPLES
from lexicon_round import SPEEDS as LEXICON_SPEEDS
from male_voice_round import MEASUREMENTS as MALE_MEASUREMENTS
from male_voice_round import NORMAL as MALE_NORMAL
from male_voice_round import PROMPTS as MALE_PROMPTS
from male_voice_round import SAMPLES as MALE_SAMPLES
from male_voice_round import configurations as male_configurations
from nb_uttale_round import MEASUREMENTS as NB_UTTALE_MEASUREMENTS
from nb_uttale_round import MODES as NB_UTTALE_MODES
from nb_uttale_round import PANEL as NB_UTTALE_PANEL
from nb_uttale_round import SAMPLES as NB_UTTALE_SAMPLES
from prompt_sets import has_routed_take, is_mixed, load_prompts, sample_directory
from speed_round import MEASUREMENTS, SAMPLES, SPEEDS, TAKES

HERE = Path(__file__).resolve().parent
LOCALE_NAMES = {"en": "English", "nb-NO": "Norwegian Bokmål", "pt-BR": "Brazilian Portuguese"}
CSS = """
:root { color-scheme: light dark; font: 16px/1.5 system-ui, sans-serif; }
body { margin: 0 auto; max-width: 95rem; padding: 1.5rem clamp(.9rem, 4vw, 3rem) 3rem; }
h1, h2, h3 { line-height: 1.18; }
h1 { font-size: clamp(2rem, 4vw, 3rem); margin: 0 0 .4rem; }
h2 { margin: 2.25rem 0 .65rem; }
h3 { margin: 1.5rem 0 .6rem; }
nav { display: flex; flex-wrap: wrap; gap: .6rem 1.4rem; }
.scroll { overflow: auto; border: 1px solid GrayText; border-radius: .55rem; }
.scroll:focus-visible, a:focus-visible { outline: 2px solid Highlight; outline-offset: 3px; }
table { width: 100%; border-spacing: 0; }
th, td { padding: .65rem .75rem; text-align: left; vertical-align: top;
         border-bottom: 1px solid color-mix(in srgb, CanvasText 18%, Canvas); }
thead th, tbody th { background: Canvas; }
thead th { min-width: 10.6rem; vertical-align: bottom; }
tbody th { font-weight: 500; }
th:first-child { position: sticky; left: 0; z-index: 1; min-width: clamp(8.5rem, 26vw, 17rem);
                 width: 17rem; box-shadow: 1px 0 color-mix(in srgb, CanvasText 18%, Canvas); }
tr:last-child td, tbody tr:last-child th { border-bottom: 0; }
.prompt-id { display: block; color: GrayText; font-variant-numeric: tabular-nums; }
.take { display: block; margin: 0 0 .25rem; font-size: .8rem; font-weight: 650; }
audio { display: block; width: 10.5rem; height: 2.1rem; }
audio + .take { margin-top: .5rem; }
"""


def player(src, label, accessibility):
    return (f'<span class="take">{label}</span>'
            f'<audio controls preload="none" src="{escape(src)}" '
            f'aria-label="{escape(accessibility)}"></audio>')


def render_prompt_set(manifest, prompt_set, prompts, available):
    title = {"v2": "Everyday work and life admin · v2", "v1": "Software development · v1"}[prompt_set]
    sample_prefix = f"../{sample_directory(prompt_set).name}"
    anchors = {locale: f"v2-{locale}" if prompt_set == "v2" else locale for locale in LOCALE_NAMES}
    page = [f'<section id="{prompt_set}"><h2>{title}</h2>', f'<nav aria-label="{title} locales">',
            *[f'<a href="#{anchors[locale]}">{name}</a>' for locale, name in LOCALE_NAMES.items()],
            '</nav>']
    for locale, name in LOCALE_NAMES.items():
        anchor = anchors[locale]
        candidates = [(key.split(":")[0], item) for key, item in manifest["candidates"].items()
                      if item["locale"] == locale]
        page.extend([
            f'<section id="{anchor}"><h3 id="title-{anchor}">{name}</h3>',
            f'<div class="scroll" tabindex="0" role="region" aria-labelledby="title-{anchor}">',
            '<table><thead><tr><th scope="col">Prompt</th>',
            *[f'<th scope="col">{escape(item["name"])}</th>' for _, item in candidates],
            '</tr></thead><tbody>',
        ])
        for number, prompt in enumerate(prompts[locale], 1):
            page.append(f'<tr><th scope="row"><span class="prompt-id">{number:02d}</span>'
                        f'<span lang="{locale}">{escape(prompt)}</span></th>')
            for slug, item in candidates:
                base = f"{slug}/{locale}/{number:02d}"
                label = "Text baseline" if item["engine"] not in PHONEME_ENGINES else "Baseline"
                accessibility = f'{item["name"]}, {prompt_set}, prompt {number}'
                content = player(f"{sample_prefix}/{base}.mp3", label, f"{accessibility}, {label}")
                routed = f"{base}-routed.mp3"
                if routed in available:
                    content += player(f"{sample_prefix}/{routed}", "Spans routed", f"{accessibility}, routed")
                elif is_mixed(prompt_set, locale, number, prompt):
                    content += '<span class="take">Routed take unavailable</span>'
                page.append(f'<td>{content}</td>')
            page.append('</tr>')
        page.append('</tbody></table></div></section>')
    page.append('</section>')
    return page


def render_nb_uttale_section(manifest, measurements):
    clips = {(clip["candidate"], clip["mode"]): clip for clip in measurements["clips"]}
    expected = {(candidate, mode) for candidate in NB_UTTALE_PANEL for mode in NB_UTTALE_MODES}
    actual = {path.relative_to(NB_UTTALE_SAMPLES).as_posix() for path in NB_UTTALE_SAMPLES.rglob("*.mp3")}
    if set(clips) != expected or actual != {clip["file"] for clip in clips.values()}:
        raise ValueError("The Norwegian lexicon MP3s do not match the selected takes")
    page = [
        '<section id="norwegian-lexicon"><h2 id="title-norwegian-lexicon">Norwegian lexicon</h2>',
        '<div class="scroll" tabindex="0" role="region" aria-labelledby="title-norwegian-lexicon">',
        '<table><thead><tr><th scope="col">Sentence</th>',
        *[f'<th scope="col">{escape(label)}</th>' for label in NB_UTTALE_MODES.values()],
        '</tr></thead><tbody>',
    ]
    for key in NB_UTTALE_PANEL:
        candidate = manifest["candidates"][key]
        locale = candidate["locale"]
        name = candidate["name"]
        clip = clips[key, "espeak"]
        page.append(f'<tr><th scope="row"><span class="take">{escape(name)} · {LOCALE_NAMES[locale]}</span>'
                    f'<span lang="{locale}">{escape(clip["text"])}</span></th>')
        for mode, label in NB_UTTALE_MODES.items():
            clip = clips[key, mode]
            content = player(f"../{NB_UTTALE_SAMPLES.name}/{clip['file']}", f"Normal {clip['speed']}×",
                             f"{name}, {label}")
            page.append(f"<td>{content}</td>")
        page.append("</tr>")
    page.append("</tbody></table></div></section>")
    return page


def render_engine_section(measurements):
    clips = measurements["takes"]
    expected = {f"{voice}-{number:02d}" for voice, (_, _, numbers) in ENGINE_PANEL.items() for number in numbers}
    actual = {path.relative_to(ENGINE_SAMPLES).as_posix() for path in ENGINE_SAMPLES.rglob("*.mp3")}
    if set(clips) != expected or actual != {clip["file"] for clip in clips.values()}:
        raise ValueError("The engine MP3s do not match the selected takes")

    page = [
        '<section id="through-the-engine"><h2 id="title-through-the-engine">Through the engine</h2>',
        '<div class="scroll" tabindex="0" role="region" aria-labelledby="title-through-the-engine">',
        '<table><thead><tr><th scope="col">V2 prompt</th><th scope="col">Voice</th>',
        '<th scope="col">Audio</th><th scope="col">PCM16 peak</th></tr></thead><tbody>',
    ]
    for voice, (locale, speed, numbers) in ENGINE_PANEL.items():
        for number in sorted(numbers):
            clip = clips[f"{voice}-{number:02d}"]
            source = f"../{ENGINE_SAMPLES.name}/{clip['file']}"
            content = player(source, f"Normal {speed}×", f"{voice}, {locale}, prompt {number}, engine")
            page.append(f'<tr><th scope="row"><span class="prompt-id">{number:02d}</span>'
                        f'<span lang="{locale}">{escape(clip["text"])}</span></th>'
                        f'<td>{escape(voice)} · {locale}</td><td>{content}</td><td>{clip["peak_pcm16"]}</td></tr>')
    page.append("</tbody></table></div></section>")
    return page


def render_male_section(measurements):
    prompts = load_prompts("v2")
    panel = list(male_configurations())
    clips = {(row["candidate"], take["take"]): take for row in measurements["configurations"]
             for take in row["runs"][-1]["takes"]}
    actual = {path.relative_to(MALE_SAMPLES).as_posix() for path in MALE_SAMPLES.rglob("*.mp3")}
    if len(clips) != len(panel) * len(MALE_PROMPTS) or actual != {clip["file"] for clip in clips.values()}:
        raise ValueError("The male voice MP3s do not match the selected takes")

    page = ['<section id="male-voices"><h2>Male voices</h2>']
    for locale, name in LOCALE_NAMES.items():
        heading = f"male-voices-{locale}"
        voices = [(key, candidate, f'{candidate["engine"].title()} · {voice}' + (" · reference" if reference else ""))
                  for key, candidate, voice, _, reference in panel if candidate["locale"] == locale]
        page.extend([
            f'<h3 id="{heading}">{name} · Normal {MALE_NORMAL[locale]}×</h3>',
            f'<div class="scroll" tabindex="0" role="region" aria-labelledby="{heading}">',
            '<table><thead><tr><th scope="col">V2 prompt</th>',
            *[f'<th scope="col">{escape(label)}</th>' for _, _, label in voices],
            '</tr></thead><tbody>',
        ])
        for number in MALE_PROMPTS:
            prompt = prompts[locale][number - 1]
            page.append(f'<tr><th scope="row"><span class="prompt-id">{number:02d}</span>'
                        f'<span lang="{locale}">{escape(prompt)}</span></th>')
            for key, candidate, label in voices:
                routed = has_routed_take(candidate, "v2", number, prompt)
                take = f"{number:02d}-routed" if routed else f"{number:02d}"
                clip = clips[key, take]
                method = "Lexicon + span routing" if routed else "Lexicon"
                content = player(f"../{MALE_SAMPLES.name}/{clip['file']}", method,
                                 f"{label}, prompt {number}, {method}")
                page.append(f"<td>{content}</td>")
            page.append("</tr>")
        page.append("</tbody></table></div>")
    page.append("</section>")
    return page


def render_lexicon_section(manifest, measurements):
    clips = {(take["candidate"], take["mode"], take["speed"]): take for take in measurements["takes"]}
    expected = {(key, mode, speed) for key, modes in LEXICON_MODES.items()
                for mode in modes for speed in LEXICON_SPEEDS}
    if set(clips) != expected:
        raise ValueError("The lexicon measurements must include all selected takes")
    actual = {path.relative_to(LEXICON_SAMPLES).as_posix() for path in LEXICON_SAMPLES.rglob("*.mp3")}
    if actual != {clip["file"] for clip in clips.values()}:
        raise ValueError("The lexicon MP3s do not match the measurements")

    prompts = load_prompts("v2")
    page = [
        '<section id="lexicon"><h2 id="title-lexicon">Lexicon</h2>',
        '<div class="scroll" tabindex="0" role="region" aria-labelledby="title-lexicon">',
        '<table><thead><tr><th scope="col">V2 prompt 02</th>',
        *[f'<th scope="col">{speed}×</th>' for speed in LEXICON_SPEEDS],
        '</tr></thead><tbody>',
    ]
    labels = {"span-only": "Spans routed", "lexicon": "Lexicon + span routing"}
    for key, modes in LEXICON_MODES.items():
        name = manifest["candidates"][key]["name"]
        locale = key.split(":")[1]
        page.append(f'<tr><th scope="row"><span class="take">{escape(name)} · {LOCALE_NAMES[locale]}</span>'
                    f'<span lang="{locale}">{escape(prompts[locale][1])}</span></th>')
        for speed in LEXICON_SPEEDS:
            players = []
            for mode in modes:
                clip = clips[key, mode, speed]
                players.append(player(f"../{LEXICON_SAMPLES.name}/{clip['file']}", labels[mode],
                                      f"{name}, {labels[mode]}, {speed} times speed"))
            page.append(f"<td>{''.join(players)}</td>")
        page.append("</tr>")
    page.append("</tbody></table></div></section>")
    return page


def render_speed_section(manifest, measurements):
    clips = {(row["candidate"], row["speed"], take["take"]): take
             for row in measurements["configurations"] for take in row["runs"][-1]["takes"]}
    expected = {(key, speed, take) for key, takes in TAKES.items()
                for speed in SPEEDS for take in takes}
    if set(clips) != expected:
        raise ValueError("The speaking-speed measurements must include all selected takes")
    actual = {path.relative_to(SAMPLES).as_posix() for path in SAMPLES.rglob("*.mp3")}
    if actual != {clip["file"] for clip in clips.values()}:
        raise ValueError("The speaking-speed MP3s do not match the measurements")

    prompts = load_prompts("v2")
    page = ['<section id="speaking-speed"><h2>Speaking speed</h2>']
    for key, takes in TAKES.items():
        slug, locale = key.split(":")
        name = manifest["candidates"][key]["name"]
        heading = f"speed-{slug}"
        page.extend([
            f'<h3 id="{heading}">{escape(name)} · {LOCALE_NAMES[locale]}</h3>',
            f'<div class="scroll" tabindex="0" role="region" aria-labelledby="{heading}">',
            '<table><thead><tr><th scope="col">V2 prompt</th>',
            *[f'<th scope="col">{speed}×</th>' for speed in SPEEDS],
            '</tr></thead><tbody>',
        ])
        for take in takes:
            number = int(take.split("-")[0])
            label = f"{number:02d}"
            if take.endswith("-routed"):
                label += " · Routed"
                if clips[key, SPEEDS[0], take]["route_locales"] == [locale]:
                    label += f" · One {locale} span"
            prompt = prompts[locale][number - 1]
            page.append(f'<tr><th scope="row"><span class="prompt-id">{label}</span>'
                        f'<span lang="{locale}">{escape(prompt)}</span></th>')
            for speed in SPEEDS:
                clip = clips[key, speed, take]
                content = player(f"../{SAMPLES.name}/{clip['file']}", f"{clip['audio_s']:.2f} s",
                                 f"{name}, prompt {take}, {speed} times speed")
                page.append(f"<td>{content}</td>")
            page.append("</tr>")
        page.append("</tbody></table></div>")
    page.append("</section>")
    return page


def render_html(manifest, prompt_sets, speed_measurements=None, lexicon_measurements=None,
                male_measurements=None, engine_measurements=None, nb_uttale_measurements=None):
    page = [
        '<!doctype html><html lang="en"><meta charset="utf-8">',
        '<meta name="viewport" content="width=device-width, initial-scale=1">',
        f'<title>Brainstorm voice shootout</title><style>{CSS}</style>',
        '<body><main><h1>Brainstorm voice shootout</h1>',
        '<p>All clips are machine-generated. Routed takes use each span’s language '
        'while keeping the reply voice.</p>',
    ]
    if (len(prompt_sets) > 1 or speed_measurements or lexicon_measurements
            or male_measurements or engine_measurements or nb_uttale_measurements):
        page.append('<nav aria-label="Prompt sets">')
        if nb_uttale_measurements:
            page.append('<a href="#norwegian-lexicon">Norwegian lexicon</a>')
        if engine_measurements:
            page.append('<a href="#through-the-engine">Through the engine</a>')
        if male_measurements:
            page.append('<a href="#male-voices">Male voices</a>')
        if lexicon_measurements:
            page.append('<a href="#lexicon">Lexicon</a>')
        if speed_measurements:
            page.append('<a href="#speaking-speed">Speaking speed</a>')
        if len(prompt_sets) > 1:
            page.append('<a href="#v2">Everyday work and life admin</a>')
        page.append('<a href="#v1">Software development</a></nav>')
    if nb_uttale_measurements:
        page.extend(render_nb_uttale_section(manifest, nb_uttale_measurements))
    if engine_measurements:
        page.extend(render_engine_section(engine_measurements))
    if male_measurements:
        page.extend(render_male_section(male_measurements))
    if lexicon_measurements:
        page.extend(render_lexicon_section(manifest, lexicon_measurements))
    if speed_measurements:
        page.extend(render_speed_section(manifest, speed_measurements))
    for prompt_set, prompts, available in prompt_sets:
        page.extend(render_prompt_set(manifest, prompt_set, prompts, available))
    page.extend([
        "</main><script>",
        "document.addEventListener('play', event => {",
        "  if (event.target.tagName !== 'AUDIO') return;",
        "  for (const player of document.querySelectorAll('audio')) {",
        "    if (player !== event.target) player.pause();",
        "  }",
        "}, true);",
        "</script></body></html>",
    ])
    return "\n".join(page) + "\n"


def collect(manifest, prompt_set, runs):
    prompts = load_prompts(prompt_set)
    name = "measurements.json" if prompt_set == "v1" else "measurements-v2.json"
    existing = ({} if runs else
                {row["candidate"]: row for row in json.loads((HERE / name).read_text())})
    rows = []
    expected = set()
    for key, candidate in manifest["candidates"].items():
        slug, locale = key.split(":")
        if runs:
            path = runs / key.replace(":", "--") / "results.json"
            row = json.loads(path.read_text())
        else:
            row = existing[key]
        if row["candidate"] != key:
            raise ValueError(f"Wrong {prompt_set} candidate in the record for {key}")
        expected_for_voice = set()
        for number, prompt in enumerate(prompts[locale], 1):
            base = f"{slug}/{locale}/{number:02d}"
            expected_for_voice.add(f"{base}.mp3")
            if has_routed_take(candidate, prompt_set, number, prompt):
                expected_for_voice.add(f"{base}-routed.mp3")
        actual_for_voice = {item["file"] for item in row["samples"]}
        if expected_for_voice != actual_for_voice:
            raise ValueError(f"Incomplete {prompt_set} samples for {key}: {expected_for_voice - actual_for_voice}")
        rows.append(row)
        expected.update(expected_for_voice)
    samples = sample_directory(prompt_set)
    actual = {path.relative_to(samples).as_posix() for path in samples.rglob("*.mp3")}
    if actual != expected:
        raise ValueError(f"Missing {prompt_set} MP3s {expected - actual}; unexpected MP3s {actual - expected}")
    if runs:
        (HERE / name).write_text(json.dumps(rows, ensure_ascii=False, indent=2) + "\n")
    print(f"{prompt_set} has {len(rows)} measured configurations and {len(actual)} MP3 files")
    return prompt_set, prompts, actual


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", nargs="?", type=Path, help="v1 run directory")
    parser.add_argument("--v2-runs", type=Path)
    args = parser.parse_args()
    manifest = json.loads((HERE / "models.json").read_text())
    prompt_sets = []
    if args.v2_runs or (HERE / "measurements-v2.json").is_file():
        prompt_sets.append(collect(manifest, "v2", args.v2_runs))
    prompt_sets.append(collect(manifest, "v1", args.runs))
    listen = HERE / "listen"
    listen.mkdir(exist_ok=True)
    speed_measurements = json.loads(MEASUREMENTS.read_text()) if MEASUREMENTS.is_file() else None
    lexicon_measurements = (json.loads(LEXICON_MEASUREMENTS.read_text())
                            if LEXICON_MEASUREMENTS.is_file() else None)
    male_measurements = json.loads(MALE_MEASUREMENTS.read_text()) if MALE_MEASUREMENTS.is_file() else None
    engine_measurements = json.loads(ENGINE_MEASUREMENTS.read_text()) if ENGINE_MEASUREMENTS.is_file() else None
    nb_uttale_measurements = (json.loads(NB_UTTALE_MEASUREMENTS.read_text())
                              if NB_UTTALE_MEASUREMENTS.is_file() else None)
    (listen / "index.html").write_text(
        render_html(manifest, prompt_sets, speed_measurements, lexicon_measurements, male_measurements,
                    engine_measurements, nb_uttale_measurements)
    )


if __name__ == "__main__":
    main()
