#!/bin/sh
# Runs every golden test against Knuth's TeX, then the e-TeX tests (and the TeX ones again) against pdftex -etex;
# the pdf-* tests run in PDF mode only.
here=$(cd "$(dirname "$0")" && pwd)
fail=0
for f in "$here"/*.tex; do
  n=$(basename "$f" .tex)
  case $n in
    pdf-*) PDF=1 LINES_SHOWN=${LINES_SHOWN:-10} "$here/compare.sh" "$n" || fail=1; continue ;;
    etex-*) ;;
    *) LINES_SHOWN=${LINES_SHOWN:-10} "$here/compare.sh" "$n" || fail=1 ;;
  esac
  ETEX=1 LINES_SHOWN=${LINES_SHOWN:-10} "$here/compare.sh" "$n" || fail=1
done
exit $fail
