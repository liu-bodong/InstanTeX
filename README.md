# InstanTeX

A TeX engine written in Rust. The goal is a fast, standalone engine that runs real LaTeX documents and their common packages, with the instant feedback people expect from Typst.

InstanTeX is a faithful port of Knuth's `tex.web`, not a reimplementation of LaTeX on a new model. Compatibility comes first: if TeX prints it in the log, InstanTeX should print it the same way.

## Status: milestone 1, plain TeX to PDF

What works today:

- the full input/expansion machinery: macros, conditionals, `\csname`, `\edef`, `\uppercase`, `\futurelet`, `\afterassignment`, registers, grouping and `\global`
- TFM fonts, ligatures and kerning
- Knuth–Plass line breaking, including hyphenation (patterns and `\hyphenation`), `\parshape`, `\hangindent` and `\looseness`
- the page builder: inserts, footnotes, marks, `\vsplit`, `\output`, headlines and leaders
- `\write`, `\openout`, `\message`, `\show*`, `\tracingparagraphs`, `\tracingpages` and TeX's error messages with context
- a PDF writer that embeds Type 1 fonts (via `pdftex.map`) and renders pages in parallel

Not done yet:

- math mode and alignments (`\halign`, `\valign`) are stubs; the next milestone
- `\read`, font re-encoding (`.enc`), font subsetting
- e-TeX and pdfTeX extensions, which LaTeX needs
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

```sh
cargo build --release
for t in story paras pages gpl macros; do tests/golden/compare.sh $t; done
```

## Speed

`python3 bench/run.py empty gpl5` runs each engine 7 times and reports the median. `gpl5` is the GPL v3 set five times (54 pages). The comparison is pdfTeX with a preloaded plain format, pdfTeX loading plain.tex from source (as InstanTeX does), and InstanTeX with and without PDF output.

| document | pdftex (fmt) | pdftex -ini | instantex | instantex, no PDF |
|---|---|---|---|---|
| empty | 18.7 ms | 22.6 ms | 9.9 ms | 7.8 ms |
| gpl5 (54 pages) | 74.4 ms | 78.5 ms | 53.0 ms | 48.0 ms |

These numbers come from a noisy 4-core cloud machine. InstanTeX does not use a format file yet; it reads `plain.tex` on every run.

## Usage

```sh
instantex [--ini] [--no-pdf] [--quiet] FILE
```

This runs `\input plain \input FILE` and writes `FILE.pdf` and `FILE.log`. Fonts and inputs are found through an existing TeX Live installation (its `ls-R` databases).

## Layout

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). The modules follow the parts of `tex.web`: `expand`, `scan`, `cond`, `prefixed`, `maincontrol`, `pack`, `linebreak`, `hyph`, `page`, `show`, and `pdf` for output.

## License

Apache-2.0. See [LICENSE](LICENSE).
