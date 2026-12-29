"""Tests the suite itself: a right program passes, a wrong one fails and the cause is named, and what cannot be asked is not called right."""
import json, pathlib, subprocess, sys, tempfile
HERE = pathlib.Path(__file__).parent; TESTS = HERE.parent; BROKER = (TESTS / "behaviour/second/broker.mjs").read_text(); GOOD = f"node '{TESTS}/behaviour/second/broker.mjs'"; READER = f"node '{TESTS}/messages/reader.mjs'"
sys.path.insert(0, str(HERE)); import build
with tempfile.TemporaryDirectory() as d:
    d = pathlib.Path(d); tool = d / "em-conform"; tool.write_bytes(build.pack()); assert build.pack() == tool.read_bytes(), "the same content must give the same file"
    def run(*a): p = subprocess.run([sys.argv[1] if len(sys.argv) > 1 else sys.executable, str(tool), *a], cwd=d, capture_output=True, text=True); r = d / "conformance.json"; out = json.loads(r.read_text()) if r.exists() else None; r.unlink(missing_ok=True); return p.returncode, p.stdout + p.stderr, out
    def broken(old, new): assert BROKER.count(old) == 1, old; (d / "bad.mjs").write_text(BROKER.replace(old, new)); return "node bad.mjs"
    code, text, r = run("--driver", GOOD, "--reader", READER, "--strict"); assert code == 0 and not r["failed"] and r["areas"]["Obligations"]["result"] == "PASS", text
    assert r["areas"]["Identity and authority"]["result"] == "PARTIAL" and "EM-IDN-001" in r["not_tested"] and "not passed" in text, "what was not tested must be said"
    code, text, r = run("--reader", READER); assert code == 0 and r["areas"]["Delivery"]["result"] == "NOT RUN", text
    code, text, r = run("--driver", broken("ATTEMPTS = 5", "ATTEMPTS = 6")); assert code == 1 and text.split("cause first:\n  ")[1].startswith("EM-DLV-008"), text
    # A correct prefix cannot hide a failed process or surplus output.
    (d / "suffix.py").write_text("""import subprocess, sys
p = subprocess.run(sys.argv[2:], input=sys.stdin.buffer.read(), capture_output=True)
sys.stdout.buffer.write(p.stdout)
if sys.argv[1] == 'exit':
    sys.exit(7)
print(sys.argv[1])
""")
    for option, command, rule in [("--driver", GOOD, "EM-DLV-008"), ("--reader", READER, "EM-MSG")]:
        for suffix in ("exit", "null", "malformed"):
            code, text, r = run(option, f"{sys.executable} suffix.py {suffix} {command}", "--only", rule)
            assert code == 2 and r is None, (option, suffix, code, text)
    # Another error is not called wrong, since several may be right, but it is shown; --strict counts it.
    (d / "other.py").write_text("import subprocess, sys\np = subprocess.run(sys.argv[1:], input=sys.stdin.read(), capture_output=True, text=True); print(p.stdout.replace('\"rate_limited\"', '\"denied\"'), end='')\n")
    code, text, r = run("--driver", f"{sys.executable} other.py {GOOD}"); assert code == 0 and r["look_at"] and "by hand" in text, text
    code, text, r = run("--driver", f"{sys.executable} other.py {GOOD}", "--strict"); assert code == 1 and "EM-OBL-019" in r["failed"], text
    # `1` is not `true`, and whoever stops in the middle has failed.
    code, text, r = run("--driver", f"{sys.executable} -c \"import subprocess,sys; print(subprocess.run(sys.argv[1:], input=sys.stdin.read(), capture_output=True, text=True).stdout.replace(':true', ':1').replace(': true', ': 1'), end='')\" {GOOD}"); assert code == 1, text
    (d / "stops.py").write_text("import sys\nfor n, l in enumerate(sys.stdin):\n    if n == 1: sys.exit('out of ideas')\n    print('{\"ok\": null}', flush=True)\n"); code, text, r = run("--driver", f"{sys.executable} stops.py"); assert code == 1 and "out of ideas" in text, text
    for c in ("./nothing", "false", "echo hi"): code, text, r = run("--driver", c); assert code == 2 and r is None, (c, code, text)
print("the suite passes and fails as it should")
