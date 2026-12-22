"""One correct solution for each phase. Never shown to an agent. P is filled in by assignment.py."""
P = {"phase": 3, "base": 10, "cap": 60, "limit": 3, "state": "suspended"}
import json, os

class Engine:
    def __init__(self, path, now):
        self.path, self.now, self.kinds = path, now, {}
        self.d = json.load(open(path)) if os.path.exists(path) else {"n": 0, "jobs": {}, "keys": {}}
        for id, j in self.d["jobs"].items():
            if j["state"] == "running": self._set(id, P["state"] if P["phase"] >= 3 else "queued")
        self._save()
    def _save(self):
        with open(self.path + ".new", "w") as f: json.dump(self.d, f)
        os.replace(self.path + ".new", self.path)
    def _set(self, id, state):
        self.d["jobs"][id]["state"] = state; self.d["jobs"][id]["events"].append([self.now(), state])
    def register(self, kind, fn): self.kinds[kind] = fn
    def submit(self, kind, payload, key=None, priority=0, max_attempts=None):
        if kind not in self.kinds: raise ValueError(kind)
        if key is not None and key in self.d["keys"]: return self.d["keys"][key]
        self.d["n"] += 1; id = f"job-{self.d['n']}"
        self.d["jobs"][id] = {"n": self.d["n"], "kind": kind, "payload": payload, "key": key, "priority": priority, "limit": max_attempts or P["limit"], "due": self.now(), "attempts": 0, "result": None, "error": None, "events": []}
        self._set(id, "queued")
        if key is not None: self.d["keys"][key] = id
        self._save(); return id
    def run_one(self):
        due = [(-j["priority"], j["n"], id) for id, j in self.d["jobs"].items() if j["state"] == "queued" and j["due"] <= self.now() and j["kind"] in self.kinds]
        if not due: return None
        id = min(due)[2]; j = self.d["jobs"][id]; j["attempts"] += 1; self._set(id, "running"); self._save()
        try: j["result"] = self.kinds[j["kind"]](j["payload"]); j["error"] = None; self._set(id, "done")
        except Exception as e:
            j["error"] = str(e); n = j["attempts"]
            if n >= j["limit"]: self._set(id, "failed")
            else: j["due"] = self.now() + min(P["cap"], P["base"] * (2 ** (n - 1) if P["phase"] < 2 else n)); self._set(id, "queued")
        self._save(); return id
    def status(self, id): return {k: self.d["jobs"][id][k] for k in ("state", "attempts", "result", "error")}
    def cancel(self, id):
        j = self.d["jobs"][id]
        if j["state"] in ("done", "failed") and P["phase"] >= 2: raise ValueError(j["state"])
        if j["state"] != "queued": return False
        self._set(id, "cancelled")
        if j["key"] is not None: self.d["keys"].pop(j["key"], None)
        self._save(); return True
    def resume(self, id):
        j = self.d["jobs"][id]
        if j["state"] != P["state"]: return False
        j["due"] = self.now(); self._set(id, "queued"); self._save(); return True
    def events(self, id): return self.d["jobs"][id]["events"]
