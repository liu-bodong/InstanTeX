//! The table of equivalents, with TeX's grouping semantics (tex.web §220–§283).

use crate::arith::Scaled;
use crate::node::{Glue, Node};
use crate::token::{Meaning, TokList, Token};
use std::rc::Rc;

/// Registers 0..255 exist in compatibility mode; extended mode has 32768 of each kind.
pub const NUM_REGS: usize = 32768;

pub mod int {
    pub const PRETOLERANCE: usize = 0;
    pub const TOLERANCE: usize = 1;
    pub const LINE_PENALTY: usize = 2;
    pub const HYPHEN_PENALTY: usize = 3;
    pub const EX_HYPHEN_PENALTY: usize = 4;
    pub const CLUB_PENALTY: usize = 5;
    pub const WIDOW_PENALTY: usize = 6;
    pub const DISPLAY_WIDOW_PENALTY: usize = 7;
    pub const BROKEN_PENALTY: usize = 8;
    pub const BIN_OP_PENALTY: usize = 9;
    pub const REL_PENALTY: usize = 10;
    pub const PRE_DISPLAY_PENALTY: usize = 11;
    pub const POST_DISPLAY_PENALTY: usize = 12;
    pub const INTER_LINE_PENALTY: usize = 13;
    pub const DOUBLE_HYPHEN_DEMERITS: usize = 14;
    pub const FINAL_HYPHEN_DEMERITS: usize = 15;
    pub const ADJ_DEMERITS: usize = 16;
    pub const MAG: usize = 17;
    pub const DELIMITER_FACTOR: usize = 18;
    pub const LOOSENESS: usize = 19;
    pub const TIME: usize = 20;
    pub const DAY: usize = 21;
    pub const MONTH: usize = 22;
    pub const YEAR: usize = 23;
    pub const SHOW_BOX_BREADTH: usize = 24;
    pub const SHOW_BOX_DEPTH: usize = 25;
    pub const HBADNESS: usize = 26;
    pub const VBADNESS: usize = 27;
    pub const PAUSING: usize = 28;
    pub const TRACING_ONLINE: usize = 29;
    pub const TRACING_MACROS: usize = 30;
    pub const TRACING_STATS: usize = 31;
    pub const TRACING_PARAGRAPHS: usize = 32;
    pub const TRACING_PAGES: usize = 33;
    pub const TRACING_OUTPUT: usize = 34;
    pub const TRACING_LOST_CHARS: usize = 35;
    pub const TRACING_COMMANDS: usize = 36;
    pub const TRACING_RESTORES: usize = 37;
    pub const UC_HYPH: usize = 38;
    pub const OUTPUT_PENALTY: usize = 39;
    pub const MAX_DEAD_CYCLES: usize = 40;
    pub const HANG_AFTER: usize = 41;
    pub const FLOATING_PENALTY: usize = 42;
    pub const GLOBAL_DEFS: usize = 43;
    pub const CUR_FAM: usize = 44;
    pub const ESCAPE_CHAR: usize = 45;
    pub const DEFAULT_HYPHEN_CHAR: usize = 46;
    pub const DEFAULT_SKEW_CHAR: usize = 47;
    pub const END_LINE_CHAR: usize = 48;
    pub const NEW_LINE_CHAR: usize = 49;
    pub const LANGUAGE: usize = 50;
    pub const LEFT_HYPHEN_MIN: usize = 51;
    pub const RIGHT_HYPHEN_MIN: usize = 52;
    pub const HOLDING_INSERTS: usize = 53;
    pub const ERROR_CONTEXT_LINES: usize = 54;
    /// The parameters of Knuth's TeX; the rest exist only in extended mode.
    pub const TEX_COUNT: usize = 55;
    pub const PDF_OUTPUT: usize = 55;
    pub const PDF_COMPRESS_LEVEL: usize = 56;
    pub const PDF_DECIMAL_DIGITS: usize = 57;
    pub const PDF_IMAGE_RESOLUTION: usize = 59;
    pub const PDF_PK_RESOLUTION: usize = 60;
    pub const PDF_MAJOR_VERSION: usize = 64;
    pub const PDF_MINOR_VERSION: usize = 65;
    pub const PDF_PAGEBOX: usize = 67;
    pub const PDF_INCLUSION_ERRORLEVEL: usize = 68;
    pub const PDF_ADJUST_SPACING: usize = 73;
    pub const PDF_PROTRUDE_CHARS: usize = 74;
    pub const PDF_TRACING_FONTS: usize = 75;
    pub const PDF_OBJCOMPRESSLEVEL: usize = 76;
    pub const PDF_GEN_TOUNICODE: usize = 80;
    pub const PDF_DRAFTMODE: usize = 81;
    pub const PDF_SUPPRESS_WARNING_DUP_DEST: usize = 83;
    pub const PDF_SUPPRESS_WARNING_PAGE_GROUP: usize = 85;
    pub const TRACING_ASSIGNS: usize = 92;
    pub const TRACING_GROUPS: usize = 93;
    pub const TRACING_IFS: usize = 94;
    pub const TRACING_SCAN_TOKENS: usize = 95;
    pub const TRACING_NESTING: usize = 96;
    pub const PRE_DISPLAY_DIRECTION: usize = 97;
    pub const LAST_LINE_FIT: usize = 98;
    pub const SAVING_VDISCARDS: usize = 99;
    pub const SAVING_HYPH_CODES: usize = 100;
    pub const IGNORE_PRIMITIVE_ERROR: usize = 101;
    pub const TEXXET_STATE: usize = 102;
    /// web2c's `\synctex`, a primitive in every mode (as in TeX Live's tex and pdftex).
    pub const SYNCTEX: usize = 103;
    pub const COUNT: usize = 104;
    pub const NAMES: [&str; COUNT] = [
        "pretolerance", "tolerance", "linepenalty", "hyphenpenalty", "exhyphenpenalty",
        "clubpenalty", "widowpenalty", "displaywidowpenalty", "brokenpenalty", "binoppenalty",
        "relpenalty", "predisplaypenalty", "postdisplaypenalty", "interlinepenalty",
        "doublehyphendemerits", "finalhyphendemerits", "adjdemerits", "mag", "delimiterfactor",
        "looseness", "time", "day", "month", "year", "showboxbreadth", "showboxdepth", "hbadness",
        "vbadness", "pausing", "tracingonline", "tracingmacros", "tracingstats", "tracingparagraphs",
        "tracingpages", "tracingoutput", "tracinglostchars", "tracingcommands", "tracingrestores",
        "uchyph", "outputpenalty", "maxdeadcycles", "hangafter", "floatingpenalty", "globaldefs",
        "fam", "escapechar", "defaulthyphenchar", "defaultskewchar", "endlinechar", "newlinechar",
        "language", "lefthyphenmin", "righthyphenmin", "holdinginserts", "errorcontextlines",
        "pdfoutput",
        "pdfcompresslevel",
        "pdfdecimaldigits",
        "pdfmovechars",
        "pdfimageresolution",
        "pdfpkresolution",
        "pdfuniqueresname",
        "pdfoptionalwaysusepdfpagebox",
        "pdfoptionpdfinclusionerrorlevel",
        "pdfmajorversion",
        "pdfminorversion",
        "pdfforcepagebox",
        "pdfpagebox",
        "pdfinclusionerrorlevel",
        "pdfgamma",
        "pdfimagegamma",
        "pdfimagehicolor",
        "pdfimageapplygamma",
        "pdfadjustspacing",
        "pdfprotrudechars",
        "pdftracingfonts",
        "pdfobjcompresslevel",
        "pdfadjustinterwordglue",
        "pdfprependkern",
        "pdfappendkern",
        "pdfgentounicode",
        "pdfdraftmode",
        "pdfinclusioncopyfonts",
        "pdfsuppresswarningdupdest",
        "pdfsuppresswarningdupmap",
        "pdfsuppresswarningpagegroup",
        "pdfinfoomitdate",
        "pdfsuppressptexinfo",
        "pdfomitcharset",
        "pdfomitinfodict",
        "pdfomitprocset",
        "pdfptexuseunderscore",
        "tracingassigns",
        "tracinggroups",
        "tracingifs",
        "tracingscantokens",
        "tracingnesting",
        "predisplaydirection",
        "lastlinefit",
        "savingvdiscards",
        "savinghyphcodes",
        "ignoreprimitiveerror",
        "TeXXeTstate",
        "synctex",
    ];
}

pub mod dimen {
    pub const PAR_INDENT: usize = 0;
    pub const MATH_SURROUND: usize = 1;
    pub const LINE_SKIP_LIMIT: usize = 2;
    pub const HSIZE: usize = 3;
    pub const VSIZE: usize = 4;
    pub const MAX_DEPTH: usize = 5;
    pub const SPLIT_MAX_DEPTH: usize = 6;
    pub const BOX_MAX_DEPTH: usize = 7;
    pub const HFUZZ: usize = 8;
    pub const VFUZZ: usize = 9;
    pub const DELIMITER_SHORTFALL: usize = 10;
    pub const NULL_DELIMITER_SPACE: usize = 11;
    pub const SCRIPT_SPACE: usize = 12;
    pub const PRE_DISPLAY_SIZE: usize = 13;
    pub const DISPLAY_WIDTH: usize = 14;
    pub const DISPLAY_INDENT: usize = 15;
    pub const OVERFULL_RULE: usize = 16;
    pub const HANG_INDENT: usize = 17;
    pub const H_OFFSET: usize = 18;
    pub const V_OFFSET: usize = 19;
    pub const EMERGENCY_STRETCH: usize = 20;
    pub const TEX_COUNT: usize = 21;
    pub const PDF_H_ORIGIN: usize = 21;
    pub const PDF_V_ORIGIN: usize = 22;
    pub const PDF_PAGE_WIDTH: usize = 23;
    pub const PDF_PAGE_HEIGHT: usize = 24;
    pub const PDF_LINK_MARGIN: usize = 25;
    pub const PDF_DEST_MARGIN: usize = 26;
    pub const PDF_THREAD_MARGIN: usize = 27;
    pub const PDF_FIRST_LINE_HEIGHT: usize = 28;
    pub const PDF_LAST_LINE_DEPTH: usize = 29;
    pub const PDF_EACH_LINE_HEIGHT: usize = 30;
    pub const PDF_EACH_LINE_DEPTH: usize = 31;
    pub const PDF_IGNORED_DIMEN: usize = 32;
    pub const PDF_PX_DIMEN: usize = 33;
    pub const COUNT: usize = 34;
    pub const NAMES: [&str; COUNT] = [
        "parindent", "mathsurround", "lineskiplimit", "hsize", "vsize", "maxdepth",
        "splitmaxdepth", "boxmaxdepth", "hfuzz", "vfuzz", "delimitershortfall",
        "nulldelimiterspace", "scriptspace", "predisplaysize", "displaywidth", "displayindent",
        "overfullrule", "hangindent", "hoffset", "voffset", "emergencystretch", "pdfhorigin",
        "pdfvorigin", "pdfpagewidth", "pdfpageheight", "pdflinkmargin", "pdfdestmargin",
        "pdfthreadmargin", "pdffirstlineheight", "pdflastlinedepth", "pdfeachlineheight",
        "pdfeachlinedepth", "pdfignoreddimen", "pdfpxdimen",
    ];
}

pub mod glue {
    pub const LINE_SKIP: usize = 0;
    pub const BASELINE_SKIP: usize = 1;
    pub const PAR_SKIP: usize = 2;
    pub const ABOVE_DISPLAY_SKIP: usize = 3;
    pub const BELOW_DISPLAY_SKIP: usize = 4;
    pub const ABOVE_DISPLAY_SHORT_SKIP: usize = 5;
    pub const BELOW_DISPLAY_SHORT_SKIP: usize = 6;
    pub const LEFT_SKIP: usize = 7;
    pub const RIGHT_SKIP: usize = 8;
    pub const TOP_SKIP: usize = 9;
    pub const SPLIT_TOP_SKIP: usize = 10;
    pub const TAB_SKIP: usize = 11;
    pub const SPACE_SKIP: usize = 12;
    pub const XSPACE_SKIP: usize = 13;
    pub const PAR_FILL_SKIP: usize = 14;
    pub const THIN_MU_SKIP: usize = 15;
    pub const MED_MU_SKIP: usize = 16;
    pub const THICK_MU_SKIP: usize = 17;
    pub const COUNT: usize = 18;
    pub const NAMES: [&str; COUNT] = [
        "lineskip", "baselineskip", "parskip", "abovedisplayskip", "belowdisplayskip",
        "abovedisplayshortskip", "belowdisplayshortskip", "leftskip", "rightskip", "topskip",
        "splittopskip", "tabskip", "spaceskip", "xspaceskip", "parfillskip", "thinmuskip",
        "medmuskip", "thickmuskip",
    ];
}

pub mod toks {
    pub const OUTPUT_ROUTINE: usize = 0;
    pub const EVERY_PAR: usize = 1;
    pub const EVERY_MATH: usize = 2;
    pub const EVERY_DISPLAY: usize = 3;
    pub const EVERY_HBOX: usize = 4;
    pub const EVERY_VBOX: usize = 5;
    pub const EVERY_JOB: usize = 6;
    pub const EVERY_CR: usize = 7;
    pub const ERR_HELP: usize = 8;
    pub const TEX_COUNT: usize = 9;
    pub const PDF_PAGES_ATTR: usize = 9;
    pub const PDF_PAGE_ATTR: usize = 10;
    pub const PDF_PAGE_RESOURCES: usize = 11;
    pub const PDF_PK_MODE: usize = 12;
    pub const EVERY_EOF: usize = 13;
    pub const COUNT: usize = 14;
    pub const NAMES: [&str; COUNT] = [
        "output", "everypar", "everymath", "everydisplay", "everyhbox", "everyvbox", "everyjob",
        "everycr", "errhelp", "pdfpagesattr", "pdfpageattr", "pdfpageresources", "pdfpkmode",
        "everyeof",
    ];
}

pub const COUNT_BASE: usize = int::COUNT;
pub const SCALED_BASE: usize = dimen::COUNT;
pub const SKIP_BASE: usize = glue::COUNT;
pub const MU_SKIP_BASE: usize = glue::COUNT + NUM_REGS;
pub const TOKS_BASE: usize = toks::COUNT;

/// A location in the table of equivalents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Cs(u32),
    Int(usize),
    Dimen(usize),
    Glue(usize),
    Toks(usize),
    Box(usize),
    /// (code table, character): catcode, lccode, uccode, sfcode, mathcode, delcode
    Code(u8, usize),
    CurFont,
    /// `fam_fnt` entry: size*16 + family
    Fam(usize),
    ParShape,
    /// e-TeX's \interlinepenalties and friends, indexed by `INTER_LINE_PENALTIES` etc.
    EtexPen(u8),
}

pub const INTER_LINE_PENALTIES: usize = 0;
pub const CLUB_PENALTIES: usize = 1;
pub const WIDOW_PENALTIES: usize = 2;
pub const DISPLAY_WIDOW_PENALTIES: usize = 3;

#[derive(Clone, Debug)]
pub enum Value {
    Meaning(Meaning),
    Int(i32),
    Glue(Glue),
    Toks(Option<TokList>),
    Box(Option<Box<Node>>),
    Shape(Option<Rc<Vec<(Scaled, Scaled)>>>),
    /// A penalties array: element 0 is the count n, then n values.
    Pens(Option<Rc<Vec<i32>>>),
}

#[derive(Clone, Debug)]
pub enum SaveEntry {
    Restore { slot: Slot, value: Value, level: u16 },
    InsertToken(Token),
    /// Group boundary: group code, the enclosing group's code, line where it started.
    Boundary { group: u8, saved_level: u16, line: i32 },
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Eqtb {
    /// Encoded separately in format files (see `fmt.rs`).
    #[serde(skip)]
    pub meaning: Vec<Meaning>,
    #[serde(with = "crate::rawvec")]
    pub meaning_level: Vec<u16>,
    #[serde(with = "crate::rawvec")]
    pub int: Vec<i32>,
    #[serde(with = "crate::rawvec")]
    pub int_level: Vec<u16>,
    #[serde(with = "crate::rawvec")]
    pub dimen: Vec<Scaled>,
    #[serde(with = "crate::rawvec")]
    pub dimen_level: Vec<u16>,
    #[serde(with = "crate::rawvec")]
    pub glue: Vec<Glue>,
    #[serde(with = "crate::rawvec")]
    pub glue_level: Vec<u16>,
    pub toks: Vec<Option<TokList>>,
    #[serde(with = "crate::rawvec")]
    pub toks_level: Vec<u16>,
    pub boxes: Vec<Option<Box<Node>>>,
    #[serde(with = "crate::rawvec")]
    pub box_level: Vec<u16>,
    pub codes: [Vec<i32>; 6],
    pub code_level: [Vec<u16>; 6],
    pub cur_font: usize,
    pub cur_font_level: u16,
    #[serde(with = "crate::rawvec")]
    pub fam: Vec<usize>,
    #[serde(with = "crate::rawvec")]
    pub fam_level: Vec<u16>,
    pub par_shape: Option<Rc<Vec<(Scaled, Scaled)>>>,
    pub par_shape_level: u16,
    pub etex_pens: [Option<Rc<Vec<i32>>>; 4],
    pub etex_pens_level: [u16; 4],
}

impl Eqtb {
    pub fn new() -> Eqtb {
        let mut cat = vec![12i32; 256];
        let mut lc = vec![0; 256];
        let mut uc = vec![0; 256];
        let mut sf = vec![1000; 256];
        let mut math = vec![0; 256];
        let mut del = vec![-1; 256];
        del[b'.' as usize] = 0;
        for k in 0..256usize {
            math[k] = k as i32;
        }
        cat[b'\r' as usize] = 5;
        cat[b' ' as usize] = 10;
        cat[b'\\' as usize] = 0;
        cat[b'%' as usize] = 14;
        cat[127] = 15;
        cat[0] = 9;
        for k in b'A'..=b'Z' {
            let k = k as usize;
            cat[k] = 11;
            cat[k + 32] = 11;
            math[k] = k as i32 + 0x7100;
            math[k + 32] = k as i32 + 32 + 0x7100;
            lc[k] = k as i32 + 32;
            lc[k + 32] = k as i32 + 32;
            uc[k] = k as i32;
            uc[k + 32] = k as i32;
            sf[k] = 999;
        }
        for k in b'0'..=b'9' {
            math[k as usize] = k as i32 + 0x7000;
        }
        let mut int = vec![0; int::COUNT + NUM_REGS];
        int[int::MAG] = 1000;
        int[int::TOLERANCE] = 10000;
        int[int::HANG_AFTER] = 1;
        int[int::MAX_DEAD_CYCLES] = 25;
        int[int::ESCAPE_CHAR] = b'\\' as i32;
        int[int::END_LINE_CHAR] = b'\r' as i32;
        int[int::PDF_COMPRESS_LEVEL] = 9;
        int[int::PDF_DECIMAL_DIGITS] = 3;
        int[int::PDF_IMAGE_RESOLUTION] = 72;
        int[int::PDF_MAJOR_VERSION] = 1;
        int[int::PDF_MINOR_VERSION] = 4;
        let n_int = int.len();
        let mut dimens = vec![0; dimen::COUNT + NUM_REGS];
        for d in [dimen::PDF_IGNORED_DIMEN, dimen::PDF_EACH_LINE_HEIGHT, dimen::PDF_EACH_LINE_DEPTH, dimen::PDF_FIRST_LINE_HEIGHT, dimen::PDF_LAST_LINE_DEPTH] {
            dimens[d] = -65536000;
        }
        dimens[dimen::PDF_PX_DIMEN] = 65782; // one bp
        // pdfTeX's initial values (§"\pdfTeX\ basic"), set even without a format.
        dimens[dimen::PDF_H_ORIGIN] = (473628672 + 50) / 100; // one true inch
        dimens[dimen::PDF_V_ORIGIN] = (473628672 + 50) / 100;
        let n_dimen = dimen::COUNT + NUM_REGS;
        let n_glue = glue::COUNT + 2 * NUM_REGS;
        let n_toks = toks::COUNT + NUM_REGS;
        Eqtb {
            meaning: Vec::new(),
            meaning_level: Vec::new(),
            int,
            int_level: vec![1; n_int],
            dimen: dimens,
            dimen_level: vec![1; n_dimen],
            glue: vec![Glue::ZERO; n_glue],
            glue_level: vec![1; n_glue],
            toks: vec![None; n_toks],
            toks_level: vec![1; n_toks],
            boxes: vec![None; NUM_REGS],
            box_level: vec![1; NUM_REGS],
            codes: [cat, lc, uc, sf, math, del],
            code_level: [vec![1; 256], vec![1; 256], vec![1; 256], vec![1; 256], vec![1; 256], vec![1; 256]],
            cur_font: 0,
            cur_font_level: 1,
            fam: vec![0; 48],
            fam_level: vec![1; 48],
            par_shape: None,
            par_shape_level: 1,
            etex_pens: [None, None, None, None],
            etex_pens_level: [1; 4],
        }
    }

    pub fn level(&self, s: Slot) -> u16 {
        match s {
            Slot::Cs(p) => self.meaning_level[p as usize],
            Slot::Int(i) => self.int_level[i],
            Slot::Dimen(i) => self.dimen_level[i],
            Slot::Glue(i) => self.glue_level[i],
            Slot::Toks(i) => self.toks_level[i],
            Slot::Box(i) => self.box_level[i],
            Slot::Code(t, c) => self.code_level[t as usize][c],
            Slot::CurFont => self.cur_font_level,
            Slot::Fam(i) => self.fam_level[i],
            Slot::ParShape => self.par_shape_level,
            Slot::EtexPen(i) => self.etex_pens_level[i as usize],
        }
    }
    pub fn set_level(&mut self, s: Slot, l: u16) {
        match s {
            Slot::Cs(p) => self.meaning_level[p as usize] = l,
            Slot::Int(i) => self.int_level[i] = l,
            Slot::Dimen(i) => self.dimen_level[i] = l,
            Slot::Glue(i) => self.glue_level[i] = l,
            Slot::Toks(i) => self.toks_level[i] = l,
            Slot::Box(i) => self.box_level[i] = l,
            Slot::Code(t, c) => self.code_level[t as usize][c] = l,
            Slot::CurFont => self.cur_font_level = l,
            Slot::Fam(i) => self.fam_level[i] = l,
            Slot::ParShape => self.par_shape_level = l,
            Slot::EtexPen(i) => self.etex_pens_level[i as usize] = l,
        }
    }
    /// Replaces the value in `s`, returning the old one.
    pub fn swap(&mut self, s: Slot, v: Value) -> Value {
        match (s, v) {
            (Slot::Cs(p), Value::Meaning(m)) => Value::Meaning(std::mem::replace(&mut self.meaning[p as usize], m)),
            (Slot::Int(i), Value::Int(x)) => Value::Int(std::mem::replace(&mut self.int[i], x)),
            (Slot::Dimen(i), Value::Int(x)) => Value::Int(std::mem::replace(&mut self.dimen[i], x)),
            (Slot::Glue(i), Value::Glue(g)) => Value::Glue(std::mem::replace(&mut self.glue[i], g)),
            (Slot::Toks(i), Value::Toks(t)) => Value::Toks(std::mem::replace(&mut self.toks[i], t)),
            (Slot::Box(i), Value::Box(b)) => Value::Box(std::mem::replace(&mut self.boxes[i], b)),
            (Slot::Code(t, c), Value::Int(x)) => Value::Int(std::mem::replace(&mut self.codes[t as usize][c], x)),
            (Slot::CurFont, Value::Int(x)) => Value::Int(std::mem::replace(&mut self.cur_font, x as usize) as i32),
            (Slot::Fam(i), Value::Int(x)) => Value::Int(std::mem::replace(&mut self.fam[i], x as usize) as i32),
            (Slot::ParShape, Value::Shape(sh)) => Value::Shape(std::mem::replace(&mut self.par_shape, sh)),
            (Slot::EtexPen(i), Value::Pens(p)) => Value::Pens(std::mem::replace(&mut self.etex_pens[i as usize], p)),
            (s, v) => panic!("eqtb type mismatch: {s:?} {v:?}"),
        }
    }

    #[inline]
    pub fn cat(&self, c: u32) -> u8 {
        if c < 256 {
            self.codes[0][c as usize] as u8
        } else {
            12
        }
    }
    #[inline]
    pub fn lc(&self, c: u32) -> i32 {
        if c < 256 {
            self.codes[1][c as usize]
        } else {
            0
        }
    }
    #[inline]
    pub fn uc(&self, c: u32) -> i32 {
        if c < 256 {
            self.codes[2][c as usize]
        } else {
            0
        }
    }
    #[inline]
    pub fn sf(&self, c: u32) -> i32 {
        if c < 256 {
            self.codes[3][c as usize]
        } else {
            1000
        }
    }
    #[inline]
    pub fn math_code(&self, c: u32) -> i32 {
        if c < 256 {
            self.codes[4][c as usize]
        } else {
            c as i32
        }
    }
    #[inline]
    pub fn del_code(&self, c: u32) -> i32 {
        if c < 256 {
            self.codes[5][c as usize]
        } else {
            -1
        }
    }
    #[inline]
    pub fn ip(&self, i: usize) -> i32 {
        self.int[i]
    }
    #[inline]
    pub fn dp(&self, i: usize) -> Scaled {
        self.dimen[i]
    }
    #[inline]
    pub fn gp(&self, i: usize) -> Glue {
        self.glue[i]
    }
    #[inline]
    pub fn count(&self, n: usize) -> i32 {
        self.int[COUNT_BASE + n]
    }
}

impl Default for Eqtb {
    fn default() -> Self {
        Eqtb::new()
    }
}
