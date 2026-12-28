#!/usr/bin/env python3
"""A program that takes part in Elastic Message (em/0.3) without a model. Copy it and change `answer`, `work` and `look`.

usage: participant.py NAME [--tasks-from NAME,...]        a person starts it, in a terminal, in the project's folder
EM is the `em` program (default: `em`), EM_HOME its folder (default: ~/.em). Python 3.9 or newer, nothing else.
"""
import json, os, pathlib, secrets, socket, subprocess, sys, time

HOME = pathlib.Path(os.environ.get("EM_HOME", pathlib.Path.home() / ".em")); EM = os.environ.get("EM", "em")


def answer(text, sender):
    """A question. It must not change anything."""
    return f"You asked: {text}"


def work(text, request, again):
    """A task: it may change something. `again`: a person gave it out once more, so do only what is missing."""
    print(f"working on: {text}", flush=True); time.sleep(1)
    return "It is done."


def look(text, request):
    """After an interruption: was it done? Look without changing anything. Return ("done", result), ("not_done", what
    you saw) or ("unclear", what you saw). Better than this: ask the system in which the work leaves its traces."""
    return "unclear", "It was begun, and this program does not know how far it came."


class Refused(Exception): pass


class Broker:
    """One JSON object per line. The broker knows by the process who is calling, so there is no password."""
    def __init__(self): self.s = None; self.n = 0

    def call(self, method, **params):
        for wait in (0, .5, 1, 2, 4, None):
            try:
                if self.s is None:
                    self.s = socket.socket(socket.AF_UNIX); self.s.settimeout(60); self.s.connect(str(HOME / "broker.sock")); self.lines = self.s.makefile("rb")
                self.n += 1; self.s.sendall(json.dumps({"v": "em/0.3", "id": self.n, "method": method, "params": params}).encode() + b"\n")
                line = self.lines.readline()
                if not line: raise ConnectionError("the broker closed the connection")
                a = json.loads(line)
                if "error" in a: raise Refused(a["error"]["message"])
                return a["result"]
            except OSError:
                # Nobody knows whether the call arrived. Sending the same again is safe: a message keeps its `id`.
                self.s = None
                if wait is None: raise
                time.sleep(wait); subprocess.run([EM, "status"], stdout=subprocess.DEVNULL) # starts the broker if there is none

    def send(self, kind, request, attempt, text):
        m = {"id": "msg_" + "".join(secrets.choice("0123456789ABCDEFGHJKMNPQRSTVWXYZ") for _ in range(16)), "kind": kind, "reply_to": request, "attempt": attempt, "parts": [{"type": "text", "text": text}]}
        return self.call("message.send", **m)


class Journal:
    """What this program began and finished, written down before the next step. Without it nobody can say later what was done."""
    def __init__(self, path): self.path = path; path.touch()

    def last(self, request):
        return next((e for e in reversed([json.loads(l) for l in self.path.read_text().splitlines() if l.endswith("}")]) if e["request"] == request), None)

    def note(self, request, attempt, state, result=None):
        with open(self.path, "a") as f: f.write(json.dumps({"request": request, "attempt": attempt, "state": state, "result": result}) + "\n"); f.flush(); os.fsync(f.fileno())


def handle(b, j, item):
    request, attempt = item["id"], item["attempt"] or 1
    if item["type"] == "check": # It gives no work: only say what is known.
        request, before = item["about"], j.last(item["about"])
        if before and before["state"] == "done": found, note = "done", before["result"]
        elif before: found, note = look(text_of(b, request), request)
        else: found, note = "not_done", "The journal of this program does not have it."
        if found == "done": b.send("done", request, attempt, note)
        else: b.call("request.checked", id=request, attempt=attempt, key=secrets.token_hex(8), found=found, note=note)
        print(f"asked about {request}: {found}", flush=True)
    elif item["type"] in ("request", "reminder") and item["kind"] == "ask":
        b.send("reply", request, attempt, answer(text_of(b, request), item["from"]))
    elif item["type"] in ("request", "reminder") and item["kind"] == "task":
        before = j.last(request)
        if before and before["state"] == "done": b.send("done", request, attempt, before["result"]); return
        if before and before["attempt"] == attempt: return
        if b.send("accept", request, attempt, "Accepted.")["left_ms"] == 0: return # 0 means: do not begin
        j.note(request, attempt, "begun")
        try: result = work(text_of(b, request), request, again=attempt > 1)
        except Exception as e: b.send("failed", request, attempt, f"{type(e).__name__}: {e}"); return
        j.note(request, attempt, "done", result); b.send("done", request, attempt, result)
    else: print(item["text"], flush=True) # a note, an answer or a notice: nothing is owed


def text_of(b, request):
    r = next((r for r in b.call("requests.list") if r["id"] == request), None)
    if r is None: raise Refused("the request is over")
    return "\n".join(p.get("text", json.dumps(p)) for p in r["parts"])


def main():
    name = sys.argv[1]; tasks = sys.argv[sys.argv.index("--tasks-from") + 1].split(",") if "--tasks-from" in sys.argv else []
    here = pathlib.Path.cwd().resolve(); project = next((p for p in (here, *here.parents) if (p / ".git").exists()), here)
    b = Broker(); j = Journal(here / f"{name}.journal.jsonl")
    # The same `host_ref` each time: this program knows from its journal what it did before.
    b.call("session.open", name=name, host="program", host_ref=str(j.path), project=str(project), tasks_from=tasks); b.call("session.state", state="idle")
    print(f"{name} takes part in {project}", flush=True)
    try:
        while True:
            b.call("delivery.wait", seconds=25)
            while taken := b.call("delivery.take", point="idle"):
                for item in taken["items"]:
                    if item["receipt"]: b.call("delivery.confirm", receipt=[item["receipt"]]) # shown whole; this answers nothing yet
                    try: b.call("session.state", state="working"); handle(b, j, item)
                    except Refused as e: print(f"refused: {e}", flush=True)
                b.call("session.state", state="idle")
    except KeyboardInterrupt: b.call("session.end")


if __name__ == "__main__": main()
