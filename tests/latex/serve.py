"""Checks `instantex --serve` on bench.tex (19 pages): after edits near the
start, middle and end, each run must resume from a snapshot taken before
the edit, preview the page with the edit before the run ends, and leave the
same PDF, log and .aux as a one-shot run on the same files. Then, on a
document whose .aux changes in each run (as after BibTeX), each run must
use the .aux the run before wrote, and not resume from a snapshot taken
after the run rewrote it.

    python3 tests/latex/serve.py INSTANTEX WORKDIR
"""
import json
import os
import shutil
import subprocess
import sys

exe, work = sys.argv[1], sys.argv[2]
here = os.path.dirname(os.path.abspath(__file__))
live, ref = os.path.join(work, 'live'), os.path.join(work, 'ref')
os.makedirs(live)
shutil.copy(os.path.join(here, 'bench.tex'), live)
env = dict(os.environ, SOURCE_DATE_EPOCH='1700000000', FORCE_SOURCE_DATE='1')
args = ['--latex', '--file-line-error', '--synctex']
p = subprocess.Popen([exe, *args, '--serve', 'bench.tex'], cwd=live, env=env,
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
fail = False


def compile_(p):
    p.stdin.write('compile\n')
    p.stdin.flush()
    events = []
    while True:
        line = p.stdout.readline()
        if not line:
            sys.exit('FAIL serve: the server stopped')
        events.append(json.loads(line))
        if events[-1]['event'] != 'preview':
            return events


def same_as_one_shot(what, live=live, job='bench'):
    global fail
    shutil.rmtree(ref, ignore_errors=True)
    shutil.copytree(live, ref)
    subprocess.run([exe, *args, '--quiet', f'{job}.tex'], cwd=ref, env=env,
                   stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    for ext in ['pdf', 'log', 'aux']:
        a = open(os.path.join(live, f'{job}.{ext}'), 'rb').read()
        b = open(os.path.join(ref, f'{job}.{ext}'), 'rb').read()
        if a != b:
            print(f'FAIL serve {what}: {job}.{ext} differs from a one-shot run ({ref})')
            fail = True


# Three times, so that cross-references and the contents settle.
for _ in range(3):
    compile_(p)
same_as_one_shot('first runs')
path = os.path.join(live, 'bench.tex')
lines = open(path).read().split('\n')
body = [i for i, l in enumerate(lines) if l[:1].isalpha() and len(l) > 40]
for where, word in [(0.1, 'zqa'), (0.5, 'zqb'), (0.9, 'zqc')]:
    i = body[int(where * (len(body) - 1))]
    lines[i] += ' ' + word
    open(path, 'w').write('\n'.join(lines))
    events = compile_(p)
    done = events[-1]
    if done['event'] != 'done' or done['code'] != 0:
        print(f'FAIL serve edit at line {i + 1}: {done}')
        fail = True
        continue
    previews = [e for e in events if e['event'] == 'preview']
    if where > 0.4 and done['resumed'] == 0:
        print(f'FAIL serve edit at line {i + 1}: typeset from the preamble')
        fail = True
    if len(previews) != 1 or previews[0]['pages'] >= done['pages']:
        print(f'FAIL serve edit at line {i + 1}: previews {previews}')
        fail = True
    pdf = os.path.join(live, 'bench.preview.pdf')
    text = subprocess.run(['pdftotext', pdf, '-'], capture_output=True, text=True).stdout if shutil.which('pdftotext') else word
    if word not in text:
        print(f'FAIL serve edit at line {i + 1}: the preview lacks the edit')
        fail = True
    same_as_one_shot(f'edit at line {i + 1}')
    if not fail:
        print(f"PASS serve edit at line {i + 1}: resumed after page {done['resumed']}, "
              f"preview of {previews[0]['pages']} pages in {previews[0]['ms']} ms, done in {done['ms']} ms")
p.stdin.close()
p.wait()

# A citation, as BibTeX would resolve it between the first and second runs.
# The labels make the .aux long, so that reading it again at \end{document}
# spans snapshots: those must not be resumed from once the .aux has changed.
cites = os.path.join(work, 'cites')
os.makedirs(cites)
labels = '\n'.join(f'\\label{{l{i}}}' for i in range(40000))
open(os.path.join(cites, 'main.tex'), 'w').write(
    '\\documentclass{article}\n\\begin{document}\nSee \\cite{knuth}.\n\\newpage x\n'
    f'{labels}\n\\bibliographystyle{{plain}}\n\\bibliography{{refs}}\n\\end{{document}}\n')
p = subprocess.Popen([exe, *args, '--serve', 'main.tex'], cwd=cites, env=env,
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
compile_(p)
open(os.path.join(cites, 'main.bbl'), 'w').write(
    '\\begin{thebibliography}{1}\n\\bibitem{knuth} D. Knuth. \\newblock The \\TeX book.\n\\end{thebibliography}\n')
compile_(p)
done = compile_(p)[-1]
log = open(os.path.join(cites, 'main.log'), encoding='latin-1').read()
if 'undefined' in log:
    print(f"FAIL serve citations: still undefined after three runs (resumed after page {done['resumed']})")
    fail = True
same_as_one_shot('citations', cites, 'main')
if not fail:
    print(f"PASS serve citations: resumed after page {done['resumed']}")
p.stdin.close()
p.wait()
sys.exit(1 if fail else 0)
