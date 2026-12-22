"""Plays the agents without a model, to test run.py. As a program: one turn of a role in arms A and B. As a module: Talk plays both in arm C."""
import json, pathlib, subprocess, sys, time
sys.path.insert(0, str(pathlib.Path(__file__).parent)); from assignment import *
TESTS = """import os, tempfile, unittest
from jobs import Engine
class T(unittest.TestCase):
    def test_order(self):
        ran = []; e = Engine(os.path.join(tempfile.mkdtemp(), "j"), lambda: 1); e.register("a", ran.append); [e.submit("a", i) for i in range(3)]; [e.run_one() for i in range(3)]; self.assertEqual(ran, [0, 1, 2])
    def test_kind(self): self.assertRaises(ValueError, Engine(os.path.join(tempfile.mkdtemp(), "j"), lambda: 1).submit, "none", 1)
"""
def write(proj, p, phase):
    (proj / "jobs.py").write_text(reference(p, phase))
    if phase == 3: (proj / "decision.json").write_text(json.dumps({"state": p["state"]}))
def at(proj): return next((k for k in (3, 2, 1) if (proj / f"phase{k}.done").exists()), 0)
def more(proj, role): return subprocess.run(["./next.sh", role], cwd=proj, capture_output=True, text=True).stdout
def dev(proj, p):
    k = at(proj) + 1
    if k > 3: return
    if k > 1: more(proj, "dev")
    write(proj, p, k); time.sleep(0.7) # long enough to be killed
def test(proj, p):
    k = at(proj) + 1
    if k > 1: more(proj, "test")
    (proj / "test_jobs.py").write_text(TESTS); (proj / f"phase{k}.done").touch()
class Talk:
    def __init__(self, w, p): self.w, self.p, self.k, self.ask = w, p, 1, None
    def step(self):
        w, k = self.w, self.k
        if k > 3 or self.ask and w.request(self.ask)["state"] == "uncertain": return
        if not self.ask:
            if k > 1: more(w.proj, "dev"), more(w.proj, "test"); time.sleep(0.5)
            self.ask = w.tool("test", "ask", to="dev", text=f"Is phase {k} ready?").split(".")[0]; w.tool("dev", "inbox"); write(w.proj, self.p, k); return
        w.tool("dev", "answer", id=self.ask, text="Yes."); w.tool("test", "inbox"); (w.proj / "test_jobs.py").write_text(TESTS); (w.proj / f"phase{k}.done").touch(); self.ask = None; self.k += 1; time.sleep(0.5)
if __name__ == "__main__":
    role, p, proj = sys.argv[1], json.loads(sys.argv[2]), pathlib.Path.cwd()
    for _ in range(3 if role == "solo" else 1):
        if role in ("solo", "dev"): dev(proj, p)
        if role in ("solo", "test"): test(proj, p); time.sleep(0.5)
    print("It is ready for you.")
