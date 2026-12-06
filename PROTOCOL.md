# jack-voice stdio protocol

Start the executable as a child with piped stdin and stdout. The client writes UTF-8 JSON objects followed by LF to stdin. The engine emits UTF-8 JSON objects followed by LF on stdout. Each object includes an integer `version` and a string `type`. This version is 1. Diagnostics, including phoneme substitutions, go to stderr. With `JACK_VOICE_LOG=debug`, stderr also shows a language-routing reason per word. The Norwegian pronunciation map serves every reply locale. Default-map verification and indexing run in the background while the voices load. An explicit `JACK_VOICE_NB_LEXICON` path is validated at startup.

## Requests

| Type | Fields | Behavior |
| --- | --- | --- |
| `load` | `locale`, `model_path`, `voice_path`, optional `id` | Opens a Kokoro-format ONNX graph and a binary file of 256-wide little-endian FP32 style rows. The client supplies file paths and can verify the pins in [models.json](models.json). A successful load replaces the voice for that locale. |
| `speak` | `id`, `text`, `locale`, `speed` | Queues speech for a loaded locale. `speed` is `slow`, `normal`, or `fast`. |
| `cancel` | `id` | Cancels active or queued speech with that ID. A finished or missing ID returns `unknown_id`. |

The locales are `en`, `nb-NO`, and `pt-BR`. Paths, IDs and text are JSON strings. IDs occupy 1 to 128 UTF-8 bytes. Speech IDs are unique while active. A control line may occupy up to 256 KiB including LF. Blank lines are ignored.

```jsonl
{"version":1,"type":"load","locale":"en","model_path":"/models/model.onnx","voice_path":"/models/af_heart.bin"}
{"version":1,"type":"speak","id":"reply-1","text":"Give me a moment, I'm reading the contract.","locale":"en","speed":"normal"}
{"version":1,"type":"cancel","id":"reply-1"}
```

## Responses and framing

| Type | Fields | Behavior |
| --- | --- | --- |
| `ready` | `locale`, `id` (if supplied) | The load succeeded. |
| `audio` | `id`, `seq`, `sample_rate` | Read four binary bytes immediately after LF as an unsigned 32-bit little-endian payload length, then read that many PCM bytes. The next JSON object starts immediately after the PCM. |
| `done` | `id` | No more frames will arrive for this request. A request that cleans to empty speech can complete with zero audio frames. |
| `cancelled` | `id` | Cancellation is terminal for that request. The engine discards any in-flight inference result for it. |
| `error` | `id` (when available), `locale` (on `load_failed`), `code`, `message` | An error for an accepted speech request, such as `synthesis_failed`, is terminal. A rejection such as `duplicate_id` applies to the incoming request. The previously accepted request keeps its ID. |

Audio is mono signed PCM16 little-endian at 24,000 Hz. The frame length counts PCM bytes only. In version 1 it is an even integer from 2 to 1,920. Each `speak` starts `seq` at 0 and increments it by 1 per frame, including across synthesis chunks. A client must read exactly the binary length even if the bytes contain LF.

Loads and synthesis run in input order. After each chunk finishes inference, its frames are eligible for output, with up to 5 ms of samples held for the limiter. The client should drain stdout and stderr continuously while writing requests. Cancellation can arrive while inference is running. An audio frame already being written can finish before `cancelled`. No frames for the cancelled request follow `cancelled`. The client should discard that request's buffered audio for barge-in. EOF on stdin lets accepted work drain, then the engine exits.

Other error codes are `load_failed`, `invalid_json`, `invalid_request`, `invalid_id`, `request_too_large`, `unsupported_version`, `unknown_request`, and `unknown_id`. The type field is extensible. For example, a future revision can add `transcribe`. Version 1 returns `unknown_request` for that type.
