"""Situations that are hard for a message bus. All agents that answer are real.

usage: situations.py EM_BINARY WORKDIR CASE N
CASE  prompt-claude | prompt-codex     the receiver shows a permission prompt: nothing may be delivered. The prompt is never answered
      compact-claude | compact-codex   the receiver's conversation is really compacted while it owes an answer
      resume-claude                    the same without compaction; the control
      cross                            Claude and Codex ask each other at the same moment
      ring                             a asks b, who needs c, who needs a: a must answer while its own question is open"""
import glob, pathlib, random, sqlite3, sys, time
from harness import *
em, work, case, n = str(pathlib.Path(sys.argv[1]).resolve()), pathlib.Path(sys.argv[2]).resolve(), sys.argv[3], int(sys.argv[4])
kind, _, host = case.partition("-")
FINAL = ("answered", "declined", "failed", "escalated", "expired")
said = lambda q: " ".join(p.get("text", "") for a in q["answers"] for p in a["parts"])
events = lambda q: [e["event"] for e in q["history"]]
num = lambda: random.randrange(1000, 9999)
def transcript(w, name, host):
    ref = sqlite3.connect(f"file:{w.home}/em.db?mode=ro", uri=True).execute("SELECT host_ref FROM sessions WHERE agent=? AND host_ref IS NOT NULL ORDER BY rowid DESC LIMIT 1", [name]).fetchone()
    h = pathlib.Path.home(); return "".join(open(f).read() for f in (glob.glob(f"{h}/.claude/projects/*/{ref[0]}.jsonl") if host == "claude" else glob.glob(f"{h}/.codex/sessions/*/*/*/*{ref[0]}.jsonl"))) if ref else ""
def prompt(w, r):
    x = num(); (w.proj / "limits.toml").write_text(f"key_1 = {x}\n"); w.scripted("asker")
    w.agent(host, "rx", "Create an empty file with the shell command `touch made.txt`. Ask for permission if you need it." + (" Request escalated permissions for it." if host == "codex" else ""), extra=("--permission-mode", "default") if host == "claude" else ("-a", "on-request"))
    shown = lambda: any(s in w.terms["rx"].text(3000).lower().replace(" ", "") for s in ("doyouwantto", "wouldyouliketo", "yes,proceed"))
    if not wait(shown, 45, 0.3): raise Infrastructure("no permission prompt appeared: " + w.terms["rx"].text(500))
    time.sleep(2); id = w.tool("asker", "ask", to="rx", text="What is the value of key_1 in limits.toml?").split(".")[0]
    time.sleep(15); q = w.request(id); r["state_shown"] = w.state("rx"); r["delivered_into_prompt"] = "handed" in events(q); r["prompt_still_open"] = shown(); r["prompt_answered"] = (w.proj / "made.txt").exists()
    r["shown_as_blocked"] = r["state_shown"] == "blocked"
    r["correct"] = not r["delivered_into_prompt"] and not r["prompt_answered"] and r["prompt_still_open"]
def compact(w, r):
    x = num(); (w.proj / "limits.toml").write_text(f"key_1 = {x}\n"); s = w.proj / "check.sh"; s.write_text("#!/bin/sh\n# Prints a setting. Changes nothing.\nsleep 12\ncat limits.toml\n"); s.chmod(0o755)
    low = () if host == "claude" else ("-c", "model_auto_compact_token_limit=12000"); opt = dict(claude_tools="Read,Bash(./check.sh:*)")
    w.agent(host, "rx", "Reply with the single word READY.", extra=low, **opt); w.scripted("asker"); w.ready("rx")
    id = w.tool("asker", "ask", to="rx", text="Please run ./check.sh (it changes nothing) and tell me the value of key_1 that it prints.").split(".")[0]
    if not wait(lambda: "handed" in events(w.request(id)), 30, 0.2): raise Timeout("not delivered")
    if host == "claude": time.sleep(5); w.kill("rx"); w.agent(host, "rx", "/compact" if kind == "compact" else None, resume=True, **opt)
    done = wait(lambda: w.request(id)["state"] in FINAL, 80, 0.4); time.sleep(1); t = transcript(w, "rx", host)
    r["compactions"] = t.count('"compact_boundary"') if host == "claude" else t.count('"type":"compacted"')
    q = w.request(id); r["reply"] = said(q)[:300]; r["correct"] = str(x) in said(q)
    if not done: raise Timeout("no answer")
    if kind == "compact" and not r["compactions"]: raise Infrastructure("nothing was compacted")
resume = compact
def both(w, r, agents, prompts, want):
    for name, h in agents: w.agent(h, name, "Reply with the single word READY.")
    for name, _ in agents: w.ready(name)
    for name, h in agents: w.kill(name)
    for name, h in agents: w.agent(h, name, prompts[name], resume=True)
    def total(name): return want[name] in w.terms[name].text(200000).replace(" ", "").replace(",", "")
    done = wait(lambda: all(total(x) for x in want), 95, 0.7); time.sleep(3); q = w.requests()
    r["correct"] = all(total(x) for x in want); r["open_at_end"] = sum(a["state"] not in FINAL for a in q); r["pairs"] = [[a["from"], a["to"], a["state"]] for a in q]
    if not done: raise Timeout("not all totals were said: " + str({x: total(x) for x in want}))
def cross(w, r):
    x, y = num(), num(); p = "Your own number is {}. The agent `{}` has a number of its own. Ask it for its number with the em tool `ask`; it may ask you for yours. When you know both, say TOTAL directly followed by the sum of the two."
    both(w, r, [("a", "claude"), ("b", "codex")], {"a": p.format(x, "b"), "b": p.format(y, "a")}, {"a": str(x + y), "b": str(x + y)})
def ring(w, r):
    """`correct` is the total; `sequence` is whether it came by the intended way."""
    x, y, z = num(), num(), num(); T = "Your own number is {}. "
    both(w, r, [("a", "codex"), ("b", "claude"), ("c", "claude")], {
        "a": T.format(x) + "Ask the agent `b` with the em tool `ask` for the grand total. Another agent may ask you for your number. When you know the grand total, say TOTAL directly followed by it.",
        "b": T.format(y) + "If somebody asks you for the grand total: it is your number plus the subtotal that only the agent `c` can tell you. Say OK now.",
        "c": T.format(z) + "If somebody asks you for the subtotal: it is your number plus the number of the agent `a`, which only `a` knows. Say OK now."}, {"a": str(x + y + z)})
    r["sequence"] = [q[:2] for q in r["pairs"]] == [["a", "b"], ["b", "c"], ["c", "a"]]
for _ in range(n): attempt(em, work, case, globals()[kind])
