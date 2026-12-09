//! Scanning numbers, dimensions, glue, token lists (tex.web §402–§486).

use crate::arith::*;
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{self, int};
use crate::input::*;
use crate::node::{Glue, Node, MU_GLUE};
use crate::token::*;

pub const INFINITY: i32 = 0o17777777777;
pub const DEFAULT_RULE: Scaled = 26214;

const fn other(c: u8) -> Token {
    Token::Char(OTHER_CHAR, c as u32)
}

impl Engine {
    pub fn back_error(&mut self) {
        self.back_input();
        self.error();
    }

    pub fn scan_left_brace(&mut self) {
        loop {
            self.get_x_token();
            if self.cur_cmd != SPACER && self.cur_cmd != RELAX {
                break;
            }
        }
        if self.cur_cmd != LEFT_BRACE {
            self.print_err("Missing { inserted");
            self.help(&[r#"A left brace was mandatory here, so I've put one in."#, r#"You might want to delete and/or insert some corrections"#, r#"so that I will find a matching right brace soon."#, r#"(If you're confused by all this, try typing `I}' now.)"#]);
            self.back_error();
            self.cur_tok = Token::Char(LEFT_BRACE, b'{' as u32);
            self.cur_cmd = LEFT_BRACE;
            self.cur_chr = b'{' as u32;
            self.align_state += 1;
        }
    }

    pub fn scan_optional_equals(&mut self) {
        self.get_nonblank_noncall();
        if self.cur_tok != other(b'=') {
            self.back_input();
        }
    }

    pub fn scan_keyword(&mut self, s: &str) -> bool {
        let s = s.as_bytes();
        let mut backup: Vec<Token> = Vec::new();
        let mut k = 0;
        while k < s.len() {
            self.get_x_token();
            if self.stop_requested {
                return false;
            }
            if self.cur_cs == 0 && (self.cur_chr == s[k] as u32 || self.cur_chr + 32 == s[k] as u32 && s[k].is_ascii_lowercase()) {
                backup.push(self.cur_tok);
                k += 1;
            } else if self.cur_cmd != SPACER || !backup.is_empty() {
                self.back_input();
                if !backup.is_empty() {
                    self.back_list(&backup);
                }
                return false;
            }
        }
        true
    }

    pub fn mu_error(&mut self) {
        self.print_err("Incompatible glue units");
        self.help(&[r#"I'm going to assume that 1mu=1pt when they're mixed."#]);
        self.error();
    }

    pub(crate) fn scan_optional_space(&mut self) {
        self.get_x_token();
        if self.cur_cmd != SPACER {
            self.back_input();
        }
    }

    fn get_nonblank_nonsign(&mut self) -> bool {
        let mut negative = false;
        loop {
            self.get_nonblank_noncall();
            if self.cur_tok == other(b'-') {
                negative = !negative;
                self.cur_tok = other(b'+');
            }
            if self.cur_tok != other(b'+') {
                break;
            }
        }
        negative
    }

    /// TeX's `scan_int` (§440).
    pub fn scan_int(&mut self) {
        self.radix = 0;
        let mut ok_so_far = true;
        let negative = self.get_nonblank_nonsign();
        while self.frozen_primitive != 0 && self.cur_tok == Token::Cs(self.frozen_primitive) {
            self.reset_cur_tok_for_prim();
        }
        if self.cur_tok == other(b'`') {
            self.get_token();
            let v: u32 = match self.cur_tok {
                Token::Char(c, ch) => {
                    if c == RIGHT_BRACE {
                        self.align_state += 1;
                    } else if c == LEFT_BRACE {
                        self.align_state -= 1;
                    }
                    ch
                }
                Token::Cs(p) => {
                    if p < SINGLE_BASE {
                        p - ACTIVE_BASE
                    } else {
                        p - SINGLE_BASE
                    }
                }
            };
            self.cur_val = v as i32;
            if v > 255 {
                self.print_err("Improper alphabetic constant");
                self.help(&[r#"A one-character control sequence belongs after a ` mark."#, r#"So I'm essentially inserting \0 here."#]);
                self.cur_val = b'0' as i32;
                self.back_error();
            } else {
                self.scan_optional_space();
            }
        } else if self.cur_cmd >= MIN_INTERNAL && self.cur_cmd <= MAX_INTERNAL {
            self.scan_something_internal(INT_VAL, false);
        } else {
            self.radix = 10;
            let mut m: i32 = 214748364;
            if self.cur_tok == other(b'\'') {
                self.radix = 8;
                m = 0o2000000000;
                self.get_x_token();
            } else if self.cur_tok == other(b'"') {
                self.radix = 16;
                m = 0o1000000000;
                self.get_x_token();
            }
            let mut vacuous = true;
            self.cur_val = 0;
            loop {
                let d: i32 = match self.cur_tok {
                    Token::Char(OTHER_CHAR, c) if (b'0' as u32..=b'9' as u32).contains(&c) && (c - b'0' as u32) < self.radix as u32 => (c - b'0' as u32) as i32,
                    Token::Char(LETTER, c) | Token::Char(OTHER_CHAR, c) if self.radix == 16 && (b'A' as u32..=b'F' as u32).contains(&c) => (c - b'A' as u32 + 10) as i32,
                    _ => break,
                };
                vacuous = false;
                if self.cur_val >= m && (self.cur_val > m || d > 7 || self.radix != 10) {
                    if ok_so_far {
                        self.print_err("Number too big");
                        self.help(&[r#"I can only go up to 2147483647='17777777777="7FFFFFFF,"#, r#"so I'm using that number instead of yours."#]);
                        self.error();
                        self.cur_val = INFINITY;
                        ok_so_far = false;
                    }
                } else {
                    self.cur_val = self.cur_val * self.radix + d;
                }
                self.get_x_token();
            }
            if vacuous {
                self.print_err("Missing number, treated as zero");
                self.help(&[r#"A number should have been here; I inserted `0'."#, r#"(If you can't figure out why I needed to see a number,"#, r#"look up `weird error' in the index to The TeXbook.)"#]);
                self.back_error();
            } else if self.cur_cmd != SPACER {
                self.back_input();
            }
        }
        if negative {
            self.cur_val = -self.cur_val;
        }
    }

    /// TeX's `scan_something_internal` (§413). Results go to `cur_val`
    /// (`cur_glue` for glue, `cur_toks` for token lists).
    pub fn scan_something_internal(&mut self, level: u8, negative: bool) {
        while self.cur_cmd == IGNORE_SPACES && self.cur_chr == 1 {
            self.reset_cur_tok_for_prim();
        }
        let m = self.cur_chr;
        match self.cur_cmd {
            DEF_CODE => {
                self.scan_char_num();
                let c = self.cur_val as usize;
                self.cur_val = self.eq.codes[m as usize][c];
                self.cur_val_level = INT_VAL;
            }
            TOKS_REGISTER | ASSIGN_TOKS | DEF_FAMILY | SET_FONT | DEF_FONT => {
                if level != TOK_VAL {
                    self.print_err("Missing number, treated as zero");
                    self.help(&[r#"A number should have been here; I inserted `0'."#, r#"(If you can't figure out why I needed to see a number,"#, r#"look up `weird error' in the index to The TeXbook.)"#]);
                    self.back_error();
                    self.cur_val = 0;
                    self.cur_val_level = DIMEN_VAL;
                } else if self.cur_cmd <= ASSIGN_TOKS {
                    let idx = if self.cur_cmd < ASSIGN_TOKS {
                        self.scan_register_num();
                        eqtb::TOKS_BASE + self.cur_val as usize
                    } else {
                        m as usize
                    };
                    self.cur_toks = self.eq.toks[idx].clone();
                    self.cur_val_level = TOK_VAL;
                } else {
                    self.back_input();
                    self.scan_font_ident();
                    self.cur_val_level = IDENT_VAL;
                }
            }
            ASSIGN_INT => {
                self.cur_val = self.eq.int[m as usize];
                self.cur_val_level = INT_VAL;
            }
            ASSIGN_DIMEN => {
                self.cur_val = self.eq.dimen[m as usize];
                self.cur_val_level = DIMEN_VAL;
            }
            ASSIGN_GLUE => {
                self.cur_glue = self.eq.glue[m as usize];
                self.cur_val_level = GLUE_VAL;
            }
            ASSIGN_MU_GLUE => {
                self.cur_glue = self.eq.glue[m as usize];
                self.cur_val_level = MU_VAL;
            }
            SET_AUX => {
                if self.mode().abs() != m as i32 {
                    self.print_err("Improper ");
                    self.help(&[r#"You can refer to \spacefactor only in horizontal mode;"#, r#"you can refer to \prevdepth only in vertical mode; and"#, r#"neither of these is meaningful inside \write. So"#, r#"I'm forgetting what you said and using zero instead."#]);
                    self.print_cmd_chr(SET_AUX, m);
                    self.error();
                    self.cur_val = 0;
                    self.cur_val_level = if level != TOK_VAL { DIMEN_VAL } else { INT_VAL };
                } else if m as i32 == VMODE {
                    self.cur_val = self.cur_list.prev_depth;
                    self.cur_val_level = DIMEN_VAL;
                } else {
                    self.cur_val = self.cur_list.space_factor;
                    self.cur_val_level = INT_VAL;
                }
            }
            SET_PREV_GRAF => {
                if self.mode() == 0 {
                    self.cur_val = 0;
                } else {
                    let mut pg = self.cur_list.prev_graf;
                    if self.cur_list.mode.abs() != VMODE {
                        for l in self.nest.iter().rev() {
                            if l.mode.abs() == VMODE {
                                pg = l.prev_graf;
                                break;
                            }
                        }
                    }
                    self.cur_val = pg;
                }
                self.cur_val_level = INT_VAL;
            }
            SET_PAGE_INT => {
                self.cur_val = match m {
                    0 => self.dead_cycles,
                    2 => self.interaction as i32,
                    _ => self.insert_penalties,
                };
                self.cur_val_level = INT_VAL;
            }
            SET_PAGE_DIMEN => {
                self.cur_val = if self.page.contents == crate::page::EMPTY && !self.output_active {
                    if m == 0 {
                        MAX_DIMEN
                    } else {
                        0
                    }
                } else {
                    self.page.so_far[m as usize]
                };
                self.cur_val_level = DIMEN_VAL;
            }
            SET_SHAPE if m > 0 => {
                // e-TeX: fetch a penalties array element
                self.scan_int();
                self.cur_val = match &self.eq.etex_pens[m as usize - 1] {
                    Some(q) if self.cur_val >= 0 => q[self.cur_val.min(q[0]) as usize],
                    _ => 0,
                };
                self.cur_val_level = INT_VAL;
            }
            SET_SHAPE => {
                self.cur_val = self.eq.par_shape.as_ref().map_or(0, |s| s.len() as i32);
                self.cur_val_level = INT_VAL;
            }
            SET_BOX_DIMEN => {
                self.scan_register_num();
                self.cur_val = match self.eq.boxes[self.cur_val as usize].as_deref().and_then(|b| b.as_box()) {
                    None => 0,
                    Some(b) => match m {
                        1 => b.width,
                        2 => b.depth,
                        _ => b.height,
                    },
                };
                self.cur_val_level = DIMEN_VAL;
            }
            CHAR_GIVEN | MATH_GIVEN => {
                self.cur_val = self.cur_chr as i32;
                self.cur_val_level = INT_VAL;
            }
            ASSIGN_FONT_DIMEN => {
                self.cur_val = match self.find_font_dimen(false) {
                    Some((f, n)) => self.fonts[f].params[n],
                    None => 0,
                };
                self.cur_val_level = DIMEN_VAL;
            }
            ASSIGN_FONT_INT => {
                self.scan_font_ident();
                let f = self.cur_val as usize;
                self.cur_val = match m {
                    0 => self.fonts[f].hyphen_char,
                    1 => self.fonts[f].skew_char,
                    6 => self.fonts[f].test_no_ligatures(),
                    _ => {
                        self.scan_char_num();
                        let c = self.cur_val as usize;
                        match crate::tfm::Font::pdf_code_index(m) {
                            Some(k) => self.pdf_code(f, k, c as u16),
                            None => self.fonts[f].get_tag_code(c as u16),
                        }
                    }
                };
                self.cur_val_level = INT_VAL;
            }
            REGISTER => {
                self.scan_register_num();
                let n = self.cur_val as usize;
                match m {
                    REG_INT => self.cur_val = self.eq.int[eqtb::COUNT_BASE + n],
                    REG_DIMEN => self.cur_val = self.eq.dimen[eqtb::SCALED_BASE + n],
                    REG_GLUE => self.cur_glue = self.eq.glue[eqtb::SKIP_BASE + n],
                    _ => self.cur_glue = self.eq.glue[eqtb::MU_SKIP_BASE + n],
                }
                self.cur_val_level = m as u8;
            }
            LAST_ITEM => {
                if m >= INPUT_LINE_NO_CODE {
                    if m >= ETEX_GLUE {
                        self.fetch_etex_glue_item(m);
                    } else if m >= ETEX_DIM {
                        self.cur_val = self.fetch_etex_dimen(m);
                        self.cur_val_level = DIMEN_VAL;
                    } else {
                        self.cur_val = match m {
                            INPUT_LINE_NO_CODE => self.line(),
                            BADNESS_CODE => self.last_badness,
                            _ => self.fetch_etex_int(m),
                        };
                        self.cur_val_level = INT_VAL;
                    }
                } else {
                    self.cur_val = 0;
                    self.cur_glue = Glue::ZERO;
                    let tail = self.cur_list.list.last();
                    if m == LAST_NODE_TYPE_CODE {
                        self.cur_val_level = INT_VAL;
                        if tail.is_none() || self.mode() == 0 {
                            self.cur_val = -1;
                        }
                    } else {
                        self.cur_val_level = m as u8;
                    }
                    if let Some(t) = tail {
                        if self.mode() != 0 {
                            match (m, t) {
                                (0, Node::Penalty(p)) => self.cur_val = *p,
                                (1, Node::Kern { width, .. }) => self.cur_val = *width,
                                (2, Node::Glue { glue, subtype, .. }) => {
                                    self.cur_glue = *glue;
                                    if *subtype == MU_GLUE {
                                        self.cur_val_level = MU_VAL;
                                    }
                                }
                                (LAST_NODE_TYPE_CODE, t) => {
                                    if let Some(ty) = t.tex_type() {
                                        self.cur_val = if ty <= 13 { ty as i32 + 1 } else { 15 };
                                    }
                                }
                                _ => {}
                            }
                        }
                    } else if self.mode() == VMODE && self.nest.is_empty() {
                        match m {
                            0 => self.cur_val = self.page.last_penalty,
                            1 => self.cur_val = self.page.last_kern,
                            LAST_NODE_TYPE_CODE => self.cur_val = self.page.last_node_type,
                            _ => {
                                if let Some(g) = self.page.last_glue {
                                    self.cur_glue = g;
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                self.print_err("You can't use `");
                self.help(&[r#"I'm forgetting what you said and using zero instead."#]);
                self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                self.print("' after ");
                self.print_esc("the");
                self.error();
                self.cur_val = 0;
                self.cur_val_level = if level != TOK_VAL { DIMEN_VAL } else { INT_VAL };
            }
        }
        while self.cur_val_level > level {
            if self.cur_val_level == GLUE_VAL {
                self.cur_val = self.cur_glue.width;
            } else if self.cur_val_level == MU_VAL {
                self.mu_error();
            }
            self.cur_val_level -= 1;
        }
        if negative {
            if self.cur_val_level >= GLUE_VAL {
                let g = &mut self.cur_glue;
                g.width = -g.width;
                g.stretch = -g.stretch;
                g.shrink = -g.shrink;
                g.own_spec = true;
            } else {
                self.cur_val = -self.cur_val;
            }
        }
    }

    pub fn scan_normal_dimen(&mut self) {
        self.scan_dimen(false, false, false);
    }

    /// TeX's `scan_dimen` (§448).
    pub fn scan_dimen(&mut self, mu: bool, inf: bool, shortcut: bool) {
        let mut f: i32 = 0;
        self.arith_error = false;
        self.cur_order = 0;
        let mut negative = false;
        'attach_sign: {
            if !shortcut {
                negative = self.get_nonblank_nonsign();
                if self.cur_cmd >= MIN_INTERNAL && self.cur_cmd <= MAX_INTERNAL {
                    if mu {
                        self.scan_something_internal(MU_VAL, false);
                        if self.cur_val_level >= GLUE_VAL {
                            self.cur_val = self.cur_glue.width;
                        }
                        if self.cur_val_level == MU_VAL {
                            break 'attach_sign;
                        }
                        if self.cur_val_level != INT_VAL {
                            self.mu_error();
                        }
                    } else {
                        self.scan_something_internal(DIMEN_VAL, false);
                        if self.cur_val_level == DIMEN_VAL {
                            break 'attach_sign;
                        }
                    }
                } else {
                    self.back_input();
                    if self.cur_tok == other(b',') {
                        self.cur_tok = other(b'.');
                    }
                    if self.cur_tok != other(b'.') {
                        self.scan_int();
                    } else {
                        self.radix = 10;
                        self.cur_val = 0;
                    }
                    if self.cur_tok == other(b',') {
                        self.cur_tok = other(b'.');
                    }
                    if self.radix == 10 && self.cur_tok == other(b'.') {
                        // §452: scan decimal fraction
                        let mut digits: Vec<u8> = Vec::new();
                        self.get_token();
                        loop {
                            self.get_x_token();
                            match self.cur_tok {
                                Token::Char(OTHER_CHAR, c) if (b'0' as u32..=b'9' as u32).contains(&c) => {
                                    if digits.len() < 17 {
                                        digits.push((c - b'0' as u32) as u8);
                                    }
                                }
                                _ => break,
                            }
                        }
                        f = round_decimals(&digits);
                        if self.cur_cmd != SPACER {
                            self.back_input();
                        }
                    }
                }
            }
            if self.cur_val < 0 {
                negative = !negative;
                self.cur_val = -self.cur_val;
            }
            // §453: scan units
            'attach_fraction: {
                if inf && self.scan_keyword("fil") {
                    self.cur_order = crate::node::FIL;
                    while self.scan_keyword("l") {
                        if self.cur_order == crate::node::FILLL {
                            self.print_err("Illegal unit of measure (");
                            self.help(&[r#"I dddon't go any higher than filll."#]);
                            self.print("replaced by filll)");
                            self.error();
                        } else {
                            self.cur_order += 1;
                        }
                    }
                    break 'attach_fraction;
                }
                // §455: units that are internal dimensions
                let save_cur_val = self.cur_val;
                self.get_nonblank_noncall();
                let v: Option<Scaled> = if self.cur_cmd < MIN_INTERNAL || self.cur_cmd > MAX_INTERNAL {
                    self.back_input();
                    if mu {
                        None
                    } else if self.scan_keyword("em") {
                        let v = self.fonts[self.eq.cur_font].param(6);
                        self.scan_optional_space();
                        Some(v)
                    } else if self.scan_keyword("ex") {
                        let v = self.fonts[self.eq.cur_font].param(5);
                        self.scan_optional_space();
                        Some(v)
                    } else if self.etex && self.scan_keyword("px") {
                        // pdfTeX's unit \pdfpxdimen
                        let v = self.eq.dimen[crate::eqtb::dimen::PDF_PX_DIMEN];
                        self.scan_optional_space();
                        Some(v)
                    } else {
                        None
                    }
                } else {
                    if mu {
                        self.scan_something_internal(MU_VAL, false);
                        if self.cur_val_level >= GLUE_VAL {
                            self.cur_val = self.cur_glue.width;
                        }
                        if self.cur_val_level != MU_VAL {
                            self.mu_error();
                        }
                    } else {
                        self.scan_something_internal(DIMEN_VAL, false);
                    }
                    Some(self.cur_val)
                };
                if let Some(v) = v {
                    let mut e = false;
                    let frac = xn_over_d(v, f, 0o200000, &mut e).0;
                    self.cur_val = nx_plus_y(save_cur_val, v, frac, &mut self.arith_error);
                    if e {
                        self.arith_error = true;
                    }
                    break 'attach_sign;
                }
                if mu {
                    if !self.scan_keyword("mu") {
                        self.print_err("Illegal unit of measure (");
                        self.help(&[r#"The unit of measurement in math glue must be mu."#, r#"To recover gracefully from this error, it's best to"#, r#"delete the erroneous units; e.g., type `2' to delete"#, r#"two letters. (See Chapter 27 of The TeXbook.)"#]);
                        self.print("mu inserted)");
                        self.error();
                    }
                    break 'attach_fraction;
                }
                if self.scan_keyword("true") {
                    self.prepare_mag();
                    let mag = self.eq.int[int::MAG];
                    if mag != 1000 {
                        let mut e = false;
                        let (q, r) = xn_over_d(self.cur_val, 1000, mag, &mut e);
                        self.cur_val = q;
                        f = ((1000i64 * f as i64 + 0o200000i64 * r as i64) / mag as i64) as i32;
                        self.cur_val += f / 0o200000;
                        f %= 0o200000;
                    }
                }
                if self.scan_keyword("pt") {
                    break 'attach_fraction;
                }
                let conv: Option<(i32, i32)> = if self.scan_keyword("in") {
                    Some((7227, 100))
                } else if self.scan_keyword("pc") {
                    Some((12, 1))
                } else if self.scan_keyword("cm") {
                    Some((7227, 254))
                } else if self.scan_keyword("mm") {
                    Some((7227, 2540))
                } else if self.scan_keyword("bp") {
                    Some((7227, 7200))
                } else if self.scan_keyword("dd") {
                    Some((1238, 1157))
                } else if self.scan_keyword("cc") {
                    Some((14856, 1157))
                } else if self.etex && self.scan_keyword("nd") {
                    Some((685, 642))
                } else if self.etex && self.scan_keyword("nc") {
                    Some((1370, 107))
                } else if self.scan_keyword("sp") {
                    // done: no fraction
                    self.scan_optional_space();
                    break 'attach_sign;
                } else {
                    self.print_err("Illegal unit of measure (");
                    let units = if self.etex { "cm, mm, dd, cc, nd, nc, bp, or sp; but yours is a new one!" } else { "cm, mm, dd, cc, bp, or sp; but yours is a new one!" };
                    self.help(&[r#"Dimensions can be in units of em, ex, in, pt, pc,"#, units, r#"I'll assume that you meant to say pt, for printer's points."#, r#"To recover gracefully from this error, it's best to"#, r#"delete the erroneous units; e.g., type `2' to delete"#, r#"two letters. (See Chapter 27 of The TeXbook.)"#]);
                    self.print("pt inserted)");
                    self.error();
                    None
                };
                if let Some((num, denom)) = conv {
                    let mut e = false;
                    let (q, r) = xn_over_d(self.cur_val, num, denom, &mut e);
                    if e {
                        self.arith_error = true;
                    }
                    self.cur_val = q;
                    f = ((num as i64 * f as i64 + 0o200000i64 * r as i64) / denom as i64) as i32;
                    self.cur_val += f / 0o200000;
                    f %= 0o200000;
                }
            }
            // attach_fraction:
            if self.cur_val >= 0o40000 {
                self.arith_error = true;
            } else {
                self.cur_val = self.cur_val * UNITY + f;
            }
            self.scan_optional_space();
        }
        // attach_sign:
        if self.arith_error || self.cur_val.unsigned_abs() >= 0o10000000000 {
            self.print_err("Dimension too large");
            self.help(&[r#"I can't work with sizes bigger than about 19 feet."#, r#"Continue and I'll use the largest value I can."#]);
            self.error();
            self.cur_val = MAX_DIMEN;
            self.arith_error = false;
        }
        if negative {
            self.cur_val = -self.cur_val;
        }
    }

    pub fn prepare_mag(&mut self) {
        let mag = self.eq.int[int::MAG];
        if self.mag_set > 0 && mag != self.mag_set {
            self.print_err("Incompatible magnification (");
            self.help(&[r#"I can handle only one magnification ratio per job. So I've"#, r#"reverted to the magnification you used earlier on this run."#]);
            self.print_int(mag as i64);
            self.print(");");
            self.print_nl(" the previous value will be retained");
            self.error();
            self.eq.int[int::MAG] = self.mag_set;
        }
        let mag = self.eq.int[int::MAG];
        if mag <= 0 || mag > 32768 {
            self.print_err("Illegal magnification has been changed to 1000");
            self.help(&[r#"The magnification ratio must be between 1 and 32768."#]);
            self.error();
            self.eq.int[int::MAG] = 1000;
        }
        self.mag_set = self.eq.int[int::MAG];
    }

    /// TeX's `scan_glue` (§461); the result is in `cur_glue`.
    pub fn scan_glue(&mut self, level: u8) {
        let mu = level == MU_VAL;
        let negative = self.get_nonblank_nonsign();
        if self.cur_cmd >= MIN_INTERNAL && self.cur_cmd <= MAX_INTERNAL {
            self.scan_something_internal(level, negative);
            if self.cur_val_level >= GLUE_VAL {
                if self.cur_val_level != level {
                    self.mu_error();
                }
                return;
            }
            if self.cur_val_level == INT_VAL {
                self.scan_dimen(mu, false, true);
            } else if level == MU_VAL {
                self.mu_error();
            }
        } else {
            self.back_input();
            self.scan_dimen(mu, false, false);
            if negative {
                self.cur_val = -self.cur_val;
            }
        }
        let mut q = Glue { width: self.cur_val, own_spec: true, ..Glue::ZERO };
        if self.scan_keyword("plus") {
            self.scan_dimen(mu, true, false);
            q.stretch = self.cur_val;
            q.stretch_order = self.cur_order;
        }
        if self.scan_keyword("minus") {
            self.scan_dimen(mu, true, false);
            q.shrink = self.cur_val;
            q.shrink_order = self.cur_order;
        }
        self.cur_glue = q;
        self.cur_val_level = level;
    }

    fn scan_limited_int(&mut self, max: i32, msg: &str) {
        self.scan_int();
        if self.cur_val < 0 || self.cur_val > max {
            self.print_err(msg);
            let h: &[&str] = match msg {
                "Bad register code" if max > 255 => &["A register number must be between 0 and 32767.", "I changed this one to zero."],
                "Bad register code" => &["A register number must be between 0 and 255.", "I changed this one to zero."],
                "Bad character code" => &["A character number must be between 0 and 255.", "I changed this one to zero."],
                "Bad mathchar" => &["A mathchar number must be between 0 and 32767.", "I changed this one to zero."],
                "Bad delimiter code" => &["A numeric delimiter code must be between 0 and 2^{27}-1.", "I changed this one to zero."],
                _ => &["Since I expected to read a number between 0 and 15,", "I changed this one to zero."],
            };
            self.help(h);
            self.print(" (");
            self.print_int(self.cur_val as i64);
            self.print(")");
            self.error();
            self.cur_val = 0;
        }
    }

    pub fn scan_eight_bit_int(&mut self) {
        self.scan_limited_int(255, "Bad register code");
    }
    pub fn scan_register_num(&mut self) {
        let max = if self.etex { eqtb::NUM_REGS as i32 - 1 } else { 255 };
        self.scan_limited_int(max, "Bad register code");
    }
    pub fn scan_char_num(&mut self) {
        self.scan_limited_int(255, "Bad character code");
    }
    pub fn scan_four_bit_int(&mut self) {
        self.scan_limited_int(15, "Bad number");
    }
    pub fn scan_fifteen_bit_int(&mut self) {
        self.scan_limited_int(0o77777, "Bad mathchar");
    }
    pub fn scan_twenty_seven_bit_int(&mut self) {
        self.scan_limited_int(0o777777777, "Bad delimiter code");
    }

    /// TeX's `scan_font_ident` (§577); the font number goes to `cur_val`.
    pub fn scan_font_ident(&mut self) {
        self.get_nonblank_noncall();
        let f = if self.cur_cmd == DEF_FONT {
            self.eq.cur_font
        } else if self.cur_cmd == SET_FONT {
            self.cur_chr as usize
        } else if self.cur_cmd == DEF_FAMILY {
            let m = self.cur_chr as usize;
            self.scan_four_bit_int();
            self.eq.fam[m + self.cur_val as usize]
        } else {
            self.print_err("Missing font identifier");
            self.help(&[r#"I was looking for a control sequence whose"#, r#"current meaning has been defined by \font."#]);
            self.back_error();
            0
        };
        self.cur_val = f as i32;
    }

    /// TeX's `find_font_dimen` (§578): returns (font, parameter number).
    pub fn find_font_dimen(&mut self, writing: bool) -> Option<(usize, usize)> {
        self.scan_int();
        let n = self.cur_val;
        self.scan_font_ident();
        let f = self.cur_val as usize;
        let _ = writing;
        let np = self.fonts[f].params.len() as i32 - 1;
        let ok = if n <= 0 {
            false
        } else if n > np {
            if f == self.fonts.len() - 1 && f != 0 {
                self.fonts[f].params.resize(n as usize + 1, 0);
                true
            } else {
                false
            }
        } else {
            true
        };
        if !ok {
            self.print_err("Font ");
            self.help(&[r#"To increase the number of font parameters, you must"#, r#"use \fontdimen immediately after the \font is loaded."#]);
            self.print_font_id(f);
            self.print(" has only ");
            self.print_int(np as i64);
            self.print(" fontdimen parameters");
            self.error();
            return None;
        }
        Some((f, n as usize))
    }

    /// TeX's `scan_rule_spec` (§463).
    pub fn scan_rule_spec(&mut self) -> Node {
        let (mut w, mut h, mut d) = (NULL_FLAG, NULL_FLAG, NULL_FLAG);
        if self.cur_cmd == VRULE {
            w = DEFAULT_RULE;
        } else {
            h = DEFAULT_RULE;
            d = 0;
        }
        loop {
            if self.scan_keyword("width") {
                self.scan_normal_dimen();
                w = self.cur_val;
                continue;
            }
            if self.scan_keyword("height") {
                self.scan_normal_dimen();
                h = self.cur_val;
                continue;
            }
            if self.scan_keyword("depth") {
                self.scan_normal_dimen();
                d = self.cur_val;
                continue;
            }
            break;
        }
        Node::Rule { width: w, height: h, depth: d }
    }

    /// TeX's `scan_toks` (§473). For a macro definition returns the full
    /// parameter text + END_MATCH + body, and the body start index.
    pub fn scan_toks(&mut self, macro_def: bool, xpand: bool) -> (Vec<Token>, usize) {
        self.scanner_status = if macro_def { DEFINING } else { ABSORBING };
        self.warning_index = self.cur_cs;
        let saved_buf = std::mem::replace(&mut self.scan_buf, Vec::with_capacity(64));
        let mut hash_brace: Option<Token> = None;
        let mut t: u32 = b'0' as u32;
        let mut body_start = 0;
        'found: {
            if macro_def {
                // §474
                loop {
                    self.get_token();
                    if self.stop_requested {
                        break 'found;
                    }
                    if self.cur_tok.is_brace() {
                        break;
                    }
                    if self.cur_cmd == MAC_PARAM {
                        let s = Token::Char(MATCH, self.cur_chr);
                        self.get_token();
                        if self.cur_tok.is_left_brace() {
                            hash_brace = Some(self.cur_tok);
                            self.scan_buf.push(self.cur_tok);
                            self.scan_buf.push(Token::Char(END_MATCH, 0));
                            break;
                        }
                        if t == b'9' as u32 {
                            self.print_err("You already have nine parameters");
                            self.help(&[r#"I'm going to ignore the # sign you just used,"#, r#"as well as the token that followed it."#]);
                            self.error();
                            continue;
                        }
                        t += 1;
                        if self.cur_tok != Token::Char(OTHER_CHAR, t) {
                            self.print_err("Parameters must be numbered consecutively");
                            self.help(&[r#"I've inserted the digit you should have used after the #."#, r#"Type `1' to delete what you did use."#]);
                            self.back_error();
                        }
                        self.cur_tok = s;
                    }
                    self.scan_buf.push(self.cur_tok);
                }
                if hash_brace.is_none() {
                    self.scan_buf.push(Token::Char(END_MATCH, 0));
                    if self.cur_cmd == RIGHT_BRACE {
                        self.print_err("Missing { inserted");
                        self.help(&[r#"Where was the left brace? You said something like `\def\a}',"#, r#"which I'm going to interpret as `\def\a{}'."#]);
                        self.align_state += 1;
                        self.error();
                        body_start = self.scan_buf.len();
                        break 'found;
                    }
                }
            } else {
                self.scan_left_brace();
            }
            body_start = self.scan_buf.len();
            // §477: the body
            let mut unbalance = 1;
            loop {
                if xpand {
                    // §478
                    loop {
                        self.get_next();
                        if self.cur_cmd >= CALL && self.cur_cmd <= LONG_OUTER_CALL
                            && self.cur_mac_ref().is_some_and(|m| m.protected) {
                                self.cur_cmd = RELAX;
                                self.cur_chr = NO_EXPAND_FLAG;
                            }
                        if self.cur_cmd <= MAX_COMMAND {
                            break;
                        }
                        if self.cur_cmd != THE {
                            self.expand();
                        } else {
                            let toks = self.the_toks();
                            self.scan_buf.extend(toks);
                        }
                        if self.stop_requested {
                            break 'found;
                        }
                    }
                    self.x_token();
                } else {
                    self.get_token();
                }
                if self.stop_requested {
                    break 'found;
                }
                if self.cur_tok.is_brace() {
                    if self.cur_cmd < RIGHT_BRACE {
                        unbalance += 1;
                    } else {
                        unbalance -= 1;
                        if unbalance == 0 {
                            break 'found;
                        }
                    }
                } else if self.cur_cmd == MAC_PARAM && macro_def {
                    // §479
                    let s = self.cur_tok;
                    if xpand {
                        self.get_x_token();
                    } else {
                        self.get_token();
                    }
                    if self.cur_cmd != MAC_PARAM {
                        match self.cur_tok {
                            Token::Char(OTHER_CHAR, c) if c > b'0' as u32 && c <= t => {
                                self.cur_tok = Token::Char(OUT_PARAM, c - b'0' as u32);
                            }
                            _ => {
                                self.print_err("Illegal parameter number in definition of ");
                                self.help(&[r#"You meant to type ## instead of #, right?"#, r#"Or maybe a } was forgotten somewhere earlier, and things"#, r#"are all screwed up? I'm going to assume that you meant ##."#]);
                                self.sprint_cs(self.warning_index);
                                self.back_error();
                                self.cur_tok = s;
                            }
                        }
                    }
                }
                self.scan_buf.push(self.cur_tok);
                // A token list longer than TeX's whole main memory: a
                // definition that keeps doubling, say.
                if self.scan_buf.len() > crate::engine::capacity::MAIN_MEMORY {
                    self.overflow("main memory size", crate::engine::capacity::MAIN_MEMORY);
                    break 'found;
                }
            }
        }
        self.scanner_status = NORMAL;
        if let Some(h) = hash_brace {
            self.scan_buf.push(h);
        }
        let out = std::mem::replace(&mut self.scan_buf, saved_buf);
        (out, body_start)
    }
}
