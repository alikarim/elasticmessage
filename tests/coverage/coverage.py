"""Measures which requirements of the protocol the tests verify.

usage: coverage.py            everything: checks the list, runs all tests, breaks each rule, writes report.json and REPORT.md
       coverage.py check      only the list: identifiers, quotes, code, tests, and that no rule of the pages is missing
       coverage.py label      writes the identifiers into the traces and messages
       coverage.py breaks ID  what notices when the rule ID is broken

See README.md. Needs cargo and node."""
import json, os, pathlib, re, shutil, subprocess, sys, time, tomllib
from concurrent.futures import ThreadPoolExecutor
HERE = pathlib.Path(__file__).parent; ROOT = HERE.parent.parent; WORK = ROOT / "target" / "coverage"
BROKER = ROOT / "tests/behaviour/second/broker.mjs"; READER = ROOT / "tests/messages/reader.mjs"
KINDS = ["positive", "negative", "boundary", "recovery"]
# Which parts of the pages set rules. None: the whole page.
PAGES = {"02": ["Message", "Parts", "Hash", "Kinds", "Refusals", "Methods", "What the calls take and answer", "What a list says", "What an item is", "Errors", "Text the model sees", "Evolution"], "03": ["Receipt modes", "Consent comes first", "The one rule against forgetting", "Interruption", "Limits", "Limits that the sender sets"],
         "04": ["Who is calling", "Rules", "Data"], "11": ["Delivery", "Requests", "Reminders and waiting", "Interruption"], "12": None, "14": ["When the participant is an AI agent"], "15": ["Today: `em/0.x`", "From `em/1.0`"]}
FILES = {p: next((ROOT / "specs").glob(p + "-*.md")) for p in PAGES}

def load():
    d = tomllib.loads((HERE / "requirements.toml").read_text()); return d, {k: v for k, v in d.items() if k.startswith("EM-")}

def rules_in_pages():
    """Every table row, list item and paragraph of the parts that set rules: (page, line number, heading, text)."""
    for page, parts in PAGES.items():
        head = ""; top = ""; code = False; L = FILES[page].read_text().splitlines()
        for n, l in enumerate(L):
            if l.startswith("```"): code = not code; continue
            if code or not l.strip(): continue
            if l.startswith("#"):
                head = l.lstrip("# "); top = head if l.startswith("## ") else "" if l.startswith("### When") else top if l.startswith("### ") else ""; continue
            if parts is not None and top not in parts or not top and parts is not None: continue
            if re.match(r" *\|[-| ]+\|$", l) or l.lstrip().startswith("|") and n + 1 < len(L) and re.match(r" *\|[-| ]+\|$", L[n + 1]): continue
            yield page, n + 1, head, l
def where(says):
    page, quote = says.split(": ", 1); head = ""; hits = []
    for n, l in enumerate(FILES[page].read_text().splitlines()):
        if l.startswith("#"): head = l.lstrip("# ")
        elif quote in l: hits.append((page, n + 1, head))
    return hits
def code_at(code):
    path, _, name = code.partition(":"); crate, file = path.split("/", 1); p = f"crates/{crate}/src/{file}"
    if not name: return p, None
    for n, l in enumerate((ROOT / p).read_text().splitlines()):
        if re.search(rf"\b(fn|struct|const) {name}\b", l): return p, n + 1
    return p, 0
def rust_tests():
    out = {}
    for f in sorted((ROOT / "crates").glob("*/tests/*.rs")):
        for m in re.finditer(r"#\[test\]\s*fn (\w+)", f.read_text()):
            if m[1] in out: raise SystemExit(f"ambiguous test name {m[1]} in {f} and {out[m[1]]}")
            out[m[1]] = (f.parent.parent.name, f.stem)
    return out
TRACES = {f.stem: [json.loads(l) for l in f.read_text().split("\n") if l] for f in sorted((HERE.parent / "behaviour/vectors").glob("*.jsonl"))}
MESSAGES = [json.loads(l) for l in (HERE.parent / "messages/cases.jsonl").read_text().split("\n") if l] # not splitlines, which also splits at U+2028

def label(R):
    """Writes into each trace and message which requirements it tests, so that whoever fails one knows what to read."""
    of = {}
    for id, r in R.items():
        for k in KINDS:
            for t in r.get(k, []): of.setdefault(t, []).append(id)
    for name, L in TRACES.items():
        L[0]["rules"] = of.get(name, []); (HERE.parent / f"behaviour/vectors/{name}.jsonl").write_text("".join(json.dumps(l) + "\n" for l in L))
    for m in MESSAGES: m["rules"] = of.get(f"message:{m['case']}", [])
    (HERE.parent / "messages/cases.jsonl").write_text("".join(json.dumps({"case": m["case"], "rules": of.get(f"message:{m['case']}", []), "message": m["message"], "answer": m["answer"]}, ensure_ascii=False) + "\n" for m in MESSAGES))
def check(d, R):
    bad = []; rust = rust_tests(); known = {f"message:{m['case']}" for m in MESSAGES} | set(TRACES) | {f"rust:{t}" for t in rust}; used = set()
    for id, r in R.items():
        if not re.fullmatch(r"EM-([A-Z]{3})-\d{3}", id) or id[3:6] not in d["areas"]: bad.append(f"{id}: malformed identifier")
        if id in d["retired"]: bad.append(f"{id}: was withdrawn and cannot be used again")
        for s in r["says"]:
            h = where(s)
            if len(h) != 1: bad.append(f"{id}: {'not on the page' if not h else 'on several lines'}: {s}")
        if r.get("method", "deterministic") not in [*d["methods"], "later"]: bad.append(f"{id}: no such method: {r['method']}")
        if "code" in r and code_at(r["code"])[1] == 0: bad.append(f"{id}: no such code: {r['code']}")
        for k in KINDS:
            for t in r.get(k, []):
                used.add(t)
                if t not in known: bad.append(f"{id}: no such test: {t}")
                elif not t.startswith("rust:") and id not in (MESSAGES[[m["case"] for m in MESSAGES].index(t[8:])] if t.startswith("message:") else TRACES[t][0]).get("rules", []): bad.append(f"{id}: {t} does not name it; run `coverage.py label`")
        for file, key in ((BROKER, "break"), (READER, "break-reader")):
            for b in r.get(key, []): 
                try: broken(file.read_text(), b)
                except ValueError as e: bad.append(f"{id}: {key}: {e}")
        for b in r.get("break-rust", []):
            try: broken((ROOT / b[0]).read_text(), b[1:])
            except ValueError as e: bad.append(f"{id}: break-rust: {e}")
    lines = list(rules_in_pages()); mine = {(p, n) for r in R.values() for s in r["says"] for p, n, _ in where(s)}; other = {}
    for s, why in d.get("no_rule", {}).items():
        h = where(s)
        if len(h) != 1: bad.append(f"no_rule: {'not on the page' if not h else 'on several lines'}: {s}")
        for p, n, _ in h: other[(p, n)] = why
    for p, n, head, l in lines:
        if (p, n) not in mine and (p, n) not in other: bad.append(f"{FILES[p].name}:{n}: no requirement covers this: {l[:110]}")
    return bad, dict(lines=len(lines), rules=sum((p, n) in mine for p, n, _, _ in lines), other=sum((p, n) in other and (p, n) not in mine for p, n, _, _ in lines)), sorted(known - used)

def broken(text, b):
    for old, new in zip(b[::2], b[1::2]):
        if text.count(old) != 1: raise ValueError(f"{text.count(old)} places with {old[:70]!r}")
        text = text.replace(old, new)
    return text
def ask(cmd, lines):
    try: p = subprocess.run(cmd, input="".join(l + "\n" for l in lines), capture_output=True, text=True, timeout=20)
    except subprocess.TimeoutExpired: return [None] * len(lines)
    a = [json.loads(l) for l in p.stdout.split("\n") if l]
    if p.returncode or len(a) > len(lines):
        return [None] * len(lines)
    return a + [None] * (len(lines) - len(a))

def same(a, b):
    return json.dumps(a, sort_keys=True) == json.dumps(b, sort_keys=True)

def failed_traces(cmd, only=None):
    out = set()
    for name, L in TRACES.items():
        if only is not None and name not in only: continue
        q = [l for l in L if "ask" in l]
        if not same(ask(cmd, [json.dumps(l["ask"]) for l in q]), [l["answer"] for l in q]): out.add(name)
    return out
def failed_messages(cmd, only=None): return {f"message:{m['case']}" for m, a in zip(MESSAGES, ask(cmd, [m["message"] for m in MESSAGES])) if not same(a, m["answer"])}
def cargo(root, target, limit, *args): return subprocess.run(["cargo", "test", "--offline", "--locked", *args], cwd=root, env=os.environ | {"CARGO_TARGET_DIR": str(target)}, capture_output=True, text=True, timeout=limit)
def needs(crate, file):
    """The features without which Cargo does not build this file of tests, as its package says."""
    p = tomllib.loads((ROOT / "crates" / crate / "Cargo.toml").read_text())
    f = [x for t in p.get("test", []) if t["name"] == file for x in t.get("required-features", [])]
    return ["--features", ",".join(f)] if f else []
WHY = {} # what a Rust test that failed in the repository itself said
def failed_rust(root, tests, target):
    """Runs the named tests, or all, and returns those that did not pass."""
    where = rust_tests(); names = tests or list(where); out = set()
    groups = {}
    for t in names: groups.setdefault(where[t], []).append(t)
    for (crate, file), ts in groups.items():
        which = ["-p", crate if crate == "em" else f"em-{crate}", "--test", file]
        which += needs(crate, file)
        # Built first, with a limit of its own: a slow computer is not a failed test, nor a noticed break.
        try: p = cargo(root, target, 1500, *which, "--no-run")
        except subprocess.TimeoutExpired: raise SystemExit(f"{file} of {crate} was not built within 25 minutes")
        if p.returncode: raise SystemExit(f"{file} of {crate} does not build:\n{p.stderr[-1500:]}")
        try: p = cargo(root, target, 300, *which, "--", "--exact", *ts); text = p.stdout + p.stderr
        except subprocess.TimeoutExpired as e: text = (e.stdout or b"").decode("utf-8", "replace") + "\nstopped after 5 minutes"
        # Every test of these files is one line. What a test prints may stand between the name and `ok`.
        bad = {f"rust:{t}" for t in ts if not re.search(rf"^test {t} \.\.\. ok$", text, re.M)}; out |= bad
        if tests is None: WHY.update({t: text[-3000:] for t in bad})
    return out

SLOW = [] # how long each break took
def try_breaks(R, everything=False):
    """For each requirement and each way to break it, the tests that notice: of all, or only of those listed for it."""
    listed = {id: {t for k in KINDS for t in r.get(k, [])} for id, r in R.items()}
    seen = {id: [] for id in R}; portable = []; (WORK / "js").mkdir(parents=True, exist_ok=True)
    for id, r in R.items():
        for key, file, run in (("break", BROKER, failed_traces), ("break-reader", READER, failed_messages)):
            for n, b in enumerate(r.get(key, [])): p = WORK / "js" / f"{id}-{key}-{n}.mjs"; p.write_text(broken(file.read_text(), b)); portable.append((id, key, b, run, p))
    jobs = [(id, b, [t[5:] for k in KINDS for t in r.get(k, []) if t.startswith("rust:")]) for id, r in R.items() for b in r.get("break-rust", [])]
    def worker(k):
        """Each worker breaks its own copy, never the repository."""
        root = WORK / f"copy{k}"; shutil.rmtree(root, ignore_errors=True); root.mkdir(parents=True); out = []
        for n in ("Cargo.toml", "Cargo.lock", "crates", "schemas", "examples", "tests"): (shutil.copytree if (ROOT / n).is_dir() else shutil.copy2)(ROOT / n, root / n)
        for id, b, tests in iter(lambda: jobs.pop(0) if jobs else None, None): # whoever is free takes the next
            if not tests: out.append((id, b, set())); continue
            start = time.time(); f = root / b[0]; good = f.read_text(); f.write_text(broken(good, b[1:])); out.append((id, b, failed_rust(root, tests, WORK / f"build{k}"))); f.write_text(good); SLOW.append((time.time() - start, id, "break-rust"))
        shutil.rmtree(root); return out
    def one(j):
        start = time.time(); c = j[3](["node", str(j[4])], None if everything else listed[j[0]]); SLOW.append((time.time() - start, j[0], j[1])); return c
    # The two kinds do not touch each other's files, so they run at the same time.
    with ThreadPoolExecutor(8) as y, ThreadPoolExecutor(4) as x:
        rust = x.map(worker, range(4) if any(j[2] for j in jobs) else [])
        for (id, key, b, _, p), c in zip(portable, y.map(one, portable)): seen[id].append((key, b, c)); p.unlink()
        for l in rust:
            for id, b, c in l: seen[id].append(("break-rust", b, c))
    return seen

def main():
    d, R = load(); mode = sys.argv[1] if len(sys.argv) > 1 else "all"
    if mode == "breaks":
        for id, l in try_breaks({k: v for k, v in R.items() if k.startswith(sys.argv[2])}, True).items():
            for key, b, c in l: print(id, key, repr(b[-1][:60]), "->", " ".join(sorted(x.removeprefix("message:") for x in c)) or "NOBODY NOTICES")
        return
    if mode == "label": label(R)
    bad, pages, unused = check(d, R)
    for b in bad: print(b)
    print(f"{len(R)} requirements. {pages['lines']} lines of the pages: {pages['rules']} belong to a requirement, {pages['other']} set no rule, {pages['lines'] - pages['rules'] - pages['other']} are missing")
    if bad or mode in ("check", "label"): sys.exit(bool(bad))
    import report; sys.exit(report.write(d, R, pages, unused))
if __name__ == "__main__": main()
