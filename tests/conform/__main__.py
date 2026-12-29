"""Elastic Message conformance suite: asks your program recorded questions and says which requirements it does not keep.

usage: em-conform --driver "./my-broker" [--reader "./my-reader"] [--report conformance.json] [--only EM-DLV] [--strict] [--verbose]
       em-conform --list            the requirements and how each can be tested

--driver  a program around your broker. It reads one call per line and writes one answer per line: https://github.com/alikarim/elasticmessage/blob/main/tests/behaviour/README.md
--reader  a program that reads one message per line and writes its hash, or that it refuses it: https://github.com/alikarim/elasticmessage/blob/main/tests/messages/README.md

--strict  what the specification leaves open has to be as we do it, too: which of several errors, the order of notices

Give one of them or both. The program is started again for each trace. Nothing is sent anywhere.
Ends with 0 if nothing failed, 1 if something did, 2 if a program could not be asked."""
import argparse, json, os, pathlib, pkgutil, shlex, subprocess, sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
HERE = pathlib.Path(__file__).parent
PAGE = "https://github.com/alikarim/elasticmessage/blob/main/tests/coverage/REPORT.md"

def suite():
    if HERE.is_dir(): sys.path.insert(0, str(HERE)); import build; return json.loads(build.suite()) # inside the repository
    return json.loads(pkgutil.get_data("em_suite", "suite.json"))
class Trouble(Exception): pass
def ask(cmd, lines, limit):
    """Keep partial answers for diagnostics, reject a bad run even after a full reply."""
    try:
        p = subprocess.run(cmd, input="".join(l + "\n" for l in lines).encode(),
                           capture_output=True, timeout=limit)
        out, err = p.stdout, p.stderr
        failure = f"it ended with code {p.returncode}" if p.returncode else ""
    except subprocess.TimeoutExpired as e:
        out, err, failure = e.stdout or b"", e.stderr or b"", f"timeout after {limit} seconds"
    except OSError as e:
        raise Trouble(f"cannot start {cmd[0]}: {e.strerror}")
    answers = []
    for line in out.split(b"\n"):
        if not line.strip():
            continue
        try:
            answers.append(json.loads(line.decode("utf-8")))
        except ValueError:
            failure = f"this line is not UTF-8 JSON: {line[:120]!r}"
            break
    why = failure or f"expected {len(lines)} answers, received {len(answers)}"
    if err.strip():
        why += ": " + err.decode("utf-8", "replace").strip()[-300:]
    if len(answers) > len(lines) or (failure and len(answers) == len(lines)):
        raise Trouble(f"{cmd[0]}: {why}")
    return answers, why

def same(a, b):
    # Python's == treats True and 1 as equal, even inside lists and objects.
    return json.dumps(a, sort_keys=True) == json.dumps(b, sort_keys=True)

def compare(want, got):
    """'same', 'look' where the specification leaves a choice that a trace cannot know, or 'other'."""
    if same(want, got): return "same"
    if (isinstance(want, dict) and isinstance(got, dict) and set(want) == set(got) == {"error"}
            and isinstance(got["error"], str) and got["error"]): return "look"
    a, b = [x.get("ok") if isinstance(x, dict) else None for x in (want, got)]
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b) and set(got) == {"ok"}:
        note = lambda x: isinstance(x, dict) and set(x) == {"notice"}; both = list(zip(a, b))
        if all(same(x, y) or note(x) and note(y) for x, y in both) and Counter(x["notice"] for x in a if note(x)) == Counter(str(y["notice"]) for y in b if note(y)): return "look"
    return "other"
def trace(cmd, t, limit, strict=False):
    got, why = ask(cmd, [json.dumps(s["ask"]) for s in t["steps"]], limit); look = []
    for n, s in enumerate(t["steps"]):
        if n >= len(got): return {"question": n + 1, "ask": s["ask"], "expected": s["answer"], "trouble": why}, look, len(got)
        c = compare(s["answer"], got[n])
        if c == "other" or strict and c == "look": return {"question": n + 1, "ask": s["ask"], "expected": s["answer"], "got": got[n]}, look, len(got)
        if c == "look": look.append({"question": n + 1, "ask": s["ask"], "expected": s["answer"], "got": got[n]})
    return None, look, len(got)

def main():
    p = argparse.ArgumentParser(prog="em-conform", usage=__doc__.split("usage: ")[1].split("\n\n")[0], description=__doc__.split("\n\n", 2)[2], formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--driver", help=argparse.SUPPRESS); p.add_argument("--reader", help=argparse.SUPPRESS); p.add_argument("--report", default="conformance.json", help=argparse.SUPPRESS); p.add_argument("--only", default="", help=argparse.SUPPRESS); p.add_argument("--verbose", action="store_true", help=argparse.SUPPRESS); p.add_argument("--strict", action="store_true", help=argparse.SUPPRESS); p.add_argument("--list", action="store_true", help=argparse.SUPPRESS); p.add_argument("--timeout", type=int, default=30, help=argparse.SUPPRESS)
    o = p.parse_args(); s = suite(); R = s["requirements"]; mine = lambda t: any(r.startswith(o.only) for r in t["rules"])
    if o.list:
        for id, r in R.items(): print(f"{id}  {'any program' if r['portable'] else 'later' if r['method'] == 'later' else r['method'] + ', not by this suite':<38} {r['rule']}")
        return 0
    if not o.driver and not o.reader: p.print_usage(); return 2
    results = {}; look = []
    try:
        if o.driver:
            cmd = shlex.split(o.driver); T = [t for t in s["traces"] if mine(t)]
            with ThreadPoolExecutor(min(8, os.cpu_count() or 1)) as x: R1 = list(x.map(lambda t: trace(cmd, t, o.timeout, o.strict), T))
            if T and not any(n for _, _, n in R1): raise Trouble(f"the driver answered nothing: {R1[0][0]['trouble']}")
            for t, (bad, l, _) in zip(T, R1): results["trace " + t["name"]] = (t["rules"], bad); look += [{"trace": t["name"], "rules": t["rules"]} | z for z in l]
        if o.reader:
            M = [m for m in s["messages"] if mine(m)]; got, why = ask(shlex.split(o.reader), [m["message"] for m in M], o.timeout)
            if M and not got: raise Trouble(f"the reader answered nothing: {why}")
            for n, m in enumerate(M):
                g = got[n] if n < len(got) else None; ok = same(g, m["answer"]); results["message " + m["case"]] = (m["rules"], None if ok else {"message": m["message"][:300], "expected": m["answer"], **({"got": g} if n < len(got) else {"trouble": why})})
    except Trouble as e: print(f"em-conform: {e}", file=sys.stderr); return 2
    ran = {}; broken = {}
    for name, (rules, bad) in results.items():
        for r in rules:
            if r.startswith(o.only): ran.setdefault(r, []).append(name); bad and broken.setdefault(r, []).append(name)
    areas = {}
    for a in s["areas"].values():
        ids = [i for i, r in R.items() if r["area"] == a and r["method"] != "later" and i.startswith(o.only)]
        if ids: n = sum(i in ran for i in ids); areas[a] = {"result": "FAIL" if any(i in broken for i in ids) else "PASS" if n == len(ids) else "PARTIAL" if n else "NOT RUN", "requirements": len(ids), "tested": n, "failed": sum(i in broken for i in ids)}
    print(f"Elastic Message Conformance Suite\nProtocol: {s['version']}   Suite: {s['suite']}\n")
    for a, v in areas.items(): print(f"{a:<24} {v['result']:<8} {v['tested']:>3} of {v['requirements']} requirements tested" + (f", {v['failed']} failed" if v["failed"] else ""))
    if broken:
        # A trace tests several rules together. Those of which every test fails come first.
        print("\nFailed requirements, the likeliest cause first:")
        for i in sorted(broken, key=lambda i: (-len(broken[i]) / len(ran[i]), i)): print(f"  {i}  {len(broken[i])} of {len(ran[i])} tests  {R[i]['rule']}")
        print("\nWhere it went wrong:")
        for name, (_, bad) in results.items():
            if bad: print(f"  {name}" + (f", question {bad['question']}: {json.dumps(bad['ask'])[:200]}" if "ask" in bad else "") + f"\n    expected {json.dumps(bad['expected'])[:200]}\n    got      {bad.get('trouble') or json.dumps(bad.get('got'))[:200]}")
    if look:
        print(f"\nTo look at by hand: {len(look)} answers differ where the specification may allow it (another error, if several causes apply; the order of notices made at the same moment).")
        for l in look if o.verbose else look[:5]: print(f"  trace {l['trace']}, question {l['question']}: expected {json.dumps(l['expected'])[:90]}, got {json.dumps(l['got'])[:90]}")
        if len(look) > 5 and not o.verbose: print("  and more: --verbose, or the report")
    if any(v["result"] == "PARTIAL" for v in areas.values()): print(f"\nPARTIAL: nothing failed, but some requirements cannot be tested by asking a program, or no such test exists yet. They are open, not passed: {PAGE}")
    pathlib.Path(o.report).write_text(json.dumps({"protocol": s["version"], "suite": s["suite"], "asked": [k for k in ("driver", "reader") if getattr(o, k)], "only": o.only or None, "areas": areas, "failed": broken, "not_tested": {i: r["method"] for i, r in R.items() if i not in ran and r["method"] != "later" and i.startswith(o.only)}, "failures": {n: b for n, (_, b) in results.items() if b}, "look_at": look}, indent=1) + "\n", encoding="utf-8")
    print(f"\nReport: {o.report}"); return int(bool(broken))
if __name__ == "__main__": sys.exit(main())
