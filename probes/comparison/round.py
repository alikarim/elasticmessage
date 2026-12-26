"""The round of 100, see ../COMPARISON.md. usage: round.py EM WORKDIR OUT.jsonl PARALLEL [FIRST LAST]   Goes on where OUT.jsonl ends: a trial that is already there and
was no fault of the setup is not run again."""
import collections, json, os, pathlib, random, subprocess, sys, threading
from concurrent.futures import ThreadPoolExecutor
HERE = pathlib.Path(__file__).resolve().parent; ARMS = ["em", "files", "careful", "call"]
def order():
    r = random.Random(20261226); out = []
    for n in range(10):
        for case in ["task/fresh", "question/silent"] + (["task/none"] if n % 2 == 0 else []): a = ARMS[:]; r.shuffle(a); out += [f"{x}/{case}" for x in a]
    return out
def main():
    em, work, out, par = sys.argv[1:5]; O = order(); assert len(O) == 100; a, b = map(int, sys.argv[5:7]) if len(sys.argv) > 6 else (1, 100)
    have = collections.Counter(r["cell"] for r in map(json.loads, open(out)) if r["outcome"] != "infrastructure") if os.path.exists(out) else {}
    todo = []; n = collections.Counter()
    for i, c in enumerate(O, 1):
        n[c] += 1
        if n[c] > have.get(c, 0) and a <= i <= b: todo.append((i, c))
    print(len(todo), "to do", flush=True); lock = threading.Lock(); bad = [0]; stop = []
    def go(x):
        if stop: return
        i, c = x; p = subprocess.run([sys.executable, str(HERE / "live.py"), em, work, "one", c], capture_output=True, text=True)
        try: r = json.loads(p.stdout.strip().split("\n")[-1])
        except ValueError: r = {"cell": c, "outcome": "infrastructure", "why": p.stderr[-400:]}
        with lock:
            open(out, "a").write(json.dumps(r | {"n": i}) + "\n"); bad[0] = 0 if r["outcome"] == "completed" else bad[0] + 1
            print(i, c, r["outcome"], {k: r.get(k) for k in ("answered", "right", "times_done", "finished_alone", "acts", "seconds")}, str(r.get("why", ""))[:160], flush=True)
            if bad[0] >= 4: stop.append("four in a row were not completed")
            if r.get("settings_unchanged") is False: stop.append("a settings file has changed")
    with ThreadPoolExecutor(int(par)) as e: list(e.map(go, todo))
    print("STOPPED: " + stop[0] if stop else "finished")
if __name__ == "__main__": main()
