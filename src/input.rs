//! Input stack and tokenizer (tex.web §300–§365).

use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::int;
use crate::token::*;
use std::rc::Rc;

pub const MID_LINE: u8 = 1;
pub const BACKUP_CACHE: usize = 1024;
pub const SKIP_BLANKS: u8 = 17;
pub const NEW_LINE: u8 = 33;

// token list types (§307)
pub const PARAMETER: u8 = 0;
pub const U_TEMPLATE: u8 = 1;
pub const V_TEMPLATE: u8 = 2;
pub const BACKED_UP: u8 = 3;
pub const INSERTED: u8 = 4;
pub const MACRO: u8 = 5;
pub const OUTPUT_TEXT: u8 = 6;
pub const EVERY_PAR_TEXT: u8 = 7;
pub const EVERY_MATH_TEXT: u8 = 8;
pub const EVERY_DISPLAY_TEXT: u8 = 9;
pub const EVERY_HBOX_TEXT: u8 = 10;
pub const EVERY_VBOX_TEXT: u8 = 11;
pub const EVERY_JOB_TEXT: u8 = 12;
pub const EVERY_CR_TEXT: u8 = 13;
pub const MARK_TEXT: u8 = 14;
pub const WRITE_TEXT: u8 = 15;
pub const EVERY_EOF_TEXT: u8 = 16;

// scanner status (§305)
pub const NORMAL: u8 = 0;
pub const SKIPPING: u8 = 1;
pub const DEFINING: u8 = 2;
pub const MATCHING: u8 = 3;
pub const ALIGNING: u8 = 4;
pub const ABSORBING: u8 = 5;

#[derive(Clone, Debug)]
pub struct FileLevel {
    pub name: String,
    pub data: Rc<[u8]>,
    /// Byte offset of the next line in `data`.
    pub next: usize,
    pub buf: Vec<u8>,
    pub loc: usize,
    pub state: u8,
    pub line: i32,
    /// The terminal (bottom) level: no file behind it.
    pub terminal: bool,
    /// Source id for incremental compilation and source maps.
    pub source: u32,
    /// A \read line from stream n (17 = the terminal): its end gives `cur_tok=0`.
    pub read: Option<u8>,
    /// The remaining lines of a \scantokens pseudo file (e-TeX's name 18 or 19).
    pub pseudo: Option<std::collections::VecDeque<Vec<u8>>>,
    /// A pseudo file shown with parentheses (\tracingscantokens; name 19).
    pub traced: bool,
    /// \everyeof has been inserted for this file.
    pub eof_seen: bool,
}

#[derive(Clone, Debug)]
pub enum InputLevel {
    File(Box<FileLevel>),
    Toks { list: TokList, pos: usize, kind: u8, param_start: usize, cs: u32 },
}

impl FileLevel {
    /// Reads the next line into `buf` (TeX's `input_ln`), returning false at end of file.
    pub fn input_ln(&mut self) -> bool {
        if let Some(lines) = &mut self.pseudo {
            return match lines.pop_front() {
                Some(l) => {
                    self.buf = l;
                    true
                }
                None => false,
            };
        }
        if self.next >= self.data.len() {
            return false;
        }
        let rest = &self.data[self.next..];
        let (line, adv) = match rest.iter().position(|&b| b == b'\n' || b == b'\r') {
            Some(i) => {
                let mut adv = i + 1;
                if rest[i] == b'\r' && rest.get(i + 1) == Some(&b'\n') {
                    adv += 1;
                }
                (&rest[..i], adv)
            }
            None => (rest, rest.len()),
        };
        let mut end = line.len();
        // TeX Live removes trailing spaces, but not tabs, from input lines.
        while end > 0 && line[end - 1] == b' ' {
            end -= 1;
        }
        self.buf.clear();
        self.buf.extend_from_slice(&line[..end]);
        self.next += adv;
        true
    }
}

impl Engine {
    // ------------------------------------------------------------------
    // Pushing and popping input levels

    /// TeX's check in `push_input` (§321), made where macros, token lists
    /// and files start: a runaway grows the stack there, and backing up a
    /// token (the hottest push) stays free of it.
    #[inline]
    fn check_input_stack(&mut self) {
        if self.input.len() > crate::engine::capacity::STACK_SIZE {
            self.overflow("input stack size", crate::engine::capacity::STACK_SIZE);
        }
    }

    pub fn begin_token_list(&mut self, list: TokList, kind: u8) {
        self.check_input_stack();
        self.input.push(InputLevel::Toks { list, pos: 0, kind, param_start: self.param_stack.len(), cs: 0 });
    }

    pub fn begin_macro(&mut self, list: TokList, start: usize, param_start: usize, cs: u32) {
        self.check_input_stack();
        if param_start > crate::engine::capacity::PARAM_SIZE {
            self.overflow("parameter stack size", crate::engine::capacity::PARAM_SIZE);
        }
        self.input.push(InputLevel::Toks { list, pos: start, kind: MACRO, param_start, cs });
    }

    pub fn end_token_list(&mut self) {
        match self.input.pop() {
            Some(InputLevel::Toks { kind, param_start, .. }) => {
                if kind == MACRO {
                    self.param_stack.truncate(param_start);
                } else if kind == U_TEMPLATE {
                    if self.align_state > 500000 {
                        self.align_state = 0;
                    } else {
                        self.fatal_error("(interwoven alignment preambles are not allowed)");
                    }
                }
            }
            Some(f @ InputLevel::File(_)) => self.input.push(f),
            None => {}
        }
    }

    fn top_is_finished_list(&self) -> bool {
        match self.input.last() {
            Some(InputLevel::Toks { list, pos, kind, .. }) => *pos >= list.len() && *kind != V_TEMPLATE,
            _ => false,
        }
    }

    /// TeX's `back_input` for `cur_tok`.
    pub fn back_input(&mut self) {
        let t = self.cur_tok;
        self.back_token(t);
    }

    pub fn back_token(&mut self, t: Token) {
        while self.top_is_finished_list() {
            self.end_token_list();
        }
        match t {
            Token::Char(LEFT_BRACE, _) => self.align_state -= 1,
            Token::Char(RIGHT_BRACE, _) => self.align_state += 1,
            _ => {}
        }
        let ps = self.param_stack.len();
        // Backing up one token is very common (every \futurelet and keyword
        // scan does it): reuse single-token lists from a small cache.
        let h = match t {
            Token::Cs(p) => p as usize,
            Token::Char(c, ch) => (ch as usize) * 31 + c as usize,
        } & (BACKUP_CACHE - 1);
        let list = match &self.backup_cache[h] {
            Some(l) if l[0] == t => l.clone(),
            _ => {
                let l: TokList = Rc::from([t].as_slice());
                self.backup_cache[h] = Some(l.clone());
                l
            }
        };
        self.input.push(InputLevel::Toks { list, pos: 0, kind: BACKED_UP, param_start: ps, cs: 0 });
    }

    /// Back up a token as "inserted" (TeX's `ins_error`/`ins_list` contexts).
    pub fn ins_token(&mut self, t: Token) {
        self.back_token(t);
        if let Some(InputLevel::Toks { kind, .. }) = self.input.last_mut() {
            *kind = INSERTED;
        }
    }

    /// `back_list(p)`: insert a token list to be read next.
    pub fn back_list(&mut self, toks: &[Token]) {
        if toks.is_empty() {
            return;
        }
        let ps = self.param_stack.len();
        self.input.push(InputLevel::Toks { list: Rc::from(toks), pos: 0, kind: BACKED_UP, param_start: ps, cs: 0 });
    }

    pub fn ins_list(&mut self, toks: &[Token]) {
        if toks.is_empty() {
            return;
        }
        let ps = self.param_stack.len();
        self.input.push(InputLevel::Toks { list: Rc::from(toks), pos: 0, kind: INSERTED, param_start: ps, cs: 0 });
    }

    /// Opens a file as a new input level (TeX's `begin_file_reading` + first line).
    pub fn push_file(&mut self, name: String, data: Rc<[u8]>, source: u32) {
        let mut f = FileLevel { name, data, next: 0, buf: Vec::new(), loc: 0, state: NEW_LINE, line: 1, terminal: false, source, read: None, pseudo: None, traced: false, eof_seen: false };
        if !f.input_ln() {
            f.buf.clear();
        }
        let elc = self.eq.int[int::END_LINE_CHAR];
        if (0..256).contains(&elc) {
            f.buf.push(elc as u8);
        }
        f.loc = 0;
        self.check_input_stack();
        self.input.push(InputLevel::File(Box::new(f)));
    }

    pub fn push_terminal(&mut self, text: &[u8]) {
        let data: Rc<[u8]> = Rc::from(text);
        let mut f = FileLevel { name: String::new(), data, next: 0, buf: Vec::new(), loc: 0, state: NEW_LINE, line: 0, terminal: true, source: 0, read: None, pseudo: None, traced: false, eof_seen: false };
        if f.input_ln() {
            let elc = self.eq.int[int::END_LINE_CHAR];
            if (0..256).contains(&elc) {
                f.buf.push(elc as u8);
            }
        }
        f.state = MID_LINE;
        self.input.push(InputLevel::File(Box::new(f)));
    }

    // ------------------------------------------------------------------
    // The tokenizer

    /// TeX's `get_next`: sets `cur_cmd`, `cur_chr`, `cur_cs`.
    ///
    /// The common case, the next token of a token list that needs no special
    /// treatment, is handled inline; everything else goes to `get_next_slow`.
    #[inline]
    pub fn get_next(&mut self) {
        if let Some(InputLevel::Toks { list, pos, .. }) = self.input.last_mut() {
            if let Some(&t) = list.get(*pos) {
                match t {
                    Token::Cs(p) => {
                        let (cmd, chr) = match &self.eq.meaning[p as usize] {
                            Meaning::Cmd(c, ch) => (*c, *ch),
                            Meaning::Macro(m) => (CALL + (m.long as u8) + 2 * (m.outer as u8), 0),
                            Meaning::Undefined => (UNDEFINED_CS, 0),
                        };
                        if cmd < OUTER_CALL && !((TAB_MARK..=CAR_RET).contains(&cmd) && self.align_state == 0) {
                            *pos += 1;
                            self.cur_cs = p;
                            self.cur_mac_cs = p;
                            self.cur_cmd = cmd;
                            self.cur_chr = chr;
                            return;
                        }
                    }
                    Token::Char(c, ch) => {
                        // Anything but `&`, `\cr` and parameters (OUT_PARAM is CAR_RET).
                        if c != TAB_MARK && c != CAR_RET {
                            *pos += 1;
                            match c {
                                LEFT_BRACE => self.align_state += 1,
                                RIGHT_BRACE => self.align_state -= 1,
                                _ => {}
                            }
                            self.cur_cs = 0;
                            self.cur_cmd = c;
                            self.cur_chr = ch;
                            return;
                        }
                    }
                }
            }
        }
        self.get_next_slow();
    }

    #[inline(never)]
    fn get_next_slow(&mut self) {
        'restart: loop {
            self.cur_cs = 0;
            let Some(top) = self.input.last_mut() else {
                self.cur_cmd = STOP;
                self.cur_chr = 0;
                return;
            };
            match top {
                InputLevel::Toks { list, pos, param_start, .. } => {
                    if *pos < list.len() {
                        let t = list[*pos];
                        *pos += 1;
                        match t {
                            Token::Cs(p) => {
                                self.cur_cs = p;
                                self.set_cmd_from_cs(p);
                                if self.cur_cmd >= OUTER_CALL {
                                    if self.cur_cmd == DONT_EXPAND {
                                        self.protected_next_token();
                                    } else {
                                        self.check_outer_validity();
                                    }
                                }
                            }
                            Token::Char(c, ch) => {
                                self.cur_cmd = c;
                                self.cur_chr = ch;
                                match c {
                                    LEFT_BRACE => self.align_state += 1,
                                    RIGHT_BRACE => self.align_state -= 1,
                                    OUT_PARAM => {
                                        let ps = *param_start;
                                        let p = self.param_stack[ps + ch as usize - 1].clone();
                                        self.begin_token_list(p, PARAMETER);
                                        continue 'restart;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    } else {
                        self.end_token_list();
                        continue 'restart;
                    }
                }
                InputLevel::File(_) => {
                    if !self.get_next_from_file() {
                        continue 'restart;
                    }
                }
            }
            // §342: an alignment entry may have just ended
            if self.cur_cmd <= CAR_RET && self.cur_cmd >= TAB_MARK && self.align_state == 0 {
                self.insert_v_template();
                continue 'restart;
            }
            return;
        }
    }

    /// After `\notexpanded:` (the dont_expand marker): fetch the protected token (§358).
    fn protected_next_token(&mut self) {
        let t = match self.input.last_mut() {
            Some(InputLevel::Toks { list, pos, .. }) => {
                let t = list.get(*pos).copied();
                *pos = list.len();
                t
            }
            _ => None,
        };
        if let Some(Token::Cs(p)) = t {
            self.cur_cs = p;
            self.set_cmd_from_cs(p);
            if self.cur_cmd > MAX_COMMAND {
                self.cur_cmd = RELAX;
                self.cur_chr = NO_EXPAND_FLAG;
            }
        }
    }

    /// Reads from the current file level. Returns false if the caller should restart.
    fn get_next_from_file(&mut self) -> bool {
        loop {
            let InputLevel::File(f) = self.input.last_mut().unwrap() else { unreachable!() };
            if f.loc < f.buf.len() {
                let mut chr = f.buf[f.loc] as u32;
                f.loc += 1;
                loop {
                    let cat = self.eq.codes[0][chr as usize] as u8;
                    match cat {
                        IGNORE => break,
                        SPACER => {
                            if f.state == MID_LINE {
                                f.state = SKIP_BLANKS;
                                self.cur_cmd = SPACER;
                                self.cur_chr = b' ' as u32;
                                return true;
                            }
                            break;
                        }
                        ESCAPE => {
                            // §354: scan a control sequence
                            let cs = if f.loc >= f.buf.len() {
                                NULL_CS
                            } else {
                                loop {
                                    let k0 = f.loc;
                                    let c = f.buf[k0] as u32;
                                    let cat1 = self.eq.codes[0][c as usize] as u8;
                                    let mut k = k0 + 1;
                                    f.state = if cat1 == LETTER || cat1 == SPACER { SKIP_BLANKS } else { MID_LINE };
                                    if cat1 == LETTER && k < f.buf.len() {
                                        // scan letters, reducing ^^ sequences in the buffer
                                        let mut reduced = false;
                                        loop {
                                            let c = f.buf[k] as u32;
                                            let cat2 = self.eq.codes[0][c as usize] as u8;
                                            k += 1;
                                            if cat2 == LETTER && k < f.buf.len() {
                                                continue;
                                            }
                                            if cat2 == SUP_MARK && reduce_hat(&mut f.buf, k) {
                                                reduced = true;
                                                k = k0 + 1;
                                                break;
                                            }
                                            if cat2 != LETTER {
                                                k -= 1;
                                            }
                                            break;
                                        }
                                        if reduced {
                                            continue;
                                        }
                                        if k > k0 + 1 {
                                            let cs = lookup(&mut self.cs_map, &mut self.cs_names, &mut self.eq.meaning, &mut self.eq.meaning_level, self.no_new_control_sequence, &f.buf[k0..k]);
                                            f.loc = k;
                                            break cs;
                                        }
                                    } else if cat1 == SUP_MARK && k < f.buf.len() && f.buf[k] as u32 == c {
                                        // §355 at the start of the name
                                        if reduce_hat(&mut f.buf, k) {
                                            continue;
                                        }
                                    }
                                    let cs = SINGLE_BASE + f.buf[f.loc] as u32;
                                    f.loc += 1;
                                    break cs;
                                }
                            };
                            self.cur_cs = cs;
                            self.set_cmd_from_cs(cs);
                            if self.cur_cmd >= OUTER_CALL {
                                self.check_outer_validity();
                            }
                            return true;
                        }
                        ACTIVE_CHAR => {
                            f.state = MID_LINE;
                            self.cur_cs = ACTIVE_BASE + chr;
                            self.set_cmd_from_cs(self.cur_cs);
                            if self.cur_cmd >= OUTER_CALL {
                                self.check_outer_validity();
                            }
                            return true;
                        }
                        SUP_MARK => {
                            // §355: ^^ notation
                            if f.loc + 1 < f.buf.len() && f.buf[f.loc] as u32 == chr {
                                let c = f.buf[f.loc + 1] as u32;
                                if c < 128 {
                                    f.loc += 2;
                                    if is_hex(c) && f.loc < f.buf.len() {
                                        let cc = f.buf[f.loc] as u32;
                                        if is_hex(cc) {
                                            f.loc += 1;
                                            chr = hex_val(c) * 16 + hex_val(cc);
                                            continue;
                                        }
                                    }
                                    chr = if c < 64 { c + 64 } else { c - 64 };
                                    continue;
                                }
                            }
                            f.state = MID_LINE;
                            self.cur_cmd = SUP_MARK;
                            self.cur_chr = chr;
                            return true;
                        }
                        INVALID_CHAR => {
                            self.print_err("Text line contains an invalid character");
                            self.help(&[r#"A funny symbol that I can't read has just been input."#, r#"Continue, and I'll forget that it ever happened."#]);
                            self.error();
                            return false;
                        }
                        CAR_RET => {
                            let st = f.state;
                            f.loc = f.buf.len();
                            match st {
                                MID_LINE => {
                                    self.cur_cmd = SPACER;
                                    self.cur_chr = b' ' as u32;
                                    return true;
                                }
                                SKIP_BLANKS => break,
                                _ => {
                                    let par = self.par_loc();
                                    self.cur_cs = par;
                                    self.set_cmd_from_cs(par);
                                    if self.cur_cmd >= OUTER_CALL {
                                        self.check_outer_validity();
                                    }
                                    return true;
                                }
                            }
                        }
                        COMMENT => {
                            f.loc = f.buf.len();
                            break;
                        }
                        LEFT_BRACE => {
                            f.state = MID_LINE;
                            self.align_state += 1;
                            self.cur_cmd = LEFT_BRACE;
                            self.cur_chr = chr;
                            return true;
                        }
                        RIGHT_BRACE => {
                            f.state = MID_LINE;
                            self.align_state -= 1;
                            self.cur_cmd = RIGHT_BRACE;
                            self.cur_chr = chr;
                            return true;
                        }
                        _ => {
                            f.state = MID_LINE;
                            self.cur_cmd = cat;
                            self.cur_chr = chr;
                            return true;
                        }
                    }
                }
            } else {
                // §360: move to the next line of the file
                f.state = NEW_LINE;
                if f.read.is_some() {
                    // a \read line has ended
                    self.cur_cmd = 0;
                    self.cur_chr = 0;
                    self.cur_cs = 0;
                    return true;
                }
                let terminal = f.terminal;
                if terminal {
                    if self.input.len() > 1 {
                        self.input.pop();
                        return false;
                    }
                    self.fatal_error("*** (job aborted, no legal \\end found)");
                    self.cur_cmd = STOP;
                    self.cur_chr = 0;
                    return true;
                }
                f.line += 1;
                if !self.force_eof && !f.input_ln() {
                    let ee = if f.eof_seen { None } else { self.eq.toks[crate::eqtb::toks::EVERY_EOF].clone() };
                    if let Some(t) = ee {
                        // fake one empty line, then the \everyeof tokens
                        f.buf.clear();
                        f.loc = 0;
                        f.eof_seen = true;
                        self.begin_token_list(t, EVERY_EOF_TEXT);
                        return false;
                    }
                    self.force_eof = true;
                }
                if self.force_eof {
                    let InputLevel::File(f) = self.input.last().unwrap() else { unreachable!() };
                    if f.pseudo.is_none() || f.traced {
                        self.print_char(b')');
                        self.open_parens -= 1;
                    }
                    self.force_eof = false;
                    self.input.pop();
                    self.check_outer_validity();
                    return false;
                }
                let InputLevel::File(f) = self.input.last_mut().unwrap() else { unreachable!() };
                let elc = self.eq.int[int::END_LINE_CHAR];
                if (0..256).contains(&elc) {
                    f.buf.push(elc as u8);
                }
                f.loc = 0;
            }
        }
    }

    pub fn par_loc(&self) -> u32 {
        self.par_cs
    }

    /// TeX's `get_token`: like `get_next` but may create new control sequences; sets `cur_tok`.
    pub fn get_token(&mut self) {
        self.no_new_control_sequence = false;
        self.get_next();
        self.no_new_control_sequence = true;
        self.set_cur_tok();
    }

    #[inline]
    pub fn set_cur_tok(&mut self) {
        self.cur_tok = if self.cur_cs == 0 { Token::Char(self.cur_cmd, self.cur_chr) } else { Token::Cs(self.cur_cs) };
    }

    /// TeX's `get_x_token` (§380).
    pub fn get_x_token(&mut self) {
        loop {
            self.get_next();
            if self.cur_cmd <= MAX_COMMAND {
                break;
            }
            if self.cur_cmd >= CALL {
                if self.cur_cmd < END_TEMPLATE {
                    self.macro_call();
                } else {
                    self.cur_cs = FROZEN_ENDV;
                    self.cur_cmd = ENDV;
                    break;
                }
            } else {
                self.expand();
            }
            if self.stop_requested {
                break;
            }
        }
        self.set_cur_tok();
    }

    /// TeX's `x_token` (§381).
    pub fn x_token(&mut self) {
        while self.cur_cmd > MAX_COMMAND {
            self.expand();
            self.get_next();
            if self.stop_requested {
                break;
            }
        }
        self.set_cur_tok();
    }

    /// §336.
    pub fn check_outer_validity(&mut self) {
        if self.scanner_status == NORMAL {
            return;
        }
        self.deletions_allowed = false;
        if self.cur_cs != 0 {
            let from_list = !matches!(self.input.last(), Some(InputLevel::File(_)));
            let _ = from_list;
            self.back_list(&[Token::Cs(self.cur_cs)]);
        }
        self.cur_cmd = SPACER;
        self.cur_chr = b' ' as u32;
        if self.scanner_status > SKIPPING {
            self.runaway();
            if self.cur_cs == 0 {
                self.print_err("File ended");
            } else {
                self.cur_cs = 0;
                self.print_err("Forbidden control sequence found");
            }
            self.help(&[r#"I suspect you have forgotten a `}', causing me"#, r#"to read past where you wanted me to stop."#, r#"I'll try to recover; but if the error is serious,"#, r#"you'd better type `E' or `X' now and fix your file."#]);
            self.print(" while scanning ");
            let ins = match self.scanner_status {
                DEFINING => {
                    self.print("definition");
                    Token::Char(RIGHT_BRACE, b'}' as u32)
                }
                MATCHING => {
                    self.print("use");
                    self.long_state = crate::cmd::OUTER_CALL;
                    Token::Cs(self.par_cs)
                }
                ALIGNING => {
                    self.print("preamble");
                    Token::Cs(FROZEN_CR)
                }
                _ => {
                    self.print("text");
                    Token::Char(RIGHT_BRACE, b'}' as u32)
                }
            };
            self.ins_list(&[ins]);
            self.print(" of ");
            let w = self.warning_index;
            self.sprint_cs(w);
            self.error();
        } else {
            self.print_err("Incomplete ");
            self.help(&[r#"A forbidden control sequence occurred in skipped text."#, r#"This kind of error happens when you say `\if...' and forget"#, r#"the matching `\fi'. I've inserted a `\fi'; this might work."#]);
            self.print_cmd_chr(IF_TEST, self.cur_if);
            self.print("; all text was ignored after line ");
            self.print_int(self.skip_line as i64);
            if self.cur_cs == 0 {
                self.help[0] = "The file ended while I was skipping conditional text.".into();
            }
            self.cur_cs = 0;
            self.ins_list(&[Token::Cs(FROZEN_FI)]);
            self.error();
        }
        self.deletions_allowed = true;
    }

    pub fn runaway(&mut self) {
        if self.scanner_status > SKIPPING {
            self.print_nl("Runaway ");
            let s = match self.scanner_status {
                DEFINING => "definition",
                MATCHING => "argument",
                ALIGNING => "preamble",
                _ => "text",
            };
            self.print(s);
            self.print_char(b'?');
            self.print_ln();
            let t = std::mem::take(&mut self.scan_buf);
            self.show_token_list(&t, crate::engine::ERROR_LINE - 10);
            self.scan_buf = t;
        }
    }

    pub fn insert_v_template(&mut self) {
        crate::align::insert_v_template(self);
    }
}

#[inline]
fn is_hex(c: u32) -> bool {
    (b'0' as u32..=b'9' as u32).contains(&c) || (b'a' as u32..=b'f' as u32).contains(&c)
}
#[inline]
fn hex_val(c: u32) -> u32 {
    if c <= b'9' as u32 {
        c - b'0' as u32
    } else {
        c - b'a' as u32 + 10
    }
}

/// §355: if `buf[k-1]` is a `^` that starts `^^x` or `^^xy`, reduce it in place.
/// `k` is the index just after the first `^`.
fn reduce_hat(buf: &mut Vec<u8>, k: usize) -> bool {
    let c0 = buf[k - 1];
    if k < buf.len() && buf[k] == c0 && k + 1 < buf.len() {
        let c = buf[k + 1] as u32;
        if c < 128 {
            let mut d = 2usize;
            let val;
            if is_hex(c) && k + 2 < buf.len() && is_hex(buf[k + 2] as u32) {
                d = 3;
                val = hex_val(c) * 16 + hex_val(buf[k + 2] as u32);
            } else {
                val = if c < 64 { c + 64 } else { c - 64 };
            }
            buf[k - 1] = val as u8;
            buf.drain(k..k + d);
            return true;
        }
    }
    false
}

pub fn lookup(
    map: &mut crate::fxhash::FxHashMap<Vec<u8>, u32>,
    names: &mut Vec<Vec<u8>>,
    meaning: &mut Vec<Meaning>,
    levels: &mut Vec<u16>,
    no_new: bool,
    name: &[u8],
) -> u32 {
    if name.len() == 1 {
        return SINGLE_BASE + name[0] as u32;
    }
    if let Some(&p) = map.get(name) {
        return p;
    }
    if no_new {
        return UNDEFINED_CONTROL_SEQUENCE;
    }
    let p = names.len() as u32;
    names.push(name.to_vec());
    map.insert(name.to_vec(), p);
    meaning.push(Meaning::Undefined);
    levels.push(0);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::FileFinder;

    #[test]
    fn push_file_starts_in_new_line_state() {
        let mut e = Engine::new(FileFinder::default());
        e.push_file("test.tex".into(), Rc::from(&b"   abc"[..]), 1);
        e.get_next();
        assert_eq!(e.cur_cmd, LETTER);
        assert_eq!(e.cur_chr, b'a' as u32);
    }

    #[test]
    fn push_file_blank_first_line_yields_par() {
        let mut e = Engine::new(FileFinder::default());
        e.push_file("blank.tex".into(), Rc::from(&b"\nabc"[..]), 1);
        e.get_next();
        assert_eq!(e.cur_cs, e.par_loc());
        e.get_next();
        assert_eq!(e.cur_cmd, LETTER);
        assert_eq!(e.cur_chr, b'a' as u32);
    }
}
