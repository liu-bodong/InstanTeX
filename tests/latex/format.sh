#!/bin/sh
# Builds LaTeX's format with pdftex and with InstanTeX and compares the logs
# up to \dump; tests/latex/doc.sh then runs documents from the dumped format.
#   tests/latex/format.sh [N]   shows the first N lines of a mismatch
set -e
here=$(cd "$(dirname "$0")" && pwd)
bin=${INSTANTEX:-$here/../../target/release/instantex}
work=$(mktemp -d)
cd "$work"
mkdir ref
(cd ref && pdftex -ini -etex -interaction=nonstopmode -jobname pdflatex pdflatex.ini >/dev/null 2>&1) || true
"$bin" --quiet --ini --etex --jobname pdflatex pdflatex.ini >/dev/null 2>&1 || true
# Drop the banner and everything from \dump on.
norm() { sed -e '1,/^\*\*/d' -e '/^Beginning to dump on file/,$d' -e '/^No pages of output/d' "$1"; }
norm ref/pdflatex.log > a.txt
norm pdflatex.log > b.txt
if diff a.txt b.txt > d.txt; then
  echo "PASS latex format ($(wc -l < a.txt) log lines)"; rm -rf "$work"; exit 0
else
  echo "FAIL latex format ($work)"; head -"${1:-40}" d.txt; exit 1
fi
