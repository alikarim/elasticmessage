"""What the live trials share. Every attempt gives one record with an `outcome`, also when the script itself fails:
completed | timeout | sender_refused | receiver_refused | infrastructure. Whether a completed trial was *right* is a separate field."""
import json, os, pathlib, random, shutil, signal, sqlite3, subprocess, sys, tempfile, time, traceback
from term import Term, wait
STANDIN = '#!/bin/sh\nwhile :; do while read -r l; do eval "$l"; done < "$AGENT_DO"; done\n'
class Infrastructure(Exception): pass
class Timeout(Exception): pass
def snapshot():
    h = pathlib.Path.home(); return {str(p): p.read_bytes() for p in [h / ".codex/config.toml", h / ".codex/hooks.json", *(h / ".codex/rules").glob("*"), *(h / ".claude").glob("settings*.json"), h / ".claude/CLAUDE.md"] if p.is_file()}
class World:
    def __init__(self, em, work, case):
        self.em, self.run = em, pathlib.Path(tempfile.mkdtemp(prefix=case + "-", dir=work)); self.home = pathlib.Path(tempfile.mkdtemp(prefix="em", dir="/private/tmp"))
        self.proj = self.run / "proj"; self.proj.mkdir(); self.terms = {}; self.all = []; self.before = snapshot(); self.model, self.effort = "haiku", "low"
    def agent(self, host, name, prompt=None, resume=False, tasks_from=None, claude_tools="Read", sandbox="read-only", extra=()):
        a = [self.em, "--home", str(self.home), "run", host, "--name", name] + (["--tasks-from", tasks_from] if tasks_from else []) + (["--resume"] if resume else []) + ["--"]
        if host == "claude": a += ["--setting-sources", "project", "--strict-mcp-config", "--model", self.model, "--allowedTools=" + claude_tools]
        else: a += ["-c", 'projects={ "%s" = { trust_level = "trusted" } }' % self.proj, "-c", "check_for_update_on_startup=false", "-c", f'model_reasoning_effort="{self.effort}"'] + ([] if resume else ["-s", sandbox])
        t = Term(a + list(extra) + ([prompt] if prompt else []), self.proj); self.terms[name] = t; self.all.append(t); return t
    def ready(self, name):
        if not wait(lambda: self.state(name) == "idle" and "READY" in self.terms[name].text(20000).replace("word READY", ""), 50, 0.5): raise Infrastructure(f"{name} did not get ready: " + self.terms[name].text(400))
        time.sleep(1.5)
    def scripted(self, name):
        """A sender without a model: a shell named `claude`, started by `em run` like any agent."""
        b = self.run / "bin"; b.mkdir(exist_ok=True); (b / "claude").write_text(STANDIN); (b / "claude").chmod(0o755); do = self.run / f"{name}.do"; do.unlink(missing_ok=True); os.mkfifo(do)
        old = os.environ["PATH"]; os.environ |= {"PATH": f"{b}:{old}", "AGENT_DO": str(do)}
        try: t = Term([self.em, "--home", str(self.home), "run", "claude", "--name", name], self.proj)
        finally: os.environ["PATH"] = old; del os.environ["AGENT_DO"]
        self.terms[name] = t; self.all.append(t)
        if not wait(lambda: self.state(name), 15, 0.2): raise Infrastructure(f"{name} did not start")
    def tool(self, name, tool, **args):
        out = self.run / f"r{random.randrange(10**9)}"; q = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}}).replace("'", "'\\''")
        with open(self.run / f"{name}.do", "w") as f: f.write(f"echo '{q}' | '{self.em}' --home '{self.home}' mcp > {out}.t; mv {out}.t {out}\n")
        if not wait(out.exists, 15, 0.1): raise Infrastructure("no result from a scripted tool call")
        r = json.loads(out.read_text())["result"]; t = r["content"][0]["text"]
        if r.get("isError"): raise Infrastructure("refused by the broker: " + t)
        return t
    def person(self, *cmd):
        """The person's own command, in a terminal."""
        t = Term([self.em, "--home", str(self.home), *cmd], self.proj); wait(lambda: not t.alive, 10, 0.1); return t.text(500)
    def status(self): return json.loads(subprocess.run([self.em, "--home", str(self.home), "status", "--all", "--json"], capture_output=True, text=True, timeout=15).stdout or '{"agents":[],"requests":[]}')
    def state(self, name): return next((a["state"] for a in self.status()["agents"] if a["name"] == name), None)
    def requests(self): return self.status()["requests"]
    def request(self, id): return next(q for q in self.requests() if q["id"] == id)
    def kill(self, name):
        """As if the terminal and everything in it vanished."""
        os.killpg(self.terms[name].pid, signal.SIGKILL)
        def left(): return [l for l in subprocess.run(["ps", "-Ao", "command"], capture_output=True, text=True).stdout.splitlines() if str(self.home) in l and f"`{name}`" in l and "app-server" in l]
        if not wait(lambda: self.state(name) == "gone" and not left(), 25, 0.3): raise Infrastructure(f"{name} did not go away")
    def tokens(self):
        """What the hosts recorded for each real conversation: [input including cached, output]."""
        out = {}
        for agent, host, ref in {tuple(x) for x in sqlite3.connect(f"file:{self.home}/em.db?mode=ro", uri=True).execute("SELECT agent, host, host_ref FROM sessions WHERE host_ref IS NOT NULL")}:
            use = {}
            if host == "claude":
                for f in (pathlib.Path.home() / ".claude/projects").glob(f"*/{ref}.jsonl"):
                    for l in open(f):
                        m = json.loads(l).get("message")
                        if isinstance(m, dict) and "usage" in m: u = m["usage"]; use[m.get("id")] = (sum(u.get(k) or 0 for k in ("input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens")), u.get("output_tokens") or 0)
            else:
                for f in (pathlib.Path.home() / ".codex/sessions").glob(f"*/*/*/*{ref}.jsonl"):
                    for l in open(f):
                        i = json.loads(l).get("payload", {}).get("info") if '"token_count"' in l else None
                        if i: use = {0: (i["total_token_usage"]["input_tokens"], i["total_token_usage"]["output_tokens"])}
            if use: out[agent] = [sum(x) for x in zip(*use.values())]
        return out
    def close(self):
        for t in self.all: t.close()
        for j, t in enumerate(self.all): (self.run / f"screen{j}.txt").write_text(t.text(200000))
        try: os.kill(int((self.home / "broker.pid").read_text()), signal.SIGTERM)
        except (OSError, ValueError): pass
        shutil.copytree(self.home, self.run / "em", ignore=lambda d, f: [x for x in f if x.endswith(".sock")]); shutil.rmtree(self.home)
def attempt(em, work, case, body, seconds=165):
    """Runs body(world, record) and prints the record whatever happens."""
    r = {"case": case, "outcome": "infrastructure"}; w = None; t0 = time.time()
    def late(*_): raise Timeout("the whole trial took too long")
    signal.signal(signal.SIGALRM, late); signal.alarm(seconds)
    try: w = World(em, work, case); r["run"] = w.run.name; r["outcome"] = "completed"; body(w, r)
    except Timeout as e: r |= {"outcome": "timeout", "why": str(e)}
    except Exception as e: r |= {"outcome": "infrastructure", "why": f"{type(e).__name__}: {e}"[:600], "where": traceback.format_exc()[-300:]}
    signal.alarm(0)
    if w:
        try:
            r["requests"] = [{"from": q["from"], "to": q["to"], "kind": q["kind"], "state": q["state"], "reminders": q["reminders"], "events": [e["event"] for e in q["history"]], "answers": [a["kind"] for a in q["answers"]]} for q in w.requests()]; r["tokens"] = w.tokens()
        except Exception as e: r["accounting_error"] = str(e)[:200]
        try: w.close()
        except Exception as e: r["cleanup_error"] = str(e)[:200]
        r["settings_unchanged"] = snapshot() == w.before
    r["trial_s"] = round(time.time() - t0, 1); print(json.dumps(r), flush=True)
