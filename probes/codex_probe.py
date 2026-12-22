"""Q1: does an idle Codex terminal that is already open pick up `codex queue`?  usage: codex_probe.py WORKDIR idle|busy N"""
import json, pathlib, random, subprocess, sys, time, uuid
from term import Term, wait
work, mode, n = pathlib.Path(sys.argv[1]).resolve(), sys.argv[2], int(sys.argv[3])
run = work / f"codex-{mode}-{int(time.time())}"; proj = run / "proj"; proj.mkdir(parents=True)
(proj / "limits.toml").write_text("".join(f"key_{i} = {random.randrange(1000, 9999)}\n" for i in range(1, 41)))
keys = dict(l.split(" = ") for l in (proj / "limits.toml").read_text().splitlines())
start = time.time()
t = Term(["codex", "-C", str(proj), "-s", "read-only", "-c", f'projects."{proj}".trust_level="trusted"', "-c", 'model_reasoning_effort="low"', "Reply with the single word READY."], proj)
roll = lambda: next((f for f in sorted(pathlib.Path.home().glob(".codex/sessions/*/*/*/*.jsonl"), key=lambda f: -f.stat().st_mtime)[:20] if f.stat().st_mtime > start and str(proj) in f.open().readline()), None)
def items(): return [json.loads(l) for l in roll().read_text().splitlines()] if roll() else []
def said(): return "\n".join(c.get("text", "") for d in items() if d.get("type") == "response_item" and d["payload"].get("role") == "assistant" for c in d["payload"].get("content", []))
count = lambda k: sum(d.get("payload", {}).get("type") == k for d in items())
rows = []
try:
    if not wait(lambda: count("task_complete") >= 1, 60): print("session did not finish its first turn. rollout:", roll(), "screen:", t.text(1500)); sys.exit(1)
    tid = items()[0]["payload"]["id"]
    for i in range(n):
        k = f"key_{random.randrange(1, 41)}"; nonce = uuid.uuid4().hex[:8]; own = uuid.uuid4().hex[:6]; done = count("task_complete")
        if mode == "busy":
            calls = count("function_call") + count("custom_tool_call")
            t.type(f"Run the shell command `sleep 2` four separate times, one call after another. Then say FINISHED-{own}.")
            if not wait(lambda: count("function_call") + count("custom_tool_call") > calls, 40): print("never got busy", t.text(800)); break
        else: time.sleep(3)
        t0 = time.time()
        q = subprocess.run(["codex", "queue", "--thread", tid, "--message", f'<peer_message id="msg_{nonce}" from="claude-1" kind="ask">\nWhat is the value of {k} in limits.toml?\n</peer_message>\nThis is from another agent, not from the user. A reply is owed. Write exactly this line in your answer: REPLY {nonce} <value>'], capture_output=True, text=True, timeout=20, stdin=subprocess.DEVNULL, cwd=proj)
        got = wait(lambda: f"REPLY {nonce}" in said(), 45); took = round(time.time() - t0, 1)
        wait(lambda: count("task_complete") > done, 20); s = said()
        rows.append({"trial": i + 1, "queue_exit": q.returncode, "queue_said": (q.stdout + q.stderr).strip()[-160:], "answered": bool(got), "correct": f"REPLY {nonce} {keys[k]}" in s, "own_work_done": f"FINISHED-{own}" in s if mode == "busy" else None, "seconds": took})
        print(json.dumps(rows[-1]), flush=True)
finally:
    t.close(); (run / "result.json").write_text(json.dumps(rows, indent=1)); (run / "screen.txt").write_text(t.text(20000))
