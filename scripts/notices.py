"""Collect the exact locked dependency notices for this em executable's target."""
from pathlib import Path
import json
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def run(*cmd):
    return subprocess.check_output(cmd, cwd=ROOT, text=True)


def collect():
    if sys.argv[1:] not in ([], ['--remote-client']):
        sys.exit('usage: notices.py [--remote-client]')
    extra = ['--features', 'remote-client'] if sys.argv[1:] else []

    target = re.search(r'^host: (.*)$', run('rustc', '-vV'), re.M)[1]
    tree = run('cargo', 'tree', '--locked', '-p', 'em', '--target', target,
               '--prefix', 'none', '--edges', 'normal,build', '--format', '{p}', *extra)
    wanted = {tuple(line.split()[:2]) for line in tree.splitlines()}
    metadata = json.loads(run('cargo', 'metadata', '--locked', '--format-version', '1',
                              '--filter-platform', target, *extra))
    print('Elastic Message third-party notices for', target)
    print('Includes build dependencies. Bundled SQLite is in the public domain.')
    groups = {}
    for pkg in sorted(metadata['packages'], key=lambda p: (p['name'], p['version'])):
        key = (pkg['name'], 'v' + pkg['version'])
        if key not in wanted:
            continue
        wanted.remove(key)
        if not pkg['source']:
            continue
        base = Path(pkg['manifest_path']).parent
        files = sorted(path for path in base.iterdir() if path.is_file() and
                       re.match(r'^(licen[cs]e|copying|notice)([._-]|$)', path.name, re.I))
        if not files:
            sys.exit('Review license files for ' + pkg['name'])
        label = ' '.join(key)
        print(label, pkg['license'], pkg.get('repository') or '')
        for path in files:
            groups.setdefault(path.read_text(encoding='utf-8').strip(), []).append(label + '/' + path.name)
    if wanted:
        sys.exit('Unresolved packages: ' + str(sorted(wanted)))
    for body, names in groups.items():
        print('\n' + '=' * 72, *names, '', body, sep='\n')


if __name__ == '__main__':
    collect()
