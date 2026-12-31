"""Runs the tests, breaks the rules and writes the result. Called by coverage.py."""
import json, subprocess, sys
from collections import Counter
import coverage as c
SAY = {"verified": "Verified", "tested": "Tested", "failing": "Fails", "untested": "Not tested", "behavioural": "Not measured enough", "reviewed": "Not reviewed", "later": "Not in force yet"}

def measure(R):
    subprocess.run(["cargo", "build", "--offline", "--locked", "--target-dir", str(c.ROOT / "target"), "-q", "--release", "--example", "trace", "--example", "messages"], cwd=c.ROOT, check=True)
    ex = c.ROOT / "target/release/examples"
    # Test-clock builds must not replace the ordinary CLI while another suite is using it.
    with c.ThreadPoolExecutor(5) as x:
        jobs = [x.submit(c.failed_traces, [str(ex / "trace")]), x.submit(c.failed_messages, [str(ex / "messages")]), x.submit(c.failed_traces, ["node", str(c.BROKER)]), x.submit(c.failed_messages, ["node", str(c.READER)]), x.submit(c.failed_rust, c.ROOT, None, c.WORK / "baseline")]
        a, b, d, e, f = [j.result() for j in jobs]
    return {"Rust": a | b | f, "JavaScript": d | e}, c.try_breaks(R)

def write(d, R, pages, unused):
    failed, seen = measure(R); out = {}; idle = []; quiet = []
    for id, r in R.items():
        tests = {k: r[k] for k in c.KINDS if r.get(k)}; all_ = {t for l in tests.values() for t in l}; noticed = set().union(*(x for _, _, x in seen[id])) if seen[id] else set()
        quiet += [(id, key, b[-1][:80]) for key, b, x in seen[id] if not x]; idle += [(id, t) for t in sorted(all_ - noticed)] if seen[id] else []
        bad = sorted(all_ & (failed["Rust"] | failed["JavaScript"]))
        how = r.get("method", "deterministic"); s = how if how in ("behavioural", "reviewed", "later") else ("failing" if bad else "untested" if not all_ else "verified" if seen[id] and all(x for _, _, x in seen[id]) else "tested")
        out[id] = {"rule": r["rule"], "status": s, "method": how, "portable": any(not t.startswith("rust:") for t in all_), "tests": tests, "breaks": len(seen[id]), "noticed": sum(bool(x) for _, _, x in seen[id]), "specification": [f"{c.FILES[p].name}:{n}" for q in r["says"] for p, n, _ in c.where(q)]} | ({"code": "{}{}".format(*[(f, f":{n}" if n else "") for f, n in [c.code_at(r['code'])]][0])} if "code" in r else {}) | ({"note": r["note"]} if "note" in r else {})
    areas = {}
    for id, r in out.items(): areas.setdefault(id[3:6], []).append(r)
    summary = {d["areas"][a]: {"requirements": len(l)} | {s: sum(r["status"] == s for r in l) for s in SAY} | {"portable": sum(r["portable"] and r["status"] == "verified" for r in l)} for a, l in areas.items()}
    (c.HERE / "report.json").write_text(json.dumps({"version": d["version"], "methods": {k: v["name"] for k, v in d["methods"].items()}, "summary": summary, "pages": pages, "breaks": sum(r["breaks"] for r in out.values()), "noticed": sum(r["noticed"] for r in out.values()), "requirements": out}, indent=1, ensure_ascii=False) + "\n")
    (c.HERE / "REPORT.md").write_text(text(d, R, out, summary, pages))
    total = Counter(r["status"] for r in out.values()); print(", ".join(f"{n} {SAY[s].lower()}" for s, n in total.items()))
    for id, key, b in quiet: print(f"{id}: nobody notices {key} {b!r}")
    for id, t in idle: print(f"{id}: {t} notices nothing that is broken here")
    for who, l in failed.items():
        for t in sorted(l): print(f"{who}: {t} fails")
    for why in dict.fromkeys(c.WHY.values()): print(why)
    ours = sum(t.startswith("rust:") for t in unused); print(f"{ours} more tests of our own programs belong to no single requirement", *[f"\n{t} belongs to no requirement" for t in unused if not t.startswith("rust:")])
    print("Slowest:", ", ".join(f"{id} {key} {s:.0f} s" for s, id, key in sorted(c.SLOW, reverse=True)[:5]))
    return int(bool(quiet or idle or any(failed.values())))

def text(d, R, out, summary, pages):
    force = lambda v: v["requirements"] - v["later"]; pct = lambda n, v: f"{100 * n / force(v):.1f} %".replace("100.0", "100"); esc = lambda s: s.replace("|", "\\|").replace("<", "&lt;")
    total = {k: sum(v[k] for v in summary.values()) for k in next(iter(summary.values()))}; breaks = sum(r["breaks"] for r in out.values()); noticed = sum(r["noticed"] for r in out.values())
    L = ["# Conformance coverage", "", f"Which requirements of `{d['version']}` are verified by a test. Made by [coverage.py](coverage.py) from the results of the tests; nothing here is written by hand except the rules themselves.", "",
         "**Verified** means: every listed test passes, and when the rule is taken out of an implementation, a listed test fails. A test that passes in both cases proves nothing.", "",
         "There are two figures, for two questions. **Reference coverage:** is it verified that our own broker keeps the rule? **Portable coverage:** is there a verified test that any implementation can run, in any language?", "", "| Area | Requirements | Reference coverage | Portable coverage |", "|---|---|---|---|"]
    row = lambda n, v: f"| {n} | {force(v)} | {pct(v['verified'], v)} ({v['verified']}) | {pct(v['portable'], v)} ({v['portable']}) |"
    L += [row(n, v) for n, v in summary.items()] + [row("**All**", total), "",
         "- Portable tests are [traces](../behaviour/README.md) and [messages](../messages/README.md). [One file](../conform/README.md) asks them all.",
         f"- Rules were broken in {breaks} ways. {'All' if noticed == breaks else noticed} of them were noticed.",
         f"- {pages['lines']} lines of the pages were compared with this list: {pages['rules']} belong to a requirement, {pages['other']} set no rule. None is missing.",
         f"- {total['later']} requirements are not in force yet and are not counted.", "",
         "**What this does not show.** Both implementations and all tests come from the same project. A rule that the pages do not state is not on this list. How agents behave is measured [elsewhere](../../specs/07-evaluation.md).", "", "## How a requirement is shown", "", "| Method | Requirements | Verified | What it takes |", "|---|---|---|---|",
         *[f"| {m['name']} | {sum(r['method'] == k for r in out.values())} | {sum(r['method'] == k and r['status'] == 'verified' for r in out.values())} | {m['accept']} |" for k, m in d["methods"].items()], "",
         "## Not verified", "", "| Requirement | Status | Why |", "|---|---|---|"]
    L += [f"| [{id}](#{d['areas'][id[3:6]].lower().replace(' ', '-')}) {esc(r['rule'])} | {SAY[r['status']]} | {esc(r.get('note', ''))} |" for id, r in out.items() if r["status"] != "verified"]
    open_ = [(id, r) for id, r in out.items() if r["method"] == "deterministic" and not r["portable"]]
    L += ["", "## Verified for our broker only", "", f"These {len(open_)} could be tested in any implementation, but only tests of our own programs exist. Whoever builds a broker has to look at them by hand. The platform-dependent ones need tests of your own in any case.", "", "| Requirement | Rule |", "|---|---|"] + [f"| {id} | {esc(r['rule'])} |" for id, r in open_]
    L += ["", "## What this work found", "", "For each requirement without a test, the question was what is missing: a test, a clear page, or a correct program. Where it was more than a missing test:", "", "| Requirement | The fault was in | What | Now |", "|---|---|---|---|"]
    L += [f"| {f['id']} | { {'implementation': 'a program', 'specification': 'the pages', 'test': 'a test'}[f['kind']] } | {esc(f['what'])} | {esc(f['done'])} |" for f in d["found"]]
    def test(t):
        kind, _, n = t.rpartition(":")
        if kind == "rust": crate, file = c.rust_tests()[n]; return f"[{n}](../../crates/{crate}/tests/{file}.rs)"
        return f"[{n}](../messages/cases.jsonl)" if kind == "message" else f"[{n}](../behaviour/vectors/{n}.jsonl)"
    page = ""
    for id, r in out.items():
        a = d["areas"][id[3:6]]
        if a != page: page = a; L += ["", f"## {a}", "", "| Requirement | Rule | Specification and code | Tests |", "|---|---|---|---|"]
        spec = []
        for s in R[id]["says"]:
            p, _, head = c.where(s)[0]; slug = "".join(ch for ch in head.lower().replace(" ", "-") if ch.isalnum() or ch in "-_"); link = f"[{head.split('. ', 1)[-1] if head[:2] == p else head}](../../specs/{c.FILES[p].name}#{slug})"
            if link not in spec: spec.append(link)
        if "code" in R[id]: f, n = c.code_at(R[id]["code"]); spec.append(f"[{R[id]['code']}](../../{f}{f'#L{n}' if n else ''})")
        tests = "<br>".join(f"**{k}:** " + ", ".join(map(test, l)) for k, l in r["tests"].items()) or "none"
        L.append(f"| **{id}**<br>{SAY[r['status']]} | {esc(r['rule'])} | {'<br>'.join(spec)} | {tests} |")
    return "\n".join(L) + "\n"
