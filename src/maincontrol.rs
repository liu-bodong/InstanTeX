//! The chief executive: main control and the commands it dispatches (tex.web §1029–§1135).

use crate::arith::*;
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{self, dimen, glue, int, toks, Slot, Value};
use crate::input::*;
use crate::node::*;
use crate::tfm::*;
use crate::token::*;

#[derive(Clone, Copy, Debug)]
struct LigItem {
    ch: u16,
    is_char: bool,
    lig_ptr: Option<u16>,
}

#[derive(Clone, Copy)]
enum St {
    Wrapup,
    Move,
    Move1,
    Move2,
    Lookahead,
    LigLoop,
    LigLoop1(usize),
    MoveLig,
}

pub fn norm_min(h: i32) -> i32 {
    h.clamp(1, 63)
}

impl Engine {
    pub fn main_control(&mut self) {
        if !self.resumed {
            if let Some(t) = self.eq.toks[toks::EVERY_JOB].clone() {
                self.begin_token_list(t, EVERY_JOB_TEXT);
            }
        }
        let mut fetch = true;
        loop {
            self.check_heap();
            if self.stop_requested {
                return;
            }
            if fetch {
                if self.checkpoint.is_some() {
                    self.maybe_checkpoint();
                }
                if let (Some(every), None) = (self.pausing, &self.checkpoint) {
                    // Nothing of the run is on the Rust stack here: the engine
                    // can be copied, and `main_control` resumed later.
                    self.pause_ticks = self.pause_ticks.wrapping_add(1);
                    let due = self.shipped.len() > self.paused_pages || self.pause_ticks.is_multiple_of(256) && self.paused_at.elapsed() >= every;
                    if due && !self.output_active {
                        self.paused_pages = self.shipped.len();
                        self.paused_at = std::time::Instant::now();
                        self.paused = true;
                        self.resumed = true;
                        return;
                    }
                }
                self.get_x_token();
                if self.stop_requested {
                    return;
                }
            }
            fetch = true;
            if self.eq.int[int::TRACING_COMMANDS] > 0 {
                self.show_cur_cmd_chr();
            }
            let am = self.mode().abs();
            let cmd = self.cur_cmd;
            if am == HMODE {
                match cmd {
                    LETTER | OTHER_CHAR | CHAR_GIVEN => {
                        fetch = !self.main_loop();
                        continue;
                    }
                    CHAR_NUM => {
                        self.scan_char_num();
                        self.cur_chr = self.cur_val as u32;
                        fetch = !self.main_loop();
                        continue;
                    }
                    NO_BOUNDARY => {
                        self.get_x_token();
                        if matches!(self.cur_cmd, LETTER | OTHER_CHAR | CHAR_GIVEN | CHAR_NUM) {
                            self.cancel_boundary = true;
                        }
                        fetch = false;
                        continue;
                    }
                    SPACER => {
                        if self.cur_list.space_factor == 1000 {
                            self.append_normal_space();
                        } else {
                            self.app_space();
                        }
                        continue;
                    }
                    EX_SPACE => {
                        self.append_normal_space();
                        continue;
                    }
                    _ => {}
                }
            } else if am == MMODE && cmd == EX_SPACE {
                self.append_normal_space();
                continue;
            }
            if !self.dispatch(am, cmd) {
                return;
            }
            if self.reswitch {
                self.reswitch = false;
                fetch = false;
            }
        }
    }

    /// The cases of main_control that are not part of the inner loop (§1045).
    /// Returns false when TeX should stop.
    fn dispatch(&mut self, am: i32, cmd: u8) -> bool {
        let v = am == VMODE;
        let h = am == HMODE;
        let m = am == MMODE;
        match cmd {
            RELAX => {}
            SPACER if v || m => {}
            NO_BOUNDARY if m => {}
            IGNORE_SPACES if self.cur_chr == 1 => {
                // the internal form of \pdfprimitive
                let save = self.scanner_status;
                self.scanner_status = crate::input::NORMAL;
                self.get_next();
                self.scanner_status = save;
                if let Some(p) = self.prim_copy(self.cur_cs) {
                    self.set_cmd_from_cs(p);
                    self.cur_cs = p;
                    self.cur_tok = Token::Cs(p);
                    self.reswitch = true;
                }
            }
            IGNORE_SPACES => {
                loop {
                    self.get_x_token();
                    if self.cur_cmd != SPACER {
                        break;
                    }
                }
                self.back_input();
            }
            STOP if v => {
                if self.its_all_over() {
                    self.dump_requested = self.cur_chr == 1;
                    return false;
                }
            }
            VMOVE if h || m => self.move_box(),
            HMOVE if v => self.move_box(),
            VMOVE | HMOVE => self.report_illegal_case(),
            LAST_ITEM | MAC_PARAM => self.report_illegal_case(),
            VADJUST if v => self.report_illegal_case(),
            ITAL_CORR if v => self.report_illegal_case(),
            EQ_NO if !m => self.report_illegal_case(),
            SUP_MARK | SUB_MARK | MATH_CHAR_NUM | MATH_GIVEN | MATH_COMP | DELIM_NUM | LEFT_RIGHT | ABOVE | RADICAL | MATH_STYLE | MATH_CHOICE | VCENTER | NON_SCRIPT | MKERN | LIMIT_SWITCH | MSKIP | MATH_ACCENT
                if !m =>
            {
                self.insert_dollar_sign()
            }
            HRULE if v => self.append_rule(),
            VRULE if h || m => self.append_rule(),
            VSKIP if v => self.append_glue(),
            HSKIP if h || m => self.append_glue(),
            MSKIP if m => self.append_glue(),
            KERN => self.append_kern(),
            MKERN if m => self.append_kern(),
            LEFT_BRACE if !m => self.new_save_level(SIMPLE_GROUP),
            BEGIN_GROUP => self.new_save_level(SEMI_SIMPLE_GROUP),
            END_GROUP => {
                if self.cur_group == SEMI_SIMPLE_GROUP {
                    self.unsave();
                } else {
                    self.off_save();
                }
            }
            RIGHT_BRACE => self.handle_right_brace(),
            LEADER_SHIP => {
                let c = LEADER_FLAG - A_LEADERS as i32 + self.cur_chr as i32;
                self.scan_box(c);
            }
            MAKE_BOX => self.begin_box(0),
            START_PAR if v => self.new_graf(self.cur_chr > 0),
            LETTER | OTHER_CHAR | CHAR_NUM | CHAR_GIVEN | MATH_SHIFT | UN_HBOX | VRULE | ACCENT | DISCRETIONARY | HSKIP | VALIGN | EX_SPACE | NO_BOUNDARY if v => {
                self.back_input();
                self.new_graf(true);
            }
            START_PAR => self.indent_in_hmode(),
            PAR_END if v => {
                self.normal_paragraph();
                if self.mode() > 0 {
                    self.build_page();
                }
            }
            PAR_END if h => {
                if self.align_state < 0 {
                    self.off_save();
                }
                self.end_graf();
                if self.mode() == VMODE {
                    self.build_page();
                }
            }
            STOP | VSKIP | HRULE | UN_VBOX | HALIGN if h => self.head_for_vmode(),
            INSERT => self.begin_insert_or_adjust(),
            VADJUST if h || m => self.begin_insert_or_adjust(),
            MARK => self.make_mark(),
            BREAK_PENALTY => self.append_penalty(),
            REMOVE_ITEM => self.delete_last(),
            UN_VBOX if v => self.unpackage(),
            UN_HBOX if h || m => self.unpackage(),
            ITAL_CORR if h => self.append_italic_correction(),
            ITAL_CORR if m => self.tail_append(Node::new_kern(0)),
            DISCRETIONARY if h || m => self.append_discretionary(),
            ACCENT if h => self.make_accent(),
            CAR_RET | TAB_MARK => self.align_error(),
            NO_ALIGN => {
                self.print_err("Misplaced ");
                self.help(&[r#"I expect to see \noalign only after the \cr of"#, r#"an alignment. Proceed, and I'll ignore this case."#]);
                self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                self.error();
            }
            OMIT => {
                self.print_err("Misplaced ");
                self.help(&[r#"I expect to see \omit only after tab marks or the \cr of"#, r#"an alignment. Proceed, and I'll ignore this case."#]);
                self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                self.error();
            }
            HALIGN if v => crate::align::init_align(self),
            VALIGN if h => crate::align::init_align(self),
            HALIGN if m => {
                if self.privileged() {
                    if self.cur_group == MATH_SHIFT_GROUP {
                        crate::align::init_align(self);
                    } else {
                        self.off_save();
                    }
                }
            }
            ENDV if v || h => crate::align::do_endv(self),
            END_CS_NAME => {
                self.print_err("Extra ");
                self.help(&[r#"I'm ignoring this, since I wasn't doing a \csname."#]);
                self.print_esc("endcsname");
                self.error();
            }
            MATH_SHIFT if h => self.init_math(),
            ENDV | PAR_END | STOP | VSKIP | UN_VBOX | VALIGN | HRULE if m => self.insert_dollar_sign(),
            LEFT_BRACE | LETTER | OTHER_CHAR | CHAR_GIVEN | CHAR_NUM | MATH_CHAR_NUM | MATH_GIVEN | DELIM_NUM | MATH_COMP | LIMIT_SWITCH | RADICAL | ACCENT | MATH_ACCENT | VCENTER | MATH_STYLE | NON_SCRIPT | MATH_CHOICE | SUB_MARK | SUP_MARK | ABOVE | LEFT_RIGHT | MATH_SHIFT | EQ_NO
                if m =>
            {
                crate::math::math_command(self);
            }
            TOKS_REGISTER | ASSIGN_TOKS | ASSIGN_INT | ASSIGN_DIMEN | ASSIGN_GLUE | ASSIGN_MU_GLUE | ASSIGN_FONT_DIMEN | ASSIGN_FONT_INT | SET_AUX | SET_PREV_GRAF | SET_PAGE_DIMEN | SET_PAGE_INT | SET_BOX_DIMEN | SET_SHAPE | DEF_CODE | DEF_FAMILY | SET_FONT | DEF_FONT | REGISTER | ADVANCE | MULTIPLY | DIVIDE | PREFIX | LET | SHORTHAND_DEF | READ_TO_CS | DEF | SET_BOX | HYPH_DATA | SET_INTERACTION => self.prefixed_command(),
            AFTER_ASSIGNMENT => {
                self.get_token();
                self.after_token = Some(self.cur_tok);
            }
            AFTER_GROUP => {
                self.get_token();
                self.save_for_after(self.cur_tok);
            }
            IN_STREAM => self.open_or_close_in(),
            MESSAGE => self.issue_message(),
            CASE_SHIFT => self.shift_case(),
            XRAY => self.show_whatever(),
            EXTENSION => self.do_extension(),
            _ => self.report_illegal_case(),
        }
        true
    }

    fn move_box(&mut self) {
        let t = self.cur_chr;
        self.scan_normal_dimen();
        if t == 0 {
            self.scan_box(self.cur_val);
        } else {
            self.scan_box(-self.cur_val);
        }
    }

    fn append_rule(&mut self) {
        let r = self.scan_rule_spec();
        self.tail_append(r);
        if self.mode().abs() == VMODE {
            self.cur_list.prev_depth = IGNORE_DEPTH;
        } else if self.mode().abs() == HMODE {
            self.cur_list.space_factor = 1000;
        }
    }

    // ------------------------------------------------------------------
    // Characters, ligatures and kerns (§1034–§1040)

    fn adjust_space_factor(&mut self) {
        let main_s = self.eq.sf(self.cur_chr);
        if main_s == 1000 {
            self.cur_list.space_factor = 1000;
        } else if main_s < 1000 {
            if main_s > 0 {
                self.cur_list.space_factor = main_s;
            }
        } else if self.cur_list.space_factor < 1000 {
            self.cur_list.space_factor = 1000;
        } else {
            self.cur_list.space_factor = main_s;
        }
    }

    pub fn char_warning(&mut self, f: usize, c: u32) {
        if self.eq.int[int::TRACING_LOST_CHARS] > 0 {
            // e-TeX: \tracinglostchars > 1 shows the warning on the terminal too.
            let online = self.eq.int[int::TRACING_ONLINE];
            if self.etex && self.eq.int[int::TRACING_LOST_CHARS] > 1 {
                self.eq.int[int::TRACING_ONLINE] = 1;
            }
            let old = self.begin_diagnostic();
            self.print_nl("Missing character: There is no ");
            self.print_ch(c);
            self.print(" in font ");
            let n = self.fonts[f].name.clone();
            self.slow_print(&n);
            self.print_char(b'!');
            self.end_diagnostic(false, old);
            self.eq.int[int::TRACING_ONLINE] = online;
        }
    }

    pub fn new_character(&mut self, f: usize, c: u32) -> Option<Node> {
        if c < 256 && self.fonts[f].char_exists(c as u16) {
            return Some(Node::Char { font: f as u16, ch: c as u16 });
        }
        self.char_warning(f, c);
        None
    }

    /// Appends characters with ligatures and kerns. Returns true if a non-character
    /// token has been fetched (TeX's `goto reswitch`).
    // tex.web clears `lig_present` in `wrapup` even where it is set again.
    #[allow(unused_assignments)]
    fn main_loop(&mut self) -> bool {
        self.adjust_space_factor();
        let main_f = self.eq.cur_font;
        let mut bchar = self.fonts[main_f].bchar;
        let false_bchar = self.fonts[main_f].false_bchar;
        if self.mode() > 0 && self.eq.int[int::LANGUAGE] != self.cur_list.clang {
            self.fix_language();
        }
        let mut lig_stack: Vec<LigItem> = vec![LigItem { ch: self.cur_chr as u16, is_char: true, lig_ptr: None }];
        let mut cur_l: u16 = self.cur_chr as u16;
        let mut cur_r: u16 = NON_CHAR;
        let mut cur_q: usize = self.cur_list.list.len();
        let mut main_i = CharInfo::default();
        let mut lig_present = false;
        let mut lft_hit = false;
        let mut rt_hit = false;
        let mut ins_disc = false;
        let main_k = if self.cancel_boundary {
            self.cancel_boundary = false;
            NON_ADDRESS
        } else {
            self.fonts[main_f].bchar_label
        };
        let mut st = if main_k == NON_ADDRESS {
            St::Move2
        } else {
            cur_r = cur_l;
            cur_l = NON_CHAR;
            St::LigLoop1(main_k)
        };
        macro_rules! wrapup {
            ($rt:expr) => {
                if cur_l < NON_CHAR {
                    let list = &mut self.cur_list.list;
                    if list.len() > cur_q {
                        if let Some(Node::Char { ch, .. }) = list.last() {
                            if *ch as i32 == self.fonts[main_f].hyphen_char {
                                ins_disc = true;
                            }
                        }
                    }
                    if lig_present {
                        let orig: Vec<u16> = list.drain(cur_q..).map(|n| if let Node::Char { ch, .. } = n { ch } else { 0 }).collect();
                        let mut subtype = 0u8;
                        if lft_hit {
                            subtype = 2;
                            lft_hit = false;
                        }
                        if $rt && lig_stack.is_empty() {
                            subtype += 1;
                            rt_hit = false;
                        }
                        list.push(Node::Lig { font: main_f as u16, ch: cur_l, orig, subtype });
                        lig_present = false;
                    }
                    if ins_disc {
                        ins_disc = false;
                        if self.cur_list.mode > 0 {
                            self.cur_list.list.push(Node::Disc { pre: Vec::new(), post: Vec::new(), replace: 0 });
                        }
                    }
                }
            };
        }
        loop {
            match st {
                St::Wrapup => {
                    wrapup!(rt_hit);
                    st = St::Move;
                }
                St::Move => {
                    let Some(top) = lig_stack.last() else { return true };
                    cur_q = self.cur_list.list.len();
                    cur_l = top.ch;
                    st = St::Move1;
                }
                St::Move1 => {
                    st = if lig_stack.last().is_some_and(|t| t.is_char) { St::Move2 } else { St::MoveLig };
                }
                St::Move2 => {
                    let f = &self.fonts[main_f];
                    if self.cur_chr < f.bc as u32 || self.cur_chr > f.ec as u32 || !f.char_exists(cur_l) {
                        self.char_warning(main_f, self.cur_chr);
                        return false;
                    }
                    main_i = f.char_info(cur_l);
                    let top = lig_stack.pop().unwrap();
                    self.cur_list.list.push(Node::Char { font: main_f as u16, ch: top.ch });
                    st = St::Lookahead;
                }
                St::Lookahead => {
                    self.get_next();
                    let mut is_char = matches!(self.cur_cmd, LETTER | OTHER_CHAR | CHAR_GIVEN);
                    if !is_char {
                        self.x_token();
                        is_char = matches!(self.cur_cmd, LETTER | OTHER_CHAR | CHAR_GIVEN);
                        if !is_char && self.cur_cmd == CHAR_NUM {
                            self.scan_char_num();
                            self.cur_chr = self.cur_val as u32;
                            is_char = true;
                        }
                    }
                    if self.stop_requested {
                        return false;
                    }
                    if is_char {
                        self.adjust_space_factor();
                        lig_stack.push(LigItem { ch: self.cur_chr as u16, is_char: true, lig_ptr: None });
                        cur_r = self.cur_chr as u16;
                        if cur_r == false_bchar {
                            cur_r = NON_CHAR;
                        }
                    } else {
                        if self.cur_cmd == NO_BOUNDARY {
                            bchar = NON_CHAR;
                        }
                        cur_r = bchar;
                        lig_stack.clear();
                    }
                    st = St::LigLoop;
                }
                St::LigLoop => {
                    if main_i.tag != LIG_TAG || cur_r == NON_CHAR {
                        st = St::Wrapup;
                        continue;
                    }
                    let k = self.fonts[main_f].lig_kern_start(main_i);
                    st = St::LigLoop1(k);
                }
                St::LigLoop1(mut k) => {
                    // main_lig_loop+1 / +2
                    loop {
                        let j = self.fonts[main_f].lig_kern[k];
                        if j.next as u16 == cur_r && j.skip <= STOP_FLAG {
                            // §1040: do ligature or kern command
                            if j.op >= KERN_FLAG {
                                wrapup!(rt_hit);
                                let w = self.fonts[main_f].kern_value(j);
                                self.cur_list.list.push(Node::new_kern(w));
                                st = St::Move;
                                break;
                            }
                            if cur_l == NON_CHAR {
                                lft_hit = true;
                            } else if lig_stack.is_empty() {
                                rt_hit = true;
                            }
                            match j.op {
                                1 | 5 => {
                                    cur_l = j.rem as u16;
                                    main_i = self.fonts[main_f].char_info(cur_l);
                                    lig_present = true;
                                }
                                2 | 6 => {
                                    cur_r = j.rem as u16;
                                    if lig_stack.is_empty() {
                                        lig_stack.push(LigItem { ch: cur_r, is_char: false, lig_ptr: None });
                                        bchar = NON_CHAR;
                                    } else if lig_stack.last().unwrap().is_char {
                                        let p = lig_stack.pop().unwrap();
                                        lig_stack.push(LigItem { ch: cur_r, is_char: false, lig_ptr: Some(p.ch) });
                                    } else {
                                        lig_stack.last_mut().unwrap().ch = cur_r;
                                    }
                                }
                                3 => {
                                    cur_r = j.rem as u16;
                                    lig_stack.push(LigItem { ch: cur_r, is_char: false, lig_ptr: None });
                                }
                                7 | 11 => {
                                    wrapup!(false);
                                    cur_q = self.cur_list.list.len();
                                    cur_l = j.rem as u16;
                                    main_i = self.fonts[main_f].char_info(cur_l);
                                    lig_present = true;
                                }
                                _ => {
                                    cur_l = j.rem as u16;
                                    lig_present = true;
                                    st = if lig_stack.is_empty() { St::Wrapup } else { St::Move1 };
                                    break;
                                }
                            }
                            if j.op > 4 && j.op != 7 {
                                st = St::Wrapup;
                                break;
                            }
                            if cur_l < NON_CHAR {
                                st = St::LigLoop;
                                break;
                            }
                            k = self.fonts[main_f].bchar_label;
                            continue;
                        }
                        if j.skip == 0 {
                            k += 1;
                        } else {
                            if j.skip >= STOP_FLAG {
                                st = St::Wrapup;
                                break;
                            }
                            k += j.skip as usize + 1;
                        }
                    }
                }
                St::MoveLig => {
                    let top = lig_stack.pop().unwrap();
                    let main_p = top.lig_ptr;
                    if let Some(c) = main_p {
                        self.cur_list.list.push(Node::Char { font: main_f as u16, ch: c });
                    }
                    main_i = self.fonts[main_f].char_info(cur_l);
                    lig_present = true;
                    if lig_stack.is_empty() {
                        if main_p.is_some() {
                            st = St::Lookahead;
                            continue;
                        }
                        cur_r = bchar;
                    } else {
                        cur_r = lig_stack.last().unwrap().ch;
                    }
                    st = St::LigLoop;
                }
            }
        }
    }

    fn font_space_glue(&self, f: usize) -> Glue {
        let font = &self.fonts[f];
        Glue { width: font.param(2), stretch: font.param(3), shrink: font.param(4), ..Glue::ZERO }
    }

    fn append_normal_space(&mut self) {
        let ss = self.eq.glue[glue::SPACE_SKIP];
        let n = if ss.is_zero() { Node::new_glue(self.font_space_glue(self.eq.cur_font)) } else { Node::new_param_glue(ss, glue::SPACE_SKIP) };
        self.tail_append(n);
    }

    fn app_space(&mut self) {
        let sf = self.cur_list.space_factor;
        let xs = self.eq.glue[glue::XSPACE_SKIP];
        let q = if sf >= 2000 && !xs.is_zero() {
            Node::new_param_glue(xs, glue::XSPACE_SKIP)
        } else {
            let ss = self.eq.glue[glue::SPACE_SKIP];
            let mut g = if !ss.is_zero() { ss } else { self.font_space_glue(self.eq.cur_font) };
            if sf >= 2000 {
                g.width += self.fonts[self.eq.cur_font].param(7);
            }
            let mut e = false;
            g.stretch = xn_over_d(g.stretch, sf, 1000, &mut e).0;
            g.shrink = xn_over_d(g.shrink, 1000, sf, &mut e).0;
            Node::new_glue(g)
        };
        self.tail_append(q);
    }

    pub fn fix_language(&mut self) {
        let l = self.eq.int[int::LANGUAGE];
        let l = if l <= 0 || l > 255 { 0 } else { l };
        if l != self.cur_list.clang {
            let lhm = norm_min(self.eq.int[int::LEFT_HYPHEN_MIN]) as u8;
            let rhm = norm_min(self.eq.int[int::RIGHT_HYPHEN_MIN]) as u8;
            self.tail_append(Node::Whatsit(Whatsit::Language { lang: l, lhm, rhm }));
            self.cur_list.clang = l;
        }
    }

    // ------------------------------------------------------------------
    // Building boxes and lists (§1055–§1135)

    pub fn insert_dollar_sign(&mut self) {
        self.back_input();
        self.cur_tok = Token::Char(MATH_SHIFT, b'$' as u32);
        self.print_err("Missing $ inserted");
        self.help(&[r#"I've inserted a begin-math/end-math symbol since I think"#, r#"you left one out. Proceed, with fingers crossed."#]);
        self.ins_token(self.cur_tok);
        self.error();
    }

    pub fn you_cant(&mut self) {
        self.print_err("You can't use `");
        self.print_cmd_chr(self.cur_cmd, self.cur_chr);
        self.print("' in ");
        self.print_mode(self.mode());
    }

    pub fn privileged(&mut self) -> bool {
        if self.mode() > 0 {
            true
        } else {
            self.report_illegal_case();
            false
        }
    }

    fn its_all_over(&mut self) -> bool {
        if self.privileged() {
            if self.page.list.is_empty() && self.cur_list.list.is_empty() && self.dead_cycles == 0 {
                return true;
            }
            self.back_input();
            let w = self.eq.dimen[dimen::HSIZE];
            self.tail_append(Node::HList(Box::new(BoxNode { width: w, ..BoxNode::default() })));
            self.tail_append(Node::new_glue(Glue::FILL));
            self.tail_append(Node::Penalty(-0o10000000000));
            self.build_page();
        }
        false
    }

    fn append_glue(&mut self) {
        let s = self.cur_chr;
        let g = match s {
            FIL_CODE => Glue::FIL,
            FILL_CODE => Glue::FILL,
            SS_CODE => Glue::SS,
            FIL_NEG_CODE => Glue::FIL_NEG,
            SKIP_CODE => {
                self.scan_glue(GLUE_VAL);
                self.cur_glue
            }
            _ => {
                self.scan_glue(MU_VAL);
                self.cur_glue
            }
        };
        let subtype = if s == MSKIP_CODE { MU_GLUE } else { crate::node::NORMAL };
        self.tail_append(Node::Glue { glue: g, subtype, leader: None, src: 0 });
    }

    fn append_kern(&mut self) {
        let s = self.cur_chr as u8;
        self.scan_dimen(s == MU_GLUE, false, false);
        self.tail_append(Node::Kern { width: self.cur_val, subtype: s, src: 0 });
    }

    pub fn off_save(&mut self) {
        if self.cur_group == BOTTOM_LEVEL {
            self.print_err("Extra ");
            self.help(&[r#"Things are pretty mixed up, but I think the worst is over."#]);
            self.print_cmd_chr(self.cur_cmd, self.cur_chr);
            self.error();
        } else {
            self.back_input();
            self.print_err("Missing ");
            self.help(&[r#"I've inserted something that you may have forgotten."#, r#"(See the <inserted text> above.)"#, r#"With luck, this will get me unwedged. But if you"#, r#"really didn't forget anything, try typing `2' now; then"#, r#"my insertion and my current dilemma will both disappear."#]);
            let toks: Vec<Token> = match self.cur_group {
                SEMI_SIMPLE_GROUP => {
                    self.print_esc("endgroup");
                    vec![Token::Cs(FROZEN_END_GROUP)]
                }
                MATH_SHIFT_GROUP => {
                    self.print_char(b'$');
                    vec![Token::Char(MATH_SHIFT, b'$' as u32)]
                }
                MATH_LEFT_GROUP => {
                    self.print_esc("right.");
                    vec![Token::Cs(FROZEN_RIGHT), Token::Char(OTHER_CHAR, b'.' as u32)]
                }
                _ => {
                    self.print_char(b'}');
                    vec![Token::Char(RIGHT_BRACE, b'}' as u32)]
                }
            };
            self.print(" inserted");
            self.ins_list(&toks);
            self.error();
        }
    }

    fn extra_right_brace(&mut self) {
        self.print_err("Extra }, or forgotten ");
        self.help(&[r#"I've deleted a group-closing symbol because it seems to be"#, r#"spurious, as in `$x}$'. But perhaps the } is legitimate and"#, r#"you forgot something else, as in `\hbox{$x}'. In such cases"#, r#"the way to recover is to insert both the forgotten and the"#, r#"deleted material, e.g., by typing `I$}'."#]);
        match self.cur_group {
            SEMI_SIMPLE_GROUP => self.print_esc("endgroup"),
            MATH_SHIFT_GROUP => self.print_char(b'$'),
            _ => self.print_esc("right"),
        }
        self.error();
        self.align_state += 1;
    }

    pub fn handle_right_brace(&mut self) {
        match self.cur_group {
            SIMPLE_GROUP => {
                self.unsave();
            }
            BOTTOM_LEVEL => {
                self.print_err("Too many }'s");
                self.help(&[r#"You've closed more groups than you opened."#, r#"Such booboos are generally harmless, so keep going."#]);
                self.error();
            }
            SEMI_SIMPLE_GROUP | MATH_SHIFT_GROUP | MATH_LEFT_GROUP => self.extra_right_brace(),
            HBOX_GROUP => self.package(0),
            ADJUSTED_HBOX_GROUP => {
                self.adjust_tail = Some(Vec::new());
                self.pre_adjust_tail = Some(Vec::new());
                self.package(0);
            }
            VBOX_GROUP => {
                self.end_graf();
                self.package(0);
            }
            VTOP_GROUP => {
                self.end_graf();
                self.package(VTOP_CODE);
            }
            INSERT_GROUP => {
                self.end_graf();
                let q = self.eq.glue[glue::SPLIT_TOP_SKIP];
                let d = self.eq.dimen[dimen::SPLIT_MAX_DEPTH];
                let f = self.eq.int[int::FLOATING_PENALTY];
                let g = self.unsave();
                let n = g.saved[0];
                let pre = g.saved.get(1) == Some(&1);
                let list = self.pop_nest();
                let p = self.vpack(list, 0, ADDITIONAL);
                if n < 255 {
                    self.tail_append(Node::Ins { number: n as u16, height: p.height + p.depth, depth: d, split_top: q, float_cost: f, list: p.list });
                } else {
                    self.tail_append(Node::Adjust { list: p.list, pre });
                }
                if self.nest.is_empty() {
                    self.build_page();
                }
            }
            OUTPUT_GROUP => self.resume_page_builder(),
            DISC_GROUP => self.build_discretionary(),
            ALIGN_GROUP => {
                self.back_input();
                self.cur_tok = Token::Cs(FROZEN_CR);
                self.print_err("Missing ");
                self.print_esc("cr");
                self.print(" inserted");
                self.help(&["I'm guessing that you meant to end an alignment here."]);
                self.ins_token(self.cur_tok);
                self.error();
            }
            NO_ALIGN_GROUP => {
                self.end_graf();
                self.unsave();
                crate::align::align_peek(self);
            }
            _ => crate::math::math_right_brace(self),
        }
    }

    /// TeX's `package` (§1086).
    fn package(&mut self, c: u32) {
        let d = self.eq.dimen[dimen::BOX_MAX_DEPTH];
        let g = self.unsave();
        let (ctx, spec, dim) = (g.saved[0], g.saved[1], g.saved[2]);
        let cur_box = if self.mode() == -HMODE {
            let list = self.pop_nest();
            Node::HList(Box::new(self.hpack(list, dim, spec as u8)))
        } else {
            let list = self.pop_nest();
            let mut b = self.vpackage(list, dim, spec as u8, d);
            if c == VTOP_CODE {
                let mut h = 0;
                if let Some(p) = b.list.first() {
                    h = match p {
                        Node::HList(x) | Node::VList(x) => x.height,
                        Node::Rule { height, .. } => *height,
                        _ => 0,
                    };
                }
                b.depth = b.depth - h + b.height;
                b.height = h;
            }
            Node::VList(Box::new(b))
        };
        self.box_end(ctx, Some(cur_box));
    }

    /// TeX's `box_end` (§1075).
    pub fn box_end(&mut self, box_context: i32, cur_box: Option<Node>) {
        if box_context < BOX_FLAG {
            let Some(mut b) = cur_box else { return };
            if let Some(bx) = b.as_box_mut() {
                bx.shift = box_context;
            }
            if self.mode().abs() == VMODE {
                if let Some(pre) = self.pre_adjust_tail.take() {
                    self.cur_list.list.extend(pre);
                }
                self.append_to_vlist(b);
                if let Some(adj) = self.adjust_tail.take() {
                    self.cur_list.list.extend(adj);
                }
                if self.mode() > 0 {
                    self.build_page();
                }
            } else {
                if self.mode().abs() == HMODE {
                    self.cur_list.space_factor = 1000;
                    self.tail_append(b);
                } else {
                    crate::math::append_box_noad(self, b);
                }
            }
        } else if box_context < SHIP_OUT_FLAG {
            let (n, global) = if box_context < GLOBAL_BOX_FLAG { (box_context - BOX_FLAG, false) } else { (box_context - GLOBAL_BOX_FLAG, true) };
            self.eq_define(Slot::Box(n as usize), Value::Box(cur_box.map(Box::new)), global);
        } else if let Some(b) = cur_box {
            if box_context > SHIP_OUT_FLAG {
                loop {
                    self.get_x_token();
                    if self.cur_cmd != SPACER && self.cur_cmd != RELAX {
                        break;
                    }
                }
                if (self.cur_cmd == HSKIP && self.mode().abs() != VMODE) || (self.cur_cmd == VSKIP && self.mode().abs() == VMODE) {
                    self.append_glue();
                    let st = (box_context - (LEADER_FLAG - A_LEADERS as i32)) as u8;
                    if let Some(Node::Glue { subtype, leader, .. }) = self.cur_list.list.last_mut() {
                        *subtype = st;
                        *leader = Some(Box::new(b));
                    }
                } else {
                    self.print_err("Leaders not followed by proper glue");
                    self.help(&[r#"You should say `\leaders <box or rule><hskip or vskip>'."#, r#"I found the <box or rule>, but there's no suitable"#, r#"<hskip or vskip>, so I'm ignoring these leaders."#]);
                    self.back_error();
                }
            } else {
                self.ship_out(b);
            }
        }
    }

    /// TeX's `begin_box` (§1079).
    pub fn begin_box(&mut self, box_context: i32) {
        let cur_box: Option<Node>;
        match self.cur_chr {
            BOX_CODE => {
                self.scan_register_num();
                cur_box = self.eq.boxes[self.cur_val as usize].take().map(|b| *b);
            }
            COPY_CODE => {
                self.scan_register_num();
                cur_box = self.eq.boxes[self.cur_val as usize].as_deref().cloned();
            }
            LAST_BOX_CODE => {
                let mut cb = None;
                if self.mode().abs() == MMODE {
                    self.you_cant();
                    self.error();
                } else if self.mode() == VMODE && self.cur_list.list.is_empty() && self.nest.is_empty() {
                    self.you_cant();
                    self.error();
                } else if matches!(self.cur_list.list.last(), Some(Node::HList(_) | Node::VList(_))) && !self.tail_in_disc() {
                    let mut b = self.cur_list.list.pop().unwrap();
                    if let Some(bx) = b.as_box_mut() {
                        bx.shift = 0;
                    }
                    cb = Some(b);
                }
                cur_box = cb;
            }
            VSPLIT_CODE => {
                self.scan_register_num();
                let n = self.cur_val as usize;
                if !self.scan_keyword("to") {
                    self.print_err("Missing `to' inserted");
                    self.help(&[r#"I'm working on `\vsplit<box number> to <dimen>';"#, r#"will look for the <dimen> next."#]);
                    self.error();
                }
                self.scan_normal_dimen();
                cur_box = self.vsplit(n, self.cur_val);
            }
            _ => {
                let mut k = self.cur_chr as i32 - VTOP_CODE as i32;
                if k == HMODE {
                    if box_context < BOX_FLAG && self.mode().abs() == VMODE {
                        self.scan_spec(ADJUSTED_HBOX_GROUP, Some(box_context));
                    } else {
                        self.scan_spec(HBOX_GROUP, Some(box_context));
                    }
                } else {
                    if k == VMODE {
                        self.scan_spec(VBOX_GROUP, Some(box_context));
                    } else {
                        self.scan_spec(VTOP_GROUP, Some(box_context));
                        k = VMODE;
                    }
                    self.normal_paragraph();
                }
                self.push_nest();
                self.cur_list.mode = -k;
                if k == VMODE {
                    self.cur_list.prev_depth = IGNORE_DEPTH;
                    if let Some(t) = self.eq.toks[toks::EVERY_VBOX].clone() {
                        self.begin_token_list(t, EVERY_VBOX_TEXT);
                    }
                } else {
                    self.cur_list.space_factor = 1000;
                    if let Some(t) = self.eq.toks[toks::EVERY_HBOX].clone() {
                        self.begin_token_list(t, EVERY_HBOX_TEXT);
                    }
                }
                return;
            }
        }
        self.box_end(box_context, cur_box);
    }

    /// Is the tail of the current list part of a discretionary's replacement text?
    fn tail_in_disc(&self) -> bool {
        let list = &self.cur_list.list;
        let n = list.len();
        let mut i = 0;
        while i < n {
            if let Node::Disc { replace, .. } = &list[i] {
                let p = i + *replace as usize;
                if p == n - 1 && *replace > 0 {
                    return true;
                }
                i = p + 1;
            } else {
                i += 1;
            }
        }
        false
    }

    /// TeX's `scan_spec` (§645): `to`/`spread`, then opens the group.
    pub fn scan_spec(&mut self, c: u8, context: Option<i32>) {
        let spec_code: i32;
        if self.scan_keyword("to") {
            spec_code = EXACTLY as i32;
            self.scan_normal_dimen();
        } else if self.scan_keyword("spread") {
            spec_code = ADDITIONAL as i32;
            self.scan_normal_dimen();
        } else {
            spec_code = ADDITIONAL as i32;
            self.cur_val = 0;
        }
        let v = self.cur_val;
        self.new_save_level(c);
        let s = self.group_saved();
        s.push(context.unwrap_or(0));
        s.push(spec_code);
        s.push(v);
        self.scan_left_brace();
    }

    /// TeX's `scan_box` (§1084).
    pub fn scan_box(&mut self, box_context: i32) {
        loop {
            self.get_x_token();
            if self.cur_cmd != SPACER && self.cur_cmd != RELAX {
                break;
            }
        }
        if self.cur_cmd == MAKE_BOX {
            self.begin_box(box_context);
        } else if box_context >= LEADER_FLAG && (self.cur_cmd == HRULE || self.cur_cmd == VRULE) {
            let r = self.scan_rule_spec();
            self.box_end(box_context, Some(r));
        } else {
            self.print_err("A <box> was supposed to be here");
            self.help(&[r#"I was expecting to see \hbox or \vbox or \copy or \box or"#, r#"something like that. So you might find something missing in"#, r#"your output. But keep trying; you can fix this later."#]);
            self.back_error();
        }
    }

    pub fn normal_paragraph(&mut self) {
        if self.eq.int[int::LOOSENESS] != 0 {
            self.eq_define(Slot::Int(int::LOOSENESS), Value::Int(0), false);
        }
        if self.eq.dimen[dimen::HANG_INDENT] != 0 {
            self.eq_define(Slot::Dimen(dimen::HANG_INDENT), Value::Int(0), false);
        }
        if self.eq.int[int::HANG_AFTER] != 1 {
            self.eq_define(Slot::Int(int::HANG_AFTER), Value::Int(1), false);
        }
        if self.eq.par_shape.is_some() {
            self.eq_define(Slot::ParShape, Value::Shape(None), false);
        }
        if self.eq.etex_pens[crate::eqtb::INTER_LINE_PENALTIES].is_some() {
            self.eq_define(Slot::EtexPen(crate::eqtb::INTER_LINE_PENALTIES as u8), Value::Pens(None), false);
        }
    }

    pub fn new_graf(&mut self, indented: bool) {
        self.cur_list.prev_graf = 0;
        if self.mode() == VMODE || !self.cur_list.list.is_empty() {
            let g = self.eq.glue[glue::PAR_SKIP];
            self.tail_append(Node::new_param_glue(g, glue::PAR_SKIP));
        }
        self.push_nest();
        self.cur_list.mode = HMODE;
        self.cur_list.space_factor = 1000;
        let l = self.eq.int[int::LANGUAGE];
        let cur_lang = if l <= 0 || l > 255 { 0 } else { l };
        self.cur_list.clang = cur_lang;
        self.cur_list.prev_graf = (norm_min(self.eq.int[int::LEFT_HYPHEN_MIN]) * 0o100 + norm_min(self.eq.int[int::RIGHT_HYPHEN_MIN])) * 0o200000 + cur_lang;
        if indented {
            let w = self.eq.dimen[dimen::PAR_INDENT];
            self.tail_append(Node::HList(Box::new(BoxNode { width: w, ..BoxNode::default() })));
        }
        if let Some(t) = self.eq.toks[toks::EVERY_PAR].clone() {
            self.begin_token_list(t, EVERY_PAR_TEXT);
        }
        if self.nest.len() == 1 {
            self.build_page();
        }
    }

    fn indent_in_hmode(&mut self) {
        if self.cur_chr == 1 {
            let w = self.eq.dimen[dimen::PAR_INDENT];
            let p = Node::HList(Box::new(BoxNode { width: w, ..BoxNode::default() }));
            if self.mode().abs() == HMODE {
                self.cur_list.space_factor = 1000;
                self.tail_append(p);
            } else {
                crate::math::append_box_noad(self, p);
            }
        }
    }

    fn head_for_vmode(&mut self) {
        if self.mode() < 0 {
            if self.cur_cmd != HRULE {
                self.off_save();
            } else {
                self.print_err("You can't use `");
                self.help(&[r#"To put a horizontal rule in an hbox or an alignment,"#, r#"you should use \leaders or \hrulefill (see The TeXbook)."#]);
                self.print_esc("hrule");
                self.print("' here except with leaders");
                self.error();
            }
        } else {
            self.back_input();
            self.cur_tok = Token::Cs(self.par_cs);
            self.ins_token(self.cur_tok);
        }
    }

    pub fn end_graf(&mut self) {
        if self.mode() == HMODE {
            if self.cur_list.list.is_empty() {
                self.pop_nest();
            } else {
                self.line_break(false);
            }
            self.normal_paragraph();
            self.error_count = 0;
        }
    }

    fn begin_insert_or_adjust(&mut self) {
        if self.cur_cmd == VADJUST {
            self.cur_val = 255;
        } else {
            self.scan_eight_bit_int();
            if self.cur_val == 255 {
                self.print_err("You can't ");
                self.help(&[r#"I'm changing to \insert0; box 255 is special."#]);
                self.print_esc("insert");
                self.print_int(255);
                self.error();
                self.cur_val = 0;
            }
        }
        let v = self.cur_val;
        // pdfTeX: `\vadjust pre`
        let pre = if self.etex { Some((self.cur_cmd == VADJUST && self.scan_keyword("pre")) as i32) } else { None };
        self.new_save_level(INSERT_GROUP);
        self.group_saved().push(v);
        if let Some(pre) = pre {
            self.group_saved().push(pre);
        }
        self.scan_left_brace();
        self.normal_paragraph();
        self.push_nest();
        self.cur_list.mode = -VMODE;
        self.cur_list.prev_depth = IGNORE_DEPTH;
    }

    fn make_mark(&mut self) {
        let class = if self.cur_chr == 0 {
            0
        } else {
            self.scan_register_num();
            self.cur_val as u16
        };
        let (t, _) = self.scan_toks(false, true);
        self.tail_append(Node::Mark { class, toks: t.into() });
    }

    fn append_penalty(&mut self) {
        self.scan_int();
        self.tail_append(Node::Penalty(self.cur_val));
        if self.mode() == VMODE {
            self.build_page();
        }
    }

    fn delete_last(&mut self) {
        let want = self.cur_chr;
        if self.mode() == VMODE && self.cur_list.list.is_empty() && self.nest.is_empty() {
            if want != 10 || self.page.last_glue.is_some() {
                self.you_cant();
                self.error();
            }
            return;
        }
        let ok = match self.cur_list.list.last() {
            Some(Node::Glue { .. }) => want == 10,
            Some(Node::Kern { .. }) => want == 11,
            Some(Node::Penalty(_)) => want == 12,
            _ => false,
        };
        if ok && !self.tail_in_disc() {
            self.cur_list.list.pop();
        }
    }

    fn unpackage(&mut self) {
        let c = self.cur_chr;
        if c > COPY_CODE {
            // e-TeX's \pagediscards and \splitdiscards
            let l = std::mem::take(if c == LAST_BOX_CODE { &mut self.page_disc } else { &mut self.split_disc });
            self.cur_list.list.extend(l.into_iter().filter(|n| !matches!(n, Node::MarginKern { .. })));
            return;
        }
        self.scan_register_num();
        let n = self.cur_val as usize;
        let am = self.mode().abs();
        let ok = match self.eq.boxes[n].as_deref() {
            None => return,
            Some(Node::VList(_)) => am == VMODE,
            Some(Node::HList(_)) => am == HMODE,
            _ => false,
        };
        if !ok {
            self.print_err("Incompatible list can't be unboxed");
            self.help(&[r#"Sorry, Pandora. (You sneaky devil.)"#, r#"I refuse to unbox an \hbox in vertical mode or vice versa."#, r#"And I can't open any boxes in math mode."#]);
            self.error();
            return;
        }
        let list = if c == COPY_CODE {
            self.eq.boxes[n].as_deref().unwrap().as_box().unwrap().list.clone()
        } else {
            let b = self.eq.boxes[n].take().unwrap();
            match *b {
                Node::HList(bx) | Node::VList(bx) => bx.list,
                _ => Vec::new(),
            }
        };
        // pdfTeX drops margin kerns from unboxed material.
        self.cur_list.list.extend(list.into_iter().filter(|n| !matches!(n, Node::MarginKern { .. })));
    }

    fn append_italic_correction(&mut self) {
        let (f, c) = match self.cur_list.list.last() {
            Some(Node::Char { font, ch }) => (*font as usize, *ch),
            Some(Node::Lig { font, ch, .. }) => (*font as usize, *ch),
            _ => return,
        };
        let w = self.fonts[f].char_italic(c);
        self.tail_append(Node::Kern { width: w, subtype: EXPLICIT, src: 0 });
    }

    fn append_discretionary(&mut self) {
        let mut pre = Vec::new();
        if self.cur_chr == 1 {
            let c = self.fonts[self.eq.cur_font].hyphen_char;
            if (0..256).contains(&c) {
                if let Some(n) = self.new_character(self.eq.cur_font, c as u32) {
                    pre.push(n);
                }
            }
            self.tail_append(Node::Disc { pre, post: Vec::new(), replace: 0 });
        } else {
            self.tail_append(Node::Disc { pre, post: Vec::new(), replace: 0 });
            self.new_save_level(DISC_GROUP);
            self.group_saved().push(0);
            self.scan_left_brace();
            self.push_nest();
            self.cur_list.mode = -HMODE;
            self.cur_list.space_factor = 1000;
        }
    }

    fn build_discretionary(&mut self) {
        let g = self.unsave();
        let k = g.saved[0];
        // §1121: prune the list
        let mut list = std::mem::take(&mut self.cur_list.list);
        let mut cut = None;
        for (i, n) in list.iter().enumerate() {
            let ok = matches!(n, Node::Char { .. } | Node::HList(_) | Node::VList(_) | Node::Rule { .. } | Node::Kern { .. } | Node::Lig { .. });
            if !ok {
                cut = Some(i);
                break;
            }
        }
        if let Some(i) = cut {
            self.print_err("Improper discretionary list");
            self.help(&[r#"Discretionary lists must contain only boxes and kerns."#]);
            self.error();
            let rest: Vec<Node> = list.drain(i..).collect();
            let old = self.begin_diagnostic();
            self.print_nl("The following discretionary sublist has been deleted:");
            self.show_box_list(&rest);
            self.end_diagnostic(true, old);
        }
        let n = list.len();
        self.pop_nest();
        match k {
            0 | 1 => {
                if let Some(Node::Disc { pre, post, .. }) = self.cur_list.list.last_mut() {
                    if k == 0 {
                        *pre = list;
                    } else {
                        *post = list;
                    }
                }
            }
            _ => {
                let mut n = n;
                if n > 0 && self.mode().abs() == MMODE {
                    self.print_err("Illegal math ");
                    self.help(&[r#"Sorry: The third part of a discretionary break must be"#, r#"empty, in math formulas. I had to delete your third part."#]);
                    self.print_esc("discretionary");
                    self.error();
                    n = 0;
                } else {
                    if n > 255 {
                        self.print_err("Discretionary list is too long");
                        self.help(&[r#"Wow---I never thought anybody would tweak me here."#, r#"You can't seriously need such a huge discretionary list?"#]);
                        self.error();
                    }
                    if let Some(Node::Disc { replace, .. }) = self.cur_list.list.last_mut() {
                        if n <= 255 {
                            *replace = n as u16;
                        }
                    }
                    self.cur_list.list.extend(list);
                }
                let _ = n;
                return;
            }
        }
        self.new_save_level(DISC_GROUP);
        self.group_saved().push(k + 1);
        self.scan_left_brace();
        self.push_nest();
        self.cur_list.mode = -HMODE;
        self.cur_list.space_factor = 1000;
    }

    fn make_accent(&mut self) {
        self.scan_char_num();
        let f = self.eq.cur_font;
        let Some(p) = self.new_character(f, self.cur_val as u32) else { return };
        let x = self.fonts[f].param(5);
        let s = self.fonts[f].param(1) as f64 / 65536.0;
        let pc = if let Node::Char { ch, .. } = p { ch } else { 0 };
        let a = self.fonts[f].char_width(pc);
        self.do_assignments();
        let f2 = self.eq.cur_font;
        let q = if matches!(self.cur_cmd, LETTER | OTHER_CHAR | CHAR_GIVEN) {
            self.new_character(f2, self.cur_chr)
        } else if self.cur_cmd == CHAR_NUM {
            self.scan_char_num();
            self.new_character(f2, self.cur_val as u32)
        } else {
            self.back_input();
            None
        };
        if let Some(q) = q {
            let t = self.fonts[f2].param(1) as f64 / 65536.0;
            let qc = if let Node::Char { ch, .. } = q { ch } else { 0 };
            let w = self.fonts[f2].char_width(qc);
            let h = self.fonts[f2].char_height(qc);
            let mut pnode = p;
            if h != x {
                let mut b = self.hpack(vec![pnode], 0, ADDITIONAL);
                b.shift = x - h;
                pnode = Node::HList(Box::new(b));
            }
            let delta = ((w - a) as f64 / 2.0 + h as f64 * t - x as f64 * s).round() as Scaled;
            self.tail_append(Node::Kern { width: delta, subtype: ACC_KERN, src: 0 });
            self.tail_append(pnode);
            self.tail_append(Node::Kern { width: -a - delta, subtype: ACC_KERN, src: 0 });
            self.tail_append(q);
        } else {
            self.tail_append(p);
        }
        self.cur_list.space_factor = 1000;
    }

    pub fn do_assignments(&mut self) {
        loop {
            loop {
                self.get_x_token();
                if self.cur_cmd != SPACER && self.cur_cmd != RELAX {
                    break;
                }
            }
            if self.cur_cmd <= MAX_NON_PREFIXED_COMMAND {
                return;
            }
            self.set_box_allowed = false;
            self.prefixed_command();
            self.set_box_allowed = true;
        }
    }

    fn align_error(&mut self) {
        if self.align_state.abs() > 2 {
            self.print_err("Misplaced ");
            self.print_cmd_chr(self.cur_cmd, self.cur_chr);
            if self.cur_tok == Token::Char(TAB_MARK, b'&' as u32) {
                self.help(&[r#"I can't figure out why you would want to use a tab mark"#, r#"here. If you just want an ampersand, the remedy is"#, r#"simple: Just type `I\&' now. But if some right brace"#, r#"up above has ended a previous alignment prematurely,"#, r#"you're probably due for more error messages, and you"#, r#"might try typing `S' now just to see what is salvageable."#]);
            } else {
                self.help(&[r#"I can't figure out why you would want to use a tab mark"#, r#"or \cr or \span just now. If something like a right brace"#, r#"up above has ended a previous alignment prematurely,"#, r#"you're probably due for more error messages, and you"#, r#"might try typing `S' now just to see what is salvageable."#]);
            }
            self.error();
        } else {
            self.back_input();
            if self.align_state < 0 {
                self.print_err("Missing { inserted");
                self.help(&[r#"I've put in what seems to be necessary to fix"#, r#"the current column of the current alignment."#, r#"Try to go on, since this might almost work."#]);
                self.align_state += 1;
                self.cur_tok = Token::Char(LEFT_BRACE, b'{' as u32);
            } else {
                self.print_err("Missing } inserted");
                self.help(&[r#"I've put in what seems to be necessary to fix"#, r#"the current column of the current alignment."#, r#"Try to go on, since this might almost work."#]);
                self.align_state -= 1;
                self.cur_tok = Token::Char(RIGHT_BRACE, b'}' as u32);
            }
            self.ins_token(self.cur_tok);
            self.error();
        }
    }

    // ------------------------------------------------------------------
    // Mode-independent commands (§1265–§1300)

    fn open_or_close_in(&mut self) {
        let c = self.cur_chr;
        self.scan_four_bit_int();
        let n = self.cur_val as usize;
        self.read_open[n] = false;
        self.read_files[n] = None;
        if c != 0 {
            self.scan_optional_equals();
            let name = self.scan_file_name();
            let s = String::from_utf8_lossy(&name).to_string();
            if let Some(p) = self.finder.find(&s, ".tex", "tex/") {
                if let Ok(d) = std::fs::read(&p) {
                    self.read_open[n] = true;
                    self.read_files[n] = Some((d.into(), 0));
                }
            }
        }
    }

    fn issue_message(&mut self) {
        let c = self.cur_chr;
        let (t, _) = self.scan_toks(false, true);
        let s = self.capture(|e| e.token_show(&t));
        if c == 0 {
            if self.term_offset + s.len() > self.max_print_line - 2 {
                self.print_ln();
            } else if self.term_offset > 0 || self.file_offset > 0 {
                self.print_char(b' ');
            }
            self.slow_print(&s);
            self.flush_terminal();
        } else {
            self.print_err("");
            self.slow_print(&s);
            if self.eq.toks[toks::ERR_HELP].as_ref().is_some_and(|t| !t.is_empty()) {
                self.use_err_help = true;
            } else if self.long_help_seen {
                self.help(&["(That was another \\errmessage.)"]);
            } else {
                self.long_help_seen = true;
                self.help(&[
                    "This error message was generated by an \\errmessage",
                    "command, so I can't give any explicit help.",
                    "Pretend that you're Hercule Poirot: Examine all clues,",
                    "and deduce the truth by order and method.",
                ]);
            }
            self.error();
            self.use_err_help = false;
        }
    }

    fn shift_case(&mut self) {
        let b = self.cur_chr as usize;
        let (mut t, _) = self.scan_toks(false, false);
        for tok in t.iter_mut() {
            match tok {
                Token::Char(_, c) if *c < 256 => {
                    let v = self.eq.codes[b][*c as usize];
                    if v != 0 {
                        *c = v as u32;
                    }
                }
                Token::Cs(p) if *p >= ACTIVE_BASE && *p < SINGLE_BASE => {
                    let v = self.eq.codes[b][(*p - ACTIVE_BASE) as usize];
                    if v != 0 {
                        *p = v as u32 + ACTIVE_BASE;
                    }
                }
                _ => {}
            }
        }
        self.back_list(&t);
    }

    fn show_whatever(&mut self) {
        let mut is_box = false;
        let mut old = self.selector;
        match self.cur_chr {
            SHOW_CODE => {
                self.get_token();
                self.print_nl("> ");
                if self.cur_cs != 0 {
                    self.sprint_cs(self.cur_cs);
                    self.print_char(b'=');
                }
                self.print_meaning();
            }
            SHOW_BOX_CODE => {
                self.scan_register_num();
                let n = self.cur_val as usize;
                old = self.begin_diagnostic();
                self.print_nl("> \\box");
                self.print_int(n as i64);
                self.print_char(b'=');
                match self.eq.boxes[n].clone() {
                    None => self.print("void"),
                    Some(b) => self.show_box(&b),
                }
                is_box = true;
            }
            SHOW_THE_CODE | SHOW_TOKENS => {
                let t = self.the_toks();
                self.print_nl("> ");
                self.token_show(&t);
            }
            SHOW_GROUPS => {
                old = self.begin_diagnostic();
                self.show_save_groups();
                is_box = true;
            }
            SHOW_IFS => {
                old = self.begin_diagnostic();
                self.show_ifs();
                is_box = true;
            }
            _ => {
                old = self.begin_diagnostic();
                self.show_activities();
                is_box = true;
            }
        }
        if is_box {
            self.end_diagnostic(true, old);
            self.print_err("OK");
            if self.selector == crate::engine::TERM_AND_LOG && self.eq.int[int::TRACING_ONLINE] <= 0 {
                self.selector = crate::engine::TERM_ONLY;
                self.print(" (see the transcript file)");
                self.selector = crate::engine::TERM_AND_LOG;
            }
        }
        self.error();
        self.error_count -= 1;
        self.history_errors -= 1;
    }

    pub fn show_activities(&mut self) {
        self.print_nl("");
        self.print_ln();
        let mut levels: Vec<crate::engine::ListState> = self.nest.clone();
        levels.push(self.cur_list.clone());
        for p in (0..levels.len()).rev() {
            let st = &levels[p];
            let m = st.mode;
            self.print_nl("### ");
            self.print_mode(m);
            self.print(" entered at line ");
            self.print_int(st.mode_line.abs() as i64);
            if m == HMODE && st.prev_graf != 0o40600000 {
                self.print(" (language");
                self.print_int((st.prev_graf % 0o200000) as i64);
                self.print(":hyphenmin");
                self.print_int((st.prev_graf / 0o20000000) as i64);
                self.print_char(b',');
                self.print_int(((st.prev_graf / 0o200000) % 0o100) as i64);
                self.print_char(b')');
            }
            if st.mode_line < 0 {
                self.print(" (\\output routine)");
            }
            if p == 0 {
                self.show_page_status();
                if !st.list.is_empty() {
                    self.print_nl("### recent contributions:");
                }
            }
            let l = st.list.clone();
            self.show_box_list(&l);
            match m.abs() / (MAX_COMMAND as i32 + 1) {
                0 => {
                    self.print_nl("prevdepth ");
                    if st.prev_depth <= IGNORE_DEPTH {
                        self.print("ignored");
                    } else {
                        self.print_scaled(st.prev_depth);
                    }
                    if st.prev_graf != 0 {
                        self.print(", prevgraf ");
                        self.print_int(st.prev_graf as i64);
                        self.print(" line");
                        if st.prev_graf != 1 {
                            self.print_char(b's');
                        }
                    }
                }
                1 => {
                    self.print_nl("spacefactor ");
                    self.print_int(st.space_factor as i64);
                    if m > 0 && st.clang > 0 {
                        self.print(", current language ");
                        self.print_int(st.clang as i64);
                    }
                }
                2 => {
                    if let Some(f) = &st.incompleat {
                        let f = Node::Fraction(f.clone());
                        self.print_nl("this will begin denominator of:");
                        self.show_box_list(&[f]);
                    }
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------------
    // Extensions (§1340–§1378)

    fn do_extension(&mut self) {
        match self.cur_chr {
            OPEN_NODE => {
                self.scan_four_bit_int();
                let s = self.cur_val as u8;
                self.scan_optional_equals();
                let name = self.scan_file_name();
                self.tail_append(Node::Whatsit(Whatsit::Open { stream: s, name }));
            }
            WRITE_NODE => {
                let k = self.cur_cs;
                let s = self.scan_write_stream();
                self.cur_cs = k;
                let (t, _) = self.scan_toks(false, false);
                self.tail_append(Node::Whatsit(Whatsit::Write { stream: s, toks: t.into() }));
            }
            CLOSE_NODE => {
                let s = self.scan_write_stream();
                self.tail_append(Node::Whatsit(Whatsit::Close { stream: s }));
            }
            SPECIAL_NODE => {
                if self.etex && self.scan_keyword("shipout") {
                    let (t, _) = self.scan_toks(false, false);
                    self.tail_append(Node::Whatsit(Whatsit::LateSpecial { toks: t.into() }));
                } else {
                    let (t, _) = self.scan_toks(false, true);
                    self.tail_append(Node::Whatsit(Whatsit::Special { toks: t.into() }));
                }
            }
            IMMEDIATE_CODE => {
                self.get_x_token();
                if self.cur_cmd == EXTENSION && self.cur_chr <= CLOSE_NODE {
                    let n = self.cur_list.list.len();
                    self.do_extension();
                    if self.cur_list.list.len() > n {
                        if let Some(Node::Whatsit(w)) = self.cur_list.list.pop() {
                            self.out_what(&w);
                        }
                    }
                } else {
                    self.back_input();
                }
            }
            SET_LANGUAGE_CODE => {
                if self.mode().abs() != HMODE {
                    self.report_illegal_case();
                } else {
                    self.scan_int();
                    let l = if self.cur_val <= 0 || self.cur_val > 255 { 0 } else { self.cur_val };
                    self.cur_list.clang = l;
                    let lhm = norm_min(self.eq.int[int::LEFT_HYPHEN_MIN]) as u8;
                    let rhm = norm_min(self.eq.int[int::RIGHT_HYPHEN_MIN]) as u8;
                    self.tail_append(Node::Whatsit(Whatsit::Language { lang: l, lhm, rhm }));
                }
            }
            c => self.do_pdf_extension(c),
        }
    }

    fn scan_write_stream(&mut self) -> i32 {
        self.scan_int();
        if self.cur_val < 0 {
            17
        } else if self.cur_val == 18 && self.etex {
            // web2c keeps stream 18 for \write18 (shell escape).
            18
        } else if self.cur_val > 15 {
            16
        } else {
            self.cur_val
        }
    }

    /// TeX's `out_what` for \openout, \write, \closeout (§1373).
    pub fn out_what(&mut self, w: &Whatsit) {
        match w {
            Whatsit::Write { stream, toks } => self.write_out(*stream, toks),
            Whatsit::Open { stream, name } => {
                let j = *stream as usize;
                self.close_write(j);
                if j >= 16 {
                    return;
                }
                let mut n = name.clone();
                if !n.contains(&b'.') {
                    n.extend_from_slice(b".tex");
                }
                // TeX Live's open_out_name_ok: a refused name ends the job in nonstop mode.
                if !crate::files::out_name_ok(&String::from_utf8_lossy(&n)) {
                    self.print_err("I can't write on file `");
                    self.print_bytes(&n);
                    self.print("'.");
                    self.print_nl("Please type another output file name");
                    self.fatal_error("*** (job aborted, file error in nonstop mode)");
                    return;
                }
                // TeX Live's log_openout
                let old = self.selector;
                self.selector = if self.eq.int[int::TRACING_ONLINE] <= 0 { crate::engine::LOG_ONLY } else { crate::engine::TERM_AND_LOG };
                self.print_nl("\\openout");
                self.print_int(j as i64);
                self.print(" = `");
                // TeX Live's print_file_name quotes a name with spaces.
                let q = n.contains(&b' ');
                if q {
                    self.print_char(b'"');
                }
                self.print_bytes(&n);
                if q {
                    self.print_char(b'"');
                }
                self.print("'.");
                self.print_nl("");
                self.print_ln();
                self.selector = old;
                self.write_open[j] = true;
                self.write_names[j] = n;
                self.write_files[j].clear();
            }
            Whatsit::Close { stream } => {
                let j = *stream as usize;
                if j < 16 {
                    self.close_write(j);
                }
            }
            _ => {}
        }
    }

    pub fn close_write(&mut self, j: usize) {
        if j < 16 && self.write_open[j] {
            let name = std::mem::take(&mut self.write_names[j]);
            let data = std::mem::take(&mut self.write_files[j]);
            let path = self.finder.cwd.join(String::from_utf8_lossy(&name).as_ref());
            let _ = std::fs::write(&path, &data);
            // A later \input of the file must see what was just written.
            let before = self.file_cache.remove(&path);
            self.overwritten.entry(path).or_insert(before);
            self.output_files.push((name, data));
            self.write_open[j] = false;
        }
    }

    /// TeX's `write_out` (§1370).
    pub fn write_out(&mut self, stream: i32, toks: &TokList) {
        let q = self.expand_write_toks(toks);
        let old = self.selector;
        let j = stream as usize;
        if j == 18 && self.etex {
            // web2c's \write18 in restricted mode, as pdflatex runs by default.
            let cmd = self.capture(|e| e.token_show(&q));
            self.selector = if self.eq.int[int::TRACING_ONLINE] <= 0 { crate::engine::LOG_ONLY } else { crate::engine::TERM_AND_LOG };
            self.print_nl("runsystem(");
            self.print_bytes(&cmd);
            self.print(")...");
            match crate::shell::run_restricted(&cmd, &self.finder.cwd) {
                crate::shell::Outcome::QuoteError => self.print("quotation error in system command"),
                crate::shell::Outcome::Disabled => self.print("disabled (restricted)"),
                crate::shell::Outcome::Ran => self.print("executed safely (allowed)"),
            }
            self.print_char(b'.');
            self.print_nl("");
            self.print_ln();
            self.selector = old;
            return;
        }
        if j < 16 && self.write_open[j] {
            self.selector = j as u8;
        } else {
            if j == 17 && self.selector == crate::engine::TERM_AND_LOG {
                self.selector = crate::engine::LOG_ONLY;
            }
            self.print_nl("");
        }
        self.token_show(&q);
        self.print_ln();
        self.selector = old;
    }

    /// §1371: expands the token list of a \write (or a late \pdfliteral).
    pub fn expand_write_toks(&mut self, toks: &TokList) -> Vec<Token> {
        self.ins_list(&[Token::Char(RIGHT_BRACE, b'}' as u32), Token::Cs(END_WRITE)]);
        self.begin_token_list(toks.clone(), WRITE_TEXT);
        self.ins_list(&[Token::Char(LEFT_BRACE, b'{' as u32)]);
        let old_mode = self.cur_list.mode;
        self.cur_list.mode = 0;
        self.cur_cs = self.write_cs;
        let (q, _) = self.scan_toks(false, true);
        self.get_token();
        if self.cur_tok != Token::Cs(END_WRITE) {
            self.print_err("Unbalanced write command");
            self.help(&[r#"On this page there's a \write with fewer real {'s than }'s."#, r#"I can't handle that very well; good luck."#]);
            self.error();
            loop {
                self.get_token();
                if self.cur_tok == Token::Cs(END_WRITE) || self.stop_requested {
                    break;
                }
            }
        }
        self.cur_list.mode = old_mode;
        self.end_token_list();
        q
    }
}

pub const EXACTLY: u8 = 0;
pub const ADDITIONAL: u8 = 1;

#[allow(dead_code)]
fn _unused(_: eqtb::Eqtb) {}
