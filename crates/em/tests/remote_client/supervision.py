"""Disposable real CLI, launcher, host processes, Unix callbacks and managed TLS room."""
import http.client
import json
import os
from pathlib import Path
import select
import socket
import sqlite3
import subprocess
import sys
import time


def check(exe, env, port, ctx, origin, inc, setup, invoke):

    setup(2, "worker", "agent")
    token = "launch-private-fixture"
    base = ("--server", "lab")

    def post(method, params, auth="setup", endpoint="rpc", denied=False):
        conn = http.client.HTTPSConnection("localhost", int(port), context=ctx, timeout=5)
        data = dict(v="em/0.3", id=1, method=method, params=params) if method else params
        conn.request("POST", "/v0.3/rooms/room_A/" + endpoint, json.dumps(data),
                     {"Authorization": "Bearer " + auth, "Content-Type": "application/json",
                      "X-EM-Incarnation": inc})
        reply = conn.getresponse()
        body = reply.read()
        conn.close()
        if denied:
            assert reply.status == 403 or (reply.status == 200 and "error" in json.loads(body)), body
            return
        assert reply.status == 200, (reply.status, body)
        if method:
            response = json.loads(body)
            assert "result" in response, response
            return response["result"]
        return json.loads(body)

    post(None, dict(action="register", name="lead", mode="agent", operation_id="op_000000000001"),
         "sender-fixture", "participants")
    def grant(i, names):
        post(None, dict(action="grants", name="worker", allow_tasks_from=names, operation_id=f"op_{i:012d}"),
             "setup", "participants")
    grant(4, ["lead"])
    lead = post("session.open", dict(name="lead", operation_id="op_000000000010", tasks_from=[]), "sender-fixture")
    lead = {k: lead[k] for k in ("session_id", "lease_id", "lease_epoch")}
    invoke(token, "connect", "lab", "--url", origin, "--ca", "root.der", "--room", "room_A",
           "--incarnation", inc, "--mode", "agent", "--name", "worker", "--host-slot", "laptop")
    state = Path(".em-remote")
    db = state / (json.loads((state / "profile-lab.json").read_text())["binding"] + ".sqlite")

    def launch(*args):
        return invoke(token, *base, "run", *args, watch=True)

    def finish(proc, ok=True):
        out, err = proc.communicate(timeout=20)
        assert token.encode() not in out + err
        assert (proc.returncode == 0) == ok, (proc.returncode, out, err)
        return out

    def inspect():
        with sqlite3.connect(db) as conn:
            phase, raw, epoch, fence = conn.execute("SELECT phase,payload,epoch,fence FROM launch").fetchone()
            return phase, json.loads(raw), epoch, json.loads(fence) if fence else None

    if "EM_RECONNECT_TEST" in os.environ:
        deadlines(token, invoke, inc, env, post, finish, port)
        return
    # A vanished parent closes the pipe. Even a positive byte from a
    # different parent cannot release the child into the host program.
    for parent, release in [(os.getpid(), b""), (0, b"\x01")]:
        r, w = os.pipe()
        os.write(w, release)
        os.close(w)
        try:
            result = subprocess.run([exe, "--remote-gate", str(r), str(parent), ".",
                                     sys.executable, "-c", "open('gate-released','w').close()"],
                                    pass_fds=(r,), env=env, timeout=4, capture_output=True)
            assert result.returncode and not Path("gate-released").exists()
        finally:
            os.close(r)

    def task_send(denied):
        return post("message.send", dict(**lead, kind="task", to=["worker"],
                    id="msg_000000000001", parts=[dict(type="text", text="check the fixture")]),
                    "sender-fixture", denied=denied)
    # A pre-existing grant is insufficient without an explicit task list.
    for flags in [(), ("--tasks-from", "")]:
        p = launch("mcp", *flags, "--", sys.executable, "-c",
                   "import time, pathlib; print('up', flush=True)\n"
                   "for _ in range(500):\n"
                   " if pathlib.Path('done').exists(): break\n"
                   " time.sleep(.01)")
        assert select.select([p.stdout], [], [], 6)[0] and p.stdout.readline() == b"up\n"
        assert inspect()[1]["tasks_from"] == []
        task_send(True)
        Path("done").touch()
        finish(p)
        Path("done").unlink()
    phase, params, epoch, _ = inspect()
    assert phase == "Ended" and params["tasks_from"] == []
    finish(launch("mcp", "--", "/missing-fixture-host"), False)
    assert inspect()[0] == "Ended"
    for bad in [("--name", "other"), ("--resume",), ("--tasks-from", "lead,lead")]:
        finish(launch("claude", *bad), False)
    # Losing the local ack after the server has committed must keep the
    # exact stop key and fence for the next authenticated process.
    with sqlite3.connect(db) as c:
        c.execute("CREATE TRIGGER stop_loss BEFORE UPDATE ON launch WHEN NEW.phase='Ended' BEGIN SELECT RAISE(FAIL,'cut'); END")
    finish(launch("mcp", "--", "/usr/bin/true"), False)
    assert inspect()[0] == "Stopping"
    with sqlite3.connect(db) as c:
        stop = c.execute("SELECT stop FROM launch").fetchone()
        c.execute("DROP TRIGGER stop_loss")
    finish(invoke(token,*base, "stop", watch=True))
    assert inspect()[0] == "Ended"
    with sqlite3.connect(db) as c:
        assert c.execute("SELECT stop FROM launch").fetchone() == stop
    print("C14 gated open and exec failure settled, C18 lost stop replayed", flush=True)

    # Timestamp immediately before host exit. Process completion also includes
    # the stop receipt, its durable commit, child reap and socket cleanup.
    # Keep the eight callback slots busy across the first exit.
    busy = """import json, socket
sockets = []
for i in range(8):
    c = socket.socket(socket.AF_UNIX)
    c.connect(os.path.join(os.environ['EM_REMOTE_BRIDGE'], 'broker.sock'))
    sockets.append(c)
sockets[0].sendall(json.dumps(dict(v='em/0.3', id=1, method='delivery.wait', params=dict(seconds=30))).encode()+bytes([10]))
time.sleep(.05)
"""
    times = []
    samples = int(os.environ.get("EM_STOP_SAMPLES", "3"))
    for n in range(samples):
        mode = ["os._exit(0)", "os._exit(7)", "os.kill(os.getpid(), 15)"][n % 3]
        body = "import time, os\n" + (busy if n == 0 else "") + "print(time.monotonic_ns(),flush=True); " + mode
        started = int(finish(launch("mcp", "--", sys.executable, "-c", body), n % 3 == 0))
        times.append((time.monotonic_ns()-started)/1e6)
        assert inspect()[0] == "Ended"
    times.sort()
    print(f"C18 {sum(t < 1000 for t in times)}/{samples} under 1s, p95 {times[(samples*95-1)//100]:.2f} ms, max {times[-1]:.2f} ms", flush=True)
    assert times[-1] < 1000
    worker = Path(__file__).resolve().with_name("worker.py")
    env["PATH"] = os.getcwd() + os.pathsep + env["PATH"]
    Path("claude").symlink_to(worker)
    env["WORKER_EM"] = exe
    env["WORKER_TEST"] = "task"
    p = launch("claude", "--tasks-from", "lead")
    def read():
        assert select.select([p.stdout], [], [], 10)[0]
        line = p.stdout.readline()
        assert line, p.stderr.read()
        return line.decode().strip()
    home = read()
    assert inspect()[1]["tasks_from"] == ["lead"]
    assert invoke(token, *base, "status", "--json")["pending"] == {"unavailable": "busy"}
    # A sibling cannot use even the same read that the descendant used.
    with socket.socket(socket.AF_UNIX) as c:
        c.settimeout(4)
        c.connect(str(Path(home, "broker.sock")))
        try:
            req = dict(v="em/0.3", id=1, method="participants.list", params={})
            c.sendall(json.dumps(req).encode() + b"\n")
            assert not c.recv(1)
        except (BrokenPipeError, ConnectionResetError):
            pass
    result = subprocess.run([exe, "--remote-bridge", home, "begin", "op_000000000000"], env=env, timeout=4,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    assert result.returncode
    finish(launch("mcp", "--", "/usr/bin/true"), False)
    grant(5, [])
    task_send(True)
    grant(6, ["lead"])
    task_send(True)
    # Let the first host finish without accepting any work.
    Path("close.ready").touch()
    finish(p)
    Path("close.ready").unlink()
    p = launch("claude","--tasks-from","lead")
    home = read()
    task = task_send(False)
    Path("task.ready").write_text(task["id"])
    action = read()
    assert action.startswith("op_"), action
    assert Path("effect").read_text() == "x"
    _, _, previous, fence = inspect()
    post(None, {"operation_id": "op_000000000021"}, "evict-fixture",
         "sessions/" + fence["session_id"] + "/evict")
    finish(p, False)
    assert inspect()[0] == "Stale", inspect()
    pending = invoke(token,*base, "pending")
    assert pending[0]["phase"] == "Stale" and any(x.get("action")==action for x in pending)
    finish(launch("mcp", "--", "/usr/bin/true"), False)
    assert inspect()[0] == "Stale"
    print("C15, C16, C19, C20, C21 gated callbacks, stale heartbeat, one start", flush=True)

    def append(ok=True):
        note, writer = os.pipe()
        cred, send = os.pipe()
        for f, data in [(writer, b"Finished after eviction"), (send, token.encode())]:
            os.write(f, data)
            os.close(f)
        result = subprocess.run([exe, *base, "reconcile", action, "--note-fd", str(note),
                                 "--credential-fd", str(cred)], pass_fds=(note, cred), env=env, timeout=10,
                                capture_output=True)
        os.close(note)
        os.close(cred)
        if not ok:
            assert result.returncode != 0
            return
        assert result.returncode == 0, result.stderr
        return json.loads(result.stdout)["note_id"]
    with sqlite3.connect(db) as c:
        c.execute("CREATE TRIGGER lost_note BEFORE UPDATE ON notes WHEN NEW.phase='Recorded' BEGIN SELECT RAISE(FAIL,'cut'); END")
    append(False)
    with sqlite3.connect(db) as c:
        key = c.execute("SELECT id FROM notes WHERE phase='MayHaveSent'").fetchone()[0]
        c.execute("DROP TRIGGER lost_note")
    assert append() == append()
    with sqlite3.connect(db) as c:
        assert c.execute("SELECT id FROM notes").fetchone()[0] == key
    with sqlite3.connect(db) as conn:
        assert conn.execute("SELECT count(*) FROM notes WHERE phase='Recorded' AND id!=action").fetchone()[0] == 1
    env["WORKER_TEST"] = "check"
    finish(launch("claude", "--replace", "--tasks-from", "lead"))
    assert inspect()[2] > previous and Path("effect").read_text() == "x"
    assert not Path(home).exists()
    # A missing bridge must not turn a previously consumed grant into a local begin.
    result = subprocess.run([exe, "--remote-bridge", home, "begin", action], env=env,
                            timeout=4, capture_output=True)
    assert result.returncode and not Path(home).exists()
    for f in state.iterdir():
        assert token.encode() not in f.read_bytes()
    print("C22 late observation and check-first replacement", flush=True)

    lost_open(exe, env, ctx, port, inc, token, invoke, finish)


def lost_open(exe, env, ctx, port, inc, token, invoke, finish):
    """Drop a committed open response while the local gate dies."""
    from http.server import HTTPServer, BaseHTTPRequestHandler
    import signal
    import threading
    import ssl

    sent = []

    class Drop(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def forward(self):
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            headers = {k: self.headers[k] for k in ["Authorization", "X-EM-Incarnation", "Content-Type"]
                       if k in self.headers}
            rpc = json.loads(body) if body else {}
            conn = http.client.HTTPSConnection("localhost", int(port), context=ctx, timeout=5)
            conn.request(self.command, self.path, body, headers)
            reply = conn.getresponse()
            data = reply.read()
            conn.close()
            if rpc.get("method") == "session.open":
                assert "result" in json.loads(data)
                with sqlite3.connect(db) as c:
                    pid, phase = c.execute("SELECT pid,phase FROM launch").fetchone()
                assert phase == "MayHaveSent" and os.getpgid(pid) == pid
                sent.append(rpc["params"])
                os.kill(pid, signal.SIGKILL)
                return
            self.send_response(reply.status)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        do_GET = do_POST = forward

    with HTTPServer(("127.0.0.1", 0), Drop) as proxy:
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.minimum_version = ssl.TLSVersion.TLSv1_3
        tls.load_cert_chain("server.pem", "server.key")
        proxy.socket = tls.wrap_socket(proxy.socket, server_side=True)
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        try:
            url = "https://localhost:" + str(proxy.server_port)
            invoke(token, "connect", "lost", "--url", url, "--ca", "root.der", "--room", "room_A",
                   "--incarnation", inc, "--mode", "agent", "--name", "worker", "--host-slot", "laptop")
            db = Path(".em-remote", json.loads(Path(".em-remote/profile-lost.json").read_text())["binding"] + ".sqlite")
            for _ in range(2):
                p = invoke(token, "--server", "lost", "run", "mcp", "--",
                           sys.executable, "-c", "open('executed','w').close()", watch=True)
                finish(p, False)
                assert not Path("executed").exists()
                assert invoke(token, "--server", "lost", "pending")[0]["phase"] == "MayHaveSent"
            assert len(sent) == 1 and sent[0]["tasks_from"] == []
            print("C14 committed open with lost reply and dead child held across restart", flush=True)
        finally:
            proxy.shutdown()

def deadlines(token, invoke, inc, env, post, finish, port):
    import socket
    import socketserver
    import threading
    clock = Path(os.environ["EM_TEST_CLOCK"])
    online = threading.Event()
    online.set()
    streams = set()
    lock = threading.Lock()

    class Relay(socketserver.BaseRequestHandler):
        # Pass the encrypted stream through unchanged. Closing the stream
        # during a partition exercises the production reconnect loop.
        def handle(self):
            with lock:
                if not online.is_set():
                    return
                streams.add(self.request)
            try:
                with socket.create_connection(("127.0.0.1", int(port)), timeout=3) as upstream:
                    pair = [upstream, self.request]
                    while True:
                        ready, _, _ = select.select(pair, [], [], 10)
                        for sock in ready:
                            data = sock.recv(65536)
                            if not data:
                                return
                            pair[1 - pair.index(sock)].sendall(data)
            except OSError:
                pass
            finally:
                with lock:
                    streams.discard(self.request)

    def partition():
        with lock:
            online.clear()
            for sock in streams:
                try:
                    sock.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass

    def presence():
        participants = post("participants.list", {})
        return next(row["remote"]["presence"] for row in participants if row["name"] == "worker")

    def step(ms, expected):
        tmp = clock.with_suffix(".next")
        tmp.write_text(f"1700000000000 {10000+ms} 10000 1\n")
        tmp.replace(clock)
        limit = time.monotonic()+3
        while (actual := presence()) != expected:
            assert time.monotonic() < limit, (ms,actual,expected)

    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Relay) as relay:
        relay.daemon_threads = True
        threading.Thread(target=relay.serve_forever, daemon=True).start()
        url = "https://localhost:" + str(relay.server_address[1])
        invoke(token, "connect", "lease", "--url", url, "--ca", "root.der", "--room", "room_A",
               "--incarnation", inc, "--mode", "agent", "--name", "worker", "--host-slot", "clock")
        db = Path(".em-remote", json.loads(Path(".em-remote/profile-lease.json").read_text())["binding"] + ".sqlite")
        def row():
            with sqlite3.connect(db) as c:
                return c.execute("SELECT phase,epoch,fence,cursor FROM launch").fetchone()

        p = invoke(token, "--server", "lease", "run", "mcp", "--", sys.executable,
                   "-c", "import time; print('started',flush=True);time.sleep(20)", watch=True)
        try:
            assert select.select([p.stdout], [], [], 6)[0] and p.stdout.readline() == b"started\n"
            before = row()
            partition()
            step(19999, "online")
            step(20000, "disconnected")
            step(299999, "disconnected")
            online.set()
            step(299999, "online")
            limit = time.monotonic()+4
            while row()[3] == before[3]:
                assert time.monotonic() < limit
                time.sleep(.01)
            assert row()[:3] == before[:3]
            partition()
            step(299999+300000, "ended")
            online.set()
            finish(p, False)
            assert row()[0] == "Stale" and row()[1] == before[1]
            print("C17/C19 exact deadlines, same-fence reconnect and stale confirmation", flush=True)
        finally:
            if p.poll() is None:
                p.terminate()
                p.wait(timeout=8)
            relay.shutdown()
