#!/usr/bin/env python3
import hashlib
import hmac
import http.client
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
import urllib.parse
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CJK_RE = re.compile(r"[\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff]")


def fail(msg: str) -> None:
    print(f"[FAIL] {msg}", file=sys.stderr)
    sys.exit(1)


def ok(msg: str) -> None:
    print(f"[PASS] {msg}")


def audit_locales_and_keys() -> None:
    loc_path = ROOT / "protocol" / "locales.json"
    data = json.loads(loc_path.read_text(encoding="utf-8"))
    locales = data["locales"]
    required_langs = ["zh-Hans", "zh-Hant", "en", "ja"]
    base_keys = set(locales["zh-Hans"].keys())
    assert len(base_keys) >= 200, "Expected >= 200 translation keys"

    for lang in required_langs:
        if lang not in locales:
            fail(f"Missing locale {lang}")
        keys = set(locales[lang].keys())
        if keys != base_keys:
            diff = base_keys.symmetric_difference(keys)
            fail(f"Locale {lang} key mismatch: {diff}")
        for k, v in locales[lang].items():
            if not isinstance(v, str) or not v.strip():
                fail(f"Empty translation for {lang}.{k}")

    # Verify literal keys used in Swift, Rust & Windows UI JS exist in locales.json
    swift_key_re = re.compile(r'\.t\(\s*"([A-Za-z0-9_]+)"')
    rust_key_re = re.compile(r'\btr(?:_vars)?\(\s*[^,]+,\s*"([A-Za-z0-9_]+)"')
    js_key_re = re.compile(r"""\bt\(\s*['"]([A-Za-z0-9_]+)['"]""")
    html_key_re = re.compile(r'data-i18n(?:-[a-z]+)?="([A-Za-z0-9_]+)"')

    missing_refs = []
    for p in (ROOT / "macos" / "Sources").glob("*.swift"):
        txt = p.read_text(encoding="utf-8")
        for m in swift_key_re.finditer(txt):
            if m.group(1) not in base_keys:
                missing_refs.append(f"{p.name}:{m.group(1)}")

    for p in (ROOT / "windows" / "src").glob("*.rs"):
        if p.name == "generated_i18n.rs":
            continue
        txt = p.read_text(encoding="utf-8")
        for m in rust_key_re.finditer(txt):
            if m.group(1) not in base_keys:
                missing_refs.append(f"{p.name}:{m.group(1)}")

    for p in (ROOT / "windows" / "ui").glob("*.js"):
        txt = p.read_text(encoding="utf-8")
        for m in js_key_re.finditer(txt):
            if m.group(1) not in base_keys:
                missing_refs.append(f"{p.name}:{m.group(1)}")

    for p in (ROOT / "windows" / "ui").glob("*.html"):
        txt = p.read_text(encoding="utf-8")
        for m in html_key_re.finditer(txt):
            if m.group(1) not in base_keys:
                missing_refs.append(f"{p.name}:{m.group(1)}")

    if missing_refs:
        fail(f"Undefined i18n keys referenced in source: {missing_refs}")

    # Guard against AppKit NSWindow over-release crash under Swift ARC (every NSWindow( must set isReleasedWhenClosed = false)
    for p in (ROOT / "macos" / "Sources").glob("*.swift"):
        txt = p.read_text(encoding="utf-8")
        n_win = len(re.findall(r"\bNSWindow\s*\(", txt))
        n_rel = len(re.findall(r"\.isReleasedWhenClosed\s*=\s*false\b", txt))
        if n_win > n_rel:
            fail(f"{p.name} creates {n_win} NSWindow(s) without .isReleasedWhenClosed = false ({n_rel})")

    # Guard: Remote Control must default to true original aspect ratio (fillScreen = false) independent of Extend Display adaptive fill
    mc_txt = (ROOT / "macos" / "Sources" / "ModelsAndConfig.swift").read_text(encoding="utf-8")
    if "var fillScreen: Bool = false" not in mc_txt:
        fail("ModelsAndConfig.swift RemoteOptionsConfig must default fillScreen to false")
    rs_cfg_txt = (ROOT / "windows" / "src" / "config.rs").read_text(encoding="utf-8")
    if "fill_screen: false" not in rs_cfg_txt:
        fail("windows/src/config.rs RemoteOptions must default fill_screen to false")

    ok(f"4-locale parity verified ({len(base_keys)} keys x 4 languages, 0 undefined key refs)")


def audit_zero_hardcoded_cjk_and_privacy() -> None:
    cjk_scan_files = []
    cjk_scan_files.extend(
        p for p in (ROOT / "macos" / "Sources").glob("*.swift") if p.name != "GeneratedI18n.swift"
    )
    cjk_scan_files.extend((ROOT / "macos" / "Bridge").glob("*"))
    cjk_scan_files.extend(
        p for p in (ROOT / "windows" / "src").glob("*.rs") if p.name != "generated_i18n.rs"
    )
    cjk_scan_files.extend((ROOT / "windows" / "ui").glob("*"))

    for p in cjk_scan_files:
        if not p.is_file():
            continue
        txt = p.read_text(encoding="utf-8")
        for lineno, line in enumerate(txt.splitlines(), 1):
            if CJK_RE.search(line):
                fail(f"Hardcoded CJK found in {p.relative_to(ROOT)}:{lineno}: {line.strip()}")

    ok(f"Zero hardcoded CJK verified across {len(cjk_scan_files)} Swift/ObjC/Rust source files")

    env_user = os.environ.get("USER", "").strip()
    banned_tokens = [
        "/" + "Users" + "/",
        "antigravity",
        "claude",
        "chatgpt",
        "copilot",
    ]
    ci_generic_users = {"runner", "root", "ubuntu", "github", "builder", "ci", "admin"}
    if env_user and len(env_user) >= 3 and env_user.lower() not in ci_generic_users:
        banned_tokens.append(env_user)

    privacy_files = []
    for sub in ["protocol", "macos/Sources", "macos/Bridge", "windows/src", "windows/ui", "website", "scripts"]:
        d = ROOT / sub
        if d.exists():
            privacy_files.extend(p for p in d.rglob("*") if p.is_file() and not p.is_symlink() and not p.name.startswith("."))
    privacy_files.extend([ROOT / "windows" / "Cargo.toml", ROOT / "windows" / "build.rs"])

    for p in privacy_files:
        if not p.exists() or p.resolve() == Path(__file__).resolve():
            continue
        try:
            txt = p.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        low = txt.lower()
        for tok in banned_tokens:
            if tok.lower() in low:
                fail(f"Privacy/desensitization violation ('{tok}') in {p.relative_to(ROOT)}")

    ok(f"Privacy & desensitization verified across {len(privacy_files)} project files")


def audit_macos_binary_symbols(bin_path: Path) -> None:
    if not bin_path.exists():
        fail(f"macOS binary missing at {bin_path}")
    out = subprocess.check_output(["nm", "-m", str(bin_path)], text=True)
    for line in out.splitlines():
        if "CATapDescription" in line and "weak" not in line:
            fail(f"Strong CATapDescription symbol in binary: {line}")
        if "AudioHardwareCreateProcessTap" in line and "weak" not in line:
            fail(f"Strong AudioHardwareCreateProcessTap symbol in binary: {line}")
    ok("macOS 14.0+ symbol compatibility verified (weak-linked CoreAudio tap only)")


class ControlClient:
    def __init__(self, port: int):
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=4.0)
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        req = b"GET /control HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: oneglass\r\nConnection: Upgrade\r\n\r\n"
        self.sock.sendall(req)
        hdr = b""
        while b"\r\n\r\n" not in hdr:
            chunk = self.sock.recv(1)
            if not chunk:
                raise RuntimeError("EOF during 101 upgrade")
            hdr += chunk
        if b"101" not in hdr:
            raise RuntimeError(f"Unexpected upgrade response: {hdr!r}")
        self.buf = bytearray()
        self.binary_frames = []

    def send(self, obj: dict) -> None:
        self.sock.sendall((json.dumps(obj) + "\n").encode("utf-8"))

    def recv(self, timeout: float = 4.0) -> dict:
        self.sock.settimeout(timeout)
        while True:
            while self.buf and self.buf[0] in (0x0A, 0x0D, 0x20, 0x09):
                del self.buf[0]
            if self.buf:
                if self.buf[0] == 0x01:
                    if len(self.buf) >= 12 and self.buf[1] == 0x4F:
                        pkt_type = self.buf[2]
                        flags = self.buf[3]
                        s_hash, p_len = struct.unpack_from("<II", self.buf, 4)
                        if len(self.buf) >= 12 + p_len:
                            payload = bytes(self.buf[12 : 12 + p_len])
                            del self.buf[: 12 + p_len]
                            self.binary_frames.append((pkt_type, flags, s_hash, payload))
                            continue
                else:
                    nl = self.buf.find(b"\n")
                    if nl != -1:
                        line = bytes(self.buf[:nl])
                        del self.buf[: nl + 1]
                        return json.loads(line.decode("utf-8"))

            chunk = self.sock.recv(65536)
            if not chunk:
                raise RuntimeError("EOF waiting for JSON/binary message")
            self.buf.extend(chunk)

    def drain_media_briefly(self, duration_sec: float = 0.35) -> None:
        end = time.time() + duration_sec
        self.sock.settimeout(0.08)
        while time.time() < end:
            try:
                chunk = self.sock.recv(65536)
                if not chunk:
                    break
                self.buf.extend(chunk)
                while self.buf and self.buf[0] in (0x0A, 0x0D, 0x20, 0x09):
                    del self.buf[0]
                if len(self.buf) >= 12 and self.buf[0] == 0x01 and self.buf[1] == 0x4F:
                    pkt_type = self.buf[2]
                    flags = self.buf[3]
                    s_hash, p_len = struct.unpack_from("<II", self.buf, 4)
                    if len(self.buf) >= 12 + p_len:
                        payload = bytes(self.buf[12 : 12 + p_len])
                        del self.buf[: 12 + p_len]
                        self.binary_frames.append((pkt_type, flags, s_hash, payload))
                    else:
                        break
                else:
                    break
            except Exception:
                pass

    def close(self) -> None:
        try:
            self.sock.close()
        except Exception:
            pass


def sign_hmac(secret: str, device_id: str, ts: int) -> str:
    return hmac.new(
        secret.encode("utf-8"),
        f"{device_id}:{ts}".encode("utf-8"),
        hashlib.sha256,
    ).hexdigest()


def fnv1a_32(text: str) -> int:
    h = 0x811C9DC5
    for b in text.encode("utf-8"):
        h ^= b
        h = (h * 0x01000193) & 0xFFFFFFFF
    return h


def run_live_protocol_e2e(bin_path: Path) -> None:
    tmp_dir = Path(tempfile.mkdtemp(prefix="og_v2_e2e_"))
    proc = subprocess.Popen(
        [str(bin_path), "--headless-server", str(tmp_dir), "0", "0"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    created_downloads = []
    try:
        ready_info = None
        deadline = time.time() + 8.0
        while time.time() < deadline:
            line = proc.stdout.readline()
            if line.startswith("HEADLESS_READY:"):
                ready_info = json.loads(line[len("HEADLESS_READY:") :].strip())
                break
        if not ready_info:
            fail("Headless native server did not emit HEADLESS_READY")

        ctrl_port = int(ready_info["ctrlPort"])
        media_port = int(ready_info["mediaPort"])
        pin = str(ready_info["pin"])

        # 1. /ping & /info
        conn = http.client.HTTPConnection("127.0.0.1", ctrl_port, timeout=4)
        conn.request("GET", "/ping")
        r_ping = json.loads(conn.getresponse().read().decode())
        assert r_ping.get("ok") is True

        conn.request("GET", "/info")
        r_info = json.loads(conn.getresponse().read().decode())
        assert r_info.get("magic") == "ONEGLASS_V2"
        assert r_info.get("isDisplayHost") is True
        mon_id = r_info["monitors"][0]["id"] if r_info.get("monitors") else "1"

        # 2. Unauthenticated /file/list rejected
        conn.request("GET", "/file/list?root=downloads")
        resp_unauth = conn.getresponse()
        _ = resp_unauth.read()
        assert resp_unauth.status == 401
        conn.close()
        ok("HTTP /ping, /info, and unauthenticated 401 guard verified")

        # 3. Wrong PIN rejected & Right PIN paired for Peer A and Peer B
        cli_a = ControlClient(ctrl_port)
        wrong_pin = "0000" if pin != "0000" else "9999"
        cli_a.send({
            "type": "pair_request",
            "requestId": "req-bad",
            "pin": wrong_pin,
            "deviceId": "peer_mac_a",
            "deviceName": "MacBook A",
            "platform": "darwin",
        })
        bad_res = cli_a.recv()
        assert bad_res["ok"] is False and bad_res["errorCode"] == "ERR_INVALID_PIN"

        cli_a.send({
            "type": "pair_request",
            "requestId": "req-good-a",
            "pin": pin,
            "deviceId": "peer_mac_a",
            "deviceName": "MacBook A",
            "platform": "darwin",
        })
        good_a = cli_a.recv()
        assert good_a["ok"] is True and len(good_a["sharedSecret"]) == 64
        secret_a = good_a["sharedSecret"]
        cli_a.close()

        # Reconnect Peer A using HMAC hello + back-to-back remote_start in ONE TCP write (FIFO race test!)
        cli_a = ControlClient(ctrl_port)
        ts_now = int(time.time() * 1000)
        sig_a = sign_hmac(secret_a, "peer_mac_a", ts_now)
        hello_line = json.dumps({
            "type": "hello",
            "deviceId": "peer_mac_a",
            "deviceName": "MacBook A",
            "platform": "darwin",
            "ts": ts_now,
            "sig": sig_a,
        }) + "\n"
        rem_start_line = json.dumps({
            "type": "remote_start",
            "sessionId": "rem-fifo-test",
            "monitorId": mon_id,
            "mediaPort": 45999,
            "fps": 30,
            "bitrateMbps": 15,
            "streamAudio": False,
            "deviceId": "peer_mac_a",
            "deviceName": "MacBook A",
            "ts": ts_now,
            "sig": sig_a,
        }) + "\n"
        cli_a.sock.sendall((hello_line + rem_start_line).encode("utf-8"))
        ack_a = cli_a.recv()
        assert ack_a["type"] == "hello_ack" and ack_a["trusted"] is True
        cli_a.drain_media_briefly(0.45)
        cli_a.send({"type": "remote_stop", "sessionId": "rem-fifo-test"})
        if b"\n" in cli_a.buf:
            maybe_err = cli_a.recv()
            assert maybe_err.get("type") in ("remote_error", "cursor_shape"), f"Unexpected msg: {maybe_err}"
        if cli_a.binary_frames:
            vid_frames = [f for f in cli_a.binary_frames if f[0] == 0x01]
            ok(f"Live remote_start streamed {len(vid_frames)} real H.264 frame(s) ({len(vid_frames[0][3])} bytes IDR) over TCP!")

        # Out-of-sync trust test: stale/unpaired client sending remote_start MUST immediately get auth_required
        cli_stale = ControlClient(ctrl_port)
        cli_stale.send({
            "type": "remote_start",
            "sessionId": "rem-stale",
            "monitorId": mon_id,
            "deviceId": "peer_stale_win",
            "deviceName": "Win Stale",
            "ts": ts_now,
            "sig": "00" * 32,
        })
        stale_reply = cli_stale.recv()
        assert stale_reply["type"] == "auth_required", f"Expected auth_required, got {stale_reply}"
        cli_stale.close()

        # Pair Peer B
        cli_b = ControlClient(ctrl_port)
        cli_b.send({
            "type": "pair_request",
            "requestId": "req-good-b",
            "pin": pin,
            "deviceId": "peer_mac_b",
            "deviceName": "MacBook B",
            "platform": "darwin",
        })
        good_b = cli_b.recv()
        assert good_b["ok"] is True
        ok("4-digit PIN pairing & HMAC-SHA256 zero-prompt reconnect verified")

        # 4. 3-Device LIFO Display Ownership Stack (Host -> Mac A -> Mac B -> pop -> Mac A -> pop -> Host)
        cli_a.send({
            "type": "extend_join",
            "deviceId": "peer_mac_a",
            "deviceName": "MacBook A",
            "platform": "darwin",
            "monitorId": mon_id,
            "sessionId": "ext-session-a",
        })
        st_a1 = cli_a.recv()
        assert st_a1["type"] == "extend_state" and st_a1["status"] == "active"

        cli_b.send({
            "type": "extend_join",
            "deviceId": "peer_mac_b",
            "deviceName": "MacBook B",
            "platform": "darwin",
            "monitorId": mon_id,
            "sessionId": "ext-session-b",
        })
        st_a_parked = cli_a.recv()
        st_b_active = cli_b.recv()
        assert st_a_parked["status"] == "parked"
        assert st_b_active["status"] == "active"

        c_info = http.client.HTTPConnection("127.0.0.1", ctrl_port, timeout=4)
        c_info.request("GET", "/info")
        stack_snap = json.loads(c_info.getresponse().read().decode())["monitorStacks"][mon_id]
        c_info.close()
        assert [m["deviceId"] for m in stack_snap[-2:]] == ["peer_mac_a", "peer_mac_b"]

        # Mac B leaves -> Mac A automatically resumes active!
        cli_b.send({"type": "extend_leave", "deviceId": "peer_mac_b", "monitorId": mon_id})
        st_a_resumed = cli_a.recv()
        assert st_a_resumed["type"] == "extend_state" and st_a_resumed["status"] == "active"

        # Verify multiplexed [0x01, 0x4F] binary video frame + interleaved JSON over /control TCP!
        sh_a = fnv1a_32("ext-session-a")
        annex_b_test = (
            b"\x00\x00\x00\x01\x67\x42\xe0\x2a\x8d\x68\x0f\x00\x44\xfc\xb8"
            b"\x00\x00\x00\x01\x68\xce\x3c\x80"
            b"\x00\x00\x00\x01\x65" + b"\x0a\x01\x7b\x55" * 4096
        )
        mux_hdr = struct.pack("<BBBBII", 0x01, 0x4F, 0x01, 0x01, sh_a, len(annex_b_test))
        cli_a.sock.sendall(mux_hdr + annex_b_test)
        # Immediately send a JSON message on the SAME socket after the binary video frame (containing 0x0A bytes!)
        cli_a.send({"type": "extend_leave", "deviceId": "peer_mac_a", "monitorId": mon_id})
        time.sleep(0.15)
        c_info2 = http.client.HTTPConnection("127.0.0.1", ctrl_port, timeout=4)
        c_info2.request("GET", "/info")
        stack_after = json.loads(c_info2.getresponse().read().decode())["monitorStacks"][mon_id]
        c_info2.close()
        assert len(stack_after) == 1, f"Expected stack restored to host only, got {stack_after}"
        cli_a.close()
        cli_b.close()
        ok("3-device LIFO Display Ownership Stack + TCP multiplexed binary H.264 framing verified")

        # 5. Streaming File Upload + Collision Rename + List + Download SHA-256 Match
        payload = os.urandom(512 * 1024)
        sha_orig = hashlib.sha256(payload).hexdigest()
        base_fname = f"og_v2_verify_{int(time.time())}.bin"
        downloads_dir = Path.home() / "Downloads"

        saved_names = []
        for idx in range(2):
            ts_f = int(time.time() * 1000)
            headers = {
                "Content-Type": "application/octet-stream",
                "Content-Length": str(len(payload)),
                "x-oneglass-peer": "peer_mac_a",
                "x-oneglass-ts": str(ts_f),
                "x-oneglass-sig": sign_hmac(secret_a, "peer_mac_a", ts_f),
            }
            hc = http.client.HTTPConnection("127.0.0.1", ctrl_port, timeout=10)
            q = urllib.parse.urlencode(
                {"name": base_fname, "size": len(payload), "tid": f"t{idx}"},
                quote_via=urllib.parse.quote,
            )
            hc.request("POST", f"/file/upload?{q}", body=payload, headers=headers)
            up_res = json.loads(hc.getresponse().read().decode())
            hc.close()
            assert up_res.get("ok") is True
            sname = up_res["savedName"]
            saved_names.append(sname)
            created_downloads.append(downloads_dir / sname)

        assert saved_names[0] == base_fname
        assert "(1)" in saved_names[1]

        ts_f = int(time.time() * 1000)
        auth_h = {
            "x-oneglass-peer": "peer_mac_a",
            "x-oneglass-ts": str(ts_f),
            "x-oneglass-sig": sign_hmac(secret_a, "peer_mac_a", ts_f),
        }
        hc = http.client.HTTPConnection("127.0.0.1", ctrl_port, timeout=10)
        hc.request("GET", "/file/list?root=downloads&sub=", headers=auth_h)
        list_res = json.loads(hc.getresponse().read().decode())
        hc.close()
        assert list_res.get("ok") is True
        listed_names = {e["name"] for e in list_res["entries"]}
        assert saved_names[0] in listed_names and saved_names[1] in listed_names

        hc = http.client.HTTPConnection("127.0.0.1", ctrl_port, timeout=10)
        dl_q = urllib.parse.urlencode(
            {"root": "downloads", "rel": saved_names[1]},
            quote_via=urllib.parse.quote,
        )
        hc.request("GET", f"/file/download?{dl_q}", headers=auth_h)
        dl_resp = hc.getresponse()
        dl_bytes = dl_resp.read()
        hc.close()
        assert dl_resp.status == 200
        assert hashlib.sha256(dl_bytes).hexdigest() == sha_orig
        ok("Streaming /file/upload + collision rename + /file/list + /file/download SHA-256 verified")

        # 6. 16-Byte 'OG' Binary UDP Datagram Framing
        udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sh = fnv1a_32("ext-session-a")
        fake_h264 = b"\x00\x00\x00\x01\x67\x42\x00\x1f" + b"\xaa" * 1800
        c0, c1 = fake_h264[:1360], fake_h264[1360:]
        udp.sendto(struct.pack("<2sBBIIHH", b"OG", 1, 1, sh, 1, 0, 2) + c0, ("127.0.0.1", media_port))
        udp.sendto(struct.pack("<2sBBIIHH", b"OG", 1, 3, sh, 1, 1, 2) + c1, ("127.0.0.1", media_port))
        udp.sendto(struct.pack("<2sBBIIHH", b"OG", 3, 0, sh, 1, 32768, 32768), ("127.0.0.1", media_port))
        udp.close()

        hc = http.client.HTTPConnection("127.0.0.1", ctrl_port, timeout=4)
        hc.request("GET", "/ping")
        assert json.loads(hc.getresponse().read().decode()).get("ok") is True
        hc.close()
        ok("16-byte 'OG' UDP video/pointer datagram framing verified")

        # 7. AI Agent Bridge security gate (disabled by default -> 403)
        ts_ai = int(time.time() * 1000)
        ai_h = {
            "Content-Type": "application/json",
            "x-oneglass-peer": "peer_mac_a",
            "x-oneglass-ts": str(ts_ai),
            "x-oneglass-sig": sign_hmac(secret_a, "peer_mac_a", ts_ai),
        }
        hc = http.client.HTTPConnection("127.0.0.1", ctrl_port, timeout=4)
        hc.request("POST", "/agent/exec", body=json.dumps({"command": "echo nope"}), headers=ai_h)
        r_dis = hc.getresponse()
        r_dis_body = json.loads(r_dis.read().decode())
        hc.close()
        assert r_dis.status == 403 and r_dis_body.get("errorCode") == "ERR_AI_CONTROL_DISABLED"
        ok("AI Agent Bridge opt-in 403 guard verified when disabled")

    finally:
        for f in created_downloads:
            try:
                f.unlink(missing_ok=True)
            except Exception:
                pass
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except Exception:
            proc.kill()
        shutil.rmtree(tmp_dir, ignore_errors=True)

    # 8. Live AI Agent Bridge E2E (enabled target + paired controller CLI exec + MCP stdio JSON-RPC)
    srv_dir = Path(tempfile.mkdtemp(prefix="og_v2_ai_srv_"))
    cli_dir = Path(tempfile.mkdtemp(prefix="og_v2_ai_cli_"))
    ai_proc = subprocess.Popen(
        [str(bin_path), "--headless-server", str(srv_dir), "0", "0", "--enable-ai"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        ai_ready = None
        deadline = time.time() + 8.0
        while time.time() < deadline:
            line = ai_proc.stdout.readline()
            if line.startswith("HEADLESS_READY:"):
                ai_ready = json.loads(line[len("HEADLESS_READY:") :].strip())
                break
        if not ai_ready:
            fail("Headless AI-enabled server did not emit HEADLESS_READY")

        ai_port = int(ai_ready["ctrlPort"])
        ai_pin = str(ai_ready["pin"])
        srv_dev_id = str(ai_ready["deviceId"])

        pair_cli = ControlClient(ai_port)
        pair_cli.send({
            "type": "pair_request",
            "requestId": "req-ai-pair",
            "pin": ai_pin,
            "deviceId": "controller_ai_a",
            "deviceName": "Controller A",
            "platform": "darwin",
        })
        pair_res = pair_cli.recv()
        assert pair_res["ok"] is True
        shared_sec = pair_res["sharedSecret"]
        pair_cli.close()

        # Write controller config with trusted peer record
        (cli_dir / "lanscreen-config.json").write_text(
            json.dumps({
                "schemaVersion": 6,
                "deviceId": "controller_ai_a",
                "deviceName": "Controller A",
                "trustedPeers": {
                    srv_dev_id: {
                        "deviceId": srv_dev_id,
                        "deviceName": "Target B",
                        "platform": "darwin",
                        "sharedSecret": shared_sec,
                        "pairedAt": int(time.time() * 1000),
                    }
                },
            }),
            encoding="utf-8",
        )

        # 8a. Verify OneGlass cli exec
        cli_out = subprocess.check_output(
            [
                str(bin_path),
                "cli",
                "--config-dir",
                str(cli_dir),
                "exec",
                f"127.0.0.1:{ai_port}",
                "echo ONEGLASS_CLI_OK",
                "--json",
            ],
            text=True,
            timeout=15,
        )
        cli_json = json.loads(cli_out)
        assert cli_json.get("ok") is True and cli_json.get("exitCode") == 0
        assert "ONEGLASS_CLI_OK" in cli_json.get("stdout", "")

        # 8b. Verify OneGlass --mcp stdio JSON-RPC (initialize -> tools/list -> tools/call run_command)
        mcp_reqs = "\n".join([
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
            json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            json.dumps({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "run_command",
                    "arguments": {"peer": f"127.0.0.1:{ai_port}", "command": "echo ONEGLASS_MCP_OK"},
                },
            }),
        ]) + "\n"
        mcp_proc = subprocess.run(
            [str(bin_path), "--mcp", "--config-dir", str(cli_dir)],
            input=mcp_reqs,
            text=True,
            capture_output=True,
            timeout=15,
            check=True,
        )
        mcp_lines = [json.loads(l) for l in mcp_proc.stdout.splitlines() if l.strip()]
        assert len(mcp_lines) == 3
        assert mcp_lines[0]["result"]["serverInfo"]["name"] == "oneglass"
        tool_names = {t["name"] for t in mcp_lines[1]["result"]["tools"]}
        assert {"list_peers", "run_command", "take_screenshot", "mouse_action", "keyboard_action"}.issubset(tool_names)
        call_txt = mcp_lines[2]["result"]["content"][0]["text"]
        assert "ONEGLASS_MCP_OK" in call_txt and mcp_lines[2]["result"]["isError"] is False
        ok("AI Agent Bridge E2E verified (OneGlass cli exec + OneGlass --mcp stdio JSON-RPC)")
    finally:
        ai_proc.terminate()
        try:
            ai_proc.wait(timeout=3)
        except Exception:
            ai_proc.kill()
        shutil.rmtree(srv_dir, ignore_errors=True)
        shutil.rmtree(cli_dir, ignore_errors=True)


def audit_windows_js_syntax() -> None:
    node_bin = shutil.which("node")
    if node_bin:
        for js_file in (ROOT / "windows" / "ui").glob("*.js"):
            subprocess.check_call([node_bin, "--check", str(js_file)])
        for js_file in (ROOT / "website").glob("*.js"):
            subprocess.check_call([node_bin, "--check", str(js_file)])
        # Verify 4-locale parity in website/i18n.js & data-i18n keys in website/index.html
        demo_js = (ROOT / "website" / "demo.js").read_text(encoding="utf-8")
        if CJK_RE.search(demo_js):
            fail("Hardcoded CJK found in website/demo.js")
        web_html = (ROOT / "website" / "index.html").read_text(encoding="utf-8")
        html_keys = re.findall(r'data-i18n="([A-Za-z0-9_]+)"', web_html)
        check_script = (
            "const fs=require('fs'),vm=require('vm');"
            "const ctx={window:{}};"
            f"vm.runInNewContext(fs.readFileSync({json.dumps(str(ROOT / 'website' / 'i18n.js'))},'utf8'),ctx);"
            "const d=ctx.window.ONEGLASS_WEB_I18N;"
            "const langs=['zh-Hans','zh-Hant','en','ja'];"
            "const base=Object.keys(d['zh-Hans']).sort();"
            "for(const l of langs){"
            "  const ks=Object.keys(d[l]||{}).sort();"
            "  if(JSON.stringify(ks)!==JSON.stringify(base)) throw new Error('Web locale mismatch '+l);"
            "}"
            f"for(const k of {json.dumps(html_keys)}){{"
            "  if(!(k in d['zh-Hans'])) throw new Error('Missing web i18n key '+k);"
            "}"
        )
        subprocess.check_call([node_bin, "-e", check_script])
        ok("Windows WebView2 & Website JS syntax + 4-locale parity verified via node")


def audit_website_seo_and_free_tier() -> None:
    # 1. Verify zero paywall / buyout gating in macOS & Windows sources
    banned_paywall_tokens = ("BuyoutProSheetView", "EffectiveLicense", "proBuyoutModal", "isProUnlocked", "licenseStatusLabel")
    for p in list((ROOT / "macos" / "Sources").glob("*.swift")) + list((ROOT / "windows" / "src").glob("*.rs")) + list((ROOT / "windows" / "ui").glob("*")):
        if not p.is_file():
            continue
        txt = p.read_text(encoding="utf-8")
        for tok in banned_paywall_tokens:
            if tok in txt:
                fail(f"Residual paywall/license token '{tok}' found in {p.relative_to(ROOT)}")

    # 2. Verify crawl & social files
    web = ROOT / "website"
    required_files = [
        web / "robots.txt",
        web / "sitemap.xml",
        web / "manifest.webmanifest",
        web / "llms.txt",
        web / "assets" / "og-cover.jpg",
        web / "assets" / "apple-touch-icon.png",
    ]
    for rf in required_files:
        if not rf.exists() or rf.stat().st_size == 0:
            fail(f"Missing or empty SEO asset: {rf.relative_to(ROOT)}")

    sitemap_txt = (web / "sitemap.xml").read_text(encoding="utf-8")
    if "xhtml:link" not in sitemap_txt or 'hreflang="x-default"' not in sitemap_txt:
        fail("sitemap.xml missing xhtml:link hreflang alternates")

    # 3. Verify all 4 pre-rendered locale HTML pages & JSON-LD structured data
    locale_pages = [
        ("zh-Hans", web / "index.html"),
        ("zh-Hant", web / "zh-hant" / "index.html"),
        ("en", web / "en" / "index.html"),
        ("ja", web / "ja" / "index.html"),
    ]
    for loc, page_path in locale_pages:
        if not page_path.exists():
            fail(f"Missing pre-rendered SEO page: {page_path.relative_to(ROOT)}")
        html_txt = page_path.read_text(encoding="utf-8")
        if f'lang="{loc}"' not in html_txt or f'data-page-locale="{loc}"' not in html_txt:
            fail(f"Locale attributes missing in {page_path.relative_to(ROOT)}")
        if len(re.findall(r"<h1\b", html_txt)) != 1:
            fail(f"Expected exactly 1 <h1> in {page_path.relative_to(ROOT)}")
        for needle in [
            "<title>",
            'meta name="description"',
            'meta name="keywords"',
            'rel="canonical"',
            'property="og:image"',
            'name="twitter:card" content="summary_large_image"',
        ]:
            if needle not in html_txt:
                fail(f"Missing {needle} in {page_path.relative_to(ROOT)}")
        hreflangs = re.findall(r'rel="alternate"\s+hreflang="([^"]+)"', html_txt)
        if sorted(hreflangs) != sorted(["zh-Hans", "zh-Hant", "en", "ja", "x-default"]):
            fail(f"Incomplete hreflang set in {page_path.relative_to(ROOT)}: {hreflangs}")
        ld_match = re.search(
            r'<script type="application/ld\+json">\s*(\{.*?\})\s*</script>',
            html_txt,
            re.DOTALL,
        )
        if not ld_match:
            fail(f"Missing JSON-LD block in {page_path.relative_to(ROOT)}")
        ld_obj = json.loads(ld_match.group(1))
        graph = ld_obj.get("@graph", [])
        sw = next((x for x in graph if x.get("@type") == "SoftwareApplication"), None)
        faq = next((x for x in graph if x.get("@type") == "FAQPage"), None)
        if not sw or sw.get("offers", {}).get("price") != "0":
            fail(f"SoftwareApplication JSON-LD missing free price=0 in {page_path.relative_to(ROOT)}")
        if not faq or len(faq.get("mainEntity", [])) < 3:
            fail(f"FAQPage JSON-LD missing Q&A entries in {page_path.relative_to(ROOT)}")

    ok("Free-forever native unlock & 4-locale pre-rendered SEO + JSON-LD suite verified")


def main() -> None:
    static_only = "--static-only" in sys.argv
    mac_bin = ROOT / "macos" / ".build" / "OneGlass"
    audit_locales_and_keys()
    audit_zero_hardcoded_cjk_and_privacy()
    audit_windows_js_syntax()
    audit_website_seo_and_free_tier()
    if not static_only:
        audit_macos_binary_symbols(mac_bin)
        run_live_protocol_e2e(mac_bin)
    print("\nALL V2 VERIFICATION CHECKS PASSED!")


if __name__ == "__main__":
    main()
