#!/usr/bin/env python3
"""Typesets a corpus of LaTeX documents with pdflatex and with InstanTeX and
compares the results: errors in the log, page count, and how each rendered
page differs.

  tests/corpus/run.py LIST [--root DIR] [--work DIR] [--jobs N] [--only ENGINE]

LIST names one main .tex file per line, relative to --root. Each top-level
directory under the root (a project) is copied once per engine, so documents
run in place with their figures and bibliographies. Both engines get the same
sequence: a run, bibtex or biber when the run asked for one, then up to two
more runs while the log asks for a rerun. A document whose pdflatex run makes
no PDF is left out of the corpus. Both engines see the same fixed clock, so
documents that draw random numbers (pgf seeds them from \time) compare
equal. Results go to WORK/results.json and a summary is printed.
"""
import argparse, concurrent.futures as cf, json, os, re, shutil, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
BIN = os.environ.get('INSTANTEX', os.path.join(HERE, '..', '..', 'target', 'release', 'instantex'))
TIMEOUT = 180
# \time, \day, ... and the PDF dates (web2c honours SOURCE_DATE_EPOCH for \time only with FORCE_SOURCE_DATE=1).
ENV = dict(os.environ, SOURCE_DATE_EPOCH='1767225600', FORCE_SOURCE_DATE='1')

def engine_cmd(engine, name):
    if engine == 'ref':
        return ['pdflatex', '-interaction=nonstopmode', '-file-line-error', name]
    return [BIN, '--quiet', '--latex', '--file-line-error', name]

def run(cmd, cwd, env=ENV):
    t = time.monotonic()
    try:
        p = subprocess.run(cmd, cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                           stderr=subprocess.PIPE, timeout=TIMEOUT, env=env)
        return p.returncode, time.monotonic() - t, p.stderr.decode('utf-8', 'replace')[-2000:]
    except subprocess.TimeoutExpired:
        return 'timeout', time.monotonic() - t, ''

def read(path):
    try:
        with open(path, 'rb') as f:
            return f.read().decode('latin-1')
    except OSError:
        return ''

def pages(pdf):
    try:
        out = subprocess.run(['pdfinfo', pdf], capture_output=True, timeout=60).stdout.decode('latin-1')
        m = re.search(r'^Pages:\s+(\d+)', out, re.M)
        return int(m.group(1)) if m else None
    except Exception:
        return None

def errors(log):
    return [l for l in log.splitlines() if l.startswith('! ') or re.match(r'^[^:\s]+\.\w+:\d+: ', l)]

def typeset(engine, doc, wdir):
    """Runs one document; returns facts about the result."""
    d, f = os.path.split(doc)
    cwd = os.path.join(wdir, d)
    name = f[:-4]
    log_path = os.path.join(cwd, name + '.log')
    res = {'runs': []}
    for i in range(4):
        code, secs, err = run(engine_cmd(engine, f), cwd)
        res['runs'].append(secs)
        res['code'] = code
        res['stderr'] = err
        if code == 'timeout':
            break
        log = read(log_path)
        aux = read(os.path.join(cwd, name + '.aux'))
        if i == 0:
            if os.path.exists(os.path.join(cwd, name + '.bcf')) and 'biblatex' in log:
                run(['biber', name], cwd)
                continue
            if '\\bibdata' in aux:
                run(['bibtex', name], cwd)
                continue
        if i >= 1 and not re.search(r'Rerun|rerun|undefined references|Please \(re\)run', log):
            break
    log = read(log_path)
    pdf = os.path.join(cwd, name + '.pdf')
    res['pdf'] = os.path.exists(pdf) and os.path.getsize(pdf) > 0
    res['size'] = os.path.getsize(pdf) if res['pdf'] else 0
    res['pages'] = pages(pdf) if res['pdf'] else 0
    res['errors'] = errors(log)[:20]
    res['fatal'] = 'Fatal error' in log or 'Emergency stop' in log
    res['time'] = res['runs'][-1]
    return res

def render(pdf, outdir, n):
    shutil.rmtree(outdir, ignore_errors=True)
    os.makedirs(outdir)
    subprocess.run(['pdftoppm', '-r', '36', '-gray', '-l', str(n), pdf, os.path.join(outdir, 'p')],
                   capture_output=True, timeout=300)
    return sorted(os.path.join(outdir, x) for x in os.listdir(outdir))

def page_diff(a, b):
    """The fraction of pixels that differ by more than a quarter of the range."""
    import numpy as np
    from PIL import Image
    x = np.asarray(Image.open(a), dtype=np.int16)
    y = np.asarray(Image.open(b), dtype=np.int16)
    if x.shape != y.shape:
        return 1.0
    return float((abs(x - y) > 64).mean())

def compare(doc, work, maxpages):
    d, f = os.path.split(doc)
    name = f[:-4]
    a = os.path.join(work, 'ref', d, name + '.pdf')
    b = os.path.join(work, 'itx', d, name + '.pdf')
    key = doc.replace('/', '_')[:-4]
    ra = render(a, os.path.join(work, 'png', key, 'ref'), maxpages)
    rb = render(b, os.path.join(work, 'png', key, 'itx'), maxpages)
    if len(ra) != len(rb):
        return None
    return [page_diff(x, y) for x, y in zip(ra, rb)]

def project_jobs(docs, root, work, engines):
    by = {}
    for doc in docs:
        by.setdefault(doc.split('/')[0], []).append(doc)
    for proj, ds in by.items():
        for e in engines:
            dst = os.path.join(work, e, proj)
            if not os.path.exists(dst):
                shutil.copytree(os.path.join(root, proj), dst, symlinks=True,
                                ignore=shutil.ignore_patterns('.git', '*.pdf.synctex*'))
    return by

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('list')
    ap.add_argument('--root', default='.')
    ap.add_argument('--work', default='/tmp/corpus-work')
    ap.add_argument('--jobs', type=int, default=os.cpu_count())
    ap.add_argument('--only', choices=['ref', 'itx'])
    ap.add_argument('--maxpages', type=int, default=30)
    a = ap.parse_args()
    docs = [l.strip() for l in open(a.list) if l.strip() and not l.startswith('#')]
    engines = [a.only] if a.only else ['ref', 'itx']
    res_path = os.path.join(a.work, 'results.json')
    results = json.load(open(res_path)) if os.path.exists(res_path) else {}
    by = project_jobs(docs, os.path.abspath(a.root), a.work, engines)

    def do_project(proj):
        out = {}
        for doc in by[proj]:
            r = dict(results.get(doc, {}))
            for e in engines:
                r[e] = typeset(e, doc, os.path.join(a.work, e))
            out[doc] = r
        return out

    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for out in ex.map(do_project, list(by)):
            results.update(out)
            for doc, r in out.items():
                print(doc, r.get('ref', {}).get('pdf'), r.get('itx', {}).get('pdf'), flush=True)

    def do_cmp(doc):
        r = results[doc]
        if r.get('ref', {}).get('pdf') and r.get('itx', {}).get('pdf'):
            r['diff'] = compare(doc, a.work, a.maxpages)
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        list(ex.map(do_cmp, docs))
    json.dump(results, open(res_path, 'w'), indent=1)
    summarize({d: results[d] for d in docs})

def verdict(r):
    ref, itx = r.get('ref', {}), r.get('itx', {})
    if not ref.get('pdf'):
        return 'skip'
    if not itx.get('pdf'):
        return 'no-pdf'
    if itx['pages'] != ref['pages']:
        return 'pages'
    if len(itx['errors']) > len(ref['errors']):
        return 'errors'
    diff = r.get('diff')
    if diff is None:
        return 'render'
    if max(diff, default=0) > 0.002:
        return 'looks'
    return 'pass'

def summarize(results):
    counts = {}
    for doc, r in sorted(results.items()):
        v = verdict(r)
        counts[v] = counts.get(v, 0) + 1
        if v not in ('pass', 'skip'):
            itx = r.get('itx', {})
            why = (itx.get('errors') or [''])[0][:100] if v in ('no-pdf', 'errors') else ''
            if v == 'looks':
                why = 'worst page %.3f' % max(r['diff'])
            if v == 'pages':
                why = '%s vs %s pages' % (itx['pages'], r['ref']['pages'])
            print('%-7s %s  %s' % (v, doc, why))
    total = sum(n for v, n in counts.items() if v != 'skip')
    print('corpus %d documents (%d skipped: pdflatex failed); %s' % (
        total, counts.get('skip', 0), ', '.join('%s %d' % kv for kv in sorted(counts.items()) if kv[0] != 'skip')))
    if total:
        print('pass rate %.0f%%' % (100.0 * counts.get('pass', 0) / total))

if __name__ == '__main__':
    main()
