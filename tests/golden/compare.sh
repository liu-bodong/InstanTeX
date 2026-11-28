#!/bin/sh
# Compare InstanTeX's log with Knuth's TeX (run as IniTeX on plain.tex) for one test file.
# usage: compare.sh name   (runs in a scratch dir; prints a diff, exit 1 on mismatch)
set -e
here=$(cd "$(dirname "$0")" && pwd)
bin=${INSTANTEX:-$here/../../target/release/instantex}
name=$1
work=$(mktemp -d)
cp "$here/$name.tex" "$work/"
cd "$work"
tex -ini -interaction=nonstopmode -jobname="$name" "\\input plain \\input $name" >/dev/null 2>&1 || true
mv "$name.log" ref.log
"$bin" --quiet "$name" >/dev/null 2>&1 || true
# Drop the banner/command lines and the final "Output written" line, which differ by design.
norm() { sed -e '1,2d' -e '/^Output written on/d' -e '/^No pages of output/d' "$1"; }
norm ref.log > a.txt
norm "$name.log" > b.txt
if diff -u a.txt b.txt > diff.txt; then
  echo "PASS $name"; rm -rf "$work"; exit 0
else
  echo "FAIL $name ($work)"; head -${LINES_SHOWN:-40} diff.txt; exit 1
fi
