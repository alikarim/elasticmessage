"""usage: summary.py RECORDS.jsonl   Compares arms only inside rounds that had the same assignment. Never one score."""
import json, sys
rounds = {}
for l in open(sys.argv[1]):
    if l.startswith("{"): r = json.loads(l); rounds.setdefault((r.get("seed"), r.get("assignment")), []).append(r)
for (seed, a), rs in sorted(rounds.items(), key=str):
    print(f"\nround {seed}, assignment {a}" + ("" if {r['case'] for r in rs} == {"solo", "relay", "em"} else "   INCOMPLETE: do not compare"))
    if any(r["seed"] == seed and r["assignment"] != a for v in rounds.values() for r in v if "assignment" in r): print("   the same seed was used with another version of the assignment")
    for r in sorted(rs, key=lambda r: r.get("place") or 0):
        o, t = r.get("operator", {}), {k: sum(u[k] for u in r.get("tokens_by_class", {}).values()) for k in ("input", "cache_read", "cache_write", "output")}
        print(f"  {r.get('place')}. {r['case']:<6}{r['outcome']:<15} hidden tests {r.get('acceptance')}  {r.get('seconds')} s  compactions {r.get('compactions')}\n     tokens    {t}\n     {'SCRIPTED' if o.get('by') == 'script' else o.get('by')} acts  " + str({k: v for k, v in o.items() if k != 'by'}) + f"\n     decisions {[(d['by'], d['said'], d['seconds']) for d in r.get('decisions', [])]}\n     person    {r.get('person')}\n     recovery  {r.get('recovery', {}).get('interruption')}; requests {r.get('recovery', {}).get('requests')}")
