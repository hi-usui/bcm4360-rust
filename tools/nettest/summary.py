#!/usr/bin/env python3
"""Compare net-test.py runs side by side, as a Markdown table.

usage: summary.py RUN.json [RUN.json ...] > summary.md

Each column is a run; each row a test, with its result and the summary line
net-test.py printed. A test a run did not include is left empty; a later
run's result for the same test replaces an earlier one with the same label
prefix (pass --merge LABEL=RUN.json to fold a re-run into a column).
"""
import argparse
import json
import sys


def load(path):
    with open(path) as f:
        return json.load(f)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('runs', nargs='+')
    ap.add_argument('--merge', action='append', default=[],
                    help='COLUMN_INDEX=RUN.json: its tests replace those of column COLUMN_INDEX (0-based)')
    args = ap.parse_args()

    cols = [load(p) for p in args.runs]
    for m in args.merge:
        idx, _, path = m.partition('=')
        extra = {r['name']: r for r in load(path)['results'] if r['name'] != 'env'}
        col = cols[int(idx)]
        col['results'] = [extra.get(r['name'], r) for r in col['results']]
        col.setdefault('merged', []).append(path.rsplit('/', 1)[-1])

    names = []
    for c in cols:
        for r in c['results']:
            if r['name'] not in names:
                names.append(r['name'])

    def head(c):
        return f"{c['driver']}, {c['profile']}"

    out = sys.stdout
    out.write('| test | ' + ' | '.join(head(c) for c in cols) + ' |\n')
    out.write('| --- |' + ' --- |' * len(cols) + '\n')
    passed = []
    for c in cols:
        passed.append(f"{sum(r['ok'] for r in c['results'])}/{len(c['results'])}")
    out.write('| **passed** | ' + ' | '.join(passed) + ' |\n')
    for n in names:
        cells = []
        for c in cols:
            r = next((r for r in c['results'] if r['name'] == n), None)
            if r is None:
                cells.append('')
                continue
            s = r['summary'].replace('|', '/')
            cells.append(('' if r['ok'] else '**FAIL** ') + s)
        out.write(f'| {n} | ' + ' | '.join(cells) + ' |\n')
    out.write('\nRuns: ' + '; '.join(
        f"{head(c)}: {c['label']} started {c['started'][:19]}Z"
        + (f" (with {', '.join(c['merged'])})" if c.get('merged') else '') for c in cols) + '\n')
    return 0


if __name__ == '__main__':
    sys.exit(main())
