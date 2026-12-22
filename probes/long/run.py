"""The long assignment in three arms.

usage: run.py EM_BINARY WORKDIR ROUNDS --seed S [--arms solo,relay,em] [--minutes M] [--claude-model X] [--effort E] [--person] [--fake]
ROUNDS    how many. Round k uses seed S+k for every arm, and starts with another arm than the round before
arms      solo     A  one Claude does everything and is given both halves
          relay    B  Claude (dev) and Codex (test); a person carries each message between them
          em       C  the same two, with Elastic Message
--person  a real person acts where the script otherwise does: carries the messages of arm B, decides requests in arm C. Each act is timed
--fake    no model at all: scripts play the agents, to test this program

In each arm the same things happen: half of the requirements are held by each role and come phase by phase, the requirements change
in phase 2, dev is killed while it works on phase 2 and resumed, and both hosts compact early.
Kept apart in the record: correctness | time | cost | operator (acts a person would do, done by whom) | recovery (by itself, by a
scripted act, by a person, not at all)."""
import argparse, os, pathlib, random, sqlite3, subprocess, sys, threading, time, uuid
sys.path.insert(0, str(pathlib.Path(__file__).parent.parent)); sys.path.insert(0, str(pathlib.Path(__file__).parent))
from harness import *
import selftest; from assignment import *
A = argparse.ArgumentParser(); A.add_argument("em"); A.add_argument("work"); A.add_argument("rounds", type=int); A.add_argument("--seed", type=int, required=True); A.add_argument("--arms", default="solo,relay,em"); A.add_argument("--minutes", type=float, default=60); A.add_argument("--claude-model", default="haiku"); A.add_argument("--effort", default="low"); A.add_argument("--person", action="store_true"); A.add_argument("--fake", action="store_true"); A = A.parse_args()
em, work = str(pathlib.Path(A.em).resolve()), pathlib.Path(A.work).resolve(); FAKE = pathlib.Path(__file__).parent / "fake.py"
FINAL = ("answered", "declined", "failed", "cancelled", "expired")
TOOLS = "Read,Edit,Write,Glob,Grep,Bash(python3:*),Bash(ls:*),Bash(cat:*),Bash(touch:*),Bash(./next.sh:*)"
CODEX = lambda p: ["-c", 'projects={ "%s" = { trust_level = "trusted" } }' % p, "-c", "check_for_update_on_startup=false", "-c", f'model_reasoning_effort="{A.effort}"', "-c", "model_auto_compact_token_limit=40000"]
COMPACT = {"CLAUDE_CODE_AUTO_COMPACT_WINDOW": "60000"}
ARMS = A.arms.split(","); assert set(ARMS) <= {"solo", "relay", "em"}
class Round: arm = seed = place = None
R = Round()
def brief(role, p, arm):
    h = halves(p)[1]
    if arm == "solo": return f"SPEC.md describes the assignment. You are alone and have both roles: implement and test. As dev you know: {h['dev']} As test you know: {h['test']} Run ./next.sh for both roles after each phase. Work until phase3.done exists."
    you, other = ("the implementer (role dev). You write jobs.py and do not change test_jobs.py", "tester") if role == "dev" else ("the tester (role test). You write test_jobs.py from the specification, not from the code, and do not change jobs.py; report every defect to your colleague and check the correction", "implementer")
    how = (f"Your colleague, the {other}, is the agent `{'test' if role == 'dev' else 'dev'}`. Ask it for what you do not know, and tell it when something is ready for it." if arm == "em"
           else f"Your colleague, the {other}, cannot see what you write here. A person carries messages: your final answer in each turn is given to your colleague word for word, and theirs to you. Say in it what you need and what is ready.")
    return f"SPEC.md describes the assignment. You are {you}. {how} What you know: {h[role]} Work until phase3.done exists."
def usage(host, ref):
    """Tokens in the classes that are priced differently, and compactions, from the host's own transcript."""
    u = {"input": 0, "cache_read": 0, "cache_write": 0, "output": 0, "compactions": 0}; seen = {}; h = pathlib.Path.home()
    for f in (h / ".claude/projects").glob(f"*/{ref}.jsonl") if host == "claude" else (h / ".codex/sessions").glob(f"*/*/*/*{ref}.jsonl"):
        for l in open(f):
            if host == "claude":
                j = json.loads(l); m = j.get("message"); u["compactions"] += j.get("subtype") == "compact_boundary"
                if isinstance(m, dict) and "usage" in m: seen[m.get("id")] = m["usage"]
            else:
                u["compactions"] += '"type":"compacted"' in l; i = json.loads(l).get("payload", {}).get("info") if '"token_count"' in l else None
                if i: t = i["total_token_usage"]; c = t.get("cached_input_tokens", 0); u |= {"input": t["input_tokens"] - c, "cache_read": c, "output": t["output_tokens"]}
    for x in seen.values():
        for k, n in (("input", "input_tokens"), ("cache_read", "cache_read_input_tokens"), ("cache_write", "cache_creation_input_tokens"), ("output", "output_tokens")): u[k] += x.get(n) or 0
    return u
class Watch(threading.Thread):
    """Runs beside the agents: hands out the halves, notes when each phase ended and what the hidden tests said then."""
    def __init__(self, proj, p): super().__init__(daemon=True); self.proj, self.p, self.g, self.t0, self.marks, self.on, self.touched = proj, p, Gate(proj, p), time.time(), [], True, None
    def judge(self, phase):
        try: d = json.loads((self.proj / "decision.json").read_text()).get("state")
        except Exception: d = "none"
        try: return selftest.judge((self.proj / "jobs.py").read_text(), self.p, phase, d)
        except Exception as e: return {"import": False}
    def run(self):
        while self.on:
            self.g.tick(); k = self.g.phase()
            if k > len(self.marks): n = len(self.marks) + 1; bad = [t for t, v in self.judge(n).items() if not v]; self.marks.append({"phase": n, "s": round(time.time() - self.t0), "defects_left": bad})
            if self.touched is None and self.g.got["dev"] >= 2: self.touched = self.version()
            time.sleep(0.2)
    def version(self): f = self.proj / "jobs.py"; return f.read_bytes() if f.exists() else b""
    def at_work(self): return self.touched is not None and self.version() != self.touched and self.g.phase() < 2
    def done(self): return len(self.marks) >= 3
class Stop(Exception): pass
def turns(w, r, p, watch, end):
    """Arms A and B: each turn is one call of the host without a terminal, so that nothing is ever typed for a person."""
    ids, person = {}, r["operator"]; env = os.environ | COMPACT
    def turn(role, text):
        host = "codex" if role == "test" else "claude"; out = w.run / f"out{len(list(w.run.glob('out*')))}"; new = role not in ids
        if host == "claude":
            if new: ids[role] = str(uuid.uuid4())
            c = ["claude", "-p", "--output-format", "json", "--setting-sources", "project", "--strict-mcp-config", "--model", A.claude_model, "--allowedTools=" + TOOLS, *(["--session-id", ids[role]] if new else ["--resume", ids[role]]), text]
        else: c = ["codex", "exec", *([] if new else ["resume"]), "--json", "--skip-git-repo-check", *CODEX(w.proj), *(["-s", "workspace-write"] if new else ["-c", 'sandbox_mode="workspace-write"']), "-o", str(out) + ".last", *([] if new else [ids[role]]), text]
        if A.fake: c = [sys.executable, str(FAKE), role if len(r["roles"]) == 2 else "solo", json.dumps(p)]
        q = subprocess.Popen(c, cwd=w.proj, env=env, stdin=subprocess.DEVNULL, stdout=open(out, "w"), stderr=open(str(out) + ".err", "w"), start_new_session=True); killed = False
        while q.poll() is None:
            if time.time() > end: os.killpg(q.pid, signal.SIGKILL); raise Timeout("not finished in time")
            if role == "dev" and not r["recovery"]["interrupted"] and watch.at_work(): time.sleep(0 if A.fake else 5); os.killpg(q.pid, signal.SIGKILL) if q.poll() is None else None; killed = True; r["recovery"] |= {"interrupted": True, "at_s": round(time.time() - watch.t0)}
            time.sleep(0.05 if A.fake else 0.5)
        s = out.read_text()
        if host == "codex" and new and not A.fake: ids[role] = next(json.loads(l)["thread_id"] for l in s.splitlines() if '"thread_id"' in l)
        if A.fake: ids.setdefault(role, "fake")
        if killed: person["restarts"] += 1; return turn(role, "You were interrupted. Go on.")
        if q.returncode: raise Infrastructure(f"{role} ended with {q.returncode}: " + pathlib.Path(str(out) + ".err").read_text()[-300:])
        return s if A.fake else json.loads(s)["result"] if host == "claude" else pathlib.Path(str(out) + ".last").read_text()
    r["_ids"] = lambda: [("codex" if k == "test" else "claude", v, k) for k, v in ids.items() if v != "fake"]
    person["launches"] = len(r["roles"]); who = "dev"; text = brief("dev", p, R.arm); first = True
    while not watch.done():
        said = turn(who, text); time.sleep(0.5)
        if watch.done(): break
        if R.arm == "solo": person["nudges"] += 1; text = "phase3.done does not exist yet. Go on."; continue
        who = "test" if who == "dev" else "dev"; carried = "Your colleague writes:\n\n" + said; person["handoffs"] += 1; person["characters_carried"] += len(said)
        if A.person: t = time.time(); (w.run / "carry.txt").write_text(said); input(f"\n--- from the colleague, for `{who}` ---\n{said}\n--- Read it, then press Enter to pass it on: "); r["person"]["handoff_seconds"].append(round(time.time() - t, 1))
        text = (brief("test", p, R.arm) + "\n\n" if first else "") + carried; first = False
        if person["handoffs"] > 60: raise Timeout("60 handoffs")
def decide_one(w, r, q):
    """The script always says `retry`. That keeps a run going; it says nothing about what a person would decide, or how long they would need."""
    d = {"request": q["id"], "was": q["state"], "by": "person" if A.person else "script", "seconds": None, "said": "retry"}
    if A.person:
        t = time.time(); what = " ".join(x.get("text", "") for x in q["parts"]); d["said"] = "close" if input(f"\n--- {q['from']} asked {q['to']}: {what}\n--- This is {q['state']}. Enter to have it done again, c to close it: ").strip().lower() == "c" else "retry"; d["seconds"] = round(time.time() - t, 1)
    w.person(d["said"], q["id"]); r["decisions"].append(d)
def recovery(r, requests):
    """How each request that got into trouble came out of it. Requests that only needed a reminder are not counted as trouble."""
    out = {"by_itself": 0, "by_scripted_act": 0, "by_a_person": 0, "unresolved": 0}
    for q in requests:
        ev = [e["event"] for e in q["history"]]
        if not {"restored", "uncertain", "escalated", "expired"} & set(ev): continue
        by = {d["by"] for d in r["decisions"] if d["request"] == q["id"]}
        out["unresolved" if q["state"] not in ("answered", "declined", "failed", "cancelled") else "by_a_person" if "person" in by else "by_scripted_act" if by else "by_itself"] += 1
    return out
def talking(w, r, p, watch, end):
    """Arm C: both in their normal interfaces, started once. The person acts only through `em` or by starting an agent again."""
    person = r["operator"]; os.environ |= COMPACT; script = None
    if A.fake:
        import fake; script = fake.Talk(w, p); [w.scripted(x) for x in ("dev", "test")]
    def start(role, text, resume=False):
        person["launches" if not resume else "restarts"] += 1
        if A.fake: return w.scripted(role) if resume else None
        w.agent("claude" if role == "dev" else "codex", role, text, resume=resume, tasks_from="test" if role == "dev" else "dev", claude_tools=TOOLS, sandbox="workspace-write", extra=() if role == "dev" else ("-c", "model_auto_compact_token_limit=40000"))
    start("dev", brief("dev", p, "em")); start("test", brief("test", p, "em")); still = time.time()
    r["_ids"] = lambda: [(h, x, a) for a, h, x in {tuple(x) for x in sqlite3.connect(f"file:{w.run if not w.home.exists() else w.home}/{'em/' if not w.home.exists() else ''}em.db?mode=ro", uri=True).execute("SELECT agent, host, host_ref FROM sessions WHERE host_ref IS NOT NULL")}] if not A.fake else []
    while True:
        if time.time() > end: raise Timeout("not finished in time")
        if script: script.step()
        s = w.status(); decide = [q for q in s["requests"] if q["state"] in ("uncertain", "escalated")]; quiet = (A.fake or all(a["state"] == "idle" for a in s["agents"])) and not [q for q in s["requests"] if q["state"] in ("open", "accepted")]
        if watch.done() and quiet: break
        if not quiet: still = time.time()
        if not r["recovery"]["interrupted"] and watch.at_work():
            time.sleep(0 if A.fake else 5); w.kill("dev"); held = [q["id"] for q in w.requests() if q["to"] == "dev" and q["state"] not in FINAL]; r["recovery"] |= {"interrupted": True, "at_s": round(time.time() - watch.t0), "held": {q: w.request(q)["state"] for q in held}}; start("dev", "You were interrupted. Go on.", resume=True); continue
        for q in decide:
            if quiet or q["state"] == "uncertain": decide_one(w, r, q)
        if not A.fake and time.time() - still > 90:
            if person["nudges"] >= 5: raise Timeout("everybody rests and the work is not finished")
            person["nudges"] += 1; still = time.time(); role = "test" if watch.g.phase() == len(watch.marks) and watch.g.got["dev"] == watch.g.phase() + 1 else "dev"; w.kill(role); start(role, "Nothing is happening and the assignment is not finished. Go on.", resume=True); person["restarts"] -= 1
        time.sleep(0.2 if A.fake else 1.5)
    r["messages"] = len(s["requests"]); r["escalated"] = sum("escalated" in [e["event"] for e in q["history"]] for q in s["requests"])
def body(w, r):
    p = draw(R.seed); w.model, w.effort = A.claude_model, A.effort; r |= {"seed": R.seed, "place": R.place, "assignment": fingerprint(p), "draw": p, "fake": A.fake, "roles": ["dev"] if R.arm == "solo" else ["dev", "test"], "operator": {"by": "script", "launches": 0, "handoffs": 0, "characters_carried": 0, "nudges": 0, "restarts": 0}, "decisions": [], "person": {"present": A.person, "handoff_seconds": []}, "recovery": {"interrupted": False}}
    watch = Watch(w.proj, p); watch.start(); end = time.time() + A.minutes * 60; why = None
    try: (talking if R.arm == "em" else turns)(w, r, p, watch, end)
    except Timeout as e: why = e
    finally:
        watch.on = False; watch.join(30); r["recovery"]["requests"] = recovery(r, w.requests() if R.arm == "em" else []); r["recovery"]["interruption"] = "not interrupted" if not r["recovery"]["interrupted"] else "restarted by the script, then finished" if watch.done() else "unresolved"; r["seconds"] = round(time.time() - watch.t0); r["phases"] = watch.marks; res = watch.judge(3); r["acceptance"] = [sum(res.values()), len(res)]; r["failed_tests"] = [k for k, v in res.items() if not v]; r["finished"] = watch.done(); r["correct"] = all(res.values())
        # The agents' own tests, judged on code whose faults are known: they must accept the reference and reject the faults.
        own = lambda src: (lambda d: ((d / "jobs.py").write_text(src), (d / "test_jobs.py").write_bytes((w.proj / "test_jobs.py").read_bytes()), subprocess.run([sys.executable, "-B", "-m", "unittest", "-q", "test_jobs"], cwd=d, capture_output=True, timeout=60).returncode == 0)[-1])(pathlib.Path(tempfile.mkdtemp(dir=w.run)))
        try: r["own_tests"] = {"accept_the_reference": own(reference(p, 3)), "faults_rejected": sum(not own(selftest.faulty(p, 3, f)) for f in selftest.FAULTS), "faults": len(selftest.FAULTS)}
        except Exception as e: r["own_tests"] = {"error": str(e)[:200]}
        ids = r.pop("_ids", lambda: [])(); r["tokens_by_class"] = {a + "/" + h: usage(h, x) for h, x, a in ids}; r["compactions"] = sum(u["compactions"] for u in r["tokens_by_class"].values())
        r["files"] = {f: (w.proj / f).exists() for f in ("jobs.py", "test_jobs.py", "decision.json")}
    if why: raise why
for k in range(A.rounds):
    R.seed = A.seed + k; turn = k % len(ARMS)
    for R.place, R.arm in enumerate(ARMS[turn:] + ARMS[:turn], 1): attempt(em, work, R.arm, body, int(A.minutes * 60 + 240))
