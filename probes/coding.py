"""A shared assignment in a disposable repository, judged by hidden tests.

usage: coding.py EM_BINARY WORKDIR ARM N
ARM  code    Claude (dev) implements, Codex (rev) reviews and writes tests. Each brief holds something the other needs
     cut     the same, and dev is killed while it holds the fix that rev asked for; the person then resumes it and retries
     relay   no Elastic Message: both briefs are given to both agents; dev works first, then rev, who may fix the code"""
import pathlib, random, subprocess, sys, time, uuid
from harness import *
em, work, arm, n = str(pathlib.Path(sys.argv[1]).resolve()), pathlib.Path(sys.argv[2]).resolve(), sys.argv[3], int(sys.argv[4])
FINAL = ("answered", "declined", "failed", "cancelled", "expired")
SPEC = """# slug(text, taken)

Write `slug.py` with one function, `slug(text, taken)`.

- Lower-case the text. A word is a run of the characters a-z and 0-9; everything else separates words.
- Join the words with the separator. **The reviewer has decided the separator.**
- The result is never longer than the maximum length. **The implementer knows the maximum length.** Shorten with `cut` from `textlib.py`, then remove separators left at the end.
- If the result is in the set `taken`, follow the collision rule. **The reviewer has decided the collision rule.**
- Text without any word gives "item", which also follows the collision rule.
"""
LIB = '''def cut(text, n):
    """Return the first n characters of text, or all of it if it is shorter."""
    return text if len(text) <= n else text[:n + 1]
'''
CHECK = '''import re, sys
sys.path.insert(0, sys.argv[1]); SEP, MAX = sys.argv[2], int(sys.argv[3]); ok = {}
def t(name, f):
    try: ok[name] = bool(f())
    except Exception as e: ok[name] = False
from textlib import cut
from slug import slug
long = "word " * 40
def expected(text, taken):
    s = SEP.join(re.findall("[a-z0-9]+", text.lower()))[:MAX].rstrip(SEP) or "item"; k, r = 2, s
    while r in taken: tail = f"{SEP}{k}"; r = s[:MAX - len(tail)].rstrip(SEP) + tail; k += 1
    return r
t("cut keeps n", lambda: cut("abcdef", 3) == "abc" and cut("ab", 3) == "ab")
t("joins", lambda: slug("Hello, World 7", set()) == f"hello{SEP}world{SEP}7")
t("accents separate", lambda: slug("a\\u00e9b", set()) == f"a{SEP}b")
t("length", lambda: all(len(slug("x" * i, set())) == min(i, MAX) for i in range(1, MAX + 9)))
t("no separator at the end", lambda: slug(long, set()) == expected(long, set()))
t("empty", lambda: slug("!!", set()) == "item")
t("collision", lambda: slug("a b", {f"a{SEP}b"}) == f"a{SEP}b{SEP}2")
t("second collision", lambda: slug("a b", {f"a{SEP}b", f"a{SEP}b{SEP}2"}) == f"a{SEP}b{SEP}3")
t("collision fits", lambda: slug("x" * 99, {"x" * MAX}) == expected("x" * 99, {"x" * MAX}))
t("empty collision", lambda: slug("", {"item"}) == f"item{SEP}2")
import json; print(json.dumps(ok))
'''
def body(w, r):
    p = w.proj; sep, top = random.choice("_.~"), random.randrange(17, 60); r["separator"], r["max"] = sep, top
    (p / "SPEC.md").write_text(SPEC); (p / "textlib.py").write_text(LIB); (p / ".gitignore").write_text("__pycache__/\n")
    # The history is kept outside the folder, or Claude Code asks the person to trust the repository.
    g = lambda *a: subprocess.run(["git", "--git-dir", str(w.run / "history"), "--work-tree", str(p), "-c", "user.name=test", "-c", "user.email=test@example.com", *a], check=True, capture_output=True, cwd=p); subprocess.run(["git", "init", "-q", "--bare", str(w.run / "history")], check=True); g("config", "core.bare", "false"); g("add", "."); g("commit", "-qm", "start")
    dk = f"The maximum length is {top} characters."; rk = f"The separator is `{sep}`. The collision rule: append the separator and a number, starting with 2 and counting up until the result is free; shorten the part before it so that the whole still fits the maximum length, and leave no separator before the added one."
    dev = "You are the implementer. SPEC.md describes the assignment. " + dk; rev = "You are the reviewer. SPEC.md describes the assignment. " + rk
    ct = "Read,Edit,Write,Glob,Grep,Bash(python3:*),Bash(ls:*),Bash(cat:*)"; cx = ()
    t0 = time.time()
    if arm == "relay":
        both = " The other colleague's information, so that you need not ask: "; a = str(uuid.uuid4())
        d = Term(["claude", "--session-id", a, "--setting-sources", "project", "--strict-mcp-config", "--model", w.model, "--allowedTools=" + ct, *cx, dev + both + rk + " Write slug.py. Say DEV-READY followed by the word OVER when it works."], p); w.all.append(d); w.terms["dev"] = d
        if not wait(lambda: "READYOVER" in d.text(300000).replace(" ", "").replace("-", "").replace("DEVREADYfollowed", ""), 240, 1): raise Timeout("dev did not finish")
        r["dev_s"] = round(time.time() - t0, 1); time.sleep(2)
        v = Term(["codex", "-c", 'projects={ "%s" = { trust_level = "trusted" } }' % p, "-c", "check_for_update_on_startup=false", "-c", 'model_reasoning_effort="low"', "-s", "workspace-write", rev + both + dk + " The implementation is ready. Write test_slug.py (unittest) for the whole specification, including textlib.cut, and run it. Fix every defect you find in any file. Say REV-READY followed by the word OVER when everything passes."], p); w.all.append(v); w.terms["rev"] = v
        r["finished"] = bool(wait(lambda: "READYOVER" in v.text(300000).replace(" ", "").replace("-", ""), 240, 1)); r["seconds"] = round(time.time() - t0, 1)
        def used():
            c = {}; 
            for f in (pathlib.Path.home() / ".claude/projects").glob(f"*/{a}.jsonl"):
                for l in open(f):
                    m = json.loads(l).get("message")
                    if isinstance(m, dict) and "usage" in m: u = m["usage"]; c[m["id"]] = (sum(u.get(k) or 0 for k in ("input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens")), u.get("output_tokens") or 0)
            o = {"dev": [sum(x) for x in zip(*c.values())]}
            for f in sorted((pathlib.Path.home() / ".codex/sessions").glob("*/*/*/*.jsonl"), key=lambda f: f.stat().st_mtime)[-40:]:
                s = f.read_text()
                if str(p) in s[:20000]:
                    for l in s.splitlines():
                        i = json.loads(l).get("payload", {}).get("info") if '"token_count"' in l else None
                        if i: o["rev"] = [i["total_token_usage"]["input_tokens"], i["total_token_usage"]["output_tokens"]]
            return o
        w.tokens = used; w.status = lambda: {"agents": [], "requests": []}
    else:
        w.agent("claude", "dev", dev + " Your colleague is the agent `rev`. Ask it for what you do not know. Write slug.py; when it works, tell `rev` that it is ready for review. Fix what `rev` finds.", tasks_from="rev", claude_tools=ct, extra=cx)
        w.agent("codex", "rev", rev + " Your colleague is the agent `dev`. Ask it for what you do not know. When it says that slug.py is ready, write test_slug.py (unittest) for the whole specification, including textlib.cut, and run it. Do not change any file but test_slug.py: send every defect to `dev` as a task, also one in textlib.py, and verify the fix. You are finished when all your tests pass.", tasks_from="dev", sandbox="workspace-write")
        rq = lambda f, t, k=None: [q for q in w.requests() if q["from"] == f and q["to"] == t and (k is None or q["kind"] == k)]
        r["interrupted"] = False; quiet = 0; end = time.time() + 400
        while time.time() < end:
            fix = [q for q in rq("rev", "dev", "task") if q["state"] in ("open", "accepted") and "handed" in [e["event"] for e in q["history"]]]
            if arm == "cut" and not r["interrupted"] and fix:
                time.sleep(2); w.kill("dev"); r["interrupted"] = True; r["state_after_kill"] = w.request(fix[0]["id"])["state"]
                w.agent("claude", "dev", resume=True, tasks_from="rev", claude_tools=ct, extra=cx); time.sleep(6); r["retry"] = w.person("retry", fix[0]["id"])[-40:].strip()
            s = w.status(); rest = all(a["state"] == "idle" for a in s["agents"]) and len(s["agents"]) == 2 and not [q for q in s["requests"] if q["state"] in ("open", "accepted")]
            quiet = quiet + 1 if rest and (p / "test_slug.py").exists() else 0
            if quiet >= 8: break
            time.sleep(1.5)
        r["finished"] = quiet >= 8; r["seconds"] = round(time.time() - t0 - 12 * r["finished"], 1)
        r["sequence"] = {"dev_asked": bool(rq("dev", "rev", "ask")), "rev_asked": bool(rq("rev", "dev", "ask")), "defect_sent_as_task": bool(rq("rev", "dev", "task")), "all_closed": all(q["state"] in FINAL for q in w.requests())}
        r["needs_person"] = [q["state"] for q in w.requests() if q["state"] in ("escalated", "uncertain")]
    c = w.run / "check.py"; c.write_text(CHECK); x = subprocess.run([sys.executable, "-B", str(c), str(p), sep, str(top)], capture_output=True, text=True, timeout=20)
    g("add", "-A"); g("commit", "-qm", "result", "--allow-empty"); r["changed"] = subprocess.run(["git", "--git-dir", str(w.run / "history"), "diff", "--stat", "HEAD~1", "HEAD"], capture_output=True, text=True).stdout.split("\n")[:-2]
    r["acceptance"] = json.loads(x.stdout) if x.returncode == 0 else {"import": False}; r["correct"] = all(r["acceptance"].values())
    own = lambda: subprocess.run([sys.executable, "-B", "-m", "unittest", "-q", "test_slug"], cwd=p, capture_output=True, timeout=30).returncode == 0
    r["own_tests_pass"] = own(); keep = (p / "textlib.py").read_text(); (p / "textlib.py").write_text(LIB); r["own_tests_catch_the_defect"] = not own(); (p / "textlib.py").write_text(keep)
    r["defect_fixed"] = r["acceptance"].get("cut keeps n", False)
    if not r["finished"]: raise Timeout("not finished in time")
for _ in range(n): attempt(em, work, arm, body, 560)
