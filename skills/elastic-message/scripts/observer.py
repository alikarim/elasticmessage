#!/usr/bin/env python3
"""Print EM participant and request metadata on change. Run outside a launcher.

Uses Python 3.9+ and an existing local broker. No delivery, launch or decision
calls. Treat the output as private even though message bodies and routes are omitted.
"""
import argparse
import json
import os
from pathlib import Path
import socket
import sys
import time


class Refused(Exception):
    def __init__(self, error):
        self.code = error["code"]
        self.name = (error.get("data") or {}).get("name")
        super().__init__(self.name or str(self.code))


def connection(sock, lines):
    # This connection belongs only to the observer. Serialize reads and waits.
    number = 0

    def call(method, **params):
        nonlocal number
        number += 1
        request = dict(v="em/0.3", id=number, method=method, params=params)
        sock.sendall(json.dumps(request).encode() + b"\n")
        line = lines.readline()
        if not line:
            raise ConnectionError("broker disconnected")
        reply = json.loads(line)
        if reply["id"] != number:
            raise ValueError("unexpected broker response")
        if "error" in reply:
            raise Refused(reply["error"])
        return reply["result"]

    return call


def snapshot(call, reach):
    agents = call("participants.list", **({"include_reach": True} if reach else {}))
    requests = call("requests.list")
    return {
        "participants": [
            {k: a[k] for k in ("name", "state", "delivery_waiting") if k in a}
            for a in agents
        ],
        "requests": [
            {k: r[k] for k in ("id", "from", "to", "kind", "state", "attempt") if k in r}
            for r in requests
        ],
    }


def observe(call):
    cursor = None
    poll_until = 0
    while True:
        if time.monotonic() >= poll_until:
            params = {} if cursor is None else dict(epoch=cursor["epoch"], after_rev=cursor["rev"])
            try:
                # Capture the cursor before reading either list. Changes during
                # the reads make the next wait return immediately.
                cursor = call("changes.wait", **params)
                if not cursor["changed"]:
                    continue
            except Refused as error:
                if error.code == -32601:
                    poll_until = float("inf")  # Retry discovery on reconnect.
                elif error.name == "rate_limited":
                    poll_until = time.monotonic() + 30
                else:
                    raise
        yield snapshot(call, bool(cursor and cursor.get("reach")))
        if poll_until > time.monotonic():
            time.sleep(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--once", action="store_true", help="read once and exit")
    args = parser.parse_args()
    path = Path(os.environ.get("EM_HOME", Path.home() / ".em")) / "broker.sock"
    delay = 1
    while True:
        try:
            with socket.socket(socket.AF_UNIX) as sock, sock.makefile("rb") as lines:
                sock.settimeout(35)  # Longer than the broker's 20-second default wait.
                sock.connect(str(path))
                last = None
                for state in observe(connection(sock, lines)):
                    delay = 1
                    if state != last:
                        try:
                            print(json.dumps(state), flush=True)
                        except BrokenPipeError:
                            return
                        last = state
                    if args.once:
                        return
        except (Refused, PermissionError) as error:
            sys.exit(f"Observer refused: {error}")
        except OSError as error:
            if args.once:
                sys.exit(f"Cannot read broker: {error}")
            print(f"Broker unavailable. Reconnecting in {delay}s.", file=sys.stderr)
            time.sleep(delay)
            delay = min(delay * 2, 30)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
