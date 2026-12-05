//! Conditionals (tex.web §487–§510).

use crate::cmd::*;
use crate::engine::{CondRec, Engine};
use crate::eqtb::int;
use crate::input::*;
use crate::node::Node;
use crate::token::*;

impl Engine {
    pub fn pass_text(&mut self) {
        let save = self.scanner_status;
        self.scanner_status = SKIPPING;
        let mut l = 0;
        self.skip_line = self.line();
        loop {
            self.get_next();
            if self.stop_requested {
                break;
            }
            if self.cur_cmd == FI_OR_ELSE {
                if l == 0 {
                    break;
                }
                if self.cur_chr == FI_CODE {
                    l -= 1;
                }
            } else if self.cur_cmd == IF_TEST {
                l += 1;
            }
        }
        self.scanner_status = save;
    }

    pub fn push_cond(&mut self) {
        self.cond_stack.push(CondRec { if_limit: self.if_limit, cur_if: self.cur_if, if_line: self.if_line });
        self.cur_if = self.cur_chr;
        self.if_limit = IF_CODE;
        self.if_line = self.line();
    }

    pub fn pop_cond(&mut self) {
        if let Some(c) = self.cond_stack.pop() {
            self.if_line = c.if_line;
            self.cur_if = c.cur_if;
            self.if_limit = c.if_limit;
        }
    }

    fn change_if_limit(&mut self, l: u32, save: usize) {
        if self.cond_stack.len() == save {
            self.if_limit = l;
        } else if let Some(c) = self.cond_stack.get_mut(save) {
            c.if_limit = l;
        }
    }

    fn get_x_token_or_active_char(&mut self) {
        self.get_x_token();
        if self.cur_cmd == RELAX && self.cur_chr == NO_EXPAND_FLAG {
            if let Token::Cs(p) = self.cur_tok {
                self.cur_cmd = ACTIVE_CHAR;
                self.cur_chr = p.wrapping_sub(ACTIVE_BASE);
            }
        }
    }

    pub fn get_nonblank_noncall(&mut self) {
        loop {
            self.get_x_token();
            if self.cur_cmd != SPACER {
                break;
            }
        }
    }

    pub fn conditional(&mut self) {
        self.push_cond();
        let save = self.cond_stack.len();
        let this_if = self.cur_chr;
        let b: bool;
        match this_if {
            IF_CHAR_CODE | IF_CAT_CODE => {
                self.get_x_token_or_active_char();
                let (m, n) = if self.cur_cmd > ACTIVE_CHAR || self.cur_chr > 255 { (RELAX, 256) } else { (self.cur_cmd, self.cur_chr) };
                self.get_x_token_or_active_char();
                if self.cur_cmd > ACTIVE_CHAR || self.cur_chr > 255 {
                    self.cur_cmd = RELAX;
                    self.cur_chr = 256;
                }
                b = if this_if == IF_CHAR_CODE { n == self.cur_chr } else { m == self.cur_cmd };
            }
            IF_INT_CODE | IF_DIM_CODE => {
                if this_if == IF_INT_CODE {
                    self.scan_int();
                } else {
                    self.scan_normal_dimen();
                }
                let n = self.cur_val;
                self.get_nonblank_noncall();
                let r = match self.cur_tok {
                    Token::Char(OTHER_CHAR, c) if (b'<' as u32..=b'>' as u32).contains(&c) => c as u8,
                    _ => {
                        self.print_err("Missing = inserted for ");
                        self.help(&[r#"I was expecting to see `<', `=', or `>'. Didn't."#]);
                        self.print_cmd_chr(IF_TEST, this_if);
                        self.back_input();
                        self.error();
                        b'='
                    }
                };
                if this_if == IF_INT_CODE {
                    self.scan_int();
                } else {
                    self.scan_normal_dimen();
                }
                b = match r {
                    b'<' => n < self.cur_val,
                    b'=' => n == self.cur_val,
                    _ => n > self.cur_val,
                };
            }
            IF_ODD_CODE => {
                self.scan_int();
                b = self.cur_val & 1 != 0;
            }
            IF_VMODE_CODE => b = self.mode().abs() == VMODE,
            IF_HMODE_CODE => b = self.mode().abs() == HMODE,
            IF_MMODE_CODE => b = self.mode().abs() == MMODE,
            IF_INNER_CODE => b = self.mode() < 0,
            IF_VOID_CODE | IF_HBOX_CODE | IF_VBOX_CODE => {
                self.scan_register_num();
                let p = &self.eq.boxes[self.cur_val as usize];
                b = match (this_if, p.as_deref()) {
                    (IF_VOID_CODE, p) => p.is_none(),
                    (_, None) => false,
                    (IF_HBOX_CODE, Some(n)) => matches!(n, Node::HList(_)),
                    (_, Some(n)) => matches!(n, Node::VList(_)),
                };
            }
            IFX_CODE => {
                let save_ss = self.scanner_status;
                self.scanner_status = NORMAL;
                self.get_next();
                let p = self.cur_cmd;
                let q = self.cur_chr;
                let qm = if p >= CALL && p <= LONG_OUTER_CALL { self.cur_mac.clone() } else { None };
                self.get_next();
                b = if self.cur_cmd != p {
                    false
                } else if self.cur_cmd < CALL {
                    self.cur_chr == q
                } else {
                    match (&qm, &self.cur_mac) {
                        (Some(a), Some(c)) => std::rc::Rc::ptr_eq(a, c) || a.toks == c.toks,
                        _ => false,
                    }
                };
                self.scanner_status = save_ss;
            }
            IF_EOF_CODE => {
                self.scan_four_bit_int();
                b = !self.read_open[self.cur_val as usize];
            }
            IF_TRUE_CODE => b = true,
            IF_FALSE_CODE => b = false,
            IF_CASE_CODE => {
                self.scan_int();
                let mut n = self.cur_val;
                if self.eq.int[int::TRACING_COMMANDS] > 1 {
                    let old = self.begin_diagnostic();
                    self.print("{case ");
                    self.print_int(n as i64);
                    self.print_char(b'}');
                    self.end_diagnostic(false, old);
                }
                while n != 0 {
                    self.pass_text();
                    if self.stop_requested {
                        return;
                    }
                    if self.cond_stack.len() == save {
                        if self.cur_chr == OR_CODE {
                            n -= 1;
                        } else {
                            return self.common_ending();
                        }
                    } else if self.cur_chr == FI_CODE {
                        self.pop_cond();
                    }
                }
                self.change_if_limit(OR_CODE, save);
                return;
            }
            _ => b = false,
        }
        if self.eq.int[int::TRACING_COMMANDS] > 1 {
            let old = self.begin_diagnostic();
            self.print(if b { "{true}" } else { "{false}" });
            self.end_diagnostic(false, old);
        }
        if b {
            self.change_if_limit(ELSE_CODE, save);
            return;
        }
        loop {
            self.pass_text();
            if self.stop_requested {
                return;
            }
            if self.cond_stack.len() == save {
                if self.cur_chr != OR_CODE {
                    break;
                }
                self.print_err("Extra ");
                self.help(&[r#"I'm ignoring this; it doesn't match any \if."#]);
                self.print_esc("or");
                self.error();
            } else if self.cur_chr == FI_CODE {
                self.pop_cond();
            }
        }
        self.common_ending();
    }

    fn common_ending(&mut self) {
        if self.cur_chr == FI_CODE {
            self.pop_cond();
        } else {
            self.if_limit = FI_CODE;
        }
    }
}
