//! e-TeX's extended mode (pdftex.web part 53a) and the pdfTeX primitives that
//! LaTeX relies on. Everything here is only reachable after
//! `enter_extended_mode`, so compatibility mode stays identical to Knuth's TeX.

use crate::arith::{mult_integers, nx_plus_y};
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{dimen, int, toks};
use crate::node::Glue;
use crate::token::Token;
use crate::maincontrol::EXACTLY;
use crate::node::A_LEADERS;

/// Enters extended mode: defines the e-TeX and pdfTeX primitives, as
/// `pdftex -ini -etex` does before reading the first line.
pub fn enter_extended_mode(e: &mut Engine) {
    e.etex = true;
    e.randoms = crate::random::Randoms::new(e.random_seed);
    let saved = e.no_new_control_sequence;
    e.no_new_control_sequence = false;
    init_etex_primitives(e);
    e.no_new_control_sequence = saved;
}

fn init_etex_primitives(e: &mut Engine) {
    for i in int::TEX_COUNT..int::COUNT {
        e.primitive(int::NAMES[i], ASSIGN_INT, i as u32);
    }
    for i in dimen::TEX_COUNT..dimen::COUNT {
        e.primitive(dimen::NAMES[i], ASSIGN_DIMEN, i as u32);
    }
    for i in toks::TEX_COUNT..toks::COUNT {
        e.primitive(toks::NAMES[i], ASSIGN_TOKS, i as u32);
    }
    e.primitive("eTeXrevision", CONVERT, ETEX_REVISION_CODE);
    for (n, c) in [
        ("expanded", EXPANDED_CODE),
        ("pdftexrevision", PDFTEX_REVISION_CODE),
        ("pdftexbanner", PDFTEX_BANNER_CODE),
        ("pdffontname", PDF_FONT_NAME_CODE),
        ("pdffontobjnum", PDF_FONT_OBJNUM_CODE),
        ("pdffontsize", PDF_FONT_SIZE_CODE),
        ("pdfpageref", PDF_PAGE_REF_CODE),
        ("leftmarginkern", LEFT_MARGIN_KERN_CODE),
        ("rightmarginkern", RIGHT_MARGIN_KERN_CODE),
        ("pdfxformname", PDF_XFORM_NAME_CODE),
        ("pdfescapestring", PDF_ESCAPE_STRING_CODE),
        ("pdfescapename", PDF_ESCAPE_NAME_CODE),
        ("pdfescapehex", PDF_ESCAPE_HEX_CODE),
        ("pdfunescapehex", PDF_UNESCAPE_HEX_CODE),
        ("pdfcreationdate", PDF_CREATION_DATE_CODE),
        ("pdffilemoddate", PDF_FILE_MOD_DATE_CODE),
        ("pdffilesize", PDF_FILE_SIZE_CODE),
        ("pdfmdfivesum", PDF_MDFIVE_SUM_CODE),
        ("pdffiledump", PDF_FILE_DUMP_CODE),
        ("pdfmatch", PDF_MATCH_CODE),
        ("pdflastmatch", PDF_LAST_MATCH_CODE),
        ("pdfstrcmp", PDF_STRCMP_CODE),
        ("pdfcolorstackinit", PDF_COLORSTACK_INIT_CODE),
        ("pdfuniformdeviate", UNIFORM_DEVIATE_CODE),
        ("pdfnormaldeviate", NORMAL_DEVIATE_CODE),
        ("pdfinsertht", PDF_INSERT_HT_CODE),
        ("pdfximagebbox", PDF_XIMAGE_BBOX_CODE),
    ] {
        e.primitive(n, CONVERT, c);
    }
    for (n, c) in [
        ("pdfliteral", PDF_LITERAL_CODE),
        ("pdfcolorstack", PDF_COLORSTACK_CODE),
        ("pdfsetmatrix", PDF_SETMATRIX_CODE),
        ("pdfsave", PDF_SAVE_CODE),
        ("pdfrestore", PDF_RESTORE_CODE),
        ("pdfobj", PDF_OBJ_CODE),
        ("pdfrefobj", PDF_REFOBJ_CODE),
        ("pdfxform", PDF_XFORM_CODE),
        ("pdfrefxform", PDF_REFXFORM_CODE),
        ("pdfximage", PDF_XIMAGE_CODE),
        ("pdfrefximage", PDF_REFXIMAGE_CODE),
        ("pdfannot", PDF_ANNOT_CODE),
        ("pdfstartlink", PDF_START_LINK_CODE),
        ("pdfendlink", PDF_END_LINK_CODE),
        ("pdfoutline", PDF_OUTLINE_CODE),
        ("pdfdest", PDF_DEST_CODE),
        ("pdfthread", PDF_THREAD_CODE),
        ("pdfstartthread", PDF_START_THREAD_CODE),
        ("pdfendthread", PDF_END_THREAD_CODE),
        ("pdfsavepos", PDF_SAVE_POS_CODE),
        ("pdfsnaprefpoint", PDF_SNAP_REF_POINT_CODE),
        ("pdfsnapy", PDF_SNAPY_CODE),
        ("pdfsnapycomp", PDF_SNAPY_COMP_CODE),
        ("pdfinfo", PDF_INFO_CODE),
        ("pdfcatalog", PDF_CATALOG_CODE),
        ("pdfnames", PDF_NAMES_CODE),
        ("pdftrailer", PDF_TRAILER_CODE),
        ("pdftrailerid", PDF_TRAILER_ID_CODE),
        ("pdffontattr", PDF_FONT_ATTR_CODE),
        ("pdfincludechars", PDF_INCLUDE_CHARS_CODE),
        ("pdfmapfile", PDF_MAP_FILE_CODE),
        ("pdfmapline", PDF_MAP_LINE_CODE),
        ("pdfglyphtounicode", PDF_GLYPH_TO_UNICODE_CODE),
        ("pdfnobuiltintounicode", PDF_NOBUILTIN_TOUNICODE_CODE),
        ("pdfinterwordspaceon", PDF_INTERWORD_SPACE_ON_CODE),
        ("pdfinterwordspaceoff", PDF_INTERWORD_SPACE_OFF_CODE),
        ("pdffakespace", PDF_FAKE_SPACE_CODE),
        ("pdfrunninglinkoff", PDF_RUNNING_LINK_OFF_CODE),
        ("pdfrunninglinkon", PDF_RUNNING_LINK_ON_CODE),
        ("pdfspacefont", PDF_SPACE_FONT_CODE),
        ("pdffontexpand", PDF_FONT_EXPAND_CODE),
        ("pdfresettimer", RESET_TIMER_CODE),
        ("pdfsetrandomseed", SET_RANDOM_SEED_CODE),
    ] {
        e.primitive(n, EXTENSION, c);
    }
    e.primitive("protected", PREFIX, 8);
    e.primitive("scantokens", INPUT, 2);
    e.primitive("letterspacefont", DEF_FONT, 1);
    e.primitive("pdfcopyfont", DEF_FONT, 2);
    e.primitive("pagediscards", UN_VBOX, LAST_BOX_CODE);
    e.primitive("splitdiscards", UN_VBOX, VSPLIT_CODE);
    e.primitive("middle", LEFT_RIGHT, crate::node::MIDDLE_NOAD as u32);
    e.primitive("pdfprimitive", NO_EXPAND, 1);
    if e.frozen_primitive == 0 {
        let p = e.cs_names.len() as u32;
        e.cs_names.push(b"pdfprimitive".to_vec());
        e.eq.meaning.push(crate::token::Meaning::Cmd(IGNORE_SPACES, 1));
        e.eq.meaning_level.push(1);
        e.frozen_primitive = p;
    }
    for (n, c) in [("interlinepenalties", 1), ("clubpenalties", 2), ("widowpenalties", 3), ("displaywidowpenalties", 4)] {
        e.primitive(n, SET_SHAPE, c);
    }
    for (n, c) in [
        ("lpcode", 2),
        ("rpcode", 3),
        ("efcode", 4),
        ("tagcode", 5),
        ("pdfnoligatures", 6),
        ("knbscode", 7),
        ("stbscode", 8),
        ("shbscode", 9),
        ("knbccode", 10),
        ("knaccode", 11),
    ] {
        e.primitive(n, ASSIGN_FONT_INT, c);
    }
    e.primitive("quitvmode", START_PAR, 2);
    e.primitive("pdfoptionpdfminorversion", ASSIGN_INT, int::PDF_MINOR_VERSION as u32);
    e.primitive("readline", READ_TO_CS, 1);
    e.primitive("marks", MARK, MARKS_CODE);
    for (n, c) in [("topmarks", 0), ("firstmarks", 1), ("botmarks", 2), ("splitfirstmarks", 3), ("splitbotmarks", 4)] {
        e.primitive(n, TOP_BOT_MARK, c + MARKS_CODE);
    }
    e.primitive("interactionmode", SET_PAGE_INT, 2);
    e.primitive("unless", EXPAND_AFTER, 1);
    e.primitive("unexpanded", THE, 1);
    e.primitive("detokenize", THE, SHOW_TOKENS);
    e.primitive("showgroups", XRAY, SHOW_GROUPS);
    e.primitive("showtokens", XRAY, SHOW_TOKENS);
    e.primitive("showifs", XRAY, SHOW_IFS);
    for (n, c) in [
        ("ifdefined", IF_DEF_CODE),
        ("ifcsname", IF_CS_CODE),
        ("iffontchar", IF_FONT_CHAR_CODE),
        ("ifincsname", IF_IN_CSNAME_CODE),
        ("ifpdfprimitive", IF_PDFPRIMITIVE_CODE),
        ("ifpdfabsnum", IF_PDFABS_NUM_CODE),
        ("ifpdfabsdim", IF_PDFABS_DIM_CODE),
    ] {
        e.primitive(n, IF_TEST, c);
    }
    for (n, c) in [
        ("lastnodetype", LAST_NODE_TYPE_CODE),
        ("eTeXversion", ETEX_VERSION_CODE),
        ("currentgrouplevel", CURRENT_GROUP_LEVEL_CODE),
        ("currentgrouptype", CURRENT_GROUP_TYPE_CODE),
        ("currentiflevel", CURRENT_IF_LEVEL_CODE),
        ("currentiftype", CURRENT_IF_TYPE_CODE),
        ("currentifbranch", CURRENT_IF_BRANCH_CODE),
        ("fontcharwd", FONT_CHAR_WD_CODE),
        ("fontcharht", FONT_CHAR_HT_CODE),
        ("fontchardp", FONT_CHAR_DP_CODE),
        ("fontcharic", FONT_CHAR_IC_CODE),
        ("parshapelength", PAR_SHAPE_LENGTH_CODE),
        ("parshapeindent", PAR_SHAPE_INDENT_CODE),
        ("parshapedimen", PAR_SHAPE_DIMEN_CODE),
        ("numexpr", ETEX_EXPR + INT_VAL as u32),
        ("dimexpr", ETEX_EXPR + DIMEN_VAL as u32),
        ("glueexpr", ETEX_EXPR + GLUE_VAL as u32),
        ("muexpr", ETEX_EXPR + MU_VAL as u32),
        ("gluestretchorder", GLUE_STRETCH_ORDER_CODE),
        ("glueshrinkorder", GLUE_SHRINK_ORDER_CODE),
        ("gluestretch", GLUE_STRETCH_CODE),
        ("glueshrink", GLUE_SHRINK_CODE),
        ("mutoglue", MU_TO_GLUE_CODE),
        ("gluetomu", GLUE_TO_MU_CODE),
        ("pdftexversion", PDFTEX_VERSION_CODE),
        ("pdflastobj", PDF_LAST_OBJ_CODE),
        ("pdflastxform", PDF_LAST_XFORM_CODE),
        ("pdflastximage", PDF_LAST_XIMAGE_CODE),
        ("pdflastximagepages", PDF_LAST_XIMAGE_PAGES_CODE),
        ("pdflastannot", PDF_LAST_ANNOT_CODE),
        ("pdflastxpos", PDF_LAST_X_POS_CODE),
        ("pdflastypos", PDF_LAST_Y_POS_CODE),
        ("pdfretval", PDF_RETVAL_CODE),
        ("pdflastximagecolordepth", PDF_LAST_XIMAGE_COLORDEPTH_CODE),
        ("pdfelapsedtime", ELAPSED_TIME_CODE),
        ("pdfshellescape", PDF_SHELL_ESCAPE_CODE),
        ("pdfrandomseed", RANDOM_SEED_CODE),
        ("pdflastlink", PDF_LAST_LINK_CODE),
    ] {
        e.primitive(n, LAST_ITEM, c);
    }
}

impl Engine {
    /// e-TeX's and pdfTeX's integer-valued `last_item` codes (pdftex.web §424).
    pub fn fetch_etex_int(&mut self, m: u32) -> i32 {
        match m {
            PDFTEX_VERSION_CODE => PDFTEX_VERSION,
            ELAPSED_TIME_CODE => self.elapsed_time(),
            RANDOM_SEED_CODE => self.random_seed,
            ETEX_VERSION_CODE => ETEX_VERSION,
            CURRENT_GROUP_LEVEL_CODE => self.cur_level as i32 - 1,
            CURRENT_GROUP_TYPE_CODE => self.cur_group as i32,
            CURRENT_IF_LEVEL_CODE => self.cond_stack.len() as i32,
            CURRENT_IF_TYPE_CODE => {
                if self.cond_stack.is_empty() {
                    0
                } else if self.cur_if < UNLESS_CODE {
                    self.cur_if as i32 + 1
                } else {
                    -((self.cur_if - UNLESS_CODE) as i32 + 1)
                }
            }
            CURRENT_IF_BRANCH_CODE => {
                if self.if_limit == OR_CODE || self.if_limit == ELSE_CODE {
                    1
                } else if self.if_limit == FI_CODE {
                    -1
                } else {
                    0
                }
            }
            GLUE_STRETCH_ORDER_CODE | GLUE_SHRINK_ORDER_CODE => {
                self.scan_glue(GLUE_VAL);
                let g = self.cur_glue;
                if m == GLUE_STRETCH_ORDER_CODE { g.stretch_order as i32 } else { g.shrink_order as i32 }
            }
            PDF_LAST_OBJ_CODE => self.pdf.last_obj,
            PDF_LAST_XFORM_CODE => self.pdf.last_xform,
            PDF_LAST_XIMAGE_CODE => self.pdf.last_ximage,
            PDF_LAST_XIMAGE_PAGES_CODE => self.pdf.last_ximage_pages,
            PDF_LAST_ANNOT_CODE => self.pdf.last_annot,
            PDF_LAST_X_POS_CODE => self.pdf.last_x_pos,
            PDF_LAST_Y_POS_CODE => self.pdf.last_y_pos,
            PDF_RETVAL_CODE => self.pdf.retval,
            PDF_LAST_XIMAGE_COLORDEPTH_CODE => self.pdf.last_ximage_colordepth,
            PDF_LAST_LINK_CODE => self.pdf.last_link,
            // Restricted shell escape, pdflatex's default (see `shell.rs`).
            PDF_SHELL_ESCAPE_CODE => 2,
            _ => 0,
        }
    }

    /// e-TeX's dimension-valued `last_item` codes.
    pub fn fetch_etex_dimen(&mut self, m: u32) -> i32 {
        match m {
            FONT_CHAR_WD_CODE..=FONT_CHAR_IC_CODE => {
                self.scan_font_ident();
                let q = self.cur_val as usize;
                self.scan_char_num();
                let c = self.cur_val;
                let f = &self.fonts[q];
                if (f.bc as i32) <= c && (f.ec as i32) >= c {
                    let c = c as u16;
                    match m {
                        FONT_CHAR_WD_CODE => f.char_width(c),
                        FONT_CHAR_HT_CODE => f.char_height(c),
                        FONT_CHAR_DP_CODE => f.char_depth(c),
                        _ => f.char_italic(c),
                    }
                } else {
                    0
                }
            }
            PAR_SHAPE_LENGTH_CODE..=PAR_SHAPE_DIMEN_CODE => {
                let mut q = m - PAR_SHAPE_LENGTH_CODE;
                self.scan_int();
                let mut v = self.cur_val;
                match self.eq.par_shape.clone() {
                    Some(sh) if v > 0 && !sh.is_empty() => {
                        if q == 2 {
                            q = (v % 2) as u32;
                            v = ((v as i64 + q as i64) / 2) as i32;
                        }
                        let n = (v as usize).min(sh.len());
                        // mem[par_shape_ptr+2n-q]: q=0 is the length, q=1 the indent
                        let (indent, length) = sh[n - 1];
                        if q == 0 { length } else { indent }
                    }
                    _ => 0,
                }
            }
            GLUE_STRETCH_CODE | GLUE_SHRINK_CODE => {
                self.scan_glue(GLUE_VAL);
                let g = self.cur_glue;
                if m == GLUE_STRETCH_CODE { g.stretch } else { g.shrink }
            }
            _ => 0,
        }
    }

    /// `\mutoglue`, `\gluetomu` and the four expression primitives; the result
    /// is in `cur_val` or `cur_glue` with `cur_val_level` set.
    pub fn fetch_etex_glue_item(&mut self, m: u32) {
        if m == MU_TO_GLUE_CODE {
            self.scan_glue(MU_VAL);
            self.cur_val_level = GLUE_VAL;
        } else if m == GLUE_TO_MU_CODE {
            self.scan_glue(GLUE_VAL);
            self.cur_val_level = MU_VAL;
        } else {
            self.cur_val_level = (m - ETEX_EXPR) as u8;
            self.scan_expr();
        }
    }

    /// e-TeX's `scan_expr` (pdftex.web §1493ff): evaluates an expression of type
    /// `cur_val_level`, leaving the result in `cur_val` (or `cur_glue`).
    pub fn scan_expr(&mut self) {
        let l0 = self.cur_val_level;
        let a = self.arith_error;
        let mut b = false;
        // The expression stack: (l, r, s, e, t, n) of the enclosing levels.
        let mut stack: Vec<(u8, u8, u8, Glue, Glue, i32)> = Vec::new();
        let mut l = l0;
        let (mut r, mut s, mut e, mut t, mut n);
        let mut f: Glue;
        let mut o: u8;
        'restart: loop {
            r = EXPR_NONE;
            e = Glue::ZERO;
            s = EXPR_NONE;
            t = Glue::ZERO;
            n = 0;
            'cont: loop {
                o = if s == EXPR_NONE { l } else { INT_VAL };
                // Scan a factor f of type o or start a subexpression
                self.get_nonblank_noncall();
                if self.cur_tok == Token::Char(OTHER_CHAR, b'(' as u32) {
                    stack.push((l, r, s, e, t, n));
                    l = o;
                    continue 'restart;
                }
                self.back_input();
                f = Glue::ZERO;
                match o {
                    INT_VAL => {
                        self.scan_int();
                        f.width = self.cur_val;
                    }
                    DIMEN_VAL => {
                        self.scan_normal_dimen();
                        f.width = self.cur_val;
                    }
                    GLUE_VAL => {
                        self.scan_glue(GLUE_VAL);
                        f = self.cur_glue;
                    }
                    _ => {
                        self.scan_glue(MU_VAL);
                        f = self.cur_glue;
                    }
                }
                'found: loop {
                    // Scan the next operator and set o
                    self.get_nonblank_noncall();
                    o = match self.cur_tok {
                        Token::Char(OTHER_CHAR, 43) => EXPR_ADD,
                        Token::Char(OTHER_CHAR, 45) => EXPR_SUB,
                        Token::Char(OTHER_CHAR, 42) => EXPR_MULT,
                        Token::Char(OTHER_CHAR, 47) => EXPR_DIV,
                        _ => {
                            if stack.is_empty() {
                                if self.cur_cmd != RELAX {
                                    self.back_input();
                                }
                            } else if self.cur_tok != Token::Char(OTHER_CHAR, b')' as u32) {
                                self.print_err("Missing ) inserted for expression");
                                self.help(&["I was expecting to see `+', `-', `*', `/', or `)'. Didn't."]);
                                self.back_error();
                            }
                            EXPR_NONE
                        }
                    };
                    self.arith_error = b;
                    // Make sure that f is in the proper range
                    if l == INT_VAL || s > EXPR_SUB {
                        if f.width == i32::MIN {
                            self.arith_error = true;
                            f.width = 0;
                        }
                    } else if l == DIMEN_VAL {
                        if f.width.unsigned_abs() > MAX_DIMEN as u32 {
                            self.arith_error = true;
                            f.width = 0;
                        }
                    } else if f.width.unsigned_abs() > MAX_DIMEN as u32 || f.stretch.unsigned_abs() > MAX_DIMEN as u32 || f.shrink.unsigned_abs() > MAX_DIMEN as u32 {
                        self.arith_error = true;
                        f = Glue::ZERO;
                    }
                    // Cases for evaluation of the current term
                    match s {
                        EXPR_NONE => {
                            t = f;
                            if l >= GLUE_VAL && o != EXPR_NONE {
                                normalize_glue(&mut t);
                            }
                        }
                        EXPR_MULT => {
                            if o == EXPR_DIV {
                                n = f.width;
                                o = EXPR_SCALE;
                            } else if l == INT_VAL {
                                t.width = mult_integers(t.width, f.width, &mut self.arith_error);
                            } else if l == DIMEN_VAL {
                                t.width = nx_plus_y(t.width, f.width, 0, &mut self.arith_error);
                            } else {
                                t.width = nx_plus_y(t.width, f.width, 0, &mut self.arith_error);
                                t.stretch = nx_plus_y(t.stretch, f.width, 0, &mut self.arith_error);
                                t.shrink = nx_plus_y(t.shrink, f.width, 0, &mut self.arith_error);
                            }
                        }
                        EXPR_DIV => {
                            if l < GLUE_VAL {
                                t.width = quotient(t.width, f.width, &mut self.arith_error);
                            } else {
                                t.width = quotient(t.width, f.width, &mut self.arith_error);
                                t.stretch = quotient(t.stretch, f.width, &mut self.arith_error);
                                t.shrink = quotient(t.shrink, f.width, &mut self.arith_error);
                            }
                        }
                        _ => {
                            // EXPR_SCALE
                            if l == INT_VAL {
                                t.width = fract(t.width, n, f.width, INFINITY, &mut self.arith_error);
                            } else if l == DIMEN_VAL {
                                t.width = fract(t.width, n, f.width, MAX_DIMEN, &mut self.arith_error);
                            } else {
                                t.width = fract(t.width, n, f.width, MAX_DIMEN, &mut self.arith_error);
                                t.stretch = fract(t.stretch, n, f.width, MAX_DIMEN, &mut self.arith_error);
                                t.shrink = fract(t.shrink, n, f.width, MAX_DIMEN, &mut self.arith_error);
                            }
                        }
                    }
                    if o > EXPR_SUB {
                        s = o;
                    } else {
                        // Evaluate the current expression
                        s = EXPR_NONE;
                        if r == EXPR_NONE {
                            e = t;
                        } else if l == INT_VAL {
                            e.width = add_or_sub(e.width, t.width, INFINITY, r == EXPR_SUB, &mut self.arith_error);
                        } else if l == DIMEN_VAL {
                            e.width = add_or_sub(e.width, t.width, MAX_DIMEN, r == EXPR_SUB, &mut self.arith_error);
                        } else {
                            // Compute the sum or difference of two glue specs
                            let neg = r == EXPR_SUB;
                            e.width = add_or_sub(e.width, t.width, MAX_DIMEN, neg, &mut self.arith_error);
                            if e.stretch_order == t.stretch_order {
                                e.stretch = add_or_sub(e.stretch, t.stretch, MAX_DIMEN, neg, &mut self.arith_error);
                            } else if e.stretch_order < t.stretch_order && t.stretch != 0 {
                                e.stretch = t.stretch;
                                e.stretch_order = t.stretch_order;
                            }
                            if e.shrink_order == t.shrink_order {
                                e.shrink = add_or_sub(e.shrink, t.shrink, MAX_DIMEN, neg, &mut self.arith_error);
                            } else if e.shrink_order < t.shrink_order && t.shrink != 0 {
                                e.shrink = t.shrink;
                                e.shrink_order = t.shrink_order;
                            }
                            normalize_glue(&mut e);
                        }
                        r = o;
                    }
                    b = self.arith_error;
                    if o != EXPR_NONE {
                        continue 'cont;
                    }
                    if let Some((pl, pr, ps, pe, pt, pn)) = stack.pop() {
                        // Pop the expression stack and goto found
                        f = e;
                        e = pe;
                        t = pt;
                        n = pn;
                        s = ps;
                        r = pr;
                        l = pl;
                        continue 'found;
                    }
                    break 'restart;
                }
            }
        }
        if b {
            self.print_err("Arithmetic overflow");
            self.help(&["I can't evaluate this expression,", "since the result is out of range."]);
            self.error();
            e = Glue::ZERO;
        }
        self.arith_error = a;
        if l0 >= GLUE_VAL {
            self.cur_glue = e;
        } else {
            self.cur_val = e.width;
        }
        self.cur_val_level = l0;
    }

    fn elapsed_time(&self) -> i32 {
        let us = self.start_time.elapsed().as_micros() as u64;
        // pdfTeX's \pdfelapsedtime counts in units of 1/65536 s, capped at 2^31-1.
        ((us * 65536 / 1_000_000).min(0x7FFF_FFFF)) as i32
    }
}

const PDFTEX_VERSION: i32 = 140;
const ETEX_VERSION: i32 = 2;
const INFINITY: i32 = 0o17777777777;
const MAX_DIMEN: i32 = 0o7777777777;

const EXPR_NONE: u8 = 0;
const EXPR_ADD: u8 = 1;
const EXPR_SUB: u8 = 2;
const EXPR_MULT: u8 = 3;
const EXPR_DIV: u8 = 4;
const EXPR_SCALE: u8 = 5;

fn normalize_glue(g: &mut Glue) {
    if g.stretch == 0 {
        g.stretch_order = 0;
    }
    if g.shrink == 0 {
        g.shrink_order = 0;
    }
}

fn add_or_sub(x: i32, y: i32, max_answer: i32, negative: bool, err: &mut bool) -> i32 {
    let y = if negative { y.wrapping_neg() } else { y };
    if x >= 0 {
        if y <= max_answer - x {
            return x + y;
        }
    } else if y >= -max_answer - x {
        return x + y;
    }
    *err = true;
    0
}

fn quotient(n: i32, d: i32, err: &mut bool) -> i32 {
    if d == 0 {
        *err = true;
        return 0;
    }
    let (mut n, mut d) = (n as i64, d as i64);
    let mut negative = false;
    if d < 0 {
        d = -d;
        negative = true;
    }
    if n < 0 {
        n = -n;
        negative = !negative;
    }
    let mut a = n / d;
    n -= a * d;
    d = n - d;
    if d + n >= 0 {
        a += 1;
    }
    if negative {
        a = -a;
    }
    a as i32
}

/// e-TeX's `fract`: round(x*n/d), or an error if the result exceeds `max_answer`.
pub(crate) fn fract(x: i32, n: i32, d: i32, max_answer: i32, err: &mut bool) -> i32 {
    if d == 0 {
        *err = true;
        return 0;
    }
    // The double-precision loop of tex.web computes exactly floor(x*n/d + 1/2)
    // on the absolute values; 128-bit arithmetic gives the same result.
    let negative = (x < 0) ^ (n < 0) ^ (d < 0);
    let (x, n, d) = ((x as i128).abs(), (n as i128).abs(), (d as i128).abs());
    if x == 0 {
        return 0;
    }
    let a = (2 * x * n + d) / (2 * d);
    if a > max_answer as i128 {
        *err = true;
        return 0;
    }
    if negative { -(a as i32) } else { a as i32 }
}

impl Engine {
    /// The primitive meaning of the control sequence `cs` (pdfTeX's `prim_lookup`).
    /// An unhashed control sequence with the primitive meaning of `cs`, which
    /// prints as the primitive's name (pdfTeX's `prim_eqtb_base+prim_lookup(..)`).
    pub fn prim_copy(&mut self, cs: u32) -> Option<u32> {
        let (cmd, chr) = self.prim_lookup(cs)?;
        let name = self.cs_names[cs as usize].clone();
        if let Some(&p) = self.prim_copies.get(&name) {
            return Some(p);
        }
        let p = self.cs_names.len() as u32;
        self.cs_names.push(name.clone());
        self.eq.meaning.push(crate::token::Meaning::Cmd(cmd, chr));
        self.eq.meaning_level.push(1);
        self.prim_copies.insert(name, p);
        Some(p)
    }

    /// pdfTeX's "Reset |cur_tok| for unexpandable primitives".
    pub fn reset_cur_tok_for_prim(&mut self) {
        self.get_token();
        match self.prim_copy(self.cur_cs) {
            Some(p) => {
                self.set_cmd_from_cs(p);
                self.cur_cs = p;
                self.cur_tok = Token::Cs(p);
            }
            None => {
                self.cur_cmd = RELAX;
                self.cur_chr = 0;
                self.cur_cs = crate::token::FROZEN_RELAX;
                self.cur_tok = Token::Cs(crate::token::FROZEN_RELAX);
            }
        }
    }

    pub fn prim_lookup(&self, cs: u32) -> Option<(u8, u32)> {
        if cs < crate::token::SINGLE_BASE || cs == crate::token::NULL_CS {
            return None;
        }
        let name = &self.cs_names[cs as usize];
        self.prim_by_name.get(name.as_slice()).copied()
    }

    /// `\ifpdfprimitive`: is the next token a primitive with its original meaning?
    pub fn if_pdfprimitive(&mut self) -> bool {
        let save = self.scanner_status;
        self.scanner_status = crate::input::NORMAL;
        self.get_next();
        self.scanner_status = save;
        if self.cur_cs == 0 {
            return false;
        }
        match self.prim_lookup(self.cur_cs) {
            Some((c, ch)) => self.cur_cmd != UNDEFINED_CS && self.cur_cmd == c && self.cur_chr == ch,
            None => false,
        }
    }
}

impl Engine {
    /// e-TeX's `get_x_or_protected`: like `get_x_token`, but protected macros
    /// are returned unexpanded.
    pub fn get_x_or_protected(&mut self) {
        loop {
            self.get_token();
            if self.cur_cmd <= MAX_COMMAND || self.stop_requested {
                return;
            }
            if self.cur_cmd >= CALL && self.cur_cmd < END_TEMPLATE && self.cur_mac_ref().is_some_and(|m| m.protected) {
                return;
            }
            self.expand();
        }
    }

    /// `repeat get_x_or_protected until cur_cmd<>spacer`.
    pub fn get_nonblank_x_or_protected(&mut self) {
        loop {
            self.get_x_or_protected();
            if self.cur_cmd != SPACER {
                return;
            }
        }
    }
}

impl Engine {
    /// e-TeX's `scan_general_text`: a balanced text after a mandatory left brace,
    /// without expansion.
    pub fn scan_general_text(&mut self) -> Vec<Token> {
        let s = self.scanner_status;
        let w = self.warning_index;
        let saved = std::mem::replace(&mut self.scan_buf, Vec::with_capacity(64));
        self.scanner_status = crate::input::ABSORBING;
        self.warning_index = self.cur_cs;
        self.scan_left_brace();
        let mut unbalance = 1;
        loop {
            self.get_token();
            if self.stop_requested {
                break;
            }
            if self.cur_tok.is_brace() {
                if self.cur_tok.is_left_brace() {
                    unbalance += 1;
                } else {
                    unbalance -= 1;
                    if unbalance == 0 {
                        break;
                    }
                }
            }
            self.scan_buf.push(self.cur_tok);
        }
        let out = std::mem::replace(&mut self.scan_buf, saved);
        self.scanner_status = s;
        self.warning_index = w;
        out
    }

    /// `\showifs` (pdftex.web §1446).
    pub fn show_ifs(&mut self) {
        self.print_nl("");
        self.print_ln();
        if self.cond_stack.is_empty() {
            self.print_nl("### ");
            self.print("no active conditionals");
            return;
        }
        let mut n = self.cond_stack.len();
        let (mut t, mut l, mut m) = (self.cur_if, self.if_line, self.if_limit);
        loop {
            self.print_nl("### level ");
            self.print_int(n as i64);
            self.print(": ");
            self.print_cmd_chr(IF_TEST, t);
            if m == FI_CODE {
                self.print_esc("else");
            }
            self.print_if_line(l);
            n -= 1;
            if n == 0 {
                break;
            }
            let c = self.cond_stack[n];
            t = c.cur_if;
            l = c.if_line;
            m = c.if_limit;
        }
    }
}

// ----------------------------------------------------------------------
// Group display: \showgroups, \tracinggroups (pdftex.web, e-TeX part)

impl Engine {
    /// `print_group`: names a group with its level and starting line.
    pub fn print_group_info(&mut self, e: bool, group: u8, level: i32, line: i32) {
        match group {
            BOTTOM_LEVEL => {
                self.print("bottom level");
                return;
            }
            SIMPLE_GROUP | SEMI_SIMPLE_GROUP => {
                if group == SEMI_SIMPLE_GROUP {
                    self.print("semi ");
                }
                self.print("simple");
            }
            HBOX_GROUP | ADJUSTED_HBOX_GROUP => {
                if group == ADJUSTED_HBOX_GROUP {
                    self.print("adjusted ");
                }
                self.print("hbox");
            }
            VBOX_GROUP => self.print("vbox"),
            VTOP_GROUP => self.print("vtop"),
            ALIGN_GROUP | NO_ALIGN_GROUP => {
                if group == NO_ALIGN_GROUP {
                    self.print("no ");
                }
                self.print("align");
            }
            OUTPUT_GROUP => self.print("output"),
            DISC_GROUP => self.print("disc"),
            INSERT_GROUP => self.print("insert"),
            VCENTER_GROUP => self.print("vcenter"),
            _ => {
                self.print("math");
                match group {
                    MATH_CHOICE_GROUP => self.print(" choice"),
                    MATH_SHIFT_GROUP => self.print(" shift"),
                    MATH_LEFT_GROUP => self.print(" left"),
                    _ => {}
                }
            }
        }
        self.print(" group (level ");
        self.print_int(level as i64);
        self.print_char(b')');
        if line != 0 {
            self.print(if e { " entered at line " } else { " at line " });
            self.print_int(line as i64);
        }
    }

    /// `print_group` for the current group.
    pub fn print_group(&mut self, e: bool) {
        let (g, line) = match self.groups.last() {
            Some(d) => (self.cur_group, d.line),
            None => (BOTTOM_LEVEL, 0),
        };
        let level = self.cur_level as i32 - if e { 0 } else { 1 };
        self.print_group_info(e, g, level.max(0), line);
    }

    /// `group_trace`: the \tracinggroups message. Called with `e=false` just
    /// after a group starts and `e=true` just before it ends; `level` is the
    /// level TeX shows (the outer one).
    pub fn group_trace(&mut self, e: bool, group: u8, level: i32, line: i32) {
        let old = self.begin_diagnostic();
        self.print_char(b'{');
        self.print(if e { "leaving " } else { "entering " });
        self.print_group_info(e, group, level, line);
        self.print_char(b'}');
        self.end_diagnostic(false, old);
    }

    /// e-TeX's `show_save_groups` (\showgroups).
    pub fn show_save_groups(&mut self) {
        // nest[0..=nest_ptr] with cur_list on top
        let mut modes: Vec<i32> = self.nest.iter().map(|l| l.mode).collect();
        modes.push(self.cur_list.mode);
        let mut p: isize = modes.len() as isize - 1;
        let mode_at = |idx: isize| -> i32 {
            if idx >= 0 && (idx as usize) < modes.len() { modes[idx as usize] } else { VMODE }
        };
        let mut a: i32 = 1;
        let mut level = self.cur_level as i32 - 1;
        self.print_nl("");
        self.print_ln();
        let ng = self.groups.len();
        let mut gi = ng; // groups[gi-1] is the group being shown
        loop {
            self.print_nl("### ");
            let (group, line, saved) = if gi == 0 {
                (BOTTOM_LEVEL, 0, Vec::new())
            } else {
                let g = &self.groups[gi - 1];
                (g.code, g.line, g.saved.clone())
            };
            self.print_group_info(true, group, level, line);
            if group == BOTTOM_LEVEL {
                break;
            }
            // saved(-k) for k >= 2
            let sv = |k: usize| -> i32 {
                let n = saved.len();
                if k >= 2 && n + 1 >= k { saved[n + 1 - k] } else { 0 }
            };
            let mut m;
            loop {
                m = mode_at(p);
                if p >= 0 {
                    p -= 1;
                }
                if m != HMODE {
                    break;
                }
            }
            self.print(" (");
            // 0 = found, 1 = found1, 2 = found2, 3 = box context then found1
            let mut s = "";
            let target: u8 = match group {
                SIMPLE_GROUP => {
                    p += 1;
                    2
                }
                HBOX_GROUP | ADJUSTED_HBOX_GROUP => {
                    s = "hbox";
                    3
                }
                VBOX_GROUP => {
                    s = "vbox";
                    3
                }
                VTOP_GROUP => {
                    s = "vtop";
                    3
                }
                ALIGN_GROUP => {
                    if a == 0 {
                        s = if m == -VMODE { "halign" } else { "valign" };
                        a = 1;
                        1
                    } else {
                        if a == 1 {
                            self.print("align entry");
                        } else {
                            self.print_esc("cr");
                        }
                        if p >= a as isize {
                            p -= a as isize;
                        }
                        a = 0;
                        0
                    }
                }
                NO_ALIGN_GROUP => {
                    p += 1;
                    a = -1;
                    self.print_esc("noalign");
                    2
                }
                OUTPUT_GROUP => {
                    self.print_esc("output");
                    0
                }
                MATH_GROUP => 2,
                DISC_GROUP | MATH_CHOICE_GROUP => {
                    self.print_esc(if group == DISC_GROUP { "discretionary" } else { "mathchoice" });
                    for i in 1..=3 {
                        if i <= sv(2) {
                            self.print("{}");
                        }
                    }
                    2
                }
                INSERT_GROUP => {
                    if sv(2) == 255 {
                        self.print_esc("vadjust");
                    } else {
                        self.print_esc("insert");
                        self.print_int(sv(2) as i64);
                    }
                    2
                }
                VCENTER_GROUP => {
                    s = "vcenter";
                    1
                }
                SEMI_SIMPLE_GROUP => {
                    p += 1;
                    self.print_esc("begingroup");
                    0
                }
                MATH_SHIFT_GROUP => {
                    if m == MMODE {
                        self.print("$$");
                    } else if mode_at(p) == MMODE {
                        self.print_cmd_chr(EQ_NO, sv(2) as u32);
                    } else {
                        self.print_char(b'$');
                    }
                    0
                }
                MATH_LEFT_GROUP => {
                    let middle = self.left_group_is_middle((p + 1).max(0) as usize);
                    self.print_esc(if middle { "middle" } else { "left" });
                    0
                }
                _ => 0,
            };
            if target == 3 {
                let mut i = sv(4);
                if i != 0 {
                    if i < BOX_FLAG {
                        let j = if mode_at(p).abs() == VMODE { HMOVE } else { VMOVE };
                        self.print_cmd_chr(j, if i > 0 { 0 } else { 1 });
                        self.print_scaled(i.abs());
                        self.print("pt");
                    } else if i < SHIP_OUT_FLAG {
                        if i >= GLOBAL_BOX_FLAG {
                            self.print_esc("global");
                            i -= GLOBAL_BOX_FLAG - BOX_FLAG;
                        }
                        self.print_esc("setbox");
                        self.print_int((i - BOX_FLAG) as i64);
                        self.print_char(b'=');
                    } else {
                        self.print_cmd_chr(LEADER_SHIP, (i - (LEADER_FLAG - A_LEADERS as i32)) as u32);
                    }
                }
            }
            if target == 1 || target == 3 {
                self.print_esc(s);
                if sv(2) != 0 {
                    self.print_char(b' ');
                    self.print(if sv(3) == EXACTLY as i32 { "to" } else { "spread" });
                    self.print_scaled(sv(2));
                    self.print("pt");
                }
            }
            if target != 0 {
                self.print_char(b'{');
            }
            self.print_char(b')');
            level -= 1;
            gi -= 1;
        }
    }

    /// Whether the math-left group whose list is `nest[q]` was begun by \middle.
    fn left_group_is_middle(&self, q: usize) -> bool {
        let ls = if q < self.nest.len() { &self.nest[q] } else { &self.cur_list };
        match ls.delim_ptr.and_then(|d| ls.list.get(d)) {
            Some(crate::node::Node::Noad(n)) => n.kind != crate::node::LEFT_NOAD,
            _ => false,
        }
    }
}

// ----------------------------------------------------------------------
// e-TeX and pdfTeX `convert` commands (pdftex.web §470ff)

pub const ETEX_REVISION: &str = ".6";
pub const PDFTEX_REVISION: &str = "25";

/// Formats a Unix time as a PDF date in UTC, like pdfTeX's `makepdftime`.
pub fn pdf_date(t: i64) -> String {
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    // civil_from_days (Howard Hinnant)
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
    format!("D:{:04}{:02}{:02}{:02}{:02}{:02}Z", y, m, d, secs / 3600, secs / 60 % 60, secs % 60)
}

fn now_epoch() -> i64 {
    if let Some(s) = std::env::var_os("SOURCE_DATE_EPOCH") {
        if let Ok(v) = s.to_string_lossy().trim().parse::<i64>() {
            return v;
        }
    }
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Engine {
    /// Scans a general text with expansion (pdfTeX's `scan_pdf_ext_toks`)
    /// and returns it as TeX would print it (`tokens_to_string`).
    pub fn scan_pdf_ext_string(&mut self) -> Vec<u8> {
        let save_ss = self.scanner_status;
        let save_wi = self.warning_index;
        let (t, _) = self.scan_toks(false, true);
        self.warning_index = save_wi;
        self.scanner_status = save_ss;
        self.tokens_to_string(&t)
    }

    /// e-TeX's `pseudo_start`: \scantokens.
    pub fn pseudo_start(&mut self) {
        let t = self.scan_general_text();
        let s = self.tokens_to_string(&t);
        let nl = self.eq.int[int::NEW_LINE_CHAR];
        let mut lines = std::collections::VecDeque::new();
        let mut l = 0;
        while l < s.len() {
            let m = l;
            while l < s.len() && s[l] as i32 != nl {
                l += 1;
            }
            let mut line = s[m..l].to_vec();
            while line.last() == Some(&b' ') {
                line.pop();
            }
            lines.push_back(line);
            if l < s.len() {
                l += 1;
            }
        }
        let traced = self.eq.int[int::TRACING_SCAN_TOKENS] > 0;
        if traced {
            if self.term_offset > self.max_print_line - 3 {
                self.print_ln();
            } else if self.term_offset > 0 || self.file_offset > 0 {
                self.print_char(b' ');
            }
            self.print("( ");
            self.open_parens += 1;
        }
        let f = crate::input::FileLevel {
            name: String::new(),
            data: std::rc::Rc::from(&b""[..]),
            next: 0,
            buf: Vec::new(),
            loc: 0,
            state: crate::input::MID_LINE,
            line: 0,
            terminal: false,
            source: 0,
            read: None,
            pseudo: Some(lines),
            traced,
            eof_seen: false,
        };
        self.input.push(crate::input::InputLevel::File(Box::new(f)));
    }

    pub fn tokens_to_string(&mut self, t: &[Token]) -> Vec<u8> {
        self.capture(|e| e.show_token_list(t, usize::MAX / 2))
    }

    /// The file a pdfTeX primitive names (`\pdffilesize` and friends), looked up
    /// as pdfTeX does with `kpse_find_tex`, without
    /// the quotes that may surround parts of the name, as TeX Live's `makecfilename` does
    /// (expl3's `\file_full_name:n`, used by LaTeX's `\IfFileExists`, quotes names).
    fn find_file_bytes(&self, name: &[u8]) -> Option<std::path::PathBuf> {
        let n: Vec<u8> = name.iter().copied().filter(|&b| b != b'"').collect();
        let n = String::from_utf8_lossy(&n).into_owned();
        // Found like an \input file (kpathsea's tex format): `name.tex` first.
        self.finder.find(&n, ".tex", "tex/")
    }

    pub(crate) fn conv_toks_etex(&mut self, c: u32) {
        let out: Vec<u8> = match c {
            ETEX_REVISION_CODE => ETEX_REVISION.as_bytes().to_vec(),
            EXPANDED_CODE => {
                let save_ss = self.scanner_status;
                let save_wi = self.warning_index;
                let (t, _) = self.scan_toks(false, true);
                self.warning_index = save_wi;
                self.scanner_status = save_ss;
                self.ins_list(&t);
                return;
            }
            PDFTEX_REVISION_CODE => PDFTEX_REVISION.as_bytes().to_vec(),
            PDFTEX_BANNER_CODE => format!("This is InstanTeX, Version {}", env!("CARGO_PKG_VERSION")).into_bytes(),
            PDF_FONT_NAME_CODE | PDF_FONT_OBJNUM_CODE | PDF_FONT_SIZE_CODE => {
                self.scan_font_ident();
                let f = self.cur_val as usize;
                if c == PDF_FONT_SIZE_CODE {
                    self.capture(|e| {
                        e.print_scaled(e.fonts[f].size);
                        e.print("pt");
                    })
                } else if c == PDF_FONT_OBJNUM_CODE {
                    let f = self.code_font(f);
                    // pdfTeX's `pdf_init_font`, which reads the font map and encoding.
                    self.font_first_used(f as u16);
                    self.pdf.font_obj(f).to_string().into_bytes()
                } else {
                    // The PDF names a font /F<n> after its number.
                    f.to_string().into_bytes()
                }
            }
            PDF_PAGE_REF_CODE => {
                self.scan_int();
                if self.cur_val <= 0 {
                    self.pdf_error("ext1", "invalid page number");
                }
                self.pdf.page_obj(self.cur_val).to_string().into_bytes()
            }
            PDF_XFORM_NAME_CODE => {
                self.scan_int();
                if !matches!(self.pdf.objs.get(&self.cur_val), Some(crate::pdfext::PdfObj::XForm { .. })) {
                    self.pdf_error("ext1", "cannot find referenced object");
                }
                self.pdf.xobj_names.get(&self.cur_val).copied().unwrap_or(0).to_string().into_bytes()
            }
            LEFT_MARGIN_KERN_CODE | RIGHT_MARGIN_KERN_CODE => {
                self.scan_register_num();
                let left = c == LEFT_MARGIN_KERN_CODE;
                use crate::node::Node;
                let list: Vec<Node> = match self.eq.boxes[self.cur_val as usize].as_deref() {
                    Some(Node::HList(b)) => b.list.clone(),
                    _ => {
                        self.pdf_error("marginkern", "a non-empty hbox expected");
                        Vec::new()
                    }
                };
                // Skip what cannot protrude, and the \leftskip or \rightskip glue.
                let skip_code = if left { crate::eqtb::glue::LEFT_SKIP } else { crate::eqtb::glue::RIGHT_SKIP } as u8 + 1;
                let skip = |n: &&Node| crate::microtype::cp_skipable(n) || matches!(n, Node::Glue { subtype, .. } if *subtype == skip_code);
                let found = if left { list.iter().find(|n| !skip(n)) } else { list.iter().rev().find(|n| !skip(n)) };
                let mut s = match found {
                    Some(Node::MarginKern { width, left: l, .. }) if *l == left => crate::arith::scaled_str(*width).into_bytes(),
                    _ => b"0".to_vec(),
                };
                s.extend_from_slice(b"pt");
                s
            }
            PDF_ESCAPE_STRING_CODE => {
                let s = self.scan_pdf_ext_string();
                let mut o = Vec::new();
                for ch in s {
                    if !(b'!'..=b'~').contains(&ch) {
                        o.extend_from_slice(format!("\\{:03o}", ch).as_bytes());
                    } else {
                        if matches!(ch, b'(' | b')' | b'\\') {
                            o.push(b'\\');
                        }
                        o.push(ch);
                    }
                }
                o
            }
            PDF_ESCAPE_NAME_CODE => {
                let s = self.scan_pdf_ext_string();
                let mut o = Vec::new();
                for ch in s {
                    if ch == 0 {
                        continue;
                    }
                    if !(b'!'..=b'~').contains(&ch) || b"#%()/<>[]{}".contains(&ch) {
                        o.extend_from_slice(format!("#{:02X}", ch).as_bytes());
                    } else {
                        o.push(ch);
                    }
                }
                o
            }
            PDF_ESCAPE_HEX_CODE => {
                let s = self.scan_pdf_ext_string();
                s.iter().flat_map(|b| format!("{:02X}", b).into_bytes()).collect()
            }
            PDF_UNESCAPE_HEX_CODE => {
                let s = self.scan_pdf_ext_string();
                let mut o = Vec::new();
                let mut hi: Option<u8> = None;
                for ch in s {
                    let d = match ch {
                        b'0'..=b'9' => ch - b'0',
                        b'A'..=b'F' => ch - b'A' + 10,
                        b'a'..=b'f' => ch - b'a' + 10,
                        _ => continue,
                    };
                    match hi.take() {
                        None => hi = Some(d),
                        Some(h) => o.push(h * 16 + d),
                    }
                }
                if let Some(h) = hi {
                    o.push(h * 16);
                }
                let toks: Vec<Token> = o.iter().map(|&c| if c == b' ' { crate::token::SPACE_TOKEN } else { Token::Char(OTHER_CHAR, c as u32) }).collect();
                self.ins_list(&toks);
                return;
            }
            PDF_CREATION_DATE_CODE => pdf_date(now_epoch()).into_bytes(),
            PDF_FILE_MOD_DATE_CODE => {
                let s = self.scan_pdf_ext_string();
                match self.find_file_bytes(&s).and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok()) {
                    Some(t) => {
                        let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                        pdf_date(secs).into_bytes()
                    }
                    None => Vec::new(),
                }
            }
            PDF_FILE_SIZE_CODE => {
                let s = self.scan_pdf_ext_string();
                match self.find_file_bytes(&s).and_then(|p| std::fs::metadata(p).ok()) {
                    Some(m) => m.len().to_string().into_bytes(),
                    None => Vec::new(),
                }
            }
            PDF_MDFIVE_SUM_CODE => {
                let file = self.scan_keyword("file");
                let s = self.scan_pdf_ext_string();
                let data = if file {
                    match self.find_file_bytes(&s).and_then(|p| std::fs::read(p).ok()) {
                        Some(d) => Some(d),
                        None => None,
                    }
                } else {
                    Some(s)
                };
                match data {
                    Some(d) => crate::random::md5(&d).iter().flat_map(|b| format!("{:02X}", b).into_bytes()).collect(),
                    None => Vec::new(),
                }
            }
            PDF_FILE_DUMP_CODE => {
                let mut off = 0;
                if self.scan_keyword("offset") {
                    self.scan_int();
                    if self.cur_val < 0 {
                        self.print_err("Bad file offset");
                        self.help(&["A file offset must be between 0 and 2^{31}-1,", "I changed this one to zero."]);
                        self.int_error(self.cur_val);
                        self.cur_val = 0;
                    }
                    off = self.cur_val as usize;
                }
                let mut len = 0;
                if self.scan_keyword("length") {
                    self.scan_int();
                    if self.cur_val < 0 {
                        self.print_err("Bad dump length");
                        self.help(&["A dump length must be between 0 and 2^{31}-1,", "I changed this one to zero."]);
                        self.int_error(self.cur_val);
                        self.cur_val = 0;
                    }
                    len = self.cur_val as usize;
                }
                let s = self.scan_pdf_ext_string();
                match self.find_file_bytes(&s).and_then(|p| std::fs::read(p).ok()) {
                    Some(d) if off < d.len() => d[off..(off + len).min(d.len())].iter().flat_map(|b| format!("{:02X}", b).into_bytes()).collect(),
                    _ => Vec::new(),
                }
            }
            PDF_MATCH_CODE => {
                let icase = self.scan_keyword("icase");
                let mut sub = -1;
                if self.scan_keyword("subcount") {
                    self.scan_int();
                    sub = self.cur_val;
                }
                let save_cs = self.cur_cs;
                let pat = self.scan_pdf_ext_string();
                self.cur_cs = save_cs;
                let s = self.scan_pdf_ext_string();
                // pdfTeX's `matchstrings` (TRE, POSIX extended syntax).
                match crate::regex::Regex::new(&pat, icase) {
                    Err(msg) => {
                        self.pdf.last_match.clear();
                        self.pdf_warning("\\pdfmatch", &msg, true, true);
                        b"-1".to_vec()
                    }
                    Ok(re) => match re.find(&s) {
                        Some(caps) => {
                            let n = if sub > 0 { (sub as usize).min(caps.len()) } else { caps.len() };
                            self.pdf.last_match = caps[..n].iter().map(|c| c.map(|(a, b)| (a, s[a..b].to_vec()))).collect();
                            b"1".to_vec()
                        }
                        None => {
                            self.pdf.last_match.clear();
                            b"0".to_vec()
                        }
                    },
                }
            }
            PDF_LAST_MATCH_CODE => {
                self.scan_int();
                if self.cur_val < 0 {
                    self.print_err("Bad match number");
                    self.help(&["Since I expected zero or a positive number,", "I changed this one to zero."]);
                    self.int_error(self.cur_val);
                    self.cur_val = 0;
                }
                match self.pdf.last_match.get(self.cur_val as usize) {
                    Some(Some((pos, text))) => {
                        let mut v = format!("{pos}->").into_bytes();
                        v.extend_from_slice(text);
                        v
                    }
                    _ => b"-1->".to_vec(),
                }
            }
            PDF_STRCMP_CODE => {
                let save_cs = self.cur_cs;
                let a = self.scan_pdf_ext_string();
                self.cur_cs = save_cs;
                let b = self.scan_pdf_ext_string();
                let r = match a.cmp(&b) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                };
                r.to_string().into_bytes()
            }
            PDF_COLORSTACK_INIT_CODE => {
                let page = self.scan_keyword("page");
                let mode = if self.scan_keyword("direct") {
                    crate::node::DIRECT_ALWAYS
                } else if self.scan_keyword("page") {
                    crate::node::DIRECT_PAGE
                } else {
                    crate::node::SET_ORIGIN
                };
                let s = self.scan_pdf_ext_string();
                let mut n = self.new_color_stack(page, mode, s);
                if n < 0 {
                    self.print_err("Too many color stacks");
                    self.help(&["The number of color stacks is limited to 32768.", "I'll use the default color stack 0 here."]);
                    self.error();
                    n = 0;
                }
                n.to_string().into_bytes()
            }
            UNIFORM_DEVIATE_CODE => {
                self.scan_int();
                self.randoms.unif_rand(self.cur_val).to_string().into_bytes()
            }
            NORMAL_DEVIATE_CODE => self.randoms.norm_rand().to_string().into_bytes(),
            PDF_INSERT_HT_CODE => {
                self.scan_register_num();
                let h = self.page_ins_height(self.cur_val as u16);
                self.capture(|e| {
                    e.print_scaled(h);
                    e.print("pt");
                })
            }
            PDF_XIMAGE_BBOX_CODE => {
                self.scan_int();
                let n = self.cur_val;
                let bbox = match self.pdf.objs.get(&n) {
                    Some(crate::pdfext::PdfObj::XImage(im)) => Some(im.bbox),
                    _ => None,
                };
                let Some(bbox) = bbox else {
                    self.pdf_error("pdfximagebbox", "invalid image");
                    return;
                };
                self.scan_int();
                if !(1..=4).contains(&self.cur_val) {
                    self.pdf_error("pdfximagebbox", "invalid parameter");
                    return;
                }
                let v = bbox[self.cur_val as usize - 1];
                self.capture(|e| {
                    e.print_scaled(v);
                    e.print("pt");
                })
            }
            _ => Vec::new(),
        };
        let toks = Engine::str_toks(&out);
        self.ins_list(&toks);
    }
}

impl Engine {
    /// The height of insertion class `n` on the current page (\pdfinsertht).
    fn page_ins_height(&self, n: u16) -> crate::arith::Scaled {
        self.page.ins.iter().find(|r| r.n == n).map(|r| r.height).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::FileFinder;

    fn run_etex(src: &[u8]) -> Engine {
        let mut e = Engine::new(FileFinder::default());
        e.echo_terminal = false;
        enter_extended_mode(&mut e);
        e.push_terminal(src);
        e.main_control();
        e
    }

    #[test]
    fn show_groups_nested_simple_in_vmode() {
        let e = run_etex(br"\catcode`\{=1 \catcode`\}=2 \tracingonline1 \scrollmode {{\showgroups}}\end");
        let log = String::from_utf8_lossy(&e.log);
        assert!(log.contains("### simple group (level 2)"), "log was: {log}");
        assert!(log.contains("### simple group (level 1)"), "log was: {log}");
        assert!(log.contains("### bottom level"), "log was: {log}");
    }

    #[test]
    fn parshapedimen_max_int_no_overflow() {
        let e = run_etex(
            br"\scrollmode \parshape 2 10pt 200pt 30pt 180pt \parindent=\parshapedimen 2147483647 \hsize=\parshapedimen 2147483646 \end",
        );
        assert_eq!(e.eq.dimen[dimen::PAR_INDENT], 30 * 65536);
        assert_eq!(e.eq.dimen[dimen::HSIZE], 180 * 65536);
    }
}


