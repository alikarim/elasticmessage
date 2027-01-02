"""Black-box CLI with a disposable CA, provisioned test peers and private HOME."""
import hashlib
import http.client
import json
import os
from pathlib import Path
import ssl
import sqlite3
import socket
import select
import subprocess
import sys

def openssl(*args):
    subprocess.run(["openssl", *args], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)


def identity():
    openssl("req", "-x509", "-new", "-nodes", "-newkey", "rsa:2048", "-keyout", "ca.key",
            "-out", "ca.pem", "-days", "3", "-subj", "/CN=fixture", "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign", "-addext", "subjectKeyIdentifier=hash")
    openssl("x509", "-in", "ca.pem", "-outform", "DER", "-out", "root.der")
    openssl("req", "-new", "-nodes", "-newkey", "rsa:2048", "-keyout", "server.key",
            "-out", "server.csr", "-subj", "/CN=localhost")
    Path("extensions").write_text("subjectAltName=DNS:localhost,IP:127.0.0.1\nauthorityKeyIdentifier=keyid\nsubjectKeyIdentifier=hash\nextendedKeyUsage=serverAuth\n")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-set_serial", "42", "-extfile", "extensions", "-out", "server.pem", "-days", "2")
    openssl("x509", "-in", "server.pem", "-outform", "DER", "-out", "server.der")


if sys.argv[1] == "cert":
    identity()
    sys.exit()

_, exe, port, incarnation = sys.argv
origin = "https://localhost:" + port
ctx = ssl.create_default_context(cafile="ca.pem")
ctx.minimum_version = ssl.TLSVersion.TLSv1_3
env = {"HOME": os.getcwd(), "PATH": os.environ["PATH"], "HTTPS_PROXY": "http://127.0.0.1:1"}
pin = hashlib.sha256(Path("server.der").read_bytes()).hexdigest()
creds = {"reader": "test-history", "limited": "test-limited", "view": "read-test"}


def setup(i, name, mode):
    c = http.client.HTTPSConnection("localhost", int(port), context=ctx, timeout=5)
    c.request("POST", "/v0.3/rooms/room_A/participants",
              json.dumps(dict(action="register", name=name, mode=mode, operation_id=f"op_{i:012d}")),
              {"Authorization": "Bearer setup", "Content-Type": "application/json", "X-EM-Incarnation": incarnation})
    r = c.getresponse()
    assert r.status == 200, r.status
    r.read()
    c.close()


def invoke(token, *args, ok=True, watch=False):
    r, w = os.pipe()
    with os.fdopen(w, "wb") as out:
        out.write(token.encode() + b"\n")
    cmd = [exe, *args, "--credential-fd", str(r)]
    assert token not in str(cmd) + str(env)
    try:
        p = subprocess.Popen(cmd, env=env, pass_fds=(r,), stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    finally:
        os.close(r)
    if watch:
        return p
    out, err = p.communicate(timeout=15)
    assert token.encode() not in out + err
    assert (p.returncode == 0) == ok, (args, err)
    return json.loads(out) if ok else None


def connect(alias, token, inc=incarnation, ok=True):
    extra = ["--mode", "observer"] if alias == "view" else ["--mode", "history", "--name", "reader"]
    url = origin.replace("localhost", "127.0.0.1") if alias == "view" else origin
    invoke(token, "connect", alias, "--url", url, "--ca", "root.der", "--leaf-sha256", pin,
           "--room", "room_A", "--incarnation", inc, *extra, ok=ok)


def cli(alias, *args, **kwargs):
    return invoke(creds[alias], "--server", alias, *args, **kwargs)


if "RUN_SUPERVISION" in os.environ:
    from supervision import check
    check(exe, env, port, ctx, origin, incarnation, setup, invoke)
    sys.exit()

# Local selection would leave an observable connection on this socket.
Path(".em").mkdir(mode=0o700)
local = socket.socket(socket.AF_UNIX)
local.bind(".em/broker.sock")
local.listen()
invoke("read-test", "--server", "unknown", "status", ok=False)
setup(1, "reader", "history")
setup(2, "worker", "agent")
from contextlib import closing
with closing(http.client.HTTPSConnection("localhost", int(port), context=ctx, timeout=5)) as conn:
    conn.request("POST", "/v0.3/rooms/room_A/rpc", json.dumps(dict(v="em/0.3", id=1, method="session.open",
                 params=dict(name="worker", operation_id="op_000000000003", tasks_from=[]))),
                 {"Authorization": "Bearer setup", "Content-Type": "application/json", "X-EM-Incarnation": incarnation})
    assert "result" in json.loads(conn.getresponse().read())
for alias, tok in creds.items():
    connect(alias, tok)
invoke("read-test", "connect", "unbound", "--url", origin, "--ca", "root.der",
       "--room", "room_A", "--mode", "observer", ok=False)
connect("stale", creds["reader"], "inc_000000000000", ok=False)
connect("reader", creds["reader"], ok=False)
connect("other", "read-test", ok=False)
invoke("test-limited", "--server", "reader", "pending", ok=False)
cli("view", "run", "anything", ok=False)
cli("view", "inform", "worker", "hello", ok=False)
assert cli("limited", "status", "--json")["snapshot"] is None
assert cli("view", "status", "--json")["snapshot"]["messages_seen"] == 0
watch = cli("view", "watch", watch=True)
try:
    def event():
        assert select.select([watch.stdout], [], [], 8)[0]
        data = watch.stdout.readline()
        assert data, watch.stderr.read()
        return json.loads(data)
    assert event()["messages_seen"] == 0
    first = cli("reader", "ask", "worker", "When?")
    assert event()["messages_seen"] == 1
finally:
    watch.terminate()
    watch.wait(timeout=5)
assert cli("reader", "receipt", first["id"])["state"] == "stored"
assert cli("reader", "recover", first["id"]) == first
# Keep a separate read transaction open through the next writes so the WAL
# and shared-memory file still exist when scanning for credential markers.
db_path = Path(".em-remote", json.loads(Path(".em-remote/profile-reader.json").read_text())["binding"] + ".sqlite")
reader = sqlite3.connect(db_path)
reader.execute("BEGIN")
reader.execute("SELECT COUNT(*) FROM intents").fetchone()
repeat = cli("reader", "ask", "worker", "When?")
assert repeat["repeat"] and first["id"] == repeat["id"]
cancelled = cli("reader", "cancel", first["id"])
assert cli("reader", "cancel", first["id"]) == {"id": cancelled["id"], "repeat": True}
cli("limited", "inform", "worker", "hello")
assert cli("reader", "pending") == []
view = cli("view", "status", "--json")
assert view["snapshot"]["messages_seen"] == 3, view
assert not select.select([local], [], [], 0)[0]
for suffix in ("-shm", "-wal"):
    assert Path(str(db_path) + suffix).stat().st_size > 0
for f in Path(".em-remote").iterdir():
    assert f.stat().st_mode & 0o077 == 0
    for marker in creds.values():
        assert marker.encode() not in f.read_bytes()


reader.close()
from checks import bad_certificates, lost_reply, terminal
terminal(exe, env)
bad_certificates(openssl, invoke, incarnation)
lost_reply(ctx, int(port), incarnation, invoke)
assert cli("view", "status", "--json")["snapshot"]["messages_seen"] == 5
assert not select.select([local], [], [], 0)[0]
local.close()
