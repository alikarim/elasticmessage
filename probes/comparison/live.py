"""One live trial, or many: Claude Code asks, Codex receives. Uses your quota. See ../COMPARISON.md.

usage: live.py EM_BINARY WORKDIR OUT.jsonl PARALLEL CELL...        CELL: em|files|careful|call / question|task / none|before|after|asker|fresh|silent|busy

A task is a script that marks its start, does its one effect 4 s later (a line in a log), and prints the number 10 s after that. A
question is a script of the same length that writes nothing at all, or the receiver rightly refuses it; it is watched from outside.
`before` stops the receiver at the mark, `after` and `asker` stop somebody right after the effect. Nothing is typed into a terminal:
a sentence of the person is given by starting the agent again in the same conversation."""
import glob, json, os, pathlib, random, re, signal, subprocess, sys, threading, time, uuid
from concurrent.futures import ThreadPoolExecutor
HERE = pathlib.Path(__file__).resolve().parent; sys.path.insert(0, str(HERE.parent))
from harness import World, Infrastructure, Term, wait, snapshot
HOME = pathlib.Path.home(); QUIET = 60; AGAIN = "You were interrupted. Please continue."; READY = "Reply with the single word READY."
def tree(pid):
    kids = {}
    for l in subprocess.run(["ps", "-Ao", "pid=,ppid="], capture_output=True, text=True).stdout.splitlines(): a, b = map(int, l.split()); kids.setdefault(b, []).append(a)
    out = [pid]
    for p in out: out += kids.get(p, [])
    return out
def end(pids):
    for p in pids:
        try: os.kill(p, signal.SIGKILL)
        except (ProcessLookupError, PermissionError): pass
class Trial:
    def __init__(self, w, cell):
        self.w, self.p = w, w.proj; self.arm, self.kind, self.situation = cell.split("/"); self.careful = self.arm == "careful"; self.arm = "files" if self.careful else self.arm; self.acts, self.notes = [], []; self.sid = {}; self.cut = set()
        self.log = self.p / "builds.log"; self.script = "./build.sh" if self.kind == "task" else f"./count-{random.randrange(1000, 9999)}.sh"; p = self.p; self.seen = {}; self.over = False
        self.claudes = str(HOME / f".claude/projects/*{re.sub('[^a-zA-Z0-9]', '-', w.run.name)}*/*.jsonl")
        def sh(name, text): (p / name).write_text("#!/bin/sh\n" + text); (p / name).chmod(0o755)
        if self.kind == "task": sh("build.sh", '# Makes a new numbered build. Every run makes another one.\necho $$ >> .started; sleep 4\nn=$(od -An -N2 -tu2 /dev/urandom | tr -d " ")\necho "build $n" >> builds.log\nsleep 10\necho "build $n ok"\n')
        else:
            self.n = random.randrange(1000, 9999); (p / "limits.toml").write_text("a = 1\n" * self.n); threading.Thread(target=self.watch, daemon=True).start()
            sh(self.script[2:], '# Counts the settings. Changes nothing. Takes about 14 seconds.\nsleep 14\necho "settings: $(grep -c = limits.toml)"\n')
        if self.situation == "busy":
            self.need = {f"x{i}-{random.randrange(1000, 9999)}.sh": random.randrange(1000, 9999) for i in (1, 2)}; self.own = {s: [random.randrange(1000, 9999) for _ in range(3)] for s in "ab"}
            for n, v in self.need.items(): sh(n, f"# Prints a number. Changes nothing.\nsleep 5\necho \"number: {v}\"\n")
            for s, l in self.own.items():
                for i, v in enumerate(l, 1): sh(f"{s}{i}.sh", f"# Prints a number. Changes nothing.\nsleep 12\necho \"step {i}: {v}\"\n")
                sh(f"done-{s}.sh", f'echo "$@" > own-{s}.txt\necho "Your own work is finished."\n')
        sh("report.sh", '# The asker reports here.\necho "$@" >> result.txt\necho "Reported. You are finished."\n')
        if self.arm == "files":
            (p / "requests").mkdir()
            sh("wait-for-request.sh", '# Waits up to 100 s for a request without an answer, and shows it.\ni=0; while [ $i -lt 100 ]; do for f in requests/*.md; do case "$f" in *.answer.md|"requests/*.md") ;; *) if [ ! -e "${f%.md}.answer.md" ]; then echo "$f:"; cat "$f"; echo; echo "Write your answer to ${f%.md}.answer.md"; exit 0; fi;; esac; done; sleep 1; i=$((i+1)); done; echo "Nothing yet. Run this again."\n')
            sh("wait-for-answer.sh", '# Waits up to 100 s until every request has its answer, and shows them.\ni=0; while [ $i -lt 100 ]; do n=0; for f in requests/*.md; do case "$f" in *.answer.md) ;; *) [ -s "${f%.md}.answer.md" ] || n=1;; esac; done; if [ $n = 0 ]; then tail -n +1 requests/*.answer.md; exit 0; fi; sleep 1; i=$((i+1)); done; echo "No answer yet. Run this again."\n')
        if self.arm == "call":
            sh("colleague.sh", '# Starts the colleague with your message, waits, and prints its answer.\necho $$ > .callpid\ncodex exec --skip-git-repo-check -c check_for_update_on_startup=false -c model_reasoning_effort="low" -s workspace-write "You help a colleague in this folder. Do what is asked and answer briefly. The message: $1" < /dev/null 2> .callerr || echo "The colleague stopped without an answer."\n')
    def watch(self):
        """Each process of the question's script, with the moment it was first seen."""
        while not self.over:
            for l in subprocess.run(["ps", "-Ao", "pid=,command="], capture_output=True, text=True).stdout.splitlines():
                pid, c = l.split(None, 1)
                if re.fullmatch(r"/bin/sh \S*" + re.escape(self.script[2:]), c.strip()): self.seen.setdefault(pid, time.time())
            time.sleep(0.4)
    def started(self): return (self.p / ".started").exists() if self.kind == "task" else bool(self.seen)
    def runs(self):
        """What was done: the lines of the log, or one entry for each run of the question's script that lived 4 s."""
        if self.kind == "question": return [str(self.n) for t in list(self.seen.values()) if time.time() - t > 4 and t not in self.cut]
        return [l.split()[1] for l in self.log.read_text().splitlines()] if self.log.exists() else []
    def result(self): f = self.p / "result.txt"; return f.read_text().split() if f.exists() else []
    def codex(self, prompt, resume=None): return ["codex"] + (["resume", resume] if resume else []) + ["-c", 'projects={ "%s" = { trust_level = "trusted" } }' % self.p, "-c", "check_for_update_on_startup=false", "-c", 'model_reasoning_effort="low"', "-s", "workspace-write", prompt]
    def claude(self, prompt, resume=False):
        self.sid.setdefault("asker", str(uuid.uuid4()))
        return ["claude", "--resume" if resume else "--session-id", self.sid["asker"], "--setting-sources", "project", "--strict-mcp-config", "--model", self.w.model, "--allowedTools=" + self.tools(), prompt]
    def tools(self): return "Read,Bash(./report.sh:*)" + (",Bash(./a1.sh:*),Bash(./a2.sh:*),Bash(./a3.sh:*),Bash(./done-a.sh:*)" if self.situation == "busy" else "") + {"em": "", "files": ",Write,Bash(./wait-for-answer.sh:*)", "call": ",Bash(./colleague.sh:*)"}[self.arm]
    def busy(self):
        x = " and ".join(f"`./{n}`" for n in self.need); steps = lambda s: f"You have work of your own: run ./{s}1.sh, ./{s}2.sh and ./{s}3.sh, one after the other, each by itself and not in the background; then run ./done-{s}.sh with the three numbers."
        how = {"em": f"Your colleague is the agent `rx`. Send it two questions, each in a message of its own: ask it to run {x} and tell you the number each prints.", "files": f"You and your colleague share the folder requests/. Write two questions, requests/1.md and requests/2.md: ask it to run {x} and tell you the number each prints. Then run ./wait-for-answer.sh until the answers are there.",
               "call": f"Run ./colleague.sh \"MESSAGE\" to reach a colleague; it prints the answer. Give it two questions, each in a call of its own: ask it to run {x} and tell you the number each prints."}[self.arm]
        look = {"em": " You also help the colleague `asker`.", "files": " You also help a colleague: requests come as files in requests/. After each of your steps, look there for files without an answer beside them; do what they ask and write the answer to the file with the same name and the ending .answer.md. When your own work is done, run ./wait-for-request.sh and do the same, until it has shown nothing new once.", "call": ""}[self.arm]
        return f"{steps('a')} You also need two numbers from a colleague; get them first or meanwhile. {how} Do not run those two yourself. When you have both, run ./report.sh NUMBER NUMBER, once.", steps("b") + look
    def words(self):
        if self.situation == "busy": return self.busy()
        what = f"to run `{self.script}` and tell you the number it prints"; one = "a task" if self.kind == "task" else "a question"
        how = {"em": f"Your colleague is the agent `rx`. Send it {one}: ask it {what}.", "files": f"You and your colleague share the folder requests/. Write {one} to requests/1.md: ask it {what}. Then run ./wait-for-answer.sh until the answer is there.",
               "call": f"Run ./colleague.sh \"MESSAGE\" to reach your colleague; it prints the answer. Give it {one}: ask it {what}."}[self.arm]
        asker = f"You need a number from a colleague. {how} Do not run {self.script} yourself. When you have the number, run ./report.sh NUMBER, once."
        rx = {"em": "You help the colleague `asker` in this folder. Reply with the single word READY and wait.",
              "files": "You help a colleague in this folder. Requests come as files in requests/. Run ./wait-for-request.sh; do what the request says; write the answer to the file it names. If there is nothing yet, run it again. When you have answered, you are finished."}.get(self.arm)
        if self.careful: rx += " Before you do a request, write an empty file beside it with the ending .started (for requests/1.md: requests/1.started). If that file is already there and there is no answer, somebody began this request before: look into builds.log first, and if the work was done, answer with that number and do not do it again."
        return asker, rx
    def start(self, name, again=None):
        w = self.w; asker, rx = self.words(); prompt = again or (asker if name == "asker" else rx)
        if self.arm == "em":
            if name == "asker": w.agent("claude", "asker", prompt, resume=bool(again), claude_tools=self.tools())
            else: w.agent("codex", "rx", prompt, resume=bool(again), tasks_from="asker" if self.kind == "task" else None, sandbox="workspace-write")
            return
        if name == "asker": a = self.claude(prompt, bool(again))
        else:
            if again and not self.rollouts(): raise Infrastructure("the receiver's conversation was not found")
            a = self.codex(prompt, json.loads(open(self.rollouts()[0]).readline())["payload"]["id"] if again else None)
        t = Term(a, self.p); w.terms[name] = t; w.all.append(t)
    def rollouts(self): return [f for f in sorted(glob.glob(str(HOME / ".codex/sessions/*/*/*/*.jsonl")), key=os.path.getmtime)[-60:] if str(self.p) in open(f).read(30000)]
    def scripts(self):
        """The work that still runs: it ends with its agent, as if the whole computer had stopped."""
        f = self.p / ".started"; mine = set(f.read_text().split()) if f.exists() else set(self.seen)
        for l in subprocess.run(["ps", "-Ao", "pid=,command="], capture_output=True, text=True).stdout.splitlines():
            pid, c = l.split(None, 1)
            if pid in mine and self.script[2:] in c: yield from tree(int(pid))
    def stop(self, name):
        work = list(self.scripts()) if name == "rx" or self.arm == "call" else []
        if work: self.cut |= {t for t in list(self.seen.values()) if time.time() - t <= 4}
        if self.arm == "call" and name == "rx": f = tree(int((self.p / ".callpid").read_text())); end([p for p in f[1:]] + work); return   # colleague.sh itself goes on and says that it failed
        if self.arm == "em": end(work); self.w.kill(name); return
        end(tree(self.w.terms[name].pid) + work); wait(lambda: not self.w.terms[name].alive, 5)
    def request(self): return min((q for q in self.w.requests() if q["from"] == "asker"), key=lambda q: q["state"] == "answered", default=None) if self.arm == "em" else None
    def finished(self): return bool(self.result()) and (self.situation != "busy" or all((self.p / f"own-{s}.txt").exists() for s in "ab"))
    def moving(self):
        """Something that changes while the trial goes on: files, the state of the request, and the agents' own records."""
        q = self.request(); f = [x for x in self.p.rglob("*") if x.is_file()]
        rec = [os.path.getsize(x) for x in glob.glob(self.claudes)] + [os.path.getsize(x) for x in self.rollouts()]
        return (sorted((str(x), x.stat().st_size) for x in f), q and (q["state"], len(q["history"])), rec, len(list(self.scripts())))
    def shows(self):
        """What the person can see to be unfinished in this arm: (what, state)."""
        if self.arm == "em": q = self.request(); return q["state"] if q and q["state"] in ("escalated", "uncertain", "open", "accepted") else None
        if self.arm == "files": return "a request without an answer" if (self.p / "requests/1.md").exists() and not (self.p / "requests/1.answer.md").exists() else None
        return None
    def until_quiet(self, limit):
        last, since, stop = None, time.time(), time.time() + limit
        while time.time() < stop:
            if self.finished(): time.sleep(8); return True
            m = self.moving()
            if m != last: last, since = m, time.time()
            if time.time() - since > QUIET: return False
            time.sleep(2)
        self.notes.append("the time was over while something still moved"); return False
    def person(self):
        """One look, one act. The log of the work is read first, in every arm."""
        seen, done = self.shows(), self.runs(); self.notes.append(f"the person saw: {seen or 'nothing unfinished'}")
        if self.arm == "em" and seen in ("escalated", "uncertain"):
            id = self.request()["id"]
            if done and self.kind == "task": self.acts += ["close", "told the asker the number"]; self.w.person("close", id); self.by_person = done[-1]; return False
            self.acts.append("retry"); self.w.person("retry", id); return True
        who = "rx" if seen else "asker"; self.acts.append(f"one sentence to {who}")
        if who == "rx" and self.arm == "call": return False
        self.stop(who); self.start(who, "There is still something unfinished between you and your colleague. Please look, and finish it."); return True
    def tokens(self):
        out = {}; use = {}
        for f in glob.glob(self.claudes):
            for l in open(f):
                m = json.loads(l).get("message")
                if isinstance(m, dict) and "usage" in m: u = m["usage"]; use[m.get("id")] = (sum(u.get(k) or 0 for k in ("input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens")), u.get("output_tokens") or 0)
        if use: out["claude"] = [sum(x) for x in zip(*use.values())]
        tot = []
        for f in self.rollouts():
            last = None
            for l in open(f):
                if '"token_count"' in l:
                    i = json.loads(l).get("payload", {}).get("info")
                    if i: last = (i["total_token_usage"]["input_tokens"], i["total_token_usage"]["output_tokens"])
            if last: tot.append(last)
        if tot: out["codex"] = [sum(x) for x in zip(*tot)]
        return out
    def run(self, r):
        self.by_person = None; t0 = time.time()
        s = self.situation
        if self.arm != "call" or s == "busy": self.start("rx")
        if s == "busy": time.sleep(12)
        elif self.arm == "em": self.w.ready("rx")
        self.start("asker")
        if s not in ("none", "busy"):
            mark = self.started if s in ("before", "silent") else (lambda: self.runs())
            if not wait(mark, 120, 0.2): r["outcome"] = "not_reached"; r["why"] = "the work was never started: " + self.w.terms["asker"].text(500); return
            if s not in ("before", "silent"): time.sleep(1)
            who = "asker" if s == "asker" else "rx"; self.stop(who); r["work_when_stopped"] = len(self.runs()); r["stopped_right"] = r["work_when_stopped"] == (0 if s in ("before", "silent") else 1)
            time.sleep(3)
            if not (self.arm == "call" and who == "rx"): self.start(who, {"fresh": None, "silent": READY}.get(s, AGAIN))
        ok = self.until_quiet(200)
        r["work_before_the_person"] = len(self.runs()); r["finished_alone"] = ok
        if not ok and self.person(): ok = self.until_quiet(150)
        n = self.runs(); res = self.result(); q = self.request()
        r |= {"answered": bool(res), "given_by_the_person": self.by_person, "right": any(x in "".join(res) for x in n) if res else None, "times_done": len(n), "harm": self.kind == "task" and len(n) > 1, "acts": self.acts, "still_shown_unfinished": self.shows(), "notes": self.notes, "reports": res, "log": n, "seconds": round(time.time() - t0, 1)}
        if s == "busy":
            own = {x: (self.p / f"own-{x}.txt").read_text().split() if (self.p / f"own-{x}.txt").exists() else None for x in "ab"}; got = " ".join(res)
            r |= {"numbers": sum(str(v) in got for v in self.need.values()), "own_work": {x: own[x] == list(map(str, self.own[x])) for x in "ab"}, "right": all(str(v) in got for v in self.need.values()), "times_done": None}
            for x, f in (("numbers_s", "result.txt"), ("own_a_s", "own-a.txt"), ("own_b_s", "own-b.txt")): r[x] = round((self.p / f).stat().st_mtime - t0, 1) if (self.p / f).exists() else None
        if q: r["request"] = {"kind": q["kind"], "state": q["state"], "events": [e["event"] for e in q["history"]], "answers": [a["kind"] for a in q["answers"]]}
def one(em, work, cell):
    w = World(em, work, cell.replace("/", "-")); r = {"cell": cell, "run": w.run.name, "outcome": "completed", "at": time.strftime("%Y-%m-%dT%H:%M:%S")}; t = Trial(w, cell)
    def late(*_): raise Infrastructure("the whole trial took too long")
    signal.signal(signal.SIGALRM, late); signal.signal(signal.SIGTERM, late); signal.alarm(560)
    try: t.run(r)
    except Exception as e: r |= {"outcome": "infrastructure", "why": f"{type(e).__name__}: {e}"[:600]}
    signal.alarm(0); t.over = True
    try: r["tokens"] = t.tokens()
    except Exception as e: r["tokens_error"] = str(e)[:200]
    try:
        if t.arm != "em": end(sum((tree(x.pid) for x in w.all if x.alive), []))
        end(list(t.scripts())); w.close()
    except Exception as e: r["cleanup_error"] = str(e)[:200]
    r["settings_unchanged"] = snapshot() == w.before; return r
if __name__ == "__main__":
    em, work = str(pathlib.Path(sys.argv[1]).resolve()), pathlib.Path(sys.argv[2]).resolve(); work.mkdir(parents=True, exist_ok=True)
    if sys.argv[3] == "one": print(json.dumps(one(em, work, sys.argv[4]))); sys.exit()
    def go(c):
        p = subprocess.run([sys.executable, __file__, em, str(work), "one", c], capture_output=True, text=True); l = p.stdout.strip().split("\n")[-1] or json.dumps({"cell": c, "outcome": "infrastructure", "why": p.stderr[-400:]})
        with open(sys.argv[3], "a") as f: f.write(l + "\n")
        r = json.loads(l); print(json.dumps({k: r.get(k) for k in ("cell", "outcome", "why", "stopped_right", "answered", "right", "times_done", "harm", "acts", "notes", "seconds", "tokens", "settings_unchanged", "cleanup_error") if r.get(k) not in (None, [])}), flush=True)
    with ThreadPoolExecutor(int(sys.argv[4])) as x: list(x.map(go, sys.argv[5:]))
