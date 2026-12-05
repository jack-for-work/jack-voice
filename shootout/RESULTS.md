# Brainstorm TTS candidate shootout

5 December 2026 · cc-jack, Debian 13.7 Linux x86-64 (7.0.14-28-pve) · Intel Core i5-10500T
(6 cores, 12 logical CPUs) · CPU only, four inference threads. Phase 1 compares
voices and front ends. Native-listener acceptance and the Intel Mac run are
pending. [Phase 1 issue](https://github.com/jack-for-work/apps/issues/4973)
· [Offline listening page](listen/index.html)
· [Reproduction and timing definitions](README.md)
· [Raw measurements](measurements.json)

## Norwegian lexicon

NB Uttale v1.0 supplies East, Southwest, West, Central (Trøndelag) and
North Norwegian, each with written and spoken styles. This round uses
Standard East Norwegian written style, `e_written_pronunciation_lexicon.csv`.
The eight CSV fields are `wordform`, `pos`, `feats`, `wordform_id`,
`update_info`, `nofabet_transcription`, `ipa_transcription` and
`sampa_transcription`. Språkbanken describes roughly 785,000 words. The
selected file contains 819,856 pronunciation and grammatical rows,
682,322 distinct spellings and 678,962 distinct case-folded spellings.
[Språkbanken catalogue](https://www.nb.no/sprakbanken/ressurskatalog/en/oai-nb-no-sbr-79/)
· [NB Uttale documentation](https://www.nb.no/sbfil/uttaleleksikon/NB_Uttale_v_1_0_documentation.pdf)

| Asset | Stored bytes | Uncompressed bytes |
| --- | ---: | ---: |
| NB Uttale lexica ZIP, ten CSVs | 165,273,254 | 953,139,696 |
| East Norwegian written CSV within that ZIP | 16,611,838 | 95,349,682 |
| NB Uttale supplement ZIP | 34,601,619 | 231,412,593 |

Neither ZIP contains a licence file. The catalogue designates the lexicon
as “CC Zero (public domain)”. Both ZIP URLs and SHA-256 hashes are pinned.
[Catalogue licence](https://www.nb.no/sprakbanken/ressurskatalog/en/oai-nb-no-sbr-79/)
· [Download pins](nb-uttale-pins.json)

### Coverage and auditions

NB Uttale covered **47 of 66** test spellings. There were 32 exact matches,
15 capitalization fallbacks and 19 misses. Among the covered spellings,
34 had a material pronunciation difference, ten had smaller or ambiguous
differences, and three were close. These are comparisons against dictionary
entries. A lowercase noun hit such as `vy` may be a different sense
from the brand. Hand overrides recover Altinn and BankID for a combined
49 of 66. The test also caught missing forms such as Brukskontoen, Fremtind,
Helsenorge and trafikkforsikringsavgift. [All 66 IPA comparisons](nb-uttale-coverage.md)

The A/B holds the text, voice and target span boundaries fixed. It compares
Norwegian eSpeak and NB Uttale on Gjensidige, Skatteetaten, Elkjøp,
Brukskonto, Tromsø, kommune, Lånekassen, OBOS and forsikringsselskap,
inside one invented sentence per reply locale. The surrounding text follows
the same reply-locale front end in each pair. The FP32 voices are af_heart
at 1.3×, Ingrid at 1.4× and Beatriz at 1.35×. Beatriz's NB Uttale take
had nine float samples above full scale before PCM conversion. The other
five takes stayed below full scale. The brand-name readings still need
native listening.
[Listen to the six clips](listen/index.html#norwegian-lexicon)
· [Graph phonemes and signal checks](measurements-nb-uttale.json)

### NoFAbet conversion

The converter uses the documented symbol table and checks its alignment
against the archive IPA on every East Norwegian written-style row. It
retains vowel length and the archive's stress placement. Tonemes 1 and 2
both become primary stress `ˈ`, secondary stress 3 becomes `ˌ`, and 0
stays unstressed. Syllable dots and diphthong ties are dropped, the
archive's word break becomes a space, and `G` and `II` use eSpeak-style
`ɡ` and `iː`. The supplied IPA phoneme values and the mapping code remain
available for comparison. [Documented symbols](https://www.nb.no/sbfil/uttaleleksikon/NB_Uttale_v_1_0_documentation.pdf)
· [Converter](nb_uttale.py)

All three pinned graph vocabularies needed the same folds over the whole
converted file. They were `ʉ → u`, `ʏ → y`, `ɭ → l`, `l̩ → əl`,
`n̩ → ən`, `ɭ̩ → əl` and `ɳ̩ → əɳ`. The sorted map preserves the
unfolded phones so the graph-specific substitutions can be made at lookup
time. [Vocabulary checks](measurements-nb-uttale.json)

### G2P and shipping format

G2P_no v2.0 is **CC0-1.0**. The actual Språkbanken download's
`G2P-no/LICENSE` starts with “Creative Commons Legal Code” and
“CC0 1.0 Universal”. The download is a 3,772,119,040-byte tar with ten
OpenFst models. Its East Norwegian written model is a 120,243,589-byte
`vector` FST with `standard` arcs. HTTP byte ranges were enough to inspect
the archive index, licence and selected model header.
[G2P catalogue](https://www.nb.no/sprakbanken/ressurskatalog/oai-nb-no-sbr-93/)
· [G2P documentation](https://www.nb.no/sbfil/verktoy/g2p_no/G2P_no-en-2_0.pdf)

The documented runtime is the C++ `phonetisaurus-apply` decoder with
OpenFst 1.7.2. Phonetisaurus supports a build without Python bindings and
documents static OpenFst archives. Its BSD-3-Clause licence and OpenFst's
Apache-2.0 licence are compatible with GPL-3.0. For Linux, a small C ABI
around the decoder could link the C++ and OpenFst static archives into
Rust while keeping the FST as a separate data file. Static linking and
decoder performance remain to be tested. [Phonetisaurus build](https://github.com/AdolfVonKleist/Phonetisaurus/blob/master/README.md)
· [Phonetisaurus licence](https://github.com/AdolfVonKleist/Phonetisaurus/blob/master/LICENSE)
· [OpenFst licence](https://github.com/google-research/openfst/blob/main/LICENSE)
· [GPL-3.0 compatibility](https://www.gnu.org/licenses/quick-guide-gplv3.html)

Ship a gzip-compressed, UTF-8 sorted map with the Norwegian data. The
prototype preserves case and alternate pronunciations in 22,691,713 bytes,
or **4,545,268 bytes compressed**. A 32-bit offset per spelling plus a
sentinel adds 2,729,292 bytes after installation, for a 25,421,005-byte
memory-mapped index and payload. Build the offsets at install time. Sort
by folded key, then by original spelling. A binary search locates the
folded group, where the original spelling gets priority. This keeps
capitalization-sensitive entries in one map. Keep hand overrides first for
uncovered names and curated readings. G2P is the proposed miss handler
ahead of eSpeak. The spike currently uses eSpeak on misses.
[Measured map sizes](measurements-nb-uttale.json)

## Through the engine

The five MP3s use the unchanged release binary built on cc-jack with
`moon run :build` at PR #1 head `3ad2e9eb260d8310eecce144c8e222069ba78250`.
Each stdio request used Normal speed and the pinned Kokoro FP32 graph.
The diagnostic replay adds stderr logging to the same source so the
normalizer text, phoneme chunks, graph tokens and pre-limiter peaks can
be compared with the release build's PCM. The recorded output peaks use
the signed 16-bit PCM returned by the engine before MP3 encoding.
[PR #1](https://github.com/jack-for-work/jack-voice/pull/1)
· [Listening table](listen/index.html#through-the-engine)
· [Normalized text, phonemes and peaks](measurements-engine.json)

On Portuguese prompt 08, the engine expands `R$ 2.450` to
`dois mil quatrocentos e cinquenta reais`. The graph input contains
`xeˈIs` for `reais`, with no `dólar` in the text or phones. On prompt 05,
it expands `6h40` to `seis e quarenta`. On prompt 02 it sends the
lexicon's `jɛnsiːdiə` for Gjensidige and expands `11.500` to
`onze mil e quinhentos`. All five diagnostic replays matched the
unchanged release binary's output byte for byte.

| Voice | Locale · Normal | Prompt | Peak PCM16 | Fraction of full scale |
| --- | --- | ---: | ---: | ---: |
| `pm_alex` | pt-BR · 1.35× | 02 | 15,947 | 0.4867 |
| `pm_alex` | pt-BR · 1.35× | 05 | 15,412 | 0.4704 |
| `pm_alex` | pt-BR · 1.35× | 08 | 20,412 | 0.6229 |
| `am_puck` | en · 1.3× | 02 | 31,557 | 0.9631 |
| `am_puck` | en · 1.3× | 05 | 30,763 | 0.9388 |

All five waveforms stayed below full scale before limiting, in the
returned PCM and after decoding the MP3s. `am_puck` prompt 02 had clipped
in the earlier harness round. The engine's returned peak on that prompt
was 31,557 out of 32,767. Whisper recovered `R$ 2.450` on prompt 08 and
`6:40` on prompt 05. It garbled Gjensidige and the amount on Portuguese
prompt 02. [Recognition transcripts](measurements-engine.json)

## Male voices

Ten voices ran their FP32 graphs on cc-jack with four inference threads
at their D1508 Normal speeds. All takes used the Norwegian lexicon. The
v2 router selected English 02 and 05, Bokmål 02 and 08, and Portuguese 02.
English used eSpeak `en-us`, with `en-gb` for `bm_george`. The table uses
the median across three passes of the within-pass median over prompts
02, 05 and 08. TTFA is the time to first complete-sentence PCM.
[D1508](https://github.com/jack-for-work/apps/issues/693#issuecomment-7445472380)
· [Listening table](listen/index.html#male-voices)
· [Measurements and transcripts](measurements-male-voices.json)

All ten voice files are Apache-2.0 and pinned by revision and SHA-256.
The six Kokoro voice files come from the same ONNX Community revision
as `af_heart`. The publisher grades estimate the training data quality
and quantity. The catalog gives `pm_alex` no grade. Canora uses its own
voice catalog. [Voice file pins](models.json)
· [Kokoro voice licence](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/README.md)
· [Canora Norwegian licence](https://huggingface.co/empiriolabsai/canora-norwegian/blob/1beb26bfd5ed3669614e02c874ac1d5209225490/LICENSE)
· [Canora Portuguese licence](https://huggingface.co/empiriolabsai/canora-portuguese/blob/31b9c7c904c196c84c530df7d3211e64dc8cd4b4/LICENSE)
· [Pinned Kokoro publisher grades](https://huggingface.co/hexgrad/Kokoro-82M/blob/f3ff3571791e39611d31c381e3a41a3af07b4987/VOICES.md)

| Locale · Normal | FP32 voice | Kokoro grade | Voice KiB | TTFA s | RTF | Clipped takes |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| en · 1.3× | Kokoro `am_michael` | C+ | 510 | 2.32 | 0.64 | 0/9 |
| en · 1.3× | Kokoro `am_fenrir` | C+ | 510 | 3.80 | 1.19 | 3/9 |
| en · 1.3× | Kokoro `am_puck` | C+ | 510 | 1.99 | 0.68 | 3/9 |
| en · 1.3× | Kokoro `bm_george` | C | 510 | 2.20 | 0.62 | 0/9 |
| en · 1.3× | Kokoro `af_heart` (ref.) | A | 510 | 1.72 | 0.52 | 0/9 |
| nb-NO · 1.4× | Canora `lars` | — | 510 | 1.42 | 0.59 | 0/9 |
| nb-NO · 1.4× | Canora `ingrid` (ref.) | — | 510 | 1.67 | 0.65 | 0/9 |
| pt-BR · 1.35× | Canora `rafael` | — | 510 | 1.84 | 0.47 | 0/9 |
| pt-BR · 1.35× | Canora `beatriz` (ref.) | — | 510 | 2.46 | 0.59 | 0/9 |
| pt-BR · 1.35× | Kokoro `pm_alex` | — | 510 | 1.91 | 0.62 | 0/9 |

Clipping counts refer to the nine timed takes per voice. `am_fenrir` had
two out-of-range float samples on prompt 05 in each pass. `am_puck` had
nine on prompt 02 in each pass. The other voices stayed below full scale,
including Beatriz at 1.35×. Every MP3 retained a quiet tail. The one-minute
load average at the per-voice snapshots ranged from 10.6 to 29.8.
`am_fenrir` was the only voice with median RTF above 1.0 in this run.

The `pm_alex` phonemes spell out the `h` in `6h40` as `agá` and read
`R$` as `real dólar`. Canora's Portuguese front end expands both
expressions for the reply locale. Whisper recovered 6:40 and R$ 2,450
from Rafael and garbled the 11,500 amount in prompt 02. In Bokmål, it
recovered `quick update` and `one-pager` from Lars and garbled Elkjøp
and 15 March. In English, all five transcripts garbled Gjensidige.
`am_michael` kept the intended wording on prompts 05 and 08.
[Whisper transcripts and phonemes](measurements-male-voices.json)

## Pronunciation lexicon

The Norwegian lexicon goes before the phonemizer at complete word
boundaries in all three reply locales. The demo uses v2 prompt 02 at
1.35× and 1.4×. The English span-only control sends `jˈɛnsiːdˌiːɡa` for
Gjensidige. With the lexicon, English and Brazilian Portuguese send
`jɛnsiːdiə`. English also sends `kruːnər` for kroner. Ingrid 02 contains
`quick update` and has zero lexicon matches. The three vocabularies all
need `ʉ` → `u` for Brukskonto. They cover every symbol in the other six
entries, including `ç` for Elkjøp. No fallback was needed for the terms
in the rendered prompts. Whisper still garbled Gjensidige in English
and Portuguese at both speeds. [Lexicon listening table](listen/index.html#lexicon)
· [Lexicon measurements](measurements-lexicon.json)

## Speaking speed

Canora Ingrid, Kokoro af_heart and Canora Beatriz ran their FP32 graphs
on cc-jack with four inference threads. Each graph received the speed
multiplier directly. The harness ran three passes over each voice’s
three selected v2 takes at each speed. It took medians within each pass
and across the three passes. TTFA measures time to the first complete
sentence of PCM. RTF divides synthesis time by generated audio duration.
The third pass supplies the published clips. [Listening page](listen/index.html#speaking-speed)
· [Per-take measurements and transcripts](measurements-speed.json)

Each cell shows median TTFA in seconds / median RTF. The 1.35× and 1.4×
columns come from a separate run on the same shared host. The one-minute
load average reached 26 during that run.

| FP32 configuration | 1.0× | 1.15× | 1.3× | 1.35× | 1.4× | 1.45× |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Canora Ingrid · nb-NO | 1.64 / 0.41 | 1.12 / 0.33 | 1.18 / 0.46 | 1.89 / 0.65 | 1.76 / 0.75 | 0.98 / 0.45 |
| Kokoro af_heart · en | 2.04 / 0.45 | 1.90 / 0.46 | 1.74 / 0.46 | 1.99 / 0.63 | 2.14 / 0.67 | 1.42 / 0.48 |
| Canora Beatriz · pt-BR | 2.62 / 0.41 | 2.44 / 0.43 | 2.05 / 0.42 | 2.00 / 0.50 | 2.28 / 0.58 | 1.62 / 0.42 |

All nine takes shortened at each step. At 1.3×, median duration fell from
4.33 s to 3.30 s for Ingrid, 4.53 s to 3.73 s for af_heart and 5.78 s to
4.90 s for Beatriz.

Beatriz 08 uses the routed front end. The currency prompt consists of one
Portuguese span, so the `-routed` filename marks the path used.

At 1.4×, Beatriz 08 clipped in each run. The float waveform exceeded
full scale on 11, 7 and 2 samples across the three passes. At 1.35× it
stayed below full scale in all three runs, with a maximum amplitude of
0.969. All other new takes stayed below full scale. Whisper recovered
`R$ 2.450` at both speeds and garbled `com seguro incluso` at 1.4×.
[Beatriz 08 at 1.35×](samples-speed/canora-fp32-beatriz/pt-BR/08-routed-s1.35.mp3)
· [Beatriz 08 at 1.4×](samples-speed/canora-fp32-beatriz/pt-BR/08-routed-s1.4.mp3)

The waveform check found at least 118 ms of quiet tail in every clip.
Beatriz 08 at 1.45× reached the PCM ceiling. Three follow-up renders at
that speed each produced six to nine out-of-range samples before PCM
conversion. The same check found none at the lower speeds. In the
Whisper spot check, Beatriz's 1.45× transcripts changed both tested amounts
and garbled the end of the airport prompt. The amounts were recovered
through 1.3×. At 1.45× Whisper dropped `to` in af_heart's `just to Ingrid`
and rendered `savings account` as `Sains account`. The Norwegian names
were hard to recognize even at 1.0×. [Beatriz 08 at 1.45×](samples-speed/canora-fp32-beatriz/pt-BR/08-routed-s1.45.mp3)

Whisper recovered `quick update` from Ingrid at all speeds and garbled
`one-pager` throughout. At 1.4× and 1.45× it rendered the ending
`før møtet` as `for å møte`. Ingrid's median clip was 2.98 s at 1.35×
and 2.90 s at 1.4×, compared with 4.33 s at 1.0×.
The waveform and recognition checks flag passages for listening. Native
evaluation of fluency and swallowed syllables is pending.
[Ingrid listening table](listen/index.html#speed-canora-fp32-ingrid)

## V2 everyday work and life admin

V2 uses 30 invented prompts supplied for this follow-up. It uses no private
chat data. The same 31 configurations ran on cc-jack with four inference
threads. The page has 310 baseline takes and 144 routed takes. V1 stays below
v2 on the listening page and retains its original prompts, recordings, and
measurements. [V2 prompts](prompts-v2.json) · [Listening page](listen/index.html#v2)
· [V2 measurements](measurements-v2.json)

The fixture wordlist routes names, initialisms and selected phrases in all
six directions between the three test locales. It keeps numbers in the reply
locale. In Bokmål, the ending in `teamet` and the `plan` in `backup-plan`
remain Bokmål. The foreign route for `BankID` spells out the Norwegian
letters. Routed takes keep the candidate voice and assign phonemes by span
within each sentence. ZONOS, Phonon and Supertonic take text. Their mixed
prompts have text baselines. [V2 routing and reproduction](README.md#everyday-work-and-life-admin-rerun)

### Numbers, currency, time and dates

The expected readings preserve the numeric value, the currency, and the
time or date. Examples include eleven thousand five hundred kroner, an
ordinal for `15. mars`, a clock time for `06.40` and `6h40`, and two
thousand four hundred and fifty reais for `R$ 2.450`. The audit uses the
available normalized text or phonemes and a recognition spot check of
representative voices. Recognition can rewrite spoken digits or miss names
and code switches. [V2 spot-check transcripts](transcripts-v2.json)

| Engine | English | Bokmål | Brazilian Portuguese |
| --- | --- | --- | --- |
| ZONOS3-Mini PTQ | The pinned Savannah path sends the text as written, including `11,500`, `6:40`, `2,000`, `1,700` and Thursday. The model supplies the spoken readings. | The Zyphra normalizer expanded `11 500 kroner` to `elleve tusen fem hundre kroner`, `15. mars` to `femtende mars` and `06.40` to `seks førti`. All three match the intended reading. | The normalizer expanded `11.500`, `2 mil` and `320 mil` to the intended amounts. It rendered `6h40` as `seis horas e quarenta` and `R$ 2.450` as `dois mil quatrocentos e cinquenta reais`. |
| Piper | The bundled eSpeak path produced the intended English amounts and `six forty`, and kept Thursday. The routed takes applied Bokmål pronunciation to `kroner` after the English numeral. | Correct amount and ordinal date. The eSpeak reading of `06.40` included a spoken `punktum`, including in the take routed for Rio and Localiza. | The numeral values were correct in the front end. It read `6h40` as `seis agá quarenta`. It put singular `real` before the value for `R$ 2.450`. |
| Canora | — | The vendor front end gave the intended amount, `femtende mars` and `seks førti`. | It gave the intended values, `seis e quarenta` and `dois mil quatrocentos e cinquenta reais`. |
| Kokoro | System eSpeak expanded the English amounts and `6:40` to the intended readings. | — | It supplied the intended quantities. The clock input contained the letter `agá` in place of the time separator. The currency input contained both `real` and `dólar` before the value. |
| KittenTTS 2 | The English amount and clock expansions also came from system eSpeak. | — | Its phone inputs showed the same `agá` and `real dólar` errors as Kokoro. |
| Phonon 31m | The normalizer partially expanded digit groups, for example `11 thousand 500` and `1 thousand 700`. It left `2000`, `6:40` and Thursday for the model text path. | — | — |
| Supertonic 3 | The front end kept numbers, clock punctuation and weekday words in locale-tagged text. The model supplies the spoken readings. | — | It kept the grouped digits, `6h40` and `R$` in the text sent to the model. |

The Bokmål front end supplies `ʉ` in `Brukskonto`. The routed Piper
configurations accepted it. Kokoro FP32 English, Canora FP32 Portuguese and
Kitten Portuguese lacked that symbol in the tested vocabularies and
dropped it. Span detection alone therefore leaves a pronunciation gap for
this name. [Piper English 07 routed](samples-v2/piper-kathleen/en/07-routed.mp3)
· [Canora Portuguese 04 routed](samples-v2/canora-fp32-beatriz/pt-BR/04-routed.mp3)

In the 150-take recognition spot check, English ZONOS and Phonon retained
the quantities and `6:40`. The recognizer often garbled `kroner` and
the Norwegian names in both plain and routed English. For example, it
heard `Tromso` in the English Piper baseline and `Tonsu` in the routed
take, while the amount stayed at 1,700 in both. In Bokmål it recovered
11,500 and 15 March from Canora FP32 and ZONOS. Its numeric formatting
concealed the extra `punktum` in Piper's time reading.

In pt-BR it recovered `R$ 2.450` with Canora FP32 and ZONOS. Piper Jeff
and Kitten Nano returned garbled amount or currency words in the
transcripts. Supertonic's Portuguese 07 transcript returned 30,000 where
the prompt says 320,000, and 08 failed to recover the rental price.
These are audition points from the recognition pass. [All 150 spot checks](transcripts-v2.json)

### V2 shortlist

TTFA and RTF are the medians for three runs of v2 prompt 01 in the reply
locale. [All V2 measurements](measurements-v2.json)

| Locale | Configuration | TTFA | RTF |
| --- | --- | ---: | ---: |
| en | Piper Kathleen medium | 0.09 s | 0.05 |
| en | Phonon 31m Q8 | 0.04 s | 0.10 |
| en | ZONOS3-Mini PTQ | 0.64 s | 0.44 |
| nb-NO | Canora Ingrid FP32 | 1.19 s | 0.34 |
| nb-NO | Piper Vox medium | 0.08 s | 0.05 |
| pt-BR | Canora Beatriz FP32 | 1.01 s | 0.34 |
| pt-BR | Kitten Nano | 0.37 s | 0.11 |
| pt-BR | Piper Jeff medium | 0.09 s | 0.05 |

- **English** shortlists Piper Kathleen for routed names and Phonon 31m for
  ordinary English. Piper's routed takes covered all submitted phonemes
  and preserved the tested number readings. Phonon had the fastest first
  PCM among the tested English text baselines. Keep ZONOS PTQ as the
  listening reference established in v1. The v2 transcripts show no
  consistent recognition gain for routed names. [English listening table](listen/index.html#v2-en)
- **Bokmål** starts with Canora Ingrid FP32 for the amount, calendar and
  clock readings. Piper Vox is the low-latency alternative if the clock
  prepass is corrected. Canora's longest v2 TTFA across baselines and routes
  was 2.23 s. [Bokmål listening table](listen/index.html#v2-nb-NO)
- **Brazilian Portuguese** starts with Canora Beatriz FP32 for the currency
  and time readings. Piper Jeff is the fast alternative when full
  Norwegian phone coverage matters, with clock and currency wording still
  to address. Kitten Nano retains a download advantage. It shares the
  system eSpeak issues and also drops the Bokmål vowel in `Brukskonto`.
  Canora's longest v2 TTFA was 2.46 s. [Brazilian Portuguese listening table](listen/index.html#v2-pt-BR)

Native listeners still need to validate the routed names and code switches.
Measurements cover cc-jack Linux.

## V1 Linux CPU results

Prompt 01 per locale. TTFA and RTF are warm medians of three repetitions.
ZONOS and Phonon return incremental PCM. Piper, Canora, Kokoro and Kitten
return the first complete sentence. Supertonic returns the complete utterance. The Linux gate is about 1–2 s TTFA
and RTF below 1.0. Download size uses decimal MB and peak RSS uses MiB.
The one-minute shared-host load varied from 6.8 to 18.8 at the recorded
snapshots. The original 12 GiB fallback scope was used at the start.
Later runs used 3 GiB after the test limit section appeared on apps main.
Two batch deadlines expired and the unfinished takes resumed in new scopes.
[Test run limits](https://github.com/jack-for-work/apps/blob/f2dfad28de9f5f6452bd5fc29f2a55ce08ddb145/.claude/skills/drive-milestone/references/verification.md#test-run-limits)

| Locale | Configuration | Download MB | Peak RSS MiB | Load s | TTFA s | RTF | Runs below real time |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| en | ZONOS3-Mini PTQ · Savannah | 1,160.9 | 1,570 | 1.52 | 0.76 | 0.55 | 3/3 |
| en | Piper · Kathleen medium | 63.2 | 239 | 0.91 | 0.18 | 0.07 | 3/3 |
| en | Kokoro int8 · af_heart | 92.9 | 281 | 0.95 | 6.45 | 2.09 | 0/3 |
| en | KittenTTS 2 Mini · Eleanor | 53.2 | 259 | 1.75 | 2.77 | 0.95 | 2/3 |
| en | KittenTTS 2 Nano · Eleanor | 14.1 | 147 | 1.19 | 0.85 | 0.24 | 3/3 |
| en | KittenTTS 2 Pico · Eleanor | 6.1 | 110 | 1.23 | 0.36 | 0.13 | 3/3 |
| en | Phonon 31m Q8 · default | 65.1 | 352 | 0.21 | 0.17 | 0.32 | 3/3 |
| en | Supertonic 3 · M1 | 398.7 | 518 | 1.26 | 2.84 | 0.47 | 3/3 |
| en | Kokoro FP32 · af_heart | 326.1 | 561 | 1.29 | 1.96 | 0.65 | 3/3 |
| nb-NO | ZONOS3-Mini PTQ · L1 Bokmål reference | 1,160.9 | 1,519 | 1.21 | 1.50 | 0.56 | 3/3 |
| nb-NO | Piper · Vox medium | 63.5 | 200 | 1.55 | 0.18 | 0.07 | 3/3 |
| nb-NO | Piper · Talesyntese medium | 63.2 | 200 | 0.89 | 0.16 | 0.06 | 3/3 |
| nb-NO | Piper · NVCC medium | 76.8 | 215 | 0.76 | 0.14 | 0.05 | 3/3 |
| nb-NO | Canora int8 · ingrid | 115.2 | 396 | 1.48 | 7.65 | 1.75 | 0/3 |
| nb-NO | Canora int8 · lars | 115.2 | 381 | 1.13 | 6.89 | 1.73 | 0/3 |
| nb-NO | Canora FP32 · ingrid | 326.0 | 604 | 1.69 | 2.78 | 0.64 | 3/3 |
| pt-BR | ZONOS3-Mini PTQ · Thiago | 1,160.9 | 1,593 | 1.36 | 2.62 | 0.66 | 3/3 |
| pt-BR | Piper · Cadu medium | 63.2 | 248 | 1.16 | 0.18 | 0.06 | 3/3 |
| pt-BR | Piper · Faber medium | 63.2 | 241 | 1.10 | 0.18 | 0.06 | 3/3 |
| pt-BR | Piper · Jeff medium | 63.2 | 240 | 1.11 | 0.20 | 0.07 | 3/3 |
| pt-BR | Kokoro int8 · pf_dora | 92.9 | 297 | 0.83 | 5.62 | 1.86 | 0/3 |
| pt-BR | Kokoro int8 · pm_alex | 92.9 | 292 | 1.00 | 7.14 | 2.23 | 0/3 |
| pt-BR | Kokoro int8 · pm_santa | 92.9 | 293 | 0.87 | 6.38 | 2.06 | 0/3 |
| pt-BR | Canora int8 · beatriz | 115.2 | 387 | 1.51 | 9.38 | 2.29 | 0/3 |
| pt-BR | Canora int8 · rafael | 115.2 | 391 | 1.69 | 10.88 | 2.66 | 0/3 |
| pt-BR | KittenTTS 2 Mini · Beatriz | 54.3 | 331 | 1.65 | 2.90 | 0.95 | 2/3 |
| pt-BR | KittenTTS 2 Nano · Juliana | 10.9 | 152 | 1.13 | 0.82 | 0.19 | 3/3 |
| pt-BR | KittenTTS 2 Pico · Juliana | 6.1 | 134 | 1.50 | 0.59 | 0.14 | 3/3 |
| pt-BR | Canora FP32 · beatriz | 326.0 | 610 | 1.57 | 2.40 | 0.58 | 3/3 |
| pt-BR | Kokoro FP32 · pf_dora | 326.1 | 557 | 1.47 | 2.10 | 0.67 | 3/3 |
| pt-BR | Supertonic 3 · M1 | 398.7 | 523 | 1.24 | 3.48 | 0.44 | 3/3 |

## Word-level switching

Piper, Canora, Kokoro and Kitten accepted one stream of mixed phonemes per
sentence with the locale voice held fixed. eSpeak supplied the pronunciation
for each span. The original prompt set, exact routing rules and phoneme
strings are available in the harness and raw data. ZONOS receives the
complete text via SuperBPE and may infer the language from spelling. The
pinned route has no way to inject the eSpeak sequence. Its Bokmål and pt-BR
samples use normalized text and locale-matched references. [D1501](https://github.com/jack-for-work/apps/issues/693#issuecomment-7440727150)
· [audio.cpp ZONOS3 interface](https://github.com/0xShug0/audio.cpp/blob/v0.9.7/docs/models/zonos3.md)

- **Bokmål 02 and 03.** Piper Vox sent `pˈaɪplaɪn` and `dᵻplˈɔɪ` to the
  routed synthesis path. The baseline sent `pˈiːpeːlˌiːna` and
  `dˈɛpluːˌyː`. The routed `requesten` keeps the English stem and the
  unstressed Bokmål ending. Canora's graph accepted its equivalent mapped
  phones and kept the locale voice. [Vox 02 baseline](samples/piper-vox/nb-NO/02.mp3)
  · [Vox 02 routed](samples/piper-vox/nb-NO/02-routed.mp3)
  · [Vox 03 routed](samples/piper-vox/nb-NO/03-routed.mp3)
  · [Canora Ingrid 03 routed](samples/canora-ingrid/nb-NO/03-routed.mp3)
- **Brazilian Portuguese 03 and 09.** Piper's pt-BR baseline passed `CI`
  through eSpeak's Roman-numeral reading for 101. Routing turns it into
  English letter names. In 09, routing also replaces the Portuguese-rule
  phonemes for the English sentence with the same English sequence used
  in Bokmål 09. The locale voices stay fixed. [Jeff 03 baseline](samples/piper-jeff/pt-BR/03.mp3)
  · [Jeff 03 routed](samples/piper-jeff/pt-BR/03-routed.mp3)
  · [Jeff 09 routed](samples/piper-jeff/pt-BR/09-routed.mp3)
  · [Vox 09 routed](samples/piper-vox/nb-NO/09-routed.mp3)
- **Word and compound boundaries.** The tested Piper model maps accepted
  every phoneme in the routed cases. Phonemizing a local span in isolation
  can still alter surrounding stress. For example, the pt-BR span before
  VPN may stress its final article. Prompt 10 tests whether the listener
  accepts those boundaries and the English letter names. [Jeff 10 pair](listen/index.html#pt-BR)
- **ZONOS normalizer.** The Bokmål grammar expanded `15.45` to
  `femten førtifem` and `12,5` to `tolv komma fem`. The pt-BR grammar
  expanded `15h45` to `quinze horas e quarenta e cinco` and `12,5`
  to `doze vírgula cinco`. It left the spelling of the mixed jargon in
  place. Four of Thiago's five mixed prompts exceeded RTF 1.0 on this
  standalone-normalizer path even though prompt 01 met the RTF gate.
  [Bokmål 05](samples/zonos-ptq/nb-NO/05.mp3)
  · [pt-BR 05](samples/zonos-ptq/pt-BR/05.mp3)
  · [pt-BR 09](samples/zonos-ptq/pt-BR/09.mp3)

- **Precision mattered on this CPU.** Matched voice comparisons brought
  Canora Ingrid from 7.65 s to 2.78 s TTFA and Canora Beatriz from 9.38 s
  to 2.40 s. Kokoro FP32 also beat the tested int8 graphs. English af_heart
  reached 1.96 s, and pt-BR pf_dora reached 2.10 s. Each FP32 control stayed
  below RTF 1.0 on all three repetitions. These comparisons apply to the exact
  graphs and host conditions measured here.
- **Other challengers.** Phonon 31m Q8 streamed from the default English
  voice at 0.17 s TTFA and 0.32 RTF. Supertonic delivered the whole utterance
  at 2.84 s in English and 3.48 s in Portuguese. Kitten Nano and Pico accepted
  routed pt-BR phone sequences and reached 0.82 s and 0.59 s respectively,
  with small download bundles. [Phonon](samples/phonon-31m/en/01.mp3)
  · [Supertonic pt](samples/supertonic-3/pt-BR/01.mp3)
  · [Nano pt-BR 03 routed](samples/kitten-nano/pt-BR/03-routed.mp3)
  · [Pico pt-BR 03 routed](samples/kitten-pico/pt-BR/03-routed.mp3)

**Recognition spot check.** The 57 Whisper base transcripts are diagnostic.
With the locale hint set to Norwegian, the recognizer missed English words
in most Bokmål takes and often rendered the English sentence in 09 as
Norwegian. These transcripts did not establish an acoustic win for a
Bokmål route. In pt-BR, Whisper recovered both target terms in Kitten Nano 02
and read the routed `pipeline de CI` correctly in Nano 03. It rendered
Nano 09 as Portuguese in both takes. Canora FP32's routed 09 yielded most
of the English sentence, with an error on its final word. The ZONOS Thiago
text baseline yielded both target terms in 02 and the English sentence in
09. In English, both Phonon and ZONOS preserved the reference sentence
and time in 01 and 05. Both transcriptions inserted a P after CI in 02.
[Transcripts](transcripts.json)
· [Whisper checkpoint](https://huggingface.co/Systran/faster-whisper-base/tree/ebe41f70d5b6dfa9166e2c581c45c9c0cfc57b66)

## V1 recommendations for the maintainer

- **English** keeps ZONOS3-Mini PTQ as the baseline and current preference
  under D1499. Phonon 31m is the first challenger to audition. Its 65.1 MB
  bundle, 0.17 s TTFA and native streaming make it a credible choice if
  the listener prefers its voice. [ZONOS](samples/zonos-ptq/en/01.mp3)
  · [Phonon](samples/phonon-31m/en/01.mp3)
- **Norwegian Bokmål** starts with Piper Vox medium plus span routing.
  It gives 0.18 s TTFA, RTF 0.07 and full ID coverage for the five routed
  prompts. The recognition spot check leaves the outcome on English
  jargon open. Talesyntese and NVCC are fast local comparisons.
  [Bokmål listening table](listen/index.html#nb-NO)
- **Brazilian Portuguese** starts with Kitten Nano plus span routing.
  It gives 0.82 s TTFA, RTF 0.19 and better recognition of the jargon in
  the 02 and 03 spot checks than Piper Jeff. The routed English sentence
  in 09 still needs native review. Canora FP32 Beatriz is a useful
  alternate audition for 09, with 2.40 s TTFA in this harness.
  [Brazilian Portuguese listening table](listen/index.html#pt-BR)

## Outside benchmark leads

Read on 5 December 2026. The outside bench scores five prompts, and its
hosted evaluation covers English, French and Spanish. Its NAQ scorer and
training data are unpublished. These scores informed the candidate list.
Our rankings use the local audio, measurements and licence sources. Its
ZONOS3-Mini ggml Q4 entry scored NAQ 24. The maintainer's positive English
judgment applies to the PTQ build through audio.cpp, which remains our
baseline. [Scores](https://5uck1ess.github.io/tts-bench/scores.html)
· [Benchmark code and methodology](https://github.com/5uck1ess/tts-bench/tree/172486dae9bc495072c2211d8931b625f76e4420)
· [Code licence](https://github.com/5uck1ess/tts-bench/blob/172486dae9bc495072c2211d8931b625f76e4420/LICENSE)
· [D1499](https://github.com/jack-for-work/apps/issues/693#issuecomment-7440722508)

| Lead | Coverage and decision |
| --- | --- |
| Kokoro, NAQ 81 | Apache-2.0. English and Brazilian Portuguese are supported. Added a full-precision English take alongside the existing int8 English and pt-BR comparisons. [Publisher model card](https://huggingface.co/hexgrad/Kokoro-82M/tree/f3ff3571791e39611d31c381e3a41a3af07b4987) |
| Phonon 31m, NAQ 78 | English only. Apache-2.0 weights and bundled default voice, with a native Rust CPU path. Added the Q8 checkpoint and kept its bundled voice. The runtime's `no` and `pt` normalizer options do not add spoken languages to this checkpoint. [Model and family language list](https://huggingface.co/gradium/phonon-31m-en/blob/8f7a37c94a4c58b04c8287300c53f11d2e208eae/README.md) · [Native release, 4 Dec 2026](https://github.com/gradium-ai/xn-ptts/releases/tag/v0.8.1) |
| Phonon 40m, NAQ 83 | English, French, German, Spanish and Brazilian Portuguese in the family. The English, Portuguese and multilingual weights are CC BY-NC 4.0 and were excluded. Bokmål is absent. [English model card](https://huggingface.co/gradium/phonon-40m-en/blob/bc7e8ae7e543a7a3e4604753e42fbda76ddf0781/README.md) · [Portuguese model card](https://huggingface.co/gradium/phonon-40m-pt/blob/4cbfd742a1555d60eb5399c6d296e9f2e07389e9/README.md) · [Multilingual card](https://huggingface.co/gradium/phonon-40m-multilingual) |
| Ming-3.0-TTS tiny, NAQ 78 | MIT weights. English plus Chinese, German, Spanish, French, Korean and Japanese. The October 2026 release documents Python and CUDA inference. The SGLang implementation still uses Python. The native audio.cpp speech model is the separate 0.5B checkpoint. No verified Python-free CPU path for this exact Tiny model, so it was screened out. [Tiny model card](https://huggingface.co/inclusionAI/Ming-3.0-tts-tiny/blob/4eda056fd56d6e368514b6f0aac6271f6e486f6c/README.md) · [October release](https://github.com/inclusionAI/Ming-3.0-tts) · [SGLang route](https://github.com/sgl-project/sglang-omni/blob/main/docs/cookbook/ming3_tts.md) · [Native 0.5B route](https://github.com/0xShug0/audio.cpp/blob/v0.9.7/docs/models/ming3_tts.md) |
| Supertonic 3, NAQ 71 | MIT sample code and OpenRAIL-M weights. English and general Portuguese, with no Bokmål in the published list. Tested Portuguese on the Brazilian prompts with default M1 and the vendor's `pt` tag. The publisher does not provide separate Brazilian and European controls. The model takes Unicode text, so there is no routed IPA take. [Language coverage and terms](https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/README.md) · [Publisher dialect clarification](https://github.com/supertone-oss-archive/supertonic/issues/146) · [C++ CPU example](https://github.com/supertone-inc/supertonic/tree/1e9799e964ea4c0dad7cde993b65c3c813a7b373/cpp) |

**Supertonic commercial fit.** OpenRAIL-M permits commercial use and
redistribution without a separate commercial grant. A commercial Brainstorm
integration would have to pass through the model licence and make the
use restrictions enforceable for downstream users. Attachment A requires
clear disclosure for generated content placed in context and restricts,
among other uses, non-consensual impersonation, harmful deception, harassment,
medical advice and certain legal or law-enforcement uses. The separate model
distribution in D1502 could carry these terms. A notice alone would miss
the enforceability requirement. Treat Supertonic as a conditional commercial
option pending a product decision on those terms and disclosure. The
shootout identifies all speech as generated. [OpenRAIL-M, sections III–IV and Attachment A](https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/LICENSE)

**Piper sanity check.** The outside Linux CPU run on a Ryzen 9 5900XT reports
37.14× warm, or about 0.027 RTF. Our i5-10500T rows are on the same side of
the real-time target. Their precise speeds differ with the processor, voices,
prompts and benchmark boundaries. [Speed table](https://5uck1ess.github.io/tts-bench/speed.html)
· [Outside test hardware](https://github.com/5uck1ess/tts-bench/tree/172486dae9bc495072c2211d8931b625f76e4420#test-hardware)

## Weight and voice licence audit

The links below apply to the exact selected files. [models.json](models.json)
records each artifact separately, including the stock voice codes, voice
vectors, model graph, front-end files and reference clip. The GPL engine
boundary is approved in D1502. [D1499](https://github.com/jack-for-work/apps/issues/693#issuecomment-7440722508)
· [D1502](https://github.com/jack-for-work/apps/issues/693#issuecomment-7441061712)

| Weight or voice asset | Licence and lineage |
| --- | --- |
| ZONOS `backbone-ptq.gguf` | Apache-2.0. [Publisher checkpoint](https://huggingface.co/Zyphra/ZONOS3-Mini/blob/2921b8821772b0bd10a04456863d21abf9d2f283/README.md) |
| ZONOS `zac-keep2.gguf` | Apache-2.0. [Publisher checkpoint](https://huggingface.co/Zyphra/ZONOS3-Mini/blob/2921b8821772b0bd10a04456863d21abf9d2f283/README.md) |
| ZONOS `spk-encoder.gguf` | Apache-2.0. [Publisher checkpoint](https://huggingface.co/Zyphra/ZONOS3-Mini/blob/2921b8821772b0bd10a04456863d21abf9d2f283/README.md) |
| ZONOS Savannah codes | Apache-2.0 stock asset. [Voice list](https://huggingface.co/Zyphra/ZONOS3-Mini/blob/2921b8821772b0bd10a04456863d21abf9d2f283/gguf/voices/README.md) |
| ZONOS Thiago codes | Apache-2.0 Portuguese stock asset. Zyphra lists the voice under Portuguese. A Brazilian publication identifies the preset used for the pt-BR option as Thiago. [Voice list](https://huggingface.co/Zyphra/ZONOS3-Mini/blob/2921b8821772b0bd10a04456863d21abf9d2f283/gguf/voices/README.md) · [Brazilian voice trial](https://techdescomplicado.com.br/clonar-voz-com-ia-gratis/) |
| ZONOS Bokmål reference | CC0-1.0, LibriVox public-domain speech from a documented L1 reader of Bokmål. The benchmark uses a local embedding derived from the pinned clip. [Dataset and rights](https://huggingface.co/datasets/NbAiLab/nb-librivox/blob/2b3cbf4e20a393d845ab5234dfc1a6867299aa5c/README.md) |
| Piper Kathleen medium ONNX | MIT catalogue. CC0 voice recordings, with a CC BY 4.0 Hi-Fi TTS base. [Voice card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/en/en_US/kathleen/medium/MODEL_CARD) |
| Piper Bokmål Vox medium ONNX | CC0-1.0 weight and synthetic voice. Apache-2.0 VoxCPM2 teacher and CC0 Talesyntese speech lineage. Eight training texts have no recorded source in the card. [Voice card and component licences](https://huggingface.co/rasmusjs/nb_NO-vox-medium/blob/a36ead8f7c914289997e5681a6bbf1386887efab/README.md) |
| Piper Talesyntese medium ONNX | MIT catalogue. CC0 voice data and rdh base. [Voice card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/no/no_NO/talesyntese/medium/MODEL_CARD) |
| Piper NVCC medium ONNX | MIT catalogue. CC0 voice data, trained from scratch. The benchmark uses the configured default speaker MSV (ID 5). [Voice card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/no/no_NO/nvcc/medium/MODEL_CARD) |
| Piper Cadu medium ONNX | MIT catalogue. CC0 voice data and rdh base. [Voice card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/pt/pt_BR/cadu/medium/MODEL_CARD) |
| Piper Faber medium ONNX | MIT catalogue. CC0 voice data, with a CC BY 4.0 Hi-Fi TTS base. [Voice card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/pt/pt_BR/faber/medium/MODEL_CARD) |
| Piper Jeff medium ONNX | MIT catalogue. CC0 voice data and rdh base. [Voice card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/pt/pt_BR/jeff/medium/MODEL_CARD) |
| Kokoro-82M v1.0 int8 `model_quantized.onnx` | Apache-2.0 [ONNX conversion and licence](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/README.md) · [Publisher checkpoint](https://huggingface.co/hexgrad/Kokoro-82M/tree/f3ff3571791e39611d31c381e3a41a3af07b4987) |
| Kokoro-82M v1.0 FP32 `model.onnx` | Apache-2.0. [ONNX conversion and licence](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/README.md) |
| Kokoro `af_heart.bin` | Apache-2.0, English voice. [Converted voice](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/voices/af_heart.bin) |
| Kokoro `pf_dora.bin` | Apache-2.0, Brazilian voice. [Converted voice](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/voices/pf_dora.bin) |
| Kokoro `pm_alex.bin` | Apache-2.0, Brazilian voice. [Converted voice](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/voices/pm_alex.bin) |
| Kokoro `pm_santa.bin` | Apache-2.0, Brazilian voice. [Converted voice](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/voices/pm_santa.bin) |
| Canora Norwegian `model_quantized.onnx` | Apache-2.0, Kokoro-82M derivative. [Norwegian licence](https://huggingface.co/empiriolabsai/canora-norwegian/blob/1beb26bfd5ed3669614e02c874ac1d5209225490/LICENSE) |
| Canora Norwegian FP32 `model.onnx` | Apache-2.0. [Norwegian licence](https://huggingface.co/empiriolabsai/canora-norwegian/blob/1beb26bfd5ed3669614e02c874ac1d5209225490/LICENSE) |
| Canora `ingrid.bin` | Apache-2.0, designed Bokmål voice. [Voice file](https://huggingface.co/empiriolabsai/canora-norwegian/blob/1beb26bfd5ed3669614e02c874ac1d5209225490/voices/ingrid.bin) |
| Canora `lars.bin` | Apache-2.0, designed Bokmål voice. [Voice file](https://huggingface.co/empiriolabsai/canora-norwegian/blob/1beb26bfd5ed3669614e02c874ac1d5209225490/voices/lars.bin) |
| Canora Portuguese `model_quantized.onnx` | Apache-2.0, Kokoro-82M derivative. [Portuguese licence](https://huggingface.co/empiriolabsai/canora-portuguese/blob/31b9c7c904c196c84c530df7d3211e64dc8cd4b4/LICENSE) |
| Canora Portuguese FP32 `model.onnx` | Apache-2.0. [Portuguese licence](https://huggingface.co/empiriolabsai/canora-portuguese/blob/31b9c7c904c196c84c530df7d3211e64dc8cd4b4/LICENSE) |
| Canora `beatriz.bin` | Apache-2.0, designed Brazilian voice. [Voice file](https://huggingface.co/empiriolabsai/canora-portuguese/blob/31b9c7c904c196c84c530df7d3211e64dc8cd4b4/voices/beatriz.bin) |
| Canora `rafael.bin` | Apache-2.0, designed Brazilian voice. [Voice file](https://huggingface.co/empiriolabsai/canora-portuguese/blob/31b9c7c904c196c84c530df7d3211e64dc8cd4b4/voices/rafael.bin) |
| KittenTTS 2 Mini `kitten_tts_2_mini_int4.onnx` | Apache-2.0. [Publisher weight and voice licence](https://huggingface.co/KittenML/kitten-tts-2-mini/blob/8e89ae2a718ee4bb893c67d67657e520e6112faf/README.md#license) |
| KittenTTS 2 Mini `voices_en.npz` and Eleanor | Apache-2.0 English voice pack. [Voice file](https://huggingface.co/KittenML/kitten-tts-2-mini/blob/8e89ae2a718ee4bb893c67d67657e520e6112faf/voices_en.npz) |
| KittenTTS 2 Mini `voices_pt.npz` and Beatriz | Apache-2.0 Brazilian Portuguese voice pack. [Voice file](https://huggingface.co/KittenML/kitten-tts-2-mini/blob/8e89ae2a718ee4bb893c67d67657e520e6112faf/voices_pt.npz) |
| KittenTTS 2 Nano `kitten_tts_2_nano_en_int4.onnx` | Apache-2.0. [Publisher weight terms](https://huggingface.co/KittenML/kitten-tts-2-nano/blob/0843ae614780b04e4260c91b601e374c4b81250d/README.md#license) |
| KittenTTS 2 Nano `voices_en.npz` and Eleanor | Apache-2.0 English voice pack. [Voice file](https://huggingface.co/KittenML/kitten-tts-2-nano/blob/0843ae614780b04e4260c91b601e374c4b81250d/voices_en.npz) |
| KittenTTS 2 Nano `kitten_tts_2_nano_pt_int4.onnx` | Apache-2.0. [Publisher weight terms](https://huggingface.co/KittenML/kitten-tts-2-nano/blob/0843ae614780b04e4260c91b601e374c4b81250d/README.md#license) |
| KittenTTS 2 Nano `voices_pt.npz` and Juliana | Apache-2.0 Brazilian Portuguese voice pack. [Voice file](https://huggingface.co/KittenML/kitten-tts-2-nano/blob/0843ae614780b04e4260c91b601e374c4b81250d/voices_pt.npz) |
| KittenTTS 2 Pico `kitten_tts_2_pico_en_int4.onnx` | Apache-2.0. [Publisher weight terms](https://huggingface.co/KittenML/kitten-tts-2-pico/blob/a5632deac7d92f6178db814d933eba746a97f2dc/README.md#license) |
| KittenTTS 2 Pico `voices_en.npz` and Eleanor | Apache-2.0 English voice pack. [Voice file](https://huggingface.co/KittenML/kitten-tts-2-pico/blob/a5632deac7d92f6178db814d933eba746a97f2dc/voices_en.npz) |
| KittenTTS 2 Pico `kitten_tts_2_pico_pt_int4.onnx` | Apache-2.0. [Publisher weight terms](https://huggingface.co/KittenML/kitten-tts-2-pico/blob/a5632deac7d92f6178db814d933eba746a97f2dc/README.md#license) |
| KittenTTS 2 Pico `voices_pt.npz` and Juliana | Apache-2.0 Brazilian Portuguese voice pack. [Voice file](https://huggingface.co/KittenML/kitten-tts-2-pico/blob/a5632deac7d92f6178db814d933eba746a97f2dc/voices_pt.npz) |
| Phonon 31m `model.q8.gguf` with Mimi decoder | Apache-2.0. [Publisher licence](https://huggingface.co/gradium/phonon-31m-en/blob/8f7a37c94a4c58b04c8287300c53f11d2e208eae/LICENSE) |
| Phonon 31m `default-voice.safetensors` | Apache-2.0 bundled default. [Publisher release](https://huggingface.co/gradium/phonon-31m-en/blob/8f7a37c94a4c58b04c8287300c53f11d2e208eae/README.md) |
| Supertonic 3 `duration_predictor.onnx` | OpenRAIL-M. [Publisher licence](https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/LICENSE) |
| Supertonic 3 `text_encoder.onnx` | OpenRAIL-M. [Publisher licence](https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/LICENSE) |
| Supertonic 3 `vector_estimator.onnx` | OpenRAIL-M. [Publisher licence](https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/LICENSE) |
| Supertonic 3 `vocoder.onnx` | OpenRAIL-M. [Publisher licence](https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/LICENSE) |
| Supertonic 3 M1 voice style | OpenRAIL-M stock conditioning asset. [Publisher licence](https://huggingface.co/Supertone/supertonic-3/blob/3cadd1ee6394adea1bd021217a0e650ede09a323/LICENSE) |

Piper's catalogue licence is MIT. The linked cards establish the voice
data and training chains file by file. The retrains use the documented
rdh or Hi-Fi TTS reader 92 base. Preserve CC BY attribution for the selected
Hi-Fi TTS descendants. [MIT catalogue declaration](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/README.md)
· [Upstream commercial-use audit](https://github.com/OHF-Voice/piper1-gpl/blob/c059e67a2b5602e062dfcfe797cfe3217065d1c3/docs/COMMERCIAL_USE.md)
· [Hi-Fi TTS base card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/en/en_US/hifi_tts_92/medium/MODEL_CARD)

### Licences excluded

| Artifact | Reason |
| --- | --- |
| Piper Edresson low | The Brazilian corpus is CC BY 4.0. Its Ryan low base used CC BY-NC-SA 4.0 RyanSpeech. [Edresson card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/pt/pt_BR/edresson/low/MODEL_CARD) · [Ryan low card](https://huggingface.co/rhasspy/piper-voices/blob/0e65c26a78e9a841beb05f417d0240aca74d38cb/en/en_US/ryan/low/MODEL_CARD) |
| Legacy lessac-derived Cadu, Faber, Jeff or Talesyntese copies | Earlier weights used the research-only Lessac speech corpus. Use the pinned retrains, whose cards name their replacement bases. [Piper upstream audit](https://github.com/OHF-Voice/piper1-gpl/blob/c059e67a2b5602e062dfcfe797cfe3217065d1c3/docs/COMMERCIAL_USE.md) |
| OmniVoice, model repo 30 March 2026 | Rechecked from the outside bench lead. The publisher marks the code Apache-2.0 and the pretrained weights CC BY-NC. Its codec carries separate terms. [Weights](https://huggingface.co/k2-fsa/OmniVoice/blob/3fc979d1cd72492cd679c5ac2611e0d7ac047ba1/README.md#license) · [Codec](https://huggingface.co/k2-fsa/OmniVoice/blob/3fc979d1cd72492cd679c5ac2611e0d7ac047ba1/audio_tokenizer/LICENSE) |
| Higgs TTS 3 4B, model repo 4 June 2026 | A written commercial grant is required for product integration. [Publisher card](https://huggingface.co/bosonai/higgs-tts-3-4b/blob/239f63fb7b02b1aa085f98d9efae5e35cc5523e8/README.md) · [Weight terms](https://huggingface.co/bosonai/higgs-tts-3-4b/blob/239f63fb7b02b1aa085f98d9efae5e35cc5523e8/LICENSE) |
| KittenTTS 2 1.7B, model repo 30 September 2026 | Commercial use requires registration. Revenue and funding limits trigger a separate grant. [Weight terms](https://huggingface.co/KittenML/kitten-tts-2/blob/c93cb7c271baa51d9ae8204d5277988906f235a2/LICENSE.md) |
| Fish Audio S2-Pro, March 2026 | The Fish Audio Research License requires a separate written grant for commercial use. [Publisher model card](https://huggingface.co/fishaudio/s2-pro/blob/1de9996b6be38b745688de084d87a5633f714e4e/README.md) · [Weight terms](https://huggingface.co/fishaudio/s2-pro/blob/1de9996b6be38b745688de084d87a5633f714e4e/LICENSE.md) |
| Voxtral 4B TTS, March 2026 release | The publisher says the weights inherit CC BY-NC 4.0 from its reference voices. [Publisher model card](https://huggingface.co/mistralai/Voxtral-4B-TTS-2603/blob/b81be46c3777f88621676791b512bb01dc1cb970/README.md#license) |
| Fish Audio Drama 3, model repo 1 October 2026 | Conditional commercial rights below a $500k revenue threshold. A separate grant applies outside the community terms. The full 35B release is also outside this CPU shootout. [Publisher card](https://huggingface.co/fishaudio/drama-3/blob/78e5ab79e49aa9a25abe8799eff2c4d73a1c3216/README.md) · [Weight terms](https://huggingface.co/fishaudio/drama-3/blob/78e5ab79e49aa9a25abe8799eff2c4d73a1c3216/LICENSE) |
| MOSS-TTS Norwegian LoRA, model repo 26 March 2026 | The Bokmål adaptation is CC BY-NC 4.0. [Adapter card](https://huggingface.co/ToSee-Norway/MOSS-TTS-Norwegian-LoRA/tree/1df1095e6cbdb260d72c11dc02dcc7cc230e219b) |

## New releases screened

| Date | Candidate and outcome |
| --- | --- |
| 3 Dec 2026 | Piper 1.9.0 reopens the native GPL path. The November catalogue retrains removed the Lessac lineage for Cadu, Faber, Jeff and Talesyntese. The exact tested catalogue pin is 4 Dec. [Piper release](https://github.com/OHF-Voice/piper1-gpl/releases/tag/v1.9.0) · [9 Nov retrains](https://huggingface.co/rhasspy/piper-voices/commit/cf910fb59f1d79ab3b625a63993a108751c6c25d) · [12 Nov Faber/Kathleen](https://huggingface.co/rhasspy/piper-voices/commit/2f358b6a560e3a913ebf509b2f3344f20b367f94) · [13 Nov Talesyntese](https://huggingface.co/rhasspy/piper-voices/commit/6b9cfaacb4fb2e02a9621227e3c1a48bec9710c3) |
| 22 / 24 Nov 2026 | Canora Norwegian and Portuguese model repositories opened. Each checkpoint has a locale-trained phoneme front end and a compact native ONNX path. Both tested. [Bokmål](https://huggingface.co/empiriolabsai/canora-norwegian/tree/1beb26bfd5ed3669614e02c874ac1d5209225490) · [pt-BR](https://huggingface.co/empiriolabsai/canora-portuguese/tree/31b9c7c904c196c84c530df7d3211e64dc8cd4b4) |
| 13 / 18 Nov 2026 | KittenTTS 2 Mini, Nano and Pico debuted, followed by int4 ONNX files. All three were tested in EN and pt-BR. Their supported-language lists omit Bokmål. [Mini history](https://huggingface.co/KittenML/kitten-tts-2-mini/commits/8e89ae2a718ee4bb893c67d67657e520e6112faf) · [Nano history](https://huggingface.co/KittenML/kitten-tts-2-nano/commits/0843ae614780b04e4260c91b601e374c4b81250d) · [Pico history](https://huggingface.co/KittenML/kitten-tts-2-pico/commits/a5632deac7d92f6178db814d933eba746a97f2dc) |
| 12 Nov 2026 | ZONOS3-Mini announced. It remains the English baseline. [Release](https://huggingface.co/blog/Zyphra/zonos3-mini) |
| 10 Nov 2026 | M5-TTS 50M CustomVoice repo opened with Apache-2.0 weights and English coverage. The publisher's listed languages omit Bokmål and pt-BR, and its published inference route is Python. [Model](https://huggingface.co/ASLP-lab/M5-TTS-50M-CustomVoice/tree/e871c4f80156efcd698fc22d4e6f55cd3e6c00d9) · [Runtime](https://github.com/ASLP-lab/M5-TTS) |
| 21 Oct 2026 | Pocket TTS 4.0.1 has native Rust and small English checkpoints. It has Portuguese and a text tokenizer interface. The cited release offers neither Bokmål nor an IPA interface for D1501. [Release](https://github.com/kyutai-labs/pocket-tts/releases/tag/v4.0.1) · [Supported languages and native CLI](https://github.com/kyutai-labs/pocket-tts) |
| 29 Apr 2026 | Supertonic 3 offers native ONNX and Portuguese under OpenRAIL-M weight terms. The outside benchmark led to adding English and Portuguese test rows. [Publisher release](https://github.com/supertone-inc/supertonic) · [Weight licence](https://huggingface.co/Supertone/supertonic-3/blob/main/LICENSE) |
| Prior #4869 | VoxCPM2 and Chatterbox V3 already missed the Linux RTF gate in the previous spike, and their pinned paths lack phoneme input. [Prior measurements](https://github.com/jack-for-work/apps/blob/e8d546df3e6ec4d8c4b0d0a06f83a87c2526e1a3/.spike/4869/RESULTS.md) |

## Python-free paths for phase 2

| Candidate | Native path and delivery boundary |
| --- | --- |
| ZONOS3-Mini PTQ | The tested Apache-2.0 audio.cpp C++ runtime with MIT ggml streams PCM. Zyphra textnorm has a Rust library and C ABI. Shared-host Linux timing includes a standalone normalizer for the non-English takes. [audio.cpp model interface](https://github.com/0xShug0/audio.cpp/blob/v0.9.7/docs/models/zonos3.md) · [audio.cpp licence](https://github.com/0xShug0/audio.cpp/blob/v0.9.7/LICENSE) · [ggml licence](https://github.com/0xShug0/audio.cpp/blob/v0.9.7/external/ggml/LICENSE) · [Textnorm licence and notices](https://github.com/Zyphra/zyphra-textnorm/blob/bc3157c0e213bed7ee608c36c4e102f76994383b/NOTICE) |
| All Piper voices | GPL-3.0-or-later `libpiper` C/C++ and linked eSpeak NG. The tested monolithic graphs deliver sentence chunks. The Python binding accepts externally prepared phones through its ID mapper. The native path can use libpiper's text-phoneme mapping mode with prepared IPA or a direct ID adapter. The standard eSpeak text path performs its own phonemization. Split-model streaming exists in libpiper and needs separate voice exports. [Piper licence](https://github.com/OHF-Voice/piper1-gpl/blob/v1.9.0/COPYING) · [C API and mapping paths](https://github.com/OHF-Voice/piper1-gpl/blob/v1.9.0/libpiper/src/piper.cpp) · [eSpeak NG licence](https://github.com/espeak-ng/espeak-ng/blob/1.52.0/COPYING) |
| Kokoro-82M | ONNX Runtime C/C++, eSpeak NG C and a native phoneme-to-ID adapter. The measured graph emits one sentence at a time. [ONNX Runtime MIT licence](https://github.com/microsoft/onnxruntime/blob/v1.23.2/LICENSE) · [Graph and frontend description](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/blob/1939ad2a8e416c0acfeecc08a694d14ef25f2231/README.md) |
| Canora Norwegian and Portuguese | Native ONNX inference via the same C API. Port each publisher's locale normalization and symbol rules to preserve the measured front end with native eSpeak; the reference front ends are Python. One ONNX inference supplies one complete sentence. [Norwegian frontend](https://huggingface.co/empiriolabsai/canora-norwegian/blob/1beb26bfd5ed3669614e02c874ac1d5209225490/g2p_no.py) · [Portuguese frontend](https://huggingface.co/empiriolabsai/canora-portuguese/blob/31b9c7c904c196c84c530df7d3211e64dc8cd4b4/g2p_pt.py) |
| KittenTTS 2 Mini, Nano and Pico | ONNX Runtime C/C++, eSpeak NG C and a port of voice-pack loading, phoneme tokenization and trim. The tested graph emits one sentence at a time. [Publisher ONNX inference](https://github.com/KittenML/KittenTTS/blob/c9b069436628a030165135e2d2570c210e3c74aa/kittenml/kittentts2_tiny/model.py) |
| Phonon 31m | Native Rust and C/C++ bindings with incremental PCM. The measured binding calls the same native runtime. This English checkpoint takes text tokens and has no injected IPA path. [Native Rust API](https://github.com/gradium-ai/xn-ptts/blob/v0.8.1/ptts/README.md) · [Runtime licence](https://github.com/gradium-ai/xn-ptts/blob/v0.8.1/LICENSE-MIT) |
| Supertonic 3 | MIT C++ example with ONNX Runtime CPU. The tested path returns the complete utterance. A sentence scheduler and immediate cancel would need separate verification. [C++ example](https://github.com/supertone-inc/supertonic/tree/1e9799e964ea4c0dad7cde993b65c3c813a7b373/cpp) |

Phase 2 still needs the executable packaging, the real streamed protocol and
cancel latency measurement. For sentence-based models cancellation can drop
the buffered PCM immediately. Interrupting a sentence currently in inference
also needs verification.
