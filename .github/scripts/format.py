"""Require rustfmt on new Rust files and reduce churn in existing modules."""
import difflib
import subprocess
import sys
from pathlib import Path


def git(*args):
    return subprocess.check_output(["git", *args])


def distance(source):
    if not source:
        return 0
    formatted = subprocess.run(
        ["rustfmt", "--edition", "2024", "--emit", "stdout"],
        input=source, stdout=subprocess.PIPE, check=True,
    ).stdout
    lines = difflib.SequenceMatcher(None, source.splitlines(True),
                                    formatted.splitlines(True), autojunk=False)
    return sum(max(j - i, b - a) for tag, i, j, a, b in lines.get_opcodes()
               if tag != "equal")


def main(base):
    failed = False
    paths = git("diff", "--no-renames", "--diff-filter=AM", "--name-only",
                "-z", base, "--", "*.rs").split(b"\0")
    for path in filter(None, paths):
        name = path.decode()
        before = git("ls-tree", "-z", base, "--", name)
        old = distance(git("show", f"{base}:{name}")) if before else 0
        new = distance(Path(name).read_bytes())
        print(f"{name}: {old} -> {new} lines differing from rustfmt")
        if new > old:
            failed = True
            print(f"Run rustfmt --edition 2024 {name}", file=sys.stderr)
    return failed


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
