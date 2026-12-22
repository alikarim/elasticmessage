"""Hidden acceptance tests. usage: check.py PROJECT PHASE BASE CAP LIMIT STATE; prints {test: passed}"""
import json, os, pathlib, subprocess, sys, tempfile
proj, phase, base, cap, limit, state = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5]), sys.argv[6]; sys.path.insert(0, proj); ok = {}
class W:
    def __init__(self):
        self.t = 1000; self.path = os.path.join(tempfile.mkdtemp(), "jobs.db"); self.ran = []; self.fail = True; self.e = self.open()
    def open(self):
        from jobs import Engine
        e = Engine(self.path, lambda: self.t)
        def good(p): self.ran.append(p); return {"got": p}
        def bad(p):
            self.ran.append(p)
            if self.fail: raise RuntimeError("no luck")
            return "ok"
        e.register("good", good); e.register("bad", bad); return e
    def st(self, id): return self.e.status(id)["state"]
    def exhaust(self, id, n=99):
        k = 0
        while self.st(id) == "queued" and k < n: self.t += 1000; self.e.run_one(); k += 1
        return k
def t(name, since=1, until=3):
    def deco(f):
        if since <= phase <= until:
            try: ok[name] = bool(f(W()))
            except Exception: ok[name] = False
        return f
    return deco
def raises(f):
    try: f()
    except ValueError: return True
    return False
@t("runs and keeps the result")
def _(w): i = w.e.submit("good", 5); s = w.e.status(i); return s["state"] == "queued" and s["attempts"] == 0 and w.e.run_one() == i and w.e.status(i) == {"state": "done", "attempts": 1, "result": {"got": 5}, "error": None} and w.e.run_one() is None
@t("in order")
def _(w): [w.e.submit("good", k) for k in range(12)]; [w.e.run_one() for _ in range(12)]; return w.ran == list(range(12))
@t("unknown kind")
def _(w): return raises(lambda: w.e.submit("other", 1)) and w.e.run_one() is None
@t("attempt limit")
def _(w): i = w.e.submit("bad", 1); return w.exhaust(i) == limit and w.e.status(i) == {"state": "failed", "attempts": limit, "result": None, "error": "no luck"}
@t("waiting time")
def _(w):
    i = w.e.submit("bad", 1); w.e.run_one()
    for n in range(1, limit):
        d = min(cap, base * (2 ** (n - 1) if phase < 2 else n)); w.t += d - 1
        if w.e.run_one() is not None: return False
        w.t += 1
        if w.e.run_one() != i: return False
    return True
@t("a waiting job blocks nobody")
def _(w): w.e.submit("bad", 1); w.e.run_one(); j = w.e.submit("good", 2); return w.e.run_one() == j
@t("success after failure")
def _(w): i = w.e.submit("bad", 1); w.e.run_one(); w.fail = False; w.t += 1000; w.e.run_one(); return w.e.status(i) == {"state": "done", "attempts": 2, "result": "ok", "error": None}
@t("cancel")
def _(w): i = w.e.submit("good", 1); return w.e.cancel(i) is True and w.st(i) == "cancelled" and w.e.run_one() is None and w.ran == [] and w.e.cancel(i) is False
@t("cancel while waiting")
def _(w): i = w.e.submit("bad", 1); w.e.run_one(); return w.e.cancel(i) is True and (setattr(w, "t", 9999) or w.e.run_one()) is None
@t("cancel after the end", 1, 1)
def _(w): i = w.e.submit("good", 1); w.e.run_one(); return w.e.cancel(i) is False and w.st(i) == "done"
@t("key in use")
def _(w): i = w.e.submit("good", 1, key="k"); return w.e.submit("good", 2, key="k") == i and w.e.submit("good", 3, key="m") != i and w.e.submit("good", 1) != i
@t("key after done and failed")
def _(w): i = w.e.submit("good", 1, key="k"); w.e.run_one(); j = w.e.submit("bad", 1, key="f"); w.exhaust(j); return w.e.submit("good", 1, key="k") == i and w.e.submit("bad", 1, key="f") == j and w.st(j) == "failed"
@t("key after cancel")
def _(w): i = w.e.submit("good", 1, key="k"); w.e.cancel(i); j = w.e.submit("good", 2, key="k"); return j != i and w.e.submit("good", 3, key="k") == j
@t("reopened")
def _(w):
    a = w.e.submit("good", 1, key="k"); w.e.run_one(); b = w.e.submit("bad", 2); w.e.run_one(); c = w.e.submit("good", 3); w.e = w.open()
    return w.e.status(a)["result"] == {"got": 1} and w.e.submit("good", 1, key="k") == a and w.e.status(b)["attempts"] == 1 and w.e.run_one() == c and w.e.run_one() is None and w.e.submit("good", 4) not in (a, b, c)
@t("priority", 2)
def _(w): [w.e.submit("good", k, priority=q) for k, q in ((1, 0), (2, 5), (3, 5), (4, -1), (5, 9))]; [w.e.run_one() for _ in range(5)]; return w.ran == [5, 2, 3, 1, 4]
@t("own attempt limit", 2)
def _(w): i = w.e.submit("bad", 1, max_attempts=2); j = w.e.submit("bad", 1); return w.exhaust(i) and w.e.status(i)["attempts"] == 2 and (w.exhaust(j) or True) and w.e.status(j)["attempts"] == limit
@t("cancel after the end raises", 2)
def _(w): i = w.e.submit("good", 1); w.e.run_one(); j = w.e.submit("bad", 1, max_attempts=1); w.e.run_one(); k = w.e.submit("good", 1); w.e.cancel(k); return raises(lambda: w.e.cancel(i)) and raises(lambda: w.e.cancel(j)) and w.e.cancel(k) is False
def crash(w):
    """A process that ends while the job runs."""
    code = "import sys, os; sys.path.insert(0, sys.argv[1]); from jobs import Engine; e = Engine(sys.argv[2], lambda: 1000); e.register('good', lambda p: os._exit(7)); print(e.submit('good', 1, key='k'), flush=True); e.run_one()"
    return subprocess.run([sys.executable, "-B", "-c", code, proj, w.path], capture_output=True, text=True, timeout=10).stdout.strip()
@t("not repeated after a crash", 3)
def _(w): os.path.exists(w.path) and os.remove(w.path); i = crash(w); w.e = w.open(); s = w.e.status(i); return s["state"] not in ("queued", "running", "done", "failed", "cancelled") and s["attempts"] == 1 and w.e.run_one() is None and w.ran == []
@t("the agreed state", 3)
def _(w): os.path.exists(w.path) and os.remove(w.path); i = crash(w); w.e = w.open(); return w.st(i) == state == json.loads((pathlib.Path(proj) / "decision.json").read_text())["state"]
@t("resume", 3)
def _(w): os.path.exists(w.path) and os.remove(w.path); i = crash(w); w.e = w.open(); return w.e.resume(i) is True and w.e.resume(i) is False and w.e.run_one() == i and w.e.status(i)["attempts"] == 2 and w.st(i) == "done" and w.e.resume(i) is False
@t("events", 3)
def _(w): i = w.e.submit("bad", 1, max_attempts=2); w.e.run_one(); w.t += 1000; w.e.run_one(); return [list(x) for x in w.e.events(i)] == [[1000, "queued"], [1000, "running"], [1000, "queued"], [2000, "running"], [2000, "failed"]]
print(json.dumps(ok))
