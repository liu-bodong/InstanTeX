//! Expansion: macros, \csname, \string, \the, \expandafter, \noexpand, \input (tex.web §366–§401).

use crate::cmd::*;
use crate::engine::{Engine, NEW_STRING};
use crate::eqtb::int;
use crate::input::*;
use crate::token::*;
use std::rc::Rc;

impl Engine {
    /// TeX's `expand` (§366), with web2c's limit on its nesting.
    pub fn expand(&mut self) {
        self.expand_depth += 1;
        if self.expand_depth >= crate::engine::capacity::EXPAND_DEPTH {
            self.overflow("expansion depth", crate::engine::capacity::EXPAND_DEPTH as usize);
            self.expand_depth -= 1;
            return;
        }
        self.expand_inner();
        self.expand_depth -= 1;
    }

    #[inline(always)]
    fn expand_inner(&mut self) {
        let cv_backup = self.cur_val;
        let cvl_backup = self.cur_val_level;
        let radix_backup = self.radix;
        let co_backup = self.cur_order;
        let save_glue = self.cur_glue;
        if self.cur_cmd < CALL {
            if self.eq.int[int::TRACING_COMMANDS] > 1 {
                self.show_cur_cmd_chr();
            }
            match self.cur_cmd {
                TOP_BOT_MARK => {
                    let t = (self.cur_chr % MARKS_CODE) as usize;
                    if self.cur_chr >= MARKS_CODE {
                        self.scan_register_num();
                    } else {
                        self.cur_val = 0;
                    }
                    let m = if self.cur_val == 0 { self.cur_mark[t].clone() } else { self.marks.get(&(self.cur_val as u16)).and_then(|c| c[t].clone()) };
                    if let Some(m) = m {
                        self.begin_token_list(m, MARK_TEXT);
                    }
                }
                EXPAND_AFTER if self.cur_chr != 0 => {
                    // \unless: negate a boolean conditional (§1497)
                    self.get_token();
                    if self.cur_cmd == IF_TEST && self.cur_chr != IF_CASE_CODE {
                        self.cur_chr += UNLESS_CODE;
                        if self.eq.int[int::TRACING_COMMANDS] > 1 {
                            self.show_cur_cmd_chr();
                        }
                        self.conditional();
                    } else {
                        self.print_err("You can't use `");
                        self.print_esc("unless");
                        self.print("' before `");
                        self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                        self.print_char(b'\'');
                        self.help(&["Continue, and I'll forget that it ever happened."]);
                        self.back_error();
                    }
                }
                EXPAND_AFTER => {
                    self.get_token();
                    let t = self.cur_tok;
                    self.get_token();
                    if self.cur_cmd > MAX_COMMAND {
                        self.expand();
                    } else {
                        self.back_input();
                    }
                    self.cur_tok = t;
                    self.back_input();
                }
                NO_EXPAND if self.cur_chr == 1 => {
                    // \pdfprimitive
                    let save = self.scanner_status;
                    self.scanner_status = NORMAL;
                    self.get_token();
                    self.scanner_status = save;
                    if let Some(p) = self.prim_copy(self.cur_cs) {
                        let (cmd, chr) = match self.eq.meaning[p as usize] {
                            crate::token::Meaning::Cmd(c, x) => (c, x),
                            _ => unreachable!(),
                        };
                        if cmd > MAX_COMMAND {
                            self.cur_cmd = cmd;
                            self.cur_chr = chr;
                            self.cur_cs = 0;
                            self.cur_tok = Token::Char(cmd, chr);
                            self.expand();
                        } else {
                            let t = self.cur_tok;
                            self.back_input();
                            if let Some(InputLevel::Toks { list, .. }) = self.input.last_mut() {
                                *list = Rc::from(vec![Token::Cs(self.frozen_primitive), t]);
                            }
                        }
                    }
                }
                NO_EXPAND => {
                    let save = self.scanner_status;
                    self.scanner_status = NORMAL;
                    self.get_token();
                    self.scanner_status = save;
                    let t = self.cur_tok;
                    self.back_input();
                    if let Token::Cs(_) = t {
                        // put the dont_expand marker in front of the backed-up token
                        if let Some(InputLevel::Toks { list, .. }) = self.input.last_mut() {
                            *list = Rc::from(vec![Token::Cs(FROZEN_DONT_EXPAND), t]);
                        }
                    }
                }
                CS_NAME => self.cs_name(),
                CONVERT => self.conv_toks(),
                THE => {
                    let toks = self.the_toks();
                    self.ins_list(&toks);
                }
                IF_TEST => self.conditional(),
                FI_OR_ELSE => {
                    if self.eq.int[int::TRACING_IFS] > 0 && self.eq.int[int::TRACING_COMMANDS] <= 1 {
                        self.show_cur_cmd_chr();
                    }
                    if self.cur_chr > self.if_limit {
                        if self.if_limit == IF_CODE {
                            self.insert_relax();
                        } else {
                            self.print_err("Extra ");
                            self.help(&[r#"I'm ignoring this; it doesn't match any \if."#]);
                            self.print_cmd_chr(FI_OR_ELSE, self.cur_chr);
                            self.error();
                        }
                    } else {
                        while self.cur_chr != FI_CODE {
                            self.pass_text();
                        }
                        self.pop_cond();
                    }
                }
                INPUT => {
                    if self.cur_chr == 2 {
                        self.pseudo_start();
                    } else if self.cur_chr > 0 {
                        self.force_eof = true;
                    } else if self.name_in_progress {
                        self.insert_relax();
                    } else {
                        self.start_input();
                    }
                }
                _ => {
                    self.print_err("Undefined control sequence");
                    self.help(&[
                        "The control sequence at the end of the top line",
                        "of your error message was never \\def'ed. If you have",
                        "misspelled it (e.g., `\\hobx'), type `I' and the correct",
                        "spelling (e.g., `I\\hbox'). Otherwise just continue,",
                        "and I'll forget about whatever was undefined.",
                    ]);
                    self.error();
                }
            }
        } else if self.cur_cmd < END_TEMPLATE {
            self.macro_call();
        } else {
            self.cur_tok = Token::Cs(FROZEN_ENDV);
            self.back_input();
        }
        self.cur_val = cv_backup;
        self.cur_val_level = cvl_backup;
        self.radix = radix_backup;
        self.cur_order = co_backup;
        self.cur_glue = save_glue;
    }

    pub fn insert_relax(&mut self) {
        self.cur_tok = Token::Cs(self.cur_cs);
        self.back_input();
        self.cur_tok = Token::Cs(FROZEN_RELAX);
        self.back_input();
        if let Some(InputLevel::Toks { kind, .. }) = self.input.last_mut() {
            *kind = INSERTED;
        }
    }

    /// Scans the characters of a `\csname` up to `\endcsname` (§372), expanding as it goes.
    pub fn scan_cs_name_chars(&mut self) -> Vec<u8> {
        let mut name: Vec<u8> = Vec::with_capacity(32);
        loop {
            self.get_x_token();
            if self.cur_cs != 0 || self.stop_requested || self.cur_cmd == STOP {
                break;
            }
            if self.cur_chr < 256 {
                name.push(self.cur_chr as u8);
            } else {
                name.extend(char::from_u32(self.cur_chr).unwrap_or('?').to_string().bytes());
            }
        }
        if !self.stop_requested && self.cur_cmd != END_CS_NAME {
            self.print_err("Missing ");
            self.help(&[r#"The control sequence marked <to be read again> should"#, r#"not appear between \csname and \endcsname."#]);
            self.print_esc("endcsname");
            self.print(" inserted");
            self.back_input();
            self.error();
        }
        name
    }

    /// The control sequence with this name, if it exists (no new entry is made).
    pub fn lookup_cs_name(&self, name: &[u8]) -> Option<u32> {
        match name.len() {
            0 => Some(NULL_CS),
            1 => Some(SINGLE_BASE + name[0] as u32),
            _ => self.cs_map.get(name).copied(),
        }
    }

    fn cs_name(&mut self) {
        let b = self.is_in_csname;
        self.is_in_csname = true;
        let name = self.scan_cs_name_chars();
        self.is_in_csname = b;
        if self.stop_requested {
            return;
        }
        let cs = self.intern(&name);
        self.cur_cs = cs;
        if matches!(self.eq.meaning[cs as usize], Meaning::Undefined) {
            self.define_cs(cs, Meaning::Cmd(RELAX, 256), false);
        }
        self.cur_tok = Token::Cs(cs);
        self.back_input();
    }

    /// Converts printed bytes to tokens (TeX's `str_toks`).
    pub fn str_toks(s: &[u8]) -> Vec<Token> {
        s.iter().map(|&c| if c == b' ' { SPACE_TOKEN } else { Token::Char(OTHER_CHAR, c as u32) }).collect()
    }

    /// Runs `f` with output going to a fresh string and returns that string.
    pub fn capture<F: FnOnce(&mut Engine)>(&mut self, f: F) -> Vec<u8> {
        let old = self.selector;
        let saved = std::mem::take(&mut self.cur_string);
        self.selector = NEW_STRING;
        f(self);
        self.selector = old;
        std::mem::replace(&mut self.cur_string, saved)
    }

    fn conv_toks(&mut self) {
        let c = self.cur_chr;
        if c > FONT_NAME_CODE && c < JOB_NAME_CODE {
            return self.conv_toks_etex(c);
        }
        match c {
            NUMBER_CODE | ROMAN_NUMERAL_CODE => self.scan_int(),
            STRING_CODE | MEANING_CODE => {
                let save = self.scanner_status;
                self.scanner_status = NORMAL;
                self.get_token();
                self.scanner_status = save;
            }
            FONT_NAME_CODE => self.scan_font_ident(),
            _ => {}
        }
        let s = self.capture(|e| match c {
            NUMBER_CODE => e.print_int(e.cur_val as i64),
            ROMAN_NUMERAL_CODE => e.print_roman_int(e.cur_val),
            STRING_CODE => {
                if e.cur_cs != 0 {
                    e.sprint_cs(e.cur_cs);
                } else {
                    e.print_char(e.cur_chr as u8);
                }
            }
            MEANING_CODE => e.print_meaning(),
            FONT_NAME_CODE => {
                let f = e.cur_val as usize;
                let name = e.fonts[f].name.clone();
                e.print_bytes(&name);
                if e.fonts[f].size != e.fonts[f].dsize {
                    e.print(" at ");
                    e.print_scaled(e.fonts[f].size);
                    e.print("pt");
                }
            }
            _ => {
                let j = e.job_name.clone();
                e.print_bytes(&j);
            }
        });
        let toks = Engine::str_toks(&s);
        self.ins_list(&toks);
    }

    pub fn print_roman_int(&mut self, mut n: i32) {
        let s = b"m2d5c2l5x2v5i";
        let mut j = 0usize;
        let mut v: i32 = 1000;
        loop {
            while n >= v {
                self.print_char(s[j]);
                n -= v;
            }
            if n <= 0 {
                return;
            }
            let mut k = j + 2;
            let mut u = v / (s[k - 1] - b'0') as i32;
            if s[k - 1] == b'2' {
                k += 2;
                u /= (s[k - 1] - b'0') as i32;
            }
            if n + u >= v {
                self.print_char(s[k]);
                n += u;
            } else {
                j += 2;
                v /= (s[j - 1] - b'0') as i32;
            }
        }
    }

    /// TeX's `the_toks` (§465).
    pub fn the_toks(&mut self) -> Vec<Token> {
        if self.cur_chr & 1 == 1 {
            // \unexpanded, \detokenize, \showtokens (pdftex.web §1426)
            let c = self.cur_chr;
            let t = self.scan_general_text();
            if c == 1 {
                return t;
            }
            let s = self.capture(|e| e.token_show(&t));
            return Engine::str_toks(&s);
        }
        self.get_x_token();
        self.scan_something_internal(TOK_VAL, false);
        if self.cur_val_level >= IDENT_VAL {
            if self.cur_val_level == IDENT_VAL {
                let cs = self.fonts[self.cur_val as usize].id_cs;
                return vec![Token::Cs(cs)];
            }
            return match &self.cur_toks {
                Some(t) => t.to_vec(),
                None => Vec::new(),
            };
        }
        let lvl = self.cur_val_level;
        let v = self.cur_val;
        let g = self.cur_glue;
        let s = self.capture(|e| match lvl {
            INT_VAL => e.print_int(v as i64),
            DIMEN_VAL => {
                e.print_scaled(v);
                e.print("pt");
            }
            GLUE_VAL => e.print_spec(&g, "pt"),
            _ => e.print_spec(&g, "mu"),
        });
        Engine::str_toks(&s)
    }

    // ------------------------------------------------------------------
    // Macro calls (§389–§401)

    pub fn macro_call(&mut self) {
        self.check_heap();
        if let Some(m) = self.macro_counts.as_mut() {
            *m.entry(self.cur_cs).or_default() += 1;
        }
        // Arguments are collected in a buffer of their own (macro calls nest
        // while scanning) taken from a pool, so steady-state calls allocate
        // only the argument lists themselves.
        let fresh = self.buf_pool.pop().unwrap_or_default();
        let saved_buf = std::mem::replace(&mut self.scan_buf, fresh);
        self.macro_call_inner();
        let mut used = std::mem::replace(&mut self.scan_buf, saved_buf);
        used.clear();
        self.buf_pool.push(used);
    }

    fn macro_call_inner(&mut self) {
        let save_scanner_status = self.scanner_status;
        let save_warning_index = self.warning_index;
        self.warning_index = self.cur_cs;
        let mac = self.cur_mac().expect("macro_call without macro");
        let toks = &mac.toks;
        let mut r = 0usize;
        let mut n = 0usize;
        let mut pstack: Vec<TokList> = self.pstack_pool.pop().unwrap_or_default();
        if self.eq.int[int::TRACING_MACROS] > 0 {
            let old = self.begin_diagnostic();
            self.print_ln();
            self.print_cs(self.warning_index);
            self.token_show(&mac.toks);
            self.end_diagnostic(false, old);
        }
        if toks[r] != Token::Char(END_MATCH, 0) {
            self.scanner_status = MATCHING;
            let mut unbalance: i32 = 0;
            self.long_state = if mac.long { LONG_CALL } else { CALL };
            let par_token = Token::Cs(self.par_cs);
            let mut match_chr: u32 = 0;
            loop {
                self.scan_buf.clear();
                let mut s: Option<usize>;
                let mut m: usize = 0;
                let mut rbrace_ptr: usize = 0;
                if let Token::Char(MATCH, c) = toks[r] {
                    match_chr = c;
                    r += 1;
                    s = Some(r);
                } else {
                    s = None;
                }
                // Scan a parameter until its delimiter string has been found (§392)
                'cont: loop {
                    self.get_token();
                    if self.stop_requested {
                        self.scanner_status = save_scanner_status;
                        self.warning_index = save_warning_index;
                        return;
                    }
                    if self.cur_tok == toks[r] {
                        // §394
                        r += 1;
                        if matches!(toks[r], Token::Char(MATCH, _) | Token::Char(END_MATCH, 0)) {
                            if self.cur_tok.is_left_brace() {
                                self.align_state -= 1;
                            }
                            break 'cont;
                        }
                        continue 'cont;
                    }
                    // §397: contribute the recently matched tokens
                    if s != Some(r) {
                        match s {
                            None => {
                                self.print_err("Use of ");
                                self.help(&[r#"If you say, e.g., `\def\a1{...}', then you must always"#, r#"put `1' after `\a', since control sequence names are"#, r#"made up of letters only. The macro here has not been"#, r#"followed by the required stuff, so I'm ignoring it."#]);
                                self.sprint_cs(self.warning_index);
                                self.print(" doesn't match its definition");
                                self.error();
                                self.scanner_status = save_scanner_status;
                                self.warning_index = save_warning_index;
                                return;
                            }
                            Some(s0) => {
                                let mut t = s0;
                                loop {
                                    self.scan_buf.push(toks[t]);
                                    m += 1;
                                    let mut u = t + 1;
                                    let mut v = s0;
                                    loop {
                                        if u == r {
                                            if self.cur_tok != toks[v] {
                                                break;
                                            }
                                            r = v + 1;
                                            continue 'cont;
                                        }
                                        if toks[u] != toks[v] {
                                            break;
                                        }
                                        u += 1;
                                        v += 1;
                                    }
                                    t += 1;
                                    if t == r {
                                        break;
                                    }
                                }
                                r = s0;
                            }
                        }
                    }
                    if self.cur_tok == par_token && self.long_state != LONG_CALL {
                        self.report_runaway_argument(&mut unbalance);
                        self.scanner_status = save_scanner_status;
                        self.warning_index = save_warning_index;
                        return;
                    }
                    if self.cur_tok.is_brace() {
                        if self.cur_tok.is_left_brace() {
                            // §399: contribute an entire group
                            unbalance = 1;
                            loop {
                                self.scan_buf.push(self.cur_tok);
                                if self.scan_group_from_list(&mut unbalance, par_token) {
                                    break;
                                }
                                self.get_token();
                                if self.stop_requested {
                                    return;
                                }
                                if self.cur_tok == par_token && self.long_state != LONG_CALL {
                                    self.report_runaway_argument(&mut unbalance);
                                    self.scanner_status = save_scanner_status;
                                    self.warning_index = save_warning_index;
                                    return;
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
                            }
                            rbrace_ptr = self.scan_buf.len();
                            self.scan_buf.push(self.cur_tok);
                        } else {
                            // §395: extra right brace
                            self.back_input();
                            self.print_err("Argument of ");
                            self.help(&[r#"I've run across a `}' that doesn't seem to match anything."#, r#"For example, `\def\a#1{...}' and `\a}' would produce"#, r#"this error. If you simply proceed now, the `\par' that"#, r#"I've just inserted will cause me to report a runaway"#, r#"argument that might be the root of the problem. But if"#, r#"your `}' was spurious, just type `2' and it will go away."#]);
                            self.sprint_cs(self.warning_index);
                            self.print(" has an extra }");
                            self.align_state += 1;
                            self.long_state = CALL;
                            self.cur_tok = par_token;
                            self.ins_token(par_token);
                            self.error();
                            continue 'cont;
                        }
                    } else {
                        // §393
                        if self.cur_tok == SPACE_TOKEN && matches!(toks[r], Token::Char(MATCH, _) | Token::Char(END_MATCH, 0)) {
                            continue 'cont;
                        }
                        self.scan_buf.push(self.cur_tok);
                    }
                    m += 1;
                    if !matches!(toks[r], Token::Char(MATCH, _) | Token::Char(END_MATCH, 0)) {
                        continue 'cont;
                    }
                    break 'cont;
                }
                // found:
                if s.is_some() {
                    // §400: tidy up the parameter
                    let cur = &self.scan_buf;
                    let list: TokList = if m == 1 && cur.last().is_some_and(|t| t.is_right_brace()) && rbrace_ptr == cur.len() - 1 && cur.first().is_some_and(|t| t.is_left_brace()) {
                        Rc::from(&cur[1..cur.len() - 1])
                    } else {
                        Rc::from(&cur[..])
                    };
                    if self.eq.int[int::TRACING_MACROS] > 0 {
                        let old = self.begin_diagnostic();
                        self.print_nl("");
                        self.print_ch(match_chr);
                        self.print_int(n as i64 + 1);
                        self.print("<-");
                        self.show_token_list(&list, 1000);
                        self.end_diagnostic(false, old);
                    }
                    pstack.push(list);
                    n += 1;
                }
                s = None;
                let _ = s;
                if toks[r] == Token::Char(END_MATCH, 0) {
                    break;
                }
            }
        }
        // §390: feed the macro body and its parameters to the scanner
        while self.top_is_finished_nonv() {
            self.end_token_list();
        }
        let ps = self.param_stack.len();
        self.param_stack.append(&mut pstack);
        self.pstack_pool.push(pstack);
        let _ = n;
        let body_start = mac.body;
        let list: TokList = mac.toks.clone();
        self.begin_macro(list, body_start, ps, self.warning_index);
        self.scanner_status = save_scanner_status;
        self.warning_index = save_warning_index;
    }

    /// A fast path for §399 when the argument comes from a token list: copies
    /// the plain tokens that follow straight into `scan_buf`, doing what
    /// `get_token` would do for each of them (only `align_state` changes).
    /// Stops before anything `get_token` treats specially (outer macros,
    /// `\par` in a short macro, alignment tokens, parameters) or at the end
    /// of the list, returning false; returns true after the right brace that
    /// ends the group, which is then the current token, as after `get_token`.
    fn scan_group_from_list(&mut self, unbalance: &mut i32, par_token: Token) -> bool {
        let long = self.long_state == LONG_CALL;
        let Some(InputLevel::Toks { list, pos, .. }) = self.input.last_mut() else {
            return false;
        };
        let start = *pos;
        let mut i = start;
        let mut align = self.align_state;
        let mut done = false;
        while let Some(&t) = list.get(i) {
            match t {
                Token::Cs(p) => {
                    let cmd = match &self.eq.meaning[p as usize] {
                        Meaning::Cmd(c, _) => *c,
                        Meaning::Macro(m) => CALL + (m.long as u8) + 2 * (m.outer as u8),
                        Meaning::Undefined => UNDEFINED_CS,
                    };
                    if cmd >= OUTER_CALL || (TAB_MARK..=CAR_RET).contains(&cmd) || (t == par_token && !long) {
                        break;
                    }
                }
                Token::Char(c, _) => match c {
                    TAB_MARK | CAR_RET => break,
                    LEFT_BRACE => {
                        align += 1;
                        *unbalance += 1;
                    }
                    RIGHT_BRACE => {
                        align -= 1;
                        *unbalance -= 1;
                        if *unbalance == 0 {
                            done = true;
                            break;
                        }
                    }
                    _ => {}
                },
            }
            i += 1;
        }
        if i == start && !done {
            return false;
        }
        self.scan_buf.extend_from_slice(&list[start..i]);
        self.align_state = align;
        if done {
            let t = list[i];
            *pos = i + 1;
            if let Token::Char(c, ch) = t {
                self.cur_cmd = c;
                self.cur_chr = ch;
            }
            self.cur_cs = 0;
            self.cur_tok = t;
            return true;
        }
        *pos = i;
        false
    }

    fn top_is_finished_nonv(&self) -> bool {
        match self.input.last() {
            Some(InputLevel::Toks { list, pos, kind, .. }) => *pos >= list.len() && *kind != V_TEMPLATE,
            _ => false,
        }
    }

    fn report_runaway_argument(&mut self, unbalance: &mut i32) {
        if self.long_state == CALL {
            self.runaway();
            self.print_err("Paragraph ended before ");
            self.help(&[r#"I suspect you've forgotten a `}', causing me to apply this"#, r#"control sequence to too much text. How can we recover?"#, r#"My plan is to forget the whole thing and hope for the best."#]);
            self.sprint_cs(self.warning_index);
            self.print(" was complete");
            self.back_input();
            self.error();
        }
        self.align_state -= *unbalance;
    }

    // ------------------------------------------------------------------
    // Displaying token lists (§292–§296)

    pub fn show_token_list(&mut self, toks: &[Token], limit: usize) {
        self.show_token_list_magic(toks, None, limit)
    }

    /// TeX's `show_token_list(p, q, l)` (§292): `magic` is the position where the
    /// second context line starts; output stops once `limit` characters were shown.
    pub fn show_token_list_magic(&mut self, toks: &[Token], magic: Option<usize>, limit: usize) {
        let mut match_chr: u32 = b'#' as u32;
        let mut n: u8 = b'0';
        self.tally = 0;
        for (i, &t) in toks.iter().enumerate() {
            if self.tally >= limit {
                self.print_esc("ETC.");
                return;
            }
            if magic == Some(i) {
                self.first_count = self.tally;
                self.trick_count = (self.tally + 1 + crate::engine::ERROR_LINE - crate::engine::HALF_ERROR_LINE).max(crate::engine::ERROR_LINE);
            }
            match t {
                Token::Cs(p) => self.print_cs(p),
                Token::Char(m, c) => match m {
                    LEFT_BRACE | RIGHT_BRACE | MATH_SHIFT | TAB_MARK | SUP_MARK | SUB_MARK | SPACER | LETTER | OTHER_CHAR => self.print_ch(c),
                    MAC_PARAM => {
                        self.print_ch(c);
                        self.print_ch(c);
                    }
                    OUT_PARAM => {
                        self.print_ch(match_chr);
                        if c <= 9 {
                            self.print_char(b'0' + c as u8);
                        } else {
                            self.print_char(b'!');
                            return;
                        }
                    }
                    MATCH => {
                        match_chr = c;
                        self.print_ch(c);
                        n += 1;
                        self.print_char(n);
                        if n > b'9' {
                            return;
                        }
                    }
                    END_MATCH => self.print("->"),
                    _ => self.print_esc("BAD."),
                },
            }
        }
    }

    pub fn token_show(&mut self, toks: &[Token]) {
        self.show_token_list(toks, 10_000_000);
    }

    /// TeX's `print_meaning` for the current command (§296).
    pub fn print_meaning(&mut self) {
        self.print_cmd_chr(self.cur_cmd, self.cur_chr);
        if self.cur_cmd >= CALL && self.cur_cmd <= LONG_OUTER_CALL {
            self.print_char(b':');
            self.print_ln();
            if let Some(m) = self.cur_mac() {
                let t = m.toks.clone();
                self.token_show(&t);
            }
        } else if self.cur_cmd == TOP_BOT_MARK && self.cur_chr < MARKS_CODE {
            self.print_char(b':');
            self.print_ln();
            if let Some(m) = self.cur_mark[self.cur_chr as usize].clone() {
                self.token_show(&m);
            }
        }
    }

    pub fn show_cur_cmd_chr(&mut self) {
        let old = self.begin_diagnostic();
        self.print_nl("{");
        if self.mode() != self.shown_mode {
            self.print_mode(self.mode());
            self.print(": ");
            self.shown_mode = self.mode();
        }
        self.print_cmd_chr(self.cur_cmd, self.cur_chr);
        if self.eq.int[int::TRACING_IFS] > 0 && self.cur_cmd >= IF_TEST && self.cur_cmd <= FI_OR_ELSE {
            self.print(": ");
            let (mut n, l) = if self.cur_cmd == FI_OR_ELSE {
                self.print_cmd_chr(IF_TEST, self.cur_if);
                self.print_char(b' ');
                (0, self.if_line)
            } else {
                (1, self.line())
            };
            n += self.cond_stack.len() as i64;
            self.print("(level ");
            self.print_int(n);
            self.print_char(b')');
            self.print_if_line(l);
        }
        self.print_char(b'}');
        self.end_diagnostic(false, old);
    }

    pub fn print_if_line(&mut self, l: i32) {
        if l != 0 {
            self.print(" entered on line ");
            self.print_int(l as i64);
        }
    }

    // ------------------------------------------------------------------
    // \input (§537)

    pub fn start_input(&mut self) {
        let name = self.scan_file_name();
        let name_s = String::from_utf8_lossy(&name).to_string();
        let path = self.finder.find(&name_s, ".tex", "tex/");
        let Some(path) = path else {
            self.print_err("I can't find file `");
            self.print_bytes(&name);
            self.print("'.");
            self.show_context();
            self.print_nl("Please type another input file name");
            self.fatal_error("*** (job aborted, file error in nonstop mode)");
            return;
        };
        let data = match self.read_source(&path) {
            Ok(d) => d,
            Err(_) => {
                self.print_err("I can't read file `");
                self.print_bytes(&name);
                self.print("'");
                self.error();
                return;
            }
        };
        if !self.jobname_set {
            self.jobname_set = true;
            let stem = path.file_stem().map(|s| s.to_string_lossy().as_bytes().to_vec()).unwrap_or_default();
            self.job_name = crate::files::quote_job_name(stem);
        }
        let shown = self.finder.shown_name(&path);
        if self.term_offset + shown.len() > self.max_print_line - 2 {
            self.print_ln();
        } else if self.term_offset > 0 || self.file_offset > 0 {
            self.print_char(b' ');
        }
        self.print_char(b'(');
        self.open_parens += 1;
        self.slow_print(shown.as_bytes());
        self.flush_terminal();
        let src = self.register_source(&path);
        self.push_file(shown, data, src);
    }

    /// TeX's `scan_file_name` (§526), returning the name.
    pub fn scan_file_name(&mut self) -> Vec<u8> {
        self.name_in_progress = true;
        let mut name = Vec::new();
        loop {
            self.get_x_token();
            if self.cur_cmd != SPACER {
                break;
            }
        }
        let mut quoted = false;
        loop {
            if self.cur_cmd > OTHER_CHAR || self.cur_chr > 255 {
                self.back_input();
                break;
            }
            let c = self.cur_chr as u8;
            if c == b'"' {
                quoted = !quoted;
            } else if c == b' ' && !quoted {
                break;
            } else {
                name.push(c);
            }
            self.get_x_token();
        }
        self.name_in_progress = false;
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::FileFinder;

    #[test]
    fn scan_cs_name_chars_stops_at_eof() {
        let mut e = Engine::new(FileFinder::default());
        e.echo_terminal = false;
        e.eq.int[int::END_LINE_CHAR] = -1;
        e.push_terminal(b"abc");
        let name = e.scan_cs_name_chars();
        assert_eq!(name, b"abc");
        assert!(e.stop_requested);
    }

    #[test]
    fn pdfprimitive_insert_relax_backs_up_relax_like_pdftex() {
        let mut e = Engine::new(FileFinder::default());
        e.echo_terminal = false;
        crate::etex::enter_extended_mode(&mut e);
        e.if_limit = IF_CODE;
        e.push_terminal(b"\\pdfprimitive\\else");
        e.get_next();
        assert_eq!(e.cur_cmd, NO_EXPAND);
        assert_eq!(e.cur_chr, 1);
        e.expand();
        e.get_next();
        assert_eq!(e.cur_cs, FROZEN_RELAX);
        // As in pdfTeX, the backed-up token is control sequence 0, which means \relax.
        e.get_next();
        assert_eq!(e.cur_cs, 0);
        assert_eq!(e.cur_cmd, RELAX);
    }
}
