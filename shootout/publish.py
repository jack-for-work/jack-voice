#!/usr/bin/env python3
"""Collect full measurements and build the offline comparison page."""

import argparse
from html import escape
import json
from pathlib import Path

from frontend import MIXED, PHONEME_ENGINES

HERE = Path(__file__).resolve().parent
LOCALE_NAMES = {"en": "English", "nb-NO": "Norwegian Bokmål", "pt-BR": "Brazilian Portuguese"}
CSS = """
:root { color-scheme: light dark; font: 16px/1.5 system-ui, sans-serif; }
body { margin: 0 auto; max-width: 95rem; padding: 1.5rem clamp(.9rem, 4vw, 3rem) 3rem; }
h1, h2 { line-height: 1.18; }
h1 { font-size: clamp(2rem, 4vw, 3rem); margin: 0 0 .4rem; }
h2 { margin: 2.25rem 0 .65rem; }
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


def player(file, label, accessibility):
    return (f'<span class="take">{label}</span>'
            f'<audio controls preload="none" src="../samples/{escape(file)}" '
            f'aria-label="{escape(accessibility)}"></audio>')


def render_html(manifest, prompts, available):
    page = [
        '<!doctype html><html lang="en"><meta charset="utf-8">',
        '<meta name="viewport" content="width=device-width, initial-scale=1">',
        f'<title>Brainstorm voice shootout</title><style>{CSS}</style>',
        '<body><main><h1>Brainstorm voice shootout</h1>',
        '<p>All clips are machine-generated. Routed takes use English pronunciation '
        'for detected spans and keep the reply voice.</p>',
        '<nav aria-label="Locales">',
        *[f'<a href="#{locale}">{name}</a>' for locale, name in LOCALE_NAMES.items()],
        '</nav>',
    ]
    for locale, name in LOCALE_NAMES.items():
        candidates = [(key.split(":")[0], item) for key, item in manifest["candidates"].items()
                      if item["locale"] == locale]
        page.extend([
            f'<section id="{locale}"><h2 id="title-{locale}">{name}</h2>',
            f'<div class="scroll" tabindex="0" role="region" aria-labelledby="title-{locale}">',
            '<table><thead><tr><th scope="col">Prompt</th>',
            *[f'<th scope="col">{escape(item["name"])}</th>' for _, item in candidates],
            '</tr></thead><tbody>',
        ])
        for number, prompt in enumerate(prompts[locale], 1):
            page.append(f'<tr><th scope="row"><span class="prompt-id">{number:02d}</span>'
                        f'<span lang="{locale}">{escape(prompt)}</span></th>')
            for slug, item in candidates:
                base = f"{slug}/{locale}/{number:02d}"
                baseline_name = "Text baseline" if item["engine"] not in PHONEME_ENGINES else "Baseline"
                content = player(f"{base}.mp3", baseline_name, f'{item["name"]}, prompt {number}, {baseline_name}')
                routed = f"{base}-routed.mp3"
                if routed in available:
                    content += player(routed, "English spans routed", f'{item["name"]}, prompt {number}, routed')
                elif locale != "en" and number in MIXED:
                    content += '<span class="take">Routed take unavailable</span>'
                page.append(f'<td>{content}</td>')
            page.append('</tr>')
        page.append('</tbody></table></div></section>')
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path)
    args = parser.parse_args()
    manifest = json.loads((HERE / "models.json").read_text())
    prompts = json.loads((HERE / "prompts.json").read_text())
    rows = []
    expected = set()
    for key, candidate in manifest["candidates"].items():
        slug, locale = key.split(":")
        path = args.runs / key.replace(":", "--") / "results.json"
        row = json.loads(path.read_text())
        if row["candidate"] != key:
            raise ValueError(f"Wrong candidate in {path}")
        expected_for_voice = {f"{slug}/{locale}/{number:02d}.mp3"
                              for number in range(1, len(prompts[locale]) + 1)}
        if locale != "en" and candidate["engine"] in PHONEME_ENGINES:
            expected_for_voice.update(f"{slug}/{locale}/{number:02d}-routed.mp3" for number in MIXED)
        actual_for_voice = {item["file"] for item in row["samples"]}
        if expected_for_voice != actual_for_voice:
            raise ValueError(f"Incomplete samples for {key}: {expected_for_voice - actual_for_voice}")
        rows.append(row)
        expected.update(expected_for_voice)
    samples = HERE / "samples"
    actual = {path.relative_to(samples).as_posix() for path in samples.rglob("*.mp3")}
    if actual != expected:
        raise ValueError(f"Missing MP3s {expected - actual}; unexpected MP3s {actual - expected}")
    (HERE / "measurements.json").write_text(json.dumps(rows, ensure_ascii=False, indent=2) + "\n")
    listen = HERE / "listen"
    listen.mkdir(exist_ok=True)
    (listen / "index.html").write_text(render_html(manifest, prompts, actual))
    print(f"{len(rows)} measured configurations and {len(actual)} MP3 files")


if __name__ == "__main__":
    main()
