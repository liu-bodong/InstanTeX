# InstanTeX

A TeX engine written in Rust. The goal is a fast, standalone engine that runs real LaTeX documents and their common packages, with the instant feedback people expect from Typst.

InstanTeX is a faithful port of Knuth's `tex.web`, not a reimplementation of LaTeX on a new model. Compatibility comes first: if TeX prints it in the log, InstanTeX should print it the same way.

## Status: milestone 2, math and alignments

What works today:

- the full input/expansion machinery: macros, conditionals, `\csname`, `\edef`, `\uppercase`, `\futurelet`, `\afterassignment`, registers, grouping and `\global`
- TFM fonts, ligatures and kerning
- Knuth–Plass line breaking, including hyphenation (patterns and `\hyphenation`), `\parshape`, `\hangindent` and `\looseness`
- the page builder: inserts, footnotes, marks, `\vsplit`, `\output`, headlines and leaders
- `\write`, `\openout`, `\message`, `\show*`, `\tracingparagraphs`, `\tracingpages` and TeX's error messages with context
- math mode: all of TeX's appendix G (fractions, radicals, accents, limits, sub/superscripts, `\left`/`\right`, `\mathchoice`, displays with `\eqno`/`\leqno`), so plain's `\matrix`, `\pmatrix`, `\cases` and `\eqalignno` work
- alignments: `\halign` and `\valign` with spans, `\omit`, `\noalign`, periodic preambles and display alignments
- a PDF writer that embeds Type 1 fonts (via `pdftex.map`) and renders pages in parallel

Not done yet:

- `\read`, font re-encoding (`.enc`), font subsetting
- e-TeX and pdfTeX extensions, which LaTeX needs; the next milestone
- format dumping and incremental recompilation

## Correctness

`tests/golden/compare.sh NAME` runs a test file through Knuth's `tex` (as IniTeX loading `plain.tex`) and through InstanTeX, then diffs the two logs. Every test below matches byte for byte, including `\showbox`, `\showlists` and paragraph and page tracing output:

| test | covers |
|---|---|
| `story` | the plain TeX sample story |
| `paras` | ligatures, hyphenation, left/right skips, hanging indentation, `\parshape`, `\looseness` |
| `pages` | footnotes, inserts, marks, headlines, leaders, `\vsplit` |
| `gpl` | the GPL v3 text with box and tracing output |
| `macros` | expansion, conditionals, registers, `\show`, `\loop`, errors |
| `math` | every noad type, styles, spacing, delimiters, radicals, accents, limits, displays and equation numbers |
| `align` | `\halign`/`\valign`, spans, `\omit`, `\noalign`, `\tabskip`, periodic preambles, plain's matrix macros |
| `matherr` | error recovery in math mode, `\showlists` inside formulas |
| `alignerr` | error recovery in alignments |
| `errors` | about 60 error paths with TeX's help texts, runaway arguments, `\errmessage`/`\errhelp` |
| `pageerr` | page builder, `\vsplit` and output routine errors |

```sh
cargo build --release
for t in story paras pages gpl macros math align matherr alignerr errors pageerr; do tests/golden/compare.sh $t; done
```

## Speed

`python3 bench/run.py empty gpl5 math` runs each engine 7 times and reports the median. `gpl5` is the GPL v3 set five times (54 pages). `math` is 9 pages of formulas, displays, matrices and alignments. The comparison is pdfTeX with a preloaded plain format, pdfTeX loading plain.tex from source (as InstanTeX does), and InstanTeX with and without PDF output.

| document | pdftex (fmt) | pdftex -ini | instantex | instantex, no PDF |
|---|---|---|---|---|
| empty | 13.4 ms | 17.8 ms | 6.8 ms | 6.2 ms |
| gpl5 (54 pages) | 56.0 ms | 61.7 ms | 45.4 ms | 44.1 ms |
| math (9 pages) | 29.1 ms | 31.0 ms | 21.8 ms | 20.7 ms |

These numbers come from a noisy 4-core cloud machine. InstanTeX does not use a format file yet; it reads `plain.tex` on every run.

## Usage

```sh
instantex [--ini] [--no-pdf] [--quiet] FILE
```

This runs `\input plain \input FILE` and writes `FILE.pdf` and `FILE.log`. Fonts and inputs are found through an existing TeX Live installation (its `ls-R` databases).

## Layout

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). The modules follow the parts of `tex.web`: `expand`, `scan`, `cond`, `prefixed`, `maincontrol`, `pack`, `math`, `align`, `linebreak`, `hyph`, `page`, `show`, and `pdf` for output.

## License

Apache-2.0. See [LICENSE](LICENSE).
