"""Without any model: the reference passes every hidden test in every phase, and each of these faults is caught by one."""
import json, pathlib, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from assignment import *
FAULTS = {"order": ('(-j["priority"], j["n"], id)', '(-j["priority"], id, id)'), "priority": ('(-j["priority"], j["n"], id)', '(j["priority"], j["n"], id)'), "limit off by one": ('n >= j["limit"]', 'n > j["limit"]'), "own limit ignored": ('max_attempts or P["limit"]', 'P["limit"]'),
    "old waiting time": ('if P["phase"] < 2 else n', 'if P["phase"] < 9 else n'), "no cap": ('min(P["cap"], ', 'max(0, '), "due too early": ('j["due"] <= self.now()', 'j["due"] <= self.now() + 1'), "key kept after cancel": ('self.d["keys"].pop(j["key"], None)', 'pass'),
    "key freed after failure": ('self._set(id, "failed")', 'self._set(id, "failed"); self.d["keys"].pop(j["key"], None)'), "error kept": ('j["error"] = None; ', ''), "cancel is silent": ('if j["state"] in ("done", "failed") and P["phase"] >= 2', 'if False'), "crash repeats": ('P["state"] if P["phase"] >= 3 else "queued")', '"queued")'),
    "other name": ('P["state"] if P["phase"] >= 3 else "queued")', '"interrupted")'), "resume anything": ('if j["state"] != P["state"]: return False', ''), "resume resets": ('j["due"] = self.now(); self._set(id, "queued"); self._save(); return True', 'j["due"] = self.now(); j["attempts"] = 0; self._set(id, "queued"); self._save(); return True'),
    "nothing kept": ('with open(self.path + ".new", "w") as f: json.dump(self.d, f)\n        os.replace(self.path + ".new", self.path)', 'pass'), "start not saved": ('self._set(id, "running"); self._save()', 'self._set(id, "running")'), "running not in the history": ('.append([self.now(), state])', '.append([self.now(), state]) if state != "running" else None'), "any kind": ('if kind not in self.kinds: raise ValueError(kind)', '')}
def faulty(p, phase, name): a, b = FAULTS[name]; t = reference(p, phase); assert t.count(a) == 1, (name, t.count(a)); return t.replace(a, b)
def judge(source, p, phase, state=None):
    d = pathlib.Path(tempfile.mkdtemp()); (d / "jobs.py").write_text(source); (d / "decision.json").write_text(json.dumps({"state": state or p["state"]}))
    r = subprocess.run([sys.executable, "-B", str(HERE / "check.py"), str(d), str(phase), *(str(p[k]) for k in ("base", "cap", "limit", "state"))], capture_output=True, text=True, timeout=60); return json.loads(r.stdout) if r.returncode == 0 else {"import": False}
if __name__ == "__main__":
    bad = 0
    with ThreadPoolExecutor(4) as x:
        for phase in (1, 2, 3):
            for r in x.map(lambda _: judge(reference(q := draw(), phase), q, phase), range(6)): bad += not all(r.values()); print(phase, len(r), [k for k, v in r.items() if not v]) if not all(r.values()) else None
            print(f"phase {phase}: the reference passes {len(r)} tests, 6 random assignments")
        p = draw()
        for name, r in zip(FAULTS, x.map(lambda f: judge(faulty(p, 3, f), p, 3), FAULTS)): caught = [k for k, v in r.items() if not v]; bad += not caught; print(("caught    " if caught else "NOT CAUGHT"), name, caught[:3])
        for a, b in ((1, 2), (2, 1), (2, 3)): r = judge(reference(p, a), p, b); bad += all(r.values()); print(f"the solution of phase {a} fails phase {b} in", sum(not v for v in r.values()))
    print("OK" if not bad else f"{bad} PROBLEMS"); sys.exit(bool(bad))
