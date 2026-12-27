#!/usr/bin/env python3
"""notices.py FILE: the licences of everything by others that is in Atelier."""
import collections, json, pathlib, subprocess, sys
meta = json.loads(subprocess.run(['cargo', 'metadata', '--format-version', '1', '--filter-platform', 'x86_64-unknown-linux-gnu'], cwd=pathlib.Path(__file__).parent, stdout=subprocess.PIPE, check=True).stdout)
texts, silent = collections.defaultdict(list), []
for p in sorted(meta['packages'], key=lambda p: p['name']):
    if not p['source']: continue
    name = f"{p['name']} {p['version']} ({p['license']})"
    files = [f for f in sorted(pathlib.Path(p['manifest_path']).parent.iterdir()) if f.is_file() and f.name.upper().startswith(('LICEN', 'COPYING', 'COPYRIGHT', 'NOTICE', 'UNLICENSE'))]
    for f in files: texts[f.read_text(errors='replace').strip()].append(name)
    if not files: silent.append(f"{name} by {', '.join(p['authors']) or 'its authors'}, {p['repository']}")
out = ['Atelier contains these works by others. Thank you!', '',
       'Icon: hammer, leather and light from Poly Haven, blueprint paper from Openclipart (all CC0).', '']
if silent: out += ['Without a licence file of their own:', *('  ' + s for s in silent), '']
for t, names in texts.items(): out += ['=' * 78, *names, '-' * 78, t, '']
pathlib.Path(sys.argv[1]).write_text('\n'.join(out))
