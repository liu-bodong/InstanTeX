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
    e.primitive("protected", PREFIX, 8);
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
            // \pdflastobj and friends: no objects, images, annotations or positions yet.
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
                            v = (v + q as i32) / 2;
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
fn fract(x: i32, n: i32, d: i32, max_answer: i32, err: &mut bool) -> i32 {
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
            if self.cur_cmd >= CALL && self.cur_cmd < END_TEMPLATE && self.cur_mac.as_ref().is_some_and(|m| m.protected) {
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
        let saved = std::mem::take(&mut self.scan_buf);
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
        let mut p = modes.len() - 1;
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
                m = modes[p];
                if p > 0 {
                    p -= 1;
                } else {
                    m = VMODE;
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
                        if p as i32 >= a {
                            p = (p as i32 - a) as usize;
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
                    } else if modes[p] == MMODE {
                        self.print_cmd_chr(EQ_NO, sv(2) as u32);
                    } else {
                        self.print_char(b'$');
                    }
                    0
                }
                MATH_LEFT_GROUP => {
                    let middle = self.left_group_is_middle(p + 1);
                    self.print_esc(if middle { "middle" } else { "left" });
                    0
                }
                _ => 0,
            };
            if target == 3 {
                let mut i = sv(4);
                if i != 0 {
                    if i < BOX_FLAG {
                        let j = if modes[p].abs() == VMODE { HMOVE } else { VMOVE };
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
    fn left_group_is_middle(&self, _q: usize) -> bool {
        false
    }
}
