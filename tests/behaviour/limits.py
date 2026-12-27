"""Generated traces with limits, attempts, checks and decisions, on top of the general ones of compare.py. Used by it."""
import pathlib, random, sys
sys.path.insert(0, str(pathlib.Path(__file__).parent)); import compare
BELONGS = ("accept", "progress", "reply", "done", "failed", "decline")
def attempts(r, q, given_back):
    """Nobody knows here which attempt is the present one. So the same is mostly tried for each, the highest first: one fits at most."""
    n = 1 + min(given_back, 5)
    if r.random() < .2: return [q | {"attempt": r.randrange(1, n + 2)}]
    return [q | ({"attempt": k} if k > 1 or r.random() < .3 else {}) | ({"id": f"{q['id']}Z{k}"} if q["op"] == "send" and k < n else {}) for k in range(n, 0, -1)]
def looked(r, who, id, at, back):
    """What a receiver says that it found (C4), asked or not, now and then in a form that is refused."""
    q = {"at": at, "op": "checked", "session": who, "id": id, "key": r.choice(["1", "2", "3", "4", "5", "6", "7"] * 4 + ["", "k" * 65]), "found": r.choice(["not_done", "unclear"] * 6 + ["done"]), "note": r.choice(["the log is empty", "no such file"] * 6 + [str(r.randrange(9)) for _ in range(8)] + ["", "x" * 8001])}
    return attempts(r, q, back)
def decided(r, out):
    """How many findings the person had seen when they decided (A2): mostly all, now and then none or too many."""
    for q in out:
        if q["op"] in ("retry", "close") and (x := r.random()) < .92: q["findings"] = "all" if x < .8 else r.randrange(4)
    return out
def stored(out, at):
    """What each message says as it was stored: until 2026-12-26 nothing asked for this, and the hops of answers differed unnoticed."""
    return [{"at": at, "op": "stored", "id": i} for i in dict.fromkeys(q["id"] for q in out if q["op"] == "send")]
def generate(seed):
    r = random.Random(f"limits {seed}"); base = compare.generate(seed, 45); out = []; label = {}; agents = {}; kinds = {}; n = 0; late = 0; back = {}; seen = set()
    limit = lambda p: r.choice([3, 5, 8, 20, 45, 61, 70, 130]) if r.random() < p else None
    for q in base:
        q = dict(q); late += r.choice([0, 0, 0, 0, 1, 2, 4]); q["at"] += late
        if q["op"] == "open": agents[q["session"]] = q
        for k in ("session",): q.get(k) in label and q.update({k: label[q[k]]})
        if q.get("gone"): q["gone"] = [label.get(x, x) for x in q["gone"]]
        if q["op"] == "send":
            if q["id"] not in kinds:
                k = q["kind"]; extra = {"deliver_within_s": limit(.35) if k in ("ask", "task", "inform") else limit(.01), "start_within_s": limit(.4) if k == "task" else limit(.01), "attempt": 1 if r.random() < .01 else None}
                extra["expires_in_s"] = limit(.35) if k in ("ask", "task") else limit(.01); kinds[q["id"]] = (k, extra)
            if q["kind"] in ("ask", "task") and q["id"] not in seen and back.get(q["reply_to"]) and r.random() < .8: kinds[q["id"]][1]["attempt"] = r.randrange(1, back[q["reply_to"]] + 2)
            q |= {k: v for k, v in kinds[q["id"]][1].items() if v is not None or k == "expires_in_s"}
            if q["kind"] in BELONGS + ("cancel",) and r.random() < .15: q["to"] = r.choice([[o["agent"]] for o in agents.values()] + [[o["agent"] for o in agents.values()]]) # to somebody else, or not (A2)
        if q["op"] == "confirm" and r.random() < .35:
            some = sorted(r.sample(range(4), r.randrange(1, 4))); out.append(q | {"items": some})
            if r.random() < .8: q = q | {"op": "release", "items": [i for i in range(6) if i not in some]}
            else: continue
        elif q["op"] == "confirm" and r.random() < .12: q["op"] = "release"
        if q["op"] == "restart" and r.random() < .6:
            out.append(q | {"computer": True}); gone = {x for o in out if o["op"] == "tick" for x in o.get("gone") or []}
            for s, o in list(agents.items()):
                now = label.get(s, s)
                if now in gone or r.random() < .1: continue
                n += 1; label[s] = f"r{n}"; out.append(o | {"at": q["at"], "session": label[s], "conversation": o["conversation"] if r.random() < .5 else f"rc{n}"}); r.random() < .8 and out.append({"at": q["at"], "op": "state", "session": label[s], "state": "idle"})
            continue
        of = q["reply_to"] if q["op"] == "send" and q["kind"] in BELONGS else q["id"] if q["op"] in ("retry", "close") else None
        if of and back.get(of) and q["id"] not in seen: out += attempts(r, q, back[of])
        else: out.append(q)
        if q["op"] == "retry": back[of] = back.get(of, 0) + 1
        if q["op"] == "send": seen.add(q["id"])
        ids = [i for i, (k, _) in kinds.items() if k in ("ask", "task")]
        if ids and r.random() < .25: out.append({"at": q["at"], "op": r.choice(["request", "history"]), "id": r.choice(ids[-6:])})
        if ids and r.random() < .1: i = r.choice(ids[-4:]); out += looked(r, r.choice([label.get(s, s) for s in agents]), i, q["at"], back.get(i, 0))
        if ids and r.random() < .12: out.append({"at": q["at"], "op": "findings", "session": r.choice([None] + [label.get(s, s) for s in agents]), "id": r.choice(ids[-6:])})
        if ids and r.random() < .15: out.append({"at": q["at"], "op": "sees", "session": r.choice([None] + [label.get(s, s) for s in agents]), "id": r.choice(ids[-6:])})
        if r.random() < .12 and any(o["op"] == "send" and o["kind"] == "accept" for o in out): out.append(r.choice([o for o in out if o["op"] == "send" and o["kind"] == "accept"]) | {"at": q["at"]})
    end = out[-1]["at"] + 200
    return decided(r, out) + [{"at": end, "op": o, "id": i} for i, (k, _) in kinds.items() if k in ("ask", "task") for o in ("history", "request")] + stored(out, end)
def aimed(seed, lives=12):
    """Short lives of one request, one after the other, with everything close together: old claims, the same accept again, releases,
    changes of the conversation, restarts, giving back, questions about the request, refusals, sessions that do not take the task."""
    r = random.Random(f"aimed {seed}"); out = []; t = 1000
    for life in range(lives):
        a, b = f"s{life}", f"r{life}"; k = c = back = 0; claims = []; accepts = []; names = []; asked = []; kind = r.choice(["task"] * 4 + ["ask", "ask", "inform"]); limit = lambda p, m=40: r.randrange(3, m) if r.random() < p else None; main_id = f"msg_{life:010d}"
        def add(op, **f): out.append({"at": t, "op": op} | f)
        def start(same=False): nonlocal c; c += 1; add("open", session=f"{b}.{c}", agent=b, project="/p", tasks_from=[a] if r.random() < .88 else [], conversation=f"{b}same" if same else f"{b}c{c}"); r.random() < .5 and add("state", session=f"{b}.{c}", state=r.choice(["idle", "working"]))
        def say(who, kind, **f):
            nonlocal k; k += 1; id = f"msg_{life:06d}A{k:05d}"; q = {"at": t, "op": "send"} | ({"session": who, "id": id, "kind": kind, "to": [], "parts": [{"type": "text", "text": f"t{k}"}], "reply_to": main_id, "timing": None, "expires_in_s": None} | f); out.extend(attempts(r, q, back) if kind in BELONGS and who != a else [q]); return id
        add("open", session=a, agent=a, project="/p", tasks_from=[], conversation=a); start(r.random() < .3); h = f"h{life}"; helped = []; add("open", session=h, agent=h, project="/p", tasks_from=[b], conversation=h)
        def give_on(who): # the receiver gives work on for its request, and somebody does it or not (A4, A6)
            if helped and r.random() < .25: out.append(next(o for o in out if o.get("id") == r.choice(helped[:1]) and o["op"] == "send") | {"at": t, "session": who})
            else: helped.append(say(who, r.choice(["task"] * 5 + ["ask"]), to=[h], parts=[{"type": "text", "text": r.choice(["one", "two", "three"])}], **({"attempt": r.randrange(1, back + 3)} if back and r.random() < .85 else {})))
            if r.random() < .5: add("take", session=h, point="working", claim=f"{h}k{len(out)}"); add("confirm", session=h, claim=out[-1]["claim"])
            if r.random() < .3: say(h, r.choice(["done", "failed"]), reply_to=r.choice(helped))
        first = {"to": [b], "reply_to": None, "deliver_within_s": limit(.6), "start_within_s": limit(.6, 60) if kind == "task" else None, "expires_in_s": limit(.4, 70) if kind != "inform" else None, "parts": [{"type": "text", "text": "do"}]}
        say(a, kind, **first, id=main_id)
        for _ in range(r.randrange(8, 26)):
            t += r.choice([0, 0, 1, 1, 2, 3, 5, 6]); me = f"{b}.{c}"; x = r.random()
            if x < .22: k += 1; l = f"{b}k{k}"; add("take", session=me, point="working", claim=l); claims.append((me, l))
            elif x < .40 and claims: w, l = r.choice(claims[-3:]); add("confirm", session=r.choice([w, w, me]), claim=l, **({"items": [r.randrange(2)]} if r.random() < .2 else {}))
            elif x < .47 and claims: w, l = r.choice(claims[-2:]); add("release", session=w, claim=l, **({"items": [r.randrange(2)]} if r.random() < .2 else {}))
            elif x < .57: accepts.append(say(me, "accept"))
            elif x < .63 and accepts: i = r.choice(accepts); q = next(o for o in out if o.get("id") == i and o["op"] == "send"); out.append(q | {"at": t, "session": me})
            elif x < .68: say(me, "progress")
            elif x < .70: say(me, "failed")
            elif x < .72: say(me, "decline", parts=[{"type": "data", "data": {"reason": r.choice(["unsafe", "private", "needs_person"])}}])
            elif x < .745: say(me, "reply" if kind == "ask" else "done")
            elif x < .765: asked.append(say(me, "ask", to=[a], parts=[{"type": "text", "text": r.choice(["q", "q", "p"])}], **({"attempt": r.randrange(1, back + 2)} if r.random() < .8 else {}))); add("take", session=me, point="idle", claim=f"{b}w{k}")
            elif x < .79 and asked: k += 1; l = f"{a}k{k}"; add("take", session=a, point="working", claim=l); add("confirm", session=a, claim=l); say(a, "reply", reply_to=r.choice(asked)); add("take", session=me, point="idle", claim=f"{b}w{k}")
            elif x < .80 and asked: i = r.choice(asked); out.append(next(o for o in out if o.get("id") == i and o["op"] == "send") | {"at": t, "session": me}); add("take", session=me, point="idle", claim=f"{b}y{k}.{len(out)}")
            elif x < .82: add("tick", gone=[me]); start(r.random() < .3)
            elif x < .84: k += 1; add("conversation", session=me, conversation=f"{b}n{k}")
            elif x < .87: add("restart", computer=True); start(r.random() < .3)
            elif x < .90: [add("take", session=me, point="idle", claim=f"{b}i{k}.{n}") for n in range(r.choice([3, 6]))]; k += 1
            elif x < .955: out.extend(attempts(r, {"at": t, "op": "retry", "id": main_id}, back)); back += 1
            elif x < .96: out.extend(attempts(r, {"at": t, "op": "close", "id": main_id}, back))
            elif x < .975 or not names: names.append(say(a, kind, **(first | {"deliver_within_s": 9})))
            else: out.append(next(o for o in out if o.get("id") == r.choice(names[:1]) and o["op"] == "send") | {"at": t})
            if r.random() < .3: add("history", id=main_id)
            me = f"{b}.{c}"
            if r.random() < .12: out.extend(looked(r, me, main_id, t, back))
            if r.random() < .1: give_on(me)
            if kind == "task" and r.random() < .08: # permitted, given on, and then withdrawn or given back
                k += 1; l = f"{b}g{k}"; add("take", session=me, point="working", claim=l); add("confirm", session=me, claim=l); r.random() < .8 and say(me, "accept"); give_on(me); r.random() < .4 and give_on(me); y = r.random()
                if y < .35: say(a, "cancel")
                elif y < .8: add("conversation", session=me, conversation=f"{b}G{k}"); r.random() < .7 and out.extend(attempts(r, {"at": t, "op": "retry", "id": main_id}, back)); back += 1
                elif y < .9: out.extend(attempts(r, {"at": t, "op": "close", "id": main_id}, back))
                t += r.choice([0, 1, 6]); add("take", session=me, point=r.choice(["working", "inbox"]), claim=f"{l}b"); claims.append((me, f"{l}b")); r.random() < .5 and add("confirm", session=me, claim=f"{l}b"); r.random() < .4 and give_on(me)
            if r.random() < .03: say(a, "cancel", **({"to": [r.choice([b, h])]} if r.random() < .4 else {})); add("take", session=me, point="working", claim=f"{b}v{k}"); claims.append((me, f"{b}v{k}")); give_on(me)
            if r.random() < .05: say(me, r.choice(["done", "reply", "accept", "progress"]), to=r.choice([[a], [h], [a, h]]))
            if kind == "task" and r.random() < .1: # interrupted, asked to check, and then anything that may follow
                k += 1
                if r.random() < .5: add("conversation", session=me, conversation=f"{b}m{k}")
                else: add("tick", gone=[me]); start(); me = f"{b}.{c}"
                l = f"{b}h{k}"; add("take", session=me, point=r.choice(["working", "idle", "inbox"]), claim=l); r.random() < .9 and add("confirm", session=me, claim=l); claims.append((me, l))
                for n in range(r.randrange(1, 7)):
                    t += r.choice([0, 0, 1, 5]); y = r.random()
                    if y < .4: add("take", session=me, point=r.choice(["idle", "turn_end", "turn_end", "inbox", "working"]), claim=f"{l}.{n}")
                    elif y < .6: out.extend(looked(r, me, main_id, t, back))
                    elif y < .68: say(me, r.choice(["done", "failed", "accept", "progress"]))
                    elif y < .74: say(me, "decline", parts=[{"type": "data", "data": {"reason": "unsafe"}}])
                    elif y < .8: add("conversation", session=me, conversation=f"{b}q{k}.{n}")
                    elif y < .86: out.extend(attempts(r, {"at": t, "op": "retry", "id": main_id}, back)); back += 1
                    elif y < .88: add("pending", session=me)
                    elif y < .9: add("findings", session=r.choice([None, a, me]), id=main_id)
                    elif y < .94: add("sees", session=me, id=main_id)
                    else: add("request", id=main_id, **r.choice([{}, {"session": a}, {"session": me}]))
            if r.random() < .08: k += 1; l = f"{b}c{k}"; add("take", session=me, point=r.choice(["idle", "turn_end", "inbox"]), claim=l); claims.append((me, l)); r.random() < .8 and add("confirm", session=me, claim=l)
        t += r.choice([20, 80]); me = f"{b}.{c}"; names and out.append(next(o for o in out if o.get("id") == names[0]) | {"at": t}); r.random() < .5 and say(me, "failed"); say(me, "reply" if kind == "ask" else "done")
        for o in ("history", "request"): add(o, id=main_id)
        for w in (None, me): add("sees", session=w, id=main_id)
        for w in (None, a, me): add("findings", session=w, id=main_id)
        add("take", session=me, point="inbox", claim=f"{b}z"); add("take", session=a, point="inbox", claim=f"{a}z") if r.random() < .2 else None; t += 2000
    return decided(r, out) + stored(out, t)
def trace(s): return aimed(s // 2) if s % 2 else generate(s // 2)
