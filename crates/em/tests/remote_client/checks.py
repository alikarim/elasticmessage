"""Negative TLS fixtures and deliberately interrupted local history exchanges."""
import contextlib
from hashlib import sha256
from http.client import HTTPSConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import socket
import ssl
import threading


def bad_certificates(openssl, invoke, inc):
    Path("index").touch()
    Path("serial").write_text("45\n")
    Path("signer.cnf").write_text("""[ca]
default_ca = issuer
[issuer]
database = index
serial = serial
new_certs_dir = .
certificate = ca.pem
private_key = ca.key
default_md = sha256
policy = subject
[subject]
commonName = supplied
""")
    openssl("ca", "-batch", "-config", "signer.cnf", "-in", "server.csr", "-out", "old.pem",
            "-startdate", "20000101000000Z", "-enddate", "20010101000000Z", "-extfile", "extensions", "-notext")
    openssl("req", "-x509", "-new", "-nodes", "-newkey", "rsa:2048", "-keyout", "other.key",
            "-out", "other.der", "-outform", "DER", "-days", "3", "-subj", "/CN=other")
    Path("wrong.cnf").write_text(Path("extensions").read_text().replace(",IP:127.0.0.1", ""))
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-set_serial", "43", "-extfile", "wrong.cnf", "-out", "wrong.pem", "-days", "2")
    for case in ["expired", "wrong-san", "untrusted", "wrong-pin", "tls12"]:
        cert = {"expired": "old.pem", "wrong-san": "wrong.pem"}.get(case, "server.pem")
        leaf = ssl.PEM_cert_to_DER_cert(Path(cert).read_text())
        pin = "0" * 64 if case == "wrong-pin" else sha256(leaf).hexdigest()
        ca = "other.der" if case == "untrusted" else "root.der"
        host = "127.0.0.1" if case == "wrong-san" else "localhost"
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(cert, "server.key")
        if case == "tls12":
            ctx.maximum_version = ssl.TLSVersion.TLSv1_2
        seen = []
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.settimeout(5)
            listener.listen()

            def reject():
                with listener.accept()[0] as s:
                    s.settimeout(5)
                    try:
                        with ctx.wrap_socket(s, server_side=True) as tls:
                            seen.append(tls.recv(2048))
                    except ssl.SSLError:
                        seen.append("handshake rejected")

            server = threading.Thread(target=reject)
            server.start()
            origin = f"https://{host}:{listener.getsockname()[1]}"
            invoke("synthetic-" + case, "connect", "bad", "--mode", "observer", "--url", origin,
                   "--ca", ca, "--incarnation", inc, "--room", "room_A", "--leaf-sha256", pin, ok=False)
            server.join()
            assert seen == ["handshake rejected"], (case, seen)
            assert not Path(".em-remote/profile-bad.json").exists()


def lost_reply(ctx, port, inc, invoke):
    # The real managed room is the only writer. Close one HTTP reply after the
    # server commits. The following CLI process must reconcile by its original ID.
    writes = []
    case = ""
    followed = []
    received = []

    class DropOnce(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def forward(self):
            body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
            headers = {k: self.headers[k] for k in ["Authorization", "X-EM-Incarnation", "Content-Type"]
                       if k in self.headers}
            if self.path == "/redirected":
                followed.append(True)
                self.send_error(400)
                return
            if self.command == "GET":
                assert "Authorization" not in headers
            if case == "redirect":
                self.send_response(302)
                self.send_header("Location", "/redirected")
                self.end_headers()
                return
            rpc = json.loads(body) if body else {}
            if rpc.get("method") == "message.send":
                received.append(rpc["params"])
                if case == "before":
                    return
            with contextlib.closing(HTTPSConnection("localhost", port, context=ctx, timeout=5)) as upstream:
                upstream.request(self.command, self.path, body, headers)
                reply = upstream.getresponse()
                data = reply.read()
            if self.command == "GET" and case:
                caps = json.loads(data)
                if case == "version":
                    caps["v"] = "em/0.2"
                if case == "unmanaged":
                    caps["managed"] = False
                if case == "missing":
                    caps["methods"].remove("changes.wait")
                data = json.dumps(caps).encode()
                if case in ("exact", "oversized"):
                    data = data.ljust(512 * 1024 + (case == "oversized"))
            if (rpc.get("method") == "client.receipt" and received
                    and rpc["params"]["id"] == received[-1]["id"]):
                response = json.loads(data)
                if case == "unsettled":
                    response["result"]["state"] = "unsettled"
                if case == "mismatch":
                    response["result"]["message"]["parts"][0]["text"] = "different"
                data = json.dumps(response).encode()
            if rpc.get("method") == "message.send":
                writes.append(json.loads(body)["params"]["id"])
                if len(writes) == 1:
                    assert reply.status == 200 and "result" in json.loads(data)
                    self.connection.sendall(b"H")
                    return
            self.send_response(reply.status)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        do_GET = do_POST = forward

    with HTTPServer(("127.0.0.1", 0), DropOnce) as proxy:
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.minimum_version = ssl.TLSVersion.TLSv1_3
        tls.load_cert_chain("server.pem", "server.key")
        proxy.socket = tls.wrap_socket(proxy.socket, server_side=True)
        worker = threading.Thread(target=proxy.serve_forever, daemon=True)
        worker.start()
        origin = f"https://localhost:{proxy.server_port}"
        try:
            for case in ("version", "unmanaged", "missing", "redirect", "oversized", "exact"):
                invoke("read-test", "connect", case, "--url", origin, "--ca", "root.der",
                       "--incarnation", inc, "--room", "room_A", "--mode", "observer", ok=case == "exact")
            assert not followed
            case = ""
            invoke("test-history", "connect", "replay", "--url", origin, "--ca", "root.der",
                   "--incarnation", inc, "--room", "room_A", "--mode", "history", "--name", "reader")
            def call(*args, **kwargs):
                return invoke("test-history", "--server", "replay", *args, **kwargs)
            call("inform", "worker", "durable", ok=False)
            pending = call("pending")
            assert pending == [{"id": writes[0], "phase": "MayHaveSent"}]
            call("inform", "worker", "unresolved predecessor", ok=False)
            case = "mismatch"
            call("recover", writes[0], ok=False)
            assert call("pending") == pending
            case = ""
            assert call("recover", writes[0]) == {"id": writes[0], "repeat": True}
            assert call("pending") == [] and len(writes) == 1
            case = "before"
            call("inform", "worker", "second", ok=False)
            lost = received[-1]["id"]
            case = "unsettled"
            call("recover", lost, ok=False)
            assert len(received) == 2
            case = ""
            assert call("recover", lost) == {"id": lost, "repeat": False}
            assert len(received) == 3 and received[1] == received[2]
            assert call("pending") == [] and writes[1:] == [lost]
        finally:
            proxy.shutdown()
            worker.join()



def terminal(exe, env):
    import fcntl
    import pty
    import select
    import subprocess
    import termios
    import sys

    for marker, abort in [(b"read-test", False), (b"read-test", True), (b"wrong-secret", False)]:
        master, slave = pty.openpty()

        def setup():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        # Keep the controlling session alive through the echo assertion.
        # Darwin revokes the slave when its session leader exits.
        driver = """
import signal, subprocess, sys, termios
signal.signal(signal.SIGINT, lambda *args: None)
code = subprocess.call([sys.argv[1], "--server", "view", "pending"])
assert termios.tcgetattr(0)[3] & termios.ECHO
print("echo restored", code, flush=True)
input()
"""
        p = subprocess.Popen([sys.executable, "-c", driver, exe], env=env,
                             stdin=slave, stdout=slave, stderr=slave, preexec_fn=setup)
        try:
            seen = b""
            def until(marker):
                nonlocal seen
                while marker not in seen:
                    assert select.select([master], [], [], 5)[0]
                    data = os.read(master, 4096)
                    assert data
                    seen += data
            until(b"Room bearer: ")
            assert not (termios.tcgetattr(slave)[3] & termios.ECHO)
            os.write(master, marker + (b"\x03" if abort else b"\n"))
            until(b"echo restored 2" if abort or marker != b"read-test" else b"echo restored 0")
            assert termios.tcgetattr(slave)[3] & termios.ECHO
            assert marker not in seen
            os.write(master, b"\n")
        finally:
            os.close(master)
            os.close(slave)
            p.wait(timeout=5)
