#!/usr/bin/env python3
"""Exercise the release executable's TURN transport over stdio."""

import argparse
import array
import contextlib
import http.server
import json
import math
import os
from pathlib import Path
import queue
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import wave

MIC_RATE = 16000
REPLY_RATE = 24000
ID = "session"
TURN = "turn"
PEER = Path(__file__).with_name("webrtc-peer.html")
FIXTURES = PEER.parent.parent / "tests/fixtures"
MODEL = FIXTURES / "style-as-waveform.onnx"
CERT_CN = "127.0.0.1"
TURN_HOSTNAME = "turn.test"


def tone(frequency, rate, count):
    return struct.pack(f"<{count}h", *(int(8000 * math.sin(2 * math.pi * frequency * i / rate)) for i in range(count)))


def matches_tone(pcm, frequency):
    samples = array.array("h")
    samples.frombytes(pcm)
    if sys.byteorder == "big":
        samples.byteswap()
    powers = []
    for candidate in (frequency - 100, frequency, frequency + 100):
        angles = [2 * math.pi * candidate * i / MIC_RATE for i in range(len(samples))]
        real = sum(sample * math.cos(angle) for sample, angle in zip(samples, angles))
        imag = sum(sample * math.sin(angle) for sample, angle in zip(samples, angles))
        powers.append(math.hypot(real, imag) / len(samples))
    return powers[1] > max(500, 3 * powers[0], 3 * powers[2])


def available_port(address):
    with socket.socket() as sock:
        sock.bind((address, 0))
        return sock.getsockname()[1]


@contextlib.contextmanager
def child(command, **kwargs):
    with subprocess.Popen(command, **kwargs) as proc:
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()


def read_engine(engine, events):
    try:
        while line := engine.stdout.readline():
            event = json.loads(line)
            pcm = b""
            if event["type"] == "webrtc_mic_pcm":
                length, = struct.unpack("<I", engine.stdout.read(4))
                assert 2 <= length <= 1920 and length % 2 == 0, length
                pcm = engine.stdout.read(length)
                assert len(pcm) == length
            events.put((event, pcm))
    except Exception as error:
        events.put(({"type": "reader_error", "error": repr(error)}, b""))
    finally:
        events.put(({"type": "eof"}, b""))


def test_turn_hostname(command):
    request = {
        "version": 2, "type": "webrtc_open", "id": ID,
        "sdp": (FIXTURES / "webrtc-offer.sdp").read_text(),
        "ice_servers": [{
            "urls": [f"turn:{TURN_HOSTNAME}:3478?transport=udp"],
            "username": "test-user", "credential": "test-secret",
        }],
    }
    events = queue.Queue()
    with child(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as engine:
        threading.Thread(target=read_engine, args=(engine, events), daemon=True).start()
        engine.stdin.write(json.dumps(request).encode() + b"\n")
        engine.stdin.flush()
        event, _ = events.get(timeout=30)
        if event["type"] == "eof":
            raise AssertionError(f"Engine exited before its WebRTC notice (status {engine.wait(timeout=5)})")
        assert event == {
            "version": 2, "type": "webrtc_closed", "id": ID, "code": "turn_unavailable",
        }, event
        engine.stdin.close()
        assert engine.wait(timeout=5) == 0, engine.returncode
    print("TURN hostname: engine reported turn_unavailable and exited normally")


def test_turn_hostname_in_container(binary, image):
    with tempfile.TemporaryDirectory() as path:
        nsswitch = Path(path) / "nsswitch.conf"
        # The stock files and dns services can be built into glibc. Try a loadable
        # NSS module first so this test exercises the incompatible host glibc.
        nsswitch.write_text("hosts: compat files dns\n")
        test_turn_hostname([
            "docker", "run", "--rm", "--interactive", "--network=none",
            "--add-host", f"{TURN_HOSTNAME}:127.0.0.1",
            "--mount", f"type=bind,src={nsswitch},dst=/etc/nsswitch.conf,readonly",
            "--mount", f"type=bind,src={binary},dst=/jack-voice,readonly",
            image, "/jack-voice",
        ])


def pcmu_offer(sdp):
    lines = []
    for line in sdp.splitlines():
        if line.startswith("m=audio "):
            lines.append(" ".join(line.split()[:3]) + " 0")
        elif not line.startswith(("a=rtpmap:", "a=fmtp:", "a=rtcp-fb:")):
            lines.append(line)
    lines.append("a=rtpmap:0 PCMU/8000")
    return "\r\n".join(lines) + "\r\n"


def test(binary, chromium, address, directory, transport, synthesis=False):
    directory.mkdir()
    port = available_port(address)
    tls_port = available_port(address)
    while tls_port == port:
        tls_port = available_port(address)
    cert = directory / "test-cert.pem"
    key = directory / "test-key.pem"
    ca = directory / "test-ca.pem"
    ca_key = directory / "test-ca-key.pem"
    csr = directory / "test-cert.csr"
    if transport == "tls":
        def openssl(*args):
            subprocess.run(["openssl", *args], check=True, capture_output=True)

        openssl(
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
            "-subj", "/CN=jack-voice loopback CA", "-keyout", ca_key, "-out", ca,
        )
        openssl(
            "req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", f"/CN={CERT_CN}",
            "-addext", f"subjectAltName=IP:{CERT_CN}", "-keyout", key, "-out", csr,
        )
        openssl(
            "x509", "-req", "-in", csr, "-CA", ca, "-CAkey", ca_key, "-CAcreateserial",
            "-days", "1", "-copy_extensions", "copy", "-out", cert,
        )

    capture = directory / "microphone.wav"
    with wave.open(str(capture), "wb") as wav:
        wav.setparams((1, 2, 48000, 0, "NONE", ""))
        wav.writeframes(tone(440, 48000, 48000))

    # The browser uses TURN over plain TCP for the Desktop TLS case. Desktop still
    # verifies the actual coturn TLS certificate through its normal trust-store path.
    reply_tone = 937.5 if synthesis else 660
    user = "test-user"
    engine_user = "engine"
    password = "test-secret"
    browser_urls = [f"turn:{address}:{port}?transport={'udp' if transport == 'udp' else 'tcp'}"]
    engine_urls = {
        "udp": browser_urls,
        "tcp": [f"turn:{address}:{port}?transport=udp", *browser_urls],
        "tls": [f"turn:{address}:{port}?transport=udp", f"turns:{CERT_CN}:{tls_port}?transport=tcp"],
    }[transport]
    turn = [
        "turnserver", "-n", "--no-cli", "--no-multicast-peers", "--simple-log",
        "--log-file=stdout", "--relay-threads=1", "--fingerprint", "--lt-cred-mech",
        f"--realm=webrtc-test", f"--user={user}:{password}", f"--user={engine_user}:{password}",
        f"--pidfile={directory / 'coturn.pid'}",
        f"--listening-ip={address}", f"--relay-ip={address}",
        f"--listening-port={port}", f"--tls-listening-port={tls_port}",
    ]
    if transport != "udp":
        turn += ["--no-udp"]
    elif not synthesis:
        turn += ["--verbose", "--user=rejected-offer:test-secret"]
    if transport == "tls":
        turn += [f"--listening-ip={CERT_CN}", f"--cert={cert}", f"--pkey={key}", "--no-dtls"]
    else:
        turn += ["--no-tls", "--no-dtls"]

    events = queue.Queue()
    browser_result = queue.Queue()
    answer = queue.Queue()
    requests = queue.Queue()

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def send(self, value, content_type="application/json"):
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(value)))
            self.end_headers()
            self.wfile.write(value)

        def do_GET(self):
            if self.path == "/":
                self.send(PEER.read_bytes(), "text/html")
            else:
                self.send(json.dumps({
                    "server": {"urls": browser_urls, "username": user, "credential": password},
                    "replyTone": reply_tone,
                }).encode())

        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.path == "/offer":
                requests.put(request)
                self.send(json.dumps(answer.get(timeout=20)).encode())
            else:
                browser_result.put(request)
                self.send(b"{}")

    def request(engine, request_type, pcm=b"", **fields):
        engine.stdin.write(json.dumps({"version": 2, "type": request_type, "id": ID, **fields}).encode() + b"\n")
        if pcm:
            engine.stdin.write(struct.pack("<I", len(pcm)) + pcm)
        engine.stdin.flush()

    def expect(event_type, seconds=20, *, version=2, response_id=ID):
        end = time.monotonic() + seconds
        while True:
            event, pcm = events.get(timeout=max(0.01, end - time.monotonic()))
            if event["type"] in {"webrtc_closed", "webrtc_rejected", "reader_error", "error", "eof"}:
                assert event["type"] == event_type, event
            if event["type"] == event_type:
                assert event["version"] == version and event["id"] == response_id, event
                return event, pcm
            assert time.monotonic() < end, f"Timed out waiting for {event_type}"

    with contextlib.ExitStack() as stack:
        blocked_udp = None
        if transport != "udp":
            blocked_udp = stack.enter_context(socket.socket(socket.AF_INET, socket.SOCK_DGRAM))
            blocked_udp.bind((address, 0))
            blocked_udp.settimeout(1)
            engine_urls[0] = f"turn:{address}:{blocked_udp.getsockname()[1]}?transport=udp"
        logs = {}
        for name in ("coturn", "engine", "chromium"):
            logs[name] = stack.enter_context((directory / f"{name}.log").open("w+"))
        relay = stack.enter_context(child(turn, stdout=logs["coturn"], stderr=subprocess.STDOUT))
        deadline = time.monotonic() + 5
        while True:
            try:
                with socket.create_connection((address, port), timeout=0.2):
                    break
            except OSError:
                assert relay.poll() is None and time.monotonic() < deadline, "coturn failed to start"
                time.sleep(0.05)
        server = stack.enter_context(http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler))
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        stack.callback(server.shutdown)
        env = os.environ.copy()
        env.pop("JACK_VOICE_NB_LEXICON", None)
        env["JACK_VOICE_LOG"] = "debug"
        env["JACK_VOICE_MODEL_CACHE"] = str(directory)
        if transport == "tls":
            env["SSL_CERT_FILE"] = str(ca)
        engine = stack.enter_context(child([binary], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=logs["engine"]))
        threading.Thread(target=read_engine, args=(engine, events), daemon=True).start()
        browser = [
            chromium, "--headless", "--disable-dev-shm-usage", "--disable-background-networking",
            "--no-first-run", f"--user-data-dir={directory / 'chrome'}", "--autoplay-policy=no-user-gesture-required",
            "--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream",
            f"--use-file-for-fake-audio-capture={capture}", f"http://127.0.0.1:{server.server_port}",
        ]
        if hasattr(os, "geteuid") and os.geteuid() == 0:
            browser.append("--no-sandbox")
        stack.enter_context(child(browser, stdout=logs["chromium"], stderr=subprocess.STDOUT))
        try:
            offer = requests.get(timeout=20)
            assert offer["candidates"] and all(" typ relay " in f"{item} " for item in offer["candidates"]), offer
            servers = [{"urls": engine_urls, "username": engine_user, "credential": password}]
            if transport == "udp" and not synthesis:
                rejected_servers = [{"urls": engine_urls, "username": "rejected-offer", "credential": password}]
                request(engine, "webrtc_open", sdp=pcmu_offer(offer["sdp"]), ice_servers=rejected_servers)
                assert expect("webrtc_closed")[0]["code"] == "opus_required"
                coturn_lines = (directory / "coturn.log").read_text().splitlines()
                rejected_logs = [line for line in coturn_lines if "<rejected-offer>" in line]
                assert any("ALLOCATE processed, success" in line for line in rejected_logs), rejected_logs
                assert any("refreshed" in line and "lifetime=0" in line for line in rejected_logs), rejected_logs
                print("TURN/udp: PCMU-only offer released the relay allocation before stdio closure")
            host_candidate = "candidate:1 1 udp 2130706431 192.0.2.1 12345 typ host"
            request(engine, "webrtc_open", sdp=offer["sdp"] + f"a={host_candidate}\r\n", ice_servers=servers)
            assert expect("webrtc_rejected")[0]["code"] == "invalid_offer"
            request(engine, "webrtc_open", sdp=offer["sdp"], ice_servers=servers)
            for candidate in offer["candidates"]:
                request(engine, "webrtc_ice", candidate=candidate)
            # The silent UDP endpoint must not hold up a working stream relay.
            sdp = expect("webrtc_answer", seconds=2.5 if blocked_udp else 20)[0]["sdp"]
            if blocked_udp:
                assert blocked_udp.recv(1024)[:2] == b"\x00\x03", "expected a UDP TURN Allocate request"
            request(engine, "webrtc_ice", candidate=host_candidate)
            assert expect("webrtc_rejected")[0]["code"] == "invalid_candidate"
            candidates = [line for line in sdp.splitlines() if line.startswith("a=candidate:")]
            assert candidates and all(" typ relay " in f"{line} " for line in candidates), candidates
            assert "opus/48000/2" in sdp.lower(), sdp
            assert "UDP/TLS/RTP/SAVPF" in sdp, sdp
            answer.put({"type": "answer", "sdp": sdp})
            request(engine, "webrtc_begin_turn", turn_id=TURN)
            expect("webrtc_connected")
            pcm = bytearray()
            for _ in range(20):
                event, data = expect("webrtc_mic_pcm", 3)
                assert event["sample_rate"] == MIC_RATE, event
                pcm.extend(data)
                if len(pcm) >= 4800 and matches_tone(pcm, 440):
                    break
            else:
                raise AssertionError("No 440 Hz browser microphone signal in decoded PCM")
            if synthesis:
                style = directory / "style.bin"
                # The fixture returns the style row directly as a waveform.
                style.write_bytes(struct.pack("<256f", *(0.25 * math.sin(2 * math.pi * reply_tone * i / REPLY_RATE) for i in range(256))))
                request(engine, "load", version=1, id="fixture", locale="en", model_path=str(MODEL), voice_path=str(style))
                expect("ready", version=1, response_id="fixture")
                request(engine, "webrtc_speak", id="speech", session_id=ID, turn_id=TURN, locale="en",
                        speed="normal", text="Quetzalcoatl whispered softly. " * 180)
                expect("done", response_id="speech")
            else:
                reply = tone(reply_tone, REPLY_RATE, 480)
                for i in range(100):
                    request(engine, "webrtc_reply_pcm", reply, turn_id=TURN)
                    if i % 20 == 0:
                        time.sleep(0.025)
            result = browser_result.get(timeout=20)
            time.sleep(1)
            request(engine, "webrtc_end_turn", turn_id=TURN, markers={"false_stop": True})
            diagnostic = expect("webrtc_diagnostics")[0]
            assert result == {"passed": True}, (result, diagnostic)
            assert diagnostic.keys() == {"type", "version", "id", "turn_id", "stages_ms", "stats", "markers", "complete"}, diagnostic
            assert diagnostic["turn_id"] == TURN and diagnostic["complete"]
            assert diagnostic["markers"] == {"false_stop": True, "clipped_start": False}
            assert diagnostic["stages_ms"].keys() == {"started", "ended", "first_mic_pcm", "first_reply_queued", "first_reply_sent"}
            assert all(isinstance(value, int) for value in diagnostic["stages_ms"].values())
            stats = diagnostic["stats"]
            assert stats.keys() == {"rtt_ms", "jitter_ms", "ingress_loss_fraction", "egress_loss_fraction", "mic_packets_lost", "turn_path"}, stats
            assert stats["turn_path"] == transport, stats
            assert isinstance(stats["mic_packets_lost"], int) and stats["mic_packets_lost"] >= 0, stats
            assert all(isinstance(stats[key], (int, float)) and stats[key] >= 0 for key in ("rtt_ms", "jitter_ms", "ingress_loss_fraction")), stats
            if transport == "udp" and not synthesis:
                engine.stdin.close()
                assert expect("webrtc_closed")[0]["code"] == "closed"
                coturn_lines = (directory / "coturn.log").read_text().splitlines()
                assert any(
                    f"username=<{engine_user}>" in line and "refreshed" in line and "lifetime=0" in line
                    for line in coturn_lines
                ), coturn_lines
            else:
                request(engine, "webrtc_close")
                assert expect("webrtc_closed")[0]["code"] == "closed"
                engine.stdin.close()
            assert engine.wait(timeout=10) == 0
            logs["engine"].seek(0)
            assert "Quetzalcoatl" not in logs["engine"].read(), "Synthesis leaked reply words to stderr"
        except Exception:
            for name, log in logs.items():
                log.seek(0)
                print(f"{name} log:\n{log.read()[-6000:]}", file=sys.stderr)
            if not browser_result.empty():
                print(browser_result.get_nowait(), file=sys.stderr)
            raise
    reply_source = "synthesis" if synthesis else "Desktop PCM"
    print(f"TURN/{transport}: Chromium negotiated Opus, sent microphone PCM and received {reply_source} through relay candidates")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--transport", choices=("udp", "tcp", "tls"), action="append")
    parser.add_argument("--synthesis-only", action="store_true")
    parser.add_argument("--turn-hostname-container", metavar="IMAGE")
    args = parser.parse_args()
    if args.turn_hostname_container:
        test_turn_hostname_in_container(args.binary.resolve(), args.turn_hostname_container)
        return
    chromium = shutil.which("chromium") or shutil.which("google-chrome")
    if not chromium:
        parser.error("Chromium or Google Chrome is required")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.connect(("192.0.2.1", 9))
        address = sock.getsockname()[0]
    with tempfile.TemporaryDirectory() as path:
        if not args.synthesis_only:
            for transport in args.transport or ("udp", "tcp", "tls"):
                test(args.binary.resolve(), chromium, address, Path(path) / transport, transport)
        if not args.transport or args.synthesis_only:
            test(args.binary.resolve(), chromium, address, Path(path) / "synthesis", "udp", synthesis=True)


if __name__ == "__main__":
    main()
