"""Packs the suite into one file that needs only Python: build.py [FILE]. The same content gives the same bytes."""
import hashlib, io, json, pathlib, sys, tomllib, zipfile
ROOT = pathlib.Path(__file__).parent.parent.parent
def lines(p): return [json.loads(l) for l in p.read_text(encoding="utf-8").split("\n") if l]
def suite():
    d = tomllib.loads((ROOT / "tests/coverage/requirements.toml").read_text(encoding="utf-8")); R = {k: v for k, v in d.items() if k.startswith("EM-")}
    kinds = ("positive", "negative", "boundary", "recovery"); tests = lambda r: [t for k in kinds for t in r.get(k, [])]
    s = {"version": d["version"], "areas": d["areas"],
         "requirements": {i: {"rule": r["rule"], "area": d["areas"][i[3:6]], "method": r.get("method", "deterministic"), "portable": any(not t.startswith("rust:") for t in tests(r))} for i, r in R.items()},
         "traces": [{"name": f.stem, "rules": L[0]["rules"], "steps": L[1:]} for f in sorted((ROOT / "tests/behaviour/vectors").glob("*.jsonl")) for L in [lines(f)]],
         "messages": [{k: m[k] for k in ("case", "rules", "message", "answer")} for m in lines(ROOT / "tests/messages/cases.jsonl")]}
    return json.dumps(s | {"suite": hashlib.sha256(json.dumps(s, sort_keys=True).encode()).hexdigest()[:12]}) # escaped: a trace holds half a surrogate pair
def pack():
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w") as z:
        for name, data in (("__main__.py", (pathlib.Path(__file__).parent / "__main__.py").read_text(encoding="utf-8")), ("em_suite/__init__.py", ""), ("em_suite/suite.json", suite()), ("LICENSE", (ROOT / "LICENSE").read_text(encoding="utf-8"))):
            i = zipfile.ZipInfo(name, (2000, 1, 1, 0, 0, 0)); i.external_attr = 0o644 << 16; i.create_system = 3; z.writestr(i, data)
    return b"#!/usr/bin/env python3\n" + b.getvalue()
if __name__ == "__main__":
    f = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/em-conform"); f.write_bytes(pack()); f.chmod(0o755); print(f"{f}: {f.stat().st_size // 1000} KB")
