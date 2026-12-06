//! Tracing of assignments and restorations: TeX's `show_eqtb` and
//! `restore_trace` (§252, §284) with e-TeX's \tracingassigns.

use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{self, glue, Slot, Value};
use crate::token::Meaning;
use std::rc::Rc;

impl Engine {
    /// TeX's `show_eqtb`: displays the current value of `slot`.
    pub fn show_eqtb(&mut self, slot: Slot) {
        match slot {
            Slot::Cs(p) => {
                self.sprint_cs(p);
                self.print_char(b'=');
                let (sc, sx, sm) = (self.cur_cmd, self.cur_chr, self.cur_mac.clone());
                self.set_cmd_from_cs(p);
                self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                if self.cur_cmd >= CALL {
                    self.print_char(b':');
                    if let Some(m) = self.cur_mac.clone() {
                        self.show_token_list(&m.toks, 32);
                    }
                }
                self.cur_cmd = sc;
                self.cur_chr = sx;
                self.cur_mac = sm;
            }
            Slot::Int(i) => {
                self.print_cmd_chr(ASSIGN_INT, i as u32);
                self.print_char(b'=');
                self.print_int(self.eq.int[i] as i64);
            }
            Slot::Dimen(i) => {
                self.print_cmd_chr(ASSIGN_DIMEN, i as u32);
                self.print_char(b'=');
                self.print_scaled(self.eq.dimen[i]);
                self.print("pt");
            }
            Slot::Glue(i) => {
                let mu = i >= eqtb::MU_SKIP_BASE || (i >= glue::THIN_MU_SKIP && i < eqtb::SKIP_BASE);
                self.print_cmd_chr(if mu { ASSIGN_MU_GLUE } else { ASSIGN_GLUE }, i as u32);
                self.print_char(b'=');
                let g = self.eq.glue[i];
                self.print_spec(&g, if mu { "mu" } else { "pt" });
            }
            Slot::Toks(i) => {
                self.print_cmd_chr(ASSIGN_TOKS, i as u32);
                self.print_char(b'=');
                if let Some(t) = self.eq.toks[i].clone() {
                    self.show_token_list(&t, 32);
                }
            }
            Slot::Box(i) => {
                self.print_esc("box");
                self.print_int(i as i64);
                self.print_char(b'=');
                match self.eq.boxes[i].clone() {
                    None => self.print("void"),
                    Some(b) => {
                        self.depth_threshold = 0;
                        self.breadth_max = 1;
                        let saved = std::mem::take(&mut self.show_prefix);
                        self.show_node_list(std::slice::from_ref(&*b));
                        self.show_prefix = saved;
                    }
                }
            }
            Slot::Code(t, c) => {
                self.print_esc(["catcode", "lccode", "uccode", "sfcode", "mathcode", "delcode"][t as usize]);
                self.print_int(c as i64);
                self.print_char(b'=');
                self.print_int(self.eq.codes[t as usize][c] as i64);
            }
            Slot::CurFont => {
                self.print("current font");
                self.print_char(b'=');
                let f = self.eq.cur_font;
                self.print_font_id(f);
            }
            Slot::Fam(i) => {
                self.print_esc(match i / 16 {
                    0 => "textfont",
                    1 => "scriptfont",
                    _ => "scriptscriptfont",
                });
                self.print_int((i % 16) as i64);
                self.print_char(b'=');
                let f = self.eq.fam[i];
                self.print_font_id(f);
            }
            Slot::ParShape => {
                self.print_cmd_chr(SET_SHAPE, 0);
                self.print_char(b'=');
                let n = self.eq.par_shape.as_ref().map_or(0, |s| s.len());
                self.print_int(n as i64);
            }
            Slot::EtexPen(k) => {
                self.print_cmd_chr(SET_SHAPE, k as u32 + 1);
                self.print_char(b'=');
                match self.eq.etex_pens[k as usize].clone() {
                    None => self.print_char(b'0'),
                    Some(q) => {
                        self.print_int(q[0] as i64);
                        self.print_char(b' ');
                        self.print_int(q[1] as i64);
                        if q[0] > 1 {
                            self.print_esc("ETC.");
                        }
                    }
                }
            }
        }
    }

    /// TeX's `restore_trace`.
    pub fn restore_trace(&mut self, slot: Slot, s: &str) {
        let old = self.begin_diagnostic();
        self.print_char(b'{');
        self.print(s);
        self.print_char(b' ');
        self.show_eqtb(slot);
        self.print_char(b'}');
        self.end_diagnostic(false, old);
    }

    /// e-TeX's `assign_trace`.
    #[inline]
    pub fn assign_trace(&mut self, slot: Slot, s: &str) {
        if self.eq.int[eqtb::int::TRACING_ASSIGNS] > 0 {
            self.restore_trace(slot, s);
        }
    }

    /// Whether assigning `v` to `slot` would leave eqtb unchanged in the sense
    /// of e-TeX's "reassigning" test (equal values, or the same shared pointer).
    pub fn is_reassignment(&self, slot: Slot, v: &Value) -> bool {
        match (slot, v) {
            (Slot::Cs(p), Value::Meaning(m)) => match (&self.eq.meaning[p as usize], m) {
                (Meaning::Undefined, Meaning::Undefined) => true,
                (Meaning::Cmd(a, b), Meaning::Cmd(c, d)) => a == c && b == d,
                (Meaning::Macro(a), Meaning::Macro(b)) => Rc::ptr_eq(a, b),
                _ => false,
            },
            (Slot::Int(i), Value::Int(x)) => self.eq.int[i] == *x,
            (Slot::Dimen(i), Value::Int(x)) => self.eq.dimen[i] == *x,
            (Slot::Glue(i), Value::Glue(g)) => {
                let o = &self.eq.glue[i];
                // only TeX's shared zero_glue compares equal by pointer
                g.is_zero() && o.is_zero()
            }
            (Slot::Toks(i), Value::Toks(t)) => match (&self.eq.toks[i], t) {
                (None, None) => true,
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                _ => false,
            },
            (Slot::Box(i), Value::Box(b)) => self.eq.boxes[i].is_none() && b.is_none(),
            (Slot::Code(t, c), Value::Int(x)) => self.eq.codes[t as usize][c] == *x,
            (Slot::CurFont, Value::Int(x)) => self.eq.cur_font == *x as usize,
            (Slot::Fam(i), Value::Int(x)) => self.eq.fam[i] == *x as usize,
            (Slot::ParShape, Value::Shape(s)) => self.eq.par_shape.is_none() && s.is_none(),
            (Slot::EtexPen(k), Value::Pens(s)) => self.eq.etex_pens[k as usize].is_none() && s.is_none(),
            _ => false,
        }
    }

    /// Registers above 255, which e-TeX keeps in sparse arrays.
    pub fn is_sparse(slot: Slot) -> bool {
        match slot {
            Slot::Int(i) => i >= eqtb::COUNT_BASE + 256,
            Slot::Dimen(i) => i >= eqtb::SCALED_BASE + 256,
            Slot::Glue(i) => (i >= eqtb::SKIP_BASE + 256 && i < eqtb::MU_SKIP_BASE) || i >= eqtb::MU_SKIP_BASE + 256,
            Slot::Toks(i) => i >= eqtb::TOKS_BASE + 256,
            Slot::Box(i) => i >= 256,
            _ => false,
        }
    }
}
