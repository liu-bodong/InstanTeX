#!/usr/bin/env python3
"""Times InstanTeX against pdfTeX on the benchmark documents (median of N runs)."""
import os, shutil, statistics, subprocess, sys, tempfile, time
here = os.path.dirname(os.path.abspath(__file__))
bin_ = os.environ.get("INSTANTEX", os.path.join(here, "..", "target", "release", "instantex"))
N = int(os.environ.get("RUNS", "7"))
def timeit(cmd, cwd):
    ts = []
    for _ in range(N):
        t = time.perf_counter()
        subprocess.run(cmd, cwd=cwd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        ts.append(time.perf_counter() - t)
    return statistics.median(ts) * 1000
docs = sys.argv[1:] or ["gpl5"]
print(f"{'document':<10} {'pdftex (fmt)':>13} {'pdftex -ini':>12} {'instantex':>10} {'no pdf':>8}")
for d in docs:
    w = tempfile.mkdtemp()
    shutil.copy(os.path.join(here, d + ".tex"), w)
    a = timeit(["pdftex", "-interaction=batchmode", d], w)
    b = timeit(["pdftex", "-ini", "-interaction=batchmode", "-jobname=" + d, "\\pdfoutput=1 \\input plain \\input " + d], w)
    c = timeit([bin_, "--quiet", d], w)
    e = timeit([bin_, "--quiet", "--no-pdf", d], w)
    print(f"{d:<10} {a:>10.1f} ms {b:>9.1f} ms {c:>7.1f} ms {e:>5.1f} ms")
    shutil.rmtree(w)
