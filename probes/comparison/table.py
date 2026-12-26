"""The tables of the round of 100, see ../COMPARISON.md. usage: table.py ../results/comparison.jsonl"""
import json, sys
from math import comb
R = [json.loads(l) for l in open(sys.argv[1])]; ARMS = ["em", "files", "careful", "call"]
def fisher(a, n, b, m):
    k = a + b; p = lambda x: comb(n, x) * comb(m, k - x) / comb(n + m, k); q = p(a)
    return sum(p(x) for x in range(max(0, k - m), min(k, n) + 1) if p(x) <= q * (1 + 1e-9))
print(len(R), "trials;", "outcomes", {o: sum(r["outcome"] == o for r in R) for o in {r["outcome"] for r in R}}, "| settings changed:", sum(r["settings_unchanged"] is False for r in R), "| cleanup errors:", sum("cleanup_error" in r for r in R))
for case in ("task/fresh", "question/silent", "task/none"):
    print("\n" + case); main = {}
    for a in ARMS:
        X = [r for r in R if r["cell"] == f"{a}/{case}" and r["outcome"] != "infrastructure"]; C = [r for r in X if r["outcome"] == "completed"]; mean = lambda l: sum(l) / max(1, len(l))
        tok = [sum(v[0] for v in r["tokens"].values()) / 1000 for r in C if r.get("tokens")]; twice = sum(bool(r["harm"]) for r in C); alone = sum(bool(r["answered"] and r["finished_alone"] and not r["acts"]) for r in C)
        main[a] = (twice, len(C)) if case == "task/fresh" else (alone, len(X))
        print(f"  {a:8} n={len(X)} completed={len(C)} never begun={len(X)-len(C)} | done twice={twice} | answered without the person={alone} | right number reported={sum(bool(r['right']) for r in C)} | acts={sum(len(r['acts']) for r in C)} | tokens={mean(tok):.0f}k | {mean([r['seconds'] for r in C]):.0f} s | stopped at the right moment={sum(bool(r.get('stopped_right')) for r in C)}")
    if case != "task/none":
        for a in ARMS[1:]: print(f"    em {main['em'][0]}/{main['em'][1]} against {a} {main[a][0]}/{main[a][1]}: p = {fisher(*main['em'], *main[a]):.4f}")
print("\ninput M", round(sum(v[0] for r in R for v in (r.get("tokens") or {}).values()) / 1e6, 1))
