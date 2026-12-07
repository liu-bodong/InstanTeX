# InstanTeX architecture

InstanTeX is a TeX engine written in Rust. The goal is a drop-in engine for
real-world LaTeX documents (the LaTeX format and the common packages run
unchanged) that is fast enough to recompile on every keystroke.

## Principles

1. **Real TeX semantics.** Packages are programs written against TeX's
   primitives. InstanTeX implements those primitives with TeX's exact rules
   (tokenizer, expansion, grouping, box/glue arithmetic, line and page
   breaking), so that documents typeset identically to Knuth's TeX and pdfTeX.
   Correctness is checked by comparing `\showbox` output with real TeX
   (see `tests/`).
2. **Speed from architecture, not from shortcuts.** TeX itself is fast; what is
   slow is redoing all of the work after every edit. InstanTeX is designed
   around recompiling only what changed:
   - All engine state lives in one `Engine` value. Shared data (macro bodies,
     token lists, fonts) is reference counted, so a snapshot of the engine is
     cheap to take.
   - `--serve` takes snapshots after each page and every 20 ms between
     pages (the engine pauses at the top of `main_control`, where nothing
     of the run is on the Rust stack). A snapshot records how far each file
     had been read; after an edit, the run resumes from the last snapshot
     whose files are unchanged up to there, and writes a preview PDF as soon
     as the pages with the edited line are out. Still to do: stopping as
     soon as the output converges with the previous run (same state at a
     page boundary), the approach TeXpresso uses on top of a patched XeTeX.
   - The format (the state after loading `plain.tex` or `latex.ltx`) is itself
     a snapshot, kept in memory by a long-running process.
3. **A library first.** The `instantex` crate exposes the engine as a library;
   the `instantex` binary is a thin command-line tool on top. An editor such as
   MyLeaf links or spawns it and receives pages as they are shipped out,
   together with a source map (for SyncTeX-style navigation).

## Pipeline

```
  input files ──▶ tokenizer (catcodes, ^^ notation)            src/input.rs
                     │
                     ▼
                 expansion (macros, \if…, \csname, \the …)      src/expand.rs, src/cond.rs
                     │
                     ▼
                 main control (modes, assignments, grouping)    src/maincontrol.rs, src/prefixed.rs
                     │
           ┌─────────┴───────────┐
           ▼                     ▼
  horizontal lists        vertical lists
  (chars, ligatures,      (boxes, glue, penalties)
   kerns, discretionaries)        │
           │                     │
           ▼                     ▼
  Knuth–Plass line breaking   page builder + \output       src/linebreak.rs, src/page.rs
  + Liang hyphenation                │                     src/hyph.rs
           └──────────┬──────────────┘
                      ▼
                 \shipout ──▶ PDF writer (Type 1 fonts embedded)   src/pdf.rs
```

Support modules: scaled arithmetic exactly as in TeX (`src/arith.rs`), TFM
font metrics (`src/tfm.rs`), node lists and box packing (`src/node.rs`,
`src/pack.rs`), math lists and their conversion to boxes (`src/math.rs`, TeX's
appendix G), alignments (`src/align.rs`), the equivalents table with TeX's save stack (`src/eqtb.rs`),
and file lookup through the TeX Live `ls-R` databases (`src/files.rs`).

## Data structures

- **Tokens** are small `Copy` values: a character with its category code, or a
  control-sequence id. Control-sequence names are interned once.
- **Node lists** are `Vec<Node>`. A box owns its list. TeX's linked-list
  manipulations (ligature reconstitution, line breaking) are done on indices.
- **Math noads** are node variants too (`Node::Noad`, `Node::Fraction`,
  `Node::Style`, `Node::Choice`), each with its fields (nucleus, superscript,
  subscript) as an enum: empty, a math character, a box or a sub-mlist.
  `mlist_to_hlist` makes TeX's two passes over the list by index, storing each
  noad's translation beside it until the second pass assembles the hlist.
- **Alignments** keep the preamble records, the unset rows and TeX's
  `align_state` bookkeeping in an `AlignState` per nesting level; unset boxes
  are a `Node::Unset` variant until `fin_align` sets the column widths.
- **Equivalents** (meanings, registers, parameters, codes) are typed arrays
  with a level per entry; grouping uses TeX's save stack, so `\global`,
  `\aftergroup` and the restore order behave exactly as in TeX.

## Roadmap

1. **Plain TeX to PDF** (done): load the real `plain.tex`, typeset
   text with Computer Modern, hyphenation, line and page breaking, the plain
   output routine, and write a PDF.
2. **Math and alignments** (done): math lists to hlists (TeX's appendix G),
   `\halign`/`\valign`.
3. **e-TeX and pdfTeX extensions** needed by LaTeX: `\protected`,
   `\detokenize`, `\unexpanded`, `\numexpr` and friends, `\ifdefined`,
   `\ifcsname`, 32768 registers, `\pdfstrcmp`, `\pdfliteral`, and so on.
   Then load `latex.ltx` and run the common packages (amsmath, graphicx,
   hyperref, geometry, …), checked against pdfLaTeX.
4. **Incremental recompilation**: page-boundary snapshots and a
   long-running server process with previews for MyLeaf (`--serve`, done);
   convergence detection.
5. **Modern fonts**: OpenType/TrueType through a Unicode input path
   (XeTeX-style), with font subsetting.
