# jack-voice stdio protocol

Start the executable as a child with piped stdin and stdout. The client writes UTF-8 JSON objects followed by LF to stdin. The engine emits UTF-8 JSON objects followed by LF on stdout. Each object includes an integer `version` and a string `type`. This version is 1. Diagnostics, including phoneme substitutions, go to stderr. With `JACK_VOICE_LOG=debug`, stderr also shows a language-routing reason per word. The Norwegian pronunciation map serves every reply locale. Default-map verification and indexing run in the background while the voices load. An explicit `JACK_VOICE_NB_LEXICON` path is validated at startup.

## Requests

| Type | Fields | Behavior |
| --- | --- | --- |
| `load` | `locale`, `model_path`, `voice_path`, optional `id` | Opens a Kokoro-format ONNX graph and a binary file of 256-wide little-endian FP32 style rows. The client supplies file paths and can verify the pins in [models.json](models.json). A successful load replaces the voice for that locale. |
| `speak` | `id`, `text`, `locale`, `speed` | Queues speech for a loaded locale. `speed` is `slow`, `normal`, or `fast`. |
| `cancel` | `id` | Cancels active or queued speech with that ID. A finished or missing ID returns `unknown_id`. |
| `detect` | `id`, `text` | Detects which reply locale the text is written in. The answer does not wait for queued loads or speech, and no voice has to be loaded. |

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
| `detected` | `id`, `locale` (when found), `reliable` | The most likely reply locale of a `detect` request, and whether the detector is sure of it. `reliable` is often false for one or two words. `locale` is absent when nothing in the text matches one of the three reply locales, such as text without words or in another script. Text in another language can still match one of them. ELD-C reads the first 1,000 bytes. |
| `error` | `id` (when available), `locale` (on `load_failed`), `code`, `message` | An error for an accepted speech request, such as `synthesis_failed`, is terminal. A rejection such as `duplicate_id` applies to the incoming request. The previously accepted request keeps its ID. |

Audio is mono signed PCM16 little-endian at 24,000 Hz. The frame length counts PCM bytes only. In version 1 it is an even integer from 2 to 1,920. Each `speak` starts `seq` at 0 and increments it by 1 per frame, including across synthesis chunks. A client must read exactly the binary length even if the bytes contain LF.

Loads and synthesis run in input order. After each chunk finishes inference, its frames are eligible for output, with up to 5 ms of samples held for the limiter. The client should drain stdout and stderr continuously while writing requests. Cancellation can arrive while inference is running. An audio frame already being written can finish before `cancelled`. No frames for the cancelled request follow `cancelled`. The client should discard that request's buffered audio for barge-in. EOF on stdin lets accepted work drain, then the engine exits.

Other error codes are `load_failed`, `invalid_json`, `invalid_request`, `invalid_id`, `request_too_large`, `unsupported_version`, `unknown_request`, and `unknown_id`. The type field is extensible. For example, a future revision can add `transcribe`. Version 1 returns `unknown_request` for that type.

## WebRTC transport (version 2)

Use version 2 for WebRTC messages. The same process accepts the version 1 requests above, including `load` to supply a voice for WebRTC synthesis. A transport session can start before any model is loaded. Desktop owns signalling and forwards the phone's authenticated offer and ICE candidates along with credentials issued for Jack's TURN relay. Offer one audio m-line with Opus, with `sendrecv` for voice or `sendonly` for dictation.

Include only relay candidates in the offer and in subsequent ICE messages. The engine gathers only TURN candidates and sends those available after a short grace period following the first successful allocation in the answer SDP. It accepts `turn:host:port?transport=udp`, `turn:host:port?transport=tcp`, and `turns:host:port?transport=tcp` URLs, including TCP and TLS on port 443. TLS verifies the TURN server using the system trust store. On Linux the engine resolves TURN host names itself from `/etc/hosts` and the name servers in `/etc/resolv.conf`, without NSS modules. A name listed in `/etc/hosts` uses only the file's addresses, for both IPv4 and IPv6, and is not looked up in DNS; Windows and macOS use the system resolver. IP literals are used without a lookup. The connection from a TURN server to its peer carries UDP and the WebRTC session uses DTLS-SRTP on every path. The phone must also use relay-only ICE.

Desktop requests TURN credentials with a TTL longer than the maximum call length. Calls are bounded to 60 minutes by default (D1578). A network change requires closing the session and opening a new one with a fresh offer, and the phone gets fresh TURN credentials on reconnect.

| Type | Fields | Behavior |
| --- | --- | --- |
| `webrtc_open` | `id`, `sdp`, `ice_servers` | Opens a session using a remote SDP offer. Each ICE server has a `urls` array, `username` and `credential`. Supply up to eight TURN URLs. |
| `webrtc_ice` | `id`, `candidate` | Adds a remote relay candidate as an SDP attribute value beginning with `candidate:`. Up to 32 distinct remote relay endpoints are allowed. Omit browser end-of-candidates markers. |
| `webrtc_begin_turn` | `id`, `turn_id` | Starts measuring a voice or dictation turn. Begin the turn when the client starts the interaction, including before `webrtc_connected` if appropriate. |
| `webrtc_reply_pcm` | `id`, `turn_id` | Queues audio to the phone. Immediately after the JSON LF, write a four-byte little-endian PCM length and the PCM bytes. Use an even byte length from 2 to 1,920. |
| `webrtc_speak` | `id`, `session_id`, `turn_id`, `text`, `locale`, `speed` | Queues speech for a locale loaded via version 1. Speech goes to the active call. Here `id` identifies the synthesis request. |
| `webrtc_cancel` | `id` | Cancels active or queued synthesis with this speech ID and discards its unsent frames. Frames already sent may play. |
| `webrtc_end_turn` | `id`, `turn_id`, optional `markers` | Ends the turn, discards queued reply audio, and emits its diagnostics. `markers` accepts `false_stop` and `clipped_start` booleans and defaults each to false. |
| `webrtc_close` | `id` | Closes the session, finalizes an open turn and releases its TURN allocations. |

Except where identified as a speech ID, `id` is the session ID. Only one session and one turn within it may be active at once. IDs occupy 1 to 128 UTF-8 bytes and must be opaque correlation IDs. Reply requests on a send-only phone offer return `playback_disabled`. Pass up to 10 seconds of reply audio ahead of real time. If `webrtc_reply_pcm` is rejected with `playback_queue_full`, retry after the transport has played more of the queued audio. A malformed binary length or truncated frame ends the stdio stream because the next JSON boundary cannot be recovered.

| Type | Fields | Behavior |
| --- | --- | --- |
| `webrtc_answer` | `id`, `sdp` | The SDP answer to relay to the phone, including the engine's relay candidates. |
| `webrtc_connected` | `id` | ICE and DTLS-SRTP are ready for media. |
| `webrtc_mic_pcm` | `id`, `seq`, `sample_rate` | The four-byte length and PCM bytes immediately follow the LF, using the same framing as version 1 `audio`. The sequence starts at 0 for a new session. Frames arrive throughout the call for Desktop's speech-to-text. |
| `done`, `cancelled`, `error` | speech `id` | Version 2 terminal synthesizer responses. `done` marks the end of synthesis and means audio was submitted to the playback queue. Playback can continue after `done`. Version 2 speech shares the serial synthesizer with version 1 requests. When the playback queue is full, the active synthesis waits for room before later synthesis or load requests can run. End the turn to discard remaining queued audio after synthesis completes. |
| `webrtc_diagnostics` | `id`, `turn_id`, `stages_ms`, `stats`, `markers`, `complete` | One diagnostic per turn. A session that closes with a turn open emits it with `complete: false`. |
| `webrtc_rejected` | `id` when valid, `code` | The request was rejected. For synthesis submission errors, `id` refers to the speech ID. |
| `webrtc_closed` | `id`, `code` | Terminal session event, including when gathering, negotiation or connection fails. |

PCM in both directions is signed 16-bit little-endian mono. Microphone frames use 16,000 Hz for speech-to-text. Reply PCM uses the synthesis rate of 24,000 Hz. On the wire, Opus uses the standard 48 kHz RTP clock. Desktop should drain stdout continuously and run recognition and voice-activity detection over the microphone stream.

The diagnostic uses milliseconds relative to the engine's monotonic session clock. `stages_ms` contains `started`, `ended`, `first_mic_pcm`, `first_reply_queued`, and `first_reply_sent`. `stats` contains `rtt_ms`, `jitter_ms`, `ingress_loss_fraction`, `egress_loss_fraction`, `mic_packets_lost`, and `turn_path` (`udp`, `tcp` or `tls` on the engine side). A measurement that is unavailable is `null`. `mic_packets_lost` counts RTP sequence gaps observed during the turn. Opus packet loss concealment fills up to 120 ms per gap in the PCM stream. Diagnostics carry only opaque identifiers, timings, counters or flags. Audio, text, transcripts, SDP, addresses and credentials are excluded from diagnostics. Routing and pronunciation logging is disabled for version 2 synthesis, even with `JACK_VOICE_LOG=debug`.

## Panic report

If the engine panics, it writes one line to stderr instead of the panic message. Only the first panic is reported; later panics, such as one during unwinding, write nothing:

```json
{"version":2,"type":"engine_panic","kind":"jack-voice-webrtc","location":"crates/engine/src/webrtc/mod.rs:213"}
```

`kind` is the name of the panicking engine thread, such as `main` or `jack-voice-webrtc`, or `unnamed`. It uses only ASCII letters, digits, `-`, `_` and `.`, and is at most 64 characters. `location` is the panicking source `file:line` with build-machine directories removed, at most 128 printable ASCII characters, keeping the end of a longer path. The line carries no panic message, request data or other caller data. Other stderr lines are plain-text diagnostics, so look for a line that parses as JSON with type `engine_panic`. Treat the engine as failed and restart it.
