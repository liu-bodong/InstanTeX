//! The engine state and its basic services: printing, the hash table,
//! grouping and the semantic nest.

use crate::arith::{print_scaled, Scaled};
use crate::cmd::*;
use crate::eqtb::{self, Eqtb, SaveEntry, Slot, Value};
use crate::files::FileFinder;
use crate::hyph::Hyphenator;
use crate::input::InputLevel;
use crate::node::{Fraction, Glue, Node};
use crate::page::PageState;
use crate::tfm::Font;
use crate::token::*;
use std::collections::HashMap;
use std::rc::Rc;

pub const NO_PRINT: u8 = 16;
pub const TERM_ONLY: u8 = 17;
pub const LOG_ONLY: u8 = 18;
pub const TERM_AND_LOG: u8 = 19;
pub const PSEUDO: u8 = 20;
pub const NEW_STRING: u8 = 21;
/// TeX's default `max_print_line`; TeX Live's environment variable of that name overrides it.
pub const MAX_PRINT_LINE: usize = 79;
pub const ERROR_LINE: usize = 79;
pub const HALF_ERROR_LINE: usize = 50;

/// One level of the semantic nest (tex.web §211–§213).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct ListState {
    pub mode: i32,
    pub list: Vec<Node>,
    pub prev_depth: Scaled,
    pub space_factor: i32,
    pub clang: i32,
    pub prev_graf: i32,
    pub mode_line: i32,
    /// Math mode's `incompleat_noad` (a fraction waiting for its denominator).
    pub incompleat: Option<Box<Fraction>>,
    /// e-TeX's `delim_ptr`: index of the most recent \left or \middle noad in a math left group.
    pub delim_ptr: Option<usize>,
}

impl ListState {
    pub fn new(mode: i32) -> ListState {
        ListState { mode, list: Vec::new(), prev_depth: IGNORE_DEPTH, space_factor: 1000, clang: 0, prev_graf: 0, mode_line: 0, incompleat: None, delim_ptr: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interaction {
    Batch,
    NonStop,
    Scroll,
    ErrorStop,
}

#[derive(Clone, Copy, Debug)]
pub struct CondRec {
    pub if_limit: u32,
    pub cur_if: u32,
    pub if_line: i32,
}

/// Extra data a group needs when it ends (TeX keeps these on the save stack).
#[derive(Clone, Debug)]
pub struct GroupData {
    pub code: u8,
    pub save_index: usize,
    pub line: i32,
    /// box context, spec, etc.
    pub saved: Vec<i32>,
}

/// TeX's capacities, as web2c's `texmf.cnf` sets them for pdflatex. TeX
/// stops with "TeX capacity exceeded" when a document needs more, which in
/// practice means a macro that never stops expanding.
pub mod capacity {
    /// `stack_size`: simultaneous input sources.
    pub const STACK_SIZE: usize = 10000;
    /// `param_size`: simultaneous macro parameters.
    pub const PARAM_SIZE: usize = 20000;
    /// `save_size`: values saved outside the current group.
    pub const SAVE_SIZE: usize = 200000;
    /// `nest_size`: simultaneous semantic levels.
    pub const NEST_SIZE: usize = 1000;
    /// web2c's `max_quarterword`, the deepest group.
    pub const GROUPING_LEVELS: u16 = 255;
    /// web2c's `expand_depth`: nested calls of `expand`.
    pub const EXPAND_DEPTH: u32 = 10000;
    /// `main_memory`: words for tokens and nodes. InstanTeX keeps them in
    /// growable lists, so it reports this capacity when a token list grows
    /// past it or the engine's heap (`HEAP`) passes `MAX_HEAP`.
    pub const MAIN_MEMORY: usize = 5000000;
    /// The memory InstanTeX lets a document fill, far above what real
    /// documents need, page snapshots of `--serve` included.
    pub const MAX_HEAP: usize = 4 << 30;
}

thread_local! {
    /// Bytes this thread holds on the heap, kept by the binary's allocator
    /// (0 where nothing keeps it). Per thread, so counting costs no atomic
    /// operations; the engine runs on one thread.
    pub static HEAP: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// Notes `n` bytes allocated (or freed, when negative) on this thread.
#[inline]
pub fn note_heap(n: isize) {
    HEAP.with(|h| h.set(h.get().wrapping_add(n)));
}

#[derive(Clone)]
pub struct Engine {
    /// The name pdfTeX's warnings give the program: pdflatex or pdftex.
    pub invocation_name: &'static str,
    // --- equivalents and grouping
    pub eq: Eqtb,
    pub cur_level: u16,
    pub save_stack: Vec<SaveEntry>,
    pub groups: Vec<GroupData>,
    pub cur_group: u8,
    // --- hash
    pub cs_names: Vec<Vec<u8>>,
    pub cs_map: crate::fxhash::FxHashMap<Vec<u8>, u32>,
    pub prim_names: HashMap<(u8, u32), &'static str>,
    /// pdfTeX's primitive table: the original meaning of every primitive, by name.
    pub prim_by_name: HashMap<&'static [u8], (u8, u32)>,
    pub no_new_control_sequence: bool,
    // --- input
    pub input: Vec<InputLevel>,
    pub param_stack: Vec<TokList>,
    pub align_state: i32,
    pub scanner_status: u8,
    pub warning_index: u32,
    pub force_eof: bool,
    pub name_in_progress: bool,
    pub open_parens: i32,
    pub job_name: Vec<u8>,
    pub read_open: [bool; 17],
    // --- current command
    pub cur_cmd: u8,
    pub cur_chr: u32,
    pub cur_cs: u32,
    pub cur_tok: Token,
    /// The control sequence whose macro meaning `cur_cmd` refers to (TeX keeps
    /// the macro's pointer in `cur_chr`).
    pub cur_mac_cs: u32,
    // --- scanning results
    pub cur_val: i32,
    pub cur_val_level: u8,
    pub cur_glue: Glue,
    pub cur_toks: Option<TokList>,
    pub radix: i32,
    pub cur_order: u8,
    pub arith_error: bool,
    pub after_token: Option<Token>,
    pub long_state: u8,
    // --- conditionals
    pub cond_stack: Vec<CondRec>,
    pub if_limit: u32,
    pub cur_if: u32,
    pub if_line: i32,
    pub skip_line: i32,
    // --- fonts
    pub fonts: Vec<Font>,
    pub font_paths: Vec<Option<std::path::PathBuf>>,
    // --- semantic nest
    pub nest: Vec<ListState>,
    pub cur_list: ListState,
    pub output_active: bool,
    pub adjust_tail: Option<Vec<Node>>,
    /// pdfTeX's pre-adjustment list (`\vadjust pre` material).
    pub pre_adjust_tail: Option<Vec<Node>>,
    pub last_badness: i32,
    pub pack_begin_line: i32,
    pub font_in_short_display: usize,
    // --- page builder
    pub page: PageState,
    pub dead_cycles: i32,
    pub insert_penalties: i32,
    pub cur_mark: [Option<TokList>; 5],
    /// e-TeX's mark classes other than 0: top, first, bot, split first, split bot.
    pub marks: std::collections::BTreeMap<u16, [Option<TokList>; 5]>,
    // --- line breaking / hyphenation
    pub hyph: Hyphenator,
    pub just_box: Option<Box<Node>>,
    // --- printing
    pub selector: u8,
    pub log: Vec<u8>,
    pub term: Vec<u8>,
    pub echo_terminal: bool,
    /// Width at which terminal and log lines wrap (`max_print_line`).
    pub max_print_line: usize,
    /// Errors start with `file:line:` instead of `!` (TeX Live's `-file-line-error`).
    pub file_line_error: bool,
    pub file_offset: usize,
    pub term_offset: usize,
    pub cur_string: Vec<u8>,
    pub write_open: [bool; 18],
    pub write_files: Vec<Vec<u8>>,
    pub write_names: Vec<Vec<u8>>,
    pub interaction: Interaction,
    pub error_count: i32,
    pub history_errors: i32,
    pub deletions_allowed: bool,
    pub stop_requested: bool,
    /// Nested calls of `expand` (web2c's `expand_depth_count`).
    pub expand_depth: u32,
    /// The selector put aside once a fatal error stopped the run, so the
    /// errors met while the Rust calls unwind are not shown (TeX jumps out).
    pub muted: Option<u8>,
    pub fatal: Option<String>,
    /// Whether this is INITEX (no format loaded): `\patterns` and `\dump` work.
    pub ini_version: bool,
    /// The job ended with `\dump` rather than `\end`.
    pub dump_requested: bool,
    /// TeX's `format_ident`, shown in the log banner.
    pub format_ident: Vec<u8>,
    /// pdfTeX's `{pdftex.map}` note has been printed.
    pub map_file_reported: bool,
    /// A preamble snapshot to take at `\begin{document}` (see `snapshot.rs`).
    pub checkpoint: Option<Box<crate::snapshot::Checkpoint>>,
    /// Terminal output so far, kept while a checkpoint is pending.
    pub term_record: Option<Vec<u8>>,
    /// The run continues from a snapshot: `\everyjob` has already been done.
    pub resumed: bool,
    /// Reusable buffers for macro arguments.
    pub buf_pool: Vec<Vec<Token>>,
    pub backup_cache: Vec<Option<TokList>>,
    pub pstack_pool: Vec<Vec<TokList>>,
    /// INSTANTEX_PROFILE: macro calls by control sequence.
    pub macro_counts: Option<crate::fxhash::FxHashMap<u32, u64>>,
    // --- output
    pub finder: FileFinder,
    /// Pages shipped out so far, shared with the page checkpoints of `serve.rs`.
    pub shipped: Vec<Rc<crate::page::ShippedPage>>,
    pub total_pages: i32,
    pub max_push: i32,
    pub jobname_set: bool,
    pub output_files: Vec<(Vec<u8>, Vec<u8>)>,

    pub par_cs: u32,
    pub write_cs: u32,
    pub shown_mode: i32,
    pub mag_set: i32,
    pub cancel_boundary: bool,
    pub set_box_allowed: bool,
    pub read_files: Vec<Option<(Rc<[u8]>, usize)>>,
    pub font_id_cs: crate::fxhash::FxHashSet<u32>,
    pub depth_threshold: i32,
    pub breadth_max: i32,
    pub show_prefix: String,
    pub math_warned: bool,
    /// Glue totals of the last hpack/vpack (TeX's total_stretch/total_shrink).
    pub total_stretch: [Scaled; 4],
    pub total_shrink: [Scaled; 4],
    /// Alignment state (§770): the stack of enclosing alignments and the current one.
    pub align_stack: Vec<(Option<crate::align::AlignState>, i32)>,
    pub align: Option<crate::align::AlignState>,
    /// Help lines for the next error, in display order.
    pub help: Vec<String>,
    pub use_err_help: bool,
    /// e-TeX extended mode (with pdfTeX's primitives), as `pdftex -etex`.
    pub etex: bool,
    /// TeX Live makes its pdfTeX formats with cp227.tcx, which makes tab, line
    /// feed, vertical tab and codes 128-255 printable; set when a format is loaded.
    pub tcx_printable: bool,
    /// pdfTeX's `frozen_primitive`: the internal form of \pdfprimitive (0 until e-TeX mode).
    pub frozen_primitive: u32,
    /// main_control should dispatch `cur_cmd` again without fetching (`goto reswitch`).
    pub reswitch: bool,
    /// e-TeX's `page_disc` and `split_disc`: items discarded at page and split tops.
    pub page_disc: Vec<Node>,
    pub split_disc: Vec<Node>,
    /// Unhashed copies of primitives (pdfTeX's `prim_eqtb`), by name.
    pub prim_copies: HashMap<Vec<u8>, u32>,
    /// pdfTeX's `is_in_csname`, for `\ifincsname`.
    pub is_in_csname: bool,
    /// When the run started, for `\pdfelapsedtime`.
    pub start_time: std::time::Instant,
    /// pdfTeX's `\pdfrandomseed`.
    pub random_seed: i32,
    pub randoms: crate::random::Randoms,
    /// pdfTeX's document-level PDF state (objects, outlines, destinations).
    pub pdf: crate::pdfext::PdfState,
    /// The token list being built by the current scanner, shown by `runaway` (TeX's temp_head/def_ref/hold_head).
    pub scan_buf: Vec<Token>,
    pub long_help_seen: bool,
    pub tally: usize,
    pub trick_buf: [u8; ERROR_LINE],
    pub trick_count: usize,
    pub first_count: usize,
    /// Every source file read, indexed by source id (0 is the terminal).
    pub sources: Vec<std::path::PathBuf>,
    /// The fonts and encoding files pdfTeX has announced in the log.
    pub fonts_shipped: std::collections::HashSet<u16>,
    pub encodings_shipped: std::collections::HashSet<String>,
    /// SyncTeX records, when asked for (`--synctex`).
    pub synctex: Option<crate::synctex::SyncTex>,
    /// Cache of file contents, so repeated runs (and \input of the same file) skip the disk.
    pub file_cache: HashMap<std::path::PathBuf, Rc<[u8]>>,
    /// Files this run wrote over (such as the `.aux` file at `\end{document}`),
    /// with what it had read from each before (None: it had not read it).
    /// What the run did before the write depends on that content, not on
    /// what `file_cache` holds after.
    pub overwritten: HashMap<std::path::PathBuf, Option<Rc<[u8]>>>,
    /// When set, `main_control` returns, with `paused` set, at the first
    /// command after each page is shipped out and after this much time
    /// without a page, so the caller can copy the engine; calling
    /// `main_control` again continues the run.
    pub pausing: Option<std::time::Duration>,
    pub paused: bool,
    /// Pages shipped when `main_control` last paused, and when.
    pub paused_pages: usize,
    pub paused_at: std::time::Instant,
    /// Commands since the clock was last read for `pausing`.
    pub pause_ticks: u32,
}

impl Engine {
    pub fn new(finder: FileFinder) -> Engine {
        let mut e = Engine {
            eq: Eqtb::new(),
            cur_level: 1,
            save_stack: Vec::new(),
            groups: Vec::new(),
            cur_group: BOTTOM_LEVEL,
            cs_names: Vec::new(),
            cs_map: Default::default(),
            prim_names: HashMap::new(),
            prim_by_name: HashMap::new(),
            no_new_control_sequence: true,
            input: Vec::new(),
            param_stack: Vec::new(),
            align_state: 1_000_000,
            scanner_status: 0,
            warning_index: 0,
            force_eof: false,
            name_in_progress: false,
            open_parens: 0,
            job_name: b"texput".to_vec(),
            read_open: [false; 17],
            cur_cmd: 0,
            cur_chr: 0,
            cur_cs: 0,
            cur_tok: Token::Char(0, 0),
            cur_mac_cs: 0,
            cur_val: 0,
            cur_val_level: 0,
            cur_glue: Glue::ZERO,
            cur_toks: None,
            radix: 0,
            cur_order: 0,
            arith_error: false,
            after_token: None,
            long_state: 0,
            cond_stack: Vec::new(),
            if_limit: 0,
            cur_if: 0,
            if_line: 0,
            skip_line: 0,
            fonts: vec![Font::null_font()],
            font_paths: vec![None],
            nest: Vec::new(),
            cur_list: ListState::new(VMODE),
            output_active: false,
            adjust_tail: None,
            pre_adjust_tail: None,
            last_badness: 0,
            pack_begin_line: 0,
            font_in_short_display: 0,
            page: PageState::new(),
            dead_cycles: 0,
            insert_penalties: 0,
            cur_mark: [None, None, None, None, None],
            marks: std::collections::BTreeMap::new(),
            hyph: Hyphenator::new(),
            just_box: None,
            selector: TERM_AND_LOG,
            log: Vec::new(),
            term: Vec::new(),
            echo_terminal: true,
            max_print_line: std::env::var("max_print_line").ok().and_then(|v| v.trim().parse().ok()).filter(|&n: &usize| n >= 60).unwrap_or(MAX_PRINT_LINE),
            file_line_error: false,
            file_offset: 0,
            term_offset: 0,
            cur_string: Vec::new(),
            write_open: [false; 18],
            write_files: vec![Vec::new(); 16],
            write_names: vec![Vec::new(); 16],
            interaction: Interaction::NonStop,
            error_count: 0,
            history_errors: 0,
            ini_version: true,
            dump_requested: false,
            map_file_reported: false,
            invocation_name: "pdftex",
            checkpoint: None,
            term_record: None,
            resumed: false,
            buf_pool: Vec::new(),
            backup_cache: vec![None; crate::input::BACKUP_CACHE],
            pstack_pool: Vec::new(),
            macro_counts: std::env::var_os("INSTANTEX_PROFILE").map(|_| Default::default()),
            format_ident: b" (INITEX)".to_vec(),
            deletions_allowed: true,
            stop_requested: false,
            expand_depth: 0,
            muted: None,
            fatal: None,
            finder,
            shipped: Vec::new(),
            total_pages: 0,
            max_push: 0,
            jobname_set: false,
            output_files: Vec::new(),
            par_cs: 0,
            write_cs: 0,
            shown_mode: 0,
            mag_set: 0,
            cancel_boundary: false,
            set_box_allowed: true,
            read_files: vec![None; 17],
            font_id_cs: Default::default(),
            depth_threshold: 0,
            breadth_max: 0,
            show_prefix: String::new(),
            math_warned: false,
            total_stretch: [0; 4],
            total_shrink: [0; 4],
            align_stack: Vec::new(),
            align: None,
            help: Vec::new(),
            use_err_help: false,
            page_disc: Vec::new(),
            split_disc: Vec::new(),
            reswitch: false,
            frozen_primitive: 0,
            prim_copies: HashMap::new(),
            etex: false,
            tcx_printable: false,
            is_in_csname: false,
            start_time: std::time::Instant::now(),
            randoms: crate::random::Randoms::new(0),
            pdf: crate::pdfext::PdfState::default(),
            random_seed: (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_micros()).unwrap_or(0) as i32 * 1000) & 0x7FFF_FFFF,
            scan_buf: Vec::new(),
            long_help_seen: false,
            tally: 0,
            trick_buf: [0; ERROR_LINE],
            trick_count: 0,
            first_count: 0,
            sources: vec![std::path::PathBuf::new()],
            synctex: None,
            fonts_shipped: Default::default(),
            encodings_shipped: Default::default(),
            file_cache: HashMap::new(),
            overwritten: HashMap::new(),
            pausing: None,
            paused: false,
            paused_pages: 0,
            paused_at: std::time::Instant::now(),
            pause_ticks: 0,
        };
        e.cs_names = Vec::with_capacity(4096);
        e.cs_names.push(Vec::new()); // id 0: not a control sequence
        for c in 0..256u32 {
            e.cs_names.push(vec![c as u8]);
        }
        for c in 0..256u32 {
            e.cs_names.push(vec![c as u8]);
        }
        let frozen: [&[u8]; 13] = [
            b"",
            b"inaccessible",
            b"cr",
            b"endgroup",
            b"right",
            b"fi",
            b"endtemplate",
            b"endtemplate",
            b"relax",
            b"endwrite",
            b"notexpanded:",
            b"nullfont",
            b"undefined",
        ];
        for f in frozen {
            e.cs_names.push(f.to_vec());
        }
        assert_eq!(e.cs_names.len() as u32, HASH_BASE);
        e.eq.meaning = vec![Meaning::Undefined; HASH_BASE as usize];
        // pdfTeX's eqtb[0] is zeroed memory, so control sequence 0 means \relax. It shows up
        // when \pdfprimitive expands a primitive that calls insert_relax (§379).
        e.eq.meaning[0] = Meaning::Cmd(RELAX, 0);
        e.eq.meaning_level = vec![0; HASH_BASE as usize];
        e.fonts[0].id_cs = FROZEN_NULL_FONT;
        crate::primitives::init_primitives(&mut e);
        e.no_new_control_sequence = true;
        e.fix_date_and_time();
        e
    }

    pub fn read_source(&mut self, path: &std::path::Path) -> std::io::Result<Rc<[u8]>> {
        if let Some(d) = self.file_cache.get(path) {
            return Ok(d.clone());
        }
        let d: Rc<[u8]> = std::fs::read(path)?.into();
        self.file_cache.insert(path.to_path_buf(), d.clone());
        Ok(d)
    }

    pub fn register_source(&mut self, path: &std::path::Path) -> u32 {
        self.sources.push(path.to_path_buf());
        (self.sources.len() - 1) as u32
    }

    /// TeX's `final_cleanup` (§1335), minus the format dumping.
    pub fn final_cleanup(&mut self) {
        if let Some(s) = self.muted.take() {
            self.selector = s;
        }
        while !self.input.is_empty() {
            if matches!(self.input.last(), Some(InputLevel::File(_))) {
                self.input.pop();
            } else {
                self.end_token_list();
                if matches!(self.input.last(), Some(InputLevel::File(_))) {
                    self.input.pop();
                }
            }
        }
        // After a fatal error TeX jumps to `close_files_and_terminate`,
        // without closing the files' parentheses or reporting open groups
        // and conditionals.
        let fatal = self.fatal.is_some();
        while self.open_parens > 0 && !fatal {
            self.print(" )");
            self.open_parens -= 1;
        }
        if self.cur_level > 1 && !fatal {
            self.print_nl("(");
            self.print_esc("end occurred ");
            self.print("inside a group at level ");
            self.print_int((self.cur_level - 1) as i64);
            self.print_char(b')');
            if self.etex {
                self.show_save_groups();
            }
        }
        while let Some(c) = self.cond_stack.pop().filter(|_| !fatal) {
            self.print_nl("(");
            self.print_esc("end occurred ");
            self.print("when ");
            self.print_cmd_chr(crate::cmd::IF_TEST, self.cur_if);
            if self.if_line != 0 {
                self.print(" on line ");
                self.print_int(self.if_line as i64);
            }
            self.print(" was incomplete)");
            self.if_line = c.if_line;
            self.cur_if = c.cur_if;
        }
        for j in 0..16 {
            self.close_write(j);
        }
    }

    pub(crate) fn fix_date_and_time(&mut self) {
        let secs = tex_clock_secs();
        let days = secs.div_euclid(86400);
        let tod = secs.rem_euclid(86400);
        // civil from days (Howard Hinnant's algorithm)
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        self.eq.int[eqtb::int::TIME] = (tod / 60) as i32;
        self.eq.int[eqtb::int::DAY] = d as i32;
        self.eq.int[eqtb::int::MONTH] = m as i32;
        self.eq.int[eqtb::int::YEAR] = y as i32;
    }

    // ------------------------------------------------------------------
    // Hash table

    pub fn id_lookup(&mut self, name: &[u8]) -> u32 {
        if name.is_empty() {
            return NULL_CS;
        }
        if name.len() == 1 {
            return SINGLE_BASE + name[0] as u32;
        }
        if let Some(&p) = self.cs_map.get(name) {
            return p;
        }
        if self.no_new_control_sequence {
            return UNDEFINED_CONTROL_SEQUENCE;
        }
        self.intern(name)
    }

    pub fn intern(&mut self, name: &[u8]) -> u32 {
        if name.is_empty() {
            return NULL_CS;
        }
        if name.len() == 1 {
            return SINGLE_BASE + name[0] as u32;
        }
        if let Some(&p) = self.cs_map.get(name) {
            return p;
        }
        let p = self.cs_names.len() as u32;
        self.cs_names.push(name.to_vec());
        self.cs_map.insert(name.to_vec(), p);
        self.eq.meaning.push(Meaning::Undefined);
        self.eq.meaning_level.push(0);
        p
    }

    pub fn primitive(&mut self, name: &'static str, cmd: u8, chr: u32) {
        let p = self.intern(name.as_bytes());
        self.eq.meaning[p as usize] = Meaning::Cmd(cmd, chr);
        self.eq.meaning_level[p as usize] = 1;
        self.prim_names.entry((cmd, chr)).or_insert(name);
        self.prim_by_name.insert(name.as_bytes(), (cmd, chr));
    }

    #[inline]
    pub fn meaning(&self, cs: u32) -> &Meaning {
        &self.eq.meaning[cs as usize]
    }

    /// The macro that `cur_cmd` (a call command) refers to.
    pub fn cur_mac_ref(&self) -> Option<&Rc<Macro>> {
        match self.eq.meaning.get(self.cur_mac_cs as usize) {
            Some(Meaning::Macro(m)) => Some(m),
            _ => None,
        }
    }

    pub fn cur_mac(&self) -> Option<Rc<Macro>> {
        self.cur_mac_ref().cloned()
    }

    /// Sets `cur_cmd`/`cur_chr`/`cur_mac_cs` from the meaning of `cs`.
    #[inline]
    pub fn set_cmd_from_cs(&mut self, cs: u32) {
        match &self.eq.meaning[cs as usize] {
            Meaning::Undefined => {
                self.cur_cmd = UNDEFINED_CS;
                self.cur_chr = 0;
            }
            Meaning::Cmd(c, ch) => {
                self.cur_cmd = *c;
                self.cur_chr = *ch;
            }
            Meaning::Macro(m) => {
                self.cur_cmd = CALL + (m.long as u8) + 2 * (m.outer as u8);
                self.cur_chr = 0;
                self.cur_mac_cs = cs;
            }
        }
    }

    // ------------------------------------------------------------------
    // Grouping (§268–§284)

    pub fn eq_define(&mut self, slot: Slot, v: Value, global: bool) {
        if global {
            self.assign_trace(slot, "globally changing");
            self.eq.swap(slot, v);
            self.eq.set_level(slot, 1);
            self.assign_trace(slot, "into");
            return;
        }
        if self.etex && self.is_reassignment(slot, &v) {
            self.assign_trace(slot, "reassigning");
            return;
        }
        self.assign_trace(slot, "changing");
        let l = self.eq.level(slot);
        if l == self.cur_level {
            self.eq.swap(slot, v);
        } else {
            let old = self.eq.swap(slot, v);
            if self.cur_level > 1 {
                self.save_stack.push(SaveEntry::Restore { slot, value: old, level: l });
            }
            self.eq.set_level(slot, self.cur_level);
        }
        self.assign_trace(slot, "into");
    }

    pub fn define_cs(&mut self, cs: u32, m: Meaning, global: bool) {
        self.eq_define(Slot::Cs(cs), Value::Meaning(m), global);
    }

    pub fn new_save_level(&mut self, c: u8) {
        if self.cur_level == capacity::GROUPING_LEVELS {
            self.overflow("grouping levels", capacity::GROUPING_LEVELS as usize);
        }
        if self.save_stack.len() > capacity::SAVE_SIZE - 7 {
            self.overflow("save size", capacity::SAVE_SIZE);
        }
        self.save_stack.push(SaveEntry::Boundary { group: self.cur_group, saved_level: self.cur_level, line: self.line() });
        let line = self.line();
        self.groups.push(GroupData { code: c, save_index: self.save_stack.len() - 1, line, saved: Vec::new() });
        self.cur_group = c;
        if self.eq.int[crate::eqtb::int::TRACING_GROUPS] > 0 {
            self.group_trace(false, c, self.cur_level as i32, line);
        }
        self.cur_level += 1;
    }

    pub fn save_for_after(&mut self, t: Token) {
        if self.cur_level > 1 {
            self.save_stack.push(SaveEntry::InsertToken(t));
        }
    }

    /// Pops the current group, restoring saved values (§281–§283).
    /// Returns the group's extra data.
    pub fn unsave(&mut self) -> GroupData {
        let g = self.groups.pop().expect("unsave without group");
        let code = self.cur_group;
        let mut tokens = Vec::new();
        let tracing = self.eq.int[crate::eqtb::int::TRACING_RESTORES] > 0;
        // e-TeX restores registers above 255 together, at the place of the
        // group's first such save, most recent first.
        let mut lowest_sparse = None;
        if self.etex && tracing {
            for (i, s) in self.save_stack.iter().enumerate().rev() {
                match s {
                    SaveEntry::Boundary { .. } => break,
                    SaveEntry::Restore { slot, .. } if Engine::is_sparse(*slot) => lowest_sparse = Some(i),
                    _ => {}
                }
            }
        }
        let mut sparse: Vec<(Slot, bool)> = Vec::new();
        loop {
            let idx = self.save_stack.len().wrapping_sub(1);
            match self.save_stack.pop() {
                None => break,
                Some(SaveEntry::Boundary { group, .. }) => {
                    self.cur_group = group;
                    break;
                }
                Some(SaveEntry::InsertToken(t)) => tokens.push(t),
                Some(SaveEntry::Restore { slot, value, level }) => {
                    let retained = self.eq.level(slot) == 1;
                    if !retained {
                        self.eq.swap(slot, value);
                        self.eq.set_level(slot, level);
                    }
                    if tracing {
                        if lowest_sparse.is_some() && Engine::is_sparse(slot) {
                            sparse.push((slot, retained));
                            if Some(idx) == lowest_sparse {
                                for (s, r) in std::mem::take(&mut sparse) {
                                    self.restore_trace(s, if r { "retaining" } else { "restoring" });
                                }
                            }
                        } else {
                            self.restore_trace(slot, if retained { "retaining" } else { "restoring" });
                        }
                    }
                }
            }
        }
        self.cur_level -= 1;
        if self.eq.int[crate::eqtb::int::TRACING_GROUPS] > 0 {
            self.group_trace(true, code, self.cur_level as i32, g.line);
        }
        for t in tokens {
            self.back_token(t);
        }
        g
    }

    pub fn cur_group_line(&self) -> i32 {
        self.groups.last().map(|g| g.line).unwrap_or(0)
    }

    pub fn group_saved(&mut self) -> &mut Vec<i32> {
        &mut self.groups.last_mut().unwrap().saved
    }

    // ------------------------------------------------------------------
    // Semantic nest

    pub fn push_nest(&mut self) {
        if self.nest.len() + 1 >= capacity::NEST_SIZE {
            self.overflow("semantic nest size", capacity::NEST_SIZE);
        }
        let line = self.line();
        let new = ListState { mode: self.cur_list.mode, list: Vec::with_capacity(16), prev_depth: self.cur_list.prev_depth, space_factor: self.cur_list.space_factor, clang: self.cur_list.clang, prev_graf: 0, mode_line: line, incompleat: None, delim_ptr: None };
        let old = std::mem::replace(&mut self.cur_list, new);
        self.nest.push(old);
    }

    /// Pops the nest, returning the list that was being built.
    pub fn pop_nest(&mut self) -> Vec<Node> {
        let outer = self.nest.pop().expect("pop_nest at bottom");
        let inner = std::mem::replace(&mut self.cur_list, outer);
        inner.list
    }

    #[inline]
    pub fn mode(&self) -> i32 {
        self.cur_list.mode
    }
    #[inline]
    pub fn tail_append(&mut self, mut n: Node) {
        if self.synctex.is_some() {
            if let Node::Glue { src, .. } | Node::Kern { src, .. } | Node::Math { src, .. } = &mut n {
                *src = self.synctex_src();
            } else if let Node::HList(b) | Node::VList(b) = &mut n {
                if b.src == 0 {
                    b.src = self.synctex_src();
                }
            }
        }
        self.cur_list.list.push(n);
    }

    /// Where the input is now, for SyncTeX: the innermost file and its line.
    pub fn synctex_src(&self) -> u32 {
        for l in self.input.iter().rev() {
            if let InputLevel::File(f) = l {
                if f.terminal {
                    return 0;
                }
                return crate::synctex::pack(f.source, f.line);
            }
        }
        0
    }

    // ------------------------------------------------------------------
    // Printing (§54–§71)

    fn emit_char(&mut self, c: u8) {
        match self.selector {
            TERM_AND_LOG => {
                self.term.push(c);
                self.log.push(c);
                self.term_offset += 1;
                self.file_offset += 1;
                if self.term_offset == self.max_print_line {
                    self.term_ln();
                }
                if self.file_offset == self.max_print_line {
                    self.log.push(b'\n');
                    self.file_offset = 0;
                }
            }
            LOG_ONLY => {
                self.log.push(c);
                self.file_offset += 1;
                if self.file_offset == self.max_print_line {
                    self.log.push(b'\n');
                    self.file_offset = 0;
                }
            }
            TERM_ONLY => {
                self.term.push(c);
                self.term_offset += 1;
                if self.term_offset == self.max_print_line {
                    self.term_ln();
                }
            }
            NO_PRINT => {}
            PSEUDO => {
                if self.tally < self.trick_count {
                    self.trick_buf[self.tally % ERROR_LINE] = c;
                }
            }
            NEW_STRING => self.cur_string.push(c),
            s => {
                if (s as usize) < 16 {
                    self.write_files[s as usize].push(c);
                }
            }
        }
        self.tally += 1;
    }

    fn term_ln(&mut self) {
        self.term.push(b'\n');
        self.term_offset = 0;
        if self.echo_terminal {
            use std::io::Write;
            let _ = std::io::stdout().write_all(&self.term);
            let _ = std::io::stdout().flush();
        }
        if let Some(r) = self.term_record.as_mut() {
            r.extend_from_slice(&self.term);
        }
        self.term.clear();
    }

    pub fn flush_terminal(&mut self) {
        if self.echo_terminal && !self.term.is_empty() {
            use std::io::Write;
            let _ = std::io::stdout().write_all(&self.term);
            let _ = std::io::stdout().flush();
        }
        if let Some(r) = self.term_record.as_mut() {
            r.extend_from_slice(&self.term);
        }
        self.term.clear();
    }

    pub fn print_ln(&mut self) {
        match self.selector {
            TERM_AND_LOG => {
                self.term_ln();
                self.log.push(b'\n');
                self.file_offset = 0;
            }
            LOG_ONLY => {
                self.log.push(b'\n');
                self.file_offset = 0;
            }
            TERM_ONLY => self.term_ln(),
            NO_PRINT | PSEUDO | NEW_STRING => {}
            s => {
                if (s as usize) < 16 {
                    self.write_files[s as usize].push(b'\n');
                }
            }
        }
    }

    /// TeX's `print_char`.
    pub fn print_char(&mut self, c: u8) {
        if c as i32 == self.eq.int[eqtb::int::NEW_LINE_CHAR] && self.selector < PSEUDO {
            self.print_ln();
            return;
        }
        self.emit_char(c);
    }

    /// TeX's `print(c)` for a single character code: uses ^^ notation for unprintables.
    pub fn print_ch(&mut self, c: u32) {
        if c >= 256 {
            for b in char::from_u32(c).unwrap_or('?').to_string().bytes() {
                self.print_char(b);
            }
            return;
        }
        let c = c as u8;
        if self.selector > PSEUDO {
            self.print_char(c);
            return;
        }
        if c as i32 == self.eq.int[eqtb::int::NEW_LINE_CHAR] && self.selector < PSEUDO {
            self.print_ln();
            return;
        }
        let nl = self.eq.int[eqtb::int::NEW_LINE_CHAR];
        self.eq.int[eqtb::int::NEW_LINE_CHAR] = -1;
        if (32..127).contains(&c) || (self.tcx_printable && (c >= 128 || (9..=11).contains(&c))) {
            self.print_char(c);
        } else {
            self.print_char(b'^');
            self.print_char(b'^');
            if c < 64 {
                self.print_char(c + 64);
            } else if c < 128 {
                self.print_char(c - 64);
            } else {
                let hex = |d: u8| if d < 10 { b'0' + d } else { b'a' + d - 10 };
                self.print_char(hex(c / 16));
                self.print_char(hex(c % 16));
            }
        }
        self.eq.int[eqtb::int::NEW_LINE_CHAR] = nl;
    }

    pub fn print(&mut self, s: &str) {
        for &b in s.as_bytes() {
            self.print_char(b);
        }
    }

    pub fn print_bytes(&mut self, s: &[u8]) {
        for &b in s {
            self.print_char(b);
        }
    }

    /// TeX's `slow_print`: each character through `print`.
    pub fn slow_print(&mut self, s: &[u8]) {
        for &b in s {
            self.print_ch(b as u32);
        }
    }

    pub fn print_nl(&mut self, s: &str) {
        let off = match self.selector {
            TERM_AND_LOG => self.term_offset > 0 || self.file_offset > 0,
            LOG_ONLY => self.file_offset > 0,
            TERM_ONLY => self.term_offset > 0,
            _ => false,
        };
        if off {
            self.print_ln();
        }
        self.print(s);
    }

    pub fn print_esc_bytes(&mut self, s: &[u8]) {
        let c = self.eq.int[eqtb::int::ESCAPE_CHAR];
        if (0..256).contains(&c) {
            self.print_ch(c as u32);
        }
        self.slow_print(s);
    }

    pub fn print_esc(&mut self, s: &str) {
        self.print_esc_bytes(s.as_bytes());
    }

    pub fn print_int(&mut self, n: i64) {
        self.print(&n.to_string());
    }

    pub fn print_scaled(&mut self, s: Scaled) {
        let mut o = String::new();
        print_scaled(&mut o, s);
        self.print(&o);
    }

    /// `print_cs` (§262): a control sequence followed by a space where appropriate.
    pub fn print_cs(&mut self, p: u32) {
        if p < SINGLE_BASE {
            self.print_ch(p - ACTIVE_BASE);
        } else if p < NULL_CS {
            let c = p - SINGLE_BASE;
            self.print_esc_bytes(&[]);
            self.print_ch(c);
            if self.eq.cat(c) == LETTER {
                self.print_char(b' ');
            }
        } else if p == NULL_CS {
            self.print_esc("csname");
            self.print_esc("endcsname");
            self.print_char(b' ');
        } else if p >= self.cs_names.len() as u32 {
            self.print_esc("IMPOSSIBLE.");
        } else {
            let name = self.cs_names[p as usize].clone();
            self.print_esc_bytes(&name);
            self.print_char(b' ');
        }
    }

    /// `sprint_cs` (§263): no trailing space.
    pub fn sprint_cs(&mut self, p: u32) {
        if p < SINGLE_BASE {
            self.print_ch(p - ACTIVE_BASE);
        } else if p < NULL_CS {
            self.print_esc_bytes(&[]);
            self.print_ch(p - SINGLE_BASE);
        } else if p == NULL_CS {
            self.print_esc("csname");
            self.print_esc("endcsname");
        } else {
            let name = self.cs_names[p as usize].clone();
            self.print_esc_bytes(&name);
        }
    }

    pub fn print_size(&mut self, s: usize) {
        match s {
            0 => self.print_esc("textfont"),
            16 => self.print_esc("scriptfont"),
            _ => self.print_esc("scriptscriptfont"),
        }
    }

    pub fn print_glue(&mut self, d: Scaled, order: u8, s: &str) {
        self.print_scaled(d);
        if order > 3 {
            self.print("foul");
        } else if order > 0 {
            self.print("fil");
            for _ in 1..order {
                self.print_char(b'l');
            }
        } else if !s.is_empty() {
            self.print(s);
        }
    }

    pub fn print_spec(&mut self, g: &Glue, s: &str) {
        self.print_scaled(g.width);
        if !s.is_empty() {
            self.print(s);
        }
        if g.stretch != 0 {
            self.print(" plus ");
            self.print_glue(g.stretch, g.stretch_order, s);
        }
        if g.shrink != 0 {
            self.print(" minus ");
            self.print_glue(g.shrink, g.shrink_order, s);
        }
    }

    pub fn print_mode(&mut self, m: i32) {
        let s = if m > 0 {
            match m / (MAX_COMMAND as i32 + 1) {
                0 => "vertical",
                1 => "horizontal",
                _ => "display math",
            }
        } else if m == 0 {
            "no"
        } else {
            match (-m) / (MAX_COMMAND as i32 + 1) {
                0 => "internal vertical",
                1 => "restricted horizontal",
                _ => "math",
            }
        };
        self.print(s);
        self.print(" mode");
    }

    pub fn begin_diagnostic(&mut self) -> u8 {
        let old = self.selector;
        if self.eq.int[eqtb::int::TRACING_ONLINE] <= 0 && self.selector == TERM_AND_LOG {
            self.selector = LOG_ONLY;
        }
        old
    }

    pub fn end_diagnostic(&mut self, blank_line: bool, old: u8) {
        self.print_nl("");
        if blank_line {
            self.print_ln();
        }
        self.selector = old;
    }

    // ------------------------------------------------------------------
    // Errors

    /// TeX's `print_err`, with TeX Live's `print_file_line` under `file_line_error`:
    /// the innermost input file and its line, or `! ` when no file is being read.
    pub fn print_err(&mut self, s: &str) {
        if self.stop_requested && self.fatal.is_some() && self.muted.is_none() {
            self.muted = Some(self.selector);
            self.selector = NO_PRINT;
        }
        let at = if self.file_line_error {
            self.input.iter().rev().find_map(|l| match l {
                InputLevel::File(f) if !f.terminal && f.read.is_none() && f.pseudo.is_none() => Some((f.name.clone(), f.line)),
                _ => None,
            })
        } else {
            None
        };
        match at {
            Some((name, line)) => {
                self.print_nl("");
                self.print(&name);
                self.print(":");
                self.print_int(line as i64);
                self.print(": ");
            }
            None => self.print_nl("! "),
        }
        self.print(s);
    }

    /// Sets the help lines for the next `error()`.
    pub fn help(&mut self, lines: &[&str]) {
        self.help = lines.iter().map(|s| s.to_string()).collect();
    }

    /// TeX's `error` (§82) in nonstop mode: context, count, help on the transcript.
    pub fn error(&mut self) {
        self.history_errors += 1;
        self.print_char(b'.');
        self.show_context();
        self.error_count += 1;
        if self.error_count == 100 {
            self.print_nl("(That makes 100 errors; please try again.)");
            self.help.clear();
            self.fatal = Some("too many errors".into());
            self.stop_requested = true;
            return;
        }
        let old = self.selector;
        if self.selector == TERM_AND_LOG {
            self.selector = LOG_ONLY;
        } else if self.selector == TERM_ONLY {
            self.selector = NO_PRINT;
        }
        if self.use_err_help {
            self.print_ln();
            if let Some(t) = self.eq.toks[crate::eqtb::toks::ERR_HELP].clone() {
                self.token_show(&t);
            }
            self.help.clear();
        } else {
            for h in std::mem::take(&mut self.help) {
                self.print_nl(&h);
            }
        }
        self.print_ln();
        self.selector = old;
        self.print_ln();
    }

    /// TeX's `fatal_error` (§93) followed by `succumb`.
    pub fn fatal_error(&mut self, s: &str) {
        if self.stop_requested {
            return;
        }
        self.print_err("Emergency stop");
        self.help = vec![s.to_string()];
        self.error();
        self.fatal = Some(s.to_string());
        self.stop_requested = true;
    }

    /// TeX's `overflow` (§94): the document needs more than one of TeX's
    /// capacities (see `capacity`); the run stops.
    #[cold]
    #[inline(never)]
    pub fn overflow(&mut self, s: &str, n: usize) {
        if self.stop_requested {
            return;
        }
        self.print_err("TeX capacity exceeded, sorry [");
        self.print(s);
        self.print_char(b'=');
        self.print_int(n as i64);
        self.print_char(b']');
        self.help(&["If you really absolutely need more capacity,", "you can ask a wizard to enlarge me."]);
        self.error();
        self.fatal = Some(format!("TeX capacity exceeded ({s})"));
        self.stop_requested = true;
    }

    /// Stops a run whose memory keeps growing, as TeX's fixed main memory does.
    #[inline]
    pub fn check_heap(&mut self) {
        if HEAP.with(|h| h.get()) > capacity::MAX_HEAP as isize {
            self.overflow("main memory size", capacity::MAIN_MEMORY);
        }
    }

    /// TeX's `confusion` (§95): an internal consistency check failed.
    pub fn confusion(&mut self, s: &str) {
        if self.stop_requested {
            return;
        }
        if self.history_errors == 0 {
            self.print_err("This can't happen (");
            self.print(s);
            self.print_char(b')');
            self.help(&["I'm broken. Please show this to someone who can fix can fix"]);
        } else {
            self.print_err("I can't go on meeting you like this");
            self.help(&["One of your faux pas seems to have wounded me deeply...", "in fact, I'm barely conscious. Please fix it and try again."]);
        }
        self.error();
        self.fatal = Some(format!("This can't happen ({s})"));
        self.stop_requested = true;
    }

    pub fn line(&self) -> i32 {
        for (i, l) in self.input.iter().enumerate().rev() {
            if let InputLevel::File(f) = l {
                if f.terminal && i > 0 {
                    continue;
                }
                return f.line;
            }
        }
        0
    }

    pub fn cur_file_name(&self) -> String {
        for l in self.input.iter().rev() {
            if let InputLevel::File(f) = l {
                return f.name.clone();
            }
        }
        String::new()
    }

    fn set_trick_count(&mut self) {
        self.first_count = self.tally;
        self.trick_count = (self.tally + 1 + ERROR_LINE - HALF_ERROR_LINE).max(ERROR_LINE);
    }

    /// TeX's `show_context` (§311): prints where the scanner is, two lines per level.
    pub fn show_context(&mut self) {
        use crate::input::*;
        let top = self.input.len();
        if top == 0 {
            return;
        }
        let mut nn: i32 = -1;
        let ecl = self.eq.int[eqtb::int::ERROR_CONTEXT_LINES];
        let mut base = top - 1;
        loop {
            let level = self.input[base].clone();
            let (is_file, bottom_line) = match &level {
                InputLevel::File(f) => (true, (!f.terminal && f.pseudo.is_none()) || base == 0),
                _ => (false, false),
            };
            if base == top - 1 || bottom_line || nn < ecl {
                // §312
                let show = match &level {
                    InputLevel::Toks { list, pos, kind, .. } => base == top - 1 || *kind != BACKED_UP || *pos < list.len(),
                    _ => true,
                };
                if show {
                    self.tally = 0;
                    let old = self.selector;
                    let l;
                    match &level {
                        InputLevel::File(f) => {
                            if let Some(m) = f.read {
                                self.print_nl("<read ");
                                if m == 17 {
                                    self.print_char(b'*');
                                } else {
                                    self.print_int(m as i64);
                                }
                                self.print_char(b'>');
                            } else if f.terminal {
                                if base == 0 {
                                    self.print_nl("<*>");
                                } else {
                                    self.print_nl("<insert> ");
                                }
                            } else {
                                self.print_nl("l.");
                                self.print_int(f.line as i64);
                            }
                            self.print_char(b' ');
                            // §318 pseudoprint the line
                            l = self.tally;
                            self.tally = 0;
                            self.selector = PSEUDO;
                            self.trick_count = 1_000_000;
                            let elc = self.eq.int[eqtb::int::END_LINE_CHAR];
                            let n = f.buf.len();
                            let j = if n > 0 && f.buf[n - 1] as i32 == elc { n - 1 } else { n };
                            for i in 0..j {
                                if i == f.loc {
                                    self.set_trick_count();
                                }
                                self.print_ch(f.buf[i] as u32);
                            }
                        }
                        InputLevel::Toks { list, pos, kind, cs, .. } => {
                            match *kind {
                                PARAMETER => self.print_nl("<argument> "),
                                U_TEMPLATE | V_TEMPLATE => self.print_nl("<template> "),
                                BACKED_UP => {
                                    if *pos >= list.len() {
                                        self.print_nl("<recently read> ")
                                    } else {
                                        self.print_nl("<to be read again> ")
                                    }
                                }
                                INSERTED => self.print_nl("<inserted text> "),
                                MACRO => {
                                    self.print_ln();
                                    self.print_cs(*cs);
                                }
                                OUTPUT_TEXT => self.print_nl("<output> "),
                                EVERY_PAR_TEXT => self.print_nl("<everypar> "),
                                EVERY_MATH_TEXT => self.print_nl("<everymath> "),
                                EVERY_DISPLAY_TEXT => self.print_nl("<everydisplay> "),
                                EVERY_HBOX_TEXT => self.print_nl("<everyhbox> "),
                                EVERY_VBOX_TEXT => self.print_nl("<everyvbox> "),
                                EVERY_JOB_TEXT => self.print_nl("<everyjob> "),
                                EVERY_CR_TEXT => self.print_nl("<everycr> "),
                                MARK_TEXT => self.print_nl("<mark> "),
                                WRITE_TEXT => self.print_nl("<write> "),
                                crate::input::EVERY_EOF_TEXT => self.print_nl("<everyeof> "),
                                _ => self.print_nl("?"),
                            }
                            l = self.tally;
                            self.tally = 0;
                            self.selector = PSEUDO;
                            self.trick_count = 1_000_000;
                            let list = list.clone();
                            self.show_token_list_magic(&list, Some(*pos), 100_000);
                        }
                    }
                    self.selector = old;
                    // §317
                    if self.trick_count == 1_000_000 {
                        self.set_trick_count();
                    }
                    let m = if self.tally < self.trick_count { self.tally - self.first_count } else { self.trick_count - self.first_count };
                    let (p, n) = if l + self.first_count <= HALF_ERROR_LINE {
                        (0, l + self.first_count)
                    } else {
                        self.print("...");
                        (l + self.first_count - HALF_ERROR_LINE + 3, HALF_ERROR_LINE)
                    };
                    for q in p..self.first_count {
                        let c = self.trick_buf[q % ERROR_LINE];
                        self.print_char(c);
                    }
                    self.print_ln();
                    for _ in 0..n {
                        self.print_char(b' ');
                    }
                    let p = if m + n <= ERROR_LINE { self.first_count + m } else { self.first_count + (ERROR_LINE - n - 3) };
                    for q in self.first_count..p {
                        let c = self.trick_buf[q % ERROR_LINE];
                        self.print_char(c);
                    }
                    if m + n > ERROR_LINE {
                        self.print("...");
                    }
                    nn += 1;
                }
            } else if nn == ecl {
                self.print_nl("...");
                nn += 1;
            }
            let _ = is_file;
            if bottom_line || base == 0 {
                break;
            }
            base -= 1;
        }
    }

    pub fn font_id_text(&self, f: usize) -> Vec<u8> {
        self.cs_names[self.fonts[f].id_cs as usize].clone()
    }

    pub fn print_font_id(&mut self, f: usize) {
        let t = self.font_id_text(f);
        self.print_esc_bytes(&t);
    }

    /// pdfTeX's `print_font_identifier`: the font's name, then its file name
    /// when \pdftracingfonts > 0, or else how much it is expanded.
    pub fn print_font_identifier(&mut self, f: usize) {
        let b = self.fonts[f].ex.blink;
        self.print_font_id(if b != 0 { b } else { f });
        if self.eq.int[crate::eqtb::int::PDF_TRACING_FONTS] > 0 {
            self.print(" (");
            let name = self.fonts[f].name.clone();
            self.print_bytes(&name);
            if self.fonts[f].size != self.fonts[f].dsize {
                self.print_char(b'@');
                self.print_scaled(self.fonts[f].size);
                self.print("pt");
            }
            self.print(")");
        } else {
            let e = self.fonts[f].ex.ratio;
            if e != 0 {
                self.print(" (");
                if e > 0 {
                    self.print_char(b'+');
                }
                self.print_int(e as i64);
                self.print(")");
            }
        }
    }
}

/// The time behind `\time`, `\day`, `\month` and `\year`, in seconds since
/// 1970: `$SOURCE_DATE_EPOCH` when `$FORCE_SOURCE_DATE` is 1, as in web2c
/// (which otherwise uses the clock; `$SOURCE_DATE_EPOCH` alone only fixes
/// the PDF's dates), else now.
pub fn tex_clock_secs() -> i64 {
    let forced = std::env::var("FORCE_SOURCE_DATE").is_ok_and(|v| v == "1");
    forced
        .then(|| std::env::var("SOURCE_DATE_EPOCH").ok()?.trim().parse::<i64>().ok())
        .flatten()
        .unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0))
}
