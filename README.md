# InstanTeX

A TeX engine written in Rust. The goal is a fast, standalone engine that runs real LaTeX documents and their common packages, with the instant feedback people expect from Typst.

InstanTeX is a faithful port of Knuth's `tex.web`, not a reimplementation of LaTeX on a new model. Compatibility comes first: if TeX prints it in the log, InstanTeX should print it the same way.

## Status: milestone 4, formats and instant LaTeX

What works today:

- the full input/expansion machinery: macros, conditionals, `\csname`, `\edef`, `\uppercase`, `\futurelet`, `\afterassignment`, registers, grouping and `\global`
- TFM fonts, ligatures and kerning
- Knuth–Plass line breaking, including hyphenation (patterns and `\hyphenation`), `\parshape`, `\hangindent` and `\looseness`
- the page builder: inserts, footnotes, marks, `\vsplit`, `\output`, headlines and leaders
- `\write`, `\openout`, `\message`, `\show*`, `\tracingparagraphs`, `\tracingpages` and TeX's error messages with context
- math mode: all of TeX's appendix G (fractions, radicals, accents, limits, sub/superscripts, `\left`/`\right`, `\mathchoice`, displays with `\eqno`/`\leqno`), so plain's `\matrix`, `\pmatrix`, `\cases` and `\eqalignno` work
- alignments: `\halign` and `\valign` with spans, `\omit`, `\noalign`, periodic preambles and display alignments
- a PDF writer that embeds subset Type 1 fonts (via `pdftex.map`, with `.enc` re-encoding, `SlantFont` and `ExtendFont`), expands virtual fonts (`.vf`, as PSNFSS's Times, Helvetica and Palatino use), embeds METAFONT-only fonts as Type 3 bitmaps (from PK files, made with `mktexpk` when missing), writes object streams, and renders pages in parallel; LaTeX documents come out slightly smaller than `pdflatex`'s
- e-TeX's extended mode (`--etex`): `\numexpr` and friends, `\protected`, `\unless`, `\ifdefined`/`\ifcsname`, `\scantokens`/`\everyeof`, `\readline`, `\middle`, `\marks` classes, registers up to 32767, `\interlinepenalties` and the other penalty arrays, `\lastlinefit`, `\pagediscards`/`\splitdiscards`, `\showgroups`/`\showtokens`/`\showifs` and `\tracinggroups`/`\tracingifs`/`\tracingassigns`
- pdfTeX's primitives: `\pdfliteral`, `\pdfcolorstack`, `\pdfobj`, `\pdfxform`, `\pdfximage` (PNG, JPEG and pages of PDF files, so `\includegraphics` of a `.pdf` works) and `\pdfximagebbox`, `\pdfannot`, links, `\pdfdest`, `\pdfoutline`, `\pdfinfo`/`\pdfcatalog`, `\pdfstrcmp`, `\pdfmdfivesum`, random numbers, `\pdfprimitive`, `\letterspacefont` and the per-character font codes
- LaTeX: `latex.ltx` loads with a log identical to pdfTeX's, and simple articles (sections, `amsmath`, lists, tables, cross references) typeset with logs identical to `pdflatex`'s
- format files: `\dump` in `--ini` mode, `--fmt NAME` or a first line `&NAME`, and `--latex`, which builds the pdflatex format into a cache the first time
- preamble snapshots: the state right after `\begin{document}` is saved, so the next run with the same preamble starts from there (invalidated when the preamble, any file it read, the format or the binary changes)
- `--watch`: keeps the engine in memory, typesets again when an input changes, and reruns for cross references
- `--serve`: a long-running engine for editors. It copies its state after every page (and every 20 ms between pages), so a run after an edit resumes from the last copy before the edit, and it writes a preview PDF as soon as the pages with the edit are typeset, before the run ends (see below)
- `\write18` as pdflatex runs it by default (restricted: only TeX Live's `shell_escape_commands`, without a shell), so `.eps` figures are converted by `repstopdf`
- `--synctex`: writes `FILE.synctex.gz` in pdfTeX's format, for the `synctex` tool and PDF viewers
- `--file-line-error` (errors start with `file:line:`, as with TeX Live's `-file-line-error`) and the `max_print_line` environment variable (wrap width of the log and terminal)
- TeX's capacities as TeX Live sets them (input stack, grouping levels, expansion depth, parameter and save stacks, semantic nest, main memory), so a macro that never stops expanding ends in a fraction of a second with `TeX capacity exceeded`, as with pdflatex, instead of filling memory
- file access as in TeX Live: `openout_any` (default `p`: no absolute paths outside `TEXMFOUTPUT`, no `..`, no dot files) and `openin_any` (default `a`) limit the files a document may write and read

Not done yet:

- fonts it cannot embed get an `InstanTeX warning:` line in the log
- TeX--XeT (`\beginL` and friends) and `\savinghyphcodes`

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
| `capacity-*` | `TeX capacity exceeded` for grouping levels, the input stack and expansion depth |
| `restores` | `\tracingrestores` for every kind of equivalent |

The `etex-*` tests compare against `pdftex -ini -etex` (with `ETEX=1`, as `tests/golden/run.sh` does): `etex-expr`, `etex-groups`, `etex-ifs`, `etex-scan` (`\scantokens`, `\everyeof`, penalty arrays, font codes), `etex-prim` (`\pdfprimitive`), `etex-middle`, `etex-discards`, `etex-fonts` (`\letterspacefont`, `\pdfcopyfont`), `etex-assigns` (`\tracingassigns`), `etex-lastlinefit` and `etex-pdfrefs` (`\pdffontobjnum`, `\pdfpageref`, `\pdfxformname`, article threads, links and destinations). Every other test also runs in extended mode and must match there too.

```sh
cargo build --release
cargo test --release    # unit tests: file parsers (TFM, PNG, JPEG, PK, Type 1 subsetting, PDF), arithmetic, scanning
tests/golden/run.sh
tests/latex/format.sh   # LaTeX's format build, compared with pdftex's log up to \dump
tests/latex/doc.sh      # LaTeX documents, compared with pdflatex's log and PDF
```

CI runs all of these, and `cargo clippy --all-targets -- -D warnings`, on every pull request (`.github/workflows/ci.yml`).

## Speed

`python3 bench/run.py empty gpl5 math` runs each engine 7 times and reports the median. `gpl5` is the GPL v3 set five times (54 pages). `math` is 9 pages of formulas, displays, matrices and alignments. The comparison is pdfTeX with a preloaded plain format, pdfTeX loading plain.tex from source (as InstanTeX does), and InstanTeX with and without PDF output.

| document | pdftex (fmt) | pdftex -ini | instantex | instantex, no PDF |
|---|---|---|---|---|
| empty | 13.4 ms | 17.8 ms | 6.8 ms | 6.2 ms |
| gpl5 (54 pages) | 56.0 ms | 61.7 ms | 45.4 ms | 44.1 ms |
| math (9 pages) | 29.1 ms | 31.0 ms | 21.8 ms | 20.7 ms |

These numbers come from a noisy 4-core cloud machine. InstanTeX reads `plain.tex` on every run here.

LaTeX, median wall time against `pdflatex` (TeX Live 2023, pdfTeX 1.40.25) on the documents in `tests/latex`. `hello` is a one-page article with `amsmath`, a section reference, an equation, a list and a table; `bench` is 19 pages of the same kind of material. Both engines write the same log.

| document | pdflatex | instantex `--latex` | first run, no snapshot | `--watch` recompile |
|---|---|---|---|---|
| hello (1 page) | 157 ms | 31 ms | 52 ms | |
| bench (19 pages) | 250 ms | 81 ms | 123 ms | 74 to 92 ms |

## Usage

```sh
instantex [--ini] [--etex] [--fmt NAME | --latex] [--jobname NAME] [--watch | --serve] [--no-pdf] [--no-cache] [--quiet] [--file-line-error] [--synctex] FILE
```

`instantex --latex paper.tex` runs LaTeX; `instantex --latex --watch paper.tex` typesets again on every save.

`instantex --latex --synctex --serve paper.tex` typesets once for each `compile` line on standard input and answers with one JSON object per line on standard output:

- `{"event":"preview","pages":N,"hashes":[...],"ms":T}`: the pages with the edit are typeset (found by their SyncTeX lines, so use `--synctex`), and `paper.preview.pdf` holds the N pages so far; the run goes on
- `{"event":"done","code":C,"pages":N,"hashes":[...],"ms":T,"resumed":K}`: the run wrote `paper.pdf`, the log and the other outputs exactly as a run without `--serve` would, after resuming from a copy taken after page K
- `{"event":"aborted","ms":T}`: a line arrived during the run, which stopped without writing its outputs (only once its preview, if one was due, was out)

`hashes` has one hash per page of how the page looks, so a viewer can redraw only the pages that changed. On `tests/latex/bench.tex` (19 pages), an edit shows in the preview about 30 ms after `compile`, wherever it is, and the run ends 45 to 130 ms after it (copying and the preview cost a run that starts near the beginning more than the 81 ms of a one-shot run). On MyLeaf's 7-page ICML 2027 example paper, the preview takes 40 to 70 ms and a one-shot run about 215 ms. The copies take about 15 MB each; the engine keeps 16 of them, spread over the document. `tests/latex/serve.sh` checks that the outputs equal a one-shot run's. Formats, snapshots, font programs, the file index and the font-map index are cached in `$INSTANTEX_CACHE`, else `$XDG_CACHE_HOME/instantex`, else `~/.cache/instantex`.

This runs `\input plain \input FILE` and writes `FILE.pdf` and `FILE.log`. `--etex` enters e-TeX's extended mode with pdfTeX's primitives and pdfTeX's default page setup, as `pdftex` does. Fonts and inputs are found through an existing TeX Live installation, in the same trees and order as kpathsea: its `ls-R` databases, and on disk in the trees kpathsea searches without one, such as `TEXMFHOME` (`~/texmf`, or `~/Library/texmf` on macOS) for your own packages.

## Layout

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). The modules follow the parts of `tex.web`: `expand`, `scan`, `cond`, `prefixed`, `maincontrol`, `pack`, `math`, `align`, `linebreak`, `hyph`, `page`, `show`, and `pdf` for output.

## License

Apache-2.0. See [LICENSE](LICENSE).
