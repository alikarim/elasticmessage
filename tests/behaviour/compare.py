"""Puts the same questions to two brokers, or to one broker and the recorded answers.

usage: compare.py random DRIVER_A DRIVER_B [FIRST_SEED LAST_SEED] [--names]   disagreements, each shortened as far as it goes. With
                                                              --names also refusals that only differ in the error; several may be right
       compare.py vectors DRIVER                                     against vectors/*.jsonl
       compare.py messages DRIVER                                    against ../messages/cases.jsonl, for whoever only reads messages
       compare.py record DRIVER FILE...                              writes the answers of DRIVER into vectors. Only after a person agreed with them

A driver is a command, such as "node reference/broker.mjs". See README.md."""
import json, pathlib, random, shlex, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
HERE = pathlib.Path(__file__).parent
def ask(driver, trace):
    p = subprocess.run(shlex.split(driver), input="".join(json.dumps(q) + "\n" for q in trace), capture_output=True, text=True, timeout=30); a = [json.loads(l) for l in p.stdout.split("\n") if l] # splitlines would also split inside a text
    return a + [{"crashed": p.stderr[-300:]}] * (len(trace) - len(a))
def generate(seed, steps=60):
    r = random.Random(seed); n = r.choice([2, 2, 3, 4]); names = [f"a{i}" for i in range(n)]; at = 1000; t = []; live = {}; last = {}; sent = []; claims = []; c = 0; k = 0
    def add(op, **f): t.append({"at": at, "op": op} | f)
    def start(a, fresh):
        nonlocal c
        c += 1; s = f"s{c}"; conv = f"c{c}" if fresh or a not in last else last[a]; last[a] = conv; late = fresh and r.random() < .2
        add("open", session=s, agent=a, project="/p" if a != "a3" else "/other", tasks_from=[x for x in names if x != a and r.random() < .85], conversation=None if late else conv)
        if late and r.random() < .7: add("conversation", session=s, conversation=conv)
        if r.random() < .9: add("state", session=s, state="idle")
        live[a] = s
    for a in names: start(a, True)
    def send(a, kind, to, about, parts=None, **f):
        nonlocal k
        k += 1; id = f"msg_{k:010d}"; add("send", **({"session": live[a], "id": id, "kind": kind, "to": to, "parts": parts or [{"type": "text", "text": f"t{k}"}], "reply_to": about, "timing": None, "expires_in_s": None} | f)); sent.append((id, kind, a, to)); return id
    requests = lambda: [x for x in sent if x[1] in ("ask", "task")][-7:]
    for _ in range(steps):
        a = r.choice(names); up = a in live; x = r.random()
        if x < .17 and up: send(a, r.choice(["ask", "ask", "task", "inform"]), [r.choice([y for y in names if y != a] + ([a] if r.random() < .05 else []))], r.choice(requests())[0] if requests() and r.random() < .5 else None, timing=r.choice([None, None, "turn_end", "soon"]), expires_in_s=r.choice([None, None, None, 60]))
        elif x < .22 and up and t: # the same again
            old = [q for q in t if q["op"] == "send"]
            if old: q = dict(r.choice(old[-6:])); q["at"] = at; q["id"] = q["id"] if r.random() < .5 else f"msg_{(k := k + 1):010d}"; t.append(q)
        elif x < .47 and up: c += 1; add("take", session=live[a], point=r.choice(["working", "turn_end", "turn_end", "idle", "inbox"]), claim=f"k{c}"); claims.append((live[a], f"k{c}")); r.random() < .75 and add("confirm", session=live[a], claim=f"k{c}")
        elif x < .50 and claims: s, l = r.choice(claims[-6:]); add("confirm", session=s, claim=l)
        elif x < .56 and up: # an interruption, and what the person then does
            q = send(r.choice([y for y in live if y != a] or [a]), r.choice(["ask", "task"]), [a], None) if r.random() < .7 else None; c += 1; add("take", session=live[a], point=r.choice(["idle", "turn_end"]), claim=f"k{c}"); claims.append((live[a], f"k{c}")); r.random() < .8 and add("confirm", session=live[a], claim=f"k{c}")
            add("tick", gone=[live.pop(a)]); start(a, r.random() < .4); r.random() < .8 and requests() and add("retry", id=q or r.choice(requests())[0])
        elif x < .72 and up and requests():
            q = r.choice(requests()); kind = r.choice(["reply" if q[1] == "ask" else "done", "accept", "progress", "progress", "failed", "decline", "cancel", "reply", "done"] if q[1] == "ask" else ["done", "accept", "accept", "progress", "progress", "progress", "failed", "decline", "cancel", "reply"]); who = q[2] if kind == "cancel" else q[3][0]
            if r.random() < .08: who = a
            if who in live: send(who, kind, [], q[0], [{"type": "data", "data": {"reason": r.choice(["unsafe", "needs_task", "needs_task", "nonsense"])}}] if kind == "decline" and r.random() < .9 else None)
        elif x < .76 and up: add("state", session=live[a], state=r.choice(["working", "idle", "idle", "blocked"]))
        elif x < .81 and up: add("tick", gone=[live.pop(a)])
        elif x < .86 and not up: start(a, r.random() < .4)
        elif x < .93: at += r.choice([1, 4, 5, 6, 30, 60, 61]); add("tick", gone=[])
        elif x < .96 and requests(): add(r.choice(["retry", "retry", "close"]), id=r.choice(requests())[0])
        elif x < .97: add("restart")
        elif x < .975: at += 1800; add("tick", gone=[])
        elif x < .985 and up: # nothing is ever confirmed; the person sends it again; then the old confirmations arrive
            q = send(r.choice([y for y in live if y != a] or [a]), r.choice(["ask", "task"]), [a], None); mine = []; p = r.choice(["idle", "turn_end", "inbox"])
            def attempt(): nonlocal c; c += 1; add("take", session=live[a], point=p, claim=f"k{c}"); mine.append(f"k{c}")
            for _ in range(5): attempt(); at += 5
            add("state", session=live[a], state="idle"); add("pending", session=live[a]); attempt(); add("requests"); add("retry", id=q); attempt()
            for l in mine[:-1]: add("confirm", session=live[a], claim=l)
            at += 5; attempt(); r.random() < .7 and add("confirm", session=live[a], claim=mine[-1])
        elif x < .993 and up: c += 1; last[a] = f"c{c}"; add("conversation", session=live[a], conversation=last[a]); add("requests") # the conversation is cleared
        elif up: add("pending", session=live[a])
        if r.random() < .5: add("requests")
        if r.random() < .15: add("agents")
        if r.random() < .15: side = r.choice([None, None, "before", "after"]) if sent else None; add("messages", session=None if side else r.choice([None, None, None, None, live.get(a), r.choice([q["session"] for q in t if q["op"] == "open"])]), limit=r.choice([None, 1, 2, 5, 200, 0, 201]), side=side, of=r.choice(sent)[0] if side else None)
        if r.random() < .15 and live: add("pending", session=r.choice(list(live.values())))
    return t
NAMES = False # with --names, two refusals with different errors count as a disagreement too
def first_difference(a, b, t):
    for i, (x, y) in enumerate(zip(ask(a, t), ask(b, t))):
        if x != y and (NAMES or not ("error" in x and "error" in y)): return i, x, y
def shorten(a, b, t):
    """Removes whatever the disagreement does not need. The last question must stay the one that is answered differently."""
    i, _, _ = first_difference(a, b, t); t = t[:i + 1]; size = max(1, len(t) // 2); op = t[-1]["op"]
    while size:
        j = 0
        while j < len(t) - 1:
            u = t[:j] + t[min(j + size, len(t) - 1):]; d = first_difference(a, b, u)
            if d and d[0] == len(u) - 1 and u[-1]["op"] == op: t = u
            else: j += size
        size //= 2
    return t
def show(q): return " ".join([str(q["at"]), q["op"]] + [f"{k}={json.dumps(v) if not isinstance(v, str) else v}" for k, v in q.items() if k not in ("at", "op") and v is not None and not (k == "parts" and v[0].get("text"))])
def main():
    global NAMES
    NAMES = "--names" in sys.argv; sys.argv = [x for x in sys.argv if x != "--names"]; mode = sys.argv[1]
    if mode == "random":
        a, b = sys.argv[2:4]; lo, hi = map(int, sys.argv[4:6]) if len(sys.argv) > 4 else (1, 200); kinds = {}
        with ThreadPoolExecutor(6) as x: bad = [s for s, d in zip(range(lo, hi + 1), x.map(lambda s: first_difference(a, b, generate(s)), range(lo, hi + 1))) if d]
        n = sum(len(generate(s)) for s in range(lo, hi + 1)); print(f"{hi - lo + 1} traces, {n} questions; {len(bad)} traces with a disagreement")
        with ThreadPoolExecutor(6) as x:
            for s, t in zip(bad, x.map(lambda s: shorten(a, b, generate(s)), bad[:40])):
                _, p, q = first_difference(a, b, t); key = (tuple(z["op"] + ":" + str(z.get("kind") or z.get("point") or z.get("state") or "") for z in t[-3:]), json.dumps(p)[:12], json.dumps(q)[:12]); kinds.setdefault(key, []).append((len(t), s, t, p, q))
        for v in sorted(kinds.values(), key=lambda v: -len(v)):
            _, s, t, p, q = min(v, key=lambda z: z[0]); print(f"\n{len(v)} like this, for example seed {s}:"); [print("  ", show(z)) for z in t]; print("     A:", json.dumps(p), "\n     B:", json.dumps(q))
        sys.exit(bool(bad))
    if mode == "record":
        for f in map(pathlib.Path, sys.argv[3:]): L = [json.loads(l) for l in f.read_text().splitlines()]; t = [l["ask"] for l in L if "ask" in l]; a = iter(ask(sys.argv[2], t)); f.write_text("".join(json.dumps(l | {"answer": next(a)} if "ask" in l else l) + "\n" for l in L))
        return
    bad = n = 0; rules, broken = set(), set()
    def result(what): print(f"{n} {what}, {bad} failed. {len(rules - broken)} of {len(rules)} requirements that they test are kept" + (f"; not kept: {', '.join(sorted(broken))}" if broken else "")); sys.exit(bool(bad))
    if mode == "messages":
        L = [json.loads(l) for l in (HERE.parent / "messages/cases.jsonl").read_text().split("\n") if l]; n = len(L)
        p = subprocess.run(shlex.split(sys.argv[2]), input="".join(l["message"] + "\n" for l in L), capture_output=True, text=True, timeout=60); got = [json.loads(l) for l in p.stdout.split("\n") if l]; got += [{"crashed": p.stderr[-300:]}] * (n - len(got))
        for l, g in zip(L, got):
            rules |= set(l["rules"])
            if g != l["answer"]: bad += 1; broken |= set(l["rules"]); print(f"{l['case']} ({', '.join(l['rules'])}): expected {json.dumps(l['answer'])}, got {json.dumps(g)}")
        result("messages")
    for f in sorted((HERE / "vectors").glob("*.jsonl")):
        L = [json.loads(l) for l in f.read_text().splitlines()]; steps = [l for l in L if "ask" in l]; n += 1; rules |= set(L[0]["rules"])
        for l, got in zip(steps, ask(sys.argv[2], [l["ask"] for l in steps])):
            if got != l["answer"]: bad += 1; broken |= set(L[0]["rules"]); print(f"{f.stem} ({', '.join(L[0]['rules'])}): {show(l['ask'])}\n   expected {json.dumps(l['answer'])}\n   got      {json.dumps(got)}"); break
    result("traces")
if __name__ == "__main__": main()
