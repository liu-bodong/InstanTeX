//! Assignments: \def, \let, registers, codes, fonts, … (tex.web §1208–§1280).

use crate::input::{InputLevel, DEFINING, NEW_LINE, NORMAL};
use crate::arith::*;
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{self, int, Slot, Value};
use crate::node::Glue;
use crate::token::*;
use std::rc::Rc;

impl Engine {
    pub fn get_r_token(&mut self) {
        loop {
            loop {
                self.get_token();
                if self.cur_tok != SPACE_TOKEN {
                    break;
                }
            }
            let bad = self.cur_cs == 0 || (self.cur_cs > FROZEN_PROTECTION && self.cur_cs < HASH_BASE) || self.font_id_cs.contains(&self.cur_cs);
            if !bad {
                return;
            }
            self.print_err("Missing control sequence inserted");
            self.help(&[
                "Please don't say `\\def cs{...}', say `\\def\\cs{...}'.",
                "I've inserted an inaccessible control sequence so that your",
                "definition will be completed without mixing me up too badly.",
                "You can recover graciously from this error, if you're",
                "careful; see exercise 27.2 in The TeXbook.",
            ]);
            if self.cur_cs == 0 {
                self.back_input();
            }
            self.cur_tok = Token::Cs(FROZEN_PROTECTION);
            self.ins_token(self.cur_tok);
            self.error();
        }
    }

    /// The meaning of the current token, for `\let`.
    pub fn cur_meaning(&self) -> Meaning {
        match self.cur_cmd {
            CALL..=LONG_OUTER_CALL => match self.cur_mac_ref() {
                Some(m) => Meaning::Macro(m.clone()),
                None => Meaning::Undefined,
            },
            UNDEFINED_CS => Meaning::Undefined,
            c => Meaning::Cmd(c, self.cur_chr),
        }
    }

    pub fn prefixed_command(&mut self) {
        let mut a: u32 = 0;
        while self.cur_cmd == PREFIX {
            if (a / self.cur_chr) & 1 == 0 {
                a += self.cur_chr;
            }
            loop {
                self.get_x_token();
                if self.cur_cmd != SPACER && self.cur_cmd != RELAX {
                    break;
                }
            }
            if self.cur_cmd <= MAX_NON_PREFIXED_COMMAND {
                self.print_err("You can't use a prefix with `");
                if self.etex {
                    self.help(&[r#"I'll pretend you didn't say \long or \outer or \global or \protected."#]);
                } else {
                    self.help(&[r#"I'll pretend you didn't say \long or \outer or \global."#]);
                }
                self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                self.print_char(b'\'');
                self.back_error();
                return;
            }
            if self.eq.int[int::TRACING_COMMANDS] > 2 && self.etex {
                self.show_cur_cmd_chr();
            }
        }
        let protected = a >= 8;
        if protected {
            a -= 8;
        }
        if self.cur_cmd != DEF && (!a.is_multiple_of(4) || protected) {
            self.print_err("You can't use `");
            self.help(&[r#"I'll pretend you didn't say \long or \outer here."#]);
            self.print_esc("long");
            self.print("' or `");
            self.print_esc("outer");
            if self.etex {
                self.help(&[r#"I'll pretend you didn't say \long or \outer or \protected here."#]);
                self.print("' or `");
                self.print_esc("protected");
            }
            self.print("' with `");
            self.print_cmd_chr(self.cur_cmd, self.cur_chr);
            self.print_char(b'\'');
            self.error();
        }
        let gd = self.eq.int[int::GLOBAL_DEFS];
        if gd != 0 {
            if gd < 0 {
                if a >= 4 && a & 4 != 0 {
                    a -= 4;
                }
            } else if a & 4 == 0 {
                a += 4;
            }
        }
        let global = a & 4 != 0;
        match self.cur_cmd {
            SET_FONT => {
                let f = self.cur_chr as i32;
                self.eq_define(Slot::CurFont, Value::Int(f), global);
            }
            DEF => {
                let mut global = global;
                if self.cur_chr & 1 != 0 && !global && self.eq.int[int::GLOBAL_DEFS] >= 0 {
                    global = true;
                }
                let e = self.cur_chr >= 2;
                self.get_r_token();
                let p = self.cur_cs;
                let (toks, body) = self.scan_toks(true, e);
                let m = Macro { long: a & 1 != 0, outer: a & 2 != 0, protected, toks: Rc::from(toks), body };
                self.define_cs(p, Meaning::Macro(Rc::new(m)), global);
            }
            LET => {
                let n = self.cur_chr;
                self.get_r_token();
                let p = self.cur_cs;
                if n == 0 {
                    loop {
                        self.get_token();
                        if self.cur_cmd != SPACER {
                            break;
                        }
                    }
                    if self.cur_tok == Token::Char(OTHER_CHAR, b'=' as u32) {
                        self.get_token();
                        if self.cur_cmd == SPACER {
                            self.get_token();
                        }
                    }
                } else {
                    self.get_token();
                    let q = self.cur_tok;
                    self.get_token();
                    self.back_input();
                    self.cur_tok = q;
                    self.back_input();
                }
                let m = self.cur_meaning();
                self.define_cs(p, m, global);
            }
            SHORTHAND_DEF => {
                let n = self.cur_chr;
                self.get_r_token();
                let p = self.cur_cs;
                self.define_cs(p, Meaning::Cmd(RELAX, 256), global);
                self.scan_optional_equals();
                let m = match n {
                    0 => {
                        self.scan_char_num();
                        Meaning::Cmd(CHAR_GIVEN, self.cur_val as u32)
                    }
                    1 => {
                        self.scan_fifteen_bit_int();
                        Meaning::Cmd(MATH_GIVEN, self.cur_val as u32)
                    }
                    _ => {
                        self.scan_register_num();
                        let v = self.cur_val as u32;
                        match n {
                            2 => Meaning::Cmd(ASSIGN_INT, eqtb::COUNT_BASE as u32 + v),
                            3 => Meaning::Cmd(ASSIGN_DIMEN, eqtb::SCALED_BASE as u32 + v),
                            4 => Meaning::Cmd(ASSIGN_GLUE, eqtb::SKIP_BASE as u32 + v),
                            5 => Meaning::Cmd(ASSIGN_MU_GLUE, eqtb::MU_SKIP_BASE as u32 + v),
                            _ => Meaning::Cmd(ASSIGN_TOKS, eqtb::TOKS_BASE as u32 + v),
                        }
                    }
                };
                self.define_cs(p, m, global);
            }
            READ_TO_CS => {
                let j = self.cur_chr;
                self.scan_int();
                let n = self.cur_val;
                if !self.scan_keyword("to") {
                    self.print_err("Missing `to' inserted");
                    self.help(&[r#"You should have said `\read<number> to \cs'."#, r#"I'm going to look for the \cs now."#]);
                    self.error();
                }
                self.get_r_token();
                let p = self.cur_cs;
                let toks = self.read_toks(n, p, j);
                let m = Macro { long: false, outer: false, protected: false, body: 1, toks: std::iter::once(Token::Char(END_MATCH, 0)).chain(toks).collect::<Vec<_>>().into() };
                self.define_cs(p, Meaning::Macro(Rc::new(m)), global);
            }
            TOKS_REGISTER | ASSIGN_TOKS => {
                let q = self.cur_cs;
                let p = if self.cur_cmd == TOKS_REGISTER {
                    self.scan_register_num();
                    eqtb::TOKS_BASE + self.cur_val as usize
                } else {
                    self.cur_chr as usize
                };
                self.scan_optional_equals();
                loop {
                    self.get_x_token();
                    if self.cur_cmd != SPACER && self.cur_cmd != RELAX {
                        break;
                    }
                }
                if self.cur_cmd != LEFT_BRACE {
                    // §1227
                    if self.cur_cmd == TOKS_REGISTER {
                        self.scan_register_num();
                        self.cur_cmd = ASSIGN_TOKS;
                        self.cur_chr = (eqtb::TOKS_BASE + self.cur_val as usize) as u32;
                    }
                    if self.cur_cmd == ASSIGN_TOKS {
                        let v = self.eq.toks[self.cur_chr as usize].clone();
                        self.eq_define(Slot::Toks(p), Value::Toks(v), global);
                        self.after_assignment_token();
                        return;
                    }
                }
                self.back_input();
                self.cur_cs = q;
                let (mut toks, _) = self.scan_toks(false, false);
                if toks.is_empty() {
                    self.eq_define(Slot::Toks(p), Value::Toks(None), global);
                } else {
                    if p == eqtb::toks::OUTPUT_ROUTINE {
                        toks.insert(0, Token::Char(LEFT_BRACE, b'{' as u32));
                        toks.push(Token::Char(RIGHT_BRACE, b'}' as u32));
                    }
                    self.eq_define(Slot::Toks(p), Value::Toks(Some(Rc::from(toks))), global);
                }
            }
            ASSIGN_INT => {
                let p = self.cur_chr as usize;
                self.scan_optional_equals();
                self.scan_int();
                self.eq_define(Slot::Int(p), Value::Int(self.cur_val), global);
                // `\synctex=1` in a document turns SyncTeX on, as `-synctex=1` does.
                if p == crate::eqtb::int::SYNCTEX && self.cur_val != 0 && self.synctex.is_none() {
                    self.synctex = Some(Default::default());
                }
            }
            ASSIGN_DIMEN => {
                let p = self.cur_chr as usize;
                self.scan_optional_equals();
                self.scan_normal_dimen();
                self.eq_define(Slot::Dimen(p), Value::Int(self.cur_val), global);
            }
            ASSIGN_GLUE | ASSIGN_MU_GLUE => {
                let p = self.cur_chr as usize;
                let n = self.cur_cmd;
                self.scan_optional_equals();
                self.scan_glue(if n == ASSIGN_MU_GLUE { MU_VAL } else { GLUE_VAL });
                let g = trap_zero_glue(self.cur_glue);
                self.eq_define(Slot::Glue(p), Value::Glue(g), global);
            }
            DEF_CODE => {
                let t = self.cur_chr;
                let n: i32 = match t {
                    CAT_CODE_BASE => MAX_CHAR_CODE as i32,
                    MATH_CODE_BASE => 0o100000,
                    SF_CODE_BASE => 0o77777,
                    DEL_CODE_BASE => 0o77777777,
                    _ => 255,
                };
                self.scan_char_num();
                let c = self.cur_val as usize;
                self.scan_optional_equals();
                self.scan_int();
                if (self.cur_val < 0 && t != DEL_CODE_BASE) || self.cur_val > n {
                    self.print_err("Invalid code (");
                    self.help(&[r#"I'm going to use 0 instead of that illegal code value."#]);
                    self.print_int(self.cur_val as i64);
                    if t != DEL_CODE_BASE {
                        self.print("), should be in the range 0..");
                    } else {
                        self.print("), should be at most ");
                    }
                    self.print_int(n as i64);
                    self.error();
                    self.cur_val = 0;
                }
                self.eq_define(Slot::Code(t as u8, c), Value::Int(self.cur_val), global);
            }
            DEF_FAMILY => {
                let p = self.cur_chr as usize;
                self.scan_four_bit_int();
                let p = p + self.cur_val as usize;
                self.scan_optional_equals();
                self.scan_font_ident();
                self.eq_define(Slot::Fam(p), Value::Int(self.cur_val), global);
            }
            REGISTER | ADVANCE | MULTIPLY | DIVIDE => self.do_register_command(global),
            SET_BOX => {
                self.scan_register_num();
                let n = if global { 32768 + self.cur_val } else { self.cur_val };
                self.scan_optional_equals();
                if self.set_box_allowed {
                    self.scan_box(BOX_FLAG + n);
                } else {
                    self.print_err("Improper ");
                    self.help(&[r#"Sorry, \setbox is not allowed after \halign in a display,"#, r#"or between \accent and an accented character."#]);
                    self.print_esc("setbox");
                    self.error();
                }
            }
            SET_AUX => {
                if self.cur_chr as i32 != self.mode().abs() {
                    self.report_illegal_case();
                } else {
                    let c = self.cur_chr as i32;
                    self.scan_optional_equals();
                    if c == VMODE {
                        self.scan_normal_dimen();
                        self.cur_list.prev_depth = self.cur_val;
                    } else {
                        self.scan_int();
                        if self.cur_val <= 0 || self.cur_val > 32767 {
                            self.print_err("Bad space factor");
                            self.help(&[r#"I allow only values in the range 1..32767 here."#]);
                            self.int_error(self.cur_val);
                        } else {
                            self.cur_list.space_factor = self.cur_val;
                        }
                    }
                }
            }
            SET_PREV_GRAF => {
                self.scan_optional_equals();
                self.scan_int();
                if self.cur_val < 0 {
                    self.print_err("Bad ");
                    self.help(&[r#"I allow only nonnegative values here."#]);
                    self.print_esc("prevgraf");
                    self.int_error(self.cur_val);
                } else if self.cur_list.mode.abs() == VMODE {
                    self.cur_list.prev_graf = self.cur_val;
                } else {
                    let v = self.cur_val;
                    for l in self.nest.iter_mut().rev() {
                        if l.mode.abs() == VMODE {
                            l.prev_graf = v;
                            break;
                        }
                    }
                }
            }
            SET_PAGE_DIMEN => {
                let c = self.cur_chr as usize;
                self.scan_optional_equals();
                self.scan_normal_dimen();
                self.page.so_far[c] = self.cur_val;
            }
            SET_PAGE_INT => {
                let c = self.cur_chr;
                self.scan_optional_equals();
                self.scan_int();
                if c == 0 {
                    self.dead_cycles = self.cur_val;
                } else if c == 2 {
                    // e-TeX's \interactionmode
                    if !(0..=3).contains(&self.cur_val) {
                        self.print_err("Bad interaction mode");
                        self.help(&["Modes are 0=batch, 1=nonstop, 2=scroll, and", "3=errorstop. Proceed, and I'll ignore this case."]);
                        self.int_error(self.cur_val);
                    } else {
                        self.cur_chr = self.cur_val as u32;
                        self.new_interaction();
                    }
                } else {
                    self.insert_penalties = self.cur_val;
                }
            }
            SET_BOX_DIMEN => {
                let c = self.cur_chr;
                self.scan_register_num();
                let b = self.cur_val as usize;
                self.scan_optional_equals();
                self.scan_normal_dimen();
                let v = self.cur_val;
                if let Some(bx) = self.eq.boxes[b].as_deref_mut().and_then(|n| n.as_box_mut()) {
                    match c {
                        1 => bx.width = v,
                        2 => bx.depth = v,
                        _ => bx.height = v,
                    }
                }
            }
            SET_SHAPE if self.cur_chr > 0 => {
                let q = self.cur_chr as usize - 1;
                self.scan_optional_equals();
                self.scan_int();
                let n = self.cur_val;
                let pens = if n <= 0 {
                    None
                } else {
                    let mut v = Vec::with_capacity(n as usize + 1);
                    v.push(n);
                    for _ in 0..n {
                        self.scan_int();
                        v.push(self.cur_val);
                    }
                    Some(Rc::new(v))
                };
                self.eq_define(Slot::EtexPen(q as u8), Value::Pens(pens), global);
            }
            SET_SHAPE => {
                self.scan_optional_equals();
                self.scan_int();
                let n = self.cur_val;
                let shape = if n <= 0 {
                    None
                } else {
                    let mut v = Vec::with_capacity(n as usize);
                    for _ in 0..n {
                        self.scan_normal_dimen();
                        let i = self.cur_val;
                        self.scan_normal_dimen();
                        v.push((i, self.cur_val));
                    }
                    Some(Rc::new(v))
                };
                self.eq_define(Slot::ParShape, Value::Shape(shape), global);
            }
            HYPH_DATA => {
                if self.cur_chr == 1 {
                    if self.ini_version {
                        self.new_patterns();
                    } else {
                        // §1252
                        self.print_err("Patterns can be loaded only by INITEX");
                        self.help = Vec::new();
                        self.error();
                        loop {
                            self.get_token();
                            if self.cur_cmd == crate::cmd::RIGHT_BRACE || self.stop_requested {
                                break;
                            }
                        }
                        return;
                    }
                } else {
                    self.new_hyph_exceptions();
                }
            }
            ASSIGN_FONT_DIMEN => {
                let fd = self.find_font_dimen(true);
                self.scan_optional_equals();
                self.scan_normal_dimen();
                if let Some((f, n)) = fd {
                    self.fonts[f].params[n] = self.cur_val;
                }
            }
            ASSIGN_FONT_INT => {
                let n = self.cur_chr;
                self.scan_font_ident();
                let f = self.cur_val as usize;
                if n == 6 {
                    self.fonts[f].set_no_ligatures();
                } else if n < 2 {
                    self.scan_optional_equals();
                    self.scan_int();
                    if n == 0 {
                        self.fonts[f].hyphen_char = self.cur_val;
                    } else {
                        self.fonts[f].skew_char = self.cur_val;
                    }
                } else {
                    self.scan_char_num();
                    let c = self.cur_val as usize;
                    self.scan_optional_equals();
                    self.scan_int();
                    match crate::tfm::Font::pdf_code_index(n) {
                        Some(k) => {
                            let f = self.code_font(f);
                            self.fonts[f].set_pdf_code(k, c, self.cur_val)
                        }
                        None => self.fonts[f].set_tag_code(c as u16, self.cur_val),
                    }
                }
            }
            DEF_FONT if self.cur_chr > 0 => self.new_derived_font(global),
            DEF_FONT => self.new_font(global),
            SET_INTERACTION => self.new_interaction(),
            _ => {
                self.print_err("This can't happen (prefix)");
                self.error();
            }
        }
        self.after_assignment_token();
    }

    /// TeX's `new_interaction` (§1265), with `cur_chr` the new mode.
    pub fn new_interaction(&mut self) {
        self.print_ln();
        self.interaction = match self.cur_chr {
            0 => crate::engine::Interaction::Batch,
            1 => crate::engine::Interaction::NonStop,
            2 => crate::engine::Interaction::Scroll,
            _ => crate::engine::Interaction::ErrorStop,
        };
        self.selector = if self.interaction == crate::engine::Interaction::Batch { crate::engine::LOG_ONLY } else { crate::engine::TERM_AND_LOG };
    }

    fn after_assignment_token(&mut self) {
        if let Some(t) = self.after_token.take() {
            self.cur_tok = t;
            self.back_input();
        }
    }

    pub fn int_error(&mut self, n: i32) {
        self.print(" (");
        self.print_int(n as i64);
        self.print_char(b')');
        self.error();
    }

    fn do_register_command(&mut self, global: bool) {
        let q = self.cur_cmd;
        let l: usize;
        let p: u8;
        'found: {
            if q != REGISTER {
                self.get_x_token();
                if self.cur_cmd >= ASSIGN_INT && self.cur_cmd <= ASSIGN_MU_GLUE {
                    l = self.cur_chr as usize;
                    p = self.cur_cmd - ASSIGN_INT;
                    break 'found;
                }
                if self.cur_cmd != REGISTER {
                    self.print_err("You can't use `");
                    self.help(&[r#"I'm forgetting what you said and not changing anything."#]);
                    self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                    self.print("' after ");
                    self.print_cmd_chr(q, 0);
                    self.error();
                    return;
                }
            }
            p = self.cur_chr as u8;
            self.scan_register_num();
            let n = self.cur_val as usize;
            l = match p {
                INT_VAL => eqtb::COUNT_BASE + n,
                DIMEN_VAL => eqtb::SCALED_BASE + n,
                GLUE_VAL => eqtb::SKIP_BASE + n,
                _ => eqtb::MU_SKIP_BASE + n,
            };
        }
        if q == REGISTER {
            self.scan_optional_equals();
        } else {
            let _ = self.scan_keyword("by");
        }
        self.arith_error = false;
        let old_int = if p == INT_VAL { self.eq.int[l] } else if p == DIMEN_VAL { self.eq.dimen[l] } else { 0 };
        let old_glue = if p >= GLUE_VAL { self.eq.glue[l] } else { Glue::ZERO };
        let mut glue = Glue::ZERO;
        if q < MULTIPLY {
            if p < GLUE_VAL {
                if p == INT_VAL {
                    self.scan_int();
                } else {
                    self.scan_normal_dimen();
                }
                if q == ADVANCE {
                    self.cur_val = self.cur_val.wrapping_add(old_int);
                }
            } else {
                self.scan_glue(p);
                glue = self.cur_glue;
                if q == ADVANCE {
                    let r = old_glue;
                    let mut g = glue;
                    g.width += r.width;
                    if g.stretch == 0 {
                        g.stretch_order = 0;
                    }
                    if g.stretch_order == r.stretch_order {
                        g.stretch += r.stretch;
                    } else if g.stretch_order < r.stretch_order && r.stretch != 0 {
                        g.stretch = r.stretch;
                        g.stretch_order = r.stretch_order;
                    }
                    if g.shrink == 0 {
                        g.shrink_order = 0;
                    }
                    if g.shrink_order == r.shrink_order {
                        g.shrink += r.shrink;
                    } else if g.shrink_order < r.shrink_order && r.shrink != 0 {
                        g.shrink = r.shrink;
                        g.shrink_order = r.shrink_order;
                    }
                    glue = g;
                }
            }
        } else {
            self.scan_int();
            let n = self.cur_val;
            let mut e = false;
            if p < GLUE_VAL {
                if q == MULTIPLY {
                    self.cur_val = if p == INT_VAL { mult_integers(old_int, n, &mut e) } else { nx_plus_y(old_int, n, 0, &mut e) };
                } else {
                    self.cur_val = x_over_n(old_int, n, &mut e).0;
                }
            } else {
                let s = old_glue;
                let mut r = s;
                if q == MULTIPLY {
                    r.width = nx_plus_y(s.width, n, 0, &mut e);
                    r.stretch = nx_plus_y(s.stretch, n, 0, &mut e);
                    r.shrink = nx_plus_y(s.shrink, n, 0, &mut e);
                } else {
                    r.width = x_over_n(s.width, n, &mut e).0;
                    r.stretch = x_over_n(s.stretch, n, &mut e).0;
                    r.shrink = x_over_n(s.shrink, n, &mut e).0;
                }
                glue = r;
            }
            if e {
                self.arith_error = true;
            }
        }
        if self.arith_error {
            self.print_err("Arithmetic overflow");
            self.help(&[r#"I can't carry out that multiplication or division,"#, r#"since the result is out of range."#]);
            self.error();
            return;
        }
        match p {
            INT_VAL => self.eq_define(Slot::Int(l), Value::Int(self.cur_val), global),
            DIMEN_VAL => self.eq_define(Slot::Dimen(l), Value::Int(self.cur_val), global),
            _ => self.eq_define(Slot::Glue(l), Value::Glue(trap_zero_glue(glue)), global),
        }
    }

    /// pdfTeX's `new_letterspaced_font` (chr 1) and `make_font_copy` (chr 2).
    fn new_derived_font(&mut self, global: bool) {
        let which = self.cur_chr;
        self.get_r_token();
        let u = self.cur_cs;
        let t = self.font_id_text_for(u);
        self.define_cs(u, Meaning::Cmd(SET_FONT, 0), global);
        self.scan_optional_equals();
        self.scan_font_ident();
        let k = self.cur_val as usize;
        let f = if which == 1 {
            self.scan_int();
            let e = self.cur_val.clamp(-1000, 1000);
            self.letter_space_font(u, k, e)
        } else {
            self.copy_font_info(k)
        };
        self.define_cs(u, Meaning::Cmd(SET_FONT, f as u32), global);
        let idc = self.fonts[f].id_cs;
        self.cs_names[idc as usize] = t;
    }

    fn letter_space_font(&mut self, u: u32, f: usize, e: i32) -> usize {
        let name = self.fonts[f].name.clone();
        let size = self.fonts[f].size;
        let k = self.read_font_info(u, &name, size);
        if self.scan_keyword("nolig") {
            self.fonts[k].set_no_ligatures();
        }
        if k == 0 {
            return 0;
        }
        if self.fonts[k].param(6) == 0 && self.fonts[f].param(6) > 0 {
            self.fonts[k].params[6] = self.fonts[f].param(6);
        }
        if self.fonts[k].param(6) == 0 {
            self.pdf_warning("\\letterspacefont", "font has zero em size (\\fontdimen6)", true, true);
        }
        let add = crate::arith::round_xn_over_d(self.fonts[k].param(6), e, 1000);
        for w in self.fonts[k].width.iter_mut() {
            *w += add;
        }
        let mut n = self.fonts[k].name.clone();
        if e > 0 {
            n.push(b'+');
        }
        n.extend_from_slice(e.to_string().as_bytes());
        n.extend_from_slice(b"ls");
        self.fonts[k].name = n;
        let w = crate::arith::round_xn_over_d(self.fonts[f].param(6), e, 2000);
        self.fonts[k].letterspace = Some((f, w));
        k
    }

    fn copy_font_info(&mut self, f: usize) -> usize {
        if self.fonts[f].letterspace.is_some() {
            self.pdf_error("\\pdfcopyfont", "cannot copy a letterspaced font");
        }
        let mut font = self.fonts[f].clone();
        font.area = b"///...".to_vec();
        let k = self.fonts.len();
        let key = format!("\u{1}FONT{k}");
        let cs = self.intern(key.as_bytes());
        self.eq.meaning[cs as usize] = Meaning::Cmd(SET_FONT, k as u32);
        self.eq.meaning_level[cs as usize] = 1;
        self.font_id_cs.insert(cs);
        font.id_cs = cs;
        self.fonts.push(font);
        let p = self.font_paths[f].clone();
        self.font_paths.push(p);
        k
    }

    fn font_id_text_for(&self, u: u32) -> Vec<u8> {
        if u >= HASH_BASE {
            self.cs_names[u as usize].clone()
        } else if u >= SINGLE_BASE {
            if u == NULL_CS {
                b"FONT".to_vec()
            } else {
                vec![(u - SINGLE_BASE) as u8]
            }
        } else {
            let mut v = b"FONT".to_vec();
            v.push((u - ACTIVE_BASE) as u8);
            v
        }
    }

    /// TeX's `new_font` (§1257).
    fn new_font(&mut self, global: bool) {
        self.get_r_token();
        let u = self.cur_cs;
        let t: Vec<u8> = if u >= HASH_BASE {
            self.cs_names[u as usize].clone()
        } else if u >= SINGLE_BASE {
            if u == NULL_CS {
                b"FONT".to_vec()
            } else {
                vec![(u - SINGLE_BASE) as u8]
            }
        } else {
            let mut v = b"FONT".to_vec();
            v.push((u - ACTIVE_BASE) as u8);
            v
        };
        self.define_cs(u, Meaning::Cmd(SET_FONT, 0), global);
        self.scan_optional_equals();
        let name = self.scan_file_name();
        self.name_in_progress = true;
        let s: Scaled = if self.scan_keyword("at") {
            self.scan_normal_dimen();
            let mut s = self.cur_val;
            if s <= 0 || s >= 0o1000000000 {
                self.print_err("Improper `at' size (");
                self.help(&[r#"I can only handle fonts at positive sizes that are"#, r#"less than 2048pt, so I've changed what you said to 10pt."#]);
                self.print_scaled(s);
                self.print("pt), replaced by 10pt");
                self.error();
                s = 10 * UNITY;
            }
            s
        } else if self.scan_keyword("scaled") {
            self.scan_int();
            let mut s = -self.cur_val;
            if self.cur_val <= 0 || self.cur_val > 32768 {
                self.print_err("Illegal magnification has been changed to 1000");
                self.help(&[r#"The magnification ratio must be between 1 and 32768."#]);
                self.int_error(self.cur_val);
                s = -1000;
            }
            s
        } else {
            -1000
        };
        self.name_in_progress = false;
        let mut found = None;
        for f in 1..self.fonts.len() {
            // pdfTeX loads a font again rather than reuse one set up for expansion.
            if self.fonts[f].name == name && self.fonts[f].area != b"///..." && self.fonts[f].ex.step == 0 {
                let fs = self.fonts[f].size;
                if s > 0 {
                    if s == fs {
                        found = Some(f);
                        break;
                    }
                } else {
                    let mut e = false;
                    if fs == xn_over_d(self.fonts[f].dsize, -s, 1000, &mut e).0 {
                        found = Some(f);
                        break;
                    }
                }
            }
        }
        let f = match found {
            Some(f) => f,
            None => self.read_font_info(u, &name, s),
        };
        self.define_cs(u, Meaning::Cmd(SET_FONT, f as u32), global);
        let idc = self.fonts[f].id_cs;
        self.cs_names[idc as usize] = t;
    }

    /// Loads a TFM file; returns the font number (0 = nullfont on failure).
    pub fn read_font_info(&mut self, u: u32, name: &[u8], s: Scaled) -> usize {
        let name_s = String::from_utf8_lossy(name).to_string();
        let path = self.finder.find(&name_s, ".tfm", "fonts/tfm");
        let font = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|d| crate::tfm::read_tfm(&d, s).ok());
        let Some(mut font) = font else {
            self.print_err("Font ");
            self.help(&[r#"I wasn't able to read the size data for this font,"#, r#"so I will ignore the font specification."#, r#"[Wizards can fix TFM files using TFtoPL/PLtoTF.]"#, r#"You might try inserting a different font spec;"#, r#"e.g., type `I\font<same font id>=<substitute font name>'."#]);
            self.sprint_cs(u);
            self.print_char(b'=');
            self.print_bytes(name);
            if s >= 0 {
                self.print(" at ");
                self.print_scaled(s);
                self.print("pt");
            } else if s != -1000 {
                self.print(" scaled ");
                self.print_int(-s as i64);
            }
            if path.is_some() {
                self.print(" not loadable: Bad metric (TFM) file");
            } else {
                self.print(" not loadable: Metric (TFM) file not found");
            }
            self.error();
            return 0;
        };
        font.name = name.to_vec();
        font.hyphen_char = self.eq.int[int::DEFAULT_HYPHEN_CHAR];
        font.skew_char = self.eq.int[int::DEFAULT_SKEW_CHAR];
        let f = self.fonts.len();
        let key = format!("\u{1}FONT{f}");
        let cs = self.intern(key.as_bytes());
        self.eq.meaning[cs as usize] = Meaning::Cmd(SET_FONT, f as u32);
        self.eq.meaning_level[cs as usize] = 1;
        self.font_id_cs.insert(cs);
        font.id_cs = cs;
        self.fonts.push(font);
        self.font_paths.push(path);
        f
    }

    /// `\read n to \cs` (§482–§486). Only the terminal-less behaviour is supported:
    /// unopened streams yield an empty line.
    /// TeX's `read_toks` (§482), with e-TeX's \readline when `j == 1`.
    fn read_toks(&mut self, n: i32, r: u32, j: u32) -> Vec<Token> {
        self.scanner_status = DEFINING;
        self.warning_index = r;
        let m = if (0..=15).contains(&n) { n as usize } else { 16 };
        let s = self.align_state;
        self.align_state = 1_000_000;
        let mut out: Vec<Token> = Vec::new();
        loop {
            // §483: input and store tokens from the next line of the file
            if !self.read_open[m] {
                self.fatal_error("*** (cannot \\read from terminal in nonstop modes)");
                break;
            }
            let (data, next) = self.read_files[m].clone().unwrap();
            let mut f = crate::input::FileLevel { name: String::new(), data, next, buf: Vec::new(), loc: 0, state: NEW_LINE, line: 0, terminal: true, source: 0, read: Some(m as u8), pseudo: None, traced: false, eof_seen: false };
            if !f.input_ln() {
                self.read_open[m] = false;
                self.read_files[m] = None;
                if self.align_state != 1_000_000 {
                    self.scan_buf = out.clone();
                    self.runaway();
                    self.print_err("File ended within ");
                    self.print_esc("read");
                    self.help(&["This \\read has unbalanced braces."]);
                    self.align_state = 1_000_000;
                    f.buf.clear();
                    self.error();
                }
            } else if let Some(rf) = self.read_files[m].as_mut() {
                rf.1 = f.next;
            }
            let elc = self.eq.int[int::END_LINE_CHAR];
            if (0..256).contains(&elc) {
                f.buf.push(elc as u8);
            }
            if j == 1 {
                // e-TeX's \readline
                for &c in &f.buf {
                    out.push(if c == b' ' { SPACE_TOKEN } else { Token::Char(OTHER_CHAR, c as u32) });
                }
            } else {
                self.input.push(InputLevel::File(Box::new(f)));
                let depth = self.input.len();
                loop {
                    self.get_token();
                    if self.cur_cmd == 0 && self.cur_chr == 0 && self.cur_cs == 0 {
                        break;
                    }
                    if self.align_state < 1_000_000 {
                        loop {
                            self.get_token();
                            if self.cur_cmd == 0 && self.cur_chr == 0 && self.cur_cs == 0 {
                                break;
                            }
                        }
                        self.align_state = 1_000_000;
                        break;
                    }
                    out.push(self.cur_tok);
                    self.scan_buf = out.clone();
                }
                // end_file_reading
                while self.input.len() > depth {
                    self.input.pop();
                }
                self.input.pop();
            }
            if self.align_state == 1_000_000 {
                break;
            }
        }
        self.scan_buf.clear();
        self.scanner_status = NORMAL;
        self.align_state = s;
        out
    }

    pub fn report_illegal_case(&mut self) {
        self.print_err("You can't use `");
        self.help(&[r#"Sorry, but I'm not programmed to handle this case;"#, r#"I'll just pretend that you didn't ask for it."#, r#"If you're in the wrong mode, you might be able to"#, r#"return to the right one by typing `I}' or `I$' or `I\par'."#]);
        self.print_cmd_chr(self.cur_cmd, self.cur_chr);
        self.print("' in ");
        self.print_mode(self.mode());
        self.error();
    }
}

pub fn trap_zero_glue(g: Glue) -> Glue {
    if g.width == 0 && g.stretch == 0 && g.shrink == 0 {
        Glue::ZERO
    } else {
        g
    }
}
