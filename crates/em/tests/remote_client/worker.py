#!/usr/bin/env python3
"""Stand-in terminal host. Use the real hooks and MCP server passed by the adapter."""
import json
import os
from pathlib import Path
import re
import shlex
import socket
import subprocess
import sys
import time

assert "launch-private-fixture" not in str(sys.argv) + str(os.environ)
for fd in range(3, 64):
    try:
        os.fstat(fd)
    except OSError:
        continue
    raise AssertionError(f"inherited descriptor {fd}")
home = os.environ["EM_REMOTE_BRIDGE"]
exe = os.environ["WORKER_EM"]
settings = json.loads(sys.argv[sys.argv.index("--settings")+1])
mcp = json.loads(sys.argv[sys.argv.index("--mcp-config")+1])["mcpServers"]["em"]
print(home, flush=True)


def hook(event):
    cmd = shlex.split(settings["hooks"][event][0]["hooks"][0]["command"])
    return subprocess.run(cmd, input=b'{"session_id":"fixture"}', capture_output=True,
                          check=True, timeout=5).stdout.decode()


def call(method, **params):
    with socket.socket(socket.AF_UNIX) as c:
        c.settimeout(5)
        c.connect(str(Path(home, "broker.sock")))
        c.sendall((json.dumps(dict(v="em/0.3", id=1, method=method, params=params))+"\n").encode())
        data = c.makefile().readline()
        return json.loads(data) if data else None


def answer(outcome):
    with subprocess.Popen([mcp["command"], *mcp["args"]], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as child:
        args = dict(id=Path("task.ready").read_text(), attempt=1, outcome=outcome, text="observed")
        frame = dict(jsonrpc="2.0", id=1, method="tools/call", params=dict(name="answer", arguments=args))
        child.stdin.write(json.dumps(frame) + "\n")
        child.stdin.flush()
        response = json.loads(child.stdout.readline())
        child.stdin.close()
        child.wait(timeout=4)
        assert not response["result"].get("isError"), response
        return response["result"]["content"][0]["text"]


hook("SessionStart")
assert any(p["name"] == "worker" and p["you"] for p in call("participants.list")["result"])
assert not call("session.end")
assert not call("delivery.take", point="idle", lease_id=1)
assert not call("message.send", kind="task", **{"from": "lead"})
assert not call("request.retry")
wait_until = time.monotonic() + 20
while not Path("task.ready").exists():
    assert time.monotonic() < wait_until and os.getppid() != 1
    if Path("close.ready").exists():
        sys.exit(0)
    time.sleep(0.01)
content = hook("Stop")
assert "msg_" in content, content
if os.environ["WORKER_TEST"] == "task":
    reply = answer("accepted")
    begin = re.search(r"(op_[A-Z0-9]+) &&", reply)
    assert begin, reply
    action = begin.group(1)
    for expected in (True, False):
        ok = subprocess.call([exe, "--remote-bridge", home, "begin", action], stderr=subprocess.PIPE) == 0
        assert ok == expected
        if ok:
            with open("effect", "a") as f:
                f.write("x")
    print(action, flush=True)
    time.sleep(15)
else:
    assert "Noted" in answer("unclear")
