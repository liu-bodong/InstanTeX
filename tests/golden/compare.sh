#!/bin/sh
# Compare InstanTeX's log with a reference engine for one test file.
#   compare.sh NAME         Knuth's tex as IniTeX loading plain.tex
#   ETEX=1 compare.sh NAME  pdftex -etex (extended mode, DVI output) loading plain.tex
#   PDF=1 compare.sh NAME   pdftex -etex in PDF mode, also comparing the page
#                           content streams (tests/latex/streams.py)
# Runs in a scratch dir; prints a diff and exits 1 on mismatch.
set -e
here=$(cd "$(dirname "$0")" && pwd)
bin=${INSTANTEX:-$here/../../target/release/instantex}
name=$1
work=$(mktemp -d)
cp "$here/$name.tex" "$work/"
cd "$work"
if [ -n "$PDF" ]; then
  first="\\input plain \\input $name"
  pdftex -ini -etex -interaction=nonstopmode -jobname="$name" "$first" >/dev/null 2>&1 || true
  mv "$name.log" ref.log; mv "$name.pdf" ref.pdf
  "$bin" --quiet --ini --etex --jobname "$name" "$first" >/dev/null 2>&1 || true
  python3 "$here/../latex/streams.py" ref.pdf > sa.txt
  python3 "$here/../latex/streams.py" "$name.pdf" > sb.txt
  if ! diff -u sa.txt sb.txt > sdiff.txt; then
    echo "FAIL $name (pdf) page contents ($work)"; head -${LINES_SHOWN:-40} sdiff.txt | cut -c1-300; exit 1
  fi
  label="$name (pdf)"
elif [ -n "$ETEX" ]; then
  first="\\pdfoutput=0 \\input plain \\input $name"
  pdftex -ini -etex -interaction=nonstopmode -jobname="$name" "$first" >/dev/null 2>&1 || true
  mv "$name.log" ref.log
  "$bin" --quiet --ini --etex --jobname "$name" "$first" >/dev/null 2>&1 || true
  label="$name (etex)"
else
  tex -ini -interaction=nonstopmode -jobname="$name" "\\input plain \\input $name" >/dev/null 2>&1 || true
  mv "$name.log" ref.log
  "$bin" --quiet "$name" >/dev/null 2>&1 || true
  label="$name"
fi
# Drop everything up to the `**' line, and from "Output written" on (pdfTeX's PDF statistics), which differ by design.
norm() { sed -e '1,/^\*\*/d' -e '/^Output written on/,$d' -e '/^No pages of output/d' "$1"; }
norm ref.log > a.txt
norm "$name.log" > b.txt
if diff -u a.txt b.txt > diff.txt; then
  echo "PASS $label"; rm -rf "$work"; exit 0
else
  echo "FAIL $label ($work)"; head -${LINES_SHOWN:-40} diff.txt; exit 1
fi
