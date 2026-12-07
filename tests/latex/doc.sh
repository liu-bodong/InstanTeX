#!/bin/sh
# Typesets LaTeX documents with pdflatex and with InstanTeX (from its own
# pdflatex format, built into a temporary cache) and compares the logs,
# ignoring the banner, pdfTeX's font map line and the closing statistics.
# It checks that the page content streams are pdflatex's (see streams.py).
# With poppler's pdffonts installed, it also checks that every font is
# embedded and that the PDF is no more than 10% larger than pdflatex's.
#   tests/latex/doc.sh [N]   shows the first N lines of a mismatch
here=$(cd "$(dirname "$0")" && pwd)
bin=${INSTANTEX:-$here/../../target/release/instantex}
work=$(mktemp -d)
export INSTANTEX_CACHE="$work/cache"
fail=0
norm() {
  # pdflatex lists the embedded font files after its statistics, InstanTeX
  # (which has none) right after the last `)': drop both.
  sed -e '1,/^\*\*/d' -e '/^Here is how much/,$d' -e '/^Output written on/,$d' "$1" | sed -e 's/ *$//' |
    awk 'skip { next } { i = index($0, ")</"); if (i) { print substr($0, 1, i); skip = 1; next } print }'
}
for doc in hello bench microtype; do
  mkdir -p "$work/$doc/ref"
  cp "$here/$doc.tex" "$work/$doc/" && cp "$here/$doc.tex" "$work/$doc/ref/"
  # Twice, so that cross-references come from the .aux file.
  (cd "$work/$doc/ref" && for i in 1 2; do pdflatex -interaction=nonstopmode "$doc" </dev/null >/dev/null 2>&1; done)
  (cd "$work/$doc" && for i in 1 2; do "$bin" --quiet --latex "$doc" </dev/null >/dev/null 2>&1; done)
  norm "$work/$doc/ref/$doc.log" > "$work/$doc/a.txt"
  norm "$work/$doc/$doc.log" > "$work/$doc/b.txt"
  if diff "$work/$doc/a.txt" "$work/$doc/b.txt" > "$work/$doc/d.txt"; then
    echo "PASS latex $doc ($(wc -l < "$work/$doc/a.txt") log lines)"
  else
    echo "FAIL latex $doc ($work/$doc)"; head -"${1:-40}" "$work/$doc/d.txt"; fail=1
  fi
  python3 "$here/streams.py" "$work/$doc/ref/$doc.pdf" > "$work/$doc/sa.txt"
  python3 "$here/streams.py" "$work/$doc/$doc.pdf" > "$work/$doc/sb.txt"
  if diff "$work/$doc/sa.txt" "$work/$doc/sb.txt" > "$work/$doc/sd.txt"; then
    echo "PASS latex $doc page contents ($(grep -c . "$work/$doc/sa.txt") lines)"
  else
    echo "FAIL latex $doc page contents ($work/$doc/sd.txt)"; head -"${1:-40}" "$work/$doc/sd.txt" | cut -c1-300; fail=1
  fi
  if command -v pdffonts >/dev/null; then
    missing=$(pdffonts "$work/$doc/$doc.pdf" | awk 'NR>2 && $(NF-4)!="yes"')
    a=$(wc -c < "$work/$doc/ref/$doc.pdf"); b=$(wc -c < "$work/$doc/$doc.pdf")
    if [ -n "$missing" ] || [ $((b * 10)) -gt $((a * 11)) ]; then
      echo "FAIL latex $doc PDF ($b bytes, pdflatex $a)"; echo "$missing"; fail=1
    else
      echo "PASS latex $doc PDF ($b bytes, pdflatex $a)"
    fi
  fi
done
[ $fail = 0 ] && rm -rf "$work"
exit $fail
