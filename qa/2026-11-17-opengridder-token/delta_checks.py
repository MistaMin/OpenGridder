#!/usr/bin/env python3
"""Delta QA against the RELEASE og-server binary: token, MIDI cap, idle sockets, chain-sandbox cap.

usage: delta_checks.py /path/to/og-server
Runs the server with a throwaway HOME so the user's real token file is never touched.
"""
import os, signal, socket, struct, subprocess, sys, tempfile, time

BIN = sys.argv[1]
HOME = tempfile.mkdtemp(prefix="og-qa-home-")
TOKEN_FILE = os.path.join(HOME, "Library/Application Support/OpenGridder/token")
ENV = dict(os.environ, HOME=HOME)
ENV.pop("OG_TOKEN", None)
results = []


def check(name, ok, detail=""):
    results.append(ok)
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}", flush=True)


def handshake_bytes(token):
    b = bytearray(64)
    struct.pack_into("<iiii", b, 0, 13, 2, 2, 0)
    struct.pack_into("<d", b, 16, 48000.0)
    struct.pack_into("<i", b, 24, 512)
    struct.pack_into("<Q", b, 32, 1)
    struct.pack_into("<Q", b, 48, 2**64 - 1)
    struct.pack_into("<Q", b, 56, token)
    return bytes(b)


def recv_n(s, n, timeout):
    s.settimeout(timeout)
    out = b""
    try:
        while len(out) < n:
            d = s.recv(n - len(out))
            if not d:
                break
            out += d
    except socket.timeout:
        pass
    return out


def hs(port, token, timeout=4):
    s = socket.create_connection(("127.0.0.1", port), 3)
    s.sendall(handshake_bytes(token))
    ans = recv_n(s, 36, timeout)
    return s, ans


def wait_listen(port, secs=20):
    end = time.time() + secs
    while time.time() < end:
        try:
            socket.create_connection(("127.0.0.1", port), 0.3).close()
            return True
        except OSError:
            time.sleep(0.1)
    return False


def start(*args):
    return subprocess.Popen([BIN, *args], env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def read_token():
    return int(open(TOKEN_FILE).read().strip(), 16)


# ---- main server (55056 + 9) ------------------------------------------------
PORT = 55056 + 9
srv = start("--id", "9", "--no-scan")
try:
    check("server listens", wait_listen(PORT))
    time.sleep(1)  # main thread finishes startup, serve_clients begins
    check("token file created", os.path.isfile(TOKEN_FILE))
    mode = oct(os.stat(TOKEN_FILE).st_mode & 0o777)
    check("token file mode is 0600", mode == "0o600", mode)
    tok = read_token()
    check("token is non-zero 64-bit", 0 < tok < 2**64, f"{tok:016x}")

    s, a = hs(PORT, tok)
    ver, flags, wport = struct.unpack_from("<iIi", a, 0) if len(a) == 36 else (0, 0, 0)
    check("right token is answered (v13, flags 0, worker port)", len(a) == 36 and ver == 13 and flags == 0 and 0 < wport < 65536, f"len={len(a)} port={wport}")
    s.close()
    for label, bad in (("wrong token", tok ^ 1), ("zero token", 0), ("max token", 2**64 - 1)):
        s, a = hs(PORT, bad)
        check(f"{label} is dropped without an answer", a == b"", f"got {len(a)} bytes")
        s.close()

    # MIDI cap on the audio socket
    s, a = hs(PORT, tok)
    wport = struct.unpack_from("<i", a, 8)[0]
    socks = []
    for _ in range(4):
        socks.append(socket.create_connection(("127.0.0.1", wport), 3))
    audio = socks[2]

    def audio_header(midi_events):
        h = bytearray(40)
        struct.pack_into("<iiiii", h, 0, 2, 64, 2, 64, midi_events)
        return bytes(h)

    ctrl = audio_header(0) + bytes(2 * 64 * 4) + bytes(48)
    audio.sendall(ctrl)
    reply = recv_n(audio, 16 + 2 * 64 * 4, 5)
    check("control: a valid block (0 MIDI events) is answered", len(reply) == 16 + 2 * 64 * 4, f"{len(reply)} bytes")
    audio.sendall(audio_header(5000))
    # A server that accepted the count would keep reading 64 KB events into memory, so every
    # send would complete. One that rejected the block stops reading and the kernel buffer fills.
    chunk = struct.pack("<ii", 0, 65536) + bytes(65536)
    audio.settimeout(2)
    sent, flood = 0, 64 * 1024 * 1024
    try:
        while sent < flood:
            audio.sendall(chunk)
            sent += len(chunk)
    except (socket.timeout, OSError):
        pass
    check("5000 MIDI events: server stops reading (flood of 64 MB blocks)", sent < flood // 4, f"accepted {sent / 1e6:.1f} MB before the send blocked")
    for x in socks + [s]:
        x.close()

    # idle sockets do not stall the next client
    idle = [socket.create_connection(("127.0.0.1", PORT), 3) for _ in range(20)]
    t0 = time.time()
    s, a = hs(PORT, tok, timeout=1.5)
    dt = time.time() - t0
    check("client answered while 20 idle sockets are open", len(a) == 36 and dt < 0.5, f"{dt * 1000:.0f} ms")
    s.close()
    for x in idle:
        x.close()
finally:
    srv.terminate()
    srv.wait(5)

# ---- token persists across a restart ----------------------------------------
tok_before = read_token()
srv = start("--id", "9", "--no-scan")
try:
    wait_listen(PORT)
    time.sleep(1)
    check("token unchanged after restart", read_token() == tok_before)
    s, a = hs(PORT, tok_before)
    check("old token still accepted after restart", len(a) == 36)
    s.close()
finally:
    srv.terminate()
    srv.wait(5)

# ---- OG_TOKEN overrides the file for a client --------------------------------
# (client side is covered by og-protocol; here: server also honours OG_TOKEN)
alt = 0x0123456789ABCDEF
env2 = dict(ENV, OG_TOKEN=f"{alt:016x}")
srv = subprocess.Popen([BIN, "--id", "9", "--no-scan"], env=env2, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
try:
    wait_listen(PORT)
    time.sleep(1)
    s, a = hs(PORT, alt)
    check("OG_TOKEN is the server's token when set", len(a) == 36)
    s.close()
    s, a = hs(PORT, tok_before)
    check("file token refused while OG_TOKEN is set", a == b"")
    s.close()
finally:
    srv.terminate()
    srv.wait(5)

# ---- chain sandbox: child cap and reaping ------------------------------------
CPORT = 55056 + 20
srv = start("--sandbox", "chain", "--port", str(CPORT))
try:
    check("chain sandbox listens", wait_listen(CPORT))
    tok = read_token()
    held, answered = [], 0
    for _ in range(20):
        s, a = hs(CPORT, tok, timeout=8)
        held.append(s)
        answered += len(a) == 36
    kids = subprocess.run(["pgrep", "-f", "sandbox-chain-child"], capture_output=True, text=True).stdout.split()
    check("at most 16 (+ a small race margin) chain children answered", answered <= 18, f"answered {answered} of 20, {len(kids)} children alive")
    check("the cap did refuse some handshakes", answered < 20, f"answered {answered} of 20")
    for x in held:
        x.close()
    subprocess.run(["pkill", "-f", "sandbox-chain-child"])
    time.sleep(1)
    s, a = hs(CPORT, tok, timeout=8)
    check("after the children exit, a new client is answered (reaped)", len(a) == 36)
    s.close()
    zombies = subprocess.run("ps -axo stat,command | grep '[s]andbox-chain-child' | grep -c '^Z'", shell=True, capture_output=True, text=True).stdout.strip()
    check("no zombie chain children left", zombies in ("0", ""), f"zombies={zombies}")
finally:
    subprocess.run(["pkill", "-f", "sandbox-chain-child"])
    srv.terminate()
    srv.wait(5)

print(f"\n{sum(results)}/{len(results)} checks passed")
sys.exit(0 if all(results) else 1)
