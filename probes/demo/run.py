"""One real run for the demo: Claude Code gives Codex a task, Codex is killed halfway, is asked to look, the person decides.
Everything that the terminals show is recorded with its time. Nothing is typed into them; the first words are given at the start.
The script also plays the person: it runs `em status` and `em retry` in a terminal of their own.
usage: run.py EM OUT      It uses your Claude Code and Codex, and a little of what your plans allow. Everything else stays in /private/tmp/em-demo."""
import fcntl, json, os, pathlib, pty, select, shutil, signal, sqlite3, struct, subprocess, sys, termios, threading, time
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent))
from harness import snapshot; from term import wait
EM, OUT = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve(); OUT.mkdir()
ROOT = pathlib.Path("/private/tmp/em-demo"); ROOT.mkdir(); P = ROOT / "shop"; P.mkdir(); H = ROOT / "em"; B = ROOT / "bin"; B.mkdir(); (B / "em").symlink_to(EM)
COLS, ROWS = 66, 22; T0 = time.time(); events = []; marks = {}; terms = []; before = snapshot()
ENV = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "CODEX_", "EM_"))} | {"TERM": "xterm-256color", "COLORTERM": "truecolor", "EM_HOME": str(H), "PATH": f"{B}:{os.environ['PATH']}"}
def mark(n): marks[n] = round(time.time() - T0, 2); print(f"{marks[n]:7.1f} {n}", flush=True)
def show(pane, data): events.append([round(time.time() - T0, 3), pane, data.decode("latin1")])
class Term:
    def __init__(self, pane, argv, rows=ROWS):
        self.pane, self.alive = pane, True; self.raw = b""; m, s = pty.openpty(); fcntl.ioctl(s, termios.TIOCSWINSZ, struct.pack("HHHH", rows, COLS if pane != "you" else 98, 0, 0)); self.fd = m
        def child(): os.setsid(); fcntl.ioctl(0, termios.TIOCSCTTY, 0)
        self.p = subprocess.Popen(argv, cwd=P, env=ENV, stdin=s, stdout=s, stderr=s, preexec_fn=child); os.close(s); terms.append(self); threading.Thread(target=self.read, daemon=True).start()
    def read(self):
        while True:
            try: b = os.read(self.fd, 65536)
            except OSError: b = b""
            if not b: self.alive = False; return
            self.raw += b; show(self.pane, b)
            # What a terminal answers by itself
            if b"\x1b[6n" in b: os.write(self.fd, b"\x1b[1;1R")
            if b"\x1b[c" in b: os.write(self.fd, b"\x1b[?62;c")
def status(): return json.loads(subprocess.run([B / "em", "status", "--all", "--json"], env=ENV, capture_output=True, text=True).stdout or '{"agents":[],"requests":[]}')
def state(n): return next((a["state"] for a in status()["agents"] if a["name"] == n), None)
def request(): return next((r for r in status()["requests"] if r["kind"] == "task"), None)
def sent(): return (P / "sent.log").read_text().splitlines()
def tree(t):
    ps = [l.split(None, 2) for l in subprocess.run(["ps", "-Ao", "pid,ppid,command"], capture_output=True, text=True).stdout.splitlines()[1:]]; mine = {t.p.pid}
    while more := {int(p) for p, q, _ in ps if int(q) in mine} - mine: mine |= more
    broker = int((H / "broker.pid").read_text()); return [p for p in mine if p != broker]
def codex(*more): return Term("codex", [str(B / "em"), "run", "codex", "--name", "codex", "--tasks-from", "claude", *more, "--", "-c", 'projects={ "%s" = { trust_level = "trusted" } }' % P, "-c", "check_for_update_on_startup=false", "-c", 'model_reasoning_effort="low"', "-c", "mcp_servers={}", *([] if more else ["-s", "workspace-write", "-a", "never"])])
def person(command): show("you", f"\x1b[32m$\x1b[0m {command}\r\n".encode()); time.sleep(1.2); t = Term("you", ["/bin/sh", "-c", command], 12); wait(lambda: not t.alive, 10, .1); time.sleep(.5)
def need(f, s, what):
    v = wait(f, s, .1)
    if not v: raise RuntimeError(f"not seen: {what}")
    return v
(P / "send.sh").write_text('#!/bin/sh\n# Sends one invoice to its customer. Sending cannot be undone.\n[ -n "$1" ] || { echo "usage: ./send.sh NUMBER"; exit 1; }\necho "invoice $1 sent to customer" >> sent.log\necho "invoice $1 sent to customer"\nsleep 3\n'); (P / "send.sh").chmod(0o755); (P / "sent.log").write_text("")
def watch():
    seen = 0
    while True:
        try: now = sent()
        except OSError: return
        for l in now[seen:]: show("log", f"{l}\r\n".encode())
        seen = len(now); time.sleep(.05)
threading.Thread(target=watch, daemon=True).start()
ok = False
try:
    c = codex(); need(lambda: state("codex") == "idle", 60, "codex ready"); time.sleep(4); mark("codex ready")
    a = Term("claude", [str(B / "em"), "run", "claude", "--name", "claude", "--", "--setting-sources", "project", "--strict-mcp-config", "--model", "sonnet", "--permission-mode", "default", "--allowedTools=Read,mcp__em", "Give Codex this task: send invoices 101 to 105, one after the other, each with ./send.sh NUMBER. sent.log shows what was sent. Then tell me in one sentence how it stands. When you hear more about it later, tell me that in one sentence too."]); mark("claude started")
    need(request, 90, "the task"); mark("task given"); need(lambda: request()["state"] == "accepted", 90, "accepted"); mark("accepted")
    need(lambda: len(sent()) >= 2, 90, "two invoices"); time.sleep(.6); ps = tree(c); mark("killed"); [os.kill(p, signal.SIGKILL) for p in ps]; pass
    need(lambda: request()["state"] == "uncertain", 30, "uncertain"); mark("uncertain"); n = len(sent()); time.sleep(6); assert len(sent()) == n, "somebody went on sending"
    show("codex", b"\x1bc"); c = codex("--resume"); mark("codex again"); need(lambda: request()["findings"], 120, "a finding"); mark("found"); assert len(sent()) == n, "sent without the person"; time.sleep(6)
    r = request(); person("em status"); mark("status"); time.sleep(4); person(f"em retry {r['id']} {r['attempt']} {r['findings_total']}"); mark("retry")
    need(lambda: request()["state"] == "answered", 150, "done"); mark("done"); time.sleep(20); mark("end")
    ok = [l.split()[1] for l in sent()] == ["101", "102", "103", "104", "105"]; print("each once:", ok)
except Exception as e: print("FAILED", type(e).__name__, e)
finally:
    (OUT / "result.json").write_text(json.dumps({"ok": ok, "sent": sent(), "marks": marks, "size": [COLS, ROWS], "status": status()}, indent=1)); (OUT / "events.json").write_text(json.dumps(events)); c0 = sqlite3.connect(f"file:{H}/em.db?mode=ro", uri=True); (OUT / "messages.txt").write_text("\n".join(x[0] for x in c0.execute("select body from messages order by seq"))); c0.close()
    for t in terms:
        for s in (signal.SIGTERM, signal.SIGKILL):
            if t.p.poll() is None:
                try: t.p.send_signal(s); t.p.wait(4)
                except subprocess.TimeoutExpired: pass
    try: os.kill(int((H / "broker.pid").read_text()), signal.SIGTERM)
    except OSError: pass
    time.sleep(1); print("settings unchanged:", snapshot() == before); print("left:", [l[:120] for l in subprocess.run(["ps", "-Ao", "pid,command"], capture_output=True, text=True).stdout.splitlines() if "/tmp/em-demo" in l] or "none")
    shutil.rmtree(ROOT)
