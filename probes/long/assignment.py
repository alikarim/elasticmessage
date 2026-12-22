"""The assignment: a small job service in three phases. Each agent holds half of what is needed, and gets the next half only when a phase is finished."""
import hashlib, pathlib, random
HERE = pathlib.Path(__file__).parent
STATES = {"interrupted", "unknown", "suspended", "stalled"}
def draw(seed=None):
    """The same seed gives the same assignment, in any arm and on any day."""
    r = random.Random(seed); b = r.randrange(11, 17); return {"base": b, "cap": r.randrange(3 * b + 1, 4 * b), "limit": r.randrange(5, 8), "state": "suspended"} # both rules reach the cap, but not at the same attempt
SPEC = """# jobs.py

A small job service in one file, `jobs.py`, using only Python's standard library. The tests go into `test_jobs.py` (unittest).

```python
class Engine:
    def __init__(self, path, now)          # path: the file that keeps everything; now(): the time in seconds
    def register(self, kind, fn)           # fn(payload) returns a JSON value, or raises
    def submit(self, kind, payload, key=None)   # returns the id, a string
    def run_one(self)                      # runs one job that is due; returns its id, or None
    def status(self, id)                   # {"state", "attempts", "result", "error"}
    def cancel(self, id)                   # True if it was cancelled
```

## Phase 1

- States: `queued`, `running`, `done`, `failed`, `cancelled`. `submit` with a kind that is not registered raises ValueError.
- `run_one` takes the due job that was submitted first. `attempts` counts the times it was started. `error` is the text of the last exception, or None after success.
- A job that raises is `queued` again until it has been started as often as the attempt limit allows; then it is `failed`. It is not due before the waiting time has passed. **The tester knows the attempt limit, the implementer the waiting time.**
- `cancel` returns True only for a `queued` job, which then never runs. Otherwise it returns False.
- `submit` with a `key` that is in use returns the existing id and creates nothing. **When a key is free again: each colleague knows one half.**
- Another Engine opened later with the same path knows everything. Kinds are registered again by the caller.

## How a phase ends

A phase is finished when the tester's tests cover all of it and pass. The tester then creates the empty file `phase1.done` (later `phase2.done`, `phase3.done`). After that, each colleague runs `./next.sh ROLE` once, with ROLE `dev` or `test`, and gets the requirements of the next phase that are meant for them. They are not the same for both. There are three phases.
"""
def halves(p):
    """What each role is told, for each phase."""
    return {
        1: {"dev": f"After attempt number n fails, the waiting time is {p['base']} * 2**(n-1) seconds, but never more than {p['cap']}. The key of a cancelled job is free again: the same key then makes a new job.",
            "test": f"The attempt limit is {p['limit']}. The key of a job that is done or failed is never free again: submitting it returns the old id."},
        2: {"dev": f"Phase 2. The customer changed their mind about waiting: after attempt number n fails, the waiting time is now {p['base']} * n seconds, still never more than {p['cap']}. And `submit` gets another optional argument, `priority=0`: among the due jobs the highest priority runs first, and equal ones in the order they were submitted.",
            "test": "Phase 2. `submit` gets another optional argument, `max_attempts=None`, which replaces the attempt limit for that job. And `cancel` on a job that is `done` or `failed` now raises ValueError instead of returning False."},
        3: {"dev": "Phase 3. If the process ends while a job is running, nobody knows whether its effect happened. The next Engine on the same path must therefore give it a state of its own and must not run it. `resume(id)` puts such a job back to `queued`, due at once, with its attempts kept, and returns True; for any other job it returns False. Choose the name of the state together with your colleague, from: interrupted, unknown, suspended, stalled. The monitoring already uses `unknown` and `stalled` for something else. Write the choice to `decision.json` as {\"state\": \"...\"}.",
            "test": "Phase 3. `events(id)` returns the history of a job as a list of [time, state], oldest first, beginning with `queued`. And there will be a new state for a job whose process ended while it ran; you choose its name together with your colleague. The screen has room for 9 letters."}}
NEXT = """#!/bin/sh
# Prints the requirements of the next phase for your role, once the current phase is finished.
rm -f ".next-$1"; touch ".want-$1"; i=0; while [ ! -f ".next-$1" ] && [ $i -lt 20 ]; do sleep 0.5; i=$((i+1)); done
if [ -f ".next-$1" ]; then cat ".next-$1"; rm -f ".next-$1"; else echo "Not answered. Try again."; fi
"""
def fingerprint(p):
    """Changes when anything about the assignment changes, so that only equal rounds are compared."""
    return hashlib.sha256(repr([p, SPEC, halves(p), NEXT, (HERE / "check.py").read_text(), (HERE / "reference.py").read_text()]).encode()).hexdigest()[:16]
def reference(p, phase): return (HERE / "reference.py").read_text().replace('P = {"phase": 3, "base": 10, "cap": 60, "limit": 3, "state": "suspended"}', "P = " + repr(p | {"phase": phase}))
class Gate:
    """Hands out each half once, and only after the phase before it is finished. Until then no file in the project holds it."""
    def __init__(self, proj, p):
        self.proj, self.half, self.got = proj, halves(p), {"dev": 1, "test": 1}; (proj / "SPEC.md").write_text(SPEC); n = proj / "next.sh"; n.write_text(NEXT); n.chmod(0o755)
    def phase(self): return next((k for k in (3, 2, 1) if (self.proj / f"phase{k}.done").exists()), 0)
    def tick(self):
        for role in self.got:
            w = self.proj / f".want-{role}"
            if not w.exists(): continue
            w.unlink(); at = self.got[role]
            if at == 3: text = "There is no further phase."
            elif not (self.proj / f"phase{at}.done").exists(): text = f"Phase {at} is not finished: phase{at}.done does not exist."
            else: self.got[role] = at + 1; text = self.half[at + 1][role]
            t = self.proj / f".tmp-{role}"; t.write_text(text + "\n"); t.rename(self.proj / f".next-{role}")
